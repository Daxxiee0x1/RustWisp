//! Authentic WhatsApp Web Right Drawer (`Contact info`, `Group info`, `Media, links and docs`,
//! `Search messages`, `Message info`).
//!
//! Matches Operator Screenshot 6:
//! - Clicking a member's avatar, name, or `@mention` inside a group keeps the group open on the left
//!   and slides open `← Contact info` for THAT member on the right!
//! - Flat surface separated by `10px` tinted gutter strips (zero nested boxed-card clutter).

use crate::chat_settings::{ChatSetting, Permission};
use crate::formatting;
use crate::types::{
    ChatColorTheme, DisappearingTimer, Jid, MediaKind, MessageStatus,
};
use crate::ui::app::{
    InChatDatePreset, InChatSearchFilter, MediaGalleryTab, RightDrawerMode, WaGpuiApp,
};
use crate::ui::settings_view::{
    choice_chip, primary_btn, subtle_btn, subtle_danger_btn, toggle_switch_row,
};
use crate::ui::theme::{Palette, file_badge_color, label_color};
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, Context, IntoElement, ObjectFit, SharedString, Styled, StyledImage, div, img,
    prelude::*, px, rgb, svg,
};

pub fn render_right_drawer(
    app: &WaGpuiApp,
    pal: Palette,
    window: &mut gpui::Window,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let title = match app.right_drawer {
        RightDrawerMode::ContactInfo => {
            let target = app.effective_drawer_jid();
            if target.as_deref().is_some_and(|j| j.ends_with("@g.us")) {
                "Group info"
            } else {
                "Contact info"
            }
        }
        RightDrawerMode::Disappearing => "Disappearing messages",
        RightDrawerMode::MediaGallery => "Media, links and docs",
        RightDrawerMode::InChatSearch => "Search messages",
        RightDrawerMode::MessageInfo => "Message info",
        RightDrawerMode::Closed => return div().into_any_element(),
    };

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .h(px(60.0))
        .px(px(18.0))
        .bg(pal.bg_list)
        .border_b_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .id("btn_close_drawer")
                .p(px(6.0))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.right_drawer = RightDrawerMode::Closed;
                    this.inspected_contact_jid = None;
                    cx.notify();
                }))
                .child(
                    svg()
                        .path(if app.inspected_contact_jid.is_some() {
                            "icons/chevron_left.svg"
                        } else {
                            "icons/close.svg"
                        })
                        .size(px(19.0))
                        .text_color(pal.text_secondary),
                ),
        )
        .child(
            div()
                .text_size(px(15.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(pal.text_primary)
                .child(title),
        );

    let body: AnyElement = match app.right_drawer {
        RightDrawerMode::ContactInfo => render_contact_or_group_info(app, pal, cx),
        RightDrawerMode::Disappearing => {
            let Some(jid) = app.selected_jid.as_ref() else {
                return div().into_any_element();
            };
            div()
                .flex()
                .flex_col()
                .p(px(20.))
                .gap(px(16.))
                .text_size(px(14.))
                .text_color(pal.text_secondary)
                .child("New messages disappear after the selected time unless they’re kept. This won’t change existing messages.")
                .child(timer_choices(app, jid, pal, cx))
                .into_any_element()
        }
        RightDrawerMode::MediaGallery => render_media_gallery(app, pal, cx),
        RightDrawerMode::InChatSearch => render_in_chat_search(app, pal, cx),
        RightDrawerMode::MessageInfo => render_message_info(app, pal, window, cx),
        RightDrawerMode::Closed => div().into_any_element(),
    };

    div()
        .flex()
        .flex_col()
        .w(px(380.0))
        .h_full()
        .bg(pal.bg_list)
        .border_l_1()
        .border_color(pal.border_hairline)
        .child(header)
        .child(body)
        .into_any_element()
}

fn timer_choices(
    app: &WaGpuiApp,
    jid: &Jid,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let current = app
        .chats
        .iter()
        .find(|c| &c.jid == jid)
        .map_or(0, |c| c.disappearing_secs);
    let pending = app.pending_setting(jid, "timer");
    let mut choices = div().flex().flex_wrap().gap(px(6.));
    for timer in DisappearingTimer::ALL {
        let target = jid.clone();
        let secs = timer.as_seconds();
        let saving = pending == Some(&ChatSetting::Timer(secs));
        choices = choices.child(choice_chip(
            SharedString::from(format!("cdis_{}", timer.as_str())),
            &format!("{}{}", timer.label(), if saving { "…" } else { "" }),
            if pending.is_some() {
                saving
            } else {
                current == secs
            },
            pal,
            cx.listener(move |this, _, _, cx| {
                if this.pending_setting(&target, "timer").is_some() {
                    return;
                }
                if secs == current {
                    this.notice_banner = Some(format!(
                        "Message timer is already set to {}.",
                        timer.label()
                    ));
                    cx.notify();
                } else {
                    this.request_setting(target.clone(), ChatSetting::Timer(secs), None, cx);
                }
            }),
        ));
    }
    choices.into_any_element()
}

fn render_contact_or_group_info(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let Some(target_jid) = app.effective_drawer_jid() else {
        return div()
            .p(px(24.0))
            .text_size(px(13.5))
            .text_color(pal.text_muted)
            .child("Select a chat or contact to inspect details.")
            .into_any_element();
    };

    let is_group = target_jid.ends_with("@g.us");
    let display_name = app.resolve_contact_label(&target_jid);
    let phone_sub = app.resolve_contact_phone_or_username(&target_jid);
    let avatar = if app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics {
        app.lookup_blurred_avatar(&target_jid)
    } else {
        app.lookup_avatar(&target_jid)
    };
    let active_chat_row = app
        .chats
        .iter()
        .find(|c| c.jid.as_str() == target_jid.as_str())
        .cloned();
    let cur_theme_id = active_chat_row
        .as_ref()
        .map(|c| c.theme_id.as_str())
        .unwrap_or("default");
    let is_pinned = active_chat_row.as_ref().is_some_and(|c| c.pinned);
    let is_archived = active_chat_row.as_ref().is_some_and(|c| c.archived);
    let is_muted = active_chat_row.as_ref().is_some_and(|c| c.muted_until > 0);
    let is_favorite = active_chat_row.as_ref().is_some_and(|c| c.favorite);
    let is_locked = active_chat_row.as_ref().is_some_and(|c| c.locked);
    let is_blocked = app.blocklist.iter().any(|b| b == &target_jid);
    let security_code = app.security_codes.get(&target_jid).cloned();
    let about = app
        .user_about_by_jid
        .get(&target_jid)
        .cloned()
        .unwrap_or_default();
    let initial = display_name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "#".into());

    let jid_msg = target_jid.clone();
    let jid_voice = target_jid.clone();
    let jid_video = target_jid.clone();
    let name_call = display_name.clone();
    let name_vcall = display_name.clone();

    let mut scroll = div()
        .id("drawer_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll();

    // Hero avatar + Name + Phone + About + Message / Voice / Video action circles (exact WA Web layout!)
    scroll = scroll.child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .py(px(24.0))
            .px(px(20.0))
            .gap(px(8.0))
            .child(if let Some(h) = avatar {
                img(h)
                    .w(px(132.0))
                    .h(px(132.0))
                    .rounded_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            } else {
                div()
                    .w(px(132.0))
                    .h(px(132.0))
                    .rounded_full()
                    .bg(pal.bg_hover)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(44.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_secondary)
                    .child(initial)
                    .into_any_element()
            })
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.text_primary)
                    .child(display_name.clone()),
            )
            .when(!phone_sub.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_muted)
                        .child(phone_sub),
                )
            })
            .when(!about.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.text_secondary)
                        .child(about),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(18.0))
                    .pt(px(10.0))
                    .when(!is_group, |d| {
                        d.child(action_circle(
                            "drw_msg",
                            "icons/chats.svg",
                            "Message",
                            pal,
                            cx.listener(move |this, _, window, cx| {
                                this.open_dm_chat(&jid_msg, window, cx);
                            }),
                        ))
                    })
                    .child(action_circle(
                        "drw_voice",
                        "icons/calls.svg",
                        "Voice",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            this.start_call(&jid_voice, &name_call, false, is_group, cx);
                        }),
                    ))
                    .child(action_circle(
                        "drw_video",
                        "icons/video.svg",
                        "Video",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            this.start_call(&jid_video, &name_vcall, true, is_group, cx);
                        }),
                    )),
            ),
    );

    // 10px tinted gutter divider
    scroll = scroll.child(div().h(px(10.0)).w_full().bg(pal.bg_gutter));

    // Contact notes / Business CRM section (matches "Add notes about your customer." in Screenshot 6!)
    if !is_group {
        let note_text = app
            .contact_notes
            .get(&target_jid)
            .map(|n| n.content.clone())
            .unwrap_or_else(|| "Add notes about your customer.".into());
        let assign_label = app
            .chat_assignments
            .get(&target_jid)
            .map(|a| format!("Assigned to: {}", a.agent_name))
            .unwrap_or_else(|| "Assign chat to team agent".into());
        let jid_assign = target_jid.clone();
        let jid_note = target_jid.clone();
        let jid_note_del = target_jid.clone();
        let jid_save = target_jid.clone();
        let jid_rem = target_jid.clone();
        let jid_sec = target_jid.clone();
        let jid_biz_ai = target_jid.clone();
        let name_save = display_name.clone();
        scroll = scroll.child(
            div()
                .flex()
                .flex_col()
                .px(px(20.0))
                .py(px(14.0))
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .text_color(pal.text_muted)
                        .child(note_text),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_chrome)
                        .child(app.drawer_note_input.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(primary_btn(
                            "drw_save_note",
                            "Save Note",
                            pal,
                            cx.listener(move |this, _, _, cx| {
                                let txt =
                                    this.drawer_note_input.read(cx).value().trim().to_string();
                                if !txt.is_empty() {
                                    this.send_cmd(WaCommand::UpsertContactNote {
                                        id: format!("note_{}", crate::ui::app::now_ms()),
                                        chat_jid: jid_note.clone(),
                                        content: txt,
                                    });
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "drw_del_note",
                            "Delete Note",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                if let Some(n) = this.contact_notes.get(&jid_note_del) {
                                    this.send_cmd(WaCommand::DeleteContactNote {
                                        id: n.id.clone(),
                                        chat_jid: jid_note_del.clone(),
                                    });
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "drw_save_contact",
                            "Save Contact",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                this.send_cmd(WaCommand::SaveContact {
                                    jid: jid_save.clone(),
                                    full_name: name_save.clone(),
                                });
                            }),
                        ))
                        .child(subtle_btn(
                            "drw_rm_contact",
                            "Remove Contact",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                this.send_cmd(WaCommand::RemoveContact {
                                    jid: jid_rem.clone(),
                                });
                            }),
                        ))
                        .child(subtle_btn(
                            "drw_sec_code",
                            "Security Code",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                this.send_cmd(WaCommand::FetchSecurityCode {
                                    jid: jid_sec.clone(),
                                });
                            }),
                        ))
                        .child(subtle_btn(
                            "drw_biz_ai_pause",
                            "Pause Biz AI",
                            pal,
                            cx.listener(move |this, _, _, _| {
                                this.send_cmd(WaCommand::SetBusinessAiAutoReply {
                                    consumer_lid: jid_biz_ai.clone(),
                                    phone_number: None,
                                    enabled: false,
                                });
                            }),
                        )),
                )
                .when_some(security_code, |d, code| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        svg()
                                            .path("icons/lock.svg")
                                            .size(px(13.0))
                                            .text_color(pal.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(pal.accent)
                                            .child("End-to-End Encryption Security Code"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_primary)
                                    .child(code),
                            ),
                    )
                })
                .child(
                    div()
                        .id("btn_assign_agent")
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_chrome)
                        .text_size(px(12.5))
                        .text_color(pal.accent)
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send_cmd(WaCommand::AssignChatToAgent {
                                chat_jid: jid_assign.clone(),
                                agent_id: "me".into(),
                                agent_name: this.own_push_name.clone(),
                            });
                            cx.notify();
                        }))
                        .child(assign_label),
                ),
        );
        scroll = scroll.child(div().h(px(10.0)).w_full().bg(pal.bg_gutter));
    }

    // Media, links and docs preview strip
    let blur_gallery = app.privacy_blur.enabled && app.privacy_blur.blur_media_gallery;
    let media_thumbs: Vec<_> = app
        .messages
        .iter()
        .rev()
        .filter(|m| !m.deleted && !m.rich.view_once && !m.rich.view_once_opened && !m.rich.view_once_unavailable)
        .filter_map(|m| m.media.as_ref())
        .filter(|a| matches!(a.kind, MediaKind::Image | MediaKind::Video))
        .filter_map(|a| a.local_path.as_ref().or(a.thumb_path.as_ref()))
        .filter_map(|p| {
            if blur_gallery {
                app.lookup_blurred_media(p)
            } else {
                app.media_images.get(p).cloned()
            }
        })
        .take(4)
        .collect();
    let mut strip = div().w_full().flex().flex_row().items_center().gap(px(8.0));
    for h in media_thumbs {
        strip = strip.child(
            img(h)
                .w(px(78.0))
                .h(px(78.0))
                .rounded(px(6.0))
                .object_fit(ObjectFit::Cover),
        );
    }
    scroll = scroll.child(
        div()
            .id("btn_open_media_gallery").w_full().flex_shrink_0()
            .flex()
            .flex_col()
            .px(px(20.0))
            .py(px(14.0))
            .gap(px(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(pal.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.load_gallery(0, cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(14.0))
                    .text_color(pal.text_primary)
                    .child("Media, links and docs")
                    .child(
                        svg()
                            .path("icons/chevron_right.svg")
                            .size(px(16.0))
                            .text_color(pal.text_muted),
                    ),
            )
            .child(strip),
    );

    scroll = scroll.child(div().h(px(10.0)).w_full().bg(pal.bg_gutter));

    if is_group
        && let Some(ginfo) = app.active_group_info.as_ref()
        && ginfo.jid == target_jid
    {
        let gjid_subj = target_jid.clone();
        let gjid_desc = target_jid.clone();
        let gjid_add = target_jid.clone();
        let gjid_add_h = target_jid.clone();
        let gjid_inv = target_jid.clone();
        let gjid_inv_rst = target_jid.clone();
        let gjid_pic = target_jid.clone();
        let gjid_pic_rm = target_jid.clone();
        let gjid_reqs = target_jid.clone();
        let gjid_rev_code = target_jid.clone();
        let gjid_mlbl = target_jid.clone();
        let gjid_rep_get = target_jid.clone();
        let gjid_leave = target_jid.clone();
        let mut gsec = div()
            .flex()
            .flex_col()
            .px(px(20.0))
            .py(px(14.0))
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent)
                    .child(format!("{} participants", ginfo.participants.len())),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_chrome)
                    .child(app.drawer_group_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(subtle_btn(
                        "g_subj",
                        "Set Subject",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let s = this.drawer_group_input.read(cx).value().trim().to_string();
                            if s.is_empty() {
                                this.notice_banner = Some("Enter a group name first.".into());
                                cx.notify();
                            } else {
                                this.request_setting(
                                    Jid::new(&gjid_subj),
                                    ChatSetting::Subject(s),
                                    None,
                                    cx,
                                );
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "g_desc",
                        "Set Desc",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let s = this.drawer_group_input.read(cx).value().trim().to_string();
                            this.request_setting(
                                Jid::new(&gjid_desc),
                                ChatSetting::Description((!s.is_empty()).then_some(s)),
                                None,
                                cx,
                            );
                        }),
                    ))
                    .child(primary_btn(
                        "g_add",
                        "Add Member",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let phones: Vec<String> = this
                                .drawer_group_input
                                .read(cx)
                                .value()
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !phones.is_empty() {
                                this.send_cmd(WaCommand::AddGroupParticipants {
                                    jid: gjid_add.clone(),
                                    phones,
                                });
                            } else {
                                this.notice_banner =
                                    Some("Enter a phone number with country code first.".into());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "g_add_h",
                        "Add + History",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let phones: Vec<String> = this
                                .drawer_group_input
                                .read(cx)
                                .value()
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let recent: Vec<(String, String, bool, i64, String)> = this
                                .messages
                                .iter()
                                .rev()
                                .filter(|m| m.rich.setting_notice.is_none())
                                .take(10)
                                .map(|m| {
                                    (
                                        m.id.as_str().to_string(),
                                        m.sender.clone(),
                                        m.direction == crate::types::MessageDirection::Outgoing,
                                        m.ts,
                                        m.body.clone(),
                                    )
                                })
                                .collect();
                            if !phones.is_empty() {
                                this.send_cmd(WaCommand::AddGroupParticipantsWithHistory {
                                    jid: gjid_add_h.clone(),
                                    phones,
                                    recent_messages: recent,
                                });
                            } else {
                                this.notice_banner =
                                    Some("Enter a phone number with country code first.".into());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "g_inv",
                        "Invite Link",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchGroupInviteLink {
                                jid: gjid_inv.clone(),
                                reset: false,
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "g_inv_r",
                        "Reset Link",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::FetchGroupInviteLink {
                                jid: gjid_inv_rst.clone(),
                                reset: true,
                            });
                        }),
                    ))
                    .child(subtle_btn(
                        "g_pic",
                        "Set Photo",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(p) = rfd::FileDialog::new().pick_file() {
                                this.request_setting(
                                    Jid::new(&gjid_pic),
                                    ChatSetting::Picture { removed: false },
                                    Some(p),
                                    cx,
                                );
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "g_pic_rm",
                        "Remove Photo",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            this.request_setting(
                                Jid::new(&gjid_pic_rm),
                                ChatSetting::Picture { removed: true },
                                None,
                                cx,
                            );
                        }),
                    ))
                    .child(subtle_btn(
                        "g_mlbl",
                        "Set My Tag",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            let l = this.drawer_group_input.read(cx).value().trim().to_string();
                            this.request_setting(
                                Jid::new(&gjid_mlbl),
                                ChatSetting::MemberLabel(l),
                                None,
                                cx,
                            );
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "g_leave",
                        "Leave Group",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::LeaveGroup {
                                jid: gjid_leave.clone(),
                            });
                        }),
                    )),
            );

        if ginfo.i_am_admin {
            for permission in Permission::ALL {
                let group = Jid::new(&target_jid);
                let enabled = ginfo.permissions.contains(&permission);
                let pending = app.pending_setting(&group, permission.key());
                let checked = match pending {
                    Some(ChatSetting::Permission(_, requested)) => *requested,
                    _ => enabled,
                };
                gsec = gsec.child(toggle_switch_row(
                    permission.key(),
                    permission.label(),
                    if pending.is_some() {
                        "Saving…"
                    } else {
                        permission.explanation(enabled)
                    },
                    checked,
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        this.request_setting(
                            group.clone(),
                            ChatSetting::Permission(permission, !enabled),
                            None,
                            cx,
                        );
                    }),
                ));
            }
            gsec = gsec
                .child(drawer_toggle_row(
                    "grp_reqs",
                    "Fetch join requests",
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::FetchGroupJoinRequests {
                            jid: gjid_reqs.clone(),
                        });
                    }),
                ))
                .child(drawer_toggle_row(
                    "grp_can_req",
                    "Revoke invitation by phone number",
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        let input = this.drawer_group_input.read(cx).value().trim().to_string();
                        let phone = input.trim_start_matches('+');
                        if !(7..=15).contains(&phone.len())
                            || !phone.bytes().all(|b| b.is_ascii_digit())
                        {
                            this.notice_banner =
                                Some("Enter one phone number with country code first.".into());
                            cx.notify();
                            return;
                        }
                        this.send_cmd(WaCommand::RevokeGroupRequestCode {
                            jid: gjid_rev_code.clone(),
                            member_jid: format!("{phone}@s.whatsapp.net"),
                        });
                    }),
                ))
                .child(drawer_toggle_row(
                    "grp_rep_get",
                    "Load admin reported messages",
                    pal,
                    cx.listener(move |this, _, _, _| {
                        this.send_cmd(WaCommand::FetchGroupReportedMessages {
                            jid: gjid_rep_get.clone(),
                        });
                    }),
                ));
        }

        let members = ginfo.clone();
        let height = members.participants.len().min(7) as f32 * 50.;
        let group = target_jid.clone();
        let participants = gpui::uniform_list(
            "group_members",
            members.participants.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let _timer = crate::profile::Timer::new("participant_rows");
                app.queue_visible_avatars(
                    range
                        .clone()
                        .filter_map(|i| members.participants.get(i))
                        .map(|m| m.jid.clone()),
                    cx,
                );
                let ginfo = &members;
                let target_jid = &group;
                let mut rows = Vec::with_capacity(range.len());
                for ix in range {
                    let Some(mem) = members.participants.get(ix) else {
                        continue;
                    };
                    let mj = mem.jid.clone();
                    let mj_adm = mem.jid.clone();
                    let mj_rm = mem.jid.clone();
                    let mj_rml = mem.jid.clone();
                    let gj_adm = target_jid.clone();
                    let gj_rm = target_jid.clone();
                    let gj_rml = target_jid.clone();
                    let mname = app.resolve_contact_label(&mem.jid);
                    let m_av = if app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics {
                        app.lookup_blurred_avatar(&mem.jid)
                    } else {
                        app.lookup_avatar(&mem.jid)
                    };
                    let m_init = mname
                        .chars()
                        .find(|c| c.is_alphanumeric())
                        .map(|c| c.to_ascii_uppercase().to_string())
                        .unwrap_or_else(|| "?".into());
                    let is_adm = mem.is_admin;
                    rows.push(
                        div()
                            .h(px(50.))
                            .id(SharedString::from(format!("gmem_{}", mem.jid)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(7.0))
                            .px(px(6.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.inspect_contact_in_drawer(&mj, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(9.0))
                                    .flex_1()
                                    .min_w_0()
                                    .child(if let Some(h) = m_av {
                                        img(h)
                                            .w(px(32.0))
                                            .h(px(32.0))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .object_fit(ObjectFit::Cover)
                                            .into_any_element()
                                    } else {
                                        div()
                                            .w(px(32.0))
                                            .h(px(32.0))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(pal.bg_chrome)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(pal.text_secondary)
                                            .child(m_init)
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .truncate()
                                            .text_size(px(13.5))
                                            .text_color(pal.text_primary)
                                            .child(mname),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .when(is_adm, |d| {
                                        d.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(6.0))
                                                .bg(pal.accent_dim)
                                                .text_size(px(11.0))
                                                .text_color(pal.accent)
                                                .child("Admin"),
                                        )
                                    })
                                    .when(ginfo.i_am_admin, |d| {
                                        d.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "gprom_{}",
                                                    mem.jid
                                                )))
                                                .px(px(5.0))
                                                .text_size(px(10.5))
                                                .text_color(pal.mention_blue)
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.send_cmd(WaCommand::SetGroupAdmin {
                                                        jid: gj_adm.clone(),
                                                        member_jid: mj_adm.clone(),
                                                        promote: !is_adm,
                                                    });
                                                }))
                                                .child(if is_adm { "Demote" } else { "Admin" }),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("grm_{}", mem.jid)))
                                                .px(px(5.0))
                                                .text_size(px(10.5))
                                                .text_color(pal.danger)
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.send_cmd(
                                                        WaCommand::RemoveGroupParticipants {
                                                            jid: gj_rm.clone(),
                                                            member_jids: vec![mj_rm.clone()],
                                                        },
                                                    );
                                                }))
                                                .child("Kick"),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("grml_{}", mem.jid)))
                                                .px(px(5.0))
                                                .text_size(px(10.5))
                                                .text_color(pal.danger)
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.send_cmd(
                                                WaCommand::RemoveGroupParticipantsIncludingLinked {
                                                    jid: gj_rml.clone(),
                                                    member_jids: vec![mj_rml.clone()],
                                                },
                                            );
                                                }))
                                                .child("Kick All"),
                                        )
                                    }),
                            ),
                    );
                }
                rows
            }),
        )
        .w_full()
        .h(px(height))
        .flex_shrink_0();
        gsec = gsec.child(participants);
        for req in &app.active_group_join_requests {
            let rj = req.jid.clone();
            let rj2 = req.jid.clone();
            let gj1 = target_jid.clone();
            let gj2 = target_jid.clone();
            gsec = gsec.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(6.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_chrome)
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text_primary)
                            .child(app.resolve_contact_label(&req.jid)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(primary_btn(
                                SharedString::from(format!("jr_ok_{}", req.jid)),
                                "Approve",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::HandleGroupJoinRequest {
                                        jid: gj1.clone(),
                                        member_jid: rj.clone(),
                                        approve: true,
                                    });
                                }),
                            ))
                            .child(subtle_btn(
                                SharedString::from(format!("jr_no_{}", req.jid)),
                                "Reject",
                                pal,
                                cx.listener(move |this, _, _, _| {
                                    this.send_cmd(WaCommand::HandleGroupJoinRequest {
                                        jid: gj2.clone(),
                                        member_jid: rj2.clone(),
                                        approve: false,
                                    });
                                }),
                            )),
                    ),
            );
        }
        scroll = scroll.child(gsec);
        scroll = scroll.child(div().h(px(10.0)).w_full().bg(pal.bg_gutter));
    }

    // Action rows (Pin duration indefinite, Disappearing, Chat Lock, Block)
    let jid_block = target_jid.clone();
    let jid_lock = target_jid.clone();
    let jid_pin = target_jid.clone();
    let jid_arch = target_jid.clone();
    let jid_mute = target_jid.clone();
    let jid_fav = target_jid.clone();
    let jid_clear = target_jid.clone();
    let jid_cleark = target_jid.clone();
    let jid_del = target_jid.clone();
    let jid_wall = target_jid.clone();
    let jid_hist = target_jid.clone();
    let jid_reup_b = target_jid.clone();
    let jid_exp = target_jid.clone();
    let mut theme_row = div().flex().flex_wrap().gap(px(4.0));
    for th in ChatColorTheme::ALL {
        let jt = target_jid.clone();
        let active_th = cur_theme_id.eq_ignore_ascii_case(th.id());
        theme_row = theme_row.child(choice_chip(
            SharedString::from(format!("cth_{}", th.label())),
            th.label(),
            active_th,
            pal,
            cx.listener(move |this, _, _, _| {
                this.send_cmd(WaCommand::SetChatTheme {
                    chat_jid: Jid::new(jt.clone()),
                    theme_id: th.id().to_string(),
                });
            }),
        ));
    }
    let dis_row = timer_choices(app, &Jid::new(&target_jid), pal, cx);
    let attached_lbls = app.chat_labels.get(&target_jid);
    let mut clbl_row = div().flex().flex_wrap().gap(px(4.0));
    for lbl in app.labels.iter().take(8) {
        let jc = target_jid.clone();
        let lid = lbl.id.clone();
        let lname = lbl.name.clone();
        let lcol = label_color(lbl.color);
        let is_att = attached_lbls.is_some_and(|s| s.contains(&lbl.id));
        clbl_row = clbl_row.child(
            div()
                .id(SharedString::from(format!("drw_lbl_{}", lbl.id)))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(if is_att {
                    pal.accent_dim
                } else {
                    pal.bg_chrome
                })
                .border_1()
                .border_color(if is_att {
                    pal.accent
                } else {
                    pal.border_hairline
                })
                .text_size(px(11.5))
                .text_color(if is_att { pal.accent } else { pal.text_primary })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, _| {
                    this.send_cmd(WaCommand::SetChatLabel {
                        chat_jid: jc.clone(),
                        label_id: lid.clone(),
                        attached: !is_att,
                    });
                }))
                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(lcol))
                .child(lname),
        );
    }
    scroll = scroll.child(
        div()
            .flex()
            .flex_col()
            .px(px(20.0))
            .py(px(12.0))
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.text_muted)
                    .child("Chat Theme:"),
            )
            .child(theme_row)
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.text_muted)
                    .child("Disappearing Messages:"),
            )
            .child(dis_row)
            .when(!app.labels.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Business Labels:"),
                )
                .child(clbl_row)
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(choice_chip(
                        "ca_pin",
                        if is_pinned { "Pinned" } else { "Pin Chat" },
                        is_pinned,
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::PinChat {
                                chat_jid: Jid::new(jid_pin.clone()),
                                pinned: !is_pinned,
                            });
                        }),
                    ))
                    .child(choice_chip(
                        "ca_arch",
                        if is_archived { "Archived" } else { "Archive" },
                        is_archived,
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::ArchiveChat {
                                chat_jid: Jid::new(jid_arch.clone()),
                                archived: !is_archived,
                            });
                        }),
                    ))
                    .child(choice_chip(
                        "ca_mute",
                        if is_muted {
                            "Muted (Unmute)"
                        } else {
                            "Mute 8h"
                        },
                        is_muted,
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::MuteChat {
                                chat_jid: Jid::new(jid_mute.clone()),
                                muted_until_ms: if is_muted {
                                    None
                                } else {
                                    Some((crate::ui::app::now_secs() + 8 * 3600) * 1000)
                                },
                            });
                        }),
                    ))
                    .child(choice_chip(
                        "ca_fav",
                        if is_favorite { "Favorited" } else { "Favorite" },
                        is_favorite,
                        pal,
                        cx.listener(move |this, _, _, _| {
                            let mut favs = this.store.list_favorites();
                            if is_favorite {
                                favs.retain(|x| x != &jid_fav);
                            } else if !favs.contains(&jid_fav) {
                                favs.push(jid_fav.clone());
                            }
                            this.send_cmd(WaCommand::SyncFavorites { chat_jids: favs });
                        }),
                    ))
                    .child(subtle_btn(
                        "ca_wall",
                        "Custom Wallpaper",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            if let Some(p) = rfd::FileDialog::new().pick_file()
                                && let Ok(bytes) = std::fs::read(&p)
                            {
                                this.send_cmd(WaCommand::SetChatCustomWallpaper {
                                    chat_jid: Jid::new(jid_wall.clone()),
                                    image_bytes: bytes,
                                    dim_level: Some(0.35),
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ca_older",
                        "Load Older History",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            if let Some(first) = this.messages.first() {
                                this.send_cmd(WaCommand::FetchOlderHistory {
                                    chat_jid: Jid::new(jid_hist.clone()),
                                    oldest_msg_id: first.id.as_str().to_string(),
                                    oldest_from_me: first.direction
                                        == crate::types::MessageDirection::Outgoing,
                                    oldest_ts_ms: first.ts * 1000,
                                    count: 50,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ca_reup_all",
                        "Re-upload Media",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            let items: Vec<_> = this
                                .messages
                                .iter()
                                .filter(|m| m.media.is_some())
                                .take(10)
                                .map(|m| {
                                    (
                                        m.id.clone(),
                                        m.direction == crate::types::MessageDirection::Outgoing,
                                    )
                                })
                                .collect();
                            if !items.is_empty() {
                                this.send_cmd(WaCommand::RequestMediaReuploadBatch {
                                    chat_jid: Jid::new(jid_reup_b.clone()),
                                    items,
                                });
                            }
                        }),
                    ))
                    .child(subtle_btn(
                        "ca_export",
                        "Export .txt",
                        pal,
                        cx.listener(move |this, _, _, cx| {
                            this.export_chat_txt(&Jid::new(jid_exp.clone()), cx);
                        }),
                    ))
                    .child(subtle_btn(
                        "ca_clrk",
                        "Clear (Keep Starred)",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::ClearChatKeepStarred {
                                chat_jid: Jid::new(jid_cleark.clone()),
                            });
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "ca_clr",
                        "Clear Chat",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::ClearChat {
                                chat_jid: Jid::new(jid_clear.clone()),
                            });
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "ca_del",
                        "Delete Chat",
                        pal,
                        cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::DeleteChat {
                                chat_jid: Jid::new(jid_del.clone()),
                            });
                        }),
                    )),
            )
            .child(toggle_switch_row(
                "drw_lock_chat",
                "Lock chat",
                "Move this conversation into the Locked filter",
                is_locked,
                pal,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_chat_locked(&Jid::new(jid_lock.clone()), cx);
                }),
            ))
            .child(toggle_switch_row(
                "drw_fav_chat",
                "Favorite chat",
                "Include in the Favorites filter strip",
                is_favorite,
                pal,
                {
                    let jid_fav = jid_block.clone();
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_chat_favorite(&Jid::new(jid_fav.clone()), cx);
                    })
                },
            ))
            .when_some(
                app.group_invite_links.get(&jid_block).cloned(),
                |d, link| {
                    let cp = link.clone();
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.text_muted)
                                    .child("Group Invite Link"),
                            )
                            .child(
                                div()
                                    .id("drw_copy_inv_link")
                                    .text_size(px(12.5))
                                    .text_color(pal.accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Ok(mut cb) = arboard::Clipboard::new() {
                                            let _ = cb.set_text(cp.clone());
                                        }
                                        this.notice_banner = Some("Invite link copied.".into());
                                        cx.notify();
                                    }))
                                    .child(link),
                            ),
                    )
                },
            )
            .when_some(
                app.group_reported_messages
                    .get(&jid_block)
                    .filter(|r| !r.is_empty()),
                |d, reports| {
                    let mut rbox = div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_chrome)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.danger)
                                .child(format!("Reported Messages ({})", reports.len())),
                        );
                    for rep in reports.iter().take(10) {
                        let mid_jump = rep.message_id.clone();
                        rbox = rbox.child(
                            div()
                                .id(SharedString::from(format!("rep_m_{}", rep.message_id)))
                                .text_size(px(12.0))
                                .text_color(pal.text_secondary)
                                .cursor_pointer()
                                .hover(|s| s.text_color(pal.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_message(&mid_jump, cx);
                                }))
                                .child(format!(
                                    "Message {} · {} report(s)",
                                    rep.message_id, rep.reporter_count
                                )),
                        );
                    }
                    d.child(rbox)
                },
            )
            .when(!is_group, |d| {
                d.child(
                    div()
                        .id("drw_block_user")
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .py(px(10.0))
                        .text_size(px(14.0))
                        .text_color(if is_blocked { pal.accent } else { pal.danger })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, _| {
                            this.send_cmd(WaCommand::SetBlocked {
                                jid: jid_block.clone(),
                                blocked: !is_blocked,
                            });
                        }))
                        .child(
                            svg()
                                .path("icons/block.svg")
                                .size(px(16.0))
                                .text_color(if is_blocked { pal.accent } else { pal.danger }),
                        )
                        .child(if is_blocked {
                            format!("Unblock {display_name}")
                        } else {
                            format!("Block {display_name}")
                        }),
                )
            }),
    );

    scroll.into_any_element()
}

fn render_media_gallery(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let mut tabs = div()
        .flex()
        .flex_row()
        .border_b_1()
        .border_color(pal.border_hairline);
    for (tab, label) in [
        (MediaGalleryTab::Media, "Media"),
        (MediaGalleryTab::Links, "Links"),
        (MediaGalleryTab::Docs, "Docs"),
    ] {
        let active = app.media_gallery_tab == tab;
        tabs = tabs.child(
            div()
                .id(SharedString::from(format!("mg_{label}")))
                .flex_1()
                .py(px(12.0))
                .flex()
                .justify_center()
                .text_size(px(13.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if active { pal.accent } else { pal.text_muted })
                .border_b_2()
                .border_color(if active { pal.accent } else { pal.bg_list })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.media_gallery_tab = tab;
                    this.load_gallery(0, cx);
                }))
                .child(label),
        );
    }

    let mut grid = div().id(SharedString::from(format!("gallery_{:?}_{}", app.media_gallery_tab, app.gallery_page)))
        .flex().flex_wrap().items_start().gap(px(8.)).p(px(20.)).flex_1().min_h_0().overflow_y_scroll();
    if app.gallery_busy || app.gallery.is_empty() {
        grid = grid.child(div().text_color(pal.text_muted).child(if app.gallery_busy { "Loading…" } else { "No items" }));
    }
    match app.media_gallery_tab {
        MediaGalleryTab::Media => {
            for m in &app.gallery {
                let Some(att) = &m.media else { continue };
                if m.deleted || m.rich.view_once || m.rich.view_once_opened || m.rich.view_once_unavailable { continue; }
                let preview = att.thumb_path.clone().or_else(|| (att.kind != MediaKind::Video).then(|| att.local_path.clone()).flatten());
                let blur = app.privacy_blur.enabled && app.privacy_blur.blur_media_gallery
                    && !(app.privacy_blur.unblur_on_hover && app.hovered_media_gallery_id.as_deref() == Some(m.id.as_str()));
                let image = preview.as_ref().and_then(|p| if blur { app.lookup_blurred_media(p) } else { app.media_images.get(p).cloned() });
                let missing = preview.filter(|p| !app.media_images.contains_key(p) && !app.image_failed(p));
                let request = app.gallery_request;
                let weak = cx.weak_entity();
                let mid = m.id.clone();
                let hover = mid.as_str().to_owned();
                let full = att.local_path.clone();
                let label = match att.kind {
                    MediaKind::Gif => Some("GIF".to_owned()),
                    MediaKind::Video => {
                        let t = m.rich.video_duration_secs;
                        Some(if t > 0 { format!("{}:{:02}", t/60, t%60) } else { "Video".into() })
                    }
                    _ => None,
                };
                grid = grid.child(div().on_children_prepainted(move |children, window, cx| {
                    let Some(path) = &missing else { return };
                    if !children.iter().any(|b| b.intersects(&window.content_mask().bounds)) { return; }
                    let weak = weak.clone();
                    let path = path.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            if app.right_drawer == RightDrawerMode::MediaGallery && app.window_active
                                && !app.app_locked && app.gallery_request == request {
                                app.decode_image_async(path, Some(216), cx);
                            }
                        });
                    });
                }).id(SharedString::from(format!("mg_i_{}", m.id.as_str())))
                    .relative().size(px(107.)).flex_shrink_0().rounded(px(7.)).overflow_hidden()
                    .flex().items_center().justify_center().bg(pal.bg_chrome).cursor_pointer()
                    .on_hover(cx.listener(move |this, &over: &bool, _, cx| {
                        if this.privacy_blur.enabled && this.privacy_blur.unblur_on_hover {
                            this.hovered_media_gallery_id = over.then(|| hover.clone());
                            cx.notify();
                        }
                    }))
                    .on_click(crate::ui::app::chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                        if let Some(path) = &full { this.open_lightbox(path.clone(), mid.clone(), cx); }
                        else { this.request_download_media(&mid, cx); }
                    }))
                    .child(if let Some(h) = image { img(h).size_full().object_fit(ObjectFit::Cover).into_any_element() }
                        else { div().text_size(px(11.)).text_color(pal.text_muted).child(app.media_label(m)).into_any_element() })
                    .when_some(label, |d, label| d.child(div().absolute().left(px(5.)).bottom(px(5.))
                        .rounded(px(4.)).bg(gpui::rgba(0x000000aa)).px(px(5.)).text_size(px(11.)).text_color(rgb(0xffffff)).child(label))));
            }
        }
        MediaGalleryTab::Links => {
            for m in &app.gallery {
                if m.body.contains("http://") || m.body.contains("https://") {
                    let url = m
                        .body
                        .split_whitespace()
                        .find(|w| w.starts_with("http://") || w.starts_with("https://"))
                        .unwrap_or("")
                        .to_string();
                    let mid_l = m.id.as_str().to_string();
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("mg_l_{}", m.id.as_str())))
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !url.is_empty() {
                                    let _ = crate::os_integration::open_url_in_browser(&url);
                                } else {
                                    this.jump_to_message(&mid_l, cx);
                                }
                            }))
                            .text_size(px(12.5))
                            .text_color(pal.mention_blue)
                            .child(if app.privacy_blur.enabled && app.privacy_blur.blur_messages {
                                "Hidden link".to_owned()
                            } else { m.body.clone() }),
                    );
                }
            }
        }
        MediaGalleryTab::Docs => {
            for m in &app.gallery {
                if let Some(att) = &m.media
                    && att.kind == MediaKind::Document && !m.deleted && !m.rich.view_once
                {
                    let fname = formatting::document_name(att.file_name.as_deref(), None, att.mime_type.as_deref());
                    let ext = fname
                        .rsplit('.')
                        .next()
                        .filter(|e| e.len() <= 5 && *e != fname.as_str())
                        .or_else(|| formatting::document_extension(att.mime_type.as_deref()))
                        .unwrap_or("FILE")
                        .to_ascii_uppercase();
                    let bcol = file_badge_color(&ext);
                    let document_id = m.id.clone();
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("mg_d_{}", m.id.as_str())))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(crate::ui::app::chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                                this.request_document(&document_id, cx);
                            }))
                            .child(
                                div()
                                    .w(px(34.0))
                                    .h(px(38.0))
                                    .flex_shrink_0()
                                    .rounded(px(6.0))
                                    .bg(bcol)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(9.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(0xFFFFFF))
                                    .child(ext),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .text_color(pal.text_primary)
                                    .child(if app.privacy_blur.enabled && app.privacy_blur.blur_media_gallery {
                                        "Document".to_owned()
                                    } else { fname }),
                            ),
                    );
                }
            }
        }
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .child(tabs)
        .child(grid)
        .when(app.gallery_more || app.gallery_page > 0, |d| d.child(
            div().flex().justify_between().px(px(20.)).py(px(10.))
                .when(app.gallery_page > 0, |d| d.child(subtle_btn("gallery_prev", "Newer", pal,
                    cx.listener(|app, _, _, cx| app.load_gallery(app.gallery_page.saturating_sub(1), cx)))))
                .when(app.gallery_more, |d| d.child(subtle_btn("gallery_next", "Older", pal,
                    cx.listener(|app, _, _, cx| app.load_gallery(app.gallery_page + 1, cx)))))
        ))
        .into_any_element()
}

fn render_in_chat_search(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let q = app
        .in_chat_search_input
        .read(cx)
        .value()
        .to_ascii_lowercase();
    let date_q = app.in_chat_date_input.read(cx).value().trim().to_string();
    let active_flt = app.in_chat_search_filter;
    let active_date = app.in_chat_date_preset;
    let now_s = crate::ui::app::now_secs();

    let mut filter_chips = div()
        .flex()
        .flex_wrap()
        .gap(px(5.0))
        .px(px(12.0))
        .pb(px(6.0));
    for (flt, lbl) in [
        (InChatSearchFilter::All, "All"),
        (InChatSearchFilter::Media, "Media"),
        (InChatSearchFilter::Links, "Links"),
        (InChatSearchFilter::Docs, "Docs"),
        (InChatSearchFilter::FromMe, "Me"),
        (InChatSearchFilter::FromOthers, "Others"),
    ] {
        let active = active_flt == flt;
        filter_chips = filter_chips.child(
            div()
                .id(SharedString::from(format!("ics_flt_{lbl}")))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(if active {
                    pal.accent_dim
                } else {
                    pal.bg_chrome
                })
                .text_size(px(11.5))
                .text_color(if active { pal.accent } else { pal.text_muted })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.in_chat_search_filter = flt;
                    this.in_chat_search_match_ix = 0;
                    cx.notify();
                }))
                .child(lbl),
        );
    }

    let mut date_chips = div()
        .flex()
        .flex_wrap()
        .gap(px(5.0))
        .px(px(12.0))
        .pb(px(6.0));
    for (dp, lbl) in [
        (InChatDatePreset::Any, "Any Date"),
        (InChatDatePreset::Today, "Today"),
        (InChatDatePreset::Last7Days, "7d"),
        (InChatDatePreset::Last30Days, "30d"),
    ] {
        let active = active_date == dp;
        date_chips = date_chips.child(
            div()
                .id(SharedString::from(format!("ics_dp_{lbl}")))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(10.0))
                .bg(if active {
                    pal.accent_dim
                } else {
                    pal.bg_chrome
                })
                .text_size(px(11.0))
                .text_color(if active { pal.accent } else { pal.text_muted })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.in_chat_date_preset = dp;
                    this.in_chat_search_match_ix = 0;
                    cx.notify();
                }))
                .child(lbl),
        );
    }

    let matches: Vec<(usize, String, i64, String)> = app
        .messages
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| match active_date {
            InChatDatePreset::Any => true,
            InChatDatePreset::Today => now_s.saturating_sub(m.ts) <= 86_400,
            InChatDatePreset::Last7Days => now_s.saturating_sub(m.ts) <= 7 * 86_400,
            InChatDatePreset::Last30Days => now_s.saturating_sub(m.ts) <= 30 * 86_400,
        })
        .filter(|(_, m)| {
            if date_q.is_empty() {
                return true;
            }
            if let Ok(ts) = jiff::Timestamp::from_second(m.ts) {
                let iso = ts.to_string();
                iso.contains(&date_q)
            } else {
                true
            }
        })
        .filter(|(_, m)| match active_flt {
            InChatSearchFilter::All => true,
            InChatSearchFilter::Media => m.media.as_ref().is_some_and(|a| {
                matches!(
                    a.kind,
                    MediaKind::Image | MediaKind::Video | MediaKind::Audio
                )
            }),
            InChatSearchFilter::Links => m.body.contains("http://") || m.body.contains("https://"),
            InChatSearchFilter::Docs => m
                .media
                .as_ref()
                .is_some_and(|a| a.kind == MediaKind::Document),
            InChatSearchFilter::FromMe => m.direction == crate::types::MessageDirection::Outgoing,
            InChatSearchFilter::FromOthers => {
                m.direction == crate::types::MessageDirection::Incoming
            }
        })
        .filter_map(|(ix, m)| {
            let resolved = formatting::strip_mention_markers(&app.resolve_message_body(&m.body));
            if q.is_empty()
                && date_q.is_empty()
                && active_flt == InChatSearchFilter::All
                && active_date == InChatDatePreset::Any
            {
                return None;
            }
            if q.is_empty() || resolved.to_ascii_lowercase().contains(&q) {
                Some((ix, m.id.as_str().to_string(), m.ts, resolved))
            } else {
                None
            }
        })
        .collect();

    let match_count = matches.len();
    let cur_ix = if match_count == 0 {
        0
    } else {
        app.in_chat_search_match_ix.min(match_count - 1)
    };

    let match_ids_prev: Vec<String> = matches.iter().map(|(_, id, _, _)| id.clone()).collect();
    let match_ids_next = match_ids_prev.clone();

    let nav_bar = if match_count > 0 {
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.0))
                .pb(px(6.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_muted)
                        .child(format!("{} / {} matches", cur_ix + 1, match_count)),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("ics_prev")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_chrome)
                                .text_size(px(12.0))
                                .text_color(pal.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !match_ids_prev.is_empty() {
                                        let next = if this.in_chat_search_match_ix == 0 {
                                            match_ids_prev.len() - 1
                                        } else {
                                            this.in_chat_search_match_ix - 1
                                        };
                                        this.in_chat_search_match_ix = next;
                                        this.jump_to_message(&match_ids_prev[next], cx);
                                    }
                                }))
                                .child("↑ Prev"),
                        )
                        .child(
                            div()
                                .id("ics_next")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_chrome)
                                .text_size(px(12.0))
                                .text_color(pal.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !match_ids_next.is_empty() {
                                        let next = (this.in_chat_search_match_ix + 1)
                                            % match_ids_next.len();
                                        this.in_chat_search_match_ix = next;
                                        this.jump_to_message(&match_ids_next[next], cx);
                                    }
                                }))
                                .child("↓ Next"),
                        ),
                )
                .into_any_element(),
        )
    } else {
        None
    };

    let mut results = div()
        .id("chat_search_results")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .p(px(12.0))
        .gap(px(6.0));

    for (m_ix, (ix, mid, ts, resolved)) in matches.into_iter().enumerate() {
        let is_cur = m_ix == cur_ix;
        results = results.child(
            div()
                .id(SharedString::from(format!("srch_{ix}")))
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(if is_cur {
                    pal.bg_selected
                } else {
                    pal.bg_chrome
                })
                .border_1()
                .border_color(if is_cur {
                    pal.accent
                } else {
                    pal.border_hairline
                })
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.in_chat_search_match_ix = m_ix;
                    this.jump_to_message(&mid, cx);
                }))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .child(formatting::format_chat_list_time(ts)),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .child(resolved),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .child(
            div().p(px(12.0)).child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(18.0))
                    .bg(pal.bg_chrome)
                    .child(app.in_chat_search_input.clone()),
            ),
        )
        .child(filter_chips)
        .child(date_chips)
        .child(
            div().px(px(12.0)).pb(px(6.0)).child(
                div()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_chrome)
                    .child(app.in_chat_date_input.clone()),
            ),
        )
        .when_some(nav_bar, |d, nb| d.child(nb))
        .child(results)
        .into_any_element()
}

fn render_message_info(
    app: &WaGpuiApp, pal: Palette, window: &mut gpui::Window, cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut list = div().id("msg_info_scroll").flex().flex_col().flex_1().min_h_0()
        .overflow_y_scroll().gap(px(12.));
    let Some(id) = &app.inspected_message_id else { return list.into_any_element() };
    let pane = app.pane_view(app.focused_side());
    let Some(message) = pane.messages.iter().find(|m| &m.id == id) else {
        return list.child("Message unavailable").into_any_element();
    };
    let preview = if message.rich.view_once || message.rich.view_once_opened || message.rich.view_once_unavailable {
        div().text_color(pal.text_muted).child("View once media").into_any_element()
    } else {
        crate::ui::message_view::render_message_row(app, &pane, 338., message,
            false, false, false, true, pal, window, cx, Default::default(), |_, _| {})
    };
    list = list.child(div().id("info_original").relative().flex().justify_center().flex_shrink_0()
        .bg(pal.bg_app).py(px(18.)).child(preview)
        .child(div().absolute().inset_0().occlude()));
    let mut people = std::collections::HashMap::<String, &crate::types::MessageReceiptEntry>::new();
    for entry in app.message_receipts.get(id.as_str()).into_iter().flatten() {
        if entry.status < MessageStatus::Delivered || entry.participant_jid.is_empty() { continue; }
        let key = app.avatar_key(&entry.participant_jid);
        if key.ends_with("@g.us") || app.is_own_jid(&key) { continue; }
        people.entry(key).and_modify(|current| {
            if entry.status > current.status || (entry.status == current.status && entry.ts > 0
                && (current.ts <= 0 || entry.ts < current.ts)) { *current = entry; }
        }).or_insert(entry);
    }
    let mut people: Vec<_> = people.into_iter().collect();
    people.sort_by(|a, b| b.1.ts.cmp(&a.1.ts).then_with(|| a.0.cmp(&b.0)));
    let blur = app.privacy_blur.enabled;
    for (read, title) in [(true, "Read by"), (false, "Delivered to")] {
        let section = people.iter().filter(|(_, e)| (e.status >= MessageStatus::Read) == read);
        let color = if read { pal.tick_read } else { pal.text_muted };
        list = list.child(div().flex().items_center().gap(px(8.)).px(px(20.)).pt(px(10.))
            .text_color(pal.text_secondary).text_size(px(13.))
            .child(svg().path("icons/tick_double.svg").w(px(16.)).h(px(11.)).text_color(color))
            .child(format!("{title} ({})", section.clone().count())));
        for (jid, entry) in section {
            let avatar = if blur && app.privacy_blur.blur_profile_pics {
                app.lookup_blurred_avatar(jid)
            } else { app.lookup_avatar(jid) };
            let name = if blur && app.privacy_blur.blur_contacts { "Contact".to_owned() }
                else { app.resolve_group_sender_header(jid).0 };
            let when = if entry.ts > 0 { format!("{} at {}", formatting::format_date_divider(entry.ts),
                formatting::format_local_time(entry.ts)) } else { "Time unavailable".into() };
            list = list.child(div().flex().items_center().flex_shrink_0().px(px(20.)).gap(px(12.))
                .child(avatar.map(|h| img(h).size(px(40.)).rounded_full().object_fit(ObjectFit::Cover).into_any_element())
                    .unwrap_or_else(|| crate::ui::app::person_avatar(jid, 40., pal)))
                .child(div().flex().flex_col().min_w_0().gap(px(3.))
                    .child(div().text_color(pal.text_primary).text_size(px(14.)).truncate().child(name))
                    .child(div().text_color(pal.text_muted).text_size(px(12.)).child(when))));
        }
    }
    if people.is_empty() {
        list = list.child(div().px(px(20.)).text_color(pal.text_muted).child("No receipts yet"));
    }
    list.child(div().h(px(16.))).into_any_element()
}

fn action_circle(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    pal: Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(5.0))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .rounded_full()
                .bg(pal.bg_chrome)
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(pal.bg_hover))
                .child(svg().path(icon).size(px(19.0)).text_color(pal.accent)),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_secondary)
                .child(label),
        )
        .into_any_element()
}

fn drawer_toggle_row(
    id: &'static str,
    label: &'static str,
    pal: Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .py(px(10.0))
        .px(px(6.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(
            div()
                .text_size(px(14.0))
                .text_color(pal.text_primary)
                .child(label),
        )
        .child(
            svg()
                .path("icons/chevron_right.svg")
                .size(px(15.0))
                .text_color(pal.text_muted),
        )
        .into_any_element()
}
