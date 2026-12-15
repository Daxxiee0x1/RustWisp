use super::*;
use crate::runtime::normalize_phone;
use gpui::rgb;

const SEARCH: &str = "Search name, number or @username";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Browse, Dial, Save }

#[derive(Clone)]
enum Entry {
    Group,
    Save,
    Broadcast,
    Join,
    Lookup,
    Person { jid: String, name: String, heading: Option<String>, own: bool },
}

impl Entry {
    fn height(&self) -> f32 {
        match self {
            Self::Person { heading, own, .. } => 65. + if heading.is_some() { 64. } else if *own { 8. } else { 0. },
            _ => 57.,
        }
    }
}

pub(super) struct Directory {
    pub(super) open: bool,
    pub(super) dirty: bool,
    mode: Mode,
    search: Entity<TextInput>,
    name: Entity<TextInput>,
    list: ListState,
    entries: Vec<Entry>,
    offsets: Vec<f32>,
    scroll_drag: Option<(f32, f32)>,
    cursor: Option<usize>,
    pending: Option<String>,
    result: Option<(String, String)>,
    error: Option<&'static str>,
    about_requested: Requests,
}

impl Directory {
    pub(super) fn new(search: Entity<TextInput>, name: Entity<TextInput>, cx: &mut Context<WaGpuiApp>) -> Self {
        cx.subscribe(&search, |app, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Changed(_)) {
                app.directory.reset();
                cx.notify();
            }
        }).detach();
        Self {
            open: false, dirty: true, mode: Mode::Browse, search, name,
            entries: Vec::new(), offsets: Vec::new(), scroll_drag: None, cursor: None,
            list: ListState::new(0, ListAlignment::Top, px(100.)),
            pending: None, result: None, error: None,
            about_requested: Requests::default(),
        }
    }

    fn reset(&mut self) {
        self.dirty = true;
        self.scroll_drag = None;
        self.cursor = None;
        self.pending = None;
        self.result = None;
        self.error = None;
        self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) });
    }

    fn drag_scroll(&self, pointer: f32) {
        let Some((start, offset)) = self.scroll_drag else { return; };
        let height = f32::from(self.list.viewport_bounds().size.height);
        let total = self.offsets.last().copied().unwrap_or_default();
        if total <= height || height <= 22. { return; }
        let travel = height - (height * height / total).max(22.);
        let y = (offset + (pointer - start) * (total - height) / travel).clamp(0., total - height);
        let item_ix = self.offsets.partition_point(|&top| top <= y).saturating_sub(1);
        self.list.scroll_to(gpui::ListOffset {
            item_ix,
            offset_in_item: px(y - self.offsets[item_ix]),
        });
    }

    pub(super) fn finish_lookup(&mut self, key: &str, jid: Option<String>, label: String) -> bool {
        if !self.open { return false; }
        if self.pending.as_deref() != Some(key) { return true; }
        self.pending = None;
        self.result = jid.map(|j| (j, label));
        self.error = self.result.is_none().then_some("No account found. Check the number or username.");
        self.cursor = None;
        self.dirty = true;
        true
    }
}

impl WaGpuiApp {
    fn hydrate_directory(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if !self.directory.open || self.active_tab != SidebarTab::Chats || self.app_locked
            || !self.window_active || self.link_status != LinkStatus::Connected { return; }
        let mut about = Vec::new();
        if !(self.privacy_blur.enabled && self.privacy_blur.blur_contacts) {
            for jid in &ids {
                if !self.is_own_jid(jid) && !self.user_about_by_jid.contains_key(jid)
                    && self.directory.about_requested.insert(jid.clone())
                {
                    about.push(jid.clone());
                }
            }
        }
        self.queue_visible_avatars(ids, cx);
        if !about.is_empty() {
            self.send_cmd(WaCommand::FetchUserInfo { jids: about });
        }
    }

    pub(crate) fn open_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_locked || self.inline_modal != InlineModal::None { return; }
        self.active_tab = SidebarTab::Chats;
        self.directory.open = true;
        self.show_chat_menu = false;
        self.show_narrow_sidebar = true;
        self.directory_mode(Mode::Browse, window, cx);
    }

    fn directory_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let d = &mut self.directory;
        d.mode = mode;
        d.reset();
        d.search.update(cx, |input, cx| {
            input.clear(cx);
            input.set_placeholder(if mode == Mode::Browse { SEARCH } else { "Phone with country code" }, cx);
        });
        d.name.update(cx, |input, cx| input.clear(cx));
        window.focus(&d.search.read(cx).focus_handle(cx));
        cx.notify();
    }

    pub(super) fn directory_back(&mut self, escape: bool, window: &mut Window, cx: &mut Context<Self>) {
        if escape && !self.directory.search.read(cx).value().is_empty() {
            self.directory.search.update(cx, |input, cx| input.clear(cx));
            self.directory.reset();
            window.focus(&self.directory.search.read(cx).focus_handle(cx));
        } else if self.directory.mode != Mode::Browse {
            self.directory_mode(Mode::Browse, window, cx);
        } else {
            self.directory.open = false;
            self.directory.reset();
            window.focus(&self.search_input.read(cx).focus_handle(cx));
        }
        cx.notify();
    }

    fn directory_entries(&mut self, cx: &App) {
        if !self.directory.dirty { return; }
        let d = &mut self.directory;
        d.dirty = false;
        let query = d.search.read(cx).value().trim();
        let phone = normalize_phone(query);
        let mut rows = Vec::new();
        if d.mode == Mode::Browse && query.is_empty() {
            rows.extend([Entry::Group, Entry::Save]);
            if self.account_kind.is_business() { rows.push(Entry::Broadcast); }
        }
        if d.mode == Mode::Browse {
            let own = self.own_jid.as_ref().or(self.own_lid.as_ref());
            if let Some(jid) = own {
                let name = self.own_username.as_deref().filter(|v| !v.is_empty())
                    .map(|v| format!("@{}", v.trim_start_matches('@')))
                    .or_else(|| (!self.own_push_name.is_empty() && self.own_push_name != "Me").then(|| self.own_push_name.clone()))
                    .unwrap_or_else(|| if jid.ends_with("@lid") { "My account".into() } else { formatting::format_jid_human(jid) });
                if format!("{name} (You)").to_lowercase().contains(&query.to_lowercase())
                    || (!phone.is_empty() && !jid.ends_with("@lid") && jid.starts_with(&phone)) {
                    let user = formatting::strip_jid_user(jid);
                    let domain = if jid.ends_with("@lid") { "lid" } else { "s.whatsapp.net" };
                    rows.push(Entry::Person { jid: format!("{user}@{domain}"), name: format!("{name} (You)"), heading: None, own: true });
                }
            }
            let contacts = self.contact_index.search(&self.contact_records, query, &phone);
            let mut previous = String::new();
            for (name, jid) in contacts.iter() {
                let own = if jid.ends_with("@lid") { &self.own_lid } else { &self.own_jid };
                if own.as_deref().is_some_and(|v| formatting::strip_jid_user(v) == formatting::strip_jid_user(jid)) { continue; }
                let letter = name.trim_start_matches('@').chars().next().filter(|c| c.is_alphabetic())
                    .map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "#".into());
                let heading = (letter != previous).then(|| letter.clone());
                previous = letter;
                rows.push(Entry::Person { jid: jid.clone(), name: name.clone(), heading, own: false });
            }
        }
        if let Some((jid, name)) = &d.result {
            if !rows.iter().any(|row| matches!(row, Entry::Person {jid: j, ..} if j == jid)) {
                rows.insert(0, Entry::Person { jid: jid.clone(), name: name.clone(), heading: None, own: false });
            }
        } else if d.mode == Mode::Dial || (d.mode == Mode::Browse &&
            ((6..=15).contains(&phone.len()) || (query.starts_with('@') && query.len() > 1))) {
            rows.push(Entry::Lookup);
        }
        if d.mode == Mode::Browse && query.is_empty() { rows.push(Entry::Join); }
        let anchor = d.list.logical_scroll_top();
        d.list.reset(rows.len());
        if anchor.item_ix < rows.len() { d.list.scroll_to(anchor); }
        d.cursor = d.cursor.filter(|&ix| ix < rows.len());
        d.offsets.clear();
        d.offsets.push(0.);
        for row in &rows {
            d.offsets.push(d.offsets.last().copied().unwrap_or_default() + row.height());
        }
        d.entries = rows;
    }

    fn directory_activate(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry {
            Entry::Person { jid, .. } => {
                self.open_dm_chat(&jid, window, cx);
                if self.selected_jid.as_ref().is_some_and(|j| j.as_str() == jid) {
                    self.directory.open = false;
                    self.directory.pending = None;
                }
            }
            Entry::Save => self.directory_mode(Mode::Save, window, cx),
            Entry::Broadcast => {
                if self.account_kind.is_business() {
                    self.directory.open = false;
                    self.active_tab = SidebarTab::Broadcast;
                    window.focus(&self.broadcast_input.read(cx).focus_handle(cx));
                }
            }
            Entry::Group | Entry::Join => {
                self.open_modal(if matches!(entry, Entry::Group) { InlineModal::NewGroup } else { InlineModal::JoinGroup }, cx);
                window.focus(&self.modal_input_a.read(cx).focus_handle(cx));
            }
            Entry::Lookup => {
                let raw = self.directory.search.read(cx).value().trim();
                let phone = normalize_phone(raw);
                let (key, command) = if let Some(user) = raw.strip_prefix('@').filter(|u| !u.is_empty()) {
                    (raw.to_lowercase(), WaCommand::LookupUsername { username: user.to_lowercase() })
                } else if (6..=15).contains(&phone.len()) {
                    (phone.clone(), WaCommand::CheckPhoneOnWhatsApp { phone })
                } else {
                    self.directory.error = Some("Enter a phone number with its country code.");
                    cx.notify();
                    return;
                };
                if self.directory.pending.is_some() { return; }
                self.directory.error = None;
                if self.cmd_tx.try_send(command).is_ok() {
                    self.directory.pending = Some(key.clone());
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor().timer(Duration::from_secs(20)).await;
                        let _ = weak.update(cx, |this, cx| {
                            if this.directory.pending.as_ref() == Some(&key) {
                                this.directory.pending = None;
                                this.directory.error = Some("Lookup timed out. Try again.");
                                cx.notify();
                            }
                        });
                    }).detach();
                } else { self.directory.error = Some("Connection unavailable. Try again."); }
            }
        }
        cx.notify();
    }

    fn directory_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.directory.mode == Mode::Save {
            let phone = normalize_phone(self.directory.search.read(cx).value());
            let full_name = self.directory.name.read(cx).value().trim().to_owned();
            if !(6..=15).contains(&phone.len()) || full_name.is_empty() {
                self.directory.error = Some("Enter a name and phone number with country code.");
            } else if self.cmd_tx.try_send(WaCommand::SaveContact {
                jid: format!("{phone}@s.whatsapp.net"), full_name,
            }).is_ok() {
                self.directory_mode(Mode::Browse, window, cx);
            } else { self.directory.error = Some("Could not queue contact. Try again."); }
            cx.notify();
            return;
        }
        self.directory_entries(cx);
        if self.directory.cursor.is_none() && self.directory.mode == Mode::Browse
            && self.directory.search.read(cx).value().trim().is_empty() {
            return;
        }
        let ix = self.directory.cursor.unwrap_or(0);
        if let Some(entry) = self.directory.entries.get(ix).cloned() {
            self.directory_activate(entry, window, cx);
        }
    }

    fn directory_row(&self, ix: usize, width: f32, pal: Palette, cx: &Context<Self>) -> AnyElement {
        let Some(item) = self.directory.entries.get(ix) else { return div().into_any_element(); };
        let private = self.privacy_blur.enabled && self.privacy_blur.blur_contacts;
        let selected = self.directory.cursor == Some(ix);
        let mut root = div().flex().flex_col().w(px(width)).h(px(item.height()));
        let (key, image, label, detail) = if let Entry::Person { jid, name, heading, own } = item {
            if *own { root = root.pt(px(8.)); }
            if let Some(letter) = heading {
                root = root.child(div().flex().items_center().h(px(64.)).pl(px(15.))
                    .text_size(px(13.)).text_color(pal.text_secondary)
                    .child(if private { String::new() } else { letter.clone() }));
            }
            let avatar = if self.privacy_blur.enabled && self.privacy_blur.blur_profile_pics {
                self.lookup_blurred_avatar(jid)
            } else { self.lookup_avatar(jid) };
            let image = if let Some(image) = avatar {
                img(image).size(px(43.)).rounded_full().object_fit(ObjectFit::Cover).into_any_element()
            } else { super::person_avatar(jid, 43., pal) };
            let detail = if *own { Some("Message yourself".to_owned()) } else if private { None } else {
                self.user_about_by_jid.get(jid).filter(|v| !v.trim().is_empty()).cloned()
            };
            (jid.clone(), image, if private { "Contact".into() } else { name.clone() }, detail)
        } else {
            let (icon, label) = match item {
                Entry::Group => ("icons/communities.svg", "New group"),
                Entry::Save => ("icons/user_plus.svg", "New contact"),
                Entry::Broadcast => ("icons/broadcast.svg", "New business broadcast"),
                Entry::Join => ("icons/link_chain.svg", "Join via link"),
                _ => ("icons/search.svg", if self.directory.pending.is_some() { "Searching…" } else { "Find on WhatsApp" }),
            };
            let image = div().size(px(43.)).rounded_full().bg(if pal.is_dark { rgb(0xfafafa) } else { pal.accent })
                .flex().items_center().justify_center().child(svg().path(icon).size(px(23.))
                .text_color(if pal.is_dark { rgb(0x101010) } else { pal.on_accent })).into_any_element();
            (label.to_owned(), image, label.to_owned(), None)
        };
        let action = item.clone();
        let is_person = matches!(item, Entry::Person { .. });
        root.child(div().id(SharedString::from(format!("new_chat_{key}")))
            .w(px(width)).h(px(if is_person { 65. } else { 57. })).flex_shrink_0()
            .flex().items_center().px(px(12.)).gap(px(15.)).cursor_pointer()
            .when(selected, |d| d.bg(pal.bg_hover)).hover(|s| s.bg(pal.bg_hover))
            .on_click(cx.listener(move |app, _, window, cx| app.directory_activate(action.clone(), window, cx)))
            .child(div().size(px(43.)).flex_shrink_0().child(image))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                .child(div().truncate().text_color(pal.text_primary).text_size(px(14.5)).line_height(px(20.)).child(label))
                .when_some(detail, |d, detail| {
                    let rtl = detail.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}'));
                    d.child(div().truncate().text_color(pal.text_secondary).text_size(px(12.5)).line_height(px(18.))
                        .when(rtl, |s| s.text_right()).child(detail))
                }))
            .when(matches!(item, Entry::Broadcast), |d| d.child(div().size(px(7.)).mr(px(29.)).rounded_full().bg(pal.accent))))
            .into_any_element()
    }

    pub(super) fn render_directory(&mut self, width: f32, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        self.directory_entries(cx);
        let pal = pal.directory();
        let mode = self.directory.mode;
        let title = match mode { Mode::Browse => "New chat", Mode::Dial => "Phone number", Mode::Save => "New contact" };
        let mut panel = div().id("new_chat_directory").flex().flex_col().w(px(width)).flex_shrink_0()
            .h_full().bg(pal.bg_list).text_color(pal.text_primary).overflow_hidden()
            .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(gpui::MouseButton::Left) {
                    app.directory.scroll_drag = None;
                } else if app.directory.scroll_drag.is_some() {
                    app.directory.drag_scroll(f32::from(ev.position.y));
                    cx.notify();
                }
            }))
            .capture_any_mouse_up(cx.listener(|app, _, _, _| app.directory.scroll_drag = None))
            .capture_action(cx.listener(|app, _: &crate::ui::text_input::Submit, window, cx| {
                cx.stop_propagation();
                app.directory_submit(window, cx);
            }))
            .on_key_down(cx.listener(|app, ev: &gpui::KeyDownEvent, _, cx| {
                let d = &mut app.directory;
                if d.entries.is_empty() { return; }
                let last = d.entries.len() - 1;
                let ix = match ev.keystroke.key.as_str() {
                    "down" => d.cursor.map_or(0, |i| (i + 1).min(last)),
                    "up" => d.cursor.map_or(0, |i| i.saturating_sub(1)),
                    _ => return,
                };
                cx.stop_propagation();
                d.cursor = Some(ix);
                d.list.scroll_to_reveal_item(ix);
                cx.notify();
            }))
            .child(div().h(px(51.)).flex_shrink_0().px(px(10.)).flex().items_center().gap(px(14.))
                .child(div().id("directory_back").cursor_pointer().size(px(20.))
                    .on_click(cx.listener(|app, _, window, cx| app.directory_back(false, window, cx)))
                    .child(svg().path("icons/back.svg").size(px(19.)).text_color(pal.text_primary)))
                .child(div().flex_1().text_size(px(14.5)).font_weight(gpui::FontWeight::MEDIUM).child(title))
                .when(mode == Mode::Browse, |d| d.child(div().id("dial_pad").cursor_pointer().p(px(5.)).rounded_full()
                    .hover(|s| s.bg(pal.bg_hover)).on_click(cx.listener(|app, _, window, cx| app.directory_mode(Mode::Dial, window, cx)))
                    .child(svg().path("icons/dial_pad.svg").size(px(20.)).text_color(pal.text_primary)))))
            .child(div().flex().items_center().flex_shrink_0().gap(px(12.)).h(px(37.)).mx(px(10.)).mt(px(4.)).mb(px(14.))
                .px(px(14.)).bg(pal.bg_chrome).rounded_full()
                .child(svg().path(if mode == Mode::Browse { "icons/search.svg" } else { "icons/calls.svg" })
                    .size(px(15.)).text_color(pal.text_secondary))
                .child(div().min_w_0().flex_1().overflow_hidden().child(self.directory.search.clone()))
                .when(!self.directory.search.read(cx).value().is_empty(), |d| d.child(div().id("clear_directory").cursor_pointer()
                    .on_click(cx.listener(|app, _, window, cx| app.directory_back(true, window, cx)))
                    .child(svg().path("icons/close.svg").size(px(16.)).text_color(pal.text_secondary)))));
        if let Some(error) = self.directory.error {
            panel = panel.child(div().px(px(14.)).text_size(px(13.)).text_color(pal.danger).child(error));
        }
        if mode == Mode::Save {
            return panel.child(div().flex().items_center().h(px(38.)).mx(px(10.)).px(px(16.)).rounded_full().bg(pal.bg_chrome)
                .child(self.directory.name.clone())).child(div().id("save_directory").cursor_pointer().p(px(18.))
                .text_color(pal.accent).child("Save contact").on_click(cx.listener(|app, _, window, cx| app.directory_submit(window, cx))))
                .into_any_element();
        }
        if self.directory.entries.is_empty() {
            return panel.child(div().p(px(16.)).text_color(pal.text_secondary).text_size(px(13.)).child("No matching contacts")).into_any_element();
        }
        let state = self.directory.list.clone();
        let entity = cx.entity();
        let visible = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let painted = visible.clone();
        let rows = list(state.clone(), move |ix, _, cx| {
            entity.update(cx, |app, cx| {
                let row = app.directory_row(ix, width, pal, cx);
                if let Some(Entry::Person { jid, own, .. }) = app.directory.entries.get(ix)
                    && (app.lookup_avatar(jid).is_none() || (!*own && !app.user_about_by_jid.contains_key(jid)
                        && !app.directory.about_requested.active(jid))) {
                    let painted = painted.clone();
                    let jid = jid.clone();
                    div().on_children_prepainted(move |children, window, _| {
                        if children.iter().any(|b| b.intersects(&window.content_mask().bounds)) {
                            painted.borrow_mut().push(jid.clone());
                        }
                    })
                        .w(px(width)).child(row).into_any_element()
                } else { row }
            })
        }).flex_1().min_h_0().w_full();
        let weak = cx.weak_entity();
        let top = state.logical_scroll_top();
        let height = f32::from(state.viewport_bounds().size.height);
        let total = self.directory.offsets.last().copied().unwrap_or_default();
        let y = self.directory.offsets.get(top.item_ix).copied().unwrap_or_default() + f32::from(top.offset_in_item);
        panel.child(div().relative().flex().flex_col().flex_1().min_h_0().child(rows)
            .on_children_prepainted(move |_, window, cx| {
                let ids = visible.take();
                let resized = state.viewport_bounds().size.height != px(height);
                if ids.is_empty() && !resized { return; }
                let weak = weak.clone();
                window.defer(cx, move |_, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        app.hydrate_directory(ids, cx);
                        if resized { cx.notify(); }
                    });
                });
            })
            .when(total > height && height > 0., |d| {
                let thumb = (height * height / total).max(22.).min(height);
                let offset = (height - thumb) * (y / (total - height)).clamp(0., 1.);
                d.child(div().id("directory_scroll_thumb").absolute().right(px(1.)).top(px(offset))
                    .w(px(6.)).h(px(thumb)).rounded_full().bg(pal.border_hairline)
                    .hover(|s| s.bg(pal.text_muted))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |app, ev: &gpui::MouseDownEvent, _, cx| {
                        app.directory.scroll_drag = Some((f32::from(ev.position.y), y));
                        cx.stop_propagation();
                    })))
            })).into_any_element()
    }
}
