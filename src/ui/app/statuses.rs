use super::*;

impl WaGpuiApp {
    pub(crate) fn current_status(&self) -> Option<&StatusUpdateItem> {
        let id = self.selected_status_id.as_ref()?;
        self.status_updates.iter().find(|s| &s.id == id)
    }

    pub(crate) fn status_muted(&self, jid: &str) -> bool {
        self.muted_status_jids.contains(&self.avatar_key(jid))
    }

    pub(crate) fn status_groups(&self) -> Vec<crate::status::Group<'_>> {
        crate::status::groups(
            &self.status_updates,
            &self.viewed_status_ids,
            |jid| self.avatar_key(jid),
            |jid| self.is_own_jid(jid),
            |jid| self.status_muted(jid),
        )
    }

    pub(crate) fn status_contacts(&self) -> Vec<(String, String)> {
        crate::status::saved_contacts(self.contact_records.values(), |jid| self.is_own_jid(jid))
    }

    pub(super) fn status_recipients(&mut self, cx: &mut Context<Self>) -> Option<Vec<String>> {
        let recipients = self.status_audience.recipients(&self.status_contacts());
        if recipients.is_empty() {
            self.status_contact_search
                .update(cx, |input, cx| input.clear(cx));
            self.status_picker_open = true;
            self.notice_banner = Some("Choose at least one saved contact before posting.".into());
            cx.notify();
            return None;
        }
        Some(recipients)
    }

    pub(crate) fn cancel_audience(&mut self) {
        if self.status_picker_open {
            self.status_audience = self
                .store
                .setting("status_audience_v1")
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default();
            self.status_picker_open = false;
        }
    }

    pub(crate) fn save_audience(&mut self) {
        if let Ok(raw) = serde_json::to_string(&self.status_audience)
            && self.store.save_setting("status_audience_v1", &raw).is_err()
        {
            self.notice_banner = Some("Could not save the status audience on this device.".into());
        }
    }

    pub(super) fn queue_status(&mut self, command: WaCommand) -> bool {
        if self.app_locked
            || self.link_status != LinkStatus::Connected
            || self.cmd_tx.try_send(command).is_err()
        {
            self.notice_banner = Some("Status not sent. Reconnect and try again.".into());
            return false;
        }
        true
    }

    pub(crate) fn revoke_status(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(recipients) = self.store.status_recipients(id) {
            self.queue_status(WaCommand::RevokeStatus {
                message_id: id.to_owned(),
                recipients,
            });
        } else {
            self.notice_banner =
                Some("Original recipients unavailable. Delete this status on your phone.".into());
        }
        cx.notify();
    }

    pub(crate) fn cancel_status_pick(&mut self) {
        self.status_pick_serial = self.status_pick_serial.wrapping_add(1);
        self.status_picking = false;
    }

    pub(crate) fn close_status(&mut self, cx: &mut Context<Self>) {
        self.cancel_audience();
        self.cancel_status_pick();
        self.selected_status_id = None;
        self.status_editing = false;
        self.status_attachment = None;
        self.story_fullscreen = false;
        self.story_video_player = None;
        self.story_audio = None;
        self.story_audio_pending = None;
        self.show_status_viewers = false;
        self.status_viewers.clear();
        self.status_reply_input
            .update(cx, |input, cx| input.clear(cx));
        cx.notify();
    }

    pub(super) fn expire_statuses(&mut self, cx: &mut Context<Self>) {
        let now = now_unix_secs();
        if self
            .status_updates
            .last()
            .is_none_or(|s| s.ts > now - 86_400)
        {
            return;
        }
        let _ = self.store.prune_expired_statuses(now);
        self.status_updates.retain(|s| {
            if s.ts > now - 86_400 {
                return true;
            }
            self.viewed_status_ids.remove(&s.id);
            self.liked_status_ids.remove(&s.id);
            self.status_downloads.remove(&s.id);
            false
        });
        if self.selected_status_id.is_some() && self.current_status().is_none() {
            self.close_status(cx);
        }
        self.refresh_status_counts();
        cx.notify();
    }

    pub(super) fn upsert_status(&mut self, mut st: StatusUpdateItem) {
        if let Some(i) = self.status_updates.iter().position(|s| s.id == st.id) {
            let old = self.status_updates.remove(i);
            if let (Some(new), Some(previous)) = (&mut st.media, old.media) {
                new.local_path = new.local_path.take().or(previous.local_path);
                new.thumb_path = new.thumb_path.take().or(previous.thumb_path);
                new.mime_type = new.mime_type.take().or(previous.mime_type);
            }
            st.background_argb = st.background_argb.or(old.background_argb);
        }
        let index = self.status_updates.partition_point(|old| old.ts > st.ts);
        self.status_updates.insert(index, st);
        self.refresh_status_counts();
    }

    pub(super) fn remove_status(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = self.store.delete_status_update(id);
        self.status_updates.retain(|s| s.id != id);
        self.viewed_status_ids.remove(id);
        self.liked_status_ids.remove(id);
        self.status_downloads.remove(id);
        if self.selected_status_id.as_deref() == Some(id) {
            self.close_status(cx);
        }
        self.refresh_status_counts();
        cx.notify();
    }

    pub(crate) fn status_displayed(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected_status_id.as_deref() != Some(id)
            || !self.status_ready()
            || !self.viewed_status_ids.insert(id.to_owned())
        {
            return;
        }
        let _ = self.store.mark_status_viewed(id);
        self.refresh_status_counts();
        if let Some(st) = self.current_status()
            && !self.is_own_jid(&st.sender_jid)
            && self.link_status == LinkStatus::Connected
        {
            self.send_cmd(WaCommand::VisibleReads {
                chat_jid: Jid::new("status@broadcast"),
                batch: vec![(id.to_owned(), st.ts, st.sender_jid.clone())],
                complete: false,
                self_only: !self.settings.read_receipts,
            });
        }
        cx.notify();
    }

    pub(crate) fn status_ready(&self) -> bool {
        if self.active_tab != SidebarTab::Status || self.app_locked || !self.window_active {
            return false;
        }
        let Some(st) = self.current_status() else {
            return false;
        };
        if st.ts <= now_unix_secs() - 86_400 {
            return false;
        }
        let Some(media) = &st.media else {
            return !(self.privacy_blur.enabled && self.privacy_blur.blur_messages);
        };
        if self.privacy_blur.enabled && self.privacy_blur.blur_media {
            return false;
        }
        match media.kind {
            MediaKind::Video | MediaKind::Gif => self
                .story_video_player
                .as_ref()
                .is_some_and(|v| v.id == st.id && v.current_handle().is_some()),
            MediaKind::Audio => self.story_audio.as_ref().is_some_and(|a| a.msg_id == st.id),
            _ => media
                .local_path
                .as_ref()
                .is_some_and(|p| self.media_images.contains_key(p)),
        }
    }

    pub(super) fn open_status_media(
        &mut self,
        id: String,
        path: PathBuf,
        kind: MediaKind,
        cx: &mut Context<Self>,
    ) {
        match kind {
            MediaKind::Video | MediaKind::Gif => {
                self.story_video_player = InlineVideoPlayer::open_with_audio(
                    id,
                    path,
                    false,
                    1080,
                    &self.settings.audio_output_device,
                    false,
                )
                .ok();
                if self.story_paused
                    && let Some(v) = self.story_video_player.as_mut()
                {
                    v.toggle_play();
                }
                self.ensure_motion_loop_if_needed(cx);
            }
            MediaKind::Audio => {
                self.story_audio_pending = Some(id.clone());
                let epoch = self.session_epoch;
                cx.spawn(async move |weak, cx| {
                    let decoded = cx
                        .background_executor()
                        .spawn(async move { audio_engine::decode_audio_file(&path) })
                        .await;
                    let _ = weak.update(cx, |app, cx| {
                        if app.story_audio_pending.as_ref() != Some(&id) {
                            return;
                        }
                        app.story_audio_pending = None;
                        cx.notify();
                        if app.selected_status_id.as_ref() != Some(&id)
                            || epoch != app.session_epoch
                            || app.active_tab != SidebarTab::Status
                            || app.app_locked
                            || !app.window_active
                            || (app.privacy_blur.enabled && app.privacy_blur.blur_media)
                        {
                            return;
                        }
                        app.story_audio = decoded
                            .and_then(|audio| {
                                ActiveAudioPlayer::start(
                                    id,
                                    audio,
                                    10,
                                    &app.settings.audio_output_device,
                                )
                            })
                            .ok();
                        if let Some(audio) = &app.story_audio {
                            audio.set_playing(!app.story_paused);
                        }
                    });
                })
                .detach();
            }
            _ => self.decode_image_async(path, Some(1080), cx),
        }
    }
}
