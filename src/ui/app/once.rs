use super::*;

// Separate from the lightbox and its shared cache, filmstrip, save and PiP actions.
pub(super) enum OnceMedia {
    Loading(u64),
    Photo(Arc<RenderImage>),
    Video(Box<InlineVideoPlayer>),
    Audio(ActiveAudioPlayer),
}

impl WaGpuiApp {
    pub(crate) fn open_once(&mut self, id: MessageId, cx: &mut Context<Self>) {
        if self.once_media.is_some() || self.app_locked || !self.window_active { return; }
        let Some(message) = self.messages.iter().find(|m| {
            m.id == id && m.rich.view_once && !m.deleted && !m.rich.view_once_opened
                && !m.rich.view_once_unavailable && m.direction == MessageDirection::Incoming
        }) else { return };
        let Some(media) = &message.media else { return };
        let Some(path) = media.local_path.clone() else {
            self.request_download_media(&id, cx);
            return;
        };
        let kind = media.kind;
        let chat = message.chat_jid.clone();
        self.once_serial = self.once_serial.wrapping_add(1);
        let serial = self.once_serial;
        self.lightbox_view = Default::default();
        self.once_media = Some(OnceMedia::Loading(serial));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let input = path.clone();
            let (photo, audio) = cx.background_executor().spawn(async move {
                match kind {
                    MediaKind::Image => (gpui_image::from_path(&input, Some(1600)), None),
                    MediaKind::Audio => (None, audio_engine::decode_audio_file(&input).ok()),
                    _ => (None, None),
                }
            }).await;
            let _ = weak.update(cx, |app, cx| {
                if !matches!(&app.once_media, Some(OnceMedia::Loading(n)) if *n == serial) { return; }
                app.once_media = None;
                cx.notify();
                if app.selected_jid.as_ref() != Some(&chat) || app.app_locked || !app.window_active
                    || app.active_tab != SidebarTab::Chats { return; }
                let Some(m) = app.messages.iter_mut().find(|m| {
                    m.id == id && m.rich.view_once && !m.deleted && !m.rich.view_once_opened
                        && !m.rich.view_once_unavailable
                        && m.media.as_ref().and_then(|a| a.local_path.as_ref()) == Some(&path)
                }) else { return };
                let device = &app.settings.audio_output_device;
                let session = match kind {
                    MediaKind::Image => photo.map(OnceMedia::Photo),
                    MediaKind::Video => InlineVideoPlayer::open_with_audio(
                        id.as_str().to_owned(), path, false, 1080, device, false,
                    ).ok().map(|v| OnceMedia::Video(Box::new(v))),
                    MediaKind::Audio => audio.and_then(|data| ActiveAudioPlayer::start(
                        id.as_str().to_owned(), data, 10, device,
                    ).ok()).map(OnceMedia::Audio),
                    _ => None,
                };
                let Some(session) = session else {
                    app.notice_banner = Some("Could not open this media.".into());
                    return;
                };
                let mut rich = m.rich.clone();
                rich.view_once_opened = true;
                if let Err(e) = app.store.update_message_rich(&id, &rich) {
                    app.notice_banner = Some(format!("Could not save opening status: {e}"));
                    return;
                }
                m.rich = rich;
                let sender_jid = Some(m.sender.clone());
                app.once_media = Some(session);
                app.send_cmd(WaCommand::MarkViewOnceOpened {
                    chat_jid: chat, message_id: id, sender_jid, played: kind != MediaKind::Image,
                });
                app.ensure_motion_loop_if_needed(cx);
            });
        }).detach();
    }

    pub(super) fn once_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let content = match &self.once_media {
            Some(OnceMedia::Photo(frame)) => Some(frame.clone()),
            Some(OnceMedia::Video(player)) => player.current_handle().cloned(),
            _ => None,
        };
        div()
            .id("once_view")
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .bg(gpui::rgb(0x080b0d))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .justify_center()
            .text_color(gpui::rgb(0xffffff))
            .child(if let Some(frame) = content {
                if matches!(self.once_media, Some(OnceMedia::Photo(_))) {
                    crate::ui::overlays::photo::render(frame, self.lightbox_view, cx)
                } else {
                    img(frame)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                }
            } else {
                div()
                    .child(match &self.once_media {
                        Some(OnceMedia::Audio(player)) if player.is_finished() => "Played",
                        Some(OnceMedia::Audio(_)) => "Voice message",
                        _ => "Opening…",
                    })
                    .into_any_element()
            })
            .child(
                div()
                    .id("close_once")
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .p(px(12.))
                    .rounded_full()
                    .bg(gpui::rgb(0x202c33))
                    .cursor_pointer()
                    .child(svg().path("icons/close.svg").size(px(20.)))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.once_media = None;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
