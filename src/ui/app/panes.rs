use super::*;

pub(super) struct Conversation {
    owner: gpui::WeakEntity<WaGpuiApp>,
    side: PaneId,
    width: f32,
    palette: Palette,
}

impl Render for Conversation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::profile::Timer::new("conversation_render");
        self.owner.update(cx, |app, cx| {
            app.render_conversation_pane(self.side, self.width, self.palette, cx)
        }).unwrap_or_else(|_| div().into_any_element())
    }
}

pub(super) struct Sidebar(pub(super) gpui::WeakEntity<WaGpuiApp>, pub(super) Palette);

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::profile::Timer::new("sidebar_render");
        self.0.update(cx, |app, cx| render_chat_list_pane(app, self.1, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub(super) struct Pane {
    pub(super) selected_jid: Option<Jid>,
    pub(super) messages: Vec<MessageRow>,
    pub(super) message_list_state: ListState,
    pub(super) composer_input: Entity<TextInput>,
    pub(super) reply_target: Option<ReplyQuote>,
    pub(super) active_group_info: Option<Arc<GroupInfoData>>,
    pub(super) active_group_join_requests: Vec<GroupJoinRequest>,
    pub(super) in_chat_search_input: Entity<TextInput>,
    pub(super) in_chat_date_input: Entity<TextInput>,
    pub(super) in_chat_search_filter: InChatSearchFilter,
    pub(super) in_chat_date_preset: InChatDatePreset,
    pub(super) in_chat_search_match_ix: usize,
    pub(super) multi_select_mode: bool,
    pub(super) selected_message_ids: HashSet<String>,
    pub(super) reads: reads::ReadWindow,
    pub(super) unread_divider_msg_id: Option<String>,
    pub(super) unread_divider_count: i64,
    pub(super) jumped_message_id: Option<String>,
    pub(super) last_typing_sent_at: i64,
    pub(super) smart_replies: Vec<SmartReplySuggestion>,
    pub(super) staged_files: Vec<StagedAttachment>,
    pub(super) media_caption_input: Entity<TextInput>,
    pub(super) media_composer_idx: usize,
    pub(super) staged_hd_default: bool,
    pub(super) show_media_composer: bool,
    pub(super) show_format_bar: bool,
    pub(super) voice_recorder: Option<NativeVoiceRecorder>,
    pub(super) hovered_header: bool,
    pub(super) show_attach_menu: bool,
    pub(super) show_picker: bool,
    pub(super) browser: StickerBrowser,
    pub(super) picker_mode: PickerMode,
    pub(super) viewport: Option<std::ops::Range<usize>>,
}

// Borrow the physical pane for the entire render, including deferred list rows.
pub(crate) struct PaneView<'a> {
    pub selected_jid: &'a Option<Jid>,
    pub messages: &'a Vec<MessageRow>,
    pub message_list_state: &'a ListState,
    pub viewport: &'a Option<std::ops::Range<usize>>,
    pub composer_input: &'a Entity<TextInput>,
    pub reply_target: &'a Option<ReplyQuote>,
    pub active_group_info: &'a Option<Arc<GroupInfoData>>,
    pub multi_select_mode: bool,
    pub selected_message_ids: &'a HashSet<String>,
    pub above_bottom: bool,
    pub more_recent: bool,
    pub read_generation: u64,
    pub unread_divider_msg_id: &'a Option<String>,
    pub unread_divider_count: i64,
    pub jumped_message_id: &'a Option<String>,
    pub smart_replies: &'a Vec<SmartReplySuggestion>,
    pub staged_files: &'a Vec<StagedAttachment>,
    pub staged_hd_default: bool,
    pub show_format_bar: bool,
    pub voice_recorder: &'a Option<NativeVoiceRecorder>,
    pub hovered_header: bool,
    pub show_attach_menu: bool,
    pub show_picker: bool,
    pub browser: &'a StickerBrowser,
    pub picker_mode: PickerMode,
}

impl WaGpuiApp {
    pub(crate) fn focused_side(&self) -> PaneId {
        if self.right_focused {
            PaneId::Secondary
        } else {
            PaneId::Primary
        }
    }

    pub(crate) fn pane_view(&self, side: PaneId) -> PaneView<'_> {
        let focused = side.is_focused(self.right_focused);
        macro_rules! field {
            ($name:ident) => {
                if focused {
                    &self.$name
                } else {
                    &self.other.$name
                }
            };
        }
        PaneView {
            selected_jid: field!(selected_jid),
            messages: field!(messages),
            message_list_state: field!(message_list_state),
            viewport: field!(viewport),
            composer_input: field!(composer_input),
            reply_target: field!(reply_target),
            active_group_info: field!(active_group_info),
            multi_select_mode: *field!(multi_select_mode),
            selected_message_ids: field!(selected_message_ids),
            above_bottom: field!(reads).above_bottom,
            more_recent: field!(reads).more_recent,
            read_generation: field!(reads).generation,
            unread_divider_msg_id: field!(unread_divider_msg_id),
            unread_divider_count: *field!(unread_divider_count),
            jumped_message_id: field!(jumped_message_id),
            smart_replies: field!(smart_replies),
            staged_files: field!(staged_files),
            staged_hd_default: *field!(staged_hd_default),
            show_format_bar: *field!(show_format_bar),
            voice_recorder: field!(voice_recorder),
            hovered_header: *field!(hovered_header),
            show_attach_menu: *field!(show_attach_menu),
            show_picker: *field!(show_picker),
            browser: field!(browser),
            picker_mode: *field!(picker_mode),
        }
    }

    pub(crate) fn focus_chat(&mut self, target: &Jid, cx: &mut Context<Self>) -> bool {
        if self.other.selected_jid.as_ref() == Some(target) {
            self.activate_other(cx);
        }
        self.selected_jid.as_ref() == Some(target)
    }

    pub(crate) fn invalidate_message(&self, id: &MessageId) {
        if let Some(ix) = self.messages.iter().position(|m| &m.id == id) {
            let anchor = self.message_list_state.logical_scroll_top();
            self.message_list_state.splice(ix..ix + 1, 1);
            if anchor.item_ix == ix {
                self.message_list_state.scroll_to(anchor);
            }
        }
    }

    fn save_before_leaving(&mut self, side: PaneId, cx: &mut Context<Self>) -> bool {
        let pane = self.pane_view(side);
        let Some(jid) = pane.selected_jid.clone() else {
            return true;
        };
        if pane.voice_recorder.is_some() || !pane.staged_files.is_empty() {
            self.notice_banner =
                Some("Finish the recording or clear staged attachments first.".into());
            cx.notify();
            return false;
        }
        let text = pane.composer_input.read(cx).value().to_owned();
        // Persist again on exit: a previous edit may have reached memory but not disk.
        if let Err(err) = self.store.save_draft(&jid, &text) {
            self.notice_banner = Some(format!("Could not save draft: {err}"));
            cx.notify();
            return false;
        }
        if text.is_empty() {
            self.drafts_by_jid.remove(jid.as_str());
        } else {
            self.drafts_by_jid.insert(jid.to_string(), text);
        }
        true
    }

    // Events and commands address the focused slot. Swap ownership, never clone a timeline.
    pub(super) fn swap_panes(&mut self) {
        std::mem::swap(&mut self.selected_jid, &mut self.other.selected_jid);
        std::mem::swap(&mut self.reads, &mut self.other.reads);
        std::mem::swap(&mut self.messages, &mut self.other.messages);
        std::mem::swap(
            &mut self.message_list_state,
            &mut self.other.message_list_state,
        );
        std::mem::swap(&mut self.composer_input, &mut self.other.composer_input);
        std::mem::swap(&mut self.reply_target, &mut self.other.reply_target);
        std::mem::swap(
            &mut self.active_group_info,
            &mut self.other.active_group_info,
        );
        std::mem::swap(
            &mut self.active_group_join_requests,
            &mut self.other.active_group_join_requests,
        );
        std::mem::swap(
            &mut self.in_chat_search_input,
            &mut self.other.in_chat_search_input,
        );
        std::mem::swap(
            &mut self.in_chat_date_input,
            &mut self.other.in_chat_date_input,
        );
        std::mem::swap(
            &mut self.in_chat_search_filter,
            &mut self.other.in_chat_search_filter,
        );
        std::mem::swap(
            &mut self.in_chat_date_preset,
            &mut self.other.in_chat_date_preset,
        );
        std::mem::swap(
            &mut self.in_chat_search_match_ix,
            &mut self.other.in_chat_search_match_ix,
        );
        std::mem::swap(
            &mut self.multi_select_mode,
            &mut self.other.multi_select_mode,
        );
        std::mem::swap(
            &mut self.selected_message_ids,
            &mut self.other.selected_message_ids,
        );
        std::mem::swap(
            &mut self.unread_divider_msg_id,
            &mut self.other.unread_divider_msg_id,
        );
        std::mem::swap(
            &mut self.unread_divider_count,
            &mut self.other.unread_divider_count,
        );
        std::mem::swap(
            &mut self.jumped_message_id,
            &mut self.other.jumped_message_id,
        );
        std::mem::swap(
            &mut self.last_typing_sent_at,
            &mut self.other.last_typing_sent_at,
        );
        std::mem::swap(&mut self.smart_replies, &mut self.other.smart_replies);
        std::mem::swap(&mut self.staged_files, &mut self.other.staged_files);
        std::mem::swap(
            &mut self.media_caption_input,
            &mut self.other.media_caption_input,
        );
        std::mem::swap(
            &mut self.media_composer_idx,
            &mut self.other.media_composer_idx,
        );
        std::mem::swap(
            &mut self.staged_hd_default,
            &mut self.other.staged_hd_default,
        );
        std::mem::swap(
            &mut self.show_media_composer,
            &mut self.other.show_media_composer,
        );
        std::mem::swap(&mut self.show_format_bar, &mut self.other.show_format_bar);
        std::mem::swap(&mut self.voice_recorder, &mut self.other.voice_recorder);
        std::mem::swap(&mut self.hovered_header, &mut self.other.hovered_header);
        std::mem::swap(&mut self.show_attach_menu, &mut self.other.show_attach_menu);
        std::mem::swap(&mut self.show_picker, &mut self.other.show_picker);
        std::mem::swap(&mut self.browser, &mut self.other.browser);
        std::mem::swap(&mut self.picker_mode, &mut self.other.picker_mode);
        std::mem::swap(&mut self.viewport, &mut self.other.viewport);
        self.right_focused = !self.right_focused;
    }
    pub fn right_jid(&self) -> Option<&Jid> {
        if self.right_focused {
            self.selected_jid.as_ref()
        } else {
            self.other.selected_jid.as_ref()
        }
    }
    pub(super) fn activate_other(&mut self, cx: &mut Context<Self>) {
        if self.other.selected_jid.is_none() {
            return;
        }
        self.stop_typing();
        self.once_media = None;
        self.pending_document = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.swap_panes();
        self.context_menu = None;
        self.message_actions_target = None;
        self.show_header_menu = false;
        self.inspected_contact_jid = None;
        self.right_drawer = RightDrawerMode::Closed;
        if self.compact_split {
            self.resume_visible_chats(cx);
        }
        cx.notify();
    }
    pub fn open_chat(
        &mut self,
        jid: Jid,
        split: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _timer = crate::profile::Timer::new("select_chat");
        self.active_tab = SidebarTab::Chats;
        self.picking_split = false;
        self.show_narrow_sidebar = false;
        if self.other.selected_jid.as_ref() == Some(&jid) {
            self.activate_other(cx);
        }
        if self.selected_jid.as_ref() == Some(&jid) {
            self.directory.open = false;
            if split && self.other.selected_jid.is_none() && self.settings.split_pane_enabled {
                self.picking_split = true;
                window.focus(&self.search_input.read(cx).focus_handle(cx));
                cx.notify();
                return;
            }
            self.resume_visible_chats(cx);
            window.focus(&self.composer_input.read(cx).focus_handle(cx));
            cx.notify();
            return;
        }
        if split && !self.settings.split_pane_enabled {
            self.notice_banner =
                Some("Enable Split-Pane Multi-Chat in Power Features first.".into());
            cx.notify();
            return;
        }
        let side = if split && self.selected_jid.is_some() {
            PaneId::Secondary
        } else {
            PaneId::Primary
        };
        if !self.save_before_leaving(side, cx) {
            return;
        }
        let changing = !side.is_focused(self.right_focused);
        match self.store.load_messages(&jid, MESSAGE_PAGE_SIZE) {
            Ok(rows) => {
                if changing {
                    self.swap_panes();
                }
                self.right_drawer = RightDrawerMode::Closed;
                self.directory.open = false;
                self.load_chat(jid, rows, cx);
                if split && side == PaneId::Primary {
                    self.picking_split = true;
                    self.notice_banner =
                        Some("First chat opened. Choose a second chat to split.".into());
                }
                window.focus(&self.composer_input.read(cx).focus_handle(cx));
            }
            Err(e) => {
                self.notice_banner = Some(format!("Could not open conversation: {e}"));
                cx.notify();
            }
        }
    }
    pub(crate) fn close_active_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_typing();
        self.once_media = None;
        if self.other.selected_jid.is_some() {
            // Promote the remaining chat without copying or reloading its timeline.
            if self.close_side(self.focused_side(), cx) {
                window.focus(&self.composer_input.read(cx).focus_handle(cx));
            }
            return;
        }
        if !self.save_before_leaving(self.focused_side(), cx) {
            return;
        }
        if let Some(jid) = self.selected_jid.take()
            && !jid.as_str().ends_with("@g.us")
        {
            self.send_cmd(WaCommand::UnsubscribePresence {
                jid: jid.to_string(),
            });
        }
        self.composer_input.update(cx, |i, cx| i.clear(cx));
        self.reads = Default::default();
        self.messages.clear();
        self.message_list_state.reset(0);
        self.viewport = None;
        self.active_group_info = None;
        self.show_picker = false;
        self.show_attach_menu = false;
        self.context_menu = None;
        self.show_header_menu = false;
        self.right_drawer = RightDrawerMode::Closed;
        self.picking_split = false;
        self.hydrate_visible_chat_media_and_mentions(cx);
        cx.notify();
    }

    pub fn close_split(&mut self, cx: &mut Context<Self>) -> bool {
        self.close_side(PaneId::Secondary, cx)
    }

    fn close_side(&mut self, side: PaneId, cx: &mut Context<Self>) -> bool {
        if !self.save_before_leaving(side, cx) {
            return false;
        }
        if side.is_focused(self.right_focused) {
            self.swap_panes();
        }
        self.right_focused = false;
        if let Some(jid) = self.other.selected_jid.take() {
            if !jid.as_str().ends_with("@g.us") {
                self.send_cmd(WaCommand::UnsubscribePresence {
                    jid: jid.to_string(),
                });
            }
            self.other.reads = Default::default();
            self.other.messages.clear();
            self.other.message_list_state.reset(0);
            self.other.composer_input.update(cx, |i, cx| i.clear(cx));
            self.other.reply_target = None;
            self.other.active_group_info = None;
            self.other.viewport = None;
            self.other.show_picker = false;
            self.other.show_attach_menu = false;
            self.other.selected_message_ids.clear();
            self.other.smart_replies.clear();
            self.other.show_media_composer = false;
            self.other
                .media_caption_input
                .update(cx, |i, cx| i.clear(cx));
            self.other.media_composer_idx = 0;
            self.other.hovered_header = false;
        }
        self.picking_split = false;
        self.sticker_preview = None;
        self.compact_split = false;
        self.context_menu = None;
        self.message_actions_target = None;
        self.show_header_menu = false;
        self.inspected_contact_jid = None;
        self.right_drawer = RightDrawerMode::Closed;
        self.hydrate_visible_chat_media_and_mentions(cx);
        cx.notify();
        true
    }

    pub(super) fn prepend_older(&mut self, other: bool, jid: &Jid) -> bool {
        let (viewport, messages, list) = if other {
            (
                &mut self.other.viewport,
                &mut self.other.messages,
                &self.other.message_list_state,
            )
        } else {
            (
                &mut self.viewport,
                &mut self.messages,
                &self.message_list_state,
            )
        };
        let Some(first) = messages.first() else {
            return false;
        };
        match self
            .store
            .load_messages_before(jid, first, MESSAGE_PAGE_SIZE)
        {
            Ok(mut older) if !older.is_empty() => {
                let count = older.len();
                older.append(messages);
                *messages = older;
                // Splicing before the anchor preserves its pixel offset, even
                // if it is halfway through a tall expanded message.
                list.splice(0..0, count);
                if let Some(range) = viewport {
                    range.start += count;
                    range.end += count;
                }
                true
            }
            Err(e) => {
                self.notice_banner = Some(format!("Could not load earlier messages: {e}"));
                true
            }
            _ => false,
        }
    }

    fn divider(&self, split: bool, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(if split {
                "chat_divider"
            } else {
                "sidebar_divider"
            })
            .w(px(5.))
            .h_full()
            .flex_shrink_0()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .bg(pal.bg_app)
            .hover(|s| s.bg(pal.accent_dim))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, _| this.resizing = Some(split)),
            )
            .into_any_element()
    }
    fn sidebar_surface(&mut self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let surface = self.sidebar_surface.get_or_insert_with(|| cx.new(|cx| {
            cx.observe(&owner, |_, _, cx| cx.notify()).detach();
            Sidebar(owner.downgrade(), pal)
        }));
        surface.update(cx, |surface, _| surface.1 = pal);
        gpui::AnyView::from(surface.clone()).cached(gpui::StyleRefinement::default()
            .w(px(self.settings.sidebar_width as f32)).h_full().flex_shrink_0()).into_any_element()
    }

    fn pane_element(
        &mut self,
        width: f32,
        side: PaneId,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = side.is_focused(self.right_focused);
        let target = self.pane_view(side).selected_jid.clone();
        let owner = cx.entity();
        let slot = usize::from(side == PaneId::Secondary);
        let surface = self.pane_surfaces[slot].get_or_insert_with(|| cx.new(|cx| {
            cx.observe(&owner, |_, _, cx| cx.notify()).detach();
            Conversation { owner: owner.downgrade(), side, width, palette: pal }
        }));
        surface.update(cx, |view, cx| {
            if view.width != width {
                view.width = width;
                cx.notify();
            }
            view.palette = pal;
        });
        let content = gpui::AnyView::from(surface.clone())
            .cached(gpui::StyleRefinement::default().w(px(width)).h_full());
        div()
            .flex_shrink_0()
            .min_h_0()
            .id(if side == PaneId::Secondary {
                "right_pane"
            } else {
                "left_pane"
            })
            .flex()
            .min_w_0()
            .w(px(width))
            .h_full()
            .overflow_hidden()
            .when(self.other.selected_jid.is_some(), |d| {
                d.border_t_2().border_color(if focused {
                    pal.accent
                } else {
                    pal.border_hairline
                })
            })
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                if target.is_some() && this.other.selected_jid == target {
                    this.activate_other(cx);
                }
            }))
            .child(content)
            .into_any_element()
    }
    pub(super) fn render_chats(
        &mut self,
        pal: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let split = self.other.selected_jid.is_some();
        let drawer = self.right_drawer != RightDrawerMode::Closed;
        let layout = ChatLayout::new(
            f32::from(window.viewport_size().width),
            self.settings.sidebar_width as f32,
            split,
            drawer,
            self.split_ratio,
        );
        self.drawer_covers_chat = drawer && !layout.drawer_inline;
        let sidebar = layout.sidebar;
        if sidebar {
            self.show_narrow_sidebar = false;
        }
        let available = layout.width;
        let offset = layout.offset;
        let compact = split && layout.pair.is_none();
        if compact != self.compact_split {
            self.compact_split = compact;
            cx.defer_in(window, |app, _, cx| app.resume_visible_chats(cx));
        }
        let show_chat_button = !sidebar && layout.pair.is_some();
        let mut row = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .on_mouse_move(
                cx.listener(move |this, ev: &gpui::MouseMoveEvent, window, cx| {
                    if let Some(split) = this.resizing {
                        if ev.pressed_button != Some(gpui::MouseButton::Left) {
                            this.resizing = None;
                            return;
                        }
                        let x = f32::from(ev.position.x) - RAIL;
                        if split {
                            this.split_ratio = ((x - offset - DIVIDER / 2.)
                                / (available - DIVIDER).max(1.))
                            .clamp(0., 1.);
                        } else {
                            this.settings.sidebar_width = x.clamp(280., 520.) as u16;
                        }
                        window.prevent_default();
                        cx.notify();
                    }
                }),
            )
            .capture_any_mouse_up(cx.listener(|this, _, _, _| {
                if this.resizing.take() == Some(false) {
                    let _ = this
                        .store
                        .save_setting("sidebar_width", &this.settings.sidebar_width.to_string());
                }
            }));
        if sidebar {
            let content = if self.directory.open {
                self.render_directory(self.settings.sidebar_width as f32, pal, cx)
            } else {
                self.sidebar_surface(pal, cx)
            };
            row = row
                .child(content)
                .child(self.divider(false, pal, cx));
        }
        if let Some((left_width, right_width)) = layout.pair {
            let left = self.pane_element(left_width, PaneId::Primary, pal, cx);
            let right = self.pane_element(right_width, PaneId::Secondary, pal, cx);
            row = row
                .child(left)
                .child(self.divider(true, pal, cx))
                .child(right);
        } else {
            let mut col = div().flex().flex_col().flex_1().min_w_0().h_full();
            if compact || !sidebar {
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(18.))
                        .px(px(12.))
                        .py(px(6.))
                        .text_color(pal.accent)
                        .text_size(px(13.))
                        .when(!sidebar, |d| {
                            d.child(
                                div()
                                    .id("show_chats")
                                    .cursor_pointer()
                                    .child("Chats")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_narrow_sidebar = true;
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(compact, |d| {
                            d.child(
                                div()
                                    .id("swap_compact")
                                    .cursor_pointer()
                                    .child(if self.right_focused {
                                        "Chat 2 of 2 · Switch to first"
                                    } else {
                                        "Chat 1 of 2 · Switch to second"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.activate_other(cx);
                                        window
                                            .focus(&this.composer_input.read(cx).focus_handle(cx));
                                    })),
                            )
                        }),
                );
            }
            row = row.child(col.child(
                div().flex_1().min_h_0().w_full()
                    .child(self.pane_element(available, self.focused_side(), pal, cx)),
            ));
        }
        if show_chat_button {
            row = row.child(
                div()
                    .id("split_chats")
                    .absolute()
                    .top(px(65.))
                    .left(px(6.))
                    .rounded(px(12.))
                    .px(px(10.))
                    .py(px(5.))
                    .bg(pal.bg_popover)
                    .shadow_sm()
                    .text_size(px(12.))
                    .text_color(pal.accent)
                    .cursor_pointer()
                    .child("Chats")
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.show_narrow_sidebar = true;
                        cx.notify();
                    })),
            );
        }
        if !sidebar
            && (self.directory.open || self.show_narrow_sidebar || self.picking_split || self.selected_jid.is_none())
        {
            let width = (self.settings.sidebar_width as f32)
                .min((f32::from(window.viewport_size().width) - RAIL).max(1.));
            let content = if self.directory.open {
                self.render_directory(width, pal, cx)
            } else {
                self.sidebar_surface(pal, cx)
            };
            row = row.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.show_narrow_sidebar = false;
                            this.directory.open = false;
                            this.picking_split = false;
                            this.resume_visible_chats(cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .h_full()
                            .w(px(width))
                            .occlude()
                            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                            .child(content),
                    ),
            );
        }
        if drawer {
            let content = canvas_fx::slide_in_right_drawer(
                "right_drawer_slide",
                render_right_drawer(self, pal, window, cx),
                380.,
                self.settings.reduced_motion,
            );
            row = if layout.drawer_inline {
                row.child(content)
            } else {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h_full()
                        .occlude()
                        .child(content),
                )
            };
        }
        row.into_any_element()
    }
}
