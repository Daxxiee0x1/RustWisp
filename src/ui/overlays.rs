//! Phase 4 — Complete 1:1 GPUI 0.2.2 Overlays Parity Suite (all 18 GitHub overlays).

use crate::emoji_sprites;
use crate::file_preview::{DocAlign, DocBlock, FilePreviewContent};
use crate::formatting;
use crate::image_editor::{EditTool, ImageEditOp};
use crate::ui::app::AttachmentEdit;
use crate::media_cache;
use crate::types::{
    BlurStrength, EmojiCategory, EmojiSkinTone, MediaKind, MessageDirection, MessageId,
    PrivacyBlurField, VoipVideoSourceMode,
};
use crate::ui::app::{
    ContextMenuState, InlineModal, LinkStatus, PickerMode, RightDrawerMode, SidebarTab,
    StickerBrowser, StickerTab, WaGpuiApp, chat_listener,
};
use crate::ui::canvas_fx;
use crate::ui::settings_view::{
    choice_chip, input_wrap, primary_btn, subtle_btn, toggle_switch_row,
};
use crate::ui::theme::{Palette, file_badge_color};
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, MouseButton, ObjectFit, SharedString, Styled,
    StyledImage, Window, div, img, prelude::*, px, rgb, rgba, svg,
};

mod archive;
mod document;
mod editor;
mod pdf;
mod reading;
mod sheet;
mod slides;
pub(super) mod photo;

fn overlay_menu_row(
    id: impl Into<SharedString>,
    icon_path: &'static str,
    label: &str,
    color: gpui::Rgba,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(svg().path(icon_path).size(px(16.0)).text_color(color))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(color)
                .child(label.to_string()),
        )
        .into_any_element()
}

// ============================================================================
// 1. Chat List `⋮` Menu Overlay (`view_chat_list_menu_overlay`)
// ============================================================================

pub fn render_chat_list_menu_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let is_biz = app.account_kind.is_business();
    let mut m = div().flex().flex_col().gap(px(2.0)).p(px(8.0));

    if is_biz {
        m = m
            .child(overlay_menu_row(
                "clm_biz",
                "icons/business.svg",
                "Business tools",
                pal.text_primary,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.show_chat_menu = false;
                    this.active_tab = SidebarTab::BusinessTools;
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "clm_ads",
                "icons/advertise.svg",
                "Advertise",
                pal.text_primary,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.show_chat_menu = false;
                    this.active_tab = SidebarTab::Advertise;
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "clm_bcast",
                "icons/broadcast.svg",
                "Business broadcast",
                pal.text_primary,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.show_chat_menu = false;
                    this.active_tab = SidebarTab::Broadcast;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my(px(4.0))
                    .bg(pal.border_hairline),
            );
    }

    m = m
        .child(overlay_menu_row(
            "clm_new_grp",
            "icons/communities.svg",
            "New group",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.open_modal(InlineModal::NewGroup, cx);
            }),
        ))
        .child(overlay_menu_row(
            "clm_starred",
            "icons/starred.svg",
            "Starred messages",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.starred_messages = this.store.list_starred_messages().unwrap_or_default();
                this.active_tab = SidebarTab::Starred;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "clm_select",
            "icons/check_all.svg",
            "Select messages",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.multi_select_mode = !this.multi_select_mode;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "clm_archived",
            "icons/archive.svg",
            if app.show_archived {
                "Back to Chats"
            } else {
                "Archived chats"
            },
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.show_archived = !this.show_archived;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "clm_mark_all",
            "icons/tick_double.svg",
            "Mark all as read",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.mark_all_local_read();
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "clm_settings",
            "icons/settings.svg",
            "Settings",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.active_tab = SidebarTab::Settings;
                cx.notify();
            }),
        ))
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(4.0))
                .bg(pal.border_hairline),
        )
        .child(overlay_menu_row(
            "clm_lock",
            "icons/lock.svg",
            "Lock app",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                if !this.settings.app_lock_hash.is_empty() {
                    this.app_locked = true;
                } else {
                    this.notice_banner =
                        Some("Set an App Lock passcode in Settings > Privacy first.".into());
                }
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "clm_logout",
            "icons/logout.svg",
            "Log out",
            pal.danger,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                this.send_cmd(WaCommand::Logout);
                cx.notify();
            }),
        ));

    let card = div()
        .id("chat_list_menu_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(236.0))
        .rounded(px(12.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .child(m);

    div()
        .id("chat_list_menu_scrim")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.show_chat_menu = false;
                cx.notify();
            }),
        )
        .child(
            div()
                .absolute()
                .top(px(54.0))
                .left(px(198.0))
                .child(canvas_fx::pop_in_overlay(
                    "clm_pop_anim",
                    card.into_any_element(),
                    app.settings.reduced_motion,
                )),
        )
        .into_any_element()
}

// ============================================================================
// 2. Conversation Header `⋮` Menu Overlay (`view_header_menu_overlay`)
// ============================================================================

pub fn render_header_menu_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let chat = app
        .selected_jid
        .as_ref()
        .and_then(|j| app.chats.iter().find(|c| &c.jid == j));
    let is_group = chat.is_some_and(|c| c.jid.as_str().ends_with("@g.us"));
    let is_muted = chat.is_some_and(|c| c.muted_until > 0);
    let is_pinned = chat.is_some_and(|c| c.pinned);
    let is_archived = chat.is_some_and(|c| c.archived);
    let is_fav = chat.is_some_and(|c| c.favorite);
    let is_locked = chat.is_some_and(|c| c.locked);
    let dis_secs = chat.map(|c| c.disappearing_secs).unwrap_or(0);
    let jid_opt = chat.map(|c| c.jid.clone());

    let mut m = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(8.0))
        .child(overlay_menu_row(
            "hm_info",
            "icons/contact.svg",
            if is_group {
                "Group info"
            } else {
                "Contact info"
            },
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_header_menu = false;
                this.inspected_contact_jid = None;
                this.right_drawer = RightDrawerMode::ContactInfo;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "hm_media",
            "icons/photo.svg",
            "Media, links & docs",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_header_menu = false;
                this.load_gallery(0, cx);
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "hm_search",
            "icons/search.svg",
            "Search in chat",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_header_menu = false;
                this.right_drawer = RightDrawerMode::InChatSearch;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "hm_select",
            "icons/check_all.svg",
            "Select messages",
            pal.text_primary,
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_header_menu = false;
                this.multi_select_mode = !this.multi_select_mode;
                cx.notify();
            }),
        ));

    if let Some(j) = jid_opt {
        let j_pin = j.clone();
        let j_mute = j.clone();
        let j_fav = j.clone();
        let j_lock = j.clone();
        let j_arch = j.clone();
        let j_exp = j.clone();
        let j_clr = j.clone();
        let j_del = j.clone();
        let dis_lbl = crate::types::DisappearingTimer::label_for_seconds(dis_secs);
        m = m
            .child(overlay_menu_row(
                "hm_pin",
                "icons/pin.svg",
                if is_pinned { "Unpin chat" } else { "Pin chat" },
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    let next = !is_pinned;
                    let _ = this.store.set_chat_pinned(&j_pin, next);
                    if let Some(c) = this.chats.iter_mut().find(|c| c.jid == j_pin) {
                        c.pinned = next;
                    }
                    this.send_cmd(WaCommand::PinChat {
                        chat_jid: j_pin.clone(),
                        pinned: next,
                    });
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "hm_mute",
                if is_muted {
                    "icons/bell.svg"
                } else {
                    "icons/mute.svg"
                },
                if is_muted {
                    "Unmute notifications"
                } else {
                    "Mute notifications (8h)"
                },
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    let until = if is_muted {
                        None
                    } else {
                        Some((crate::ui::app::now_secs() + 8 * 3600) * 1000)
                    };
                    let _ = this.store.set_chat_muted_until(&j_mute, until.unwrap_or(0));
                    if let Some(c) = this.chats.iter_mut().find(|c| c.jid == j_mute) {
                        c.muted_until = until.unwrap_or(0);
                    }
                    this.send_cmd(WaCommand::MuteChat {
                        chat_jid: j_mute.clone(),
                        muted_until_ms: until,
                    });
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "hm_dis",
                "icons/timer.svg",
                &format!("Disappearing messages: {dis_lbl}"),
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    this.inspected_contact_jid = None;
                    this.right_drawer = RightDrawerMode::Disappearing;
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "hm_fav",
                "icons/starred.svg",
                if is_fav {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    this.toggle_chat_favorite(&j_fav, cx);
                }),
            ))
            .child(overlay_menu_row(
                "hm_lock",
                "icons/lock.svg",
                if is_locked {
                    "Unlock chat"
                } else {
                    "Lock chat"
                },
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    this.toggle_chat_locked(&j_lock, cx);
                }),
            ))
            .child(overlay_menu_row(
                "hm_arch",
                "icons/archive.svg",
                if is_archived {
                    "Unarchive chat"
                } else {
                    "Archive chat"
                },
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    let next = !is_archived;
                    let _ = this.store.set_chat_archived(&j_arch, next);
                    if let Some(c) = this.chats.iter_mut().find(|c| c.jid == j_arch) {
                        c.archived = next;
                        this.sidebar_rows = None;
                    }
                    this.send_cmd(WaCommand::ArchiveChat {
                        chat_jid: j_arch.clone(),
                        archived: next,
                    });
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "hm_export",
                "icons/document.svg",
                "Export chat (.txt)",
                pal.text_primary,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    this.export_chat_txt(&j_exp, cx);
                }),
            ))
            .child(overlay_menu_row(
                "hm_close",
                "icons/close.svg",
                "Close chat",
                pal.text_primary,
                pal,
                cx.listener(|this, _, window, cx| this.close_active_chat(window, cx)),
            ))
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my(px(4.0))
                    .bg(pal.border_hairline),
            )
            .child(overlay_menu_row(
                "hm_clear",
                "icons/delete.svg",
                "Clear chat",
                pal.danger,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    let _ = this.store.clear_chat_messages(&j_clr);
                    this.messages.clear();
                    this.message_list_state.reset(0);
                    this.send_cmd(WaCommand::ClearChat {
                        chat_jid: j_clr.clone(),
                    });
                    cx.notify();
                }),
            ))
            .child(overlay_menu_row(
                "hm_del",
                "icons/logout.svg",
                "Delete chat",
                pal.danger,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.show_header_menu = false;
                    let _ = this.store.delete_chat(&j_del);
                    this.chats.retain(|c| c.jid != j_del);
                    this.sidebar_rows = None;
                    this.selected_jid = None;
                    this.messages.clear();
                    this.message_list_state.reset(0);
                    this.send_cmd(WaCommand::DeleteChat {
                        chat_jid: j_del.clone(),
                    });
                    cx.notify();
                }),
            ));
    }

    let card = div()
        .id("header_menu_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(252.0))
        .rounded(px(12.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .child(m);

    div()
        .id("header_menu_scrim")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.show_header_menu = false;
                cx.notify();
            }),
        )
        .child(
            div()
                .absolute()
                .top(px(54.0))
                .right(px(18.0))
                .child(canvas_fx::pop_in_overlay(
                    "hm_pop_anim",
                    card.into_any_element(),
                    app.settings.reduced_motion,
                )),
        )
        .into_any_element()
}

// ============================================================================
// 3. Attachment Menu Popover (`view_attach_menu_overlay`)
// ============================================================================

pub fn render_attach_popover(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut items = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(attach_item(
            "att_photo",
            "icons/photo.svg",
            rgb(0x007BFC),
            "Photos & Videos",
            pal,
            cx.listener(|this, _, _, cx| {
                this.pick_attachments(false, true, cx);
            }),
        ))
        .child(attach_item(
            "att_doc",
            "icons/document.svg",
            rgb(0x7F66FF),
            "Document",
            pal,
            cx.listener(|this, _, _, cx| {
                this.pick_attachments(true, false, cx);
            }),
        ))
        .child(attach_item(
            "att_editor",
            "icons/sticker.svg",
            pal.accent,
            "Image Editor / Sticker Maker",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_image_editor_picker(cx);
            }),
        ))
        .child(attach_item(
            "att_paste_clip",
            "icons/copy.svg",
            rgb(0xF97316),
            "Paste Clipboard Screenshot",
            pal,
            cx.listener(|this, _, window, cx| {
                this.paste_chat_image(None, window, cx);
            }),
        ))
        .child(attach_item(
            "att_poll",
            "icons/poll.svg",
            rgb(0xFFBC38),
            "Poll / Quiz",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_modal(InlineModal::Poll, cx);
            }),
        ))
        .child(attach_item(
            "att_event",
            "icons/calendar.svg",
            rgb(0xEC4899),
            "Event / Sharable Event",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_modal(InlineModal::Event, cx);
            }),
        ))
        .child(attach_item(
            "att_contact",
            "icons/contact.svg",
            rgb(0x009DE2),
            "Contact vCard",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_modal(InlineModal::Contact, cx);
            }),
        ))
        .child(attach_item(
            "att_static_loc",
            "icons/location.svg",
            rgb(0x25C374),
            "Location",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_modal(InlineModal::Location, cx);
            }),
        ))
        .child(attach_item(
            "att_live_loc",
            "icons/location.svg",
            rgb(0x14B8A6),
            "Live Location",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.send_quick_live_location(cx);
            }),
        ))
        .child(attach_item(
            "att_sched",
            "icons/clock.svg",
            rgb(0x6366F1),
            "Schedule Message",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.open_modal(InlineModal::Schedule, cx);
            }),
        ))
        .child(attach_item(
            "att_ai_reply",
            "icons/sparkles.svg",
            rgb(0x3D9EFA),
            "Smart Reply Suggestions",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_attach_menu = false;
                this.request_smart_composer_replies(cx);
            }),
        ));

    if app.account_kind.is_business() {
        items = items
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my(px(4.0))
                    .bg(pal.border_hairline),
            )
            .child(attach_item(
                "att_biz_cat",
                "icons/catalogue.svg",
                rgb(0x60A5FA),
                "Catalogue",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.show_attach_menu = false;
                    this.active_tab = SidebarTab::BusinessTools;
                    this.business_sub_tab = crate::ui::app::BusinessSubTab::Catalog;
                    cx.notify();
                }),
            ))
            .child(attach_item(
                "att_biz_qr",
                "icons/power_lab.svg",
                rgb(0xFACC15),
                "Quick replies",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.show_attach_menu = false;
                    this.active_tab = SidebarTab::BusinessTools;
                    this.business_sub_tab = crate::ui::app::BusinessSubTab::LabelsAndReplies;
                    cx.notify();
                }),
            ));
    }

    div()
        .absolute()
        .bottom(px(68.0))
        .left(px(18.0))
        .w(px(248.0))
        .p(px(8.0))
        .rounded(px(14.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .child(items)
        .into_any_element()
}

fn attach_item(
    id: &'static str,
    icon: &'static str,
    dot_col: gpui::Rgba,
    label: &'static str,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(
            div()
                .w(px(28.0))
                .h(px(28.0))
                .rounded_full()
                .bg(canvas_fx::with_alpha(dot_col, 0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(svg().path(icon).size(px(15.0)).text_color(dot_col)),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_primary)
                .child(label),
        )
        .into_any_element()
}

// ============================================================================
// 4. Docked Emoji / GIF / Sticker Picker (`view_picker_overlay`)
// ============================================================================

pub fn render_docked_picker(
    app: &WaGpuiApp,
    target: &crate::types::Jid,
    mode_selected: PickerMode,
    browser: &StickerBrowser,
    width: f32,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let panel_width = (width - 20.).clamp(180., 489.);
    let mut pal = pal;
    if pal.is_dark {
        pal.bg_popover = rgb(0x1e1f1f);
        pal.bg_chrome = rgb(0x161717);
        pal.border_hairline = rgb(0x383939);
        pal.text_secondary = rgb(0xababab);
    }
    let mut selector = div().flex().items_center().rounded_full().overflow_hidden()
        .border_1().border_color(pal.border_hairline);
    for (mode, label, icon) in [
        (PickerMode::Emoji, "Emoji", Some("icons/emoji.svg")),
        (PickerMode::Gif, "GIF", None),
        (PickerMode::Stickers, "Stickers", Some("icons/sticker.svg")),
    ] {
        let active = mode_selected == mode;
        let color = if active { pal.text_primary } else { pal.text_secondary };
        selector = selector.child(div().id(label).flex().items_center().justify_center()
            .w(px(62.)).h(px(28.)).cursor_pointer().text_size(px(10.)).text_color(color)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(mode != PickerMode::Emoji, |d| d.border_l_1().border_color(pal.border_hairline))
            .when(active, |d| d.bg(pal.bg_hover)).hover(|s| s.bg(pal.bg_hover))
            .child(if let Some(path) = icon { svg().path(path).size(px(17.)).text_color(color).into_any_element() }
                else { div().child(label).into_any_element() })
            .on_click(chat_listener(cx, target, move |app, _, window, cx| {
                app.picker_mode = mode;
                if mode == PickerMode::Stickers {
                    window.focus(&gpui::Focusable::focus_handle(app.browser.search.read(cx), cx));
                }
                app.refresh_stickers(cx);
                cx.notify();
            })));
    }
    let tab_row = div().flex_shrink_0().h(px(45.)).flex().items_center().justify_center()
        .border_t_1().border_color(pal.border_hairline).child(selector);

    let content: AnyElement = match mode_selected {
        PickerMode::Emoji => {
            let mut cat_row = div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(3.0))
                .py(px(4.0));
            for cat in EmojiCategory::ALL {
                cat_row = cat_row.child(div().flex_shrink_0().child(choice_chip(
                    SharedString::from(format!("ecat_{}", cat.label())),
                    cat.label(),
                    app.emoji_category == cat,
                    pal,
                    crate::ui::app::chat_listener(cx, target, move |this, _, _, cx| {
                        this.emoji_category = cat;
                        cx.notify();
                    }),
                )));
            }
            let mut tone_row = div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(10.0))
                .pb(px(4.0));
            for tone in EmojiSkinTone::ALL {
                let (r, g, b) = tone.swatch_rgb();
                let hex =
                    ((r * 255.0) as u32) << 16 | ((g * 255.0) as u32) << 8 | ((b * 255.0) as u32);
                tone_row = tone_row.child(
                    div()
                        .id(SharedString::from(format!("etone_{:?}", tone)))
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded_full()
                        .bg(rgb(hex))
                        .border_1()
                        .border_color(if app.emoji_skin_tone == tone {
                            rgb(0xFFFFFF)
                        } else {
                            pal.border_hairline
                        })
                        .cursor_pointer()
                        .on_click(crate::ui::app::chat_listener(
                            cx,
                            target,
                            move |this, _, _, cx| {
                                this.emoji_skin_tone = tone;
                                cx.notify();
                            },
                        )),
                );
            }
            let mut emoji_list: Vec<String> = if let Some(grp) = app.emoji_category.group() {
                grp.emojis()
                    .take(64)
                    .map(|e| {
                        e.with_skin_tone(app.emoji_skin_tone.to_crate())
                            .unwrap_or(e)
                            .as_str()
                            .to_string()
                    })
                    .collect()
            } else {
                app.settings.recent_emojis.clone()
            };
            if emoji_list.is_empty() {
                emoji_list = ["👍", "❤️", "😂", "🙏", "🔥", "😊", "😮", "😢"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
            }
            // FIX FOR 18.2% CPU EMOJI SPIKE: decode the 1.69 MB sprite sheet ONCE for the whole
            // batch instead of decoding it 64 times synchronously inside the grid loop!
            emoji_sprites::warm_batch(emoji_list.iter().map(String::as_str));
            let mut grid = div().flex().flex_row().flex_wrap().gap(px(6.0)).p(px(10.0));
            for (ix, em) in emoji_list.into_iter().enumerate() {
                let e_str = em.clone();
                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("pk_em_{ix}")))
                        .p(px(5.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(crate::ui::app::chat_listener(
                            cx,
                            target,
                            move |this, _, _, cx| {
                                this.composer_input
                                    .update(cx, |inp, cx| inp.append_text(&e_str, cx));
                            },
                        ))
                        .child(emoji_sprites::render_emoji_cached_gpui(&em, 24.0)),
                );
            }
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(super::scrollbar::tags("emoji_categories", cat_row, &browser.emoji_scroll, pal))
                .child(tone_row)
                .child(div().id("em_pk_scroll").flex_1().min_h_0().overflow_y_scroll().child(grid))
                .into_any_element()
        }
        PickerMode::Gif => div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(input_wrap(app.gif_search_input.clone(), pal))
                    .child(primary_btn(
                        "gif_go",
                        "Search GIFs",
                        pal,
                        crate::ui::app::chat_listener(cx, target, |this, _, _, cx| {
                            let q = this.gif_search_input.read(cx).value().trim().to_string();
                            if !q.is_empty() {
                                this.send_cmd(WaCommand::SearchGifs {
                                    query: q,
                                    api_key: this.settings.gif_api_key.clone(),
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "gif_local",
                        "Send Local GIF",
                        pal,
                        crate::ui::app::chat_listener(cx, target, |this, _, _, cx| {
                            this.pick_local_gif(cx);
                        }),
                    )),
            )
            .child(div().flex().flex_wrap().gap(px(6.0)).children(
                app.gifs_loaded.iter().enumerate().take(16).map(|(ix, g)| {
                    let url = g.mp4_url.clone();
                    subtle_btn(
                        SharedString::from(format!("gif_snd_{ix}")),
                        &format!("Send GIF #{}", ix + 1),
                        pal,
                        crate::ui::app::chat_listener(cx, target, move |this, _, _, _| {
                            if let Some(chat_jid) = this.selected_jid.clone() {
                                this.send_cmd(WaCommand::SendGif {
                                    local_id: MessageId::new(format!(
                                        "gif_{}",
                                        crate::ui::app::now_ms()
                                    )),
                                    chat_jid,
                                    mp4_url: url.clone(),
                                });
                            }
                        }),
                    )
                }),
            ))
            .into_any_element(),
        PickerMode::Stickers => sticker_grid(app, target, browser, panel_width, pal, cx),
    };
    div()
        .id("floating_picker")
        .absolute()
        .left(px(10.))
        .bottom(px(70.))
        .occlude()
        .flex()
        .flex_col()
        .w(px(panel_width))
        .h(px(490.))
        .max_h(gpui::relative(0.72))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .rounded(px(16.))
        .shadow_lg()
        .overflow_hidden()
        .child(content)
        .child(tab_row)
        .into_any_element()
}

fn sticker_grid(
    app: &WaGpuiApp,
    target: &crate::types::Jid,
    browser: &StickerBrowser,
    width: f32,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let accent = rgb(0x0085ee);
    let mut tabs = div().flex().items_center().justify_between().flex_shrink_0().h(px(37.)).px(px(4.));
    for (category, icon, label) in [
        (StickerTab::Recent, "icons/clock.svg", "Recent"),
        (StickerTab::Favorites, "icons/starred.svg", "Favorites"),
        (StickerTab::Love, "icons/heart.svg", "Love"),
        (StickerTab::Greetings, "icons/wave.svg", "Greetings"),
        (StickerTab::Happy, "icons/happy.svg", "Happy"),
        (StickerTab::Sad, "icons/sad.svg", "Sad"),
        (StickerTab::Angry, "icons/angry.svg", "Angry"),
        (StickerTab::Celebrate, "icons/cake.svg", "Celebrate"),
        (StickerTab::Packs, "icons/plus.svg", "Add pack"),
    ] {
        let active = category == browser.tab;
        tabs = tabs.child(div().id(label).flex().items_center().justify_center()
            .w(px(24.)).h(px(37.)).cursor_pointer().border_b_2()
            .border_color(if active { accent } else { pal.bg_popover })
            .child(svg().path(icon).size(px(19.)).text_color(if active { pal.text_primary } else { pal.text_secondary }))
            .on_click(chat_listener(cx, target, move |app, _, window, cx| {
                app.browser.tab = category;
                app.browser.search.update(cx, |input, cx| input.clear(cx));
                app.browser.reset_results();
                if !category.term().is_empty() { app.search_stickers(0, cx); }
                if category == StickerTab::Packs {
                    window.focus(&gpui::Focusable::focus_handle(app.sticker_pack_input.read(cx), cx));
                }
                app.refresh_stickers(cx);
                cx.notify();
            })));
    }
    let raw = browser.search.read(cx).value().trim();
    let query = format!("{} {raw}", browser.tab.term()).trim().to_lowercase();
    let pack = browser.tab == StickerTab::Packs;
    let matches = |path: &std::path::Path| query.is_empty() || path.file_stem()
        .is_some_and(|name| name.to_string_lossy().to_lowercase().contains(&query));
    let mut indices = Vec::new();
    if pack {
        indices.extend(app.loaded_sticker_paths.iter().enumerate().filter_map(|(i, p)| matches(p).then_some(i)));
    } else {
        indices.extend(app.synced_stickers.iter().enumerate().filter_map(|(i, s)| {
            (matches(&s.local_path) && (browser.tab != StickerTab::Favorites || app.favorite_sticker_hashes.contains(&s.filehash))).then_some(i)
        }));
    }
    let create = browser.tab == StickerTab::Recent && query.is_empty();
    let remote = browser.remote.clone();
    let total = indices.len() + usize::from(create) + remote.len();
    let more = browser.more;
    let mut body = div().flex().flex_col().flex_1().min_h_0().gap(px(9.))
        .child(tabs)
        .child(div().flex().items_center().flex_shrink_0().h(px(38.)).px(px(14.)).mx(px(6.)).gap(px(12.))
            .rounded_full().border_1().border_color(accent).bg(pal.bg_chrome)
            .child(svg().path("icons/search.svg").size(px(15.)).text_color(pal.text_secondary))
            .child(div().flex_1().min_w_0().overflow_hidden().child(browser.search.clone()))
            .when(!raw.is_empty(), |d| d.child(div().id("clear_sticker_search").cursor_pointer()
                .child(svg().path("icons/close.svg").size(px(16.)).text_color(pal.text_secondary))
                .on_click(chat_listener(cx, target, |app, _, _, cx| {
                    app.browser.search.update(cx, |input, cx| input.clear(cx));
                    app.browser.reset_results();
                    app.browser.tab = StickerTab::Recent;
                    app.refresh_stickers(cx);
                    cx.notify();
                })))));
    if browser.loading || browser.status.is_some() {
        body = body.child(div().px(px(12.)).text_size(px(12.)).text_color(pal.text_secondary)
            .child(browser.status.clone().unwrap_or_else(|| "Searching GIPHY…".to_owned())));
    }
    if pack {
        body = body.child(
            div()
                .flex()
                .gap(px(6.))
                .flex_shrink_0()
                .child(input_wrap(app.sticker_pack_input.clone(), pal))
                .child(primary_btn(
                    "stk_pack_dl",
                    "Load Pack",
                    pal,
                    chat_listener(cx, target, |this, _, _, cx| {
                        let id = this.sticker_pack_input.read(cx).value().trim().to_owned();
                        if !id.is_empty() {
                            this.send_cmd(WaCommand::FetchStickerPack {
                                pack_id: id,
                                stickers_dir: this.paths.stickers_dir.clone(),
                            });
                        }
                    }),
                )),
        );
    }
    if total == 0 && more.is_none() {
        let label = if browser.loading || browser.status.is_some() { "" }
            else if pack { "Load a sticker pack by ID" }
            else if !raw.is_empty() && browser.tab == StickerTab::Recent { "Press Enter to search GIPHY" }
            else { "No matching stickers" };
        return body.child(div().flex_1().flex().items_center().justify_center()
            .text_size(px(13.)).text_color(pal.text_muted).child(label)).into_any_element();
    }
    let columns = (((width - 10.) / 78.) as usize).clamp(2, 5);
    let edge = ((width - 10.) / columns as f32).floor();
    let cell_height = edge.min(91.);
    let target = target.clone();
    let grid = gpui::uniform_list(
        SharedString::from(format!("stickers_{}_{:?}_{query}", target, browser.tab)),
        (total + usize::from(more.is_some())).div_ceil(columns),
        cx.processor(move |app, range: std::ops::Range<usize>, window, cx| {
            let _timer = crate::profile::Timer::new("sticker_rows");
            let mut rows = Vec::new();
            let mut visible = std::collections::HashSet::new();
            for row in range {
                let mut line = div().flex().h(px(cell_height));
                for cell in row * columns..(row + 1) * columns {
                    if cell == total && let Some(offset) = more {
                        line = line.child(div().id("more_stickers").w(px(edge)).h(px(cell_height))
                            .flex().items_center().justify_center().text_color(pal.accent).text_size(px(13.))
                            .cursor_pointer().child("More").on_click(chat_listener(cx, &target, move |app, _, _, cx| {
                                app.search_stickers(offset, cx);
                            })));
                        break;
                    }
                    if cell >= total { break; }
                    if cell == 0 && create {
                        line = line.child(div().w(px(edge)).h(px(cell_height)).flex().items_center().justify_center()
                            .child(div().id("create_sticker").size(px(56.)).rounded(px(16.)).cursor_pointer()
                                .border_1().border_color(pal.border_hairline).bg(pal.bg_hover)
                                .flex().flex_col().items_center().justify_center().gap(px(4.))
                                .text_size(px(10.)).text_color(pal.text_secondary)
                                .child(svg().path("icons/plus.svg").size(px(17.)).text_color(pal.text_secondary))
                                .child("Create").on_click(chat_listener(cx, &target, |app, _, _, cx| app.open_image_editor_picker(cx)))));
                        continue;
                    }
                    let index = cell - usize::from(create);
                    let (path, fav) = if let Some(&ix) = indices.get(index) {
                        if pack {
                            let Some(p) = app.loaded_sticker_paths.get(ix) else { continue; };
                            (p, false)
                        } else {
                            let Some(s) = app.synced_stickers.get(ix) else { continue; };
                            (&s.local_path, app.favorite_sticker_hashes.contains(&s.filehash))
                        }
                    } else {
                        let Some(p) = remote.get(index - indices.len()) else { continue; };
                        (p, false)
                    };
                    visible.insert(path.clone());
                    let missing = app.missing_sticker(path);
                    let preview = sticker_image(app, path, cell_height - 14., pal);
                    let send = path.clone();
                    let show = path.clone();
                    let jid = target.clone();
                    let preview_target = jid.clone();
                    line = line.child(
                        div()
                            .id(("sticker_cell", cell))
                            .relative()
                            .w(px(edge)).h(px(cell_height))
                            .rounded(px(9.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .child(preview)
                            .when(fav, |d| {
                                d.child(
                                    svg()
                                        .absolute()
                                        .top(px(3.))
                                        .right(px(3.))
                                        .path("icons/starred.svg")
                                        .size(px(13.))
                                        .text_color(pal.accent),
                                )
                            })
                            .on_click(chat_listener(cx, &target, move |this, _, _, cx| {
                                if missing {
                                    this.retry_sticker(send.clone(), cx);
                                } else {
                                    this.sticker_action(send.clone(), jid.clone(), None, cx);
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                chat_listener(cx, &target, move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.preview_sticker(show.clone(), preview_target.clone(), cx);
                                }),
                            ),
                    );
                }
                rows.push(line);
            }
            app.picker_range(&target, visible, window, cx);
            rows
        }),
    )
    .flex_1()
    .w_full()
    .min_h_0();
    body.child(grid).into_any_element()
}

fn sticker_image(app: &WaGpuiApp, path: &std::path::Path, edge: f32, pal: Palette) -> AnyElement {
    let hidden = app.privacy_blur.enabled && app.privacy_blur.blur_media;
    if !hidden
        && !app.settings.reduced_motion
        && let Some(view) = app.anim_cache.surface(path)
    {
        return div().size(px(edge)).child(view).into_any_element();
    }
    let image = if hidden {
        app.lookup_blurred_media(path)
    } else {
        app.media_images.get(path).cloned()
    };
    if let Some(handle) = image {
        img(handle)
            .size(px(edge))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if app.missing_sticker(path) {
        div()
            .text_size(px(12.))
            .text_color(pal.text_muted)
            .child("Retry")
            .into_any_element()
    } else {
        svg()
            .path("icons/sticker.svg")
            .size(px(24.))
            .text_color(pal.text_muted)
            .into_any_element()
    }
}

// 5. Floating Message Actions & Quick-React Overlay (`view_message_actions_overlay`)
// ============================================================================

pub fn render_message_actions_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(target_id) = app.message_actions_target.clone() else {
        return div().into_any_element();
    };
    let Some(m) = app.messages.iter().find(|r| r.id == target_id).cloned() else {
        return div().into_any_element();
    };
    let is_out = m.direction == MessageDirection::Outgoing;
    let mut rx_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .px(px(10.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(pal.border_hairline);
    let quick_rx = ["👍", "❤️", "😂", "😮", "😢", "🙏"];
    emoji_sprites::warm_batch(quick_rx);
    for (idx, em) in quick_rx.iter().enumerate() {
        let e_str = (*em).to_string();
        let mid_r = m.id.clone();
        rx_row = rx_row.child(
            div()
                .id(SharedString::from(format!("ma_rx_{idx}")))
                .p(px(4.0))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send_reaction(&mid_r, &e_str, cx);
                    this.message_actions_target = None;
                    cx.notify();
                }))
                .child(emoji_sprites::render_emoji_cached_gpui(em, 22.0)),
        );
    }

    let mid_rep = m.id.clone();
    let mid_star = m.id.clone();
    let mid_fwd = m.id.clone();
    let body_fwd = m.body.clone();
    let mid_pin = m.id.clone();
    let mid_edit = m.id.clone();
    let body_edit = m.body.clone();
    let mid_info = m.id.clone();
    let mid_cmt = m.id.clone();
    let snd_cmt = m.sender.clone();
    let mid_sel = m.id.as_str().to_string();
    let body_copy = m.body.clone();
    let mid_keep = m.id.clone();
    let cjid_keep = m.chat_jid.clone();
    let is_kept = m.rich.kept;
    let mid_del = m.id.clone();
    let cjid_del = m.chat_jid.clone();
    let ts_del = m.ts;
    let mid_rev = m.id.clone();
    let cjid_rev = m.chat_jid.clone();
    let mid_spam = m.id.clone();
    let cjid_spam = m.chat_jid.clone();
    let snd_spam = m.sender.clone();
    let audio_path = m
        .media
        .as_ref()
        .filter(|a| a.kind == MediaKind::Audio)
        .and_then(|a| a.local_path.clone());
    let mid_tr = m.id.clone();
    let first_lbl = app.labels.first().map(|l| l.id.clone());
    let cjid_lbl = m.chat_jid.clone();
    let mid_lbl = m.id.clone();
    let has_media = m.media.is_some();
    let mid_reup = m.id.clone();
    let cjid_reup = m.chat_jid.clone();

    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(6.0))
        .child(overlay_menu_row(
            "ma_reply",
            "icons/reply.svg",
            "Reply",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.start_reply(&mid_rep, cx);
                this.message_actions_target = None;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "ma_copy",
            "icons/copy.svg",
            "Copy text",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(formatting::strip_mention_markers(&body_copy));
                }
                this.notice_banner = Some("Copied to clipboard.".into());
                this.message_actions_target = None;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "ma_fwd",
            "icons/forward.svg",
            "Forward",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.message_actions_target = None;
                this.open_modal_for_msg(
                    InlineModal::Forward,
                    mid_fwd.clone(),
                    body_fwd.clone(),
                    cx,
                );
            }),
        ))
        .child(overlay_menu_row(
            "ma_pin",
            "icons/pin.svg",
            "Pin message",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.message_actions_target = None;
                this.open_modal_for_msg(
                    InlineModal::PinDuration,
                    mid_pin.clone(),
                    if is_out { "1".into() } else { "0".into() },
                    cx,
                );
            }),
        ))
        .child(overlay_menu_row(
            "ma_star",
            "icons/starred.svg",
            if m.starred {
                "Unstar message"
            } else {
                "Star message"
            },
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.toggle_star(&mid_star, cx);
                this.message_actions_target = None;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "ma_keep",
            "icons/lock.svg",
            if is_kept {
                "Unkeep message"
            } else {
                "Keep message"
            },
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.send_cmd(WaCommand::KeepMessage {
                    chat_jid: cjid_keep.clone(),
                    message_id: mid_keep.clone(),
                    from_me: is_out,
                    keep: !is_kept,
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "ma_cmt",
            "icons/chats.svg",
            "Reply in thread (Comment)",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.message_actions_target = None;
                this.open_modal_for_msg(InlineModal::Comment, mid_cmt.clone(), snd_cmt.clone(), cx);
            }),
        ))
        .child(overlay_menu_row(
            "ma_select",
            "icons/check_all.svg",
            "Select messages",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.toggle_message_selection(&mid_sel, cx);
                this.message_actions_target = None;
                cx.notify();
            }),
        ))
        .child(overlay_menu_row(
            "ma_info",
            "icons/info.svg",
            "Message info",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.open_message_info(mid_info.clone(), cx);
                this.message_actions_target = None;
                cx.notify();
            }),
        ));

    if has_media {
        list = list.child(overlay_menu_row(
            "ma_reup",
            "icons/download.svg",
            "Request media re-upload",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.send_cmd(WaCommand::RequestMediaReupload {
                    chat_jid: cjid_reup.clone(),
                    message_id: mid_reup.clone(),
                    from_me: is_out,
                });
                this.message_actions_target = None;
                this.notice_banner = Some("Requested media re-upload from sender…".into());
                cx.notify();
            }),
        ));
    }

    if let Some(ap) = audio_path {
        list = list.child(overlay_menu_row(
            "ma_tr",
            "icons/mic.svg",
            "Transcribe voice note (Whisper)",
            pal.accent,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.send_cmd(WaCommand::TranscribeVoiceNote {
                    message_id: mid_tr.clone(),
                    path: ap.clone(),
                    whisper_cli: this.settings.whisper_cli_path.clone(),
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ));
    }
    if let Some(lid) = first_lbl {
        list = list.child(overlay_menu_row(
            "ma_lbl",
            "icons/label_tag.svg",
            "Attach Business Label",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.send_cmd(WaCommand::SetMessageLabel {
                    chat_jid: cjid_lbl.as_str().to_string(),
                    message_id: mid_lbl.as_str().to_string(),
                    label_id: lid.clone(),
                    attached: true,
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ));
    }
    if is_out {
        list = list.child(overlay_menu_row(
            "ma_edit",
            "icons/edit.svg",
            "Edit message",
            pal.text_primary,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.message_actions_target = None;
                this.open_modal_for_msg(
                    InlineModal::EditMessage,
                    mid_edit.clone(),
                    body_edit.clone(),
                    cx,
                );
            }),
        ));
    }
    list = list
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(4.0))
                .bg(pal.border_hairline),
        )
        .child(overlay_menu_row(
            "ma_del_me",
            "icons/delete.svg",
            "Delete for me",
            pal.danger,
            pal,
            cx.listener(move |this, _, _, cx| {
                let _ = this.store.delete_message_local(&mid_del);
                this.messages.retain(|r| r.id != mid_del);
                this.message_list_state.reset(this.messages.len());
                this.send_cmd(WaCommand::DeleteMessageForMe {
                    chat_jid: cjid_del.clone(),
                    message_id: mid_del.clone(),
                    from_me: is_out,
                    ts: ts_del,
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ));
    if is_out {
        list = list.child(overlay_menu_row(
            "ma_del_all",
            "icons/delete.svg",
            "Delete for everyone",
            pal.danger,
            pal,
            cx.listener(move |this, _, _, cx| {
                let _ = this.store.mark_message_deleted(&mid_rev);
                if let Some(r) = this.messages.iter_mut().find(|r| r.id == mid_rev) {
                    r.deleted = true;
                }
                this.send_cmd(WaCommand::RevokeMessage {
                    chat_jid: cjid_rev.clone(),
                    message_id: mid_rev.clone(),
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ));
    } else {
        list = list.child(overlay_menu_row(
            "ma_spam",
            "icons/shield_alert.svg",
            "Report spam",
            pal.danger,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.send_cmd(WaCommand::ReportSpam {
                    chat_jid: cjid_spam.clone(),
                    message_id: mid_spam.clone(),
                    ts: ts_del.max(0) as u64,
                    sender_jid: Some(snd_spam.clone()),
                });
                this.message_actions_target = None;
                cx.notify();
            }),
        ));
    }

    let card = div()
        .id("msg_actions_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(268.0))
        .rounded(px(14.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .child(rx_row)
        .child(list);

    div()
        .id("msg_actions_scrim")
        .absolute()
        .inset_0()
        .bg(rgba(0x00000044))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.message_actions_target = None;
                cx.notify();
            }),
        )
        .child(canvas_fx::pop_in_overlay(
            "ma_pop_anim",
            card.into_any_element(),
            app.settings.reduced_motion,
        ))
        .into_any_element()
}

// ============================================================================
// 6. Full-Screen Lightbox + Bottom Media Filmstrip + Video Controls (`view_lightbox_overlay`)
// ============================================================================

fn thumbnail_scroll(
    id: &'static str,
    index: usize,
    count: usize,
    window: &mut Window,
    cx: &mut gpui::App,
) -> gpui::ScrollHandle {
    let state = window.use_keyed_state(id, cx, |_, _| {
        (gpui::ScrollHandle::new(), std::cell::Cell::new(None))
    });
    let (handle, previous) = state.read(cx);
    let selection = Some((index, count, window.viewport_size().width));
    let last = previous.replace(selection);
    if last != selection && index < count {
        handle.scroll_to_item(index);
        // On the first prepaint GPUI has not yet recorded the track's bounds or overflow axis.
        if last.map(|s| s.2) != selection.map(|s| s.2) {
            let scroll = handle.clone();
            let view = window.current_view();
            window.on_next_frame(move |_, cx| {
                scroll.scroll_to_item(index);
                cx.notify(view);
            });
        }
    }
    handle.clone()
}

pub fn render_lightbox_overlay(
    app: &WaGpuiApp,
    window: &mut Window,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(path) = app.lightbox_path.as_ref() else {
        return div().into_any_element();
    };
    let zoom = app.lightbox_view.zoom;
    let is_video = app.lightbox_video_player.is_some();
    let frame = app
        .lightbox_video_player
        .as_ref()
        .and_then(|v| v.current_handle().cloned())
        .or_else(|| app.media_images.get(path).cloned());

    // Collect gallery media from active chat for prev/next & bottom filmstrip
    let source = if app.right_drawer == RightDrawerMode::MediaGallery {
        &app.gallery
    } else { &app.messages };
    let gallery: Vec<_> = source.iter()
        .filter(|m| !m.deleted && !m.rich.view_once && !m.rich.view_once_opened && !m.rich.view_once_unavailable)
        .filter_map(|m| {
            let att = m.media.as_ref()?;
            if matches!(att.kind, MediaKind::Image | MediaKind::Video | MediaKind::Gif) {
                Some((&m.id, att.local_path.as_ref()?, att))
            } else {
                None
            }
        })
        .collect();
    let cur_ix = gallery.iter().position(|&(id, _, _)| Some(id) == app.lightbox_msg_id.as_ref())
        .or_else(|| gallery.iter().position(|&(_, p, _)| p == path));
    let prev_item = cur_ix
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| gallery.get(i))
        .map(|&(id, p, _)| (id.clone(), p.clone()));
    let next_item = cur_ix.and_then(|i| gallery.get(i + 1))
        .map(|&(id, p, _)| (id.clone(), p.clone()));

    let msg_opt = app
        .lightbox_msg_id
        .as_ref()
        .and_then(|id| source.iter().find(|m| &m.id == id));
    let sender_label = msg_opt
        .map(|m| app.resolve_contact_label(&m.sender))
        .unwrap_or_else(|| {
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Media")
                .to_string()
        });
    let time_label = msg_opt
        .map(|m| formatting::format_chat_list_time(m.ts))
        .unwrap_or_default();
    let is_starred = msg_opt.is_some_and(|m| m.starred);
    let caption = msg_opt.map(|m| m.body.clone()).unwrap_or_default();
    let path_save = path.clone();
    let path_open = path.clone();

    let mut top_actions = div().flex().flex_wrap().items_center().gap(px(6.0));
    if !is_video {
        top_actions = top_actions
            .child(subtle_btn(
                "lb_zoom_out",
                "-",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.lightbox_view.zoom_to(this.lightbox_view.zoom - 0.25, [0.; 2]);
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .id("lb_zoom_reset")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .text_size(px(12.0))
                    .text_color(rgb(0xFFFFFF))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lightbox_view = Default::default();
                        cx.notify();
                    }))
                    .child(format!("{:.0}%", zoom * 100.)),
            )
            .child(subtle_btn(
                "lb_zoom_in",
                "+",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.lightbox_view.zoom_to(this.lightbox_view.zoom + 0.25, [0.; 2]);
                    cx.notify();
                }),
            ));
    } else {
        top_actions = top_actions.child(subtle_btn(
            "lb_to_pip",
            "PiP",
            pal,
            cx.listener(|this, _, _, cx| {
                if let Some(vp) = this.lightbox_video_player.take() {
                    this.video_pip_player = Some(vp);
                    this.lightbox_path = None;
                    this.ensure_motion_loop_if_needed(cx);
                    cx.notify();
                }
            }),
        ));
    }

    if let Some(mid) = app.lightbox_msg_id.clone() {
        let m_rep = mid.clone();
        let m_star = mid.clone();
        let m_fwd = mid.clone();
        let cap_fwd = caption.clone();
        top_actions = top_actions
            .child(subtle_btn(
                "lb_reply",
                "Reply",
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.lightbox_path = None;
                    this.lightbox_video_player = None;
                    this.start_reply(&m_rep, cx);
                }),
            ))
            .child(subtle_btn(
                "lb_star",
                if is_starred { "Unstar" } else { "Star" },
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_star(&m_star, cx);
                }),
            ))
            .child(subtle_btn(
                "lb_fwd",
                "Forward",
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.lightbox_path = None;
                    this.lightbox_video_player = None;
                    this.open_modal_for_msg(
                        InlineModal::Forward,
                        m_fwd.clone(),
                        cap_fwd.clone(),
                        cx,
                    );
                }),
            ));
    }

    top_actions = top_actions
        .child(subtle_btn(
            "lb_save_as",
            "Save As",
            pal,
            cx.listener(move |this, _, _, cx| {
                let fname = path_save
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("media");
                if let Some(dest) = rfd::FileDialog::new().set_file_name(fname).save_file() {
                    if std::fs::copy(&path_save, &dest).is_ok() {
                        this.notice_banner = Some(format!("Saved to {}", dest.display()));
                        cx.notify();
                    }
                }
            }),
        ))
        .child(subtle_btn(
            "lb_open_os",
            "Open",
            pal,
            cx.listener(move |_, _, _, _| {
                let _ = media_cache::open_in_os(&path_open);
            }),
        ))
        .child(
            div()
                .id("lb_close")
                .p(px(8.0))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xFFFFFF22)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lightbox_path = None;
                    this.lightbox_msg_id = None;
                    this.lightbox_video_player = None;
                    cx.notify();
                }))
                .child(
                    svg()
                        .path("icons/close.svg")
                        .size(px(20.0))
                        .text_color(rgb(0xFFFFFF)),
                ),
        );

    let video_bar: Option<AnyElement> = app.lightbox_video_player.as_ref().map(|vp| {
        let pos = vp.position_secs();
        let dur = vp.duration_secs();
        let playing = vp.playing;
        let muted = vp.muted;
        let prog = vp.progress().clamp(0.0, 1.0);
        let mut scrub = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .flex_1()
            .h(px(18.0));
        for seg in 0..24usize {
            let frac = (seg as f32 + 0.5) / 24.0;
            let active = frac <= prog;
            scrub = scrub.child(
                div()
                    .id(SharedString::from(format!("lb_vscr_{seg}")))
                    .flex_1()
                    .h(px(5.0))
                    .rounded(px(2.0))
                    .bg(if active { pal.accent } else { rgba(0xFFFFFF38) })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(v) = this.lightbox_video_player.as_mut() {
                            v.seek_fraction(frac);
                            cx.notify();
                        }
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .w(px(640.0))
            .px(px(14.0))
            .py(px(8.0))
            .rounded(px(12.0))
            .bg(rgba(0x161717DD))
            .child(primary_btn(
                "lb_vplay",
                if playing { "Pause" } else { "Play" },
                pal,
                cx.listener(|this, _, _, cx| {
                    if let Some(v) = this.lightbox_video_player.as_mut() {
                        v.toggle_play();
                    }
                    this.ensure_motion_loop_if_needed(cx);
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(0xFFFFFF))
                    .child(format!(
                        "{:02}:{:02} / {:02}:{:02}",
                        pos / 60,
                        pos % 60,
                        dur / 60,
                        dur % 60
                    )),
            )
            .child(scrub)
            .child(subtle_btn(
                "lb_vmute",
                if muted { "Unmute" } else { "Mute" },
                pal,
                cx.listener(|this, _, _, cx| {
                    if let Some(v) = this.lightbox_video_player.as_mut() {
                        v.toggle_mute();
                    }
                    cx.notify();
                }),
            ))
            .into_any_element()
    });

    // Bottom Media Filmstrip
    let handle = thumbnail_scroll("lightbox-strip-scroll", cur_ix.unwrap_or(0), gallery.len(), window, cx);
    let mut filmstrip = div()
        .id("lb_strip")
        .track_scroll(&handle)
        .overflow_x_scroll()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .w_full()
        .items_center()
        .gap(px(6.0))
        .px(px(16.0))
        .py(px(10.0))
        .bg(rgba(0x0B0C0DD9));
    for (ix, &(mid, gpath, attachment)) in gallery.iter().enumerate() {
        let is_cur = Some(ix) == cur_ix;
        let thumb = attachment.thumb_path.as_ref().and_then(|p| app.media_images.get(p))
            .or_else(|| app.media_images.get(gpath)).cloned();
        let gp_c = gpath.clone();
        let mid_c = mid.clone();
        filmstrip = filmstrip.child(
            div()
                .id(SharedString::from(format!("lb_fs_{ix}")))
                .size(px(60.))
                .flex_shrink_0()
                .rounded(px(6.0))
                .overflow_hidden()
                .border_2()
                .border_color(if is_cur { pal.accent } else { rgba(0xFFFFFF22) })
                .bg(pal.bg_card_inner)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_lightbox(gp_c.clone(), mid_c.clone(), cx);
                }))
                .child(if let Some(h) = thumb {
                    img(h)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(10.0))
                        .text_color(rgb(0xCCCCCC))
                        .child(attachment.extension_badge())
                        .into_any_element()
                }),
        );
    }

    div()
        .id("lightbox_scrim")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .overflow_hidden()
        .bg(rgba(0x000000F0))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .px(px(20.0))
                .py(px(12.0))
                .bg(rgba(0x0B0C0DD9))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(0xFFFFFF))
                                .child(sender_label),
                        )
                        .when(!time_label.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(0x9BA7B0))
                                    .child(time_label),
                            )
                        }),
                )
                .child(top_actions),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(match frame {
                    Some(h) if !is_video => photo::render(h, app.lightbox_view, cx),
                    Some(h) => img(h).size_full().object_fit(ObjectFit::Contain).into_any_element(),
                    None => div().text_size(px(14.)).text_color(rgb(0xAAAAAA))
                        .child("Decoding media…").into_any_element(),
                })
                .when_some(prev_item, |d, (pm, pp)| {
                    d.child(
                        div()
                            .id("lb_prev")
                            .absolute()
                            .block_mouse_except_scroll()
                            .left(px(20.0))
                            .w(px(40.0))
                            .h(px(40.0))
                            .rounded_full()
                            .bg(rgba(0x2A2D2DB8))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_lightbox(pp.clone(), pm.clone(), cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/chevron_left.svg")
                                    .size(px(20.0))
                                    .text_color(rgb(0xFFFFFF)),
                            ),
                    )
                })
                .when_some(next_item, |d, (nm, np)| {
                    d.child(
                        div()
                            .id("lb_next")
                            .absolute()
                            .block_mouse_except_scroll()
                            .right(px(20.0))
                            .w(px(40.0))
                            .h(px(40.0))
                            .rounded_full()
                            .bg(rgba(0x2A2D2DB8))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_lightbox(np.clone(), nm.clone(), cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/chevron_right.svg")
                                    .size(px(20.0))
                                    .text_color(rgb(0xFFFFFF)),
                            ),
                    )
                })
        )
        .when(!caption.trim().is_empty(), |d| {
            d.child(
                div().id("lb_caption").max_h(px(104.)).overflow_y_scroll()
                    .flex_shrink_0().text_center().px(px(24.)).py(px(10.))
                    .text_size(px(13.5)).text_color(rgb(0xF1F2F3))
                    .child(formatting::strip_mention_markers(&caption)),
            )
        })
        .when_some(video_bar, |d, vb| d.child(div().flex().justify_center().flex_shrink_0().child(vb)))
        .when(gallery.len() > 1, |d| d.child(filmstrip))
        .into_any_element()
}

// ============================================================================
// 7. Full Multi-Format Document Preview Overlay (`view_file_preview_overlay`)
// ============================================================================

pub fn render_file_preview_overlay(
    app: &WaGpuiApp,
    window: &mut Window,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(fp) = app.file_preview.as_ref() else {
        return div().into_any_element();
    };
    let q_lower = fp.search_query.trim().to_lowercase();
    let is_pdf = matches!(fp.content, FilePreviewContent::Pdf(_));
    let size_lbl = crate::types::format_file_size(fp.file_size);
    let badge_col = file_badge_color(&fp.kind_badge);
    let available = (f32::from(window.viewport_size().width) - 40.).max(1.);

    let body: AnyElement = match &fp.content {
        FilePreviewContent::Loading => div()
            .text_color(rgb(0xffffff))
            .child(canvas_fx::skeleton_shimmer(
                "fp-loading",
                available.min(320.),
                8.,
                pal,
                app.settings.reduced_motion,
            ))
            .child("Opening document…")
            .into_any_element(),
        FilePreviewContent::Pdf(doc) => pdf::render(app, doc, &q_lower, pal, window, cx),
        FilePreviewContent::RichDoc { blocks, .. } => window.with_element_namespace(
            SharedString::from(format!("docx-{}", fp.path.display())),
            |window| document::render(blocks, &q_lower, fp.zoom_pct, pal, window, cx),
        ),
        FilePreviewContent::Spreadsheet {
            sheets,
            active_sheet,
        } => sheet::render(sheets, *active_sheet, &q_lower, pal, window, cx),
        FilePreviewContent::Slides {
            slides,
            active_slide,
        } => slides::render(slides, *active_slide, pal, window, cx),
        FilePreviewContent::Archive(tree) => archive::render(tree, &q_lower, available, pal, cx),
        FilePreviewContent::Text { .. } => reading::text(fp, &q_lower, available, pal, cx),
        FilePreviewContent::Markdown { blocks, .. } => {
            reading::markdown(blocks, &q_lower, available, pal)
        }
        FilePreviewContent::Book {
            chapters,
            active,
            font,
        } => reading::book(chapters, *active, *font, available, pal, cx),
        FilePreviewContent::Vector(image) => div()
            .size_full()
            .p(px(18.))
            .bg(rgb(0xffffff))
            .child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
        FilePreviewContent::Cards(cards) => reading::cards(cards, available, pal),
        FilePreviewContent::BinaryInfo {
            detected_type,
            sha256,
            hex_lines,
        } => {
            let mut scroll = div()
                .id("fp_bin_scroll")
                .flex()
                .flex_col()
                .w(px(available.min(880.)))
                .h_full()
                .min_h_0()
                .p(px(16.0))
                .gap(px(6.0))
                .rounded(px(10.0))
                .bg(pal.bg_list)
                .overflow_y_scroll()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.accent)
                        .child(detected_type.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_muted)
                        .child(format!("SHA-256: {sha256}")),
                );
            for hl in hex_lines.iter().take(120) {
                scroll = scroll.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .text_color(pal.text_secondary)
                        .child(hl.clone()),
                );
            }
            scroll.into_any_element()
        }
    };

    let fp_path_save = fp.path.clone();
    let fp_fname_save = fp.file_name.clone();
    let fp_path_open = fp.path.clone();
    let can_copy = matches!(
        &fp.content,
        FilePreviewContent::RichDoc { raw_copy_text, .. } | FilePreviewContent::Text { raw_copy_text, .. }
            if !raw_copy_text.is_empty()
    ) || matches!(
        fp.content,
        FilePreviewContent::Markdown { .. }
            | FilePreviewContent::Book { .. }
            | FilePreviewContent::Cards(_)
            | FilePreviewContent::Spreadsheet { .. }
            | FilePreviewContent::Slides { .. }
    );

    div()
        .id("file_preview")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .overflow_hidden()
        .bg(rgba(0x000000EA))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .px(px(20.0))
                .py(px(12.0))
                .bg(pal.bg_chrome)
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(160.))
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .bg(badge_col)
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(fp.kind_badge.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.text_primary)
                                        .child(fp.file_name.clone()),
                                )
                                .child(div().text_size(px(11.5)).text_color(pal.text_muted).child(
                                    if matches!(fp.content, FilePreviewContent::Loading) {
                                        "Opening…".to_string()
                                    } else {
                                        format!("{} · {size_lbl}", fp.kind_badge)
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .when(fp.search_open, |d| {
                            d.child(
                                div()
                                    .w(px(200.0))
                                    .child(input_wrap(app.file_preview_search_input.clone(), pal)),
                            )
                        })
                        .when(fp.can_search(), |d| {
                            d.child(subtle_btn(
                                "fp_search_tog",
                                if fp.search_open { "Hide Find" } else { "Find" },
                                pal,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(f) = this.file_preview.as_mut() {
                                        f.search_open = !f.search_open;
                                        if !f.search_open {
                                            f.search_query.clear();
                                            this.file_preview_search_input
                                                .update(cx, |i, cx| i.clear(cx));
                                        }
                                        cx.notify();
                                    }
                                }),
                            ))
                        })
                        .when(can_copy, |d| {
                            d.child(subtle_btn(
                                "fp_copy_txt",
                                "Copy Text",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(text) =
                                        this.file_preview.as_ref().and_then(|fp| fp.copyable_text())
                                        && let Ok(mut cb) = arboard::Clipboard::new()
                                        && cb.set_text(text).is_ok()
                                    {
                                        this.notice_banner = Some("Document text copied.".into());
                                    }
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(subtle_btn(
                            "fp_open_with",
                            if is_pdf { "Open with..." } else { "Open in OS" },
                            pal,
                            cx.listener(move |_, _, _, _| {
                                let _ = media_cache::open_with_in_os(&fp_path_open);
                            }),
                        ))
                        .child(primary_btn(
                            "fp_save_as",
                            "Save As",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(dest) = rfd::FileDialog::new()
                                    .set_file_name(&fp_fname_save)
                                    .save_file()
                                {
                                    if std::fs::copy(&fp_path_save, &dest).is_ok() {
                                        this.notice_banner =
                                            Some(format!("Saved to {}", dest.display()));
                                        cx.notify();
                                    }
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "fp_close",
                            "Close",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.close_file_preview();
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(body),
        )
        .into_any_element()
}

// ============================================================================
// 8. Full-Screen Pre-Send Media Composer Carousel (`view_media_composer_overlay`)
// ============================================================================

pub fn render_media_composer_overlay(
    app: &WaGpuiApp,
    window: &mut Window,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let total = app.staged_files.len();
    if total == 0 {
        return div().into_any_element();
    }
    let active_idx = app.media_composer_idx.min(total - 1);
    let cur = &app.staged_files[active_idx];
    let extension = cur
        .path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_ascii_uppercase();
    let can_send_media = crate::types::is_image_extension(&cur.path)
        || matches!(extension.as_str(), "MP4" | "MOV" | "MKV");
    let is_image = !cur.as_document && crate::types::is_image_extension(&cur.path);
    let is_video = !cur.as_document && crate::types::is_video_extension(&cur.path);
    let preview = app
        .media_images
        .get(&*cur.path)
        .filter(|_| !cur.as_document)
        .cloned();
    let cropping = is_image && cur.tool == EditTool::Crop;
    let can_send = !cropping && !app.attachment_busy && !cur.drag.dragging;

    let mut top_bar = div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .px(px(18.0))
        .py(px(12.0))
        .bg(pal.bg_chrome)
        .border_b_1()
        .border_color(pal.border_hairline)
        .child(subtle_btn(
            "mc_cancel",
            "Close",
            pal,
            cx.listener(|this, _, _, cx| {
                this.show_media_composer = false;
                this.staged_files.clear();
                cx.notify();
            }),
        ));

    if is_image {
        top_bar = top_bar.child(editor::toolbar(app, active_idx, pal, cx));
    }

    top_bar = top_bar
        .when(is_image && !cropping, |d| {
            d.child(choice_chip(
                "mc_hd",
                if cur.hd_quality {
                    "HD"
                } else {
                    "SD"
                },
                cur.hd_quality,
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(item) = this.staged_files.get_mut(active_idx) {
                        item.hd_quality = !item.hd_quality;
                        cx.notify();
                    }
                }),
            ))
        })
        .when(can_send_media && !cropping, |d| {
            d.child(choice_chip(
                "mc_kind",
                if cur.as_document {
                    "Sending as Document"
                } else {
                    "Sending as Media"
                },
                !cur.as_document,
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(item) = this.staged_files.get_mut(active_idx) {
                        item.as_document = !item.as_document;
                        item.view_once = false;
                        item.ptv = false;
                        this.select_attachment(active_idx, cx);
                        cx.notify();
                    }
                }),
            ))
        })
        .when((is_image || is_video) && !cropping, |d| {
            d.child(choice_chip(
                "mc_vo",
                if cur.view_once {
                    "View once · ON"
                } else {
                    "View once"
                },
                cur.view_once,
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(item) = this.staged_files.get_mut(active_idx) {
                        item.view_once = !item.view_once;
                        cx.notify();
                    }
                }),
            ))
        })
        .when(is_video, |d| {
            d.child(choice_chip(
                "mc_ptv",
                if cur.ptv {
                    "Video Note (PTV) · ON"
                } else {
                    "Video Note (PTV)"
                },
                cur.ptv,
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(item) = this.staged_files.get_mut(active_idx) {
                        item.ptv = !item.ptv;
                        cx.notify();
                    }
                }),
            ))
        });

    let handle = thumbnail_scroll("composer-strip-scroll", active_idx, total, window, cx);
    let mut strip = div()
        .id("mc_strip")
        .track_scroll(&handle)
        .overflow_x_scroll()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(8.0));

    for (ix, it) in app.staged_files.iter().enumerate() {
        let is_cur = ix == active_idx;
        let thumb = app.media_images.get(&*it.path).cloned();
        strip = strip.child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.0))
                .when(is_cur && ix > 0, |d| {
                    d.child(subtle_btn(
                        SharedString::from(format!("mc_ml_{ix}")),
                        "←",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            if !this.attachment_busy && ix > 0 && ix < this.staged_files.len() {
                                this.staged_files.swap(ix - 1, ix);
                                this.media_composer_idx = ix - 1;
                                cx.notify();
                            }
                        }),
                    ))
                })
                .child(
                    div()
                        .id(SharedString::from(format!("mc_th_{ix}")))
                        .relative()
                        .size(px(60.))
                        .flex_shrink_0()
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .bg(pal.bg_card_inner)
                        .border_2()
                        .border_color(if is_cur {
                            pal.accent
                        } else {
                            pal.border_hairline
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.attachment_busy && !is_cur {
                                this.select_attachment(ix, cx);
                                cx.notify();
                            }
                        }))
                        .child(if let Some(h) = thumb {
                            img(h)
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(10.0))
                                .text_color(pal.text_muted)
                                .child(
                                    it.path
                                        .extension()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("file")
                                        .chars()
                                        .take(5)
                                        .collect::<String>()
                                        .to_ascii_uppercase(),
                                )
                                .into_any_element()
                        }),
                )
                .when(is_cur && ix + 1 < total, |d| {
                    d.child(subtle_btn(
                        SharedString::from(format!("mc_mr_{ix}")),
                        "→",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            if !this.attachment_busy && ix + 1 < this.staged_files.len() {
                                this.staged_files.swap(ix, ix + 1);
                                this.media_composer_idx = ix + 1;
                                cx.notify();
                            }
                        }),
                    ))
                })
                .when(is_cur, |d| {
                    d.child(subtle_btn(
                        SharedString::from(format!("mc_rm_{ix}")),
                        "×",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            if !this.attachment_busy && ix < this.staged_files.len() {
                                this.staged_files.remove(ix);
                                this.select_attachment(ix, cx);
                                cx.notify();
                            }
                        }),
                    ))
                }),
        );
    }

    let recipient = app
        .selected_jid
        .as_ref()
        .and_then(|jid| app.chats.iter().find(|c| &c.jid == jid))
        .filter(|_| !(app.privacy_blur.enabled && app.privacy_blur.blur_contacts))
        .map(|chat| app.resolve_chat_title(chat));
    let thumbnails = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(12.))
        .w_full()
        .max_w(px(760.))
        .child(strip)
        .child(subtle_btn(
            "mc_add_more",
            "+ Add",
            pal,
            cx.listener(|this, _, _, cx| {
                this.pick_attachments(false, false, cx);
            }),
        ))
        .when_some(recipient, |d, name| {
            d.child(
                div()
                    .max_w(px(160.))
                    .truncate()
                    .text_size(px(13.))
                    .text_color(pal.text_secondary)
                    .child(name),
            )
        });
    let footer = div()
        .w_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .items_center()
        .gap(px(12.))
        .px(px(18.))
        .pt(px(12.))
        .pb(px(18.))
        .bg(pal.bg_chrome)
        .border_t_1()
        .border_color(pal.border_hairline)
        .child(thumbnails)
        .child(
            div()
                .w_full()
                .max_w(px(760.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded_full()
                        .px(px(18.))
                        .py(px(11.))
                        .bg(pal.bg_list)
                        .child(app.media_caption_input.clone()),
                )
                .child(
                    div()
                        .id("mc_send_all")
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded_full()
                        .px(px(18.))
                        .py(px(12.))
                        .bg(pal.accent)
                        .text_color(pal.on_accent)
                        .text_size(px(14.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .when(can_send, |d| d.cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.send_staged_files(cx))))
                        .when(!can_send, |d| d.opacity(0.45))
                        .child(if app.attachment_busy {
                            "Processing…".to_owned()
                        } else if total == 1 {
                            "Send".to_owned()
                        } else {
                            format!("Send ({total})")
                        })
                        .child(
                            svg()
                                .path("icons/send.svg")
                                .size(px(18.))
                                .text_color(pal.on_accent),
                        ),
                ),
        );

    div()
        .id("media_composer")
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .overflow_hidden()
        .bg(pal.bg_app)
        .flex()
        .flex_col()
        .child(top_bar)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .p(px(16.0))
                .child(if let Some(h) = preview {
                    editor::render(app, active_idx, h, cx)
                } else {
                    div()
                        .max_w_full()
                        .mt(px(32.))
                        .p(px(28.0))
                        .rounded(px(14.0))
                        .bg(pal.bg_list)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            svg()
                                .path("icons/document.svg")
                                .size(px(54.0))
                                .text_color(file_badge_color(&extension)),
                        )
                        .child(
                            div()
                                .text_size(px(15.0))
                                .max_w_full()
                                .truncate()
                                .text_color(pal.text_primary)
                                .child(cur.file_name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(pal.text_secondary)
                                .child(format!("{extension} · {} of {total}", active_idx + 1)),
                        )
                        .into_any_element()
                }),
        )
        .child(footer)
        .into_any_element()
}

// ============================================================================
// 9. Full-Pane Frosted File Dropzone Overlay (`view_file_dropzone_overlay`)
// ============================================================================

pub fn render_file_dropzone_overlay(app: &WaGpuiApp, pal: Palette) -> AnyElement {
    let staged_count = app.staged_files.len();
    let subtitle = if staged_count > 0 {
        format!("Drop to add to staging carousel ({staged_count} file(s) queued)")
    } else {
        "Drop photos, videos, or documents to stage & send".to_string()
    };
    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x0A0D10B8))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .px(px(56.0))
                .py(px(36.0))
                .rounded(px(18.0))
                .bg(pal.bg_popover)
                .border_2()
                .border_color(pal.accent)
                .shadow_lg()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .w(px(64.0))
                        .h(px(64.0))
                        .rounded_full()
                        .bg(pal.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/attach.svg")
                                .size(px(30.0))
                                .text_color(pal.on_accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(20.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child("Drop files here"),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.text_muted)
                        .child(subtitle),
                ),
        )
        .into_any_element()
}

// ============================================================================
// 10. Sticker Preview Modal (`view_sticker_preview_overlay`)
// ============================================================================

pub fn render_sticker_preview_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some((path, filehash, jid)) = app.sticker_preview.clone() else {
        return div().into_any_element();
    };
    let is_fav = app.favorite_sticker_hashes.contains(&filehash);
    let fav_path = path.clone();
    let fav_target = jid.clone();
    let p_send = path.clone();

    let card = div()
        .id("stk_prev_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(320.0))
        .p(px(16.0))
        .rounded(px(16.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0))
        .child(
            div().w_full().flex().justify_end().child(
                div()
                    .id("stk_prev_close")
                    .p(px(6.0))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sticker_preview = None;
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path("icons/close.svg")
                            .size(px(16.0))
                            .text_color(pal.text_muted),
                    ),
            ),
        )
        .child(sticker_image(app, &path, 220., pal))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(if filehash.is_empty() {
                    div().text_color(pal.text_muted).child("Checking favorites…").into_any_element()
                } else {
                    subtle_btn("stk_prev_fav", if is_fav { "Remove from Favorites" } else { "Add to Favorites" },
                        pal, cx.listener(move |this, _, _, cx| {
                            let Some((p, hash, target)) = &this.sticker_preview else { return };
                            if p != &fav_path || target != &fav_target || hash.is_empty() { return; }
                            let add = !this.favorite_sticker_hashes.contains(hash);
                            this.sticker_action(fav_path.clone(), fav_target.clone(), Some(add), cx);
                        })).into_any_element()
                })
                .child(primary_btn(
                    "stk_prev_send",
                    "Send",
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        this.sticker_action(p_send.clone(), jid.clone(), None, cx);
                    }),
                )),
        );

    div()
        .id("stk_prev_scrim")
        .occlude()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000088))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.sticker_preview = None;
                cx.notify();
            }),
        )
        .child(card)
        .into_any_element()
}

// ============================================================================
// 11. Floating Picture-in-Picture Video Mini-Player (`view_video_pip_overlay`)
// ============================================================================

pub fn render_video_pip_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(vp) = app.video_pip_player.as_ref() else {
        return div().into_any_element();
    };
    let pos = vp.position_secs();
    let dur = vp.duration_secs();
    let playing = vp.playing;
    let muted = vp.muted;
    let prog = vp.progress().clamp(0.0, 1.0);
    let frame = vp.current_handle().cloned();

    let mut scrub = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .w_full()
        .h(px(14.0));
    for seg in 0..16usize {
        let frac = (seg as f32 + 0.5) / 16.0;
        scrub = scrub.child(
            div()
                .id(SharedString::from(format!("pip_scr_{seg}")))
                .flex_1()
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(if frac <= prog {
                    pal.accent
                } else {
                    pal.border_hairline
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(v) = this.video_pip_player.as_mut() {
                        v.seek_fraction(frac);
                        cx.notify();
                    }
                })),
        );
    }

    div()
        .absolute()
        .right(px(18.0))
        .bottom(px(18.0))
        .w(px(332.0))
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg()
                                .path("icons/video.svg")
                                .size(px(13.0))
                                .text_color(pal.accent),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_primary)
                                .child(format!(
                                    "PiP · {:02}:{:02} / {:02}:{:02}",
                                    pos / 60,
                                    pos % 60,
                                    dur / 60,
                                    dur % 60
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(subtle_btn(
                            "pip_dock",
                            "Dock",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                if let Some(v) = this.video_pip_player.take() {
                                    this.lightbox_path = Some(v.path.clone());
                                    this.lightbox_video_player = Some(v);
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "pip_close",
                            "×",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.video_pip_player = None;
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(
            div()
                .w(px(312.0))
                .h(px(176.0))
                .rounded(px(8.0))
                .overflow_hidden()
                .bg(rgb(0x080A0C))
                .flex()
                .items_center()
                .justify_center()
                .child(if let Some(h) = frame {
                    img(h)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                } else {
                    svg()
                        .path("icons/video.svg")
                        .size(px(28.0))
                        .text_color(pal.text_muted)
                        .into_any_element()
                }),
        )
        .child(scrub)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(primary_btn(
                    "pip_play",
                    if playing { "Pause" } else { "Play" },
                    pal,
                    cx.listener(|this, _, _, cx| {
                        if let Some(v) = this.video_pip_player.as_mut() {
                            v.toggle_play();
                        }
                        this.ensure_motion_loop_if_needed(cx);
                        cx.notify();
                    }),
                ))
                .child(subtle_btn(
                    "pip_mute",
                    if muted { "Muted" } else { "Mute" },
                    pal,
                    cx.listener(|this, _, _, cx| {
                        if let Some(v) = this.video_pip_player.as_mut() {
                            v.toggle_mute();
                        }
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
}

// ============================================================================
// 12. VoIP Call HUD Overlay (`view_call_hud_overlay`)
// ============================================================================

pub fn render_call_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    if let Some(inc) = &app.incoming_call {
        let cid_acc = inc.call_id.clone();
        let cid_rej = inc.call_id.clone();
        let caller = app.resolve_contact_label(&inc.from_jid);
        let card = div()
            .absolute()
            .top(px(24.0))
            .right(px(24.0))
            .w(px(340.0))
            .p(px(16.0))
            .rounded(px(16.0))
            .bg(pal.bg_popover)
            .border_1()
            .border_color(pal.accent)
            .shadow_lg()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .child(canvas_fx::call_pulse_rings(
                "inc_call_rings",
                pal,
                app.settings.reduced_motion,
            ))
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child(format!(
                        "Incoming {} Call · {caller}",
                        if inc.is_video { "Video" } else { "Voice" }
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(primary_btn(
                        "call_accept",
                        "Accept",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::AcceptIncomingCall {
                                call_id: cid_acc.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "call_reject",
                        "Decline",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::RejectIncomingCall {
                                call_id: cid_rej.clone(),
                            });
                        }),
                    )),
            )
            .into_any_element();
        return canvas_fx::pop_in_overlay("incoming_call_anim", card, app.settings.reduced_motion);
    }

    let Some(call) = &app.active_call else {
        return div().into_any_element();
    };

    // Minimized floating mini Call HUD pill in top-right!
    if app.call_hud_minimized {
        let is_muted = call.muted;
        return div()
            .absolute()
            .top(px(16.0))
            .right(px(20.0))
            .w(px(320.0))
            .p(px(12.0))
            .rounded(px(14.0))
            .bg(pal.bg_popover)
            .border_1()
            .border_color(pal.accent)
            .shadow_lg()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(call.peer_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.accent)
                            .child(call.status_text.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(subtle_btn(
                        "mini_call_mute",
                        if is_muted { "Unmute" } else { "Mute" },
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::ToggleCallMute { muted: !is_muted });
                        }),
                    ))
                    .child(primary_btn(
                        "mini_call_exp",
                        "Expand",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.call_hud_minimized = false;
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("mini_call_end")
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(pal.danger)
                            .text_size(px(11.5))
                            .text_color(rgb(0xFFFFFF))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::HangupCall);
                            }))
                            .child("End"),
                    ),
            )
            .into_any_element();
    }

    let mut grid = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .flex_1()
        .p(px(20.0));

    if app.call_remote_frames.is_empty() {
        grid = grid.child(
            div()
                .w(px(360.0))
                .h(px(260.0))
                .rounded(px(16.0))
                .bg(pal.bg_list)
                .border_1()
                .border_color(pal.border_hairline)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(canvas_fx::call_pulse_rings(
                    "act_call_rings",
                    pal,
                    app.settings.reduced_motion,
                ))
                .child(
                    div()
                        .text_size(px(20.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(call.peer_name.clone()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.accent)
                        .child(call.status_text.clone()),
                ),
        );
    } else {
        let tile_w = if app.call_remote_frames.len() <= 1 {
            680.0
        } else if app.call_remote_frames.len() <= 4 {
            380.0
        } else {
            260.0
        };
        let tile_h = tile_w * 0.62;
        for (pjid, frame) in &app.call_remote_frames {
            let label = app.resolve_contact_label(pjid);
            grid = grid.child(
                div()
                    .relative()
                    .w(px(tile_w))
                    .h(px(tile_h))
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .bg(rgb(0x0B0C0D))
                    .child(img(frame.clone()).size_full().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .absolute()
                            .bottom(px(8.0))
                            .left(px(10.0))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(8.0))
                            .bg(rgba(0x00000099))
                            .text_size(px(12.0))
                            .text_color(rgb(0xFFFFFF))
                            .child(label),
                    ),
            );
        }
    }

    let is_muted = call.muted;
    let screen_on = call.screen_sharing;
    let hand_up = call.hand_raised;
    let approval_req = call.approval_required;
    let video_sending = call.video_sending;
    let wr_list = call.waiting_users.clone();

    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x0B1014F2))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(22.0))
                .py(px(12.0))
                .bg(rgba(0x00000066))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            svg()
                                .path("icons/lock.svg")
                                .size(px(14.0))
                                .text_color(pal.accent),
                        )
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(0xFFFFFF))
                                .child(format!("{} · End-to-end encrypted", call.peer_name)),
                        ),
                )
                .child(subtle_btn(
                    "call_minimize",
                    "Minimize",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.call_hud_minimized = true;
                        cx.notify();
                    }),
                )),
        )
        .when(!wr_list.is_empty(), |d| {
            let mut wr_bar = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .px(px(20.0))
                .py(px(8.0))
                .bg(pal.bg_popover);
            for (ix, peer) in wr_list.into_iter().enumerate() {
                let p_acc = peer.clone();
                let p_rej = peer.clone();
                wr_bar = wr_bar
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text_primary)
                            .child(format!("Waiting room: {peer}")),
                    )
                    .child(primary_btn(
                        SharedString::from(format!("wr_acc_{ix}")),
                        "Admit",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::AdmitCallWaitingUser(p_acc.clone()));
                        }),
                    ))
                    .child(subtle_btn(
                        SharedString::from(format!("wr_rej_{ix}")),
                        "Deny",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::DenyCallWaitingUser(p_rej.clone()));
                        }),
                    ));
            }
            d.child(wr_bar)
        })
        .child(grid)
        .when_some(app.call_local_frame.as_ref(), |d, local_h| {
            d.child(
                div()
                    .absolute()
                    .bottom(px(88.0))
                    .right(px(24.0))
                    .w(px(192.0))
                    .h(px(114.0))
                    .rounded(px(12.0))
                    .overflow_hidden()
                    .border_2()
                    .border_color(pal.accent)
                    .child(
                        img(local_h.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .py(px(16.0))
                .bg(rgba(0x00000080))
                .child(choice_chip(
                    "call_mute",
                    if is_muted { "Unmute" } else { "Mute" },
                    is_muted,
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::ToggleCallMute { muted: !is_muted });
                    }),
                ))
                .child(subtle_btn(
                    "call_cam",
                    "Camera",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::SwitchCallVideoSource(
                            VoipVideoSourceMode::Camera,
                        ));
                    }),
                ))
                .when(video_sending, |d| {
                    d.child(subtle_btn(
                        "call_vstop",
                        "Stop Video",
                        pal,
                        cx.listener(|this, _, _, _| {
                            this.send_cmd(WaCommand::StopCallVideo);
                        }),
                    ))
                })
                .child(choice_chip(
                    "call_wr_toggle",
                    if approval_req {
                        "Waiting Room: ON"
                    } else {
                        "Waiting Room"
                    },
                    approval_req,
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::SetCallApprovalRequired(!approval_req));
                    }),
                ))
                .child(choice_chip(
                    "call_scr",
                    if screen_on {
                        "Stop Share"
                    } else {
                        "Share Screen"
                    },
                    screen_on,
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::SetCallScreenShare(!screen_on));
                    }),
                ))
                .child(choice_chip(
                    "call_hand",
                    if hand_up { "Lower Hand" } else { "Raise Hand" },
                    hand_up,
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::SetCallHandRaised(!hand_up));
                    }),
                ))
                .child(subtle_btn(
                    "call_rx",
                    "React",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::SendCallReaction("❤️".into()));
                    }),
                ))
                .child(subtle_btn(
                    "call_vup",
                    "Upgrade Video",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::UpgradeCallToVideo);
                    }),
                ))
                .child(subtle_btn(
                    "call_vacc",
                    "Accept Video",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::AcceptCallVideoUpgrade);
                    }),
                ))
                .child(
                    div()
                        .id("call_hangup")
                        .px(px(20.0))
                        .py(px(9.0))
                        .rounded_full()
                        .bg(pal.danger)
                        .text_size(px(13.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(0xFFFFFF))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, _| {
                            this.send_cmd(WaCommand::HangupCall);
                        }))
                        .child("End Call"),
                ),
        )
        .into_any_element()
}

// ============================================================================
// 13. Right-Click Context Menus (`Chat`, `ChatArea`, `Message`)
// ============================================================================

pub fn render_context_menu_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(state) = app.context_menu.clone() else {
        return div().into_any_element();
    };

    let menu_item = |id: &'static str,
                     label: &'static str,
                     danger: bool,
                     handler: Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>|
     -> AnyElement {
        div()
            .id(id)
            .px(px(14.0))
            .py(px(7.0))
            .rounded(px(6.0))
            .text_size(px(13.0))
            .text_color(if danger { pal.danger } else { pal.text_primary })
            .cursor_pointer()
            .hover(|s| s.bg(pal.bg_hover))
            .on_click(move |ev, w, cx| handler(ev, w, cx))
            .child(label)
            .into_any_element()
    };

    let (pos, menu_box) = match state {
        ContextMenuState::Chat { jid, pos } => {
            let chat_row = app.chats.iter().find(|c| c.jid == jid);
            let is_pinned = chat_row.is_some_and(|c| c.pinned);
            let is_archived = chat_row.is_some_and(|c| c.archived);
            let is_fav = chat_row.is_some_and(|c| c.favorite);
            let is_locked = chat_row.is_some_and(|c| c.locked);
            let is_muted = chat_row.is_some_and(|c| c.muted_until > 0);
            let j1 = jid.clone();
            let j2 = jid.clone();
            let j3 = jid.clone();
            let j4 = jid.clone();
            let j5 = jid.clone();
            let j6 = jid.clone();
            let j6w = jid.clone();
            let j6a = jid.clone();
            let j7 = jid.clone();
            let j8 = jid.clone();
            let j_sp = jid.clone();
            let box_el = div()
                .flex()
                .flex_col()
                .w(px(224.0))
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(pal.bg_popover)
                .border_1()
                .border_color(pal.border_hairline)
                .shadow_lg()
                .when(app.settings.split_pane_enabled, |d| {
                    d.child(menu_item(
                        "ctx_chat_split",
                        "Open in Split Pane",
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.open_chat(j_sp.clone(), true, window, cx);
                            this.context_menu = None;
                            cx.notify();
                        })),
                    ))
                })
                .child(menu_item(
                    "ctx_chat_pin",
                    if is_pinned { "Unpin chat" } else { "Pin chat" },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let next_pinned = this.chats.iter_mut().find(|c| c.jid == j1).map(|c| {
                            c.pinned = !c.pinned;
                            c.pinned
                        });
                        if let Some(pinned) = next_pinned {
                            let _ = this.store.set_chat_pinned(&j1, pinned);
                            this.send_cmd(WaCommand::PinChat {
                                chat_jid: j1.clone(),
                                pinned,
                            });
                        }
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_mute8",
                    if is_muted {
                        "Unmute notifications"
                    } else {
                        "Mute for 8 hours"
                    },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let until = if is_muted {
                            None
                        } else {
                            Some((crate::ui::app::now_secs() + 8 * 3600) * 1000)
                        };
                        let _ = this.store.set_chat_muted_until(&j6, until.unwrap_or(0));
                        if let Some(c) = this.chats.iter_mut().find(|c| c.jid == j6) {
                            c.muted_until = until.unwrap_or(0);
                        }
                        this.send_cmd(WaCommand::MuteChat {
                            chat_jid: j6.clone(),
                            muted_until_ms: until,
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_mute1w",
                    "Mute for 1 week",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let until = (crate::ui::app::now_secs() + 7 * 86_400) * 1000;
                        let _ = this.store.set_chat_muted_until(&j6w, until);
                        this.send_cmd(WaCommand::MuteChat {
                            chat_jid: j6w.clone(),
                            muted_until_ms: Some(until),
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_mute_all",
                    "Mute always",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let until = -1;
                        let _ = this.store.set_chat_muted_until(&j6a, until);
                        this.send_cmd(WaCommand::MuteChat {
                            chat_jid: j6a.clone(),
                            muted_until_ms: Some(until),
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_arch",
                    if is_archived {
                        "Unarchive chat"
                    } else {
                        "Archive chat"
                    },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let next_archived = this.chats.iter_mut().find(|c| c.jid == j2).map(|c| {
                            c.archived = !c.archived;
                            this.sidebar_rows = None;
                            c.archived
                        });
                        if let Some(archived) = next_archived {
                            let _ = this.store.set_chat_archived(&j2, archived);
                            this.send_cmd(WaCommand::ArchiveChat {
                                chat_jid: j2.clone(),
                                archived,
                            });
                        }
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_fav",
                    if is_fav {
                        "Remove from Favorites"
                    } else {
                        "Add to Favorites"
                    },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_favorite(&j3, cx);
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_lock",
                    if is_locked {
                        "Unlock chat"
                    } else {
                        "Lock chat"
                    },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_locked(&j4, cx);
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_unread",
                    "Mark as unread",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let _ = this.store.set_chat_unread(&j5, 1);
                        if let Some(c) = this.chats.iter_mut().find(|c| c.jid == j5) {
                            c.unread = c.unread.max(1);
                            this.sidebar_rows = None;
                        }
                        this.refresh_tray_unread();
                        this.send_cmd(WaCommand::MarkChatRead {
                            chat_jid: j5.clone(),
                            message_ids: Vec::new(),
                            read: false,
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_clear",
                    "Clear messages",
                    true,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let _ = this.store.clear_chat_messages(&j7);
                        this.send_cmd(WaCommand::ClearChat {
                            chat_jid: j7.clone(),
                        });
                        if this.selected_jid.as_ref() == Some(&j7) {
                            this.messages.clear();
                            this.message_list_state.reset(0);
                        }
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_chat_del",
                    "Delete chat",
                    true,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let _ = this.store.delete_chat(&j8);
                        this.chats.retain(|c| c.jid != j8);
                        this.sidebar_rows = None;
                        this.send_cmd(WaCommand::DeleteChat {
                            chat_jid: j8.clone(),
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ));
            (pos, box_el)
        }
        ContextMenuState::ChatArea { pos } => {
            let box_el = div()
                .flex()
                .flex_col()
                .w(px(196.0))
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(pal.bg_popover)
                .border_1()
                .border_color(pal.border_hairline)
                .shadow_lg()
                .child(menu_item(
                    "ctx_area_select",
                    "Select messages",
                    false,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.multi_select_mode = true;
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_area_close",
                    "Close chat",
                    false,
                    Box::new(cx.listener(|this, _, window, cx| this.close_active_chat(window, cx))),
                ));
            (pos, box_el)
        }
        ContextMenuState::Message {
            msg_id,
            chat_jid,
            body,
            outgoing,
            starred,
            ts,
            pos,
        } => {
            let mut react_row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(8.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(pal.border_hairline);
            let ctx_rx = ["👍", "❤️", "😂", "😮", "😢", "🙏"];
            emoji_sprites::warm_batch(ctx_rx);
            for (idx, em) in ctx_rx.iter().enumerate() {
                let e_str = (*em).to_string();
                let mid = msg_id.clone();
                react_row = react_row.child(
                    div()
                        .id(SharedString::from(format!("ctx_rx_{idx}")))
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(chat_listener(cx, &chat_jid, move |this, _, _, cx| {
                            this.send_reaction(&mid, &e_str, cx);
                            this.context_menu = None;
                            cx.notify();
                        }))
                        .child(emoji_sprites::render_emoji_cached_gpui(em, 18.0)),
                );
            }
            let m_rep = msg_id.clone();
            let b_rep = body.clone();
            let m_ed = msg_id.clone();
            let b_ed = body.clone();
            let m_fwd = msg_id.clone();
            let b_fwd = body.clone();
            let m_pin = msg_id.clone();
            let b_pin = body.clone();
            let m_star = msg_id.clone();
            let c_star = chat_jid.clone();
            let m_sel = msg_id.as_str().to_string();
            let b_copy = body.clone();
            let m_info = msg_id.clone();
            let m_del = msg_id.clone();
            let c_del = chat_jid.clone();
            let m_rev = msg_id.clone();
            let c_rev = chat_jid.clone();
            let mut box_el = div()
                .flex()
                .flex_col()
                .w(px(224.0))
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(pal.bg_popover)
                .border_1()
                .border_color(pal.border_hairline)
                .shadow_lg()
                .child(react_row)
                .child(menu_item(
                    "ctx_msg_reply",
                    "Reply",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.reply_target = Some(crate::types::ReplyQuote {
                            message_id: m_rep.as_str().to_string(),
                            sender: if outgoing {
                                "You".into()
                            } else {
                                "Contact".into()
                            },
                            preview: b_rep.clone(),
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_copy",
                    "Copy text",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(formatting::strip_mention_markers(&b_copy));
                        }
                        this.notice_banner = Some("Message copied.".into());
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_fwd",
                    "Forward",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.modal_target_msg = Some((m_fwd.clone(), b_fwd.clone()));
                        this.inline_modal = InlineModal::Forward;
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_pin",
                    "Pin message",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.modal_target_msg = Some((m_pin.clone(), b_pin.clone()));
                        this.inline_modal = InlineModal::PinDuration;
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_star",
                    if starred {
                        "Unstar message"
                    } else {
                        "Star message"
                    },
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let next = !starred;
                        let _ = this.store.set_message_starred(&m_star, next);
                        if let Some(row) = this.messages.iter_mut().find(|r| r.id == m_star) {
                            row.starred = next;
                        }
                        this.send_cmd(WaCommand::StarMessage {
                            chat_jid: c_star.clone(),
                            message_id: m_star.clone(),
                            from_me: outgoing,
                            starred: next,
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_select",
                    "Select messages",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_message_selection(&m_sel, cx);
                        this.context_menu = None;
                        cx.notify();
                    })),
                ))
                .child(menu_item(
                    "ctx_msg_info",
                    "Message info",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.open_message_info(m_info.clone(), cx);
                        this.context_menu = None;
                        cx.notify();
                    })),
                ));
            if outgoing {
                box_el = box_el.child(menu_item(
                    "ctx_msg_edit",
                    "Edit message",
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.modal_target_msg = Some((m_ed.clone(), b_ed.clone()));
                        this.modal_input_a
                            .update(cx, |i, cx| i.set_value(b_ed.clone(), cx));
                        this.inline_modal = InlineModal::EditMessage;
                        this.context_menu = None;
                        cx.notify();
                    })),
                ));
            }
            box_el = box_el.child(menu_item(
                "ctx_msg_del_me",
                "Delete for me",
                true,
                Box::new(cx.listener(move |this, _, _, cx| {
                    let _ = this.store.delete_message_local(&m_del);
                    this.messages.retain(|r| r.id != m_del);
                    this.message_list_state.reset(this.messages.len());
                    this.send_cmd(WaCommand::DeleteMessageForMe {
                        chat_jid: c_del.clone(),
                        message_id: m_del.clone(),
                        from_me: outgoing,
                        ts,
                    });
                    this.context_menu = None;
                    cx.notify();
                })),
            ));
            if outgoing {
                box_el = box_el.child(menu_item(
                    "ctx_msg_del_all",
                    "Delete for everyone",
                    true,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        let _ = this.store.mark_message_deleted(&m_rev);
                        if let Some(r) = this.messages.iter_mut().find(|r| r.id == m_rev) {
                            r.deleted = true;
                        }
                        this.send_cmd(WaCommand::RevokeMessage {
                            chat_jid: c_rev.clone(),
                            message_id: m_rev.clone(),
                        });
                        this.context_menu = None;
                        cx.notify();
                    })),
                ));
            }
            (pos, box_el)
        }
    };

    let left_px = f32::from(pos.x).max(8.0);
    let top_px = f32::from(pos.y).max(8.0);
    let animated = canvas_fx::pop_in_overlay(
        "ctx_menu_anim",
        menu_box.into_any_element(),
        app.settings.reduced_motion,
    );

    div()
        .id("ctx_scrim")
        .occlude()
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.context_menu = None;
                cx.notify();
            }),
        )
        .child(
            gpui::anchored()
                .position(gpui::point(px(left_px), px(top_px)))
                .snap_to_window()
                .child(
                    div()
                        .occlude()
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .child(animated),
                ),
        )
        .into_any_element()
}

// ============================================================================
// 14. Privacy Blur Popover (`view_privacy_blur_popover`)
// ============================================================================

pub fn render_privacy_blur_popover(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let cfg = app.privacy_blur;
    let mut strength_row = div().flex().items_center().gap(px(6.0));
    for st in BlurStrength::ALL {
        strength_row = strength_row.child(choice_chip(
            SharedString::from(format!("pblur_st_{}", st.as_str())),
            st.label(),
            cfg.strength == st,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.privacy_blur.strength = st;
                this.sync_blurs(cx);
                let _ = this.store.save_privacy_blur(this.privacy_blur);
                cx.notify();
            }),
        ));
    }

    let card = div()
        .id("privacy_blur_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(320.0))
        .p(px(14.0))
        .rounded(px(14.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            svg()
                                .path(if cfg.enabled {
                                    "icons/eye_off.svg"
                                } else {
                                    "icons/eye.svg"
                                })
                                .size(px(18.0))
                                .text_color(pal.accent),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(14.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.text_primary)
                                        .child("Privacy Blur"),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(pal.text_muted)
                                        .child("Reveal on hover · Alt+X / Ctrl+Shift+B"),
                                ),
                        ),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(10.0))
                        .bg(if cfg.enabled {
                            pal.accent
                        } else {
                            pal.bg_chrome
                        })
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(if cfg.enabled {
                            pal.on_accent
                        } else {
                            pal.text_muted
                        })
                        .child(if cfg.enabled { "ACTIVE" } else { "OFF" }),
                ),
        )
        .child(div().h(px(1.0)).w_full().bg(pal.border_hairline))
        .child(toggle_switch_row(
            "pblur_master",
            "Enable Privacy Blur",
            "Master switch for masking",
            cfg.enabled,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Master, cx)),
        ))
        .child(div().h(px(1.0)).w_full().bg(pal.border_hairline))
        .child(toggle_switch_row(
            "pblur_msgs",
            "All messages in chat",
            "Gaussian blur all message bubbles in chat",
            cfg.blur_messages,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Messages, cx)),
        ))
        .child(toggle_switch_row(
            "pblur_prev",
            "Last message preview",
            "Blur recent message previews in chat list",
            cfg.blur_previews,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Previews, cx)),
        ))
        .child(toggle_switch_row(
            "pblur_contacts",
            "Group / Contact names",
            "Blur chat titles, headers & sender names",
            cfg.blur_contacts,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Contacts, cx)),
        ))
        .child(toggle_switch_row(
            "pblur_avatars",
            "Profile pictures",
            "Gaussian blur contact & group avatars",
            cfg.blur_profile_pics,
            pal,
            cx.listener(|this, _, _, cx| {
                this.toggle_privacy_blur(PrivacyBlurField::ProfilePics, cx)
            }),
        ))
        .child(toggle_switch_row(
            "pblur_media",
            "Media preview",
            "Gaussian blur inline photos, videos & stickers",
            cfg.blur_media,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Media, cx)),
        ))
        .child(toggle_switch_row(
            "pblur_gallery",
            "Media gallery",
            "Blur thumbnails in Media, Links & Docs drawer",
            cfg.blur_media_gallery,
            pal,
            cx.listener(|this, _, _, cx| {
                this.toggle_privacy_blur(PrivacyBlurField::MediaGallery, cx)
            }),
        ))
        .child(toggle_switch_row(
            "pblur_composer",
            "Text input",
            "Blur draft message composer input",
            cfg.blur_composer,
            pal,
            cx.listener(|this, _, _, cx| this.toggle_privacy_blur(PrivacyBlurField::Composer, cx)),
        ))
        .child(toggle_switch_row(
            "pblur_hover",
            "Reveal on hover",
            "Unblur individual messages & rows on mouseover",
            cfg.unblur_on_hover,
            pal,
            cx.listener(|this, _, _, cx| {
                this.toggle_privacy_blur(PrivacyBlurField::UnblurOnHover, cx)
            }),
        ))
        .child(div().h(px(1.0)).w_full().bg(pal.border_hairline))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Blur intensity"),
                )
                .child(strength_row),
        )
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(div().flex_1().child(primary_btn(
                    "pblur_all_on",
                    "Blur all",
                    pal,
                    cx.listener(|this, _, _, cx| this.set_privacy_blur_all(true, cx)),
                )))
                .child(div().flex_1().child(subtle_btn(
                    "pblur_all_off",
                    "Disable all",
                    pal,
                    cx.listener(|this, _, _, cx| this.set_privacy_blur_all(false, cx)),
                ))),
        );

    div()
        .id("privacy_blur_scrim")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.show_privacy_blur_popover = false;
                cx.notify();
            }),
        )
        .child(
            div()
                .absolute()
                .left(px(72.0))
                .bottom(px(68.0))
                .child(canvas_fx::pop_in_overlay(
                    "privacy_blur_pop_anim",
                    card.into_any_element(),
                    app.settings.reduced_motion,
                )),
        )
        .into_any_element()
}

// ============================================================================
// 15. Account Switcher Overlay (`view_account_switcher_overlay`)
// ============================================================================

pub fn render_account_switcher_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let total = app.account_registry.accounts.len();
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(14.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.text_primary)
                .child("WhatsApp Accounts"),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .child("Switch between Personal and Business sessions inside one app."),
        );

    for acct in &app.account_registry.accounts {
        let is_active = acct.id == app.account_registry.active_id;
        let id_switch = acct.id.clone();
        let id_remove = acct.id.clone();
        let badge = if acct.is_business {
            "Business"
        } else {
            "Personal"
        };
        let sub = if acct.phone_hint.is_empty() {
            badge.to_string()
        } else {
            format!("{badge} · {}", acct.phone_hint)
        };
        list = list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(if is_active {
                    pal.accent_dim
                } else {
                    pal.bg_card_inner
                })
                .border_1()
                .border_color(if is_active {
                    pal.accent
                } else {
                    pal.border_hairline
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_1()
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(if is_active {
                            pal.accent
                        } else {
                            pal.text_muted
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(pal.text_primary)
                                        .child(acct.label.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(pal.text_muted)
                                        .child(sub),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(if is_active {
                            div()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.accent)
                                .child("Active")
                                .into_any_element()
                        } else {
                            primary_btn(
                                SharedString::from(format!("acc_pop_sw_{}", acct.id)),
                                "Switch",
                                pal,
                                cx.listener(move |this, _, window, cx| {
                                    this.switch_account(&id_switch, window, cx);
                                    this.show_account_switcher = false;
                                    cx.notify();
                                }),
                            )
                        })
                        .when(total > 1, |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("acc_pop_rm_{}", acct.id)))
                                    .p(px(5.0))
                                    .rounded(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.bg_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.account_registry
                                            .remove_account(&this.root_data_dir, &id_remove);
                                        cx.notify();
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/delete.svg")
                                            .size(px(14.0))
                                            .text_color(pal.danger),
                                    ),
                            )
                        }),
                ),
        );
    }

    list = list
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(4.0))
                .bg(pal.border_hairline),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(input_wrap(app.new_account_input.clone(), pal))
                .child(primary_btn(
                    "acc_pop_add",
                    "+ Add",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let lbl = this.new_account_input.read(cx).value().trim().to_string();
                        let n = this.account_registry.accounts.len() + 1;
                        let name = if lbl.is_empty() {
                            format!("Account {n}")
                        } else {
                            lbl
                        };
                        this.account_registry.add_account(&this.root_data_dir, name);
                        this.new_account_input.update(cx, |i, cx| i.clear(cx));
                        cx.notify();
                    }),
                )),
        );

    let card = div()
        .id("account_switcher_card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(px(344.0))
        .p(px(14.0))
        .rounded(px(14.0))
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .child(list);

    div()
        .id("account_switcher_scrim")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.show_account_switcher = false;
                cx.notify();
            }),
        )
        .child(
            div()
                .absolute()
                .left(px(72.0))
                .bottom(px(20.0))
                .child(canvas_fx::pop_in_overlay(
                    "account_switcher_anim",
                    card.into_any_element(),
                    app.settings.reduced_motion,
                )),
        )
        .into_any_element()
}

// ============================================================================
// 16. QR / Phone Pair Code / Passkey Auth Screen
// ============================================================================

pub fn render_auth_screen(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let status_msg = match &app.link_status {
        LinkStatus::Connecting => "Connecting to WhatsApp multi-device servers…".to_string(),
        LinkStatus::WaitingForQr(sec) => {
            format!("Scan QR code with WhatsApp on your phone ({sec}s)")
        }
        LinkStatus::LoggedOut => {
            "Session logged out. Scan a fresh QR code to reconnect.".to_string()
        }
        LinkStatus::Error(e) => format!("Connection error: {e}"),
        LinkStatus::Connected => "Connected".to_string(),
    };

    let card = div()
        .w(px(520.0))
        .p(px(28.0))
        .rounded(px(20.0))
        .bg(pal.bg_list)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.0))
        .child(
            div()
                .text_size(px(24.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.text_primary)
                .child("RustWisp · Native GPUI"),
        )
        .child(
            div()
                .text_size(px(13.5))
                .text_color(pal.text_muted)
                .child(status_msg),
        )
        .when_some(app.qr_image.as_ref(), |d, qr| {
            d.child(
                div()
                    .p(px(12.0))
                    .rounded(px(14.0))
                    .bg(rgb(0xFFFFFF))
                    .child(img(qr.clone()).w(px(240.0)).h(px(240.0))),
            )
        })
        .when_some(app.pair_code.as_ref(), |d, code| {
            d.child(
                div()
                    .px(px(20.0))
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .bg(pal.accent_dim)
                    .text_size(px(22.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(pal.accent)
                    .child(code.clone()),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(input_wrap(app.phone_pair_input.clone(), pal))
                .child(primary_btn(
                    "btn_phone_pair",
                    "Link with Phone",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let ph = this.phone_pair_input.read(cx).value().trim().to_string();
                        if !ph.is_empty() {
                            this.send_cmd(WaCommand::StartPhonePairing { phone_number: ph });
                        }
                    }),
                )),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .child("End-to-end encrypted · Zero WebView · Zero telemetry"),
        );

    #[cfg(feature = "passkey")]
    {
        card = card.child(subtle_btn(
            "auth_passkey",
            "Confirm Passkey",
            pal,
            cx.listener(|this, _, _, _| {
                this.send_cmd(WaCommand::ConfirmPasskey);
            }),
        ));
    }

    div()
        .size_full()
        .bg(pal.bg_app)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}
