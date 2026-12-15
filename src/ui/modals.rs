//! Inline dialogs and app lock.


use crate::formatting;
use crate::types::{Jid, MessageId, PinDurationChoice};
use crate::ui::app::{InlineModal, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::ecosystem_views::pill_btn;
use crate::ui::theme::Palette;
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, Context, IntoElement, SharedString, Styled, div,
    prelude::*, px, rgba, svg,
};

fn lookup_key(raw: &str) -> String {
    let value = raw.trim();
    if value.starts_with('@') {
        return value.to_string();
    }
    value
        .trim_start_matches('+')
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
        .collect()
}

fn invite_code(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("https://")
        .trim_start_matches("chat.whatsapp.com/")
        .split(['?', '#', '/'])
        .next()
        .unwrap_or_default()
        .to_string()
}

pub fn render_active_modal(
    app: &mut WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    match app.inline_modal {
        InlineModal::None => div().into_any_element(),
        InlineModal::Poll => modal_shell(
            "Create Poll / Quiz",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box("Question", app.modal_input_a.clone(), pal))
                .child(input_box(
                    "Options (comma-separated, e.g. Yes, No, Maybe)",
                    app.modal_input_b.clone(),
                    pal,
                ))
                .child(input_box(
                    "Optional Quiz correct index (0-based) or leave empty",
                    app.modal_input_c.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Create Poll",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let Some(chat_jid) = this.selected_jid.clone() else {
                            return;
                        };
                        let q = this.modal_input_a.read(cx).value().trim().to_string();
                        let opts: Vec<String> = this
                            .modal_input_b
                            .read(cx)
                            .value()
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        let quiz_idx = this
                            .modal_input_c
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<usize>()
                            .ok();
                        if !q.is_empty() && opts.len() >= 2 {
                            this.send_cmd(WaCommand::CreatePoll {
                                local_id: MessageId::new(format!(
                                    "poll_{}",
                                    crate::ui::app::now_ms()
                                )),
                                chat_jid,
                                question: q,
                                options: opts,
                                selectable_count: 1,
                                quiz_correct_index: quiz_idx,
                            });
                            this.close_modal(cx);
                        }
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
        InlineModal::Event => modal_shell(
            "Create Event / Sharable Event",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box("Event Name", app.modal_input_a.clone(), pal))
                .child(input_box("Description", app.modal_input_b.clone(), pal))
                .child(input_box("Location", app.modal_input_c.clone(), pal))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(pill_btn(
                            "mod_ev_chat",
                            "Send in Chat",
                            true,
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let Some(chat_jid) = this.selected_jid.clone() else {
                                    return;
                                };
                                let name = this.modal_input_a.read(cx).value().trim().to_string();
                                let desc = this.modal_input_b.read(cx).value().trim().to_string();
                                let loc = this.modal_input_c.read(cx).value().trim().to_string();
                                if !name.is_empty() {
                                    this.send_cmd(WaCommand::CreateEvent {
                                        local_id: MessageId::new(format!(
                                            "ev_{}",
                                            crate::ui::app::now_ms()
                                        )),
                                        chat_jid,
                                        name,
                                        description: (!desc.is_empty()).then_some(desc),
                                        start_time: Some(crate::ui::app::now_secs() + 3600),
                                        location: (!loc.is_empty()).then_some(loc),
                                    });
                                    this.close_modal(cx);
                                }
                            }),
                        ))
                        .child(pill_btn(
                            "mod_ev_share",
                            "Create Sharable Link Event",
                            false,
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let name = this.modal_input_a.read(cx).value().trim().to_string();
                                let description =
                                    this.modal_input_b.read(cx).value().trim().to_string();
                                let location =
                                    this.modal_input_c.read(cx).value().trim().to_string();
                                if !name.is_empty() {
                                    this.send_cmd(WaCommand::CreateSharableEvent {
                                        name,
                                        description,
                                        location,
                                        start_ts: crate::ui::app::now_secs() + 3600,
                                    });
                                    this.close_modal(cx);
                                }
                            }),
                        )),
                ),
            pal,
            cx,
        ),
        InlineModal::Schedule => modal_shell(
            "Schedule Server Message",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box("Message text", app.modal_input_a.clone(), pal))
                .child(input_box(
                    "Delay in minutes (e.g. 15)",
                    app.modal_input_b.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Schedule Send",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let Some(chat_jid) = this.selected_jid.clone() else {
                            return;
                        };
                        let text = this.modal_input_a.read(cx).value().trim().to_string();
                        let mins = this
                            .modal_input_b
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<u64>()
                            .unwrap_or(10)
                            .max(1);
                        if !text.is_empty() {
                            this.send_cmd(WaCommand::ScheduleServerMessage {
                                chat_jid,
                                text,
                                send_at: (crate::ui::app::now_secs() as u64) + mins * 60,
                            });
                            this.close_modal(cx);
                        }
                    }),
                    cx,
                ))
                .when(!app.scheduled_messages.is_empty(), |d| {
                    let mut scol = div().flex().flex_col().gap(px(6.0)).pt(px(8.0));
                    for sm in &app.scheduled_messages {
                        let cj = Jid::new(sm.chat_jid.clone());
                        let mid = sm.id.clone();
                        let rk = sm.reveal_key_id.clone();
                        scol = scol.child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .p(px(8.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_chrome)
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(pal.text_primary)
                                        .child(sm.body.clone()),
                                )
                                .child(pill_btn(
                                    SharedString::from(format!("can_sch_{}", sm.id)),
                                    "Cancel",
                                    false,
                                    pal,
                                    cx.listener(move |this, _, _, _| {
                                        this.send_cmd(WaCommand::CancelServerScheduled {
                                            chat_jid: cj.clone(),
                                            message_id: mid.clone(),
                                            reveal_key_id: rk.clone(),
                                        });
                                    }),
                                )),
                        );
                    }
                    d.child(scol)
                }),
            pal,
            cx,
        ),
        InlineModal::Contact => modal_shell(
            "Send Contact vCard",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box("Display Name", app.modal_input_a.clone(), pal))
                .child(input_box(
                    "Phone Number (e.g. +62812...)",
                    app.modal_input_b.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Send Contact",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let Some(chat_jid) = this.selected_jid.clone() else {
                            return;
                        };
                        let name = this.modal_input_a.read(cx).value().trim().to_string();
                        let phone = this.modal_input_b.read(cx).value().trim().to_string();
                        if !name.is_empty() && !phone.is_empty() {
                            let vcard = formatting::build_vcard(&name, &phone);
                            this.send_cmd(WaCommand::SendContactCard {
                                local_id: MessageId::new(format!(
                                    "vc_{}",
                                    crate::ui::app::now_ms()
                                )),
                                chat_jid,
                                display_name: name,
                                vcard,
                            });
                            this.close_modal(cx);
                        }
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
        InlineModal::Location => modal_shell(
            "Send Location",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box(
                    "Latitude (e.g. -6.2000)",
                    app.modal_input_a.clone(),
                    pal,
                ))
                .child(input_box(
                    "Longitude (e.g. 106.8167)",
                    app.modal_input_b.clone(),
                    pal,
                ))
                .child(input_box(
                    "Place Name / Address (optional)",
                    app.modal_input_c.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Send Static Location",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let Some(chat_jid) = this.selected_jid.clone() else {
                            return;
                        };
                        let lat = this
                            .modal_input_a
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<f64>()
                            .unwrap_or(-6.2);
                        let lon = this
                            .modal_input_b
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<f64>()
                            .unwrap_or(106.8167);
                        let name = this.modal_input_c.read(cx).value().trim().to_string();
                        this.send_cmd(WaCommand::SendLocation {
                            local_id: MessageId::new(format!("loc_{}", crate::ui::app::now_ms())),
                            chat_jid,
                            latitude: lat,
                            longitude: lon,
                            name: (!name.is_empty()).then_some(name.clone()),
                            address: (!name.is_empty()).then_some(name),
                        });
                        this.close_modal(cx);
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
        InlineModal::NewGroup => modal_shell(
            "New group",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(input_box("Group name", app.modal_input_a.clone(), pal))
                .child(input_box(
                    "Member phone numbers, separated by commas",
                    app.modal_input_b.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Create group",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let subject = this.modal_input_a.read(cx).value().trim().to_string();
                        let participant_phones: Vec<_> = this
                            .modal_input_b
                            .read(cx)
                            .value()
                            .split(',')
                            .map(lookup_key)
                            .filter(|phone| !phone.is_empty())
                            .collect();
                        if subject.is_empty()
                            || participant_phones.is_empty()
                            || participant_phones.iter().any(|p| {
                                !(6..=15).contains(&p.len())
                                    || !p.bytes().all(|b| b.is_ascii_digit())
                            })
                        {
                            this.notice_banner = Some(
                                "Enter a group name and valid phone numbers with country codes."
                                    .into(),
                            );
                            cx.notify();
                            return;
                        }
                        this.send_cmd(WaCommand::CreateGroup {
                            subject,
                            participant_phones,
                        });
                        this.close_modal(cx);
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
        InlineModal::JoinGroup => modal_shell(
            "Join group",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(input_box(
                    "Group invite link or code",
                    app.modal_input_a.clone(),
                    pal,
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(pill_btn(
                            "nc_preview",
                            "Preview",
                            false,
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let code = invite_code(this.modal_input_a.read(cx).value());
                                if !code.is_empty() {
                                    this.send_cmd(WaCommand::PreviewGroupInvite { code });
                                }
                            }),
                        ))
                        .child(pill_btn(
                            "nc_join",
                            "Join group",
                            true,
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let code = invite_code(this.modal_input_a.read(cx).value());
                                if !code.is_empty() {
                                    this.send_cmd(WaCommand::JoinGroupByInvite { code });
                                    this.close_modal(cx);
                                }
                            }),
                        )),
                ),
            pal,
            cx,
        ),
        InlineModal::Forward => {
            let targets = gpui::uniform_list(
                "fwd_scroll",
                app.chats.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    let visible = app.chats.get(range.clone()).unwrap_or_default()
                        .iter().map(|chat| chat.jid.to_string()).collect::<Vec<_>>();
                    app.queue_visible_avatars(visible, cx);
                    let mut rows = Vec::with_capacity(range.len());
                    for ix in range {
                        let Some(c) = app.chats.get(ix) else { continue };
                        let target_jid = c.jid.clone();
                        let title = app.resolve_chat_title(c);
                        let avatar = crate::ui::ecosystem_views::avatar_circle(app, target_jid.as_str(), &title, 28., pal);
                        let ephem = c.disappearing_secs;
                        rows.push(
                            div()
                                .h(px(44.))
                                .truncate()
                                .id(SharedString::from(format!("fwd_t_{ix}")))
                                .flex().items_center().gap(px(10.)).child(avatar)
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_chrome)
                                .text_size(px(13.5))
                                .text_color(pal.text_primary)
                                .cursor_pointer()
                                .hover(|s| s.bg(pal.bg_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some((src_id, fallback)) = this.modal_target_msg.take() {
                                        this.send_cmd(WaCommand::ForwardMessage {
                                            local_id: MessageId::new(format!(
                                                "fwd_{}",
                                                crate::ui::app::now_ms()
                                            )),
                                            target_jid: target_jid.clone(),
                                            source_msg_id: src_id,
                                            fallback_text: fallback,
                                            ephemeral_secs: ephem,
                                        });
                                        this.close_modal(cx);
                                    }
                                }))
                                .child(title),
                        );
                    }
                    rows
                }),
            )
            .h(px(308.))
            .w_full();
            modal_shell("Forward Message To…", targets, pal, cx)
        }
        InlineModal::EditMessage => modal_shell(
            "Edit Message",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box(
                    "New message text",
                    app.modal_input_a.clone(),
                    pal,
                ))
                .child(modal_actions(
                    "Save Edit",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let new_text = this.modal_input_a.read(cx).value().trim().to_string();
                        if let (Some(chat_jid), Some((mid, _))) =
                            (this.selected_jid.clone(), this.modal_target_msg.take())
                            && !new_text.is_empty()
                        {
                            this.send_cmd(WaCommand::EditMessage {
                                chat_jid,
                                message_id: mid,
                                new_text,
                            });
                            this.close_modal(cx);
                        }
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
        InlineModal::PinDuration => {
            let mut row = div().flex().flex_wrap().gap(px(8.0));
            for dur in PinDurationChoice::ALL {
                row = row.child(pill_btn(
                    SharedString::from(format!("pin_d_{}", dur.label())),
                    dur.label(),
                    dur == PinDurationChoice::Always,
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        if let (Some(chat_jid), Some((mid, from_me_flag))) =
                            (this.selected_jid.clone(), this.modal_target_msg.take())
                        {
                            this.send_cmd(WaCommand::PinMessage {
                                chat_jid,
                                message_id: mid,
                                from_me: from_me_flag == "1",
                                unpin: false,
                                duration: dur,
                            });
                            this.close_modal(cx);
                        }
                    }),
                ));
            }
            modal_shell("Pin Message Duration (incl. Indefinite)", row, pal, cx)
        }
        InlineModal::Comment => modal_shell(
            "Reply in Thread (Comment)",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(input_box("Comment text", app.modal_input_a.clone(), pal))
                .child(modal_actions(
                    "Post Comment",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let text = this.modal_input_a.read(cx).value().trim().to_string();
                        if let (Some(chat_jid), Some((mid, sender))) =
                            (this.selected_jid.clone(), this.modal_target_msg.take())
                            && !text.is_empty()
                        {
                            this.send_cmd(WaCommand::SendComment {
                                chat_jid,
                                parent_msg_id: mid.as_str().to_string(),
                                parent_sender: sender.clone(),
                                parent_from_me: sender == "You",
                                text,
                            });
                            this.close_modal(cx);
                        }
                    }),
                    cx,
                )),
            pal,
            cx,
        ),
    }
}

/// Full-screen App Lock Passcode overlay.
pub fn render_app_lock_overlay(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .bg(pal.bg_app)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(360.0))
                .p(px(26.0))
                .rounded(px(18.0))
                .bg(pal.bg_list)
                .border_1()
                .border_color(pal.border_hairline)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .child(
                    svg()
                        .path("icons/lock.svg")
                        .size(px(34.0))
                        .text_color(pal.accent),
                )
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("RustWisp Locked"),
                )
                .child(input_box("Enter passcode", app.app_lock_input.clone(), pal))
                .child(pill_btn(
                    "btn_unlock_app",
                    "Unlock",
                    true,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let entered = this.app_lock_input.read(cx).value().to_string();
                        if crate::types::verify_app_lock_passcode(
                            &entered,
                            &this.settings.app_lock_hash,
                        ) {
                            this.app_locked = false;
                            this.resume_visible_chats(cx);
                            this.app_lock_input.update(cx, |i, cx| i.clear(cx));
                        } else {
                            this.notice_banner = Some("Incorrect passcode.".into());
                        }
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
}

fn modal_shell(
    title: &'static str,
    body: impl IntoElement,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let dialog = div()
        .w(px(500.0))
        .p(px(20.0))
        .rounded(px(16.0))
        .bg(pal.bg_list)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .id("mod_close_x")
                        .p(px(5.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_modal(cx);
                        }))
                        .child(
                            svg()
                                .path("icons/close.svg")
                                .size(px(17.0))
                                .text_color(pal.text_muted),
                        ),
                ),
        )
        .child(body)
        .into_any_element();
    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x000000A8))
        .flex()
        .items_center()
        .justify_center()
        .child(canvas_fx::pop_in_overlay("modal_dialog_pop", dialog, false))
        .into_any_element()
}

fn input_box(
    label: &'static str,
    input: gpui::Entity<crate::ui::text_input::TextInput>,
    pal: Palette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .w_full()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_muted)
                .child(label),
        )
        .child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(pal.bg_chrome)
                .child(input),
        )
        .into_any_element()
}

fn modal_actions(
    primary_label: &'static str,
    pal: Palette,
    on_confirm: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .pt(px(6.0))
        .child(pill_btn(
            "mod_cancel_btn",
            "Cancel",
            false,
            pal,
            cx.listener(|this, _, _, cx| {
                this.close_modal(cx);
            }),
        ))
        .child(pill_btn("mod_ok_btn", primary_label, true, pal, on_confirm))
        .into_any_element()
}
