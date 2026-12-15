use super::*;
use crate::chat_settings::{ChatSetting, Permission};

const SAVING: &str = "Saving changes…";

impl WaGpuiApp {
    pub(crate) fn request_default_timer(
        &mut self,
        timer: crate::types::DisappearingTimer,
        cx: &mut Context<Self>,
    ) {
        if self.pending_default_timer.is_some() {
            return;
        }
        self.notice_banner = Some(
            if self.link_status != LinkStatus::Connected
                || self
                    .cmd_tx
                    .try_send(WaCommand::UpdateDefaultDisappearing(timer))
                    .is_err()
            {
                "Could not send the timer update. Check your connection and try again.".into()
            } else {
                self.pending_default_timer = Some(timer);
                "Updating the default message timer…".into()
            },
        );
        cx.notify();
    }

    pub(crate) fn pending_setting(&self, jid: &Jid, key: &'static str) -> Option<&ChatSetting> {
        self.pending_settings.get(&(jid.clone(), key))
    }

    pub(super) fn finish_pending_setting(&mut self, jid: &Jid, key: &'static str) {
        self.pending_settings.remove(&(jid.clone(), key));
        // The linked-device event may already have inserted the notice.
        if self.notice_banner.as_deref() == Some(SAVING) {
            self.notice_banner = Some("Settings saved.".into());
        }
    }

    pub(crate) fn request_setting(
        &mut self,
        jid: Jid,
        setting: ChatSetting,
        photo: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let key = (jid.clone(), setting.key());
        if self.pending_settings.contains_key(&key) {
            return;
        }
        if self.link_status != LinkStatus::Connected || self.app_locked {
            self.notice_banner = Some("Reconnect and unlock the app to change settings.".into());
        } else if self
            .cmd_tx
            .try_send(WaCommand::UpdateChatSetting {
                chat_jid: jid,
                setting: setting.clone(),
                photo,
            })
            .is_err()
        {
            self.notice_banner = Some("Could not send the change. Please try again.".into());
        } else {
            self.pending_settings.insert(key, setting);
            self.notice_banner = Some(SAVING.into());
        }
        cx.notify();
    }

    pub(super) fn apply_chat_setting(
        &mut self,
        jid: Jid,
        setting: ChatSetting,
        actor: &str,
        ts: i64,
        event_id: &str,
        cx: &mut Context<Self>,
    ) {
        let open = self.selected_jid.as_ref() == Some(&jid);
        let row = match self
            .store
            .record_setting(&jid, &setting, actor, ts, event_id)
        {
            Ok(Some(row)) => row,
            Ok(None) => return,
            Err(err) => {
                self.notice_banner = Some(format!("Could not save the change locally: {err}"));
                return;
            }
        };

        if open || actor == "You" {
            self.notice_banner = Some(row.body.clone());
        }
        self.refresh_row(&jid);
        if jid.as_str().ends_with("@g.us") {
            match &setting {
                ChatSetting::Subject(title) => {
                    self.group_titles.insert(jid.to_string(), title.clone());
                }
                ChatSetting::Permission(Permission::Announcements, on) => {
                    self.group_announcement_only.insert(jid.to_string(), *on);
                }
                ChatSetting::Picture { removed } => {
                    self.avatars.remove(jid.as_str());
                    self.blurred_avatars.remove(jid.as_str());
                    self.avatar_order.retain(|key| key != jid.as_str());
                    self.avatar_queue.finish(jid.as_str(), None);
                    if !removed {
                        self.queue_visible_avatars([jid.to_string()], cx);
                    }
                }
                _ => {}
            }
            let info = self.groups.apply_setting(jid.as_str(), &setting);
            if open {
                if let Some(info) = info {
                    self.active_group_info = Some(info);
                } else if let Some(active) = self.active_group_info.as_mut() {
                    Arc::make_mut(active).apply_setting(&setting);
                } else if let Some(serial) = self.groups.request(jid.as_str()) {
                    self.send_cmd(WaCommand::FetchGroupInfo {
                        jid: jid.to_string(),
                        serial,
                    });
                }
            }
        }
        if open {
            self.insert_timeline_row(row);
        }
    }

    pub(super) fn insert_timeline_row(&mut self, row: MessageRow) {
        let ix = self.messages.partition_point(|m| m.ts <= row.ts);
        let at_end = ix == self.messages.len();
        if self.reads.more_recent && at_end {
            return;
        }
        self.messages.insert(ix, row);
        self.message_list_state.splice(ix..ix, 1);
        if !self.reads.above_bottom && at_end {
            self.message_list_state.scroll_to(gpui::ListOffset {
                item_ix: self.messages.len(),
                offset_in_item: px(0.),
            });
            self.viewport = None;
        }
    }
}
