use crate::emoji_sprites;
use crate::formatting;
use crate::store::sqlite::{ChatRow, MessageRow};
use crate::types::{
    format_file_size, BusinessLabel, ChatColorTheme, ContactNote, GroupInfoData, GroupJoinRequest,
    MediaKind, MessageDirection, MessageStatus, MuteDuration, ReportedGroupMessageItem,
};
use crate::ui::app::{MediaGalleryTab, RightDrawerMode, UiMsg};
use crate::ui::canvas_fx;
use crate::ui::icons;
use crate::ui::message_view;
use crate::ui::palette::{file_badge_color, label_color, Palette};
use iced::widget::{
    button, column, container, horizontal_space, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};
use std::collections::HashMap;
use std::path::PathBuf;

pub struct ResolvedReceiptRow {
    pub display_name: String,
    pub avatar: Element<'static, UiMsg>,
    pub status: MessageStatus,
    pub ts: i64,
}

#[allow(clippy::too_many_arguments)]
pub fn view_right_drawer<'a>(
    pal: Palette,
    width: f32,
    mode: RightDrawerMode,
    chat: Option<&'a ChatRow>,
    chat_title: String,
    contact_subtitle: String,
    avatar: Element<'static, UiMsg>,
    group_info: Option<&'a GroupInfoData>,
    participant_rows: Vec<(String, String, String, bool, Element<'static, UiMsg>)>,
    participant_search: &'a str,
    is_blocked: bool,
    is_business_account: bool,
    all_labels: &'a [BusinessLabel],
    chat_label_ids: &'a [String],
    gallery_tab: MediaGalleryTab,
    gallery_messages: &'a [MessageRow],
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    search_query: &'a str,
    messages: &'a [MessageRow],
    inspected_msg: Option<&'a MessageRow>,
    inspected_receipts: Vec<ResolvedReceiptRow>,
    inspected_group_other_count: usize,
    inspected_fallback_peer: Option<(String, Element<'static, UiMsg>)>,
    resolved_reaction_names: Vec<(String, String)>,
    group_invite_link: Option<&'a str>,
    group_join_requests: &'a [GroupJoinRequest],
    security_code: Option<&'a str>,
    contact_notes: Vec<ContactNote>,
    contact_note_draft: &'a str,
    member_label_draft: &'a str,
    group_subject_draft: &'a str,
    group_desc_draft: &'a str,
    group_add_phone_draft: &'a str,
    reported_messages: &'a [ReportedGroupMessageItem],
    share_history_on_add: bool,
    is_removed_from_group: bool,
    motion_phase: f32,
) -> Element<'a, UiMsg> {
    let title = match mode {
        RightDrawerMode::Closed => "",
        RightDrawerMode::ContactInfo => {
            if chat.is_some_and(|c| c.jid.as_str().ends_with("@g.us")) {
                "Group info"
            } else {
                "Contact info"
            }
        }
        RightDrawerMode::MediaGallery => "Media, links and docs",
        RightDrawerMode::InChatSearch => "Search messages",
        RightDrawerMode::MessageInfo => "Message info",
    };

    let header = container(
        row![
            button(icons::icon(icons::CLOSE, 17.0, pal.text_muted))
                .padding(6)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SetRightDrawer(RightDrawerMode::Closed)),
            text(title).size(15).color(pal.text_primary),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([12, 16])
    .style(move |_| panel_style(pal.bg_chrome, pal.border_subtle));

    let body: Element<'a, UiMsg> = match mode {
        RightDrawerMode::Closed => column![].into(),
        RightDrawerMode::ContactInfo => {
            let Some(c) = chat else {
                return container(text("Select a chat to inspect details.").size(13).color(pal.text_muted))
                    .padding(24)
                    .width(Length::Fixed(width))
                    .height(Length::Fill)
                    .style(move |_| panel_style(pal.bg_list, pal.border_subtle))
                    .into();
            };
            let is_group = c.jid.as_str().ends_with("@g.us");
            let jid_str = c.jid.as_str().to_string();
            let is_muted = c.muted_until > 0;
            let i_am_group_member = !is_group
                || (!is_removed_from_group && group_info.is_none_or(|g| g.i_am_participant));
            let i_am_group_admin =
                is_group && i_am_group_member && group_info.is_some_and(|g| g.i_am_admin);
            let header_sub = if is_group {
                if !i_am_group_member {
                    "Group · You're no longer a participant".to_string()
                } else {
                    match group_info {
                    Some(g) => format!("Group · {} members", g.participants.len()),
                    None => "Group".to_string(),
                    }
                }
            } else {
                contact_subtitle
            };

            let quick_actions = row![
                quick_pill(
                    pal,
                    icons::SEARCH,
                    "Search",
                    UiMsg::SetRightDrawer(RightDrawerMode::InChatSearch),
                ),
                quick_pill(
                    pal,
                    if is_muted { icons::BELL } else { icons::MUTE },
                    if is_muted { "Unmute" } else { "Mute" },
                    UiMsg::SetChatMuteDuration(
                        c.jid.clone(),
                        if is_muted { MuteDuration::Unmute } else { MuteDuration::Hours8 },
                    ),
                ),
                quick_pill(
                    pal,
                    icons::PHOTO,
                    "Media",
                    UiMsg::SetRightDrawer(RightDrawerMode::MediaGallery),
                ),
            ]
            .spacing(10);

            let mut col = column![
                container(
                    column![
                        avatar,
                        text(chat_title.clone())
                            .size(19)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                        text(header_sub).size(13).color(pal.text_muted),
                        quick_actions,
                    ]
                    .align_x(Alignment::Center)
                    .spacing(8),
                )
                .center_x(Length::Fill)
                .width(Length::Fill)
                .padding([20, 16])
                .style(move |_| band_box(pal.bg_list)),
            ]
            .spacing(8);

            // Inline Media, links & docs preview strip (WhatsApp Web parity)
            let preview_thumbs: Vec<&MessageRow> = gallery_messages
                .iter()
                .filter(|m| {
                    m.media.as_ref().is_some_and(|a| {
                        matches!(a.kind, MediaKind::Image | MediaKind::Video | MediaKind::Gif)
                    })
                })
                .take(3)
                .collect();
            let mut media_band = column![
                button(
                    row![
                        text("Media, links and docs").size(13).color(pal.text_muted),
                        horizontal_space(),
                        text(format!("{}", gallery_messages.len()))
                            .size(12)
                            .color(pal.text_muted),
                        icons::icon(icons::CHEVRON_RIGHT, 14.0, pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .width(Length::Fill)
                .padding([4, 2])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SetRightDrawer(RightDrawerMode::MediaGallery)),
            ]
            .spacing(8);
            if !preview_thumbs.is_empty() {
                let thumbs_row = row(preview_thumbs.into_iter().map(|m| {
                    let att = m.media.as_ref().unwrap();
                    let thumb = att.preview_path().and_then(|p| media_handles.get(p)).cloned();
                    let tile: Element<'a, UiMsg> = if let Some(h) = thumb {
                        container(
                            image(h)
                                .content_fit(ContentFit::Contain)
                                .width(Length::Fixed(94.0))
                                .height(Length::Fixed(74.0)),
                        )
                        .style(move |_| container::Style {
                            border: Border {
                                radius: 8.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .into()
                    } else {
                        container(icons::icon(icons::PHOTO, 18.0, pal.text_muted))
                            .center_x(Length::Fixed(94.0))
                            .center_y(Length::Fixed(74.0))
                            .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle))
                            .into()
                    };
                    button(tile)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(UiMsg::SetRightDrawer(RightDrawerMode::MediaGallery))
                        .into()
                }))
                .spacing(6);
                media_band = media_band.push(thumbs_row);
            }
            col = col.push(drawer_band(pal, "", media_band));

            // Quick state actions band + explicit mute durations (8h / 1 week / Always)
            let mute_pills = row![
                mute_choice_pill(pal, "8h", c.jid.clone(), MuteDuration::Hours8),
                mute_choice_pill(pal, "1 week", c.jid.clone(), MuteDuration::Week1),
                mute_choice_pill(pal, "Always", c.jid.clone(), MuteDuration::Always),
            ]
            .spacing(6);
            col = col.push(
                drawer_band(
                    pal,
                    "Chat controls",
                    column![
                        action_row(
                            pal,
                            icons::CALLS,
                            if is_group { "Start group voice call" } else { "Start voice call (MLOW E2EE)" },
                            pal.accent,
                            UiMsg::StartVoiceCall(jid_str.clone(), chat_title.clone(), is_group),
                        ),
                        action_row(
                            pal,
                            icons::PIN,
                            if c.pinned { "Unpin chat" } else { "Pin chat" },
                            pal.text_primary,
                            UiMsg::TogglePinChat(c.jid.clone()),
                        ),
                        action_row(
                            pal,
                            if is_muted { icons::BELL } else { icons::MUTE },
                            if is_muted { "Unmute notifications" } else { "Mute notifications" },
                            pal.text_primary,
                            UiMsg::SetChatMuteDuration(
                                c.jid.clone(),
                                if is_muted { MuteDuration::Unmute } else { MuteDuration::Hours8 },
                            ),
                        ),
                        row![
                            text("Mute for").size(11).color(pal.text_muted),
                            horizontal_space(),
                            mute_pills,
                        ]
                        .align_y(Alignment::Center)
                        .padding([2, 8]),
                        action_row(
                            pal,
                            icons::CHATS,
                            if c.unread > 0 { "Mark as read" } else { "Mark as unread" },
                            pal.text_primary,
                            UiMsg::ToggleChatUnread(c.jid.clone()),
                        ),
                        action_row(
                            pal,
                            icons::ARCHIVE,
                            if c.archived { "Unarchive chat" } else { "Archive chat" },
                            pal.text_primary,
                            UiMsg::ToggleArchiveChat(c.jid.clone()),
                        ),
                        action_row(
                            pal,
                            icons::STAR,
                            if c.favorite { "Remove from Favorites" } else { "Add to Favorites" },
                            pal.text_primary,
                            UiMsg::ToggleFavoriteChat(c.jid.clone()),
                        ),
                        action_row(
                            pal,
                            icons::LOCK,
                            if c.locked { "Unlock chat" } else { "Lock chat (syncs across devices)" },
                            if c.locked { pal.accent } else { pal.text_primary },
                            UiMsg::ToggleChatLock(c.jid.clone()),
                        ),
                    ]
                    .spacing(4),
                ),
            );

            // Per-chat Disappearing messages & Shared Chat Theme (server-synced)
            let disp_row = row![
                disappearing_pill(pal, "Off", c.disappearing_secs == 0, c.jid.clone(), 0),
                disappearing_pill(pal, "24h", c.disappearing_secs == 86_400, c.jid.clone(), 86_400),
                disappearing_pill(pal, "7d", c.disappearing_secs == 604_800, c.jid.clone(), 604_800),
                disappearing_pill(pal, "90d", c.disappearing_secs == 7_776_000, c.jid.clone(), 7_776_000),
            ]
            .spacing(6);
            let active_theme = ChatColorTheme::parse(&c.theme_id);
            let mut theme_row_1 = row![].spacing(6);
            let mut theme_row_2 = row![].spacing(6);
            for (idx, th) in ChatColorTheme::ALL.into_iter().enumerate() {
                let pill = chat_theme_pill(pal, th, active_theme == th, c.jid.clone());
                if idx < 5 {
                    theme_row_1 = theme_row_1.push(pill);
                } else {
                    theme_row_2 = theme_row_2.push(pill);
                }
            }
            if i_am_group_member {
                col = col.push(drawer_band(
                    pal,
                    "Disappearing messages & Chat theme",
                    column![
                        row![
                            icons::icon(icons::TIMER, 15.0, pal.text_muted),
                            text("Disappearing timer").size(12).color(pal.text_muted),
                            horizontal_space(),
                            disp_row,
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                        row![
                            icons::icon(icons::THEME_PALETTE, 15.0, pal.text_muted),
                            text("Shared chat theme").size(12).color(pal.text_muted),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                        theme_row_1,
                        theme_row_2,
                    ]
                    .spacing(8),
                ));
            }

            // Business Labels tagging section
            if is_business_account {
                let mut label_rows = column![].spacing(6);
                if all_labels.is_empty() {
                    label_rows = label_rows.push(
                        text("No labels yet. Create labels in Business tools.")
                            .size(12)
                            .color(pal.text_muted),
                    );
                } else {
                    for lbl in all_labels {
                        let attached = chat_label_ids.iter().any(|id| id == &lbl.id);
                        let swatch = label_color(lbl.color);
                        let j_clone = jid_str.clone();
                        let l_clone = lbl.id.clone();
                        label_rows = label_rows.push(
                            button(
                                row![
                                    icons::icon(icons::LABEL_TAG, 15.0, swatch),
                                    text(&lbl.name).size(13).color(pal.text_primary),
                                    horizontal_space(),
                                    text(if attached { "Tagged" } else { "Add" })
                                        .size(11)
                                        .color(if attached { pal.accent } else { pal.text_muted }),
                                ]
                                .align_y(Alignment::Center)
                                .spacing(8),
                            )
                            .width(Length::Fill)
                            .padding([7, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleChatLabel(j_clone, l_clone, !attached)),
                        );
                    }
                }
                col = col.push(drawer_band(pal, "Business labels", label_rows));
            }

            // Group metadata & searchable participants with circular avatars, resolved names & formatted phones
            if is_group {
                let mut grp_col = column![].spacing(8);
                if !i_am_group_member {
                    grp_col = grp_col.push(
                        container(
                            text("You're no longer a participant in this group.")
                                .size(12)
                                .color(pal.text_muted),
                        )
                        .padding([10, 12])
                        .width(Length::Fill)
                        .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle)),
                    );
                } else if let Some(info) = group_info {
                    if !info.description.trim().is_empty() {
                        grp_col = grp_col.push(
                            text(&info.description)
                                .size(13)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                        );
                    }
                    grp_col = grp_col.push(
                        text(format!("{} members", info.participants.len()))
                            .size(12)
                            .color(pal.accent),
                    );
                    if info.participants.len() > 4 {
                        grp_col = grp_col.push(
                            text_input("Search members...", participant_search)
                                .on_input(UiMsg::ParticipantSearchChanged)
                                .padding(7)
                                .style(move |_t, _s| text_input::Style {
                                    background: Background::Color(pal.bg_chrome),
                                    border: Border {
                                        color: pal.border_subtle,
                                        width: 1.0,
                                        radius: 14.0.into(),
                                    },
                                    icon: pal.text_muted,
                                    placeholder: pal.text_muted,
                                    value: pal.text_primary,
                                    selection: pal.accent_dim,
                                }),
                        );
                    }
                    let pq = participant_search.trim().to_lowercase();
                    for (m_jid, m_name, m_phone, is_admin, m_avatar) in participant_rows {
                        if !pq.is_empty()
                            && !m_name.to_lowercase().contains(&pq)
                            && !m_phone.to_lowercase().contains(&pq)
                        {
                            continue;
                        }
                        let m_jid_admin = m_jid.clone();
                        let m_jid_rem = m_jid.clone();
                        let g_jid_admin = jid_str.clone();
                        let g_jid_rem = jid_str.clone();
                        let is_self_row = m_name == "You";
                        let mut name_col = column![
                            text(m_name)
                                .size(13)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                        ]
                        .spacing(1)
                        .width(Length::Fill);
                        if !m_phone.is_empty() {
                            name_col = name_col.push(
                                text(m_phone).size(11).color(pal.text_muted),
                            );
                        }
                        let mut r = row![m_avatar, name_col]
                            .align_y(Alignment::Center)
                            .spacing(10);
                        if is_admin {
                            r = r.push(
                                container(text("Group admin").size(10).color(pal.accent))
                                    .padding([2, 7])
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.accent_dim)),
                                        border: Border {
                                            radius: 6.0.into(),
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    }),
                            );
                        }
                        if !is_self_row && i_am_group_admin {
                            r = r
                                .push(
                                    button(text(if is_admin { "Demote" } else { "Admin" }).size(10).color(pal.text_muted))
                                        .padding([3, 6])
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::SetGroupMemberAdmin(g_jid_admin, m_jid_admin, !is_admin)),
                                )
                                .push(
                                    button(icons::icon(icons::CLOSE, 12.0, pal.danger))
                                        .padding(4)
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::RemoveGroupMember(g_jid_rem, m_jid_rem)),
                                );
                        }
                        grp_col = grp_col.push(
                            button(r)
                                .width(Length::Fill)
                                .padding([6, 6])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::SelectChat(crate::types::Jid::new(m_jid))),
                        );
                    }
                } else {
                    // Animated skeleton shimmer rows while active group metadata loads
                    for _ in 0..3 {
                        grp_col = grp_col.push(
                            row![
                                canvas_fx::skeleton_shimmer(pal.bg_chrome, pal.text_muted, motion_phase, 34.0, 34.0, 17.0),
                                column![
                                    canvas_fx::skeleton_shimmer(pal.bg_chrome, pal.text_muted, motion_phase, 140.0, 10.0, 5.0),
                                    canvas_fx::skeleton_shimmer(pal.bg_chrome, pal.text_muted, motion_phase, 92.0, 8.0, 4.0),
                                ]
                                .spacing(6),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(10),
                        );
                    }
                }
                col = col.push(drawer_band(pal, "Group members", grp_col));

                // Group Admin Controls: strictly gated to active admins (hidden when kicked/left or non-admin!)
                if i_am_group_admin {
                    let mut admin_col = column![
                    row![
                        button(
                            row![
                                icons::icon(icons::LINK_CHAIN, 14.0, pal.accent),
                                text("Get invite link").size(12).color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .padding([6, 10])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::FetchGroupInviteLink(jid_str.clone(), false)),
                        button(text("Reset link").size(11).color(pal.danger))
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::FetchGroupInviteLink(jid_str.clone(), true)),
                        button(text("Join requests").size(11).color(pal.accent))
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::FetchGroupJoinRequests(jid_str.clone())),
                    ]
                    .spacing(6),
                    row![
                        button(text("Admins-only chat").size(11).color(pal.text_primary))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleGroupAnnounce(jid_str.clone(), true)),
                        button(text("All members chat").size(11).color(pal.text_muted))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleGroupAnnounce(jid_str.clone(), false)),
                    ]
                    .spacing(6),
                    row![
                        button(text("Lock info").size(11).color(pal.text_primary))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleGroupLocked(jid_str.clone(), true)),
                        button(text("Unlock info").size(11).color(pal.text_muted))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleGroupLocked(jid_str.clone(), false)),
                        button(text("Approval ON").size(11).color(pal.accent))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleGroupApproval(jid_str.clone(), true)),
                    ]
                    .spacing(6),
                    row![
                        button(text("History ON").size(11).color(pal.accent))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SetGroupHistory(jid_str.clone(), true)),
                        button(text("Limit sharing").size(11).color(pal.text_primary))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SetGroupLimitSharing(jid_str.clone(), true)),
                        button(text("Set photo").size(11).color(pal.text_primary))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::PickGroupPicture(jid_str.clone())),
                        button(text("Rm photo").size(11).color(pal.danger))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::RemoveGroupPicture(jid_str.clone())),
                    ]
                    .spacing(6),
                    row![
                        button(text("Admins add").size(11).color(pal.text_primary))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SetGroupMemberAddMode(jid_str.clone(), true)),
                        button(text("All add").size(11).color(pal.text_muted))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SetGroupMemberAddMode(jid_str.clone(), false)),
                        button(text("Restrict fwd").size(11).color(pal.accent))
                            .padding([5, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SetGroupNoFrequentlyForwarded(jid_str.clone(), true)),
                    ]
                    .spacing(6),
                    row![
                        text_input("Rename group...", group_subject_draft)
                            .on_input(UiMsg::GroupSubjectDraftChanged)
                            .on_submit(UiMsg::SubmitGroupSubject(jid_str.clone()))
                            .padding(6)
                            .size(11),
                        button(text("Rename").size(11).color(pal.on_accent))
                            .padding([5, 10])
                            .style(move |_t, _s| button::Style {
                                background: Some(Background::Color(pal.accent)),
                                text_color: pal.on_accent,
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            })
                            .on_press(UiMsg::SubmitGroupSubject(jid_str.clone())),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                    row![
                        text_input("Update description...", group_desc_draft)
                            .on_input(UiMsg::GroupDescDraftChanged)
                            .on_submit(UiMsg::SubmitGroupDesc(jid_str.clone()))
                            .padding(6)
                            .size(11),
                        button(text("Save").size(11).color(pal.accent))
                            .padding([5, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SubmitGroupDesc(jid_str.clone())),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                    row![
                        text_input("Add member phone...", group_add_phone_draft)
                            .on_input(UiMsg::GroupAddPhoneDraftChanged)
                            .on_submit(UiMsg::SubmitAddGroupMember(jid_str.clone()))
                            .padding(6)
                            .size(11),
                        button(text("+ Add").size(11).color(pal.on_accent))
                            .padding([5, 10])
                            .style(move |_t, _s| button::Style {
                                background: Some(Background::Color(pal.accent)),
                                text_color: pal.on_accent,
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            })
                            .on_press(UiMsg::SubmitAddGroupMember(jid_str.clone())),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                    row![
                        button(
                            text(if share_history_on_add {
                                "Share recent history: ON"
                            } else {
                                "Share recent history: OFF"
                            })
                            .size(11)
                            .color(if share_history_on_add {
                                pal.on_accent
                            } else {
                                pal.text_muted
                            }),
                        )
                        .padding([4, 9])
                        .style(move |_t, s| {
                            if share_history_on_add {
                                button::Style {
                                    background: Some(Background::Color(pal.accent)),
                                    text_color: pal.on_accent,
                                    border: Border { radius: 8.0.into(), ..Default::default() },
                                    ..Default::default()
                                }
                            } else {
                                ghost_btn(pal, s)
                            }
                        })
                        .on_press(UiMsg::ToggleShareHistoryOnAdd),
                        button(text("Reported msgs").size(11).color(pal.accent))
                            .padding([4, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::FetchGroupReportedMessages(jid_str.clone())),
                    ]
                    .spacing(6),
                    if reported_messages.is_empty() {
                        Element::from(text("").size(1))
                    } else {
                        let mut rcol = column![
                            text(format!("Reported to admins ({})", reported_messages.len()))
                                .size(11)
                                .color(pal.danger),
                        ]
                        .spacing(3);
                        for rep in reported_messages.iter().take(6) {
                            rcol = rcol.push(
                                text(format!(
                                    "Msg {} ({} report{})",
                                    rep.message_id,
                                    rep.reporter_count,
                                    if rep.reporter_count == 1 { "" } else { "s" }
                                ))
                                .size(10)
                                .color(pal.text_muted),
                            );
                        }
                        rcol.into()
                    },
                    row![
                        text_input("My group role label...", member_label_draft)
                            .on_input(UiMsg::MemberLabelDraftChanged)
                            .on_submit(UiMsg::SaveGroupMemberLabel(jid_str.clone()))
                            .padding(6)
                            .size(11),
                        button(text("Set label").size(11).color(pal.on_accent))
                            .padding([5, 10])
                            .style(move |_t, _s| button::Style {
                                background: Some(Background::Color(pal.accent)),
                                text_color: pal.on_accent,
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            })
                            .on_press(UiMsg::SaveGroupMemberLabel(jid_str.clone())),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                ]
                .spacing(6);

                if let Some(link) = group_invite_link {
                    let l_copy = link.to_string();
                    admin_col = admin_col.push(
                        container(
                            row![
                                text(link).size(11).color(pal.accent).width(Length::Fill),
                                button(text("Copy").size(11).color(pal.on_accent))
                                    .padding([4, 10])
                                    .style(move |_t, _s| button::Style {
                                        background: Some(Background::Color(pal.accent)),
                                        text_color: pal.on_accent,
                                        border: Border { radius: 8.0.into(), ..Default::default() },
                                        ..Default::default()
                                    })
                                    .on_press(UiMsg::CopyText(l_copy)),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .padding([6, 8])
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.bg_chrome)),
                            border: Border { radius: 8.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    );
                }

                for req in group_join_requests {
                    let gj1 = jid_str.clone();
                    let gj2 = jid_str.clone();
                    let mj1 = req.jid.clone();
                    let mj2 = req.jid.clone();
                    admin_col = admin_col.push(
                        row![
                            text(formatting::format_jid_human(&req.jid))
                                .size(12)
                                .color(pal.text_primary)
                                .width(Length::Fill),
                            button(text("Approve").size(11).color(pal.accent))
                                .padding([4, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::HandleGroupJoinRequest(gj1, mj1, true)),
                            button(text("Reject").size(11).color(pal.danger))
                                .padding([4, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::HandleGroupJoinRequest(gj2, mj2, false)),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    );
                }
                    col = col.push(drawer_band(pal, "Group admin & Invites", admin_col));
                } else if i_am_group_member && let Some(info) = group_info {
                    // Non-admin active participant: only show own role label + unlocked group info edits.
                    let mut member_col = column![
                        row![
                            text_input("My group role label...", member_label_draft)
                                .on_input(UiMsg::MemberLabelDraftChanged)
                                .on_submit(UiMsg::SaveGroupMemberLabel(jid_str.clone()))
                                .padding(6)
                                .size(11),
                            button(text("Set label").size(11).color(pal.accent))
                                .padding([5, 10])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::SaveGroupMemberLabel(jid_str.clone())),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    ]
                    .spacing(6);
                    if !info.is_locked {
                        member_col = member_col
                            .push(
                                row![
                                    text_input("Rename group...", group_subject_draft)
                                        .on_input(UiMsg::GroupSubjectDraftChanged)
                                        .on_submit(UiMsg::SubmitGroupSubject(jid_str.clone()))
                                        .padding(6)
                                        .size(11),
                                    button(text("Rename").size(11).color(pal.on_accent))
                                        .padding([5, 10])
                                        .style(move |_t, _s| button::Style {
                                            background: Some(Background::Color(pal.accent)),
                                            text_color: pal.on_accent,
                                            border: Border { radius: 6.0.into(), ..Default::default() },
                                            ..Default::default()
                                        })
                                        .on_press(UiMsg::SubmitGroupSubject(jid_str.clone())),
                                ]
                                .align_y(Alignment::Center)
                                .spacing(6),
                            )
                            .push(
                                row![
                                    text_input("Update description...", group_desc_draft)
                                        .on_input(UiMsg::GroupDescDraftChanged)
                                        .on_submit(UiMsg::SubmitGroupDesc(jid_str.clone()))
                                        .padding(6)
                                        .size(11),
                                    button(text("Save").size(11).color(pal.accent))
                                        .padding([5, 10])
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::SubmitGroupDesc(jid_str.clone())),
                                ]
                                .align_y(Alignment::Center)
                                .spacing(6),
                            );
                    }
                    col = col.push(drawer_band(pal, "Group settings", member_col));
                }
            }

            // Encryption Security Code (60-digit safety number) & Contact Save
            if !is_group {
                let mut sec_col = column![].spacing(8);
                if let Some(code) = security_code {
                    let formatted: String = code
                        .chars()
                        .collect::<Vec<_>>()
                        .chunks(5)
                        .map(|c| c.iter().collect::<String>())
                        .collect::<Vec<_>>()
                        .join("  ");
                    sec_col = sec_col.push(
                        container(
                            text(formatted)
                                .size(12)
                                .font(iced::Font::MONOSPACE)
                                .color(pal.text_primary),
                        )
                        .padding(10)
                        .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle)),
                    );
                }
                sec_col = sec_col.push(
                    row![
                        button(text("Verify 60-digit code").size(11).color(pal.accent))
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::FetchSecurityCode(jid_str.clone())),
                        button(text("Save contact").size(11).color(pal.text_primary))
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SaveContactToWa(jid_str.clone(), chat_title.clone())),
                        button(text("Remove").size(11).color(pal.danger))
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::RemoveContactFromWa(jid_str.clone())),
                    ]
                    .spacing(8),
                );
                col = col.push(drawer_band(pal, "Encryption & Contact", sec_col));
            }

            // Custom wallpaper sync, Favorite sync & On-demand PDO History Sync
            let mut extras_col = column![
                action_row(
                    pal,
                    icons::THEME_PALETTE,
                    "Set custom chat wallpaper (synced)",
                    pal.text_primary,
                    UiMsg::PickCustomChatWallpaper(jid_str.clone()),
                ),
                action_row(
                    pal,
                    icons::STAR,
                    if chat.is_some_and(|c| c.favorite) {
                        "Remove from Favorites (synced)"
                    } else {
                        "Add to Favorites (synced)"
                    },
                    pal.accent,
                    UiMsg::ToggleFavoriteActiveChat,
                ),
                action_row(
                    pal,
                    icons::REFRESH,
                    "Load older messages from phone (PDO)",
                    pal.accent,
                    UiMsg::FetchOlderHistoryFromPhone,
                ),
                action_row(
                    pal,
                    icons::DOWNLOAD,
                    "Export chat history (.txt)",
                    pal.text_primary,
                    UiMsg::ExportCurrentChat,
                ),
                action_row(
                    pal,
                    icons::REFRESH,
                    "Batch re-download expired media",
                    pal.text_primary,
                    UiMsg::BatchReuploadChatMedia,
                ),
            ]
            .spacing(4);
            if !is_group {
                extras_col = extras_col.push(action_row(
                    pal,
                    icons::INFO,
                    "Refresh verified contact info (usync)",
                    pal.accent,
                    UiMsg::FetchContactUserInfo(jid_str.clone()),
                ));
            }
            col = col.push(drawer_band(pal, "Chat Tools & History", extras_col));

            // Business Contact Notes (full read + write + delete synced via App State NOTE_EDIT)
            {
                let mut notes_col = column![
                    row![
                        text_input("Add customer/contact note (synced)...", contact_note_draft)
                            .on_input(UiMsg::ContactNoteDraftChanged)
                            .on_submit(UiMsg::SaveContactNote(jid_str.clone()))
                            .padding(7)
                            .size(12)
                            .style(move |_t, s| input_style(pal, s)),
                        button(text("Save").size(11).color(pal.on_accent))
                            .padding([6, 10])
                            .style(move |_t, _s| button::Style {
                                background: Some(Background::Color(pal.accent)),
                                text_color: pal.on_accent,
                                border: Border { radius: 8.0.into(), ..Default::default() },
                                ..Default::default()
                            })
                            .on_press(UiMsg::SaveContactNote(jid_str.clone())),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                ]
                .spacing(6);
                for note in contact_notes {
                    let del_id = note.id.clone();
                    let del_chat = jid_str.clone();
                    notes_col = notes_col.push(
                        container(
                            row![
                                column![
                                    text(note.content).size(12).color(pal.text_primary),
                                    text(formatting::format_chat_list_time(note.updated_at))
                                        .size(10)
                                        .color(pal.text_muted),
                                ]
                                .spacing(3)
                                .width(Length::Fill),
                                button(icons::icon(icons::CLOSE, 12.0, pal.danger))
                                    .padding(4)
                                    .style(move |_t, s| ghost_btn(pal, s))
                                    .on_press(UiMsg::DeleteContactNote(del_id, del_chat)),
                            ]
                            .align_y(Alignment::Start)
                            .spacing(6),
                        )
                        .padding(8)
                        .width(Length::Fill)
                        .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle)),
                    );
                }
                col = col.push(drawer_band(pal, "Contact notes (CRM)", notes_col));
            }

            // Danger actions
            let mut danger_col = column![].spacing(4);
            if is_group && i_am_group_member {
                danger_col = danger_col.push(action_row(
                    pal,
                    icons::LOGOUT,
                    "Exit group",
                    pal.danger,
                    UiMsg::LeaveGroup(jid_str.clone()),
                ));
            }
            if !is_group {
                danger_col = danger_col.push(action_row(
                    pal,
                    icons::BLOCK,
                    if is_blocked { "Unblock contact" } else { "Block contact" },
                    pal.danger,
                    UiMsg::SetBlockedContact(jid_str, !is_blocked),
                ));
            }
            danger_col = danger_col
                .push(action_row(
                    pal,
                    icons::TRASH,
                    "Clear chat messages",
                    pal.danger,
                    UiMsg::ClearCurrentChat,
                ))
                .push(action_row(
                    pal,
                    icons::STAR,
                    "Clear chat (keep starred)",
                    pal.text_primary,
                    UiMsg::ClearCurrentChatKeepStarred,
                ))
                .push(action_row(
                    pal,
                    icons::LOGOUT,
                    "Delete chat",
                    pal.danger,
                    UiMsg::DeleteCurrentChat,
                ));
            col = col.push(drawer_band(pal, "Safety & Cleanup", danger_col));

            container(scrollable(col).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_app)),
                    ..Default::default()
                })
                .into()
        }
        RightDrawerMode::MediaGallery => {
            let tabs = row![
                tab_pill(pal, "Media", MediaGalleryTab::Media, gallery_tab),
                tab_pill(pal, "Links", MediaGalleryTab::Links, gallery_tab),
                tab_pill(pal, "Docs", MediaGalleryTab::Docs, gallery_tab),
            ]
            .spacing(6);

            let mut content = column![].spacing(10).padding([8, 14]);
            match gallery_tab {
                MediaGalleryTab::Media => {
                    let media_items: Vec<&MessageRow> = gallery_messages
                        .iter()
                        .filter(|m| {
                            m.media.as_ref().is_some_and(|a| {
                                matches!(a.kind, MediaKind::Image | MediaKind::Video | MediaKind::Gif)
                            })
                        })
                        .collect();
                    if media_items.is_empty() {
                        content = content.push(
                            text("No shared photos or videos cached for this chat yet.")
                                .size(13)
                                .color(pal.text_muted),
                        );
                    } else {
                        for chunk in media_items.chunks(3) {
                            let r = row(chunk.iter().map(|m| {
                                let att = m.media.as_ref().unwrap();
                                let thumb = att
                                    .preview_path()
                                    .and_then(|p| media_handles.get(p))
                                    .cloned();
                                let full_path = att.local_path.clone().or_else(|| att.thumb_path.clone());
                                let fname = att.file_name.clone().unwrap_or_else(|| "Media".to_string());
                                let meta = format_file_size(att.file_size);
                                let tile: Element<'a, UiMsg> = if let Some(h) = thumb {
                                    image(h)
                                        .content_fit(ContentFit::Contain)
                                        .width(Length::Fixed(96.0))
                                        .height(Length::Fixed(96.0))
                                        .into()
                                } else {
                                    container(icons::icon(icons::PHOTO, 22.0, pal.text_muted))
                                        .center_x(Length::Fixed(96.0))
                                        .center_y(Length::Fixed(96.0))
                                        .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle))
                                        .into()
                                };
                                let mut b = button(tile).padding(0).style(|_t, _s| button::Style::default());
                                if att.kind == MediaKind::Video {
                                    if let Some(lp) = att.local_path.clone() {
                                        b = b.on_press(UiMsg::OpenVideoLightbox(
                                            m.id.clone(),
                                            lp,
                                            fname,
                                            meta,
                                        ));
                                    }
                                } else if let Some(dp) = full_path {
                                    b = b.on_press(UiMsg::OpenLightbox(dp, fname, meta, att.local_path.clone()));
                                }
                                b.into()
                            }))
                            .spacing(6);
                            content = content.push(r);
                        }
                    }
                }
                MediaGalleryTab::Links => {
                    let mut found = 0usize;
                    for m in gallery_messages {
                        for url in formatting::extract_urls(&m.body) {
                            found += 1;
                            let u = url.clone();
                            content = content.push(
                                button(
                                    column![
                                        text(url).size(12).color(pal.accent),
                                        text(formatting::format_chat_list_time(m.ts))
                                            .size(11)
                                            .color(pal.text_muted),
                                    ]
                                    .spacing(3),
                                )
                                .width(Length::Fill)
                                .padding([8, 10])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::OpenExternalUrl(u)),
                            );
                        }
                    }
                    if found == 0 {
                        content = content.push(
                            text("No links found in this conversation.")
                                .size(13)
                                .color(pal.text_muted),
                        );
                    }
                }
                MediaGalleryTab::Docs => {
                    let docs: Vec<&MessageRow> = gallery_messages
                        .iter()
                        .filter(|m| {
                            m.media
                                .as_ref()
                                .is_some_and(|a| matches!(a.kind, MediaKind::Document | MediaKind::Audio))
                        })
                        .collect();
                    if docs.is_empty() {
                        content = content.push(
                            text("No documents or audio files in this chat.")
                                .size(13)
                                .color(pal.text_muted),
                        );
                    } else {
                        for m in docs {
                            let att = m.media.as_ref().unwrap();
                            let ext = att.extension_badge();
                            let badge_bg = file_badge_color(&ext);
                            let name = att.file_name.as_deref().unwrap_or("File");
                            let mut r = row![
                                container(text(ext).size(10).color(Color::WHITE))
                                    .center_x(Length::Fixed(38.0))
                                    .center_y(Length::Fixed(34.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(badge_bg)),
                                        border: Border {
                                            radius: 6.0.into(),
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    }),
                                column![
                                    text(name).size(12).color(pal.text_primary),
                                    text(format_file_size(att.file_size))
                                        .size(11)
                                        .color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(10);
                            if let Some(p) = &att.local_path {
                                let preview_name = name.to_string();
                                r = r.push(
                                    button(text("Preview").size(11).color(pal.accent))
                                        .padding([4, 8])
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::OpenFilePreview(p.clone(), preview_name)),
                                );
                                r = r.push(
                                    button(text("Open with...").size(11).color(pal.text_primary))
                                        .padding([4, 8])
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::OpenMediaFile(p.clone())),
                                );
                            }
                            content = content.push(
                                container(r)
                                    .padding([8, 10])
                                    .style(move |_| card_box(pal.bg_card_inner, pal.border_subtle)),
                            );
                        }
                    }
                }
            }

            column![
                container(tabs).padding([10, 14]),
                scrollable(content).height(Length::Fill),
            ]
            .height(Length::Fill)
            .into()
        }
        RightDrawerMode::InChatSearch => {
            let q = search_query.trim().to_lowercase();
            let matches: Vec<&MessageRow> = if q.is_empty() {
                Vec::new()
            } else {
                messages
                    .iter()
                    .rev()
                    .filter(|m| {
                        !m.deleted
                            && (m.body.to_lowercase().contains(&q)
                                || m.media
                                    .as_ref()
                                    .and_then(|a| a.file_name.as_deref())
                                    .is_some_and(|n| n.to_lowercase().contains(&q)))
                    })
                    .take(80)
                    .collect()
            };

            let search_box = container(
                row![
                    icons::icon(icons::SEARCH, 15.0, pal.text_muted),
                    text_input("Search in this chat...", search_query)
                        .on_input(UiMsg::ChatSearchChanged)
                        .padding(8)
                        .style(move |_t, _s| text_input::Style {
                            background: Background::Color(Color::TRANSPARENT),
                            border: Border::default(),
                            icon: pal.text_muted,
                            placeholder: pal.text_muted,
                            value: pal.text_primary,
                            selection: pal.accent_dim,
                        }),
                ]
                .align_y(Alignment::Center)
                .spacing(8)
                .padding([0, 10]),
            )
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 18.0.into(),
                },
                ..Default::default()
            });

            let mut list = column![].spacing(6).padding([4, 14]);
            if q.is_empty() {
                list = list.push(
                    text("Type a word or filename to find matching messages.")
                        .size(12)
                        .color(pal.text_muted),
                );
            } else if matches.is_empty() {
                list = list.push(
                    text("No matching messages loaded in this chat.")
                        .size(13)
                        .color(pal.text_muted),
                );
            } else {
                list = list.push(
                    text(format!("{} match(es)", matches.len()))
                        .size(12)
                        .color(pal.accent),
                );
                for m in matches {
                    let snippet = if m.body.is_empty() {
                        m.media
                            .as_ref()
                            .and_then(|a| a.file_name.clone())
                            .unwrap_or_else(|| "Attachment".to_string())
                    } else {
                        m.body.clone()
                    };
                    list = list.push(
                        button(
                            column![
                                row![
                                    text(formatting::format_jid_human(&m.sender))
                                        .size(11)
                                        .color(pal.accent),
                                    horizontal_space(),
                                    text(formatting::format_chat_list_time(m.ts))
                                        .size(10)
                                        .color(pal.text_muted),
                                ],
                                text(snippet).size(13).color(pal.text_primary),
                            ]
                            .spacing(3),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::JumpToMessage(m.id.clone())),
                    );
                }
            }

            column![
                container(search_box).padding([10, 14]),
                scrollable(list).height(Length::Fill),
            ]
            .height(Length::Fill)
            .into()
        }
        RightDrawerMode::MessageInfo => {
            let mut col = column![].spacing(0);
            if let Some(m) = inspected_msg {
                let is_out = matches!(m.direction, MessageDirection::Outgoing);
                let is_group_chat = chat.is_some_and(|c| c.jid.as_str().ends_with("@g.us"));
                let bubble_bg = if is_out { pal.bg_outgoing } else { pal.bg_incoming };

                // Message preview stage (dark canvas, right-aligned bubble, forward button)
                let mut preview_inner = column![].spacing(4);
                if let Some(att) = &m.media {
                    if let Some(handle) = att.preview_path().and_then(|p| media_handles.get(p)).cloned() {
                        preview_inner = preview_inner.push(
                            container(
                                image(handle)
                                    .content_fit(ContentFit::Contain)
                                    .width(Length::Fixed(224.0))
                                    .height(Length::Fixed(132.0)),
                            )
                            .style(|_| container::Style {
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                        );
                    } else {
                        preview_inner = preview_inner.push(
                            text(att.sidebar_preview(&m.body))
                                .size(13)
                                .color(pal.text_primary),
                        );
                    }
                }
                if !m.body.trim().is_empty() {
                    preview_inner = preview_inner.push(message_view::render_rich_body(pal, m.body.clone()));
                }
                let mut ts_row = row![
                    horizontal_space(),
                    text(formatting::format_local_time(m.ts))
                        .size(11)
                        .color(pal.text_muted),
                ]
                .align_y(Alignment::Center)
                .spacing(4);
                if is_out {
                    ts_row = ts_row.push(message_view::render_status_tick(pal, m.status, 13.0));
                }
                preview_inner = preview_inner.push(ts_row);

                let bubble_box = container(preview_inner)
                    .max_width(242.0)
                    .padding([6, 8])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(bubble_bg)),
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                let bubble_with_tail: Element<'a, UiMsg> = if is_out {
                    row![bubble_box, canvas_fx::bubble_tail(true, bubble_bg)]
                        .align_y(Alignment::Start)
                        .into()
                } else {
                    row![canvas_fx::bubble_tail(false, bubble_bg), bubble_box]
                        .align_y(Alignment::Start)
                        .into()
                };
                let fwd_btn = button(
                    container(icons::icon(icons::FORWARD, 14.0, pal.text_primary))
                        .center_x(Length::Fixed(30.0))
                        .center_y(Length::Fixed(30.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.bg_popover)),
                            border: Border { radius: 15.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                .padding(0)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::OpenForwardModal(m.id.clone()));

                let preview_stage = container(
                    row![horizontal_space(), fwd_btn, bubble_with_tail]
                        .align_y(Alignment::Center)
                        .spacing(8)
                        .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding([18, 16])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_app)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        ..Default::default()
                    },
                    ..Default::default()
                });
                col = col.push(preview_stage);

                // Split resolved receipts into Read/Played vs Delivered
                let mut read_by: Vec<ResolvedReceiptRow> = Vec::new();
                let mut delivered_to: Vec<ResolvedReceiptRow> = Vec::new();
                for entry in inspected_receipts {
                    match entry.status {
                        MessageStatus::Read | MessageStatus::Played => read_by.push(entry),
                        MessageStatus::Delivered => delivered_to.push(entry),
                        _ => {}
                    }
                }
                let read_count = read_by.len();
                let delivered_count = delivered_to.len();
                let is_voice_or_audio = m
                    .media
                    .as_ref()
                    .is_some_and(|a| a.kind == MediaKind::Audio);
                let read_header_label = if is_voice_or_audio { "Played by" } else { "Read by" };

                // 1:1 chat fallback when no per-participant receipt rows were recorded yet
                let mut sections = column![].spacing(14).padding([16, 18]);

                let mut read_sec = column![
                    row![
                        icons::icon(icons::CHECK_ALL, 15.0, pal.tick_read),
                        text(read_header_label).size(13).color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                ]
                .spacing(12);
                if !read_by.is_empty() {
                    for entry in read_by {
                        let ts_str = format!(
                            "{} at {}",
                            formatting::format_date_divider(entry.ts),
                            formatting::format_local_time(entry.ts)
                        );
                        read_sec = read_sec.push(
                            row![
                                entry.avatar,
                                column![
                                    text(entry.display_name)
                                        .size(14)
                                        .font(iced::Font {
                                            weight: iced::font::Weight::Medium,
                                            ..iced::Font::DEFAULT
                                        })
                                        .shaping(text::Shaping::Advanced)
                                        .color(pal.text_primary),
                                    text(ts_str).size(12).color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(12),
                        );
                    }
                } else if !is_group_chat && matches!(m.status, MessageStatus::Read | MessageStatus::Played) {
                    if let Some((peer_name, peer_av)) = inspected_fallback_peer {
                        read_sec = read_sec.push(
                            row![
                                peer_av,
                                column![
                                    text(peer_name)
                                        .size(14)
                                        .font(iced::Font {
                                            weight: iced::font::Weight::Medium,
                                            ..iced::Font::DEFAULT
                                        })
                                        .shaping(text::Shaping::Advanced)
                                        .color(pal.text_primary),
                                    text(format!(
                                        "{} at {}",
                                        formatting::format_date_divider(m.ts),
                                        formatting::format_local_time(m.ts)
                                    ))
                                    .size(12)
                                    .color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(12),
                        );
                    }
                } else {
                    read_sec = read_sec.push(
                        text("Not read yet").size(12).color(pal.text_muted),
                    );
                }
                if is_group_chat && inspected_group_other_count > read_count {
                    let rem = inspected_group_other_count - read_count;
                    read_sec = read_sec.push(
                        text(format!("{rem} remaining")).size(12).color(pal.text_muted),
                    );
                }
                sections = sections.push(read_sec);

                sections = sections.push(
                    container(text(""))
                        .width(Length::Fill)
                        .height(Length::Fixed(1.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.border_subtle)),
                            ..Default::default()
                        }),
                );

                let mut deliv_sec = column![
                    row![
                        icons::icon(icons::CHECK_ALL, 15.0, pal.text_muted),
                        text("Delivered to").size(13).color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                ]
                .spacing(12);
                if !delivered_to.is_empty() {
                    for entry in delivered_to {
                        let ts_str = format!(
                            "{} at {}",
                            formatting::format_date_divider(entry.ts),
                            formatting::format_local_time(entry.ts)
                        );
                        deliv_sec = deliv_sec.push(
                            row![
                                entry.avatar,
                                column![
                                    text(entry.display_name)
                                        .size(14)
                                        .font(iced::Font {
                                            weight: iced::font::Weight::Medium,
                                            ..iced::Font::DEFAULT
                                        })
                                        .shaping(text::Shaping::Advanced)
                                        .color(pal.text_primary),
                                    text(ts_str).size(12).color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(12),
                        );
                    }
                } else if !is_group_chat && matches!(m.status, MessageStatus::Delivered | MessageStatus::Read | MessageStatus::Played) {
                    deliv_sec = deliv_sec.push(
                        text(format!(
                            "{} at {}",
                            formatting::format_date_divider(m.ts),
                            formatting::format_local_time(m.ts)
                        ))
                        .size(12)
                        .color(pal.text_muted),
                    );
                } else {
                    deliv_sec = deliv_sec.push(
                        text("Pending delivery").size(12).color(pal.text_muted),
                    );
                }
                if is_group_chat && inspected_group_other_count > (read_count + delivered_count) {
                    let rem = inspected_group_other_count - (read_count + delivered_count);
                    deliv_sec = deliv_sec.push(
                        text(format!("{rem} remaining")).size(12).color(pal.text_muted),
                    );
                }
                sections = sections.push(deliv_sec);

                if !resolved_reaction_names.is_empty() {
                    sections = sections.push(
                        container(text(""))
                            .width(Length::Fill)
                            .height(Length::Fixed(1.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.border_subtle)),
                                ..Default::default()
                            }),
                    );
                    let mut rx_col = column![
                        text("Reactions").size(13).color(pal.text_muted),
                    ]
                    .spacing(8);
                    for (emoji, sender_name) in resolved_reaction_names {
                        rx_col = rx_col.push(
                            row![
                                emoji_sprites::render_emoji(&emoji, 20.0),
                                text(sender_name)
                                    .size(13)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(10),
                        );
                    }
                    sections = sections.push(rx_col);
                }
                col = col.push(sections);
            } else {
                col = col.push(
                    container(text("No message selected.").size(13).color(pal.text_muted))
                        .padding(18),
                );
            }
            scrollable(col).height(Length::Fill).into()
        }
    };

    container(
        column![header, body]
            .width(Length::Fixed(340.0))
            .height(Length::Fill),
    )
    .width(Length::Fixed(width))
    .height(Length::Fill)
    .clip(true)
    .style(move |_| panel_style(pal.bg_list, pal.border_subtle))
    .into()
}

/// Full-bleed WhatsApp Web drawer surface band (no 1px card border; separated by 8px deep gutter).
fn drawer_band<'a>(
    pal: Palette,
    title: &'a str,
    content: impl Into<Element<'a, UiMsg>>,
) -> Element<'a, UiMsg> {
    let mut col = column![].spacing(8);
    if !title.is_empty() {
        col = col.push(text(title).size(12).color(pal.accent));
    }
    col = col.push(content.into());
    container(col)
        .width(Length::Fill)
        .padding([14, 16])
        .style(move |_| band_box(pal.bg_list))
        .into()
}

fn band_box(bg: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        ..Default::default()
    }
}

fn quick_pill<'a>(
    pal: Palette,
    svg_bytes: &'static [u8],
    label: &'a str,
    msg: UiMsg,
) -> Element<'a, UiMsg> {
    button(
        column![
            icons::icon(svg_bytes, 16.0, pal.accent),
            text(label).size(11).color(pal.text_muted),
        ]
        .align_x(Alignment::Center)
        .spacing(4),
    )
    .padding([8, 16])
    .style(move |_t, s| button::Style {
        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        })),
        text_color: pal.text_primary,
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .on_press(msg)
    .into()
}

fn mute_choice_pill<'a>(
    pal: Palette,
    label: &'a str,
    jid: crate::types::Jid,
    dur: MuteDuration,
) -> Element<'a, UiMsg> {
    button(text(label).size(11).color(pal.text_primary))
        .padding([4, 8])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::SetChatMuteDuration(jid, dur))
        .into()
}

fn action_row<'a>(
    pal: Palette,
    svg_bytes: &'static [u8],
    label: &'a str,
    fg: Color,
    msg: UiMsg,
) -> Element<'a, UiMsg> {
    button(
        row![
            icons::icon(svg_bytes, 16.0, fg),
            text(label).size(13).color(fg),
        ]
        .align_y(Alignment::Center)
        .spacing(10),
    )
    .width(Length::Fill)
    .padding([7, 8])
    .style(move |_t, s| ghost_btn(pal, s))
    .on_press(msg)
    .into()
}

fn tab_pill<'a>(
    pal: Palette,
    label: &'a str,
    tab: MediaGalleryTab,
    active: MediaGalleryTab,
) -> Element<'a, UiMsg> {
    let is_active = tab == active;
    button(
        text(label)
            .size(12)
            .color(if is_active { pal.accent } else { pal.text_muted }),
    )
    .padding([6, 14])
    .style(move |_t, s| button::Style {
        background: Some(Background::Color(if is_active {
            pal.accent_dim
        } else if matches!(s, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        })),
        text_color: if is_active { pal.accent } else { pal.text_muted },
        border: Border {
            color: if is_active { pal.accent } else { pal.border_subtle },
            width: 1.0,
            radius: 14.0.into(),
        },
        ..Default::default()
    })
    .on_press(UiMsg::SelectMediaGalleryTab(tab))
    .into()
}

fn panel_style(bg: Color, border_color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn card_box(bg: Color, border_color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn ghost_btn(pal: Palette, status: button::Status) -> button::Style {
    let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        pal.bg_hover
    } else {
        Color::TRANSPARENT
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.text_primary,
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn disappearing_pill<'a>(
    pal: Palette,
    label: &'a str,
    active: bool,
    jid: crate::types::Jid,
    secs: u32,
) -> Element<'a, UiMsg> {
    button(text(label).size(11).color(if active { pal.on_accent } else { pal.text_primary }))
        .padding([4, 8])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if active {
                pal.accent
            } else if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: if active { pal.on_accent } else { pal.text_primary },
            border: Border {
                color: if active { pal.accent } else { pal.border_subtle },
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::SetChatDisappearingTimer(jid, secs))
        .into()
}

fn chat_theme_pill<'a>(
    pal: Palette,
    th: ChatColorTheme,
    active: bool,
    jid: crate::types::Jid,
) -> Element<'a, UiMsg> {
    button(text(th.label()).size(10).color(if active { pal.on_accent } else { pal.text_primary }))
        .padding([4, 8])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if active {
                pal.accent
            } else if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: if active { pal.on_accent } else { pal.text_primary },
            border: Border {
                color: if active { pal.accent } else { pal.border_subtle },
                width: 1.0,
                radius: 9.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::SetChatColorTheme(jid, th))
        .into()
}

fn input_style(pal: Palette, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused);
    text_input::Style {
        background: Background::Color(pal.bg_chrome),
        border: Border {
            color: if focused { pal.accent } else { pal.border_subtle },
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text_primary,
        selection: pal.accent_dim,
    }
}
