//! Virtualized GPUI `uniform_list` Chat List matching 2025/2026 `web.whatsapp.com` geometry:
//! - `72px` fixed row height, `49px` circular avatar, inset bottom hairline at `margin-left: 76px`
//! - Green unread badge (`#21C063` / `#0B141A`), green persisted `Draft:` preview, agent assignment pill
//! - Filter pills (`All`, `Unread`, `Favorites`, `Groups`, plus custom lists & Business Labels)
//! - O(1) virtualized rendering: zero lag even with 1,000+ groups and DMs.

use crate::formatting;
use crate::store::sqlite::ChatRow;
use crate::types::{ChatAssignmentItem, MessageStatus};
use crate::ui::app::{ChatFilter, ContextMenuState, RightDrawerMode, SidebarTab, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::theme::{Palette, label_color};
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ObjectFit, RenderImage,
    SharedString, Styled, StyledImage, Window, div, img, prelude::*, px, svg, uniform_list,
};
use std::sync::Arc;

pub fn render_chat_list_pane(
    app: &mut WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let (filtered_indices, archived_count, unread_chats_count) = app.sidebar_indices(cx);
    let count = filtered_indices.len();
    let active_filter = app.chat_filter;
    let active_label_id = app.active_label_filter.clone();
    let active_custom_list_id = app.active_custom_list_filter.clone();
    let show_archived = app.show_archived;
    let search_input = app.search_input.clone();

    let mut pills = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(3.0))
        .py(px(6.0));

    let unread_pill_label = if unread_chats_count > 0 {
        format!("Unread {unread_chats_count}")
    } else {
        "Unread".to_string()
    };
    for (flt, id_key, title) in [
        (ChatFilter::All, "All", "All".to_string()),
        (ChatFilter::Unread, "Unread", unread_pill_label),
        (ChatFilter::Favorites, "Favorites", "Favourites".to_string()),
        (ChatFilter::Groups, "Groups", "Groups".to_string()),
        (ChatFilter::Locked, "Locked", "Locked".to_string()),
    ] {
        if flt == ChatFilter::Locked && !app.chats.iter().any(|chat| chat.locked) {
            continue;
        }
        let is_active = !app.show_unified_inbox
            && active_filter == flt
            && active_label_id.is_none()
            && active_custom_list_id.is_none();
        let bg = if is_active {
            pal.accent_dim
        } else {
            pal.bg_chrome
        };
        let fg = if is_active {
            pal.accent
        } else {
            pal.text_muted
        };
        pills = pills.child(
            div()
                .id(SharedString::from(format!("flt_{id_key}")))
                .flex_shrink_0()
                .px(px(12.0))
                .py(px(5.0))
                .rounded(px(16.0))
                .bg(bg)
                .text_color(fg)
                .text_size(px(13.0))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_unified_inbox = false;
                    this.chat_filter = flt;
                    this.active_label_filter = None;
                    this.active_custom_list_filter = None;
                    cx.notify();
                }))
                .child(title),
        );
    }

    if app.settings.unified_inbox_enabled {
        let is_active = app.show_unified_inbox;
        pills = pills.child(
            div()
                .id("flt_unified_inbox")
                .flex_shrink_0()
                .px(px(12.0))
                .py(px(5.0))
                .rounded(px(16.0))
                .bg(if is_active {
                    pal.accent_dim
                } else {
                    pal.bg_chrome
                })
                .text_color(if is_active {
                    pal.accent
                } else {
                    pal.text_muted
                })
                .text_size(px(12.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_unified_inbox = !this.show_unified_inbox;
                    if this.show_unified_inbox {
                        this.refresh_unified_inbox(cx);
                    } else {
                        cx.notify();
                    }
                }))
                .child("Unified"),
        );
    }

    for cl in &app.custom_lists {
        let cl_id = cl.id.clone();
        let cl_name = cl.name.clone();
        let is_active = active_custom_list_id.as_deref() == Some(cl.id.as_str());
        let bg = if is_active {
            pal.accent_dim
        } else {
            pal.bg_chrome
        };
        let fg = if is_active {
            pal.accent
        } else {
            pal.text_muted
        };
        pills = pills.child(
            div()
                .id(SharedString::from(format!("clist_{}", cl.id)))
                .flex_shrink_0()
                .px(px(11.0))
                .py(px(5.0))
                .rounded(px(16.0))
                .bg(bg)
                .text_color(fg)
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_custom_list_filter = Some(cl_id.clone());
                    this.active_label_filter = None;
                    cx.notify();
                }))
                .child(cl_name),
        );
    }

    for lbl in &app.labels {
        let lid = lbl.id.clone();
        let lname = lbl.name.clone();
        let dot = label_color(lbl.color);
        let is_active = active_label_id.as_deref() == Some(lbl.id.as_str());
        let bg = if is_active {
            pal.accent_dim
        } else {
            pal.bg_chrome
        };
        let fg = if is_active {
            pal.accent
        } else {
            pal.text_muted
        };
        pills = pills.child(
            div()
                .id(SharedString::from(format!("lbl_{}", lbl.id)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(16.0))
                .bg(bg)
                .text_color(fg)
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_label_filter = Some(lid.clone());
                    this.active_custom_list_filter = None;
                    cx.notify();
                }))
                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(dot))
                .child(lname),
        );
    }

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(16.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .child(
            div()
                .text_size(px(21.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.text_primary)
                .child(if show_archived { "Archived" } else { "Chats" }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .id("btn_new_chat")
                        .p(px(8.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_directory(window, cx);
                        }))
                        .child(
                            svg()
                                .path("icons/new_chat.svg")
                                .size(px(20.0))
                                .text_color(pal.text_secondary),
                        ),
                )
                .child(
                    div()
                        .id("btn_chat_menu")
                        .p(px(8.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_chat_menu = !this.show_chat_menu;
                            this.show_header_menu = false;
                            this.context_menu = None;
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path("icons/menu.svg")
                                .size(px(20.0))
                                .text_color(pal.text_secondary),
                        ),
                ),
        );

    let search_bar = div().px(px(14.0)).pb(px(6.0)).child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .h(px(38.0))
            .px(px(14.0))
            .rounded(px(20.0))
            .bg(pal.bg_chrome)
            .child(
                svg()
                    .path("icons/search.svg")
                    .size(px(16.0))
                    .text_color(pal.text_muted),
            )
            .child(div().flex_1().child(search_input)),
    );

    let archive_banner: Option<AnyElement> = if archived_count > 0 {
        Some(
            div()
                .id("btn_toggle_archived")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(18.0))
                .py(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .border_b_1()
                .border_color(pal.border_hairline)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_archived = !this.show_archived;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            svg()
                                .path("icons/archive.svg")
                                .size(px(18.0))
                                .text_color(pal.accent),
                        )
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(pal.text_primary)
                                .child(if show_archived {
                                    "Back to Chats"
                                } else {
                                    "Archived"
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.accent)
                        .child(format!("{archived_count}")),
                )
                .into_any_element(),
        )
    } else {
        None
    };

    let indices_for_list = filtered_indices;
    let list_el = uniform_list(
        "wa_chat_list",
        count,
        cx.processor(
            move |this, range: std::ops::Range<usize>, _window: &mut Window, cx| {
                let _timer = crate::profile::Timer::new("sidebar_rows");
                this.sidebar_avatars(&indices_for_list, range.clone(), cx);
                let mut out = Vec::with_capacity(range.len());
                for row_ix in range {
                    let Some(&chat_idx) = indices_for_list.get(row_ix) else {
                        continue;
                    };
                    let Some(chat) = this.chats.get(chat_idx) else {
                        continue;
                    };
                    let is_selected = this
                        .selected_jid
                        .as_ref()
                        .is_some_and(|s| s.as_str() == chat.jid.as_str());
                    let avatar = this.lookup_avatar(chat.jid.as_str());
                    let blurred_avatar = if this.privacy_blur.enabled && this.privacy_blur.blur_profile_pics {
                        this.lookup_blurred_avatar(chat.jid.as_str())
                    } else { None };
                    let draft = this.drafts_by_jid.get(chat.jid.as_str());
                    let assignment = this.chat_assignments.get(chat.jid.as_str());
                    let row_labels: Vec<(String, gpui::Rgba)> = this
                        .chat_labels
                        .get(chat.jid.as_str())
                        .map(|ids| {
                            ids.iter()
                                .filter_map(|lid| {
                                    this.labels
                                        .iter()
                                        .find(|l| &l.id == lid)
                                        .map(|l| (l.name.clone(), label_color(l.color)))
                                })
                                .take(1)
                                .collect()
                        })
                        .unwrap_or_default();
                    let (title, resolved_last_preview, time_str) = if let Some(text) = this.sidebar_text.get(chat.jid.as_str()) {
                        text.clone()
                    } else {
                        let resolved_last_preview = {
                            let body_resolved = formatting::strip_mention_markers(
                                &this.resolve_message_body(&chat.last_preview),
                            )
                            .replace('\n', " ");
                            if chat.jid.as_str().ends_with("@g.us") && !body_resolved.is_empty() {
                                if chat.last_from_me {
                                    format!("You: {body_resolved}")
                                } else if !chat.last_sender.trim().is_empty()
                                    && chat.last_sender != "Group member"
                                {
                                    let sname = this.resolve_group_sender_header(&chat.last_sender).0;
                                    if !sname.is_empty() {
                                        format!("{sname}: {body_resolved}")
                                    } else {
                                        body_resolved
                                    }
                                } else {
                                    body_resolved
                                }
                            } else {
                                body_resolved
                            }
                        };
                        let time = if chat.last_ts > 0 { formatting::format_chat_list_time(chat.last_ts) } else { String::new() };
                        let text = (SharedString::from(this.resolve_chat_title(chat)),
                            SharedString::from(resolved_last_preview), SharedString::from(time));
                        if this.sidebar_text.len() >= 512 { this.sidebar_text.clear(); }
                        this.sidebar_text.insert(chat.jid.to_string(), text.clone());
                        text
                    };
                    let jid_clone = chat.jid.clone();
                    let jid_ctx = chat.jid.clone();
                    let jid_hov = chat.jid.as_str().to_string();
                    let row_revealed = this.privacy_blur.unblur_on_hover
                        && this.hovered_chat_jid.as_deref() == Some(chat.jid.as_str());
                    let blur_contacts = this.privacy_blur.enabled
                        && this.privacy_blur.blur_contacts
                        && !row_revealed;
                    let blur_avatars = this.privacy_blur.enabled
                        && this.privacy_blur.blur_profile_pics
                        && !row_revealed;
                    let blur_previews = this.privacy_blur.enabled
                        && this.privacy_blur.blur_previews
                        && !row_revealed;
                    let blur_sigma = this.privacy_blur.strength.sigma_px();
                    let reduced_motion = this.settings.reduced_motion || !this.window_active;
                    let activity = this.activity_label(chat.jid.as_str()).map(|label| {
                        let text = if blur_previews || blur_contacts { "Active…".to_owned() } else { label };
                        (text, canvas_fx::typing_dots(pal, reduced_motion, cx))
                    });
                    let status_key = this.avatar_key(chat.jid.as_str());
                    let (status_total, status_seen) = this
                        .status_counts
                        .get(&status_key)
                        .copied()
                        .unwrap_or_default();
                    out.push(render_chat_row(
                        chat,
                        title,
                        resolved_last_preview,
                        time_str,
                        avatar,
                        blurred_avatar,
                        draft.map(String::as_str),
                        assignment,
                        &row_labels,
                        is_selected,
                        activity,
                        status_total,
                        status_seen,
                        blur_contacts,
                        blur_avatars,
                        blur_previews,
                        blur_sigma,
                        pal,
                        cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            let target = app.status_groups().iter()
                                .find(|g| app.avatar_key(&g.start().sender_jid) == status_key)
                                .map(|g| g.start().id.clone());
                            if let Some(id) = target {
                                app.active_tab = SidebarTab::Status;
                                app.right_drawer = RightDrawerMode::Closed;
                                app.select_status(&id, cx);
                            }
                        }),
                        cx.listener(move |app, _, window, cx| {
                            app.context_menu = None;
                            app.select_chat(jid_clone.clone(), window, cx);
                        }),
                        cx.listener(move |app, ev: &MouseDownEvent, _, cx| {
                            app.context_menu = Some(ContextMenuState::Chat {
                                jid: jid_ctx.clone(),
                                pos: ev.position,
                            });
                            cx.notify();
                        }),
                        cx.listener(move |app, &hovered, _, cx| {
                            if hovered {
                                if app.hovered_chat_jid.as_deref() != Some(jid_hov.as_str()) {
                                    app.hovered_chat_jid = Some(jid_hov.clone());
                                    if app.privacy_blur.enabled && app.privacy_blur.unblur_on_hover
                                    {
                                        cx.notify();
                                    }
                                }
                            } else if app.hovered_chat_jid.as_deref() == Some(jid_hov.as_str()) {
                                app.hovered_chat_jid = None;
                                if app.privacy_blur.enabled && app.privacy_blur.unblur_on_hover {
                                    cx.notify();
                                }
                            }
                        }),
                    ));
                }
                out
            },
        ),
    );

    let mut col = div()
        .flex()
        .flex_col()
        .h_full()
        .w(px(app.settings.sidebar_width as f32))
        .flex_shrink_0()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(header)
        .child(search_bar)
        .child(super::scrollbar::tags("chat_filter_pills", pills, &app.filter_scroll, pal))
        .when(app.picking_split, |d| {
            d.child(
                div()
                    .id("cancel_split_pick")
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(13.))
                    .bg(pal.accent_dim)
                    .text_color(pal.text_primary)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.picking_split = false;
                        cx.notify();
                    }))
                    .child("Choose a second chat   ·   Cancel"),
            )
        });

    if let Some(banner) = archive_banner {
        col = col.child(banner);
    }
    if app.chats.len() >= app.chat_limit
        && !(app.settings.unified_inbox_enabled && app.show_unified_inbox)
    {
        col = col.child(
            div()
                .id("older_chats")
                .px(px(16.))
                .py(px(8.))
                .text_size(px(13.))
                .text_color(pal.accent)
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .child("Load older chats")
                .on_click(cx.listener(|this, _, _, cx| this.load_more_chats(cx))),
        );
    }
    if app.settings.unified_inbox_enabled && app.show_unified_inbox {
        let ulist = uniform_list(
            "unified_inbox_scroll",
            app.unified_chats.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for ix in range {
                    let Some(urow) = app.unified_chats.get(ix) else {
                        continue;
                    };
                    let acc_id = urow.account_id.clone();
                    let jid_open = urow.chat.jid.clone();
                    let badge = if urow.is_business {
                        format!("BIZ · {}", urow.account_label)
                    } else {
                        urow.account_label.clone()
                    };
                    let title = if app.privacy_blur.enabled && app.privacy_blur.blur_contacts
                        || urow.chat.locked
                    {
                        "Chat".to_string()
                    } else if urow.chat.name.trim().is_empty() || urow.chat.name.contains("@lid") {
                        "WhatsApp user".to_string()
                    } else {
                        urow.chat.name.clone()
                    };
                    let u_initial = title
                        .chars()
                        .find(|c| c.is_alphanumeric())
                        .map(|c| c.to_ascii_uppercase().to_string())
                        .unwrap_or_else(|| "#".into());
                    let u_av =
                        if urow.chat.locked || urow.account_id != app.account_registry.active_id {
                            None
                        } else if app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics {
                            app.lookup_blurred_avatar(urow.chat.jid.as_str())
                        } else {
                            app.lookup_avatar(urow.chat.jid.as_str())
                        };
                    let u_time = if urow.chat.last_ts > 0 {
                        formatting::format_chat_list_time(urow.chat.last_ts)
                    } else {
                        String::new()
                    };
                    rows.push(
                        div()
                            .id(SharedString::from(format!("uni_row_{ix}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(72.0))
                            .w_full()
                            .px(px(13.0))
                            .gap(px(13.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.account_registry.active_id != acc_id {
                                    this.switch_account(&acc_id, window, cx);
                                    return;
                                }
                                this.select_chat(jid_open.clone(), window, cx);
                            }))
                            .child(if let Some(h) = u_av {
                                img(h)
                                    .w(px(49.0))
                                    .h(px(49.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element()
                            } else {
                                div()
                                    .w(px(49.0))
                                    .h(px(49.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(pal.bg_hover)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(17.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_secondary)
                                    .child(u_initial)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .gap(px(3.0))
                                    .overflow_hidden()
                                    .border_b_1()
                                    .border_color(pal.border_hairline)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .text_size(px(15.0))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(pal.text_primary)
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded(px(8.0))
                                                    .bg(if urow.is_business {
                                                        pal.accent_dim
                                                    } else {
                                                        pal.bg_chrome
                                                    })
                                                    .text_size(px(10.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(if urow.is_business {
                                                        pal.accent
                                                    } else {
                                                        pal.text_muted
                                                    })
                                                    .child(badge),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(px(11.5))
                                                    .text_color(if urow.chat.unread > 0 {
                                                        pal.accent
                                                    } else {
                                                        pal.text_muted
                                                    })
                                                    .child(u_time),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .text_size(px(13.0))
                                                    .text_color(pal.text_muted)
                                                    .child(
                                                        if urow.chat.locked
                                                            || app.privacy_blur.enabled
                                                                && app.privacy_blur.blur_previews
                                                        {
                                                            "Message".to_string()
                                                        } else {
                                                            formatting::strip_mention_markers(
                                                                &urow.chat.last_preview,
                                                            )
                                                        },
                                                    ),
                                            )
                                            .when(urow.chat.unread > 0, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .min_w(px(20.0))
                                                        .h(px(20.0))
                                                        .px(px(6.0))
                                                        .rounded_full()
                                                        .bg(pal.accent)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_size(px(11.5))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(pal.on_accent)
                                                        .child(urow.chat.unread.to_string()),
                                                )
                                            }),
                                    ),
                            ),
                    );
                }
                rows
            }),
        );
        col.child(super::scrollbar::sidebar(
            ulist, app.chat_scroll.clone(), pal, app.settings.reduced_motion,
        ))
            .into_any_element()
    } else if count == 0 {
        let no_history = app.chats.is_empty()
            && !show_archived
            && active_filter == ChatFilter::All
            && active_label_id.is_none()
            && active_custom_list_id.is_none()
            && app.search_input.read(cx).value().is_empty();
        col.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .p(px(24.0))
                .text_size(px(14.0))
                .text_color(pal.text_muted)
                .child(if no_history {
                    "No chats on this device yet."
                } else {
                    "No matching chats."
                })
                .when(no_history, |d| {
                    d.child(
                        div()
                            .id("request_recent_history")
                            .text_color(pal.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.history_requested {
                                    return;
                                }
                                if this
                                    .cmd_tx
                                    .try_send(WaCommand::RequestFullHistorySync {
                                        duration_days: Some(30),
                                    })
                                    .is_err()
                                {
                                    this.notice_banner =
                                        Some("Could not request chat history. Try again.".into());
                                } else {
                                    this.history_requested = true;
                                    cx.spawn(async move |weak, cx| {
                                        cx.background_executor()
                                            .timer(std::time::Duration::from_secs(30))
                                            .await;
                                        let _ = weak.update(cx, |this, cx| {
                                            this.history_requested = false;
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                }
                                cx.notify();
                            }))
                            .child(if app.history_requested {
                                "Waiting for your phone…"
                            } else {
                                "Sync last 30 days from phone"
                            }),
                    )
                }),
        )
        .into_any_element()
    } else {
        col.child(super::scrollbar::sidebar(
            list_el, app.chat_scroll.clone(), pal, app.settings.reduced_motion,
        ))
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_chat_row(
    chat: &ChatRow,
    display_title: SharedString,
    resolved_preview: SharedString,
    time_str: SharedString,
    avatar: Option<Arc<RenderImage>>,
    blurred_avatar: Option<Arc<RenderImage>>,
    draft: Option<&str>,
    assignment: Option<&ChatAssignmentItem>,
    row_labels: &[(String, gpui::Rgba)],
    is_selected: bool,
    activity: Option<(String, AnyElement)>,
    status_total: usize,
    status_seen: usize,
    blur_contacts: bool,
    blur_avatars: bool,
    blur_previews: bool,
    blur_sigma: f32,
    pal: Palette,
    on_status: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_right_click: impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
    on_hover: impl Fn(&bool, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let av_size = if status_total > 0 { 42.0 } else { 49.0 };
    let inner_av: AnyElement = if blur_avatars {
        if let Some(bh) = blurred_avatar {
            img(bh)
                .w(px(av_size))
                .h(px(av_size))
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            canvas_fx::blurred_initial_avatar(pal.bg_hover, pal.text_secondary, av_size)
        }
    } else if let Some(img_handle) = avatar {
        img(img_handle)
            .w(px(av_size))
            .h(px(av_size))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        crate::ui::app::person_avatar(chat.jid.as_str(), av_size, pal)
    };
    let mut av_box = div()
        .relative()
        .w(px(49.0))
        .h(px(49.0))
        .flex_shrink_0()
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(inner_av);
    if status_total > 0 {
        av_box = av_box.child(canvas_fx::status_ring_arcs(
            status_total,
            status_seen,
            49.0,
            pal,
        ));
    }
    let av_el = if status_total > 0 {
        av_box.id("open_chat_status").cursor_pointer().on_click(on_status).into_any_element()
    } else {
        av_box.into_any_element()
    };

    let mut preview_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .flex_1()
        .min_w_0()
        .overflow_hidden();

    if let Some((label, dots)) = activity {
        preview_row = preview_row
            .child(dots)
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(pal.accent)
                    .truncate().child(label),
            );
    } else if let Some(d) = draft.filter(|s| !s.trim().is_empty()) {
        preview_row = preview_row
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent)
                    .child("Draft:"),
            )
            .child(if blur_previews {
                canvas_fx::gaussian_blurred_line(d.trim(), pal.text_muted, 13.0, blur_sigma)
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(pal.text_muted)
                    .child(d.trim().replace('\n', " "))
                    .into_any_element()
            });
    } else {
        if chat.last_from_me {
            let (icon_path, tick_col) = match chat.last_status {
                MessageStatus::Pending => ("icons/clock.svg", pal.text_muted),
                MessageStatus::Sent => ("icons/tick_single.svg", pal.text_muted),
                MessageStatus::Delivered => ("icons/tick_double.svg", pal.text_muted),
                MessageStatus::Read => ("icons/tick_double.svg", pal.tick_read),
                MessageStatus::Played => ("icons/tick_double.svg", pal.tick_read),
            };
            preview_row = preview_row.child(
                svg()
                    .path(icon_path)
                    .flex_shrink_0()
                    .w(px(15.0))
                    .h(px(10.0))
                    .text_color(tick_col),
            );
        }
        let clean_prev = resolved_preview;
        preview_row = preview_row.child(if blur_previews {
            canvas_fx::gaussian_blurred_line(&clean_prev, pal.text_muted, 13.0, blur_sigma)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .truncate()
                .text_size(px(13.0))
                .text_color(pal.text_muted)
                .child(clean_prev)
                .into_any_element()
        });
    }

    let mut badges = div().flex().flex_shrink_0().items_center().gap(px(5.0));
    for (lname, lcol) in row_labels {
        let bg_tint = canvas_fx::with_alpha(*lcol, 0.22);
        badges = badges.child(
            div()
                .max_w(px(54.))
                .truncate()
                .px(px(5.5))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(bg_tint)
                .text_size(px(9.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(*lcol)
                .child(lname.to_uppercase()),
        );
    }
    if let Some(assign) = assignment {
        badges = badges.child(
            div()
                .px(px(6.0))
                .py(px(1.5))
                .rounded(px(8.0))
                .bg(pal.accent_dim)
                .text_size(px(10.5))
                .text_color(pal.accent)
                .max_w(px(64.))
                .truncate()
                .child(assign.agent_name.clone()),
        );
    }
    if chat.locked {
        badges = badges.child(
            svg()
                .path("icons/lock.svg")
                .size(px(12.5))
                .text_color(pal.text_muted),
        );
    }
    if chat.favorite {
        badges = badges.child(
            svg()
                .path("icons/starred.svg")
                .size(px(12.5))
                .text_color(gpui::rgb(0xF5A623)),
        );
    }
    if chat.muted_until > 0 {
        badges = badges.child(
            svg()
                .path("icons/mute.svg")
                .size(px(14.0))
                .text_color(pal.text_muted),
        );
    }
    if chat.pinned {
        badges = badges.child(
            svg()
                .path("icons/pin.svg")
                .size(px(13.0))
                .text_color(pal.text_muted),
        );
    }
    if chat.unread > 0 {
        badges = badges.child(
            div()
                .min_w(px(20.0))
                .h(px(20.0))
                .px(px(6.0))
                .rounded_full()
                .bg(pal.accent)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.on_accent)
                .child(format!("{}", chat.unread)),
        );
    }

    div()
        .id(SharedString::from(format!("chat_row_{}", chat.jid)))
        .flex()
        .flex_row()
        .items_center()
        .h(px(72.0))
        .w_full()
        .px(px(13.0))
        .gap(px(13.0))
        .bg(if is_selected {
            pal.bg_selected
        } else {
            pal.bg_list
        })
        .cursor_pointer()
        .hover(|s| {
            s.bg(if is_selected {
                pal.bg_selected
            } else {
                pal.bg_hover
            })
        })
        .on_hover(on_hover)
        .on_click(on_click)
        .on_mouse_down(MouseButton::Right, on_right_click)
        .child(av_el)
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(px(3.0))
                .overflow_hidden()
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(if blur_contacts {
                            canvas_fx::gaussian_blurred_line(
                                &display_title,
                                pal.text_primary,
                                15.0,
                                blur_sigma,
                            )
                        } else {
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .truncate()
                                .text_size(px(15.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(pal.text_primary)
                                .child(display_title)
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .text_color(if chat.unread > 0 {
                                    pal.accent
                                } else {
                                    pal.text_muted
                                })
                                .child(time_str),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(preview_row)
                        .child(badges),
                ),
        )
        .into_any_element()
}
