use super::*;
use std::time::Duration;

#[derive(Default)]
pub(super) struct MediaSync {
    page: VecDeque<MessageRow>,
    before: Option<i64>,
    active: Option<String>,
    scanning: bool,
    rescan: bool,
    debounce: Option<gpui::Task<()>>,
}

impl WaGpuiApp {
    pub(crate) fn schedule_media_sync(&mut self, cx: &mut Context<Self>) {
        // History often arrives in a burst of small batches.
        self.media_sync.debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = weak.update(cx, |app, cx| {
                app.media_sync.rescan = true;
                app.pump_media_sync(cx);
            });
        }));
    }

    pub(super) fn finish_media_sync(&mut self, key: &str, cx: &mut Context<Self>) {
        self.media_sync.page.retain(|row| format!("{}/{}", row.chat_jid, row.id.as_str()) != key);
        if self.media_sync.active.as_deref() == Some(key) {
            self.media_sync.active = None;
            self.pump_media_sync(cx);
        }
    }

    pub(crate) fn retry_media_sync(&mut self, cx: &mut Context<Self>) {
        if self.link_status != LinkStatus::Connected {
            self.notice_banner = Some("Reconnect to sync media.".into());
        } else {
            self.media_failed.clear();
            self.media_sync.rescan = true;
            self.pump_media_sync(cx);
            self.notice_banner = Some("Checking for missing media using your auto-download settings.".into());
        }
        cx.notify();
    }

    pub(super) fn pump_media_sync(&mut self, cx: &mut Context<Self>) {
        if self.media_sync.active.is_some() || self.media_sync.scanning || self.app_locked
            || self.link_status != LinkStatus::Connected
        {
            return;
        }
        let policy = self.settings.auto_download_config();
        // Only one background transfer may compete with visible/manual requests.
        while let Some(row) = self.media_sync.page.pop_front() {
            let Some(media) = row.media else { continue };
            let key = format!("{}/{}", row.chat_jid, row.id.as_str());
            if !policy.allows(media.kind) || self.media_failed.contains(&key)
                || self.media_dl_requested.active(&key)
                || !self.store.media_still_available(&row.chat_jid, &row.id).unwrap_or(false)
            {
                continue;
            }
            self.submit_media(WaCommand::DownloadMedia {
                chat_jid: row.chat_jid,
                message_id: row.id,
                kind: media.kind,
                file_name: media.file_name,
                mime_type: media.mime_type,
                sender_jid: Some(row.sender),
                from_me: row.direction == MessageDirection::Outgoing,
                view_once_meta: row.rich.download_meta,
                background: true,
            }, cx);
            if self.media_dl_requested.active(&key) {
                self.media_sync.active = Some(key);
                return;
            }
        }
        let before = if let Some(next) = self.media_sync.before.take() {
            next
        } else if std::mem::take(&mut self.media_sync.rescan) {
            i64::MAX
        } else {
            return;
        };
        let epoch = self.session_epoch;
        let db = self.paths.messages_db.clone();
        self.media_sync.scanning = true;
        cx.spawn(async move |weak, cx| {
            let page = cx.background_executor().spawn(async move {
                LocalStore::media_sync_page(&db, before, policy)
            }).await;
            let _ = weak.update(cx, |app, cx| {
                if app.session_epoch != epoch { return; }
                app.media_sync.scanning = false;
                match page {
                    Ok((rows, next)) => {
                        app.media_sync.page = rows.into();
                        app.media_sync.before = next;
                        app.pump_media_sync(cx);
                    }
                    Err(err) => {
                        app.notice_banner = Some(format!("Could not scan missing media: {err}"));
                        cx.notify();
                    }
                }
            });
        }).detach();
    }
}
