//! Phase 3 — 1:1 2-Column Split-Pane Ecosystem & WhatsApp Business Views matching GitHub RustWisp.
//! Preserves 100% of all GPUI backend `WaCommand` bindings across Calls, Channels, Communities,
//! Business Tools (Profile/Hours/Catalog/Collections/Orders/Away/Greeting/AI Modes/Labels/Quick Replies/CRM/Team),
//! CTWA Advertise, Broadcast Campaigns, Meta AI & Sharable Events, and Starred Messages.

use crate::formatting;
use crate::types::{AutoReplyAudience, AutoReplySchedule, CrmCustomerProfile, Jid, MessageId};
use crate::ui::app::{BusinessSubTab, SidebarTab, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::settings_view::{
    choice_chip, detail_card, info_row, input_wrap, primary_btn, subtle_btn, subtle_danger_btn,
    toggle_switch_row,
};
use crate::ui::theme::{Palette, label_color};
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, ObjectFit, SharedString, Styled, StyledImage,
    Window, div, img, prelude::*, px, svg,
};

fn format_follower_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

// Calls and statuses use ordinary scrolling containers, not a list range.
// Defer only the missing avatars whose boxes intersect the current clip.
pub(crate) fn visible_avatar(app: &WaGpuiApp, jid: &str, size: f32, pal: Palette, cx: &Context<WaGpuiApp>) -> AnyElement {
    let avatar = avatar_circle(app, jid, "", size, pal);
    if app.lookup_avatar(jid).is_some() { return avatar; }
    let jid = jid.to_owned();
    let weak = cx.weak_entity();
    div().size(px(size)).flex_shrink_0().on_children_prepainted(move |children, window, cx| {
        if !children.iter().any(|b| b.intersects(&window.content_mask().bounds)) { return; }
        let weak = weak.clone();
        let jid = jid.clone();
        window.defer(cx, move |_, cx| {
            let _ = weak.update(cx, |app, cx| app.queue_visible_avatars([jid], cx));
        });
    }).child(avatar).into_any_element()
}

pub(crate) fn avatar_circle(app: &WaGpuiApp, jid: &str, _name: &str, size: f32, pal: Palette) -> AnyElement {
    let blur_av = app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics;
    if blur_av {
        if let Some(bh) = app.lookup_blurred_avatar(jid) {
            return img(bh)
                .w(px(size))
                .h(px(size))
                .flex_shrink_0()
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element();
        }
        return canvas_fx::blurred_initial_avatar(pal.bg_hover, pal.text_secondary, size);
    }
    if let Some(h) = app.lookup_avatar(jid) {
        img(h)
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        crate::ui::app::person_avatar(jid, size, pal)
    }
}

// ============================================================================
// 1. CALLS — 2-Column Split-Pane (`render_calls_sidebar` + `render_calls_detail`)
// ============================================================================

pub fn render_calls_view(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let view = div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(render_calls_sidebar(app, pal, cx))
        .child(render_calls_detail(app, pal, cx))
        .into_any_element();
    canvas_fx::fade_in_panel("calls_view_anim", view, 140, app.settings.reduced_motion)
}

fn render_calls_sidebar(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let q_lower = app
        .calls_search_input
        .read(cx)
        .value()
        .trim()
        .to_lowercase();
    let missed_only = app.calls_missed_only;

    let filter_row = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(choice_chip(
                    "calls_flt_all",
                    "All",
                    !missed_only,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.calls_missed_only = false;
                        cx.notify();
                    }),
                ))
                .child(choice_chip(
                    "calls_flt_missed",
                    "Missed",
                    missed_only,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.calls_missed_only = true;
                        cx.notify();
                    }),
                )),
        )
        .child(
            div()
                .id("calls_new_hub")
                .w(px(30.0))
                .h(px(30.0))
                .rounded_full()
                .bg(pal.accent)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected_call_id = None;
                    cx.notify();
                }))
                .child(
                    svg()
                        .path("icons/phone_plus.svg")
                        .size(px(15.0))
                        .text_color(pal.on_accent),
                ),
        );

    let search_bar = div().px(px(14.0)).child(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(36.0))
            .px(px(12.0))
            .rounded(px(18.0))
            .bg(pal.bg_chrome)
            .border_1()
            .border_color(pal.border_hairline)
            .child(
                svg()
                    .path("icons/search.svg")
                    .size(px(14.0))
                    .text_color(pal.text_muted),
            )
            .child(div().flex_1().child(app.calls_search_input.clone())),
    );

    let mut list = div()
        .id("calls_sidebar_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(4.0))
        .gap(px(4.0));

    // Favourites
    list = list.child(
        div()
            .px(px(6.0))
            .pt(px(8.0))
            .pb(px(4.0))
            .text_size(px(12.0))
            .text_color(pal.text_muted)
            .child("Favourites"),
    );
    let fav_chats: Vec<(String, String)> = app
        .chats
        .iter()
        .filter(|c| c.favorite)
        .take(4)
        .map(|c| (c.jid.as_str().to_string(), app.resolve_chat_title(c)))
        .collect();
    if fav_chats.is_empty() {
        list = list.child(
            div()
                .id("calls_add_fav")
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(8.0))
                .py(px(7.0))
                .rounded(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_tab = SidebarTab::Chats;
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(38.0))
                        .h(px(38.0))
                        .rounded_full()
                        .bg(pal.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/user_plus.svg")
                                .size(px(17.0))
                                .text_color(pal.on_accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_primary)
                        .child("Add favourite"),
                ),
        );
    } else {
        for (ix, (fjid, fname)) in fav_chats.into_iter().enumerate() {
            let is_g = fjid.ends_with("@g.us");
            let j_call = fjid.clone();
            let n_call = fname.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("calls_fav_{ix}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .py(px(7.0))
                    .rounded(px(10.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.start_call(&j_call, &n_call, false, is_g, cx);
                    }))
                    .child(visible_avatar(app, &fjid, 38., pal, cx))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(14.0))
                            .text_color(pal.text_primary)
                            .truncate()
                            .child(fname),
                    )
                    .child(
                        svg()
                            .path("icons/calls.svg")
                            .size(px(15.0))
                            .text_color(pal.accent),
                    ),
            );
        }
    }

    // Recent grouped call rows
    list = list.child(
        div()
            .px(px(6.0))
            .pt(px(12.0))
            .pb(px(4.0))
            .text_size(px(12.0))
            .text_color(pal.text_muted)
            .child("Recent"),
    );

    struct CallGroup<'a> {
        latest: &'a crate::types::CallLogEntry,
        display_name: String,
        day_key: Option<(i16, i8, i8)>,
        count: usize,
        missed_count: usize,
    }
    let mut groups: Vec<CallGroup<'_>> = Vec::new();
    for entry in &app.call_logs {
        if missed_only && !entry.missed {
            continue;
        }
        let disp = app.resolve_contact_label(&entry.peer_jid);
        if !q_lower.is_empty()
            && !disp.to_lowercase().contains(&q_lower)
            && !entry.peer_jid.to_lowercase().contains(&q_lower)
        {
            continue;
        }
        let dk = formatting::local_day_key(entry.ts);
        // Match Official WhatsApp: only collapse CONSECUTIVE calls with the same contact,
        // same direction/missed/media kind, and same calendar day (never hide Missed under Outgoing!).
        if let Some(last) = groups.last_mut()
            && last.display_name == disp
            && last.day_key == dk
            && last.latest.from_me == entry.from_me
            && last.latest.missed == entry.missed
            && last.latest.is_video == entry.is_video
        {
            last.count += 1;
            if entry.missed {
                last.missed_count += 1;
            }
        } else {
            groups.push(CallGroup {
                latest: entry,
                display_name: disp,
                day_key: dk,
                count: 1,
                missed_count: usize::from(entry.missed),
            });
        }
    }

    if groups.is_empty() {
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(14.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_primary)
                        .child(if missed_only {
                            "No missed calls"
                        } else {
                            "No synced call history yet"
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Incoming, outgoing, and missed WhatsApp calls appear here."),
                ),
        );
    } else {
        for (ix, g) in groups.into_iter().enumerate() {
            let c = g.latest;
            let active = app.selected_call_id.as_deref() == Some(c.call_id.as_str());
            let cid = c.call_id.clone();
            let status_label = if c.missed {
                if g.missed_count > 1 {
                    format!("Missed ({})", g.missed_count)
                } else {
                    "Missed".to_string()
                }
            } else if c.from_me {
                if g.count > 1 {
                    format!("Outgoing ({})", g.count)
                } else {
                    "Outgoing".to_string()
                }
            } else if g.count > 1 {
                format!("Incoming ({})", g.count)
            } else {
                "Incoming".to_string()
            };
            let status_icon = if c.missed {
                "icons/call_missed.svg"
            } else if c.from_me {
                "icons/call_outgoing.svg"
            } else {
                "icons/call_incoming.svg"
            };
            let status_col = if c.missed { pal.danger } else { pal.text_muted };

            list = list.child(
                div()
                    .id(SharedString::from(format!("call_grp_{ix}")))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(10.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(if active { pal.bg_hover } else { pal.bg_list })
                    .cursor_pointer()
                    .hover(|s| s.bg(if active { pal.bg_hover } else { pal.bg_chrome }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_call_id = Some(cid.clone());
                        cx.notify();
                    }))
                    .child(visible_avatar(app, &c.peer_jid, 40., pal, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .overflow_hidden()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(14.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(if c.missed {
                                                pal.danger
                                            } else {
                                                pal.text_primary
                                            })
                                            .truncate()
                                            .child(g.display_name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(pal.text_muted)
                                            .child(formatting::format_chat_list_time(c.ts)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        svg()
                                            .path(status_icon)
                                            .size(px(13.0))
                                            .text_color(status_col),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(status_col)
                                            .child(status_label),
                                    ),
                            ),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .w(px(app.settings.sidebar_width as f32))
        .flex_shrink_0()
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .gap(px(8.0))
        .child(
            div()
                .px(px(16.0))
                .pt(px(14.0))
                .pb(px(4.0))
                .text_size(px(22.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.text_primary)
                .child("Calls"),
        )
        .child(filter_row)
        .child(search_bar)
        .child(list)
        .into_any_element()
}

fn render_calls_detail(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    if let Some(selected) = app
        .selected_call_id
        .as_deref()
        .and_then(|id| app.call_logs.iter().find(|c| c.call_id == id))
    {
        let peer_jid = selected.peer_jid.clone();
        let peer_name = app.resolve_contact_label(&peer_jid);
        let is_grp = peer_jid.ends_with("@g.us");
        let j_chat = Jid::new(peer_jid.clone());
        let j_v = peer_jid.clone();
        let n_v = peer_name.clone();
        let j_a = peer_jid.clone();
        let n_a = peer_name.clone();

        let peer_calls: Vec<&crate::types::CallLogEntry> = app
            .call_logs
            .iter()
            .filter(|x| {
                x.peer_jid == peer_jid || app.resolve_contact_label(&x.peer_jid) == peer_name
            })
            .collect();

        let mut rows = div().flex().flex_col().gap(px(10.0));
        let mut last_day = String::new();
        for entry in peer_calls {
            let day = formatting::format_date_divider(entry.ts);
            if day != last_day {
                rows = rows.child(
                    div()
                        .pt(px(4.0))
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child(day.clone()),
                );
                last_day = day;
            }
            let icon = if entry.missed {
                "icons/call_missed.svg"
            } else if entry.from_me {
                "icons/call_outgoing.svg"
            } else {
                "icons/call_incoming.svg"
            };
            let icon_col = if entry.missed {
                pal.danger
            } else {
                pal.text_muted
            };
            let label = format!(
                "{} {} call at {}",
                if entry.missed {
                    "Missed"
                } else if entry.from_me {
                    "Outgoing"
                } else {
                    "Incoming"
                },
                if entry.is_video { "video" } else { "voice" },
                formatting::format_local_time(entry.ts)
            );
            let right_status = if entry.missed {
                "Unanswered".to_string()
            } else if entry.duration_secs > 0 {
                format!(
                    "{}m {:02}s",
                    entry.duration_secs / 60,
                    entry.duration_secs % 60
                )
            } else if entry.from_me {
                "No answer".to_string()
            } else {
                "Answered".to_string()
            };
            rows = rows.child(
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
                            .child(svg().path(icon).size(px(15.0)).text_color(icon_col))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(pal.text_primary)
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.text_muted)
                            .child(right_status),
                    ),
            );
        }

        return div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(pal.bg_app)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(24.0))
                    .py(px(14.0))
                    .bg(pal.bg_chrome)
                    .border_b_1()
                    .border_color(pal.border_hairline)
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child("Call info"),
                    )
                    .child(icon_btn(
                        "call_info_close",
                        "icons/close.svg",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.selected_call_id = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .id("call_info_scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(24.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(720.0))
                            .p(px(18.0))
                            .rounded(px(14.0))
                            .bg(pal.bg_list)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(avatar_circle(
                                                app, &peer_jid, &peer_name, 44.0, pal,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(16.0))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(pal.text_primary)
                                                    .child(peer_name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.0))
                                            .child(icon_btn(
                                                "ci_chat",
                                                "icons/chats.svg",
                                                pal,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.active_tab = SidebarTab::Chats;
                                                    this.select_chat(j_chat.clone(), window, cx);
                                                }),
                                            ))
                                            .child(icon_btn(
                                                "ci_vid",
                                                "icons/video.svg",
                                                pal,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.start_call(&j_v, &n_v, true, is_grp, cx);
                                                }),
                                            ))
                                            .child(icon_btn(
                                                "ci_aud",
                                                "icons/calls.svg",
                                                pal,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.start_call(&j_a, &n_a, false, is_grp, cx);
                                                }),
                                            )),
                                    ),
                            )
                            .child(div().h(px(1.0)).w_full().bg(pal.border_hairline))
                            .child(rows),
                    ),
            )
            .into_any_element();
    }

    // Calls Hub (Create / Join Call Links + Quick Dial)
    let mut link_col = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(div().text_size(px(12.5)).text_color(pal.text_muted).child(
            "Generate a reusable end-to-end encrypted WhatsApp Call Link or join an existing room.",
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .child(primary_btn(
                    "btn_call_link_audio",
                    "Create Voice Call Link",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::CreateCallLink { video: false });
                    }),
                ))
                .child(subtle_btn(
                    "btn_call_link_video",
                    "Create Video Call Link",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::CreateCallLink { video: true });
                    }),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(input_wrap(app.eco_input_a.clone(), pal))
                .child(subtle_btn(
                    "btn_prev_call_link",
                    "Preview",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let tok = this.eco_input_a.read(cx).value().trim().to_string();
                        if !tok.is_empty() {
                            this.send_cmd(WaCommand::PreviewCallLink {
                                token_or_url: tok,
                                video: false,
                            });
                        }
                    }),
                ))
                .child(primary_btn(
                    "btn_join_call_voice",
                    "Join Voice",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let tok = this.eco_input_a.read(cx).value().trim().to_string();
                        if !tok.is_empty() {
                            this.send_cmd(WaCommand::JoinCallLink {
                                token_or_url: tok,
                                video: false,
                            });
                        }
                    }),
                ))
                .child(subtle_btn(
                    "btn_join_call_video",
                    "Join Video",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let tok = this.eco_input_a.read(cx).value().trim().to_string();
                        if !tok.is_empty() {
                            this.send_cmd(WaCommand::JoinCallLink {
                                token_or_url: tok,
                                video: true,
                            });
                        }
                    }),
                )),
        );

    if let Some(prev) = &app.call_link_preview {
        link_col = link_col.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_secondary)
                .child(prev.clone()),
        );
    }
    if let Some(link) = &app.last_call_link {
        let link_copy = link.clone();
        link_col = link_col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(pal.accent_dim)
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.accent)
                        .child(link.clone()),
                )
                .child(primary_btn(
                    "btn_copy_clink",
                    "Copy link",
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(link_copy.clone());
                        }
                        this.notice_banner = Some("Call link copied.".into());
                        cx.notify();
                    }),
                )),
        );
    }

    let mut dial_col = div().flex().flex_col().gap(px(6.0));
    for (ix, ch) in app.chats.iter().filter(|c| !c.archived).take(8).enumerate() {
        let is_g = ch.jid.as_str().ends_with("@g.us");
        let jid_s = ch.jid.as_str().to_string();
        let title = app.resolve_chat_title(ch);
        let j_a = jid_s.clone();
        let n_a = title.clone();
        let j_v = jid_s.clone();
        let n_v = title.clone();
        dial_col = dial_col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(pal.bg_card_inner)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(visible_avatar(app, &jid_s, 34., pal, cx))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .text_color(pal.text_primary)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(icon_btn(
                            SharedString::from(format!("qd_a_{ix}")),
                            "icons/calls.svg",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.start_call(&j_a, &n_a, false, is_g, cx);
                            }),
                        ))
                        .child(icon_btn(
                            SharedString::from(format!("qd_v_{ix}")),
                            "icons/video.svg",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.start_call(&j_v, &n_v, true, is_g, cx);
                            }),
                        )),
                ),
        );
    }

    detail_pane_shell(
        "icons/calls.svg",
        "Calls",
        "Choose a recent call or share a call link.",
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(detail_card("Call Links", link_col, pal))
            .when(app.chats.iter().any(|c| !c.archived), |d| {
                d.child(detail_card("Quick dial", dial_col, pal))
            }),
        pal,
    )
}

// ============================================================================
// 2. CHANNELS — 2-Column Split-Pane (`render_channels_sidebar` + `render_channel_detail`)
// ============================================================================

pub fn render_channels_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let view = div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(render_channels_sidebar(app, pal, cx))
        .child(render_channel_detail(app, pal, cx))
        .into_any_element();
    canvas_fx::fade_in_panel("channels_view_anim", view, 140, app.settings.reduced_motion)
}

fn render_channels_sidebar(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let top_actions = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .px(px(12.0))
        .child(input_wrap(app.eco_input_a.clone(), pal))
        .child(input_wrap(app.eco_input_b.clone(), pal))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(primary_btn(
                    "ch_join_inv",
                    "Follow Link",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let invite_code = this.eco_input_a.read(cx).value().trim().to_string();
                        if !invite_code.is_empty() {
                            this.send_cmd(WaCommand::JoinChannelByInvite { invite_code });
                        }
                    }),
                ))
                .child(subtle_btn(
                    "ch_create_new",
                    "+ Create",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let name = this.eco_input_a.read(cx).value().trim().to_string();
                        let desc = this.eco_input_b.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            this.send_cmd(WaCommand::CreateChannel {
                                name,
                                description: (!desc.is_empty()).then_some(desc),
                            });
                        }
                    }),
                ))
                .child(subtle_btn(
                    "ch_explore",
                    "Explore",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let query = this.eco_input_a.read(cx).value().trim().to_string();
                        this.send_cmd(WaCommand::BrowseChannelsDirectory { query });
                    }),
                ))
                .child(subtle_btn(
                    "ch_cats",
                    "Categories",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::FetchChannelCategories);
                    }),
                )),
        );

    let mut list = div()
        .id("channels_sidebar_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(4.0));

    if let Some(err) = &app.channels_error {
        list = list.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(pal.bg_card_inner)
                .text_size(px(12.0))
                .text_color(pal.danger)
                .child(err.clone()),
        );
    }

    if !app.directory_channels.is_empty() {
        list = list.child(
            div()
                .px(px(6.0))
                .py(px(4.0))
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.accent)
                .child(format!("Discover ({})", app.directory_channels.len())),
        );
        for (ix, dc) in app.directory_channels.iter().take(10).enumerate() {
            let jid_f = dc.jid.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(pal.text_primary)
                                    .truncate()
                                    .child(dc.name.clone()),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.text_muted).child(
                                format!("{} followers", format_follower_count(dc.subscribers)),
                            )),
                    )
                    .child(primary_btn(
                        SharedString::from(format!("dir_fol_{ix}")),
                        "Follow",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FollowChannel { jid: jid_f.clone() });
                        }),
                    )),
            );
        }
        list = list.child(
            div()
                .px(px(6.0))
                .pt(px(8.0))
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .child("Followed channels"),
        );
    }

    if app.channels.is_empty() {
        list = list.child(
            div()
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_primary)
                        .child("No followed channels yet"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Click Refresh, Explore, or paste an invite code above."),
                ),
        );
    } else {
        let query = app.channel_search.read(cx).value().trim().to_lowercase();
        for (ix, ch) in app
            .channels
            .iter()
            .enumerate()
            .filter(|(_, c)| query.is_empty() || c.name.to_lowercase().contains(&query))
        {
            let active = app.selected_channel_jid.as_deref() == Some(ch.jid.as_str());
            let jid_open = ch.jid.clone();
            let sub = if !ch.last_preview.trim().is_empty() {
                formatting::strip_mention_markers(&ch.last_preview).replace('\n', " ")
            } else if ch.subscribers > 0 {
                format!("{} followers", format_follower_count(ch.subscribers))
            } else if !ch.description.trim().is_empty() {
                ch.description.trim().replace('\n', " ")
            } else {
                "WhatsApp Channel".to_string()
            };
            let ch_time = if ch.last_ts > 0 {
                formatting::format_chat_list_time(ch.last_ts)
            } else {
                String::new()
            };
            let ch_unread = ch.unread_count;
            list = list.child(
                div()
                    .id(SharedString::from(format!("ch_row_{ix}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(if active { pal.bg_hover } else { pal.bg_list })
                    .cursor_pointer()
                    .hover(|s| s.bg(if active { pal.bg_hover } else { pal.bg_chrome }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.fetch_posts(jid_open.clone(), None, cx);
                        this.send_cmd(WaCommand::SubscribeChannelLive {
                            jid: jid_open.clone(),
                        });
                        cx.notify();
                    }))
                    .child(avatar_circle(app, &ch.jid, &ch.name, 42.0, pal))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(14.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(pal.text_primary)
                                            .truncate()
                                            .child(ch.name.clone()),
                                    )
                                    .when(ch.verified, |d| {
                                        d.child(
                                            svg()
                                                .path("icons/verified.svg")
                                                .size(px(14.0))
                                                .text_color(pal.accent),
                                        )
                                    })
                                    .when(!ch_time.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(11.0))
                                                .text_color(if ch_unread > 0 {
                                                    pal.accent
                                                } else {
                                                    pal.text_muted
                                                })
                                                .child(ch_time),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(pal.text_muted)
                                            .truncate()
                                            .child(
                                                if app.privacy_blur.enabled
                                                    && app.privacy_blur.blur_previews
                                                {
                                                    "Update".into()
                                                } else {
                                                    sub
                                                },
                                            ),
                                    )
                                    .when(ch.muted, |d| {
                                        d.child(
                                            svg()
                                                .path("icons/mute.svg")
                                                .size(px(12.0))
                                                .text_color(pal.text_muted),
                                        )
                                    })
                                    .when(ch_unread > 0, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .min_w(px(19.0))
                                                .h(px(19.0))
                                                .px(px(5.0))
                                                .rounded_full()
                                                .bg(pal.accent)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_size(px(10.5))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(pal.on_accent)
                                                .child(ch_unread.to_string()),
                                        )
                                    }),
                            ),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .w(px(app.settings.sidebar_width as f32))
        .flex_shrink_0()
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .pt(px(14.0))
                .pb(px(4.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Channels"),
                )
                .child(subtle_btn(
                    "ch_refresh",
                    "Refresh",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::FetchChannels);
                    }),
                )),
        )
        .child(
            div()
                .flex()
                .px(px(12.))
                .gap(px(6.))
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(input_wrap(app.channel_search.clone(), pal)),
                )
                .child(subtle_btn(
                    "channel_tools",
                    if app.channel_tools {
                        "Close"
                    } else {
                        "Explore / Create"
                    },
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.channel_tools = !this.channel_tools;
                        cx.notify();
                    }),
                )),
        )
        .when(app.channel_tools, |d| d.child(top_actions))
        .child(list)
        .into_any_element()
}

fn render_channel_detail(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let Some(sel_jid) = app.selected_channel_jid.clone() else {
        let mut cat_col = div().flex().flex_col().gap(px(12.0));
        if app.channel_categories.is_empty() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .h_full()
                .bg(pal.bg_app)
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .p(px(28.0))
                .child(
                    div()
                        .w(px(78.0))
                        .h(px(78.0))
                        .rounded_full()
                        .bg(pal.accent_dim)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(svg().path("icons/channels.svg").size(px(36.0)).text_color(pal.accent)),
                )
                .child(
                    div()
                        .text_size(px(24.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(pal.text_primary)
                        .child("Discover channels"),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_size(px(13.0))
                        .text_color(pal.text_muted)
                        .child("Entertainment, sports, news, lifestyle, people and more. Follow the channels that interest you."),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .pt(px(4.0))
                        .child(primary_btn(
                            "ch_empty_explore",
                            "Explore channels",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchChannelCategories);
                                this.send_cmd(WaCommand::BrowseChannelsDirectory { query: String::new() });
                            }),
                        ))
                        .child(subtle_btn(
                            "ch_empty_refresh",
                            "Refresh subscribed",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchChannels);
                            }),
                        )),
                )
                .into_any_element();
        } else {
            for (cix, cat) in app.channel_categories.iter().enumerate() {
                let mut crow = div().flex().flex_col().gap(px(6.0));
                for (ix, dc) in cat.channels.iter().take(6).enumerate() {
                    let jid_f = dc.jid.clone();
                    crow = crow.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_card_inner)
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(pal.text_primary)
                                    .child(format!(
                                        "{} · {} followers",
                                        dc.name,
                                        format_follower_count(dc.subscribers)
                                    )),
                            )
                            .child(primary_btn(
                                SharedString::from(format!("cat_fol_{cix}_{ix}")),
                                "Follow",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::FollowChannel { jid: jid_f.clone() });
                                }),
                            )),
                    );
                }
                cat_col = cat_col.child(detail_card(&cat.category, crow, pal));
            }
        }
        return detail_pane_shell(
            "icons/channels.svg",
            "Channels",
            "Select a channel on the left or explore public categories",
            cat_col,
            pal,
        );
    };

    let ch_opt = app.channels.iter().find(|c| c.jid == sel_jid);
    let ch_name = ch_opt
        .map(|c| c.name.clone())
        .unwrap_or_else(|| sel_jid.clone());
    let ch_muted = ch_opt.is_some_and(|c| c.muted);
    let is_admin = ch_opt.is_some_and(|c| c.is_admin);
    let ch_subs = ch_opt.map(|c| c.subscribers).unwrap_or(0);

    let j_mute = sel_jid.clone();
    let j_leave = sel_jid.clone();
    let j_sim = sel_jid.clone();
    let j_enf = sel_jid.clone();
    let j_post = sel_jid.clone();
    let j_img = sel_jid.clone();
    let j_poll = sel_jid.clone();
    let j_upd = sel_jid.clone();
    let j_pic = sel_jid.clone();
    let j_rmpic = sel_jid.clone();
    let j_fol = sel_jid.clone();
    let j_adm = sel_jid.clone();
    let j_ins = sel_jid.clone();
    let j_add = sel_jid.clone();
    let j_amute = sel_jid.clone();
    let j_inv = sel_jid.clone();
    let j_acc = sel_jid.clone();
    let j_pend = sel_jid.clone();
    let j_rev = sel_jid.clone();
    let j_prof = sel_jid.clone();
    let j_own = sel_jid.clone();
    let j_dem = sel_jid.clone();
    let j_del = sel_jid.clone();

    let header_actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .child(subtle_btn(
            "ch_det_mute",
            if ch_muted { "Unmute" } else { "Mute" },
            pal,
            cx.listener(move |this, _, _, _| {
                this.send_cmd(WaCommand::ToggleMuteChannel {
                    jid: j_mute.clone(),
                    muted: !ch_muted,
                });
            }),
        ))
        .child(subtle_btn(
            "ch_det_sim",
            "Similar",
            pal,
            cx.listener(move |this, _, _, _| {
                this.send_cmd(WaCommand::FetchSimilarChannels { jid: j_sim.clone() });
            }),
        ))
        .when(is_admin, |d| {
            d.child(subtle_btn(
                "ch_det_enf",
                "Enforcements",
                pal,
                cx.listener(move |this, _, _, _| {
                    this.send_cmd(WaCommand::FetchChannelEnforcements { jid: j_enf.clone() });
                }),
            ))
        })
        .child(subtle_danger_btn(
            "ch_det_leave",
            "Unfollow",
            pal,
            cx.listener(move |this, _, _, _| {
                this.send_cmd(WaCommand::LeaveChannel {
                    jid: j_leave.clone(),
                });
            }),
        ));

    let mut posts_col = div().flex().flex_col().gap(px(8.0));
    if let Some(err) = &app.channel_posts_error {
        posts_col = posts_col.child(
            div()
                .text_size(px(12.0))
                .text_color(pal.danger)
                .child(err.clone()),
        );
    }
    if app.active_channel_posts.is_empty() && !app.channel_loading {
        posts_col = posts_col.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No posts loaded yet for this channel."),
        );
    } else {
        for (pix, post) in app.active_channel_posts.iter().enumerate() {
            if pix == 0
                || formatting::local_day_key(app.active_channel_posts[pix - 1].ts)
                    != formatting::local_day_key(post.ts)
            {
                posts_col = posts_col.child(
                    div().flex().justify_center().py(px(6.)).child(
                        div()
                            .px(px(11.))
                            .py(px(5.))
                            .rounded(px(7.))
                            .bg(pal.bg_date_pill)
                            .text_size(px(12.))
                            .text_color(pal.text_secondary)
                            .child(formatting::format_date_divider(post.ts)),
                    ),
                );
            }
            let post_key = format!("channel_{}_{}", sel_jid, post.message_id);
            let collapsed =
                post.body.chars().count() > 680 && !app.expanded_messages.contains(&post_key);
            let body = if collapsed {
                post.body.chars().take(680).collect()
            } else {
                post.body.clone()
            };
            let text = if app.privacy_blur.enabled && app.privacy_blur.blur_messages {
                canvas_fx::gaussian_blurred_text(
                    &body,
                    pal.text_primary,
                    14.,
                    app.privacy_blur.strength.sigma_px(),
                    320.,
                    3,
                )
            } else {
                crate::ui::message_view::render_formatted_spans(app, &post_key, &body, pal, cx)
            };
            let open = post.local_path.clone();
            let open_id = MessageId::new(post.message_id.clone());
            let sid = post.server_id;
            let pj_rx = sel_jid.clone();
            let pj_dl = sel_jid.clone();
            let pj_ed = sel_jid.clone();
            let pj_pin = sel_jid.clone();
            let pj_ai = sel_jid.clone();
            let pj_paid = sel_jid.clone();
            let pj_pv = sel_jid.clone();
            let pj_rs = sel_jid.clone();
            let pj_rm = sel_jid.clone();
            let mid_ed = post.message_id.clone();
            let mid_rm = post.message_id.clone();
            let picture = post
                .local_path
                .iter()
                .chain(post.thumb_path.iter())
                .find_map(|path| {
                    if app.privacy_blur.enabled && app.privacy_blur.blur_media {
                        app.lookup_blurred_media(path)
                    } else {
                        app.media_images.get(path).cloned()
                    }
                });
            let mut vote_buttons = div().flex().flex_wrap().gap(px(6.0));
            for (index, option) in post.poll_options.iter().enumerate() {
                let name = option.clone();
                let jid = sel_jid.clone();
                vote_buttons = vote_buttons.child(subtle_btn(
                    SharedString::from(format!("cp_vote_{pix}_{index}")),
                    option,
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::VoteChannelPoll {
                            jid: jid.clone(),
                            server_id: sid,
                            option_names: vec![name.clone()],
                        });
                    }),
                ));
            }

            let rx_summary: String = post
                .reactions
                .iter()
                .take(6)
                .map(|(em, cnt)| format!("{em} {cnt}"))
                .collect::<Vec<_>>()
                .join("  ");

            posts_col = posts_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_incoming)
                    .max_w(px(560.))
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.0))
                            .text_color(pal.text_muted)
                            .child(post.media_label.clone().unwrap_or_default())
                            .child(formatting::format_local_time(post.ts)),
                    )
                    .when_some(picture, |d, image| {
                        d.child(
                            img(image)
                                .w_full()
                                .h(px(240.0))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .when(!body.trim().is_empty(), |d| d.child(text))
                    .when(collapsed, |d| {
                        d.child(subtle_btn(
                            SharedString::from(format!("expand_{pix}")),
                            "Read more",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.expanded_messages.insert(post_key.clone());
                                cx.notify();
                            }),
                        ))
                    })
                    .when_some(open, |d, path| {
                        d.child(subtle_btn(
                            SharedString::from(format!("open_{pix}")),
                            "Open media",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.open_lightbox(path.clone(), open_id.clone(), cx);
                            }),
                        ))
                    })
                    .when(!post.poll_options.is_empty(), |d| d.child(vote_buttons))
                    .when(!rx_summary.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.accent)
                                .child(rx_summary),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(subtle_btn(
                                SharedString::from(format!("cp_rx_{pix}")),
                                "React",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::ReactToChannelPost {
                                        jid: pj_rx.clone(),
                                        server_id: sid,
                                        emoji: "👍".into(),
                                    });
                                }),
                            ))
                            .when_some(
                                post.media_kind
                                    .filter(|_| post.local_path.is_none() && post.server_id != 0),
                                |d, kind| {
                                    d.child(subtle_btn(
                                        SharedString::from(format!("cp_dl_{pix}")),
                                        "Download",
                                        pal,
                                        cx.listener(move |this, _, _, _| {
                                            this.send_cmd(WaCommand::DownloadChannelMedia {
                                                channel_jid: pj_dl.clone(),
                                                server_id: sid,
                                                kind,
                                            });
                                        }),
                                    ))
                                },
                            )
                            .when(is_admin, |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_ed_{pix}")),
                                    "Edit",
                                    pal,
                                    cx.listener(move |this, _, _, cx| {
                                        let new_text =
                                            this.eco_input_b.read(cx).value().trim().to_string();
                                        if !new_text.is_empty() {
                                            this.send_cmd(WaCommand::EditChannelPost {
                                                jid: pj_ed.clone(),
                                                message_id: mid_ed.clone(),
                                                new_text,
                                            });
                                        }
                                    }),
                                ))
                            })
                            .when(is_admin, |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_pin_{pix}")),
                                    "Pin",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::PinChannelPost {
                                            jid: pj_pin.clone(),
                                            server_id: sid,
                                            pin: true,
                                        });
                                    }),
                                ))
                            })
                            .when(is_admin, |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_ai_{pix}")),
                                    "Label AI",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::LabelChannelPostAi {
                                            jid: pj_ai.clone(),
                                            server_id: sid,
                                        });
                                    }),
                                ))
                            })
                            .when(is_admin, |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_paid_{pix}")),
                                    "Label Paid",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::LabelChannelPostPaidPartnership {
                                            jid: pj_paid.clone(),
                                            server_id: sid,
                                        });
                                    }),
                                ))
                            })
                            .when(is_admin && !post.poll_options.is_empty(), |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_pv_{pix}")),
                                    "Poll Voters",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::FetchChannelPollVoters {
                                            jid: pj_pv.clone(),
                                            server_id: sid,
                                        });
                                    }),
                                ))
                            })
                            .when(is_admin, |d| {
                                d.child(subtle_btn(
                                    SharedString::from(format!("cp_rs_{pix}")),
                                    "Reactors",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::FetchChannelReactionSenders {
                                            jid: pj_rs.clone(),
                                            server_id: sid,
                                        });
                                    }),
                                ))
                            })
                            .when(is_admin, |d| {
                                d.child(subtle_danger_btn(
                                    SharedString::from(format!("cp_rm_{pix}")),
                                    "Delete",
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::DeleteChannelPost {
                                            jid: pj_rm.clone(),
                                            message_id: mid_rm.clone(),
                                        });
                                    }),
                                ))
                            }),
                    ),
            );
        }
    }

    if app.channel_loading {
        posts_col = posts_col.child(
            div()
                .text_size(px(13.))
                .text_color(pal.text_muted)
                .child("Loading updates…"),
        );
    } else if app.channel_next.is_some() || app.channel_posts_error.is_some() {
        let id = sel_jid.clone();
        let next = app.channel_next;
        posts_col = posts_col.child(subtle_btn(
            "older_updates",
            if app.channel_posts_error.is_some() {
                "Retry"
            } else {
                "Load earlier updates"
            },
            pal,
            cx.listener(move |this, _, _, cx| this.fetch_posts(id.clone(), next, cx)),
        ));
    }

    // Composer & Admin Tools card
    let composer_card = detail_card(
        "Publish & Admin Tools",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(input_wrap(app.eco_input_a.clone(), pal))
                    .child(input_wrap(app.eco_input_b.clone(), pal)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(primary_btn(
                        "ch_post_txt",
                        "Post Text",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let text = this.eco_input_a.read(cx).value().trim().to_string();
                            if !text.is_empty() {
                                this.send_cmd(WaCommand::PostChannelText {
                                    jid: j_post.clone(),
                                    text,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_post_img",
                        "Post Image",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(path) = rfd::FileDialog::new().pick_file() {
                                let cap = this.eco_input_a.read(cx).value().trim().to_string();
                                this.send_cmd(WaCommand::PostChannelImage {
                                    jid: j_img.clone(),
                                    path,
                                    caption: (!cap.is_empty()).then_some(cap),
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_post_poll",
                        "Post Poll",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let question = this.eco_input_a.read(cx).value().trim().to_string();
                            let options: Vec<String> = this
                                .eco_input_b
                                .read(cx)
                                .value()
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !question.is_empty() && options.len() >= 2 {
                                this.send_cmd(WaCommand::PostChannelPoll {
                                    jid: j_poll.clone(),
                                    question,
                                    options,
                                    selectable_count: 1,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_upd_meta",
                        "Update Info",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let n = this.eco_input_a.read(cx).value().trim().to_string();
                            let d = this.eco_input_b.read(cx).value().trim().to_string();
                            this.send_cmd(WaCommand::UpdateChannel {
                                jid: j_upd.clone(),
                                name: (!n.is_empty()).then_some(n),
                                description: (!d.is_empty()).then_some(d),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_set_pic",
                        "Set Picture",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            if let Some(path) = rfd::FileDialog::new().pick_file()
                                && let Ok(jpeg) = std::fs::read(&path)
                            {
                                this.send_cmd(WaCommand::SetChannelPicture {
                                    jid: j_pic.clone(),
                                    jpeg,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_rm_pic",
                        "Remove Picture",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::RemoveChannelPicture {
                                jid: j_rmpic.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_followers",
                        "Followers",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchChannelFollowers { jid: j_fol.clone() });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_insights",
                        "Insights",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchChannelInsights { jid: j_ins.clone() });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_adm_info",
                        "Admin Info",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchChannelAdminInfo { jid: j_adm.clone() });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_addons",
                        "My Add-Ons",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchChannelMyAddOns { jid: j_add.clone() });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_adm_mute",
                        "Admin Mute",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::SetChannelAdminMute {
                                jid: j_amute.clone(),
                                muted: true,
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_inv_adm",
                        "Invite Admin",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let user_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !user_jid.is_empty() {
                                this.send_cmd(WaCommand::InviteChannelAdmin {
                                    jid: j_inv.clone(),
                                    user_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_acc_adm",
                        "Accept Invite",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::AcceptChannelAdminInvite {
                                jid: j_acc.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_pend_inv",
                        "Pending Invites",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchChannelPendingInvites {
                                jid: j_pend.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_rev_inv",
                        "Revoke Invite",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let user_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !user_jid.is_empty() {
                                this.send_cmd(WaCommand::RevokeChannelAdminInvite {
                                    jid: j_rev.clone(),
                                    user_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_adm_prof",
                        "Admin Profile",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let display_name = this.eco_input_b.read(cx).value().trim().to_string();
                            if !display_name.is_empty() {
                                this.send_cmd(WaCommand::UpdateChannelAdminProfile {
                                    jid: j_prof.clone(),
                                    display_name,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_chg_owner",
                        "Transfer Owner",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let user_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !user_jid.is_empty() {
                                this.send_cmd(WaCommand::ChangeChannelOwner {
                                    jid: j_own.clone(),
                                    user_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ch_demote_adm",
                        "Demote Admin",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let user_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !user_jid.is_empty() {
                                this.send_cmd(WaCommand::DemoteChannelAdmin {
                                    jid: j_dem.clone(),
                                    user_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "ch_delete",
                        "Delete Channel",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::DeleteChannel { jid: j_del.clone() });
                        }),
                    )),
            )
            .when(!app.channel_insights_summary.is_empty(), |d| {
                d.child(info_row("Insights", &app.channel_insights_summary, pal))
            })
            .when(!app.channel_admin_summary.is_empty(), |d| {
                d.child(info_row("Admin info", &app.channel_admin_summary, pal))
            })
            .when(!app.channel_followers.is_empty(), |d| {
                d.child(info_row(
                    "Loaded followers",
                    &app.channel_followers
                        .iter()
                        .take(6)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                    pal,
                ))
            })
            .when(!app.channel_enforcements.is_empty(), |d| {
                let mut ecol = div().flex().flex_col().gap(px(4.0));
                for enf in &app.channel_enforcements {
                    ecol = ecol.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.danger)
                            .child(format!("{} · {}", enf.state, enf.reason)),
                    );
                }
                d.child(ecol)
            }),
        pal,
    );

    let sub_line = if ch_subs > 0 {
        format!("{} followers", format_follower_count(ch_subs))
    } else {
        "Channel".to_string()
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .bg(pal.bg_app)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(24.0))
                .py(px(14.0))
                .bg(pal.bg_chrome)
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(avatar_circle(app, &sel_jid, &ch_name, 40.0, pal))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(17.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.text_primary)
                                        .child(ch_name),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_muted)
                                        .child(sub_line),
                                ),
                        ),
                )
                .child(header_actions),
        )
        .child(
            div()
                .id(SharedString::from(format!("ch_detail_{sel_jid}")))
                .flex()
                .flex_col()
                .flex_1()
                .overflow_y_scroll()
                .items_center()
                .p(px(24.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(820.0))
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(posts_col)
                        .when(is_admin, |view| view.child(composer_card)),
                ),
        )
        .into_any_element()
}

// ============================================================================
// 3. COMMUNITIES — 2-Column Split-Pane (`render_communities_sidebar` + `render_community_detail`)
// ============================================================================

pub fn render_communities_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let view = div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(render_communities_sidebar(app, pal, cx))
        .child(render_community_detail(app, pal, cx))
        .into_any_element();
    canvas_fx::fade_in_panel(
        "communities_view_anim",
        view,
        140,
        app.settings.reduced_motion,
    )
}

fn render_communities_sidebar(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut list = div()
        .id("comm_sidebar_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(6.0));

    if let Some(err) = &app.communities_error {
        list = list.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(pal.bg_card_inner)
                .text_size(px(12.0))
                .text_color(pal.danger)
                .child(err.clone()),
        );
    }

    if app.communities.is_empty() {
        list =
            list.child(
                div()
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(pal.text_primary)
                            .child("No Communities found"),
                    )
                    .child(div().text_size(px(12.0)).text_color(pal.text_muted).child(
                        "Communities you belong to and their linked subgroups appear here.",
                    )),
            );
    } else {
        let communities = gpui::uniform_list(
            "community_cards",
            app.communities.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let mut out = Vec::with_capacity(range.len());
                let mut visible = Vec::new();
                for ix in range {
                    let Some(comm) = app.communities.get(ix) else {
                        continue;
                    };
                    visible.push(comm.jid.clone());
                    visible.extend(comm.subgroups.iter().take(3).map(|(jid, _)| jid.clone()));
                    let active = app.selected_community_jid.as_deref() == Some(comm.jid.as_str());
                    let cjid_sel = comm.jid.clone();
                    let cjid_view = comm.jid.clone();
                    let mut block = div().flex().flex_col().h(px(272.)).gap(px(2.0)).child(
                        div()
                            .id(SharedString::from(format!("comm_hdr_{ix}")))
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .px(px(10.0))
                            .py(px(9.0))
                            .rounded(px(10.0))
                            .bg(if active { pal.bg_hover } else { pal.bg_list })
                            .cursor_pointer()
                            .hover(|s| s.bg(if active { pal.bg_hover } else { pal.bg_chrome }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_community(cjid_sel.clone(), cx);
                            }))
                            .child(avatar_circle(app, &comm.jid, &comm.name, 42., pal))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(14.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .truncate()
                                    .child(comm.name.clone()),
                            ),
                    );

                    for (sg_ix, (sg_jid, sg_name)) in comm.subgroups.iter().take(3).enumerate() {
                        let sg_open = Jid::new(sg_jid.clone());
                        let chat = app.chats.iter().find(|c| c.jid.as_str() == sg_jid);
                        let preview = if app.privacy_blur.enabled && app.privacy_blur.blur_previews
                        {
                            String::new()
                        } else {
                            chat.map(|c| {
                                formatting::strip_mention_markers(&c.last_preview)
                                    .replace(['\r', '\n'], " ")
                            })
                            .unwrap_or_default()
                        };
                        block = block.child(
                            div()
                                .id(SharedString::from(format!("comm_sg_{ix}_{sg_ix}")))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(pal.bg_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.active_tab = SidebarTab::Chats;
                                    this.select_chat(sg_open.clone(), window, cx);
                                }))
                                .child(visible_avatar(app, sg_jid, 32., pal, cx))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(pal.text_primary)
                                                .truncate()
                                                .child(if sg_name.contains("@g.us") {
                                                    "Group".into()
                                                } else {
                                                    sg_name.clone()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(pal.text_muted)
                                                .truncate()
                                                .whitespace_nowrap()
                                                .child(preview),
                                        ),
                                )
                                .when_some(chat, |d, c| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap(px(4.))
                                            .text_size(px(11.))
                                            .text_color(pal.text_muted)
                                            .when(c.last_ts > 0, |d| {
                                                d.child(formatting::format_chat_list_time(
                                                    c.last_ts,
                                                ))
                                            })
                                            .when(c.unread > 0, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(6.))
                                                        .rounded_full()
                                                        .bg(pal.accent)
                                                        .text_color(pal.on_accent)
                                                        .child(c.unread.to_string()),
                                                )
                                            }),
                                    )
                                }),
                        );
                    }

                    block = block
                        .child(
                            div()
                                .id(SharedString::from(format!("comm_all_{ix}")))
                                .px(px(14.0))
                                .py(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(pal.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_community(cjid_view.clone(), cx);
                                }))
                                .child("View all"),
                        )
                        .child(
                            div()
                                .h(px(1.0))
                                .w_full()
                                .my(px(4.0))
                                .bg(pal.border_hairline),
                        );
                    out.push(block);
                }
                app.queue_visible_avatars(visible, cx);
                out
            }),
        )
        .flex_1()
        .w_full();
        list = list.child(communities);
    }

    div()
        .flex()
        .flex_col()
        .w(px(app.settings.sidebar_width as f32))
        .flex_shrink_0()
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(14.0))
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Communities"),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(subtle_btn(
                            "comm_new_sel",
                            if app.community_create {
                                "Cancel"
                            } else {
                                "+ New"
                            },
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.selected_community_jid = None;
                                this.community_create = !this.community_create;
                                this.eco_input_a.update(cx, |i, cx| i.clear(cx));
                                this.eco_input_b.update(cx, |i, cx| i.clear(cx));
                                cx.notify();
                            }),
                        ))
                        .child(subtle_btn(
                            "comm_refresh",
                            "Refresh",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchCommunities);
                            }),
                        )),
                ),
        )
        .child(list)
        .into_any_element()
}

fn render_community_detail(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    if !app.community_create && app.selected_community_jid.is_none() {
        return div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .bg(pal.bg_app)
            .child(
                svg()
                    .path("icons/communities.svg")
                    .size(px(52.))
                    .text_color(pal.accent),
            )
            .child(
                div()
                    .text_size(px(23.))
                    .text_color(pal.text_primary)
                    .child("Communities"),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(pal.text_muted)
                    .child("Choose a community to see its groups and announcements."),
            )
            .into_any_element();
    }
    let Some(comm) = app
        .selected_community_jid
        .as_deref()
        .and_then(|jid| app.communities.iter().find(|c| c.jid == jid))
    else {
        return detail_pane_shell(
            "icons/communities.svg",
            "Communities",
            "Bring related groups together under one announcement channel",
            detail_card(
                "Create a new Community",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text_muted)
                            .child("Enter a community name and optional description to create an umbrella community."),
                    )
                    .child(input_wrap(app.eco_input_a.clone(), pal))
                    .child(input_wrap(app.eco_input_b.clone(), pal))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(primary_btn(
                                "comm_create",
                                "Create Community",
                                pal,
                                cx.listener(|this, _, _, cx| {
                                    let name = this.eco_input_a.read(cx).value().trim().to_string();
                                    let desc = this.eco_input_b.read(cx).value().trim().to_string();
                                    if !name.is_empty() {
                                        this.send_cmd(WaCommand::CreateCommunity {
                                            name,
                                            description: (!desc.is_empty()).then_some(desc),
                                        });
                                    }
                                }),
                            ))
                            .child(subtle_btn(
                                "comm_sync_now",
                                "Refresh communities",
                                pal,
                                cx.listener(|this, _, _, _| {
                                    this.send_cmd(WaCommand::FetchCommunities);
                                }),
                            )),
                    ),
                pal,
            ),
            pal,
        );
    };

    let cjid = comm.jid.clone();
    let j_sub = cjid.clone();
    let j_sug = cjid.clone();
    let j_stat = cjid.clone();
    let j_csub = cjid.clone();
    let j_link = cjid.clone();
    let j_unlink = cjid.clone();
    let j_join = cjid.clone();
    let j_rmp = cjid.clone();
    let j_own = cjid.clone();
    let j_deact = cjid.clone();

    let mut sg_col = div().flex().flex_col().gap(px(8.0));
    if let Some((per_sg, total_mem)) = app.community_linked_stats.get(&cjid) {
        sg_col = sg_col.child(info_row(
            "Linked stats",
            &format!(
                "{total_mem} total member(s) across {} subgroup(s)",
                per_sg.len()
            ),
            pal,
        ));
    }
    if app.community_subgroups.is_empty() {
        sg_col = sg_col.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("Click Fetch Subgroups to load linked groups for this community."),
        );
    } else {
        let height = app.community_subgroups.len().min(7) as f32 * 56.;
        let groups = gpui::uniform_list(
            "linked_groups",
            app.community_subgroups.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let mut out = Vec::with_capacity(range.len());
                let mut visible = Vec::new();
                for ix in range {
                    let Some(sg) = app.community_subgroups.get(ix) else {
                        continue;
                    };
                    visible.push(sg.jid.clone());
                    let sg_open = Jid::new(sg.jid.clone());
                    out.push(
                        div()
                            .id(SharedString::from(format!("cdet_sg_{ix}")))
                            .flex()
                            .items_center()
                            .h(px(56.))
                            .gap(px(10.))
                            .child(avatar_circle(app, &sg.jid, &sg.subject, 34., pal))
                            .justify_between()
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_card_inner)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.active_tab = SidebarTab::Chats;
                                this.select_chat(sg_open.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.5))
                                    .text_color(pal.text_primary)
                                    .child(if sg.is_default_announcement {
                                        "Announcements".into()
                                    } else {
                                        sg.subject.clone()
                                    }),
                            )
                            .child(
                                div().text_size(px(11.5)).text_color(pal.text_muted).child(
                                    sg.participant_count
                                        .map(|n| format!("{n} members"))
                                        .unwrap_or_else(|| "Open".to_string()),
                                ),
                            ),
                    );
                }
                app.queue_visible_avatars(visible, cx);
                out
            }),
        )
        .w_full()
        .h(px(height))
        .flex_shrink_0();
        sg_col = sg_col.child(groups);
    }

    let admin_card = detail_card(
        "Subgroups, Suggestions & Ownership Controls",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(input_wrap(app.eco_input_a.clone(), pal))
                    .child(input_wrap(app.eco_input_b.clone(), pal)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(primary_btn(
                        "cdet_fetch_sg",
                        "Fetch Subgroups",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchCommunitySubgroups {
                                community_jid: j_sub.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_sug",
                        "Suggestions",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchCommunitySubgroupSuggestions {
                                community_jid: j_sug.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_stat",
                        "Linked Stats",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchCommunityLinkedStats {
                                community_jid: j_stat.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_csub",
                        "Create Subgroup",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let name = this.eco_input_a.read(cx).value().trim().to_string();
                            let participant_phones: Vec<String> = this
                                .eco_input_b
                                .read(cx)
                                .value()
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !name.is_empty() {
                                this.send_cmd(WaCommand::CreateCommunitySubgroup {
                                    community_jid: j_csub.clone(),
                                    name,
                                    participant_phones,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_link",
                        "Link Group",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let group_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !group_jid.is_empty() {
                                this.send_cmd(WaCommand::LinkSubgroupToCommunity {
                                    community_jid: j_link.clone(),
                                    group_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_unlink",
                        "Unlink Group",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let group_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !group_jid.is_empty() {
                                this.send_cmd(WaCommand::UnlinkSubgroupFromCommunity {
                                    community_jid: j_unlink.clone(),
                                    group_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_join",
                        "Join Subgroup",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let subgroup_jid = this.eco_input_a.read(cx).value().trim().to_string();
                            if !subgroup_jid.is_empty() {
                                this.send_cmd(WaCommand::JoinCommunitySubgroup {
                                    community_jid: j_join.clone(),
                                    subgroup_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_rmp",
                        "Remove Members",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let participant_jids: Vec<String> = this
                                .eco_input_b
                                .read(cx)
                                .value()
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !participant_jids.is_empty() {
                                this.send_cmd(WaCommand::RemoveCommunityParticipants {
                                    community_jid: j_rmp.clone(),
                                    participant_jids,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cdet_own",
                        "Transfer Owner",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let new_owner_jid =
                                this.eco_input_a.read(cx).value().trim().to_string();
                            if !new_owner_jid.is_empty() {
                                this.send_cmd(WaCommand::TransferCommunityOwnership {
                                    community_jid: j_own.clone(),
                                    new_owner_jid,
                                });
                            }
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "cdet_deact",
                        "Deactivate",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::DeactivateCommunity {
                                community_jid: j_deact.clone(),
                            });
                        }),
                    )),
            ),
        pal,
    );

    detail_pane_shell(
        "icons/communities.svg",
        &comm.name,
        &comm.description,
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(detail_card("Linked Subgroups", sg_col, pal))
            .when(app.community_admin(&comm.jid), |d| d.child(admin_card)),
        pal,
    )
}

// ============================================================================
// 4. BUSINESS SUITE — 2-Column Split-Pane (Clean Navigation + GitHub Cards + CRM/Team)
// ============================================================================

pub fn render_business_suite_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let nav_sections: &[(BusinessSubTab, &str, &str, &str)] = &[
        (
            BusinessSubTab::Overview,
            "Profile, Hours & Compliance",
            "Address autocomplete, schedule, short links",
            "icons/business.svg",
        ),
        (
            BusinessSubTab::Catalog,
            "Catalog, Collections & Orders",
            "Products, cart refresh, order lookup",
            "icons/catalogue.svg",
        ),
        (
            BusinessSubTab::Automation,
            "Away, Greeting & AI Modes",
            "Auto-reply schedule, audience, dynamic AI",
            "icons/sparkles.svg",
        ),
        (
            BusinessSubTab::LabelsAndReplies,
            "Labels & Quick Replies",
            "Synced color labels & /shortcut replies",
            "icons/label_tag.svg",
        ),
        (
            BusinessSubTab::CrmAndTeam,
            "CRM & Multi-Agent Team",
            "Customer profiles, custom fields & invites",
            "icons/communities.svg",
        ),
    ];

    let mut nav_list = div()
        .flex()
        .flex_col()
        .flex_1()
        .px(px(10.0))
        .py(px(8.0))
        .gap(px(4.0));
    for &(sub, title, desc, icon_path) in nav_sections {
        let active = app.business_sub_tab == sub;
        nav_list = nav_list.child(
            div()
                .id(SharedString::from(format!("biz_nav_{:?}", sub)))
                .flex()
                .items_center()
                .gap(px(14.0))
                .px(px(12.0))
                .py(px(11.0))
                .rounded(px(10.0))
                .bg(if active { pal.bg_hover } else { pal.bg_list })
                .cursor_pointer()
                .hover(|s| s.bg(if active { pal.bg_hover } else { pal.bg_chrome }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.business_sub_tab = sub;
                    cx.notify();
                }))
                .child(svg().path(icon_path).size(px(19.0)).text_color(if active {
                    pal.accent
                } else {
                    pal.text_muted
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .overflow_hidden()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(if active {
                                    gpui::FontWeight::MEDIUM
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(pal.text_primary)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_muted)
                                .truncate()
                                .child(desc),
                        ),
                ),
        );
    }

    let sidebar = div()
        .flex()
        .flex_col()
        .w(px(340.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .px(px(16.0))
                .py(px(14.0))
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Business tools"),
                ),
        )
        .child(nav_list);

    let (det_icon, det_title, det_sub, det_body) = match app.business_sub_tab {
        BusinessSubTab::Overview => (
            "icons/business.svg",
            "Profile, Hours & Compliance",
            "Business address autocomplete, working hours, categories & short links",
            render_biz_overview(app, pal, cx),
        ),
        BusinessSubTab::Catalog => (
            "icons/catalogue.svg",
            "Catalog, Collections & Orders",
            "Manage products, collections, cart & order records",
            render_biz_catalog(app, pal, cx),
        ),
        BusinessSubTab::Automation => (
            "icons/sparkles.svg",
            "Away, Greeting & Dynamic AI Modes",
            "Companion auto-reply schedule, recipient targeting & Business AI modes",
            render_biz_automation(app, pal, cx),
        ),
        BusinessSubTab::LabelsAndReplies => (
            "icons/label_tag.svg",
            "Labels & Quick Replies",
            "Color-coded chat labels & /shortcut composer replies",
            render_biz_labels_replies(app, pal, cx),
        ),
        BusinessSubTab::CrmAndTeam => (
            "icons/communities.svg",
            "CRM & Multi-Agent Team",
            "Customer records, custom fields & multi-agent invitations",
            render_biz_crm_team(app, pal, cx),
        ),
    };

    let view = div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(sidebar)
        .child(detail_pane_shell(
            det_icon, det_title, det_sub, det_body, pal,
        ))
        .into_any_element();

    canvas_fx::fade_in_panel("biz_suite_anim", view, 140, app.settings.reduced_motion)
}

fn render_biz_overview(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let own_jid = app.own_jid.clone().unwrap_or_default();
    let own_url = own_jid.clone();
    let own_comp = own_jid.clone();
    let own_short = own_jid.clone();

    let mut col = div().flex().flex_col().gap(px(16.0)).child(detail_card(
        "Business Profile, Address Autocomplete & Hours",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(input_wrap(app.biz_address_input.clone(), pal))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(input_wrap(app.eco_input_a.clone(), pal))
                    .child(input_wrap(app.eco_input_b.clone(), pal)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(primary_btn(
                        "biz_addr_ac",
                        "Autocomplete Address",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let q = this.biz_address_input.read(cx).value().to_string();
                            this.send_cmd(WaCommand::FetchBusinessAddressAutocomplete { query: q });
                        }),
                    ))
                    .child(primary_btn(
                        "biz_save_prof",
                        "Save Business Profile",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let addr = this.biz_address_input.read(cx).value().trim().to_string();
                            let desc = this.eco_input_a.read(cx).value().trim().to_string();
                            let email = this.eco_input_b.read(cx).value().trim().to_string();
                            this.send_cmd(WaCommand::UpdateBusinessProfile {
                                description: (!desc.is_empty()).then_some(desc),
                                address: (!addr.is_empty()).then_some(addr),
                                email: (!email.is_empty()).then_some(email),
                                websites: Vec::new(),
                                categories: None,
                                hours_note: None,
                                hours_open_mins: Some(9 * 60),
                                hours_close_mins: Some(18 * 60),
                                hours_24h: false,
                                latitude: None,
                                longitude: None,
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_save_sched",
                        "Save Mon–Fri Hours",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let note = this.eco_input_b.read(cx).value().trim().to_string();
                            this.send_cmd(WaCommand::UpdateBusinessSchedule {
                                days_enabled: [true, true, true, true, true, false, false],
                                open_mins: 9 * 60,
                                close_mins: 18 * 60,
                                open_24h: false,
                                note: (!note.is_empty()).then_some(note),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_cats",
                        "Search Categories",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let query = this.eco_input_a.read(cx).value().trim().to_string();
                            this.send_cmd(WaCommand::FetchBusinessCategories { query });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_short_links",
                        "Short Links",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchBusinessShortLinks {
                                business_jid: own_short.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_custom_url",
                        "Custom wa.me URL",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchBusinessCustomUrl {
                                business_jid: own_url.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_price_tiers",
                        "Price Tiers",
                        pal,
                        cx.listener(|this, _, _, _| {
                            this.send_cmd(WaCommand::FetchBusinessPriceTiers);
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_set_cover",
                        "Set Cover Photo",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let id = this.eco_input_a.read(cx).value().trim().to_string();
                            let token = this.eco_input_b.read(cx).value().trim().to_string();
                            if !id.is_empty() {
                                this.send_cmd(WaCommand::SetBusinessCoverPhoto {
                                    id,
                                    token,
                                    timestamp: crate::ui::app::now_secs(),
                                });
                            }
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "biz_rm_cover",
                        "Remove Cover",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let id = this.eco_input_a.read(cx).value().trim().to_string();
                            if !id.is_empty() {
                                this.send_cmd(WaCommand::RemoveBusinessCoverPhoto { id });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_compliance",
                        "Sync Compliance",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchBusinessCompliance {
                                business_jid: own_comp.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "biz_set_compliance",
                        "Save Compliance",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let entity_name = this.eco_input_a.read(cx).value().trim().to_string();
                            let entity_type = this.eco_input_b.read(cx).value().trim().to_string();
                            if !entity_name.is_empty() {
                                this.send_cmd(WaCommand::SetBusinessMerchantCompliance {
                                    entity_name,
                                    entity_type: if entity_type.is_empty() {
                                        "PRIVATE_LIMITED".into()
                                    } else {
                                        entity_type
                                    },
                                });
                            }
                        }),
                    )),
            )
            .when(!app.business_address_suggestions.is_empty(), |d| {
                d.child(info_row(
                    "Address suggestions",
                    &app.business_address_suggestions.join(" · "),
                    pal,
                ))
            })
            .when(!app.business_custom_url.is_empty(), |d| {
                d.child(info_row(
                    "Custom URL",
                    &format!("wa.me/{}", app.business_custom_url),
                    pal,
                ))
            })
            .when(!app.business_compliance_text.is_empty(), |d| {
                d.child(info_row("Compliance", &app.business_compliance_text, pal))
            })
            .when(!app.business_price_tiers.is_empty(), |d| {
                d.child(info_row(
                    "Price tiers",
                    &app.business_price_tiers.join(", "),
                    pal,
                ))
            }),
        pal,
    ));

    if !app.business_categories.is_empty() {
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        for cat in &app.business_categories {
            row = row.child(
                div()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .text_size(px(12.0))
                    .text_color(pal.text_primary)
                    .child(format!("{} ({})", cat.name, cat.id)),
            );
        }
        col = col.child(detail_card("Business Categories", row, pal));
    }
    if !app.business_short_links.is_empty() {
        let mut sl = div().flex().flex_col().gap(px(6.0));
        for (url, msg) in &app.business_short_links {
            sl = sl.child(info_row(url, msg, pal));
        }
        col = col.child(detail_card("Short Links", sl, pal));
    }
    col.into_any_element()
}

fn render_biz_catalog(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let own_jid = app.own_jid.clone().unwrap_or_default();
    let own_col = own_jid.clone();
    let own_ord = own_jid.clone();
    let own_crt = own_jid.clone();
    let own_cart = own_jid.clone();

    let mut col = div().flex().flex_col().gap(px(16.0)).child(detail_card(
        "Catalog, Cart & Order Management",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(input_wrap(app.eco_input_a.clone(), pal))
                    .child(input_wrap(app.eco_input_b.clone(), pal)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(primary_btn(
                        "cat_fetch",
                        "Load Catalog",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchCatalog {
                                business_jid: own_jid.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cat_collections",
                        "Collections",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchCollections {
                                business_jid: own_col.clone(),
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cat_upsert",
                        "Add / Edit Product",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let name = this.eco_input_a.read(cx).value().trim().to_string();
                            let price_text = this.eco_input_b.read(cx).value().trim().to_string();
                            if !name.is_empty() {
                                this.send_cmd(WaCommand::UpsertBusinessCatalogProduct {
                                    id: None,
                                    name,
                                    description: String::new(),
                                    price_text: if price_text.is_empty() {
                                        "0.00".into()
                                    } else {
                                        price_text
                                    },
                                    currency: "USD".into(),
                                    url: String::new(),
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cat_fetch_order",
                        "Fetch Order",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let order_id = this.eco_input_a.read(cx).value().trim().to_string();
                            let token = this.eco_input_b.read(cx).value().trim().to_string();
                            if !order_id.is_empty() {
                                this.send_cmd(WaCommand::FetchOrder {
                                    business_jid: own_ord.clone(),
                                    order_id,
                                    token,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "cat_create_order",
                        "Create Order",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let raw = this.eco_input_a.read(cx).value().trim().to_string();
                            let products_json = if raw.is_empty() { "[]".into() } else { raw };
                            this.send_cmd(WaCommand::CreateBusinessOrder {
                                business_jid: own_crt.clone(),
                                products_json,
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "cat_refresh_cart",
                        "Refresh Cart",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            let product_ids: Vec<String> = this
                                .catalog_products
                                .iter()
                                .take(10)
                                .map(|p| p.id.clone())
                                .collect();
                            this.send_cmd(WaCommand::RefreshBusinessCart {
                                business_jid: own_cart.clone(),
                                product_ids,
                            });
                        }),
                    )),
            ),
        pal,
    ));

    if let Some(ord) = &app.loaded_order {
        col = col.child(detail_card(
            "Loaded Order",
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(info_row("Order ID", &ord.order_id, pal))
                .child(info_row("Total", &ord.total_display, pal))
                .child(info_row("Items", &format!("{}", ord.items.len()), pal)),
            pal,
        ));
    }

    let mut prod_list = div().flex().flex_col().gap(px(8.0));
    if app.catalog_products.is_empty() {
        prod_list = prod_list.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No catalog products loaded yet. Click Load Catalog above."),
        );
    } else {
        for (ix, prod) in app.catalog_products.iter().enumerate() {
            let prod_send = prod.clone();
            let prod_cart = prod.clone();
            let prod_del_id = prod.id.clone();
            let prod_rep_id = prod.id.clone();
            let biz_send = app.own_jid.clone().unwrap_or_default();
            let biz_rep = biz_send.clone();
            let edit_name = prod.name.clone();
            let edit_price = prod.price_display.clone();
            prod_list = prod_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_card_inner)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(prod.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_muted)
                                    .child(prod.price_display.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(primary_btn(
                                SharedString::from(format!("prod_send_{ix}")),
                                "Send to Chat",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    if let Some(chat_jid) = this.selected_jid.clone() {
                                        this.send_cmd(WaCommand::SendCatalogProduct {
                                            local_id: MessageId::new(format!(
                                                "cat_{}",
                                                crate::ui::app::now_ms()
                                            )),
                                            chat_jid,
                                            business_jid: biz_send.clone(),
                                            product: prod_send.clone(),
                                            ephemeral_secs: 0,
                                        });
                                    }
                                }),
                            ))
                            .child(subtle_btn(
                                SharedString::from(format!("prod_cart_{ix}")),
                                "+ Cart",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(it) = this
                                        .cart_items
                                        .iter_mut()
                                        .find(|i| i.product.id == prod_cart.id)
                                    {
                                        it.quantity += 1;
                                    } else {
                                        this.cart_items.push(crate::types::CartItem {
                                            product: prod_cart.clone(),
                                            quantity: 1,
                                        });
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(subtle_btn(
                                SharedString::from(format!("prod_edit_{ix}")),
                                "Edit",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    this.eco_input_a
                                        .update(cx, |i, cx| i.set_value(edit_name.clone(), cx));
                                    this.eco_input_b
                                        .update(cx, |i, cx| i.set_value(edit_price.clone(), cx));
                                    this.notice_banner =
                                        Some("Product loaded into editor inputs.".into());
                                    cx.notify();
                                }),
                            ))
                            .child(subtle_btn(
                                SharedString::from(format!("prod_rep_{ix}")),
                                "Report",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::ReportCatalogProduct {
                                        business_jid: biz_rep.clone(),
                                        product_id: prod_rep_id.clone(),
                                    });
                                }),
                            ))
                            .child(subtle_danger_btn(
                                SharedString::from(format!("prod_del_{ix}")),
                                "Delete",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::DeleteBusinessCatalogProduct {
                                        product_id: prod_del_id.clone(),
                                    });
                                }),
                            )),
                    ),
            );
        }
    }
    col = col.child(detail_card("Products", prod_list, pal));

    if !app.cart_items.is_empty() {
        let mut cart_col = div().flex().flex_col().gap(px(6.0));
        for item in &app.cart_items {
            cart_col = cart_col.child(info_row(
                &format!("{} × {}", item.quantity, item.product.name),
                &item.product.price_display,
                pal,
            ));
        }
        col = col.child(detail_card("Active Cart", cart_col, pal));
    }

    if !app.catalog_collections.is_empty() {
        let mut cbox = div().flex().flex_col().gap(px(8.0));
        for c in &app.catalog_collections {
            let names: String = c
                .products
                .iter()
                .take(5)
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            cbox = cbox.child(info_row(
                &format!("{} ({})", c.name, c.products.len()),
                &names,
                pal,
            ));
        }
        col = col.child(detail_card("Catalog Collections", cbox, pal));
    }

    col.into_any_element()
}

fn render_biz_automation(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let mut sched_row = div().flex().flex_wrap().gap(px(6.0));
    for sch in [
        AutoReplySchedule::Always,
        AutoReplySchedule::OutsideBusinessHours,
        AutoReplySchedule::CustomWindow {
            start_mins: 18 * 60,
            end_mins: 9 * 60,
        },
    ] {
        sched_row = sched_row.child(choice_chip(
            SharedString::from(format!("away_sch_{}", sch.label())),
            sch.label(),
            app.settings.away_schedule == sch,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.away_schedule = sch;
                if let Ok(j) = serde_json::to_string(&sch) {
                    let _ = this.store.save_setting("away_schedule_json", &j);
                }
                cx.notify();
            }),
        ));
    }

    let mut aud_row = div().flex().flex_wrap().gap(px(6.0));
    for aud in AutoReplyAudience::ALL {
        aud_row = aud_row.child(choice_chip(
            SharedString::from(format!("away_aud_{:?}", aud)),
            aud.label(),
            app.settings.away_audience == aud,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.away_audience = aud;
                if let Ok(j) = serde_json::to_string(&aud) {
                    let _ = this.store.save_setting("away_audience_json", &j);
                }
                cx.notify();
            }),
        ));
    }

    let mut col = div().flex().flex_col().gap(px(16.0)).child(detail_card(
        "Away & Greeting Auto-Reply Engine",
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(toggle_switch_row(
                "biz_away_sw",
                "Away Message",
                "Automatically reply to incoming messages when you are unavailable.",
                app.settings.away_message_enabled,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.away_message_enabled = !this.settings.away_message_enabled;
                    let _ = this.store.save_setting(
                        "away_message_enabled",
                        if this.settings.away_message_enabled {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "biz_greet_sw",
                "Greeting Message",
                "Automatically greet new customers on first contact.",
                app.settings.greeting_message_enabled,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.greeting_message_enabled =
                        !this.settings.greeting_message_enabled;
                    let _ = this.store.save_setting(
                        "greeting_message_enabled",
                        if this.settings.greeting_message_enabled {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.text_muted)
                    .child("Schedule"),
            )
            .child(sched_row)
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.text_muted)
                    .child("Recipients"),
            )
            .child(aud_row),
        pal,
    ));

    if !app.ai_modes.is_empty() {
        let mut mbox = div().flex().flex_col().gap(px(8.0));
        for mode in &app.ai_modes {
            mbox = mbox.child(info_row(
                &format!("{} ({})", mode.title, mode.mode_id),
                &mode.subtitle,
                pal,
            ));
        }
        col = col.child(detail_card("Dynamic Business AI Modes", mbox, pal));
    }

    col.into_any_element()
}

fn render_biz_labels_replies(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut color_dots = div().flex().items_center().gap(px(6.0));
    for idx in 0..6i32 {
        let active = app.label_color_draft == idx;
        color_dots = color_dots.child(
            div()
                .id(SharedString::from(format!("lbl_col_{idx}")))
                .w(px(22.0))
                .h(px(22.0))
                .rounded_full()
                .bg(label_color(idx))
                .border_2()
                .border_color(if active {
                    pal.text_primary
                } else {
                    pal.bg_list
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.label_color_draft = idx;
                    cx.notify();
                })),
        );
    }

    let mut labels_list = div().flex().flex_col().gap(px(6.0));
    if app.labels.is_empty() {
        labels_list = labels_list.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No labels yet. Create labels like New Customer or Pending Payment."),
        );
    } else {
        for (ix, lbl) in app.labels.iter().enumerate() {
            let tagged_count = app
                .chat_labels
                .values()
                .filter(|v| v.contains(&lbl.id))
                .count();
            let id_filter = lbl.id.clone();
            let id_edit = lbl.id.clone();
            let id_del = lbl.id.clone();
            let lcolor = lbl.color;
            labels_list = labels_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                svg()
                                    .path("icons/label_tag.svg")
                                    .size(px(15.0))
                                    .text_color(label_color(lbl.color)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(pal.text_primary)
                                    .child(lbl.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.text_muted)
                                    .child(format!("({tagged_count} chats)")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(subtle_btn(
                                SharedString::from(format!("lbl_flt_{ix}")),
                                "Filter chats",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    this.active_label_filter = Some(id_filter.clone());
                                    this.active_tab = SidebarTab::Chats;
                                    cx.notify();
                                }),
                            ))
                            .child(subtle_btn(
                                SharedString::from(format!("lbl_ren_{ix}")),
                                "Rename",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    let new_name =
                                        this.label_name_input.read(cx).value().trim().to_string();
                                    if !new_name.is_empty() {
                                        this.send_cmd(WaCommand::EditLabel {
                                            id: id_edit.clone(),
                                            name: new_name,
                                            color: lcolor,
                                            is_custom_list: false,
                                        });
                                    }
                                }),
                            ))
                            .child(subtle_danger_btn(
                                SharedString::from(format!("lbl_del_{ix}")),
                                "Delete",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::DeleteLabel { id: id_del.clone() });
                                }),
                            )),
                    ),
            );
        }
    }

    let mut qr_list = div().flex().flex_col().w_full().min_w_0().gap(px(6.0));
    for (ix, qr) in app.quick_replies.iter().enumerate() {
        let qid_del = qr.id.clone();
        let msg_ins = qr.message.clone();
        qr_list = qr_list.child(
            div()
                .flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(pal.bg_card_inner)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_normal()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.accent)
                                .child(format!("/{}", qr.shortcut.trim_start_matches('/'))),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.text_primary)
                                .child(qr.message.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .child(subtle_btn(
                            SharedString::from(format!("bqr_ins_{ix}")),
                            "Insert",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                this.composer_input
                                    .update(cx, |i, cx| i.set_value(msg_ins.clone(), cx));
                                this.active_tab = SidebarTab::Chats;
                                cx.notify();
                            }),
                        ))
                        .child(subtle_danger_btn(
                            SharedString::from(format!("bqr_del_{ix}")),
                            "Delete",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                this.send_cmd(WaCommand::DeleteQuickReply {
                                    id: qid_del.clone(),
                                });
                            }),
                        )),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Labels (synced across devices)",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.label_name_input.clone(), pal))
                        .child(color_dots)
                        .child(primary_btn(
                            "lbl_create",
                            "Create",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let name =
                                    this.label_name_input.read(cx).value().trim().to_string();
                                if !name.is_empty() {
                                    let id = format!("{}", (this.labels.len() + 1).max(1));
                                    let color = this.label_color_draft;
                                    this.send_cmd(WaCommand::CreateLabel { id, name, color });
                                    this.label_name_input.update(cx, |i, cx| i.clear(cx));
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "lbl_reorder",
                            "Sync Order",
                            pal,
                            cx.listener(|this, _, _, _| {
                                let order: Vec<i32> = this
                                    .labels
                                    .iter()
                                    .filter_map(|l| l.id.parse::<i32>().ok())
                                    .collect();
                                if !order.is_empty() {
                                    this.send_cmd(WaCommand::ReorderLabels(order));
                                }
                            }),
                        )),
                )
                .child(labels_list),
            pal,
        ))
        .child(detail_card(
            "Quick Replies (/shortcut)",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(px(170.0))
                                .child(input_wrap(app.qr_shortcut_input.clone(), pal)),
                        )
                        .child(input_wrap(app.qr_message_input.clone(), pal))
                        .child(primary_btn(
                            "bqr_save",
                            "Save",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let shortcut = this
                                    .qr_shortcut_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .trim_start_matches('/')
                                    .to_string();
                                let message =
                                    this.qr_message_input.read(cx).value().trim().to_string();
                                if !shortcut.is_empty() && !message.is_empty() {
                                    let id = format!("qr_{}", crate::ui::app::now_ms());
                                    let _ = this.store.upsert_quick_reply(&id, &shortcut, &message);
                                    this.quick_replies = this.store.list_quick_replies();
                                    this.send_cmd(WaCommand::UpsertQuickReply {
                                        id,
                                        shortcut,
                                        message,
                                        keywords: Vec::new(),
                                    });
                                    this.qr_shortcut_input.update(cx, |i, cx| i.clear(cx));
                                    this.qr_message_input.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                }
                            }),
                        )),
                )
                .child(qr_list),
            pal,
        ))
        .into_any_element()
}

fn render_biz_crm_team(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let mut crm_list = div().flex().flex_col().gap(px(8.0));
    if app.crm_customers.is_empty() {
        crm_list = crm_list.child(div().text_size(px(12.5)).text_color(pal.text_muted).child(
            "No CRM customer profiles yet. Sync from server or save the active chat contact.",
        ));
    } else {
        for (ix, c) in app.crm_customers.iter().enumerate() {
            let cjid_del = c.jid.clone();
            crm_list = crm_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .child(format!("{} · {}", c.name, c.outcome_status)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_muted)
                                    .child(c.notes.clone()),
                            ),
                    )
                    .child(subtle_danger_btn(
                        SharedString::from(format!("crm_del_{ix}")),
                        "Remove",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::DeleteCrmCustomer {
                                jid: cjid_del.clone(),
                            });
                        }),
                    )),
            );
        }
    }

    let mut team_list = div().flex().flex_col().gap(px(8.0));
    if app.team_invites.is_empty() {
        team_list = team_list.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No pending team invitations."),
        );
    } else {
        for (ix, inv) in app.team_invites.iter().enumerate() {
            let inv_id = inv.id.clone();
            team_list = team_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.text_primary)
                            .child(format!(
                                "{} · {} ({})",
                                inv.email_or_phone, inv.role, inv.status
                            )),
                    )
                    .child(subtle_danger_btn(
                        SharedString::from(format!("team_rm_{ix}")),
                        "Revoke",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::RemoveTeamInvitation {
                                invite_id: inv_id.clone(),
                            });
                        }),
                    )),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "CRM & Multi-Agent Controls",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(input_wrap(app.eco_input_a.clone(), pal))
                        .child(input_wrap(app.eco_input_b.clone(), pal)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(primary_btn(
                            "crm_sync",
                            "Sync CRM Customers",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchCrmCustomers);
                            }),
                        ))
                        .child(subtle_btn(
                            "team_sync",
                            "Load Team Invites",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchTeamInvitations);
                            }),
                        ))
                        .child(subtle_btn(
                            "crm_add_active",
                            "Save Active Contact to CRM",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                if let Some(j) = this.selected_jid.clone() {
                                    let name = this.resolve_contact_label(j.as_str());
                                    let profile = CrmCustomerProfile {
                                        jid: j.as_str().to_string(),
                                        name,
                                        phone: formatting::strip_jid_user(j.as_str()).to_string(),
                                        email: String::new(),
                                        notes: String::new(),
                                        outcome_status: "Lead".into(),
                                        custom_fields: Vec::new(),
                                    };
                                    this.send_cmd(WaCommand::UpsertCrmCustomer(profile));
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "crm_new_field",
                            "Add Custom Field",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let field_name =
                                    this.eco_input_a.read(cx).value().trim().to_string();
                                if !field_name.is_empty() {
                                    this.send_cmd(WaCommand::CreateCrmCustomField { field_name });
                                }
                            }),
                        ))
                        .child(primary_btn(
                            "team_invite",
                            "Invite Team Agent",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let email_or_phone =
                                    this.eco_input_a.read(cx).value().trim().to_string();
                                let role = this.eco_input_b.read(cx).value().trim().to_string();
                                if !email_or_phone.is_empty() {
                                    this.send_cmd(WaCommand::CreateTeamInvitation {
                                        email_or_phone,
                                        role: if role.is_empty() {
                                            "AGENT".into()
                                        } else {
                                            role
                                        },
                                    });
                                }
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card("Customer Profiles", crm_list, pal))
        .child(detail_card("Team Invitations", team_list, pal))
        .into_any_element()
}

// ============================================================================
// 5. ADVERTISE — 2-Column Split-Pane + CTWA Ad Pages & Daily Reach Cards
// ============================================================================

pub fn render_advertise_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let sidebar = div()
        .flex()
        .flex_col()
        .w(px(340.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .px(px(16.0))
                .py(px(14.0))
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Advertise"),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(14.0))
                .child(div().text_size(px(12.5)).text_color(pal.text_muted).child(
                    "Click-to-WhatsApp Ads open directly into your WhatsApp Business inbox.",
                ))
                .child(primary_btn(
                    "ads_pages",
                    "Load Linked Facebook / IG Pages",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::FetchCtwaAdPages);
                    }),
                ))
                .child(subtle_btn(
                    "ads_reach",
                    "Estimate Daily Reach ($10 / 7d)",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::FetchCtwaEstimatedReach {
                            budget_cents: 1000,
                            duration_days: 7,
                            currency: "USD".into(),
                        });
                    }),
                ))
                .child(subtle_btn(
                    "ads_identity",
                    "Init CTWA Ads Identity",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::CreateCtwaAdsIdentity);
                    }),
                ))
                .child(subtle_btn(
                    "ads_mgr_ext",
                    "Open Meta Ads Manager",
                    pal,
                    cx.listener(|_, _, _, _| {
                        let _ = crate::os_integration::open_url_in_browser(
                            "https://adsmanager.facebook.com",
                        );
                    }),
                )),
        );

    let mut pages_col = div().flex().flex_col().gap(px(8.0));
    if app.ctwa_ad_pages.is_empty() {
        pages_col = pages_col.child(div().text_size(px(12.5)).text_color(pal.text_muted).child(
            "No linked Facebook/Instagram pages loaded yet. Click Load Linked Pages on the left.",
        ));
    } else {
        for page in &app.ctwa_ad_pages {
            pages_col = pages_col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(format!("{} ({})", page.name, page.account_type)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.text_muted)
                            .child(format!("ID: {}", page.page_id)),
                    ),
            );
        }
    }

    let reach_body = if let Some(est) = &app.ctwa_reach {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(info_row(
                "Estimated daily reach",
                &format!("{} – {} accounts/day", est.daily_min, est.daily_max),
                pal,
            ))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.accent)
                    .child(est.summary.clone()),
            )
    } else {
        div().child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("Run Estimate Daily Reach ($10 / 7d) to preview live MEX reach metrics."),
        )
    };

    div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(sidebar)
        .child(detail_pane_shell(
            "icons/advertise.svg",
            "Click-to-WhatsApp Ads",
            "Meta Ads Manager integration, linked pages & live reach estimates",
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(detail_card("Daily Reach Estimation", reach_body, pal))
                .child(detail_card(
                    "Linked Facebook & Instagram Pages",
                    pages_col,
                    pal,
                )),
            pal,
        ))
        .into_any_element()
}

// ============================================================================
// 6. BROADCAST — 2-Column Split-Pane (Left Recipient Picker + Right Campaign Composer)
// ============================================================================

pub fn render_broadcast_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut label_picks = div().flex().flex_wrap().gap(px(6.0)).px(px(12.0));
    for (ix, lbl) in app.labels.iter().enumerate() {
        let lid = lbl.id.clone();
        label_picks = label_picks.child(
            div()
                .id(SharedString::from(format!("bcast_lbl_{ix}")))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(8.0))
                .bg(pal.bg_chrome)
                .border_1()
                .border_color(pal.border_hairline)
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    for (cjid, lids) in &this.chat_labels {
                        if lids.contains(&lid) && !cjid.ends_with("@g.us") {
                            this.broadcast_targets.insert(cjid.clone());
                        }
                    }
                    cx.notify();
                }))
                .child(
                    svg()
                        .path("icons/label_tag.svg")
                        .size(px(12.0))
                        .text_color(label_color(lbl.color)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_primary)
                        .child(lbl.name.clone()),
                ),
        );
    }

    let mut recip_list = div()
        .id("bcast_recips_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(4.0));

    for (ix, c) in app
        .chats
        .iter()
        .filter(|c| !c.jid.as_str().ends_with("@g.us"))
        .take(40)
        .enumerate()
    {
        let jid_str = c.jid.as_str().to_string();
        let checked = app.broadcast_targets.contains(&jid_str);
        let name = app.resolve_chat_title(c);
        let j_tog = jid_str.clone();
        recip_list = recip_list.child(
            div()
                .id(SharedString::from(format!("bcast_rec_{ix}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(if checked { pal.accent_dim } else { pal.bg_list })
                .cursor_pointer()
                .hover(|s| {
                    s.bg(if checked {
                        pal.accent_dim
                    } else {
                        pal.bg_chrome
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.broadcast_targets.remove(&j_tog) {
                        this.broadcast_targets.insert(j_tog.clone());
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_1()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(4.0))
                                .bg(if checked { pal.accent } else { pal.bg_chrome })
                                .border_1()
                                .border_color(if checked {
                                    pal.accent
                                } else {
                                    pal.border_hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(pal.on_accent)
                                .child(if checked { "✓" } else { "" }),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.text_primary)
                                .truncate()
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .child(formatting::format_jid_human(&jid_str)),
                ),
        );
    }

    let sidebar = div()
        .flex()
        .flex_col()
        .w(px(380.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .pt(px(14.0))
                .pb(px(4.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Broadcast"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.accent)
                        .child(format!("{} selected", app.broadcast_targets.len())),
                ),
        )
        .child(label_picks)
        .child(recip_list);

    let mut camp_list = div().flex().flex_col().gap(px(8.0));
    if app.broadcast_campaigns.is_empty() {
        camp_list = camp_list.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No broadcast campaigns launched yet."),
        );
    } else {
        for c in &app.broadcast_campaigns {
            camp_list = camp_list.child(
                div()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_card_inner)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(format!(
                                "{} · {}/{} delivered",
                                c.name, c.delivered_count, c.recipient_count
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text_muted)
                            .child(c.message.clone()),
                    ),
            );
        }
    }

    let composer = detail_card(
        "Compose Business Broadcast",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(input_wrap(app.broadcast_input.clone(), pal))
            .child(input_wrap(app.eco_input_a.clone(), pal))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(primary_btn(
                        "bcast_launch",
                        "Launch Campaign",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let body = this.broadcast_input.read(cx).value().trim().to_string();
                            if body.is_empty() {
                                return;
                            }
                            let recips: Vec<Jid> = if !this.broadcast_targets.is_empty() {
                                this.broadcast_targets
                                    .iter()
                                    .cloned()
                                    .map(Jid::new)
                                    .collect()
                            } else {
                                this.chats
                                    .iter()
                                    .filter(|c| c.favorite && !c.jid.as_str().ends_with("@g.us"))
                                    .map(|c| c.jid.clone())
                                    .collect()
                            };
                            if !recips.is_empty() {
                                let name = this.eco_input_a.read(cx).value().trim().to_string();
                                this.send_cmd(WaCommand::LaunchMarketingCampaign {
                                    name: if name.is_empty() {
                                        "Broadcast Campaign".into()
                                    } else {
                                        name
                                    },
                                    message: body,
                                    recipients: recips,
                                });
                                this.broadcast_input.update(cx, |i, cx| i.clear(cx));
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "bcast_direct",
                        "Send Direct Broadcast",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let text = this.broadcast_input.read(cx).value().trim().to_string();
                            if text.is_empty() {
                                return;
                            }
                            let recipients: Vec<Jid> = if !this.broadcast_targets.is_empty() {
                                this.broadcast_targets
                                    .iter()
                                    .cloned()
                                    .map(Jid::new)
                                    .collect()
                            } else {
                                this.chats
                                    .iter()
                                    .filter(|c| c.favorite && !c.jid.as_str().ends_with("@g.us"))
                                    .map(|c| c.jid.clone())
                                    .collect()
                            };
                            if !recipients.is_empty() {
                                this.send_cmd(WaCommand::SendBroadcast { recipients, text });
                                this.broadcast_input.update(cx, |i, cx| i.clear(cx));
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "bcast_save_list",
                        "Save Synced List",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let list_name = this.eco_input_a.read(cx).value().trim().to_string();
                            let recipients: Vec<String> = if !this.broadcast_targets.is_empty() {
                                this.broadcast_targets.iter().cloned().collect()
                            } else {
                                this.chats
                                    .iter()
                                    .filter(|c| c.favorite && !c.jid.as_str().ends_with("@g.us"))
                                    .map(|c| c.jid.as_str().to_string())
                                    .collect()
                            };
                            this.send_cmd(WaCommand::SaveBusinessBroadcastList {
                                id: format!("bl_{}", crate::ui::app::now_ms()),
                                name: if list_name.is_empty() {
                                    "Broadcast List".into()
                                } else {
                                    list_name
                                },
                                recipients,
                            });
                        }),
                    )),
            ),
        pal,
    );

    div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(sidebar)
        .child(detail_pane_shell(
            "icons/broadcast.svg",
            "Business Broadcast",
            "Send targeted encrypted messages to selected contacts or labeled customer lists",
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(composer)
                .child(detail_card("Campaign History", camp_list, pal)),
            pal,
        ))
        .into_any_element()
}

// ============================================================================
// 7. META AI & SHARABLE EVENTS — 2-Column Split-Pane
// ============================================================================

pub fn render_meta_ai_and_events_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut bots_list = div()
        .id("ai_bots_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(8.0))
        .gap(px(6.0));
    if app.bots.is_empty() {
        bots_list = bots_list.child(
            div()
                .p(px(14.0))
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("Click Refresh AI Studio to discover Meta AI assistants."),
        );
    } else {
        for (ix, bot) in app.bots.iter().take(20).enumerate() {
            let bjid = bot.jid.clone();
            bots_list = bots_list.child(
                div()
                    .id(SharedString::from(format!("bot_{ix}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_card_inner)
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active_tab = SidebarTab::Chats;
                        this.open_dm_chat(&bjid, window, cx);
                    }))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(pal.text_primary)
                            .child(bot.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.accent)
                            .child("Chat"),
                    ),
            );
        }
    }

    let sidebar = div()
        .flex()
        .flex_col()
        .w(px(360.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(14.0))
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .text_size(px(21.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Meta AI"),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(primary_btn(
                            "ai_load_bots",
                            "Refresh",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchBots);
                            }),
                        ))
                        .child(subtle_btn(
                            "ai_load_profiles",
                            "Profiles",
                            pal,
                            cx.listener(|this, _, _, _| {
                                let persona_ids: Vec<String> = this
                                    .bots
                                    .iter()
                                    .map(|b| b.persona_id.clone())
                                    .filter(|s| !s.is_empty())
                                    .take(12)
                                    .collect();
                                this.send_cmd(WaCommand::FetchBotProfiles { persona_ids });
                            }),
                        )),
                ),
        )
        .child(bots_list);

    let mut ev_col = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().child(subtle_btn(
            "ev_list_sync",
            "Load Sharable Events",
            pal,
            cx.listener(|this, _, _, _| {
                this.send_cmd(WaCommand::ListSharableEvents);
            }),
        )));
    for (ix, ev) in app.sharable_events.iter().enumerate() {
        let ev_id = ev.id.clone();
        ev_col = ev_col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(pal.bg_card_inner)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(ev.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_muted)
                                .child(ev.location.clone()),
                        ),
                )
                .child(subtle_danger_btn(
                    SharedString::from(format!("ev_del_{ix}")),
                    "Delete",
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::DeleteSharableEvent {
                            event_id: ev_id.clone(),
                        });
                    }),
                )),
        );
    }

    let mut det_col = div().flex().flex_col().gap(px(16.0)).child(detail_card(
        "Sharable Events (External Links)",
        ev_col,
        pal,
    ));

    if !app.bot_profiles.is_empty() {
        let mut pbox = div().flex().flex_col().gap(px(10.0));
        for (ix, bp) in app.bot_profiles.iter().enumerate() {
            let jid_open = Jid::new(bp.jid.clone());
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(pal.bg_card_inner)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(format!("{} · {}", bp.name, bp.category)),
                        )
                        .child(primary_btn(
                            SharedString::from(format!("bot_prof_chat_{ix}")),
                            "Chat",
                            pal,
                            cx.listener(move |this, _, window, cx| {
                                this.active_tab = SidebarTab::Chats;
                                this.select_chat(jid_open.clone(), window, cx);
                            }),
                        )),
                )
                .when(!bp.tagline.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.accent)
                            .child(bp.tagline.clone()),
                    )
                })
                .when(!bp.description.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.text_muted)
                            .child(bp.description.clone()),
                    )
                });
            if !bp.prompts.is_empty() {
                let mut prow = div().flex().flex_wrap().gap(px(6.0));
                for (p_ix, pr) in bp.prompts.iter().take(4).enumerate() {
                    let txt = pr.clone();
                    let bj = Jid::new(bp.jid.clone());
                    prow = prow.child(subtle_btn(
                        SharedString::from(format!("bot_pr_{ix}_{p_ix}")),
                        pr,
                        pal,
                        cx.listener(move |this, _, window, cx| {
                            this.active_tab = SidebarTab::Chats;
                            this.select_chat(bj.clone(), window, cx);
                            this.composer_input
                                .update(cx, |inp, cx| inp.set_value(txt.clone(), cx));
                        }),
                    ));
                }
                card = card.child(prow);
            }
            pbox = pbox.child(card);
        }
        det_col = det_col.child(detail_card("Loaded Bot Profiles", pbox, pal));
    }

    let view = div()
        .flex()
        .flex_row()
        .flex_1()
        .size_full()
        .bg(pal.bg_app)
        .child(sidebar)
        .child(detail_pane_shell(
            "icons/meta_ai.svg",
            "Meta AI & Sharable Events",
            "AI Studio assistants, prompt starters & external sharable events",
            det_col,
            pal,
        ))
        .into_any_element();

    canvas_fx::fade_in_panel("meta_ai_view_anim", view, 140, app.settings.reduced_motion)
}

// ============================================================================
// 8. STARRED MESSAGES — Clean GitHub Pane with Direct Jump to Chat & Message
// ============================================================================

pub fn render_starred_view(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut rows = div().flex().flex_col().gap(px(8.0));
    if app.starred_messages.is_empty() {
        rows = rows.child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_muted)
                .child("No starred messages yet. Star any message to find it quickly here."),
        );
    } else {
        for (ix, m) in app.starred_messages.iter().enumerate() {
            let cjid = m.chat_jid.clone();
            let mid = m.id.as_str().to_string();
            let chat_lbl = app.resolve_contact_label(m.chat_jid.as_str());
            let sender_lbl = app.resolve_contact_label(&m.sender);
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("star_{ix}")))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_list)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active_tab = SidebarTab::Chats;
                        this.select_chat(cjid.clone(), window, cx);
                        this.jump_to_message(&mid, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(pal.accent)
                            .child(format!("{sender_lbl} · {chat_lbl}"))
                            .child(
                                div()
                                    .text_color(pal.text_muted)
                                    .child(formatting::format_chat_list_time(m.ts)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(pal.text_primary)
                            .child(formatting::strip_mention_markers(
                                &app.resolve_message_body(&m.body),
                            )),
                    ),
            );
        }
    }

    detail_pane_shell(
        "icons/starred.svg",
        "Starred messages",
        "Saved messages across all conversations · Click to jump directly to message",
        rows,
        pal,
    )
}

// ============================================================================
// Shared Right-Pane Shell & Helpers
// ============================================================================

fn detail_pane_shell(
    icon_path: &'static str,
    title: &str,
    subtitle: &str,
    body: impl IntoElement,
    pal: Palette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .bg(pal.bg_app)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(24.0))
                .py(px(16.0))
                .bg(pal.bg_chrome)
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(svg().path(icon_path).size(px(22.0)).text_color(pal.accent))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_muted)
                                .child(subtitle.to_string()),
                        ),
                ),
        )
        .child(
            div()
                .id("eco_detail_scroll")
                .flex()
                .flex_col()
                .flex_1()
                .overflow_y_scroll()
                .items_center()
                .p(px(24.0))
                .child(div().w_full().max_w(px(820.0)).child(body)),
        )
        .into_any_element()
}

fn icon_btn(
    id: impl Into<SharedString>,
    icon_path: &'static str,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .p(px(8.0))
        .rounded_full()
        .bg(pal.bg_chrome)
        .border_1()
        .border_color(pal.border_hairline)
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(
            svg()
                .path(icon_path)
                .size(px(16.0))
                .text_color(pal.text_secondary),
        )
        .into_any_element()
}

/// Shared clean button helper retained for `modals.rs`, `overlays.rs`, and `right_drawer.rs`.
pub fn pill_btn(
    id: impl Into<SharedString>,
    label: &str,
    primary: bool,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    if primary {
        primary_btn(id, label, pal, on_click)
    } else {
        subtle_btn(id, label, pal, on_click)
    }
}
