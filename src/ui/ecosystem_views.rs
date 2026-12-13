use crate::emoji_sprites;
use crate::formatting;
use crate::store::sqlite::ChatRow;
use crate::types::{
    AccountKind, BusinessLabel, CallLogEntry, CatalogCollection, CatalogProduct, ChannelItem,
    ChannelPost, CommunityItem, CommunitySubgroupItem, DirectoryChannelItem, Jid, OrderSummary,
    MediaKind, QuickReply, StatusAudience, StatusFont, StatusUpdateItem,
};
use crate::ui::app::UiMsg;
use crate::ui::canvas_fx;
use crate::ui::icons;
use crate::ui::message_view;
use crate::ui::palette::{label_color, Palette};
use iced::widget::{
    button, canvas, column, container, horizontal_space, image, row, scrollable, stack, text,
    text_input,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub struct BusinessSuiteExtras<'a> {
    pub away_enabled: bool,
    pub away_text: &'a str,
    pub greeting_enabled: bool,
    pub greeting_text: &'a str,
    pub schedule_days: [bool; 7],
    pub schedule_open_draft: &'a str,
    pub schedule_close_draft: &'a str,
    pub schedule_24h: bool,
    pub schedule_note_draft: &'a str,
    pub prod_name_draft: &'a str,
    pub prod_price_draft: &'a str,
    pub prod_currency_draft: &'a str,
    pub prod_desc_draft: &'a str,
    pub prod_url_draft: &'a str,
}

pub fn view_calls_sidebar<'a>(
    pal: Palette,
    calls: &'a [CallLogEntry],
    resolved_names: &HashMap<String, String>,
    avatars: &'a HashMap<String, image::Handle>,
    favorite_chats: &[(String, String)],
    calls_search: &'a str,
    selected_call_id: Option<&'a str>,
    missed_only: bool,
) -> Element<'a, UiMsg> {
    let q_lower = calls_search.trim().to_lowercase();
    let filter_row = row![
        pill_toggle(pal, "All", !missed_only, UiMsg::SetCallsMissedFilter(false)),
        pill_toggle(pal, "Missed", missed_only, UiMsg::SetCallsMissedFilter(true)),
        horizontal_space(),
        button(
            container(icons::icon(icons::PHONE_PLUS, 16.0, pal.on_accent))
                .center_x(Length::Fixed(30.0))
                .center_y(Length::Fixed(30.0)),
        )
        .padding(0)
        .style(move |_t, _s| button::Style {
            background: Some(Background::Color(pal.accent)),
            border: Border { radius: 15.0.into(), ..Default::default() },
            ..Default::default()
        })
        .on_press(UiMsg::ClearSelectedCall),
    ]
    .align_y(Alignment::Center)
    .spacing(6);

    let search_bar = container(
        row![
            icons::icon(icons::SEARCH, 14.0, pal.text_muted),
            text_input("Search name, number or @username", calls_search)
                .on_input(UiMsg::CallsSearchChanged)
                .padding(7)
                .size(13)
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
        .spacing(6)
        .padding([0, 10]),
    )
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_chrome)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 20.0.into(),
        },
        ..Default::default()
    });

    let mut list = column![].spacing(4).padding([4, 10]);

    // Favourites section (matches web.whatsapp.com Calls sidebar)
    list = list.push(
        container(text("Favourites").size(12).color(pal.text_muted)).padding([8, 4]),
    );
    list = list.push(
        button(
            row![
                container(icons::icon(icons::USER_PLUS, 17.0, pal.on_accent))
                    .center_x(Length::Fixed(38.0))
                    .center_y(Length::Fixed(38.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent)),
                        border: Border { radius: 19.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                text("Add favourite").size(14).color(pal.text_primary),
            ]
            .align_y(Alignment::Center)
            .spacing(12),
        )
        .width(Length::Fill)
        .padding([7, 8])
        .style(move |_t, s| list_row_btn(pal, false, s))
        .on_press(UiMsg::SelectTab(crate::ui::app::SidebarTab::Chats)),
    );
    for (fav_jid, fav_name) in favorite_chats.iter().take(4) {
        let av = call_avatar_circle(pal, avatars, fav_jid, fav_name, 38.0);
        let is_g = fav_jid.ends_with("@g.us");
        list = list.push(
            button(
                row![
                    av,
                    text(fav_name.clone()).size(14).shaping(text::Shaping::Advanced).color(pal.text_primary).width(Length::Fill),
                    icons::icon(icons::CALLS, 15.0, pal.accent),
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .width(Length::Fill)
            .padding([7, 8])
            .style(move |_t, s| list_row_btn(pal, false, s))
            .on_press(UiMsg::StartVoiceCall(fav_jid.clone(), fav_name.clone(), is_g)),
        );
    }

    list = list.push(
        container(text("Recent").size(12).color(pal.text_muted)).padding([12, 4]),
    );

    // Group consecutive/same-peer calls into a single recent row like WhatsApp Web (`Missed (2)`).
    let filtered: Vec<&CallLogEntry> = calls
        .iter()
        .filter(|c| !missed_only || c.missed)
        .filter(|c| {
            if q_lower.is_empty() {
                return true;
            }
            let resolved = resolved_names
                .get(&c.peer_jid)
                .map(String::as_str)
                .unwrap_or(&c.peer_name);
            resolved.to_lowercase().contains(&q_lower)
                || c.peer_jid.to_lowercase().contains(&q_lower)
        })
        .collect();

    struct CallGroup<'b> {
        latest: &'b CallLogEntry,
        display_name: String,
        count: usize,
        missed_count: usize,
    }
    let mut groups: Vec<CallGroup<'_>> = Vec::new();
    for c in filtered {
        let disp = resolved_names
            .get(&c.peer_jid)
            .cloned()
            .unwrap_or_else(|| {
                if c.peer_name.contains('@') || c.peer_name.chars().all(|ch| ch.is_ascii_digit()) {
                    formatting::format_jid_human(&c.peer_jid)
                } else {
                    c.peer_name.clone()
                }
            });
        if let Some(existing) = groups.iter_mut().find(|g| g.display_name == disp) {
            existing.count += 1;
            if c.missed {
                existing.missed_count += 1;
            }
        } else {
            groups.push(CallGroup {
                latest: c,
                display_name: disp,
                count: 1,
                missed_count: usize::from(c.missed),
            });
        }
    }

    if groups.is_empty() {
        list = list.push(
            container(
                column![
                    text(if missed_only {
                        "No missed calls"
                    } else {
                        "No synced call history yet"
                    })
                    .size(14)
                    .color(pal.text_primary),
                    text("Incoming, outgoing, and missed WhatsApp calls synced from your phone appear here.")
                        .size(12)
                        .color(pal.text_muted),
                ]
                .spacing(6),
            )
            .padding(16),
        );
    } else {
        for g in groups {
            let c = g.latest;
            let active = selected_call_id == Some(c.call_id.as_str());
            let is_missed = c.missed;
            let status_label = if is_missed {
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
            } else {
                if g.count > 1 {
                    format!("Incoming ({})", g.count)
                } else {
                    "Incoming".to_string()
                }
            };
            let status_icon = if is_missed {
                icons::CALL_MISSED
            } else if c.from_me {
                icons::CALL_OUTGOING
            } else {
                icons::CALL_INCOMING
            };
            let status_color = if is_missed { pal.danger } else { pal.text_muted };
            let cid = c.call_id.clone();
            let av = call_avatar_circle(pal, avatars, &c.peer_jid, &g.display_name, 40.0);
            list = list.push(
                button(
                    row![
                        av,
                        column![
                            row![
                                text(g.display_name)
                                    .size(14)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_primary)
                                    .width(Length::Fill),
                                text(formatting::format_chat_list_time(c.ts))
                                    .size(11)
                                    .color(pal.text_muted),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                            row![
                                icons::icon(status_icon, 13.0, status_color),
                                text(status_label)
                                    .size(12)
                                    .color(status_color),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(5),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding([9, 10])
                .style(move |_t, s| list_row_btn(pal, active, s))
                .on_press(UiMsg::SelectCall(cid)),
            );
        }
    }

    sidebar_shell(
        pal,
        "Calls",
        column![search_bar, filter_row].spacing(8),
        scrollable(list).height(Length::Fill),
    )
}

fn call_avatar_circle<'a>(
    pal: Palette,
    avatars: &'a HashMap<String, image::Handle>,
    peer_jid: &str,
    display_name: &str,
    size: f32,
) -> Element<'a, UiMsg> {
    let user = formatting::strip_jid_user(peer_jid);
    let handle = avatars.get(peer_jid).or_else(|| avatars.get(user));
    if let Some(h) = handle {
        return image(h.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Contain)
            .into();
    }
    let initial = display_name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('#')
        .to_ascii_uppercase()
        .to_string();
    container(text(initial).size((size * 0.40).round()).color(pal.accent))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.accent_dim)),
            border: Border {
                radius: (size * 0.5).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_calls_detail<'a>(
    pal: Palette,
    calls: &'a [CallLogEntry],
    resolved_names: &HashMap<String, String>,
    avatars: &'a HashMap<String, image::Handle>,
    selected_call_id: Option<&'a str>,
    chats: &'a [ChatRow],
    created_call_link: Option<&'a str>,
    call_link_input: &'a str,
) -> Element<'a, UiMsg> {
    if let Some(c) = selected_call_id.and_then(|id| calls.iter().find(|x| x.call_id == id)) {
        let jid = Jid::new(c.peer_jid.clone());
        let call_name = resolved_names
            .get(&c.peer_jid)
            .cloned()
            .unwrap_or_else(|| {
                if c.peer_name.contains('@') || c.peer_name.chars().all(|ch| ch.is_ascii_digit()) {
                    formatting::format_jid_human(&c.peer_jid)
                } else {
                    c.peer_name.clone()
                }
            });
        let is_grp = c.peer_jid.ends_with("@g.us");
        let av = call_avatar_circle(pal, avatars, &c.peer_jid, &call_name, 44.0);

        // Collect all calls with this same contact (matched by resolved name or peer JID)
        let peer_calls: Vec<&CallLogEntry> = calls
            .iter()
            .filter(|x| {
                let x_name = resolved_names
                    .get(&x.peer_jid)
                    .map(String::as_str)
                    .unwrap_or(&x.peer_name);
                x.peer_jid == c.peer_jid || x_name == call_name
            })
            .collect();

        let mut rows_col = column![].spacing(10);
        let mut last_day = String::new();
        for entry in peer_calls {
            let day = formatting::format_date_divider(entry.ts);
            if day != last_day {
                rows_col = rows_col.push(
                    container(text(day.clone()).size(12).color(pal.text_muted)).padding([6, 0]),
                );
                last_day = day;
            }
            let icon_svg = if entry.missed {
                icons::CALL_MISSED
            } else if entry.from_me {
                icons::CALL_OUTGOING
            } else {
                icons::CALL_INCOMING
            };
            let icon_color = if entry.missed { pal.danger } else { pal.text_muted };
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
                format!("{}m {:02}s", entry.duration_secs / 60, entry.duration_secs % 60)
            } else if entry.from_me {
                "No answer".to_string()
            } else {
                "Answered".to_string()
            };
            rows_col = rows_col.push(
                row![
                    icons::icon(icon_svg, 15.0, icon_color),
                    text(label).size(13).color(pal.text_primary).width(Length::Fill),
                    text(right_status).size(12).color(pal.text_muted),
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            );
        }

        // Official web.whatsapp.com `Call info` layout: clean header + single rounded card
        let top_header = container(
            row![
                text("Call info").size(16).color(pal.text_primary).width(Length::Fill),
                button(icons::icon(icons::CLOSE, 18.0, pal.text_muted))
                    .padding(6)
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::ClearSelectedCall),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([14, 24])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_list)),
            border: Border { color: pal.border_subtle, width: 1.0, radius: 0.0.into() },
            ..Default::default()
        });

        let info_card = container(
            column![
                row![
                    av,
                    text(call_name.clone())
                        .size(16)
                        .font(iced::Font {
                            weight: iced::font::Weight::Medium,
                            ..iced::Font::DEFAULT
                        })
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_primary)
                        .width(Length::Fill),
                    button(icons::icon(icons::CHATS, 18.0, pal.text_primary))
                        .padding(8)
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::SelectChat(jid)),
                    button(icons::icon(icons::VIDEO, 18.0, pal.text_primary))
                        .padding(8)
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::CreateCallLink(true)),
                    button(icons::icon(icons::CALLS, 18.0, pal.text_primary))
                        .padding(8)
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::StartVoiceCall(c.peer_jid.clone(), call_name, is_grp)),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.border_subtle)),
                        ..Default::default()
                    }),
                rows_col,
            ]
            .spacing(14),
        )
        .width(Length::Fill)
        .padding(18)
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_list)),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 14.0.into(),
            },
            ..Default::default()
        });

        return container(
            column![
                top_header,
                scrollable(container(info_card).padding(22)).height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_app)),
            ..Default::default()
        })
        .into();
    }

    // Rich Calls Hub so the pane is never empty: Create/Join Call Links + Quick Dial contacts
    let mut link_col = column![
        text("Generate a reusable end-to-end encrypted WhatsApp Call Link or join an existing room.")
            .size(12)
            .color(pal.text_muted),
        row![
            button(
                row![
                    icons::icon(icons::LINK_CHAIN, 14.0, pal.on_accent),
                    text("Create Voice Link").size(12).color(pal.on_accent),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .padding([8, 14])
            .style(move |_t, s| primary_btn(pal, s))
            .on_press(UiMsg::CreateCallLink(false)),
            button(
                row![
                    icons::icon(icons::VIDEO, 14.0, pal.text_primary),
                    text("Create Video Link").size(12).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .padding([8, 14])
            .style(move |_t, s| subtle_btn(pal, s))
            .on_press(UiMsg::CreateCallLink(true)),
        ]
        .spacing(8),
        row![
            text_input("Paste call.whatsapp.com/... link or token to join", call_link_input)
                .on_input(UiMsg::CallLinkInputChanged)
                .on_submit(UiMsg::JoinCallLink(false))
                .padding(8)
                .width(Length::Fill)
                .style(move |_t, s| input_style(pal, s)),
            button(text("Preview").size(12).color(pal.text_primary))
                .padding([8, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::PreviewCallLink(false)),
            button(text("Join Voice").size(12).color(pal.on_accent))
                .padding([8, 14])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::JoinCallLink(false)),
        ]
        .spacing(8),
    ]
    .spacing(10);

    if let Some(url) = created_call_link {
        let copy_u = url.to_string();
        link_col = link_col.push(
            container(
                row![
                    text(url).size(12).color(pal.accent).width(Length::Fill),
                    button(text("Copy link").size(11).color(pal.on_accent))
                        .padding([5, 10])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::CopyText(copy_u)),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            )
            .padding([8, 10])
            .style(move |_| inner_surface(pal)),
        );
    }

    let mut dial_col = column![].spacing(6);
    for ch in chats.iter().filter(|c| !c.archived).take(8) {
        let is_g = ch.jid.as_str().ends_with("@g.us");
        let jid_s = ch.jid.as_str().to_string();
        let title = if ch.name.contains('@') {
            formatting::format_jid_human(&jid_s)
        } else {
            ch.name.clone()
        };
        dial_col = dial_col.push(
            container(
                row![
                    icons::icon(if is_g { icons::COMMUNITIES } else { icons::CONTACT }, 16.0, pal.accent),
                    text(title.clone()).size(13).color(pal.text_primary).width(Length::Fill),
                    button(
                        row![
                            icons::icon(icons::CALLS, 13.0, pal.on_accent),
                            text("Call").size(11).color(pal.on_accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(5),
                    )
                    .padding([5, 11])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::StartVoiceCall(jid_s, title, is_g)),
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .padding([8, 10])
            .style(move |_| inner_surface(pal)),
        );
    }

    pane_shell(
        pal,
        icons::CALLS,
        "WhatsApp Calls",
        "Pure-Rust MLOW E2EE voice calling, call links, and quick dial",
        column![
            card(pal, "Call Links (Audio & Video)", link_col),
            card(pal, "Quick Dial Recent Contacts", dial_col),
        ]
        .spacing(14),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn view_status_sidebar<'a>(
    pal: Palette,
    updates: &'a [StatusUpdateItem],
    selected_status_id: Option<&'a str>,
    avatars: &'a HashMap<String, image::Handle>,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    resolved_names: &HashMap<String, String>,
    viewed_ids: &'a HashSet<String>,
    own_avatar: Option<image::Handle>,
) -> Element<'a, UiMsg> {
    let my_av_inner: Element<'a, UiMsg> = if let Some(h) = own_avatar {
        image(h)
            .content_fit(ContentFit::Contain)
            .width(Length::Fixed(42.0))
            .height(Length::Fixed(42.0))
            .into()
    } else {
        container(icons::icon(icons::STATUS, 18.0, pal.accent))
            .center_x(Length::Fixed(42.0))
            .center_y(Length::Fixed(42.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.accent_dim)),
                border: Border { radius: 21.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    };
    let my_av_with_badge = stack![
        my_av_inner,
        container(
            container(text("+").size(12).color(pal.on_accent))
                .center_x(Length::Fixed(18.0))
                .center_y(Length::Fixed(18.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.accent)),
                    border: Border {
                        color: pal.bg_list,
                        width: 2.0,
                        radius: 9.0.into(),
                    },
                    ..Default::default()
                }),
        )
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(44.0))
        .align_x(Alignment::End)
        .align_y(Alignment::End),
    ]
    .width(Length::Fixed(44.0))
    .height(Length::Fixed(44.0));

    let composer_btn = button(
        row![
            my_av_with_badge,
            column![
                text("My status").size(14).color(pal.text_primary),
                text("Click to add status update").size(12).color(pal.text_muted),
            ]
            .spacing(2),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(move |_t, s| list_row_btn(pal, selected_status_id.is_none(), s))
    .on_press(UiMsg::SelectStatusItem(None));

    let mut list = column![composer_btn].spacing(4).padding([4, 10]);

    if updates.is_empty() {
        list = list.push(
            container(
                text("No contact status updates received yet during this session.")
                    .size(12)
                    .color(pal.text_muted),
            )
            .padding([12, 12]),
        );
    } else {
        // Group statuses by contact (1 row per sender with N segmented ring arcs, matching WhatsApp Web).
        let mut grouped_order: Vec<String> = Vec::new();
        let mut grouped: HashMap<String, Vec<&'a StatusUpdateItem>> = HashMap::new();
        for st in updates {
            let key = formatting::strip_jid_user(&st.sender_jid).to_string();
            if !grouped.contains_key(&key) {
                grouped_order.push(key.clone());
            }
            grouped.entry(key).or_default().push(st);
        }
        let mut recent_groups: Vec<Vec<&'a StatusUpdateItem>> = Vec::new();
        let mut viewed_groups: Vec<Vec<&'a StatusUpdateItem>> = Vec::new();
        for key in grouped_order {
            if let Some(items) = grouped.remove(&key) {
                let has_unseen = items.iter().any(|st| !viewed_ids.contains(&st.id));
                if has_unseen {
                    recent_groups.push(items);
                } else {
                    viewed_groups.push(items);
                }
            }
        }

        let render_status_group = |items: &[&'a StatusUpdateItem]| -> Element<'a, UiMsg> {
            let latest = items[0];
            let target_st = items
                .iter()
                .copied()
                .find(|st| !viewed_ids.contains(&st.id))
                .unwrap_or(latest);
            let active = selected_status_id
                .is_some_and(|sel| items.iter().any(|st| st.id == sel));
            let sid = target_st.id.clone();
            let seg_total = items.len();
            let seg_unseen = items.iter().filter(|st| !viewed_ids.contains(&st.id)).count();
            let st = latest;
            let display_name = resolved_names
                .get(&st.sender_jid)
                .cloned()
                .unwrap_or_else(|| {
                    if st.sender_name.contains('@') {
                        formatting::format_jid_human(&st.sender_jid)
                    } else {
                        st.sender_name.clone()
                    }
                });
            let thumb_handle = st
                .media
                .as_ref()
                .and_then(|m| m.preview_path())
                .and_then(|p| media_handles.get(p))
                .cloned()
                .or_else(|| avatars.get(&st.sender_jid).cloned())
                .or_else(|| avatars.get(formatting::strip_jid_user(&st.sender_jid)).cloned());
            let inner_circle: Element<'a, UiMsg> = if let Some(h) = thumb_handle {
                container(
                    image(h)
                        .content_fit(ContentFit::Cover)
                        .width(Length::Fixed(36.0))
                        .height(Length::Fixed(36.0)),
                )
                .width(Length::Fixed(36.0))
                .height(Length::Fixed(36.0))
                .clip(true)
                .style(|_| container::Style {
                    border: Border { radius: 18.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            } else {
                let init = display_name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('S')
                    .to_ascii_uppercase()
                    .to_string();
                container(text(init).size(14).color(pal.accent))
                    .center_x(Length::Fixed(36.0))
                    .center_y(Length::Fixed(36.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent_dim)),
                        border: Border { radius: 18.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            button(
                row![
                    stack![
                        canvas_fx::status_ring_arcs(
                            seg_total,
                            seg_unseen,
                            pal.accent,
                            pal.text_muted,
                            46.0,
                        ),
                        container(inner_circle)
                            .center_x(Length::Fixed(46.0))
                            .center_y(Length::Fixed(46.0)),
                    ]
                    .width(Length::Fixed(46.0))
                    .height(Length::Fixed(46.0)),
                    column![
                        text(display_name)
                            .size(14)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                        text(formatting::format_chat_list_time(st.ts))
                            .size(12)
                            .color(pal.text_muted),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(move |_t, s| list_row_btn(pal, active, s))
            .on_press(UiMsg::SelectStatusItem(Some(sid)))
            .into()
        };

        if !recent_groups.is_empty() {
            list = list.push(
                container(text("Recent").size(12).color(pal.text_muted)).padding([10, 12]),
            );
            for grp in &recent_groups {
                list = list.push(render_status_group(grp));
            }
        }
        if !viewed_groups.is_empty() {
            list = list.push(
                container(text("Viewed").size(12).color(pal.text_muted)).padding([14, 12]),
            );
            for grp in &viewed_groups {
                list = list.push(render_status_group(grp));
            }
        }
    }

    sidebar_shell_with_action(
        pal,
        "Status",
        row![
            button(icons::icon(icons::PLUS_CIRCLE, 19.0, pal.text_primary))
                .padding(6)
                .style(move |_t, s| list_row_btn(pal, false, s))
                .on_press(UiMsg::SelectStatusItem(None)),
        ]
        .spacing(4),
        row![],
        scrollable(list).height(Length::Fill),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn view_status_detail<'a>(
    pal: Palette,
    updates: &'a [StatusUpdateItem],
    selected_status_id: Option<&'a str>,
    resolved_sender_name: String,
    is_own_status: bool,
    draft: &'a str,
    status_reply_draft: &'a str,
    selected_bg_argb: u32,
    selected_audience: StatusAudience,
    selected_font: StatusFont,
    pending_media: Option<&'a (PathBuf, bool, Option<image::Handle>)>,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    status_video_frame: Option<&'a image::Handle>,
    status_video_playing: bool,
    status_video_muted: bool,
    status_viewers: Vec<(String, i64)>,
) -> Element<'a, UiMsg> {
    if let Some((_idx, st)) = selected_status_id
        .and_then(|id| updates.iter().enumerate().find(|(_, u)| u.id == id))
    {
        let display_sender = if !resolved_sender_name.trim().is_empty() {
            resolved_sender_name
        } else if st.sender_name.contains('@') {
            formatting::format_jid_human(&st.sender_jid)
        } else {
            st.sender_name.clone()
        };
        // Show progress segments for this contact's statuses only.
        let sender_user = formatting::strip_jid_user(&st.sender_jid);
        let sender_items: Vec<&StatusUpdateItem> = updates
            .iter()
            .filter(|u| formatting::strip_jid_user(&u.sender_jid) == sender_user)
            .collect();
        let sender_idx = sender_items
            .iter()
            .position(|u| u.id == st.id)
            .unwrap_or(0);
        let mut progress_bars = row![].spacing(4).width(Length::Fill);
        for i in 0..sender_items.len().max(1).min(12) {
            let bar_color = if i <= sender_idx { pal.accent } else { pal.border_subtle };
            progress_bars = progress_bars.push(
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(3.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(bar_color)),
                        border: Border {
                            radius: 2.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            );
        }
        let mut top_actions = row![
            column![
                text(display_sender)
                    .size(18)
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary),
                text(format!(
                    "{} at {}",
                    formatting::format_date_divider(st.ts),
                    formatting::format_local_time(st.ts)
                ))
                .size(12)
                .color(pal.text_muted),
            ]
            .spacing(2),
            horizontal_space(),
            button(icons::icon(icons::CHEVRON_LEFT, 16.0, pal.text_primary))
                .padding([6, 8])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::StepStatus(-1)),
            button(icons::icon(icons::CHEVRON_RIGHT, 16.0, pal.text_primary))
                .padding([6, 8])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::StepStatus(1)),
            button(text("Story viewer").size(12).color(pal.on_accent))
                .padding([6, 12])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::OpenStoryViewer),
        ]
        .align_y(Alignment::Center)
        .spacing(6);
        if is_own_status {
            top_actions = top_actions.push(
                button(text("Delete").size(12).color(pal.danger))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::RevokeStatusItem(st.id.clone())),
            );
        } else {
            top_actions = top_actions.push(
                button(text("Mute user").size(12).color(pal.text_muted))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::MuteUserStatus(st.sender_jid.clone(), true)),
            );
        }
        top_actions = top_actions.push(
            button(text("Post my status").size(12).color(pal.accent))
                .padding([6, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::SelectStatusItem(None)),
        );
        let mut viewer = column![progress_bars, top_actions].spacing(16);

        if let Some(att) = &st.media {
            let is_video = att.kind == MediaKind::Video;
            let display_handle = if is_video {
                status_video_frame
                    .cloned()
                    .or_else(|| att.preview_path().and_then(|p| media_handles.get(p)).cloned())
            } else {
                att.preview_path().and_then(|p| media_handles.get(p)).cloned()
            };
            if let Some(h) = display_handle {
                viewer = viewer.push(
                    container(
                        image(h)
                            .content_fit(ContentFit::Contain)
                            .width(Length::Fill)
                            .height(Length::Fixed(420.0)),
                    )
                    .width(Length::Fill)
                    .style(move |_| inner_surface(pal)),
                );
            }
            if is_video && status_video_frame.is_some() {
                viewer = viewer.push(
                    row![
                        button(
                            text(if status_video_playing { "Pause" } else { "Play" })
                                .size(12)
                                .color(pal.on_accent),
                        )
                        .padding([6, 14])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::ToggleActiveVideoPlay),
                        button(
                            text(if status_video_muted { "Unmute" } else { "Mute" })
                                .size(12)
                                .color(pal.text_primary),
                        )
                        .padding([6, 12])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::ToggleVideoMute),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                );
            }
            if let Some(lp) = &att.local_path {
                let fname = att
                    .file_name
                    .clone()
                    .unwrap_or_else(|| format!("status_{}.bin", att.kind.as_str()));
                viewer = viewer.push(
                    row![
                        button(
                            row![
                                icons::icon(icons::EXTERNAL_OPEN, 14.0, pal.accent),
                                text("Open in OS").size(12).color(pal.accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .padding([7, 12])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::OpenMediaFile(lp.clone())),
                        button(
                            row![
                                icons::icon(icons::DOWNLOAD, 14.0, pal.on_accent),
                                text("Save status media").size(12).color(pal.on_accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .padding([7, 12])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::SaveMediaAs(lp.clone(), fname)),
                    ]
                    .spacing(8),
                );
            }
        }
        if !st.body.trim().is_empty() {
            viewer = viewer.push(
                container(
                    text(&st.body)
                        .size(18)
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_primary),
                )
                .width(Length::Fill)
                .padding(24)
                .style(move |_| inner_surface(pal)),
            );
        }
        if !is_own_status {
            viewer = viewer.push(
                row![
                    text_input("Reply to this status...", status_reply_draft)
                        .on_input(UiMsg::StatusReplyDraftChanged)
                        .on_submit(UiMsg::SendStatusReply)
                        .padding(9)
                        .style(move |_t, s| input_style(pal, s)),
                    button(text("Like").size(12).color(pal.accent))
                        .padding([9, 14])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::LikeStatus(st.id.clone(), st.sender_jid.clone())),
                    button(text("Reply").size(12).color(pal.on_accent))
                        .padding([9, 16])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::SendStatusReply),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            );
        }
        // Viewed-by list is strictly for YOUR OWN status updates (never shown on other people's statuses).
        if is_own_status && !status_viewers.is_empty() {
            let mut viewers_col = column![
                text(format!("Viewed by {}", status_viewers.len()))
                    .size(12)
                    .color(pal.accent),
            ]
            .spacing(4);
            for (viewer_name, ts) in status_viewers.iter().take(20) {
                viewers_col = viewers_col.push(
                    row![
                        text(viewer_name.clone())
                            .size(12)
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                        horizontal_space(),
                        text(formatting::format_chat_list_time(*ts))
                            .size(11)
                            .color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center),
                );
            }
            viewer = viewer.push(
                container(viewers_col)
                    .width(Length::Fill)
                    .padding(10)
                    .style(move |_| inner_surface(pal)),
            );
        }
        return pane_shell(pal, icons::STATUS, "Status update", "Contact status viewer", card(pal, "Viewing Status", viewer));
    }

    let swatches: [(u32, Color, &'static str); 5] = [
        (0xFF075E54, Color::from_rgb(0.027, 0.369, 0.329), "Emerald"),
        (0xFF1F2C34, Color::from_rgb(0.122, 0.173, 0.204), "Slate"),
        (0xFF4A154B, Color::from_rgb(0.290, 0.082, 0.294), "Plum"),
        (0xFF8C2D19, Color::from_rgb(0.549, 0.176, 0.098), "Terracotta"),
        (0xFF1A4B7C, Color::from_rgb(0.102, 0.294, 0.486), "Ocean"),
    ];
    let active_swatch_color = swatches
        .iter()
        .find(|(a, _, _)| *a == selected_bg_argb)
        .map(|(_, c, _)| *c)
        .unwrap_or(Color::from_rgb(0.027, 0.369, 0.329));

    let swatch_row = row(swatches.into_iter().map(|(argb, color, name)| {
        let active = argb == selected_bg_argb;
        button(text(name).size(11).color(Color::WHITE))
            .padding([5, 10])
            .style(move |_t, _s| button::Style {
                background: Some(Background::Color(color)),
                text_color: Color::WHITE,
                border: Border {
                    color: if active { pal.text_primary } else { Color::TRANSPARENT },
                    width: if active { 2.0 } else { 0.0 },
                    radius: 8.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::SelectStatusColor(argb))
            .into()
    }))
    .spacing(8);

    let preview_stage: Element<'a, UiMsg> = if let Some((path, is_video, maybe_handle)) = pending_media {
        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "status_media".to_string());
        let mut stage_col = column![
            row![
                icons::icon(if *is_video { icons::VIDEO } else { icons::PHOTO }, 18.0, pal.accent),
                text(format!(
                    "{}: {fname}",
                    if *is_video { "Video status staged" } else { "Photo status staged" }
                ))
                .size(14)
                .color(pal.text_primary),
                horizontal_space(),
                button(text("Remove").size(12).color(pal.danger))
                    .padding([4, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::ClearStatusMedia),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        ]
        .spacing(10);
        if let Some(h) = maybe_handle {
            stage_col = stage_col.push(
                container(
                    image(h.clone())
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fill)
                        .height(Length::Fixed(240.0)),
                )
                .width(Length::Fill)
                .style(move |_| inner_surface(pal)),
            );
        }
        stage_col.into()
    } else {
        container(
            text(if draft.trim().is_empty() {
                "Live status preview appears here..."
            } else {
                draft
            })
            .size(20)
            .shaping(text::Shaping::Advanced)
            .color(Color::WHITE),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fixed(180.0))
        .padding(24)
        .style(move |_| container::Style {
            background: Some(Background::Color(active_swatch_color)),
            border: Border {
                radius: 12.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    };

    let audience_row = row(StatusAudience::ALL.into_iter().map(|aud| {
        pill_toggle(
            pal,
            aud.label(),
            selected_audience == aud,
            UiMsg::SetStatusAudience(aud),
        )
    }))
    .spacing(6);

    let font_row = row(StatusFont::ALL.into_iter().map(|f| {
        pill_toggle(pal, f.label(), selected_font == f, UiMsg::SetStatusFont(f))
    }))
    .spacing(6);

    let composer = card(
        pal,
        "Post a Status update (Text, Photo, or Video)",
        column![
            preview_stage,
            row![
                text("Privacy:").size(12).color(pal.text_muted),
                audience_row,
                horizontal_space(),
                text("Font:").size(12).color(pal.text_muted),
                font_row,
            ]
            .align_y(Alignment::Center)
            .spacing(8),
            text_input(
                if pending_media.is_some() {
                    "Add a caption for your photo/video status (optional)..."
                } else {
                    "Type a status update..."
                },
                draft,
            )
            .on_input(UiMsg::StatusDraftChanged)
            .on_submit(UiMsg::PublishStatus)
            .padding(10)
            .style(move |_t, s| input_style(pal, s)),
            row![
                button(
                    row![
                        icons::icon(icons::PHOTO, 14.0, pal.accent),
                        text("Upload Photo").size(12).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([7, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::PickStatusPhoto),
                button(
                    row![
                        icons::icon(icons::VIDEO, 14.0, pal.accent),
                        text("Upload Video").size(12).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([7, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::PickStatusVideo),
                button(
                    row![
                        icons::icon(icons::MIC, 14.0, pal.accent),
                        text("Voice").size(12).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([7, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::PickStatusAudio),
                horizontal_space(),
                button(text("Publish status").size(13).color(pal.on_accent))
                    .padding([8, 18])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::PublishStatus),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
            swatch_row,
        ]
        .spacing(12),
    );

    pane_shell(
        pal,
        icons::STATUS,
        "My Status",
        "Share encrypted text, photo, or video updates with your contacts",
        composer,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn view_channels_sidebar<'a>(
    pal: Palette,
    channels: &'a [ChannelItem],
    avatars: &'a HashMap<String, image::Handle>,
    selected_jid: Option<&'a str>,
    invite_draft: &'a str,
    new_channel_name: &'a str,
    directory_query: &'a str,
    directory_channels: &'a [DirectoryChannelItem],
    loading: bool,
    error: Option<&'a str>,
) -> Element<'a, UiMsg> {
    let top_bar = column![
        row![
            text_input("Paste channel invite link or code...", invite_draft)
                .on_input(UiMsg::ChannelInviteChanged)
                .on_submit(UiMsg::JoinChannel)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            button(text("Follow").size(12).color(pal.on_accent))
                .padding([8, 12])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::JoinChannel),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text_input("Create new channel name...", new_channel_name)
                .on_input(UiMsg::NewChannelNameChanged)
                .on_submit(UiMsg::CreateChannel)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            button(text("+ Create").size(12).color(pal.accent))
                .padding([8, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::CreateChannel),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text_input("Discover public channels...", directory_query)
                .on_input(UiMsg::ChannelDirectoryQueryChanged)
                .on_submit(UiMsg::BrowseChannelsDirectory)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            button(
                row![
                    icons::icon(icons::COMPASS, 13.0, pal.on_accent),
                    text("Explore").size(12).color(pal.on_accent),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            )
            .padding([8, 10])
            .style(move |_t, s| primary_btn(pal, s))
            .on_press(UiMsg::BrowseChannelsDirectory),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(6);

    let mut list = column![].spacing(4).padding([4, 10]);
    if !directory_channels.is_empty() {
        list = list.push(
            text(format!("Discover Channels ({})", directory_channels.len()))
                .size(11)
                .color(pal.accent),
        );
        for dc in directory_channels.iter().take(12) {
            let jid_follow = dc.jid.clone();
            list = list.push(
                container(
                    row![
                        column![
                            row![
                                text(&dc.name)
                                    .size(13)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_primary),
                                if dc.verified {
                                    Element::from(icons::icon(icons::VERIFIED, 13.0, pal.accent))
                                } else {
                                    Element::from(text("").size(1))
                                },
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                            text(format!(
                                "{} followers",
                                format_follower_count(dc.subscribers)
                            ))
                            .size(11)
                            .color(pal.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(text("Follow").size(11).color(pal.on_accent))
                            .padding([5, 10])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::FollowDirectoryChannel(jid_follow)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([7, 10])
                .style(move |_| inner_surface(pal)),
            );
        }
        list = list.push(text("Followed channels").size(11).color(pal.text_muted));
    }
    if loading && channels.is_empty() {
        list = list.push(
            container(text("Loading subscribed channels from WhatsApp...").size(12).color(pal.text_muted))
                .padding(14),
        );
    } else if let Some(err) = error {
        list = list.push(
            container(
                column![
                    text("Could not refresh channels").size(13).color(pal.danger),
                    text(err).size(11).color(pal.text_muted),
                    button(text("Retry").size(12).color(pal.on_accent))
                        .padding([6, 12])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::RefreshChannels),
                ]
                .spacing(8),
            )
            .padding(12)
            .style(move |_| inner_surface(pal)),
        );
    }

    if channels.is_empty() && !loading {
        list = list.push(
            container(
                column![
                    text("No followed channels yet").size(14).color(pal.text_primary),
                    text("Click Refresh or paste an invite link above to follow a channel.")
                        .size(12)
                        .color(pal.text_muted),
                ]
                .spacing(6),
            )
            .padding(14),
        );
    } else {
        for ch in channels {
            let active = selected_jid == Some(ch.jid.as_str());
            let jid_sel = ch.jid.clone();
            let mut title_row = row![
                text(&ch.name)
                    .size(14)
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary),
            ]
            .align_y(Alignment::Center)
            .spacing(5);
            if ch.verified {
                title_row = title_row.push(icons::icon(icons::VERIFIED, 14.0, pal.accent));
            }
            title_row = title_row.push(horizontal_space());
            if ch.muted {
                title_row = title_row.push(icons::icon(icons::MUTE, 12.0, pal.text_muted));
            }

            let sub = if ch.subscribers > 0 {
                format!("{} followers", format_follower_count(ch.subscribers))
            } else {
                "Click to open feed".to_string()
            };
            let ch_av_handle = avatars
                .get(&ch.jid)
                .or_else(|| avatars.get(formatting::strip_jid_user(&ch.jid)))
                .cloned();
            let ch_av: Element<'a, UiMsg> = if let Some(h) = ch_av_handle {
                container(
                    image(h)
                        .content_fit(ContentFit::Cover)
                        .width(Length::Fixed(44.0))
                        .height(Length::Fixed(44.0)),
                )
                .width(Length::Fixed(44.0))
                .height(Length::Fixed(44.0))
                .clip(true)
                .style(|_| container::Style {
                    border: Border { radius: 22.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            } else {
                let init = ch
                    .name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('C')
                    .to_ascii_uppercase()
                    .to_string();
                container(text(init).size(15).color(pal.accent))
                    .center_x(Length::Fixed(44.0))
                    .center_y(Length::Fixed(44.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent_dim)),
                        border: Border { radius: 22.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            list = list.push(
                button(
                    row![
                        ch_av,
                        column![
                            title_row,
                            text(sub).size(12).color(pal.text_muted),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([9, 10])
                .style(move |_t, s| list_row_btn(pal, active, s))
                .on_press(UiMsg::SelectChannel(jid_sel)),
            );
        }
    }

    sidebar_shell_with_action(
        pal,
        "Channels",
        button(text(if loading { "Loading..." } else { "Refresh" }).size(12).color(pal.text_primary))
            .padding([6, 10])
            .style(move |_t, s| subtle_btn(pal, s))
            .on_press(UiMsg::RefreshChannels),
        top_bar,
        scrollable(list).height(Length::Fill),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn view_channel_detail<'a>(
    pal: Palette,
    channel: Option<&'a ChannelItem>,
    avatars: &'a HashMap<String, image::Handle>,
    posts: &'a [ChannelPost],
    posts_loading: bool,
    posts_error: Option<&'a str>,
    show_channel_info: bool,
    expanded_react_post: Option<u64>,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    video_state: &message_view::VideoBubbleState<'a>,
    show_doodles: bool,
    doodle_cache: &'a canvas::Cache,
    channel_post_draft: &'a str,
    channel_edit_name: &'a str,
    channel_edit_desc: &'a str,
    channel_followers: &'a [String],
    channel_admin_summary: Option<&'a str>,
    channel_insights: Option<&'a str>,
    channel_admin_invite_draft: &'a str,
) -> Element<'a, UiMsg> {
    let Some(ch) = channel else {
        return empty_detail_stage(
            pal,
            icons::CHANNELS,
            "WhatsApp Channels",
            "Select a followed channel on the left to read its posts, react, or forward updates.",
            Some(("Refresh channels", UiMsg::RefreshChannels)),
        );
    };

    let j1 = ch.jid.clone();
    let j2 = ch.jid.clone();
    let j3 = ch.jid.clone();
    let muted = ch.muted;
    let followers_label = if ch.subscribers > 0 {
        format!("{} followers", format_follower_count(ch.subscribers))
    } else {
        "Public channel".to_string()
    };
    let ch_initial = ch
        .name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('C')
        .to_ascii_uppercase()
        .to_string();

    let header_avatar: Element<'a, UiMsg> = if let Some(h) = avatars.get(&ch.jid).cloned() {
        container(
            image(h)
                .content_fit(ContentFit::Cover)
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(40.0)),
        )
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .clip(true)
        .style(|_| container::Style {
            border: Border { radius: 20.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    } else {
        container(text(ch_initial.clone()).size(16).color(pal.accent))
            .center_x(Length::Fixed(40.0))
            .center_y(Length::Fixed(40.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.accent_dim)),
                border: Border { radius: 20.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    };

    let title_trigger = button(
        row![
            header_avatar,
            column![
                row![
                    text(&ch.name)
                        .size(16)
                        .font(iced::Font {
                            weight: iced::font::Weight::Medium,
                            ..iced::Font::DEFAULT
                        })
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_primary),
                    if ch.verified {
                        Element::from(icons::icon(icons::VERIFIED, 15.0, pal.accent))
                    } else {
                        Element::from(text(""))
                    },
                ]
                .align_y(Alignment::Center)
                .spacing(6),
                text(format!("{followers_label} · Click for channel info"))
                    .size(11)
                    .color(pal.text_muted),
            ]
            .spacing(2),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .padding([2, 6])
    .style(move |_t, s| list_row_btn(pal, false, s))
    .on_press(UiMsg::ToggleChannelInfo);

    let header = container(
        row![
            title_trigger,
            horizontal_space(),
            button(icons::icon(
                icons::INFO,
                17.0,
                if show_channel_info { pal.accent } else { pal.text_muted },
            ))
            .padding(8)
            .style(move |_t, s| list_row_btn(pal, show_channel_info, s))
            .on_press(UiMsg::ToggleChannelInfo),
            button(text("Reload feed").size(12).color(pal.text_primary))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::SelectChannel(j3)),
            button(text(if muted { "Unmute" } else { "Mute" }).size(12).color(pal.text_primary))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::ToggleMuteChannel(j1.clone(), !muted)),
            button(text("Sync add-ons").size(11).color(pal.accent))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchChannelMyAddOns(j1.clone())),
            button(text("Admin mute").size(11).color(pal.text_muted))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::ToggleChannelAdminMute(j1.clone(), !muted)),
            button(text("Unfollow").size(12).color(pal.danger))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::LeaveChannel(j2.clone())),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([10, 18])
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_chrome)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });

    let mut feed = column![].spacing(12);

    if posts_loading {
        feed = feed.push(
            container(text("Loading channel posts...").size(13).color(pal.text_muted))
                .padding(16)
                .style(move |_| surface_card(pal)),
        );
    } else if let Some(err) = posts_error {
        feed = feed.push(
            container(
                column![
                    text("Could not load channel posts").size(13).color(pal.danger),
                    text(err).size(12).color(pal.text_muted),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding(14)
            .style(move |_| surface_card(pal)),
        );
    } else if posts.is_empty() {
        feed = feed.push(
            container(
                text("No recent posts returned for this channel.")
                    .size(13)
                    .color(pal.text_muted),
            )
            .width(Length::Fill)
            .padding(16)
            .style(move |_| surface_card(pal)),
        );
    } else {
        let mut last_day: Option<(i16, i8, i8)> = None;
        for post in posts {
            let cur_day = formatting::local_day_key(post.ts);
            if cur_day != last_day && cur_day.is_some() {
                last_day = cur_day;
                let div = formatting::format_date_divider(post.ts);
                if !div.is_empty() {
                    feed = feed.push(message_view::render_date_divider(pal, div));
                }
            }

            let mut pcol = column![].spacing(8);
            let post_vid_id = format!("ch_{}_{}", ch.jid, post.server_id);
            let is_active_ch_vid = video_state.active_msg_id == Some(post_vid_id.as_str());
            let best_handle = if is_active_ch_vid {
                video_state.frame.cloned()
            } else {
                None
            }
            .or_else(|| {
                post.local_path
                    .as_ref()
                    .filter(|_| post.media_kind != Some(MediaKind::Video))
                    .and_then(|p| media_handles.get(p))
                    .cloned()
            })
            .or_else(|| {
                post.thumb_path
                    .as_ref()
                    .and_then(|p| media_handles.get(p))
                    .cloned()
            });

            if post.media_kind == Some(MediaKind::Video) {
                let vid_frame: Element<'a, UiMsg> = if let Some(h) = best_handle {
                    image(h)
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fill)
                        .height(Length::Fixed(240.0))
                        .into()
                } else {
                    container(icons::icon(icons::VIDEO, 34.0, pal.text_muted))
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(240.0))
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgb(0.08, 0.09, 0.10))),
                            ..Default::default()
                        })
                        .into()
                };
                let click_msg = if let Some(lp) = &post.local_path {
                    UiMsg::TogglePlayVideo(crate::types::MessageId::new(post_vid_id), lp.clone())
                } else {
                    UiMsg::DownloadChannelMedia(ch.jid.clone(), post.server_id, MediaKind::Video)
                };
                let overlay_badge: Element<'a, UiMsg> = if is_active_ch_vid && video_state.playing {
                    Element::from(text("").size(1))
                } else {
                    let icon_b = if post.local_path.is_some() { icons::PLAY } else { icons::DOWNLOAD };
                    let lbl = if post.local_path.is_some() { "Play video" } else { "Download & Play" };
                    container(
                        row![
                            icons::icon(icon_b, 16.0, Color::WHITE),
                            text(lbl).size(12).color(Color::WHITE),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([8, 16])
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.62))),
                        border: Border {
                            color: Color::from_rgba(1.0, 1.0, 1.0, 0.24),
                            width: 1.0,
                            radius: 20.0.into(),
                        },
                        ..Default::default()
                    })
                    .into()
                };
                pcol = pcol.push(
                    container(
                        button(
                            stack![
                                vid_frame,
                                container(overlay_badge)
                                    .center_x(Length::Fill)
                                    .center_y(Length::Fixed(240.0)),
                            ]
                            .width(Length::Fill)
                            .height(Length::Fixed(240.0)),
                        )
                        .width(Length::Fill)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(click_msg),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(240.0))
                    .style(|_| container::Style {
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
                if let Some(lp) = &post.local_path {
                    pcol = pcol.push(
                        row![
                            if is_active_ch_vid {
                                Element::from(
                                    button(text(if video_state.muted { "Muted" } else { "Audio" }).size(11).color(pal.text_primary))
                                        .padding([4, 9])
                                        .style(move |_t, s| subtle_btn(pal, s))
                                        .on_press(UiMsg::ToggleVideoMute),
                                )
                            } else {
                                Element::from(text("").size(1))
                            },
                            horizontal_space(),
                            button(text("Open external").size(11).color(pal.text_muted))
                                .padding([4, 9])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::OpenMediaFile(lp.clone())),
                            button(text("Save").size(11).color(pal.accent))
                                .padding([4, 9])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::SaveMediaAs(lp.clone(), format!("Channel_{}.mp4", post.server_id))),
                        ]
                        .spacing(6),
                    );
                }
            } else if let Some(h) = best_handle {
                let open_msg = if let Some(lp) = &post.local_path {
                    UiMsg::OpenLightbox(
                        lp.clone(),
                        format!("{}_{}.jpg", ch.name, post.server_id),
                        "Channel photo".to_string(),
                        Some(lp.clone()),
                    )
                } else if post.media_kind == Some(MediaKind::Image) {
                    UiMsg::DownloadChannelMedia(ch.jid.clone(), post.server_id, MediaKind::Image)
                } else if let Some(tp) = &post.thumb_path {
                    UiMsg::OpenLightbox(
                        tp.clone(),
                        format!("{}_{}.jpg", ch.name, post.server_id),
                        "Channel preview".to_string(),
                        None,
                    )
                } else {
                    UiMsg::ToggleChannelPostReactBar(post.server_id)
                };
                pcol = pcol.push(
                    container(
                        button(
                            image(h)
                                .content_fit(ContentFit::Contain)
                                .width(Length::Fill)
                                .height(Length::Fixed(240.0)),
                        )
                        .width(Length::Fill)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(open_msg),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(240.0))
                    .style(|_| container::Style {
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
            } else if let Some(ml) = &post.media_label {
                let dl_btn: Element<'a, UiMsg> = if let Some(mk) = post.media_kind {
                    button(text(format!("{ml} · Click to load")).size(11).color(pal.accent))
                        .padding([4, 10])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::DownloadChannelMedia(ch.jid.clone(), post.server_id, mk))
                        .into()
                } else {
                    container(text(ml).size(11).color(pal.accent))
                        .padding([2, 8])
                        .style(move |_| inner_surface(pal))
                        .into()
                };
                pcol = pcol.push(dl_btn);
            }
            if !post.body.trim().is_empty() {
                pcol = pcol.push(message_view::render_rich_body(pal, post.body.clone()));
            }

            // Compact WhatsApp channel footer: views + HH:MM + subtle react toggle
            let mut meta_row = row![].spacing(8).align_y(Alignment::Center);
            meta_row = meta_row.push(
                button(icons::icon(icons::SMILE, 14.0, pal.text_muted))
                    .padding([3, 6])
                    .style(move |_t, s| list_row_btn(pal, expanded_react_post == Some(post.server_id), s))
                    .on_press(UiMsg::ToggleChannelPostReactBar(post.server_id)),
            );
            meta_row = meta_row.push(horizontal_space());
            if let Some(v) = post.views {
                meta_row = meta_row.push(
                    text(format!("{} views", format_follower_count(v)))
                        .size(11)
                        .color(pal.text_muted),
                );
            }
            meta_row = meta_row.push(
                text(formatting::format_local_time(post.ts))
                    .size(11)
                    .color(pal.text_muted),
            );
            pcol = pcol.push(meta_row);

            let post_bubble = container(pcol)
                .width(Length::Fill)
                .padding([12, 14])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_incoming)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 12.0.into(),
                    },
                    ..Default::default()
                });

            let mut post_unit = column![post_bubble].spacing(5);
            // Authentic WhatsApp Channel reaction pills (actual counts + expandable picker on click)
            let mut rx_row = row![].spacing(6).align_y(Alignment::Center);
            let mut has_pills = false;
            for (emoji, cnt) in post.reactions.iter().take(6) {
                has_pills = true;
                let cjid = ch.jid.clone();
                let sid = post.server_id;
                let em = emoji.clone();
                rx_row = rx_row.push(
                    button(
                        text(format!("{emoji} {}", format_follower_count(*cnt)))
                            .size(12)
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                    )
                    .padding([3, 9])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_popover
                        })),
                        text_color: pal.text_primary,
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 12.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::ReactChannelPost(cjid, sid, em)),
                );
            }
            if expanded_react_post == Some(post.server_id) {
                has_pills = true;
                let ch_quick = ["👍", "❤️", "😂", "😮", "🙏", "🔥"];
                emoji_sprites::warm_batch(ch_quick);
                for quick_em in ch_quick {
                    let cjid_em = ch.jid.clone();
                    rx_row = rx_row.push(
                        button(emoji_sprites::render_emoji(quick_em, 17.0))
                            .padding([3, 7])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::ReactChannelPost(
                                cjid_em,
                                post.server_id,
                                quick_em.to_string(),
                            )),
                    );
                }
                if ch.is_admin {
                    let cjid_del = ch.jid.clone();
                    let sid_del = post.server_id;
                    let cjid_pin = ch.jid.clone();
                    let cjid_unpin = ch.jid.clone();
                    rx_row = rx_row
                        .push(
                            button(text("Pin").size(11).color(pal.accent))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::PinChannelPost(cjid_pin, sid_del, true)),
                        )
                        .push(
                            button(text("Unpin").size(11).color(pal.text_muted))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::PinChannelPost(cjid_unpin, sid_del, false)),
                        )
                        .push(
                            button(text("Edit w/ draft").size(11).color(pal.text_primary))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::EditChannelPost(ch.jid.clone(), sid_del.to_string())),
                        )
                        .push(
                            button(text("AI label").size(11).color(pal.text_muted))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::LabelChannelPostAi(ch.jid.clone(), sid_del)),
                        )
                        .push(
                            button(text("Paid ad").size(11).color(pal.text_muted))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::LabelChannelPostPaidPartnership(ch.jid.clone(), sid_del)),
                        )
                        .push(
                            button(text("Delete post").size(11).color(pal.danger))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::DeleteChannelPost(cjid_del, sid_del.to_string())),
                        )
                        .push(
                            button(text("Voters").size(11).color(pal.text_muted))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::FetchChannelPollVoters(ch.jid.clone(), sid_del)),
                        )
                        .push(
                            button(text("Reactors").size(11).color(pal.text_muted))
                                .padding([3, 7])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::FetchChannelReactionSenders(ch.jid.clone(), sid_del)),
                        );
                }
                if post.media_label.as_deref() == Some("Poll") {
                    rx_row = rx_row.push(
                        button(text("Vote Yes").size(11).color(pal.accent))
                            .padding([3, 7])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::VoteChannelPoll(
                                ch.jid.clone(),
                                post.server_id,
                                vec!["Yes".to_string()],
                            )),
                    );
                }
            }
            if has_pills {
                post_unit = post_unit.push(container(rx_row.wrap()).padding([0, 6]));
            }

            feed = feed.push(post_unit);
        }
    }

    let feed_scroll = scrollable(
        container(container(feed).max_width(640.0).width(Length::Fill))
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding([16, 20]),
    )
    .width(Length::Fill)
    .height(Length::Fill);

    // Clip the feed viewport explicitly so scrolled images never bleed over the header or bottom bar.
    let feed_canvas: Element<'a, UiMsg> = container(if show_doodles {
        Element::from(
            stack![
                canvas_fx::doodle_wallpaper(pal.doodle_ink, doodle_cache),
                feed_scroll,
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
    } else {
        feed_scroll.into()
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .clip(true)
    .into();

    let mut center_col = column![header, feed_canvas]
        .width(Length::Fill)
        .height(Length::Fill);

    if ch.is_admin {
        let ch_jid_post = ch.jid.clone();
        let ch_jid_poll = ch.jid.clone();
        let ch_jid_img = ch.jid.clone();
        let post_bar = container(
            row![
                text_input("Publish channel update...", channel_post_draft)
                    .on_input(UiMsg::ChannelPostDraftChanged)
                    .on_submit(UiMsg::PublishChannelText(ch_jid_post.clone()))
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                button(icons::icon(icons::PHOTO, 16.0, pal.accent))
                    .padding([8, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::PickChannelImage(ch_jid_img)),
                button(text("Post").size(12).color(pal.on_accent))
                    .padding([8, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::PublishChannelText(ch_jid_post)),
                button(text("Poll").size(12).color(pal.accent))
                    .padding([8, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::PublishChannelPoll(ch_jid_poll)),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        )
        .width(Length::Fill)
        .padding([10, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_chrome)),
            border: Border { color: pal.border_subtle, width: 1.0, ..Default::default() },
            ..Default::default()
        });
        center_col = center_col.push(post_bar);
    }

    let center_pane = container(center_col)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_app)),
        ..Default::default()
    });

    if !show_channel_info {
        return center_pane.into();
    }

    // WhatsApp Web right-side Channel Info drawer (keeps About & links out of the main post stream)
    let info_avatar: Element<'a, UiMsg> = if let Some(h) = avatars.get(&ch.jid).cloned() {
        container(
            image(h)
                .content_fit(ContentFit::Contain)
                .width(Length::Fixed(80.0))
                .height(Length::Fixed(80.0)),
        )
        .width(Length::Fixed(80.0))
        .height(Length::Fixed(80.0))
        .style(|_| container::Style {
            border: Border { radius: 40.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    } else {
        container(text(ch_initial).size(30).color(pal.accent))
            .center_x(Length::Fixed(80.0))
            .center_y(Length::Fixed(80.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.accent_dim)),
                border: Border { radius: 40.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    };
    let mut info_col = column![
        container(
            column![
                info_avatar,
                text(&ch.name)
                    .size(18)
                    .font(iced::Font {
                        weight: iced::font::Weight::Medium,
                        ..iced::Font::DEFAULT
                    })
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary),
                text(format!("Public channel · {followers_label}"))
                    .size(12)
                    .color(pal.text_muted),
            ]
            .align_x(Alignment::Center)
            .spacing(8),
        )
        .center_x(Length::Fill)
        .width(Length::Fill)
        .padding([20, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_list)),
            ..Default::default()
        }),
    ]
    .spacing(8);

    if !ch.description.trim().is_empty() {
        info_col = info_col.push(
            container(
                column![
                    text("About").size(12).color(pal.accent),
                    message_view::render_rich_body(pal, ch.description.clone()),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding([14, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_list)),
                ..Default::default()
            }),
        );
    }

    let j_upd = ch.jid.clone();
    let j_fol = ch.jid.clone();
    let j_adm = ch.jid.clone();
    let j_ins = ch.jid.clone();
    let j_inv = ch.jid.clone();
    let j_acc = ch.jid.clone();
    let j_pic = ch.jid.clone();
    let j_rmpic = ch.jid.clone();
    let j_own = ch.jid.clone();
    let j_dem = ch.jid.clone();
    let j_del = ch.jid.clone();
    let mut admin_tools = column![
        text("Channel admin").size(12).color(pal.accent),
        text_input("New channel name...", channel_edit_name)
            .on_input(UiMsg::ChannelEditNameChanged)
            .padding(7)
            .size(12)
            .style(move |_t, s| input_style(pal, s)),
        text_input("New description...", channel_edit_desc)
            .on_input(UiMsg::ChannelEditDescChanged)
            .padding(7)
            .size(12)
            .style(move |_t, s| input_style(pal, s)),
        row![
            button(text("Update info").size(11).color(pal.on_accent))
                .padding([6, 10])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::UpdateChannelInfo(j_upd)),
            button(text("Followers").size(11).color(pal.text_primary))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchChannelFollowers(j_fol)),
            button(text("Admins").size(11).color(pal.text_primary))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchChannelAdminInfo(j_adm)),
            button(text("Insights").size(11).color(pal.accent))
                .padding([6, 10])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchChannelInsights(j_ins)),
        ]
        .spacing(6),
        row![
            text_input("Invite admin JID or phone...", channel_admin_invite_draft)
                .on_input(UiMsg::ChannelAdminInviteDraftChanged)
                .on_submit(UiMsg::InviteChannelAdmin(j_inv.clone()))
                .padding(6)
                .size(11)
                .style(move |_t, s| input_style(pal, s)),
            button(text("Invite").size(11).color(pal.on_accent))
                .padding([5, 9])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::InviteChannelAdmin(j_inv)),
            button(text("Accept").size(11).color(pal.accent))
                .padding([5, 9])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::AcceptChannelAdminInvite(j_acc)),
        ]
        .spacing(6),
        row![
            button(text("Set photo").size(11).color(pal.text_primary))
                .padding([5, 9])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::PickChannelPicture(j_pic)),
            button(text("Rm photo").size(11).color(pal.danger))
                .padding([5, 9])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::RemoveChannelPicture(j_rmpic)),
            button(text("Transfer owner").size(11).color(pal.text_primary))
                .padding([5, 9])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::ChangeChannelOwner(j_own)),
            button(text("Demote admin").size(11).color(pal.danger))
                .padding([5, 9])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::DemoteChannelAdmin(j_dem)),
        ]
        .spacing(6)
        .wrap(),
    ]
    .spacing(6);
    if let Some(ins) = channel_insights {
        admin_tools = admin_tools.push(text(format!("Insights: {ins}")).size(11).color(pal.accent));
    }
    if let Some(adm) = channel_admin_summary {
        admin_tools = admin_tools.push(text(format!("Admins: {adm}")).size(11).color(pal.text_muted));
    }
    if !channel_followers.is_empty() {
        admin_tools = admin_tools.push(
            text(format!(
                "Followers ({}): {}",
                channel_followers.len(),
                channel_followers.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ))
            .size(11)
            .color(pal.text_muted),
        );
    }
    if ch.is_admin {
        info_col = info_col.push(
            container(admin_tools)
                .width(Length::Fill)
                .padding([12, 16])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_list)),
                    ..Default::default()
                }),
        );
    }

    info_col = info_col.push(
        container(
            column![
                button(
                    row![
                        icons::icon(if muted { icons::BELL } else { icons::MUTE }, 16.0, pal.text_primary),
                        text(if muted { "Unmute notifications" } else { "Mute notifications" })
                            .size(13)
                            .color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |_t, s| list_row_btn(pal, false, s))
                .on_press(UiMsg::ToggleMuteChannel(j1, !muted)),
                button(
                    row![
                        icons::icon(icons::LOGOUT, 16.0, pal.danger),
                        text("Unfollow channel").size(13).color(pal.danger),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |_t, s| list_row_btn(pal, false, s))
                .on_press(UiMsg::LeaveChannel(j2)),
                button(
                    row![
                        icons::icon(icons::TRASH, 16.0, pal.danger),
                        text("Delete channel").size(13).color(pal.danger),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |_t, s| list_row_btn(pal, false, s))
                .on_press(UiMsg::DeleteChannel(j_del)),
            ]
            .spacing(4),
        )
        .width(Length::Fill)
        .padding([12, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_list)),
            ..Default::default()
        }),
    );

    let info_drawer = container(
        column![
            container(
                row![
                    button(icons::icon(icons::CLOSE, 17.0, pal.text_muted))
                        .padding(6)
                        .style(move |_t, s| list_row_btn(pal, false, s))
                        .on_press(UiMsg::ToggleChannelInfo),
                    text("Channel info").size(15).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([12, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
            scrollable(info_col).width(Length::Fill).height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(340.0))
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_app)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });

    row![center_pane, info_drawer]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn format_follower_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn view_communities_sidebar<'a>(
    pal: Palette,
    communities: &'a [CommunityItem],
    avatars: &'a HashMap<String, image::Handle>,
    chats: &'a [ChatRow],
    selected_jid: Option<&'a str>,
    loading: bool,
    error: Option<&'a str>,
) -> Element<'a, UiMsg> {
    let mut list = column![].spacing(4).padding([4, 10]);
    if loading && communities.is_empty() {
        list = list.push(
            container(text("Loading Communities from WhatsApp...").size(12).color(pal.text_muted))
                .padding(14),
        );
    } else if let Some(err) = error {
        list = list.push(
            container(
                column![
                    text("Could not load Communities").size(13).color(pal.danger),
                    text(err).size(11).color(pal.text_muted),
                    button(text("Retry").size(12).color(pal.on_accent))
                        .padding([6, 12])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::RefreshCommunities),
                ]
                .spacing(8),
            )
            .padding(12)
            .style(move |_| inner_surface(pal)),
        );
    }

    if communities.is_empty() && !loading {
        list = list.push(
            container(
                column![
                    text("No Communities found").size(14).color(pal.text_primary),
                    text("Communities you belong to and their linked subgroups appear here.")
                        .size(12)
                        .color(pal.text_muted),
                ]
                .spacing(6),
            )
            .padding(14),
        );
    } else {
        for comm in communities {
            let active = selected_jid == Some(comm.jid.as_str());
            let cjid = comm.jid.clone();
            let cjid_view_all = comm.jid.clone();
            let comm_av_handle = avatars
                .get(&comm.jid)
                .or_else(|| avatars.get(formatting::strip_jid_user(&comm.jid)))
                .cloned();
            let comm_icon: Element<'a, UiMsg> = if let Some(h) = comm_av_handle {
                container(
                    image(h)
                        .content_fit(ContentFit::Cover)
                        .width(Length::Fixed(42.0))
                        .height(Length::Fixed(42.0)),
                )
                .width(Length::Fixed(42.0))
                .height(Length::Fixed(42.0))
                .clip(true)
                .style(|_| container::Style {
                    border: Border { radius: 10.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            } else {
                container(icons::icon(icons::COMMUNITIES, 18.0, pal.accent))
                    .center_x(Length::Fixed(42.0))
                    .center_y(Length::Fixed(42.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent_dim)),
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };

            let mut block = column![
                button(
                    row![
                        comm_icon,
                        text(&comm.name)
                            .size(14)
                            .font(iced::Font {
                                weight: iced::font::Weight::Semibold,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding([8, 8])
                .style(move |_t, s| list_row_btn(pal, active, s))
                .on_press(UiMsg::SelectCommunity(cjid)),
            ]
            .spacing(2);

            // Show inline Announcements + up to 2 subgroups with real avatars & latest preview (WhatsApp Web parity).
            for (sg_jid, sg_name) in comm.subgroups.iter().take(3) {
                let chat_match = chats.iter().find(|c| c.jid.as_str() == sg_jid.as_str());
                let preview_txt = chat_match
                    .map(|c| c.last_preview.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Open subgroup");
                let ts_str = chat_match
                    .filter(|c| c.last_ts > 0)
                    .map(|c| formatting::format_chat_list_time(c.last_ts))
                    .unwrap_or_default();
                let sg_av_handle = avatars
                    .get(sg_jid)
                    .or_else(|| avatars.get(formatting::strip_jid_user(sg_jid)))
                    .cloned();
                let is_announce = sg_name.eq_ignore_ascii_case("Announcements")
                    || sg_name.eq_ignore_ascii_case("Pengumuman");
                let sg_icon: Element<'a, UiMsg> = if let Some(h) = sg_av_handle {
                    container(
                        image(h)
                            .content_fit(ContentFit::Cover)
                            .width(Length::Fixed(34.0))
                            .height(Length::Fixed(34.0)),
                    )
                    .width(Length::Fixed(34.0))
                    .height(Length::Fixed(34.0))
                    .clip(true)
                    .style(|_| container::Style {
                        border: Border { radius: 17.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
                } else {
                    container(icons::icon(
                        if is_announce { icons::BROADCAST } else { icons::COMMUNITIES },
                        15.0,
                        pal.accent,
                    ))
                    .center_x(Length::Fixed(34.0))
                    .center_y(Length::Fixed(34.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent_dim)),
                        border: Border { radius: if is_announce { 8.0 } else { 17.0 }.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
                };
                let sg_open_jid = Jid::new(sg_jid.clone());
                block = block.push(
                    button(
                        row![
                            sg_icon,
                            column![
                                row![
                                    text(sg_name)
                                        .size(13)
                                        .shaping(text::Shaping::Advanced)
                                        .color(pal.text_primary),
                                    horizontal_space(),
                                    text(ts_str).size(11).color(pal.text_muted),
                                ]
                                .align_y(Alignment::Center),
                                text(preview_txt)
                                    .size(11)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(10),
                    )
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(move |_t, s| list_row_btn(pal, false, s))
                    .on_press(UiMsg::SelectChat(sg_open_jid)),
                );
            }

            block = block.push(
                button(text("View all").size(12).color(pal.accent))
                    .padding([6, 14])
                    .style(move |_t, s| list_row_btn(pal, false, s))
                    .on_press(UiMsg::SelectCommunity(cjid_view_all)),
            );
            block = block.push(
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.border_subtle)),
                        ..Default::default()
                    }),
            );
            list = list.push(block);
        }
    }

    sidebar_shell_with_action(
        pal,
        "Communities",
        button(text(if loading { "Loading..." } else { "Refresh" }).size(12).color(pal.text_primary))
            .padding([6, 10])
            .style(move |_t, s| subtle_btn(pal, s))
            .on_press(UiMsg::RefreshCommunities),
        row![],
        scrollable(list).height(Length::Fill),
    )
}

pub fn view_community_detail<'a>(
    pal: Palette,
    community: Option<&'a CommunityItem>,
    fetched_subgroups: &'a [CommunitySubgroupItem],
    new_community_name: &'a str,
    subgroup_name_draft: &'a str,
    link_group_jid_draft: &'a str,
) -> Element<'a, UiMsg> {
    let Some(comm) = community else {
        let create_card = card(
            pal,
            "Create a new Community",
            column![
                text("Bring related groups together under one announcement channel and member directory.")
                    .size(12)
                    .color(pal.text_muted),
                row![
                    text_input("Community name (e.g. Engineering Org)", new_community_name)
                        .on_input(UiMsg::NewCommunityNameChanged)
                        .on_submit(UiMsg::CreateCommunity)
                        .padding(9)
                        .width(Length::Fill)
                        .style(move |_t, s| input_style(pal, s)),
                    button(text("Create Community").size(12).color(pal.on_accent))
                        .padding([9, 16])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::CreateCommunity),
                ]
                .spacing(8),
                button(text("Refresh communities").size(12).color(pal.accent))
                    .padding([6, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::RefreshCommunities),
            ]
            .spacing(10),
        );
        return pane_shell(
            pal,
            icons::COMMUNITIES,
            "WhatsApp Communities",
            "Create communities or select one on the left to open linked subgroups",
            create_card,
        );
    };

    let mut sub_col = column![].spacing(8);
    if comm.subgroups.is_empty() {
        sub_col = sub_col.push(
            text("No linked subgroups returned for this community.")
                .size(13)
                .color(pal.text_muted),
        );
    } else {
        for (sg_jid, sg_name) in &comm.subgroups {
            let c_unlink = comm.jid.clone();
            let g_unlink = sg_jid.clone();
            sub_col = sub_col.push(
                row![
                    button(
                        row![
                            icons::icon(icons::CHATS, 16.0, pal.accent),
                            text(sg_name)
                                .size(14)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                            horizontal_space(),
                            text("Open chat").size(12).color(pal.accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(10),
                    )
                    .width(Length::Fill)
                    .padding([10, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::SelectChat(Jid::new(sg_jid.clone()))),
                    button(text("Unlink").size(11).color(pal.danger))
                        .padding([10, 10])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::UnlinkCommunitySubgroup(c_unlink, g_unlink)),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );
        }
    }

    let c_sub = comm.jid.clone();
    let c_link = comm.jid.clone();
    let c_deact = comm.jid.clone();
    let admin_card = card(
        pal,
        "Community admin",
        column![
            button(text("Load all community subgroups").size(12).color(pal.accent))
                .padding([7, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchCommunitySubgroups(comm.jid.clone())),
            row![
                text_input("New subgroup name...", subgroup_name_draft)
                    .on_input(UiMsg::SubgroupNameDraftChanged)
                    .on_submit(UiMsg::CreateCommunitySubgroup(c_sub.clone()))
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("+ Subgroup").size(12).color(pal.on_accent))
                    .padding([8, 12])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::CreateCommunitySubgroup(c_sub)),
            ]
            .spacing(8),
            row![
                text_input("Existing group JID (...g.us)...", link_group_jid_draft)
                    .on_input(UiMsg::LinkGroupJidDraftChanged)
                    .on_submit(UiMsg::LinkCommunitySubgroup(c_link.clone()))
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Link group").size(12).color(pal.accent))
                    .padding([8, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::LinkCommunitySubgroup(c_link)),
            ]
            .spacing(8),
            button(text("Deactivate community").size(12).color(pal.danger))
                .padding([7, 14])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::DeactivateCommunity(c_deact)),
        ]
        .spacing(8),
    );
    let c_stats = comm.jid.clone();
    let c_rem = comm.jid.clone();
    sub_col = sub_col.push(
        row![
            button(text("Sync member counts").size(11).color(pal.accent))
                .padding([6, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchCommunityLinkedStats(c_stats)),
            button(text("Remove member (link JID/phone)").size(11).color(pal.danger))
                .padding([6, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::RemoveCommunityMember(c_rem)),
        ]
        .spacing(8),
    );

    if !fetched_subgroups.is_empty() {
        sub_col = sub_col.push(
            text(format!("Available subgroups ({})", fetched_subgroups.len()))
                .size(12)
                .color(pal.accent),
        );
        for sg in fetched_subgroups {
            let cj = comm.jid.clone();
            let sj = sg.jid.clone();
            let sg_label = match sg.participant_count {
                Some(cnt) => format!("{} ({cnt} members)", sg.subject),
                None => sg.subject.clone(),
            };
            sub_col = sub_col.push(
                row![
                    text(sg_label)
                        .size(13)
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_primary),
                    horizontal_space(),
                    button(text("Join").size(11).color(pal.on_accent))
                        .padding([5, 10])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::JoinCommunitySubgroup(cj, sj)),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            );
        }
    }

    pane_shell(
        pal,
        icons::COMMUNITIES,
        &comm.name,
        "Community overview & linked subgroups",
        column![
            card(pal, "Groups in this community", sub_col),
            admin_card,
        ]
        .spacing(14),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn view_business_suite<'a>(
    pal: Palette,
    account_kind: &'a AccountKind,
    labels: &'a [BusinessLabel],
    chat_labels: &'a HashMap<String, Vec<String>>,
    label_name_draft: &'a str,
    label_color_draft: i32,
    quick_replies: &'a [QuickReply],
    qr_shortcut_draft: &'a str,
    qr_message_draft: &'a str,
    catalog: &'a [CatalogProduct],
    collections: &'a [CatalogCollection],
    order_id_draft: &'a str,
    order_token_draft: &'a str,
    loaded_order: Option<&'a OrderSummary>,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    biz_desc_draft: &'a str,
    biz_addr_draft: &'a str,
    biz_email_draft: &'a str,
    biz_web_draft: &'a str,
    biz_cover_id_draft: &'a str,
    biz_cover_token_draft: &'a str,
    cart: &'a [crate::types::CartItem],
    biz_categories: &'a [crate::types::BusinessCategoryItem],
    biz_cat_query_draft: &'a str,
    biz_short_links: &'a [(String, String)],
    biz_ai_autoreply_enabled: bool,
    extras: BusinessSuiteExtras<'a>,
) -> Element<'a, UiMsg> {
    let color_dots = row((0..6).map(|idx| {
        let c = label_color(idx);
        let active = idx == label_color_draft;
        button(text(" ").size(10))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .style(move |_t, _s| button::Style {
                background: Some(Background::Color(c)),
                border: Border {
                    color: if active { pal.text_primary } else { Color::TRANSPARENT },
                    width: if active { 2.0 } else { 0.0 },
                    radius: 11.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::LabelColorChanged(idx))
            .into()
    }))
    .spacing(6);

    let mut labels_list = column![].spacing(6);
    if labels.is_empty() {
        labels_list = labels_list.push(
            text("No labels yet. Create labels like New Customer or Pending Payment to organize chats.")
                .size(12)
                .color(pal.text_muted),
        );
    } else {
        for lbl in labels {
            let tagged_count = chat_labels
                .values()
                .filter(|v| v.iter().any(|id| id == &lbl.id))
                .count();
            let id_filter = lbl.id.clone();
            let id_del = lbl.id.clone();
            labels_list = labels_list.push(
                container(
                    row![
                        icons::icon(icons::LABEL_TAG, 15.0, label_color(lbl.color)),
                        text(&lbl.name).size(13).color(pal.text_primary),
                        text(format!("({tagged_count} chats)")).size(11).color(pal.text_muted),
                        horizontal_space(),
                        button(text("Filter chats").size(11).color(pal.accent))
                            .padding([4, 9])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::FilterByLabel(Some(id_filter))),
                        button(text("Delete").size(11).color(pal.danger))
                            .padding([4, 9])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::DeleteBusinessLabel(id_del)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([8, 10])
                .style(move |_| inner_surface(pal)),
            );
        }
    }

    let labels_card = card(
        pal,
        "Labels (synced across devices)",
        column![
            row![
                text_input("Label name (e.g. Pending Payment)", label_name_draft)
                    .on_input(UiMsg::LabelNameChanged)
                    .on_submit(UiMsg::CreateBusinessLabel)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                color_dots,
                button(text("Create").size(12).color(pal.on_accent))
                    .padding([8, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::CreateBusinessLabel),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
            labels_list,
        ]
        .spacing(10),
    );

    let mut qr_list = column![].spacing(6);
    if quick_replies.is_empty() {
        qr_list = qr_list.push(
            text("No quick replies saved yet. Type `/` inside any chat composer to trigger them.")
                .size(12)
                .color(pal.text_muted),
        );
    } else {
        for qr in quick_replies {
            let sc = qr.shortcut.clone();
            let msg_val = qr.message.clone();
            qr_list = qr_list.push(
                container(
                    row![
                        column![
                            text(format!("/{}", qr.shortcut)).size(13).color(pal.accent),
                            text(&qr.message).size(13).color(pal.text_primary),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(text("Insert").size(12).color(pal.accent))
                            .padding([5, 10])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::InsertQuickReply(msg_val)),
                        button(text("Delete").size(12).color(pal.danger))
                            .padding([5, 10])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::DeleteQuickReply(sc)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([9, 12])
                .style(move |_| inner_surface(pal)),
            );
        }
    }

    let qr_card = card(
        pal,
        "Quick replies (synced + live `/` composer menu)",
        column![
            row![
                text_input("Shortcut (e.g. thanks)", qr_shortcut_draft)
                    .on_input(UiMsg::QuickReplyShortcutChanged)
                    .padding(8)
                    .width(Length::Fixed(180.0))
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Reply message", qr_message_draft)
                    .on_input(UiMsg::QuickReplyMessageChanged)
                    .on_submit(UiMsg::SaveQuickReply)
                    .padding(8)
                    .width(Length::Fill)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Save").size(12).color(pal.on_accent))
                    .padding([8, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SaveQuickReply),
            ]
            .spacing(8),
            qr_list,
        ]
        .spacing(10),
    );

    // 3. Catalog browser card
    let mut cat_col = column![
        row![
            text("Browse your WhatsApp Business catalog and share products into chats.")
                .size(12)
                .color(pal.text_muted),
            horizontal_space(),
            button(text("Load catalog").size(12).color(pal.accent))
                .padding([6, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::RefreshCatalog),
            button(text("Collections").size(12).color(pal.text_primary))
                .padding([6, 12])
                .style(move |_t, s| subtle_btn(pal, s))
                .on_press(UiMsg::FetchCollections),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    ]
    .spacing(8);
    if catalog.is_empty() {
        cat_col = cat_col.push(
            text("No catalog products loaded yet.").size(12).color(pal.text_muted),
        );
    } else {
        for prod in catalog {
            let share_text = format!(
                "*{}*\n{}\n{}{}",
                prod.name,
                prod.price_display,
                prod.description,
                prod.url
                    .as_deref()
                    .map(|u| format!("\n{u}"))
                    .unwrap_or_default()
            );
            let thumb_el: Element<'a, UiMsg> = if let Some(h) = prod
                .image_path
                .as_ref()
                .and_then(|p| media_handles.get(p))
                .cloned()
            {
                container(
                    image(h)
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(52.0))
                        .height(Length::Fixed(52.0)),
                )
                .style(move |_| container::Style {
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
            } else {
                container(icons::icon(icons::CATALOGUE, 20.0, pal.accent))
                    .center_x(Length::Fixed(52.0))
                    .center_y(Length::Fixed(52.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent_dim)),
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            let prod_card_send = prod.clone();
            let prod_for_cart = prod.clone();
            let prod_report_id = prod.id.clone();
            cat_col = cat_col.push(
                container(
                    row![
                        thumb_el,
                        column![
                            text(&prod.name).size(13).color(pal.text_primary),
                            text(&prod.price_display).size(12).color(pal.accent),
                            text(&prod.description).size(11).color(pal.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(text("Send Card").size(11).color(pal.on_accent))
                            .padding([6, 10])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SendCatalogProductToActiveChat(prod_card_send)),
                        button(text("+ Cart").size(11).color(pal.accent))
                            .padding([6, 10])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::AddProductToCart(prod_for_cart)),
                        button(text("Insert Text").size(11).color(pal.text_primary))
                            .padding([6, 10])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::InsertQuickReply(share_text)),
                        button(text("Report").size(11).color(pal.danger))
                            .padding([6, 8])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::ReportCatalogProduct(prod_report_id)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .padding(10)
                .style(move |_| inner_surface(pal)),
            );
        }
    }
    if !collections.is_empty() {
        for col_item in collections {
            cat_col = cat_col.push(
                text(format!("Collection: {} ({} items)", col_item.name, col_item.products.len()))
                    .size(12)
                    .color(pal.accent),
            );
        }
    }
    let catalog_card = card(pal, "Catalogue & Products", cat_col);

    // 3a. Shopping Cart & Order Submission (`WAWebBizCreateOrderJobMutation`)
    let mut cart_col = column![].spacing(8);
    if cart.is_empty() {
        cart_col = cart_col.push(
            text("Cart is empty. Click \"+ Cart\" on any catalog item to build an order.")
                .size(12)
                .color(pal.text_muted),
        );
    } else {
        for item in cart {
            let pid = item.product.id.clone();
            cart_col = cart_col.push(
                container(
                    row![
                        text(format!("{}x {}", item.quantity, item.product.name))
                            .size(13)
                            .color(pal.text_primary)
                            .width(Length::Fill),
                        text(&item.product.price_display).size(12).color(pal.accent),
                        button(text("Remove").size(11).color(pal.danger))
                            .padding([4, 8])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::RemoveProductFromCart(pid)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([6, 10])
                .style(move |_| inner_surface(pal)),
            );
        }
        cart_col = cart_col.push(
            row![
                button(text("Place Order").size(12).color(pal.on_accent))
                    .padding([7, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SubmitBusinessOrder),
                button(text("Refresh Prices").size(12).color(pal.accent))
                    .padding([7, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::RefreshBusinessCart),
                button(text("Compliance").size(12).color(pal.text_primary))
                    .padding([7, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::FetchBusinessCompliance),
                button(text("Clear Cart").size(12).color(pal.text_muted))
                    .padding([7, 12])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::ClearBusinessCart),
            ]
            .spacing(8),
        );
    }
    let cart_card = card(pal, "Shopping Cart & Checkout", cart_col);

    // 3b. Order lookup card (real `client.business().get_order` over MEX)
    let mut order_col = column![
        row![
            text_input("Order ID", order_id_draft)
                .on_input(UiMsg::OrderIdDraftChanged)
                .padding(8)
                .width(Length::FillPortion(2))
                .style(move |_t, s| input_style(pal, s)),
            text_input("Order Token", order_token_draft)
                .on_input(UiMsg::OrderTokenDraftChanged)
                .on_submit(UiMsg::LookupOrder)
                .padding(8)
                .width(Length::FillPortion(3))
                .style(move |_t, s| input_style(pal, s)),
            button(text("Fetch order").size(12).color(pal.on_accent))
                .padding([8, 14])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::LookupOrder),
        ]
        .spacing(8),
    ]
    .spacing(8);
    if let Some(ord) = loaded_order {
        order_col = order_col.push(
            text(format!("Order #{} · Total: {}", ord.order_id, ord.total_display))
                .size(13)
                .color(pal.accent),
        );
        for (name, qty, price) in &ord.items {
            order_col = order_col.push(
                text(format!("  {qty}x {name} ({price})"))
                    .size(12)
                    .color(pal.text_primary),
            );
        }
    }
    let order_card = card(pal, "Order Lookup (WhatsApp Commerce)", order_col);

    // 4. Business profile editor card
    let current_cat = account_kind
        .business_info()
        .and_then(|b| b.category.as_deref())
        .unwrap_or("Business Account");
    let profile_card = card(
        pal,
        "Business Profile Editor",
        column![
            text(format!("Category: {current_cat}")).size(12).color(pal.text_muted),
            text_input("Business description", biz_desc_draft)
                .on_input(UiMsg::BizDescChanged)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            row![
                text_input("Street address", biz_addr_draft)
                    .on_input(UiMsg::BizAddrChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Email address", biz_email_draft)
                    .on_input(UiMsg::BizEmailChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
            ]
            .spacing(8),
            row![
                text_input("Websites (comma-separated https://...)", biz_web_draft)
                    .on_input(UiMsg::BizWebChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Save to WhatsApp").size(12).color(pal.on_accent))
                    .padding([8, 16])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SaveBusinessProfile),
            ]
            .spacing(8),
            row![
                text("Business Hours:").size(12).color(pal.text_muted),
                button(text("Mon-Sat 09:00-18:00").size(11).color(pal.text_primary))
                    .padding([5, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::SaveBusinessHours(false)),
                button(text("Open 24 Hours").size(11).color(pal.text_primary))
                    .padding([5, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::SaveBusinessHours(true)),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
            row![
                text_input("Cover photo fbid...", biz_cover_id_draft)
                    .on_input(UiMsg::BizCoverIdDraftChanged)
                    .padding(7)
                    .size(12)
                    .style(move |_t, s| input_style(pal, s)),
                text_input("meta_hmac token (for set)...", biz_cover_token_draft)
                    .on_input(UiMsg::BizCoverTokenDraftChanged)
                    .padding(7)
                    .size(12)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Set cover").size(11).color(pal.accent))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::SetBusinessCoverPhoto),
                button(text("Remove cover").size(11).color(pal.danger))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::RemoveBusinessCoverPhoto),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
            row![
                text_input("Search business categories...", biz_cat_query_draft)
                    .on_input(UiMsg::BizCategoryQueryChanged)
                    .on_submit(UiMsg::FetchBusinessCategories)
                    .padding(7)
                    .size(12)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Fetch Categories").size(11).color(pal.accent))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::FetchBusinessCategories),
                button(text("Short Links").size(11).color(pal.text_primary))
                    .padding([6, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::FetchBusinessShortLinks),
                button(
                    text(if biz_ai_autoreply_enabled {
                        "AI Auto-Reply: ON"
                    } else {
                        "AI Auto-Reply: OFF"
                    })
                    .size(11)
                    .color(if biz_ai_autoreply_enabled { pal.on_accent } else { pal.text_primary }),
                )
                .padding([6, 10])
                .style(move |_t, s| {
                    if biz_ai_autoreply_enabled {
                        primary_btn(pal, s)
                    } else {
                        subtle_btn(pal, s)
                    }
                })
                .on_press(UiMsg::ToggleBusinessAiAutoReply),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        ]
        .spacing(10),
    );

    let mut extra_biz_col = column![].spacing(6);
    if !biz_categories.is_empty() {
        let cat_names: Vec<String> = biz_categories.iter().take(12).map(|c| c.name.clone()).collect();
        extra_biz_col = extra_biz_col.push(
            text(format!("Categories: {}", cat_names.join(" · ")))
                .size(12)
                .color(pal.text_muted),
        );
    }
    for (site, shim) in biz_short_links {
        extra_biz_col = extra_biz_col.push(
            text(format!("Link: {site} -> {shim}"))
                .size(12)
                .color(pal.accent),
        );
    }

    let automation_card = card(
        pal,
        "Messaging Tools (Away & Greeting Auto-Reply)",
        column![
            row![
                text("Away message").size(13).color(pal.text_primary),
                horizontal_space(),
                button(
                    text(if extras.away_enabled { "ON" } else { "OFF" })
                        .size(11)
                        .color(if extras.away_enabled { pal.on_accent } else { pal.text_primary }),
                )
                .padding([4, 12])
                .style(move |_t, s| {
                    if extras.away_enabled { primary_btn(pal, s) } else { subtle_btn(pal, s) }
                })
                .on_press(UiMsg::ToggleAwayMessage),
            ]
            .align_y(Alignment::Center),
            text_input("Away auto-reply message...", extras.away_text)
                .on_input(UiMsg::AwayMessageTextChanged)
                .on_submit(UiMsg::SaveBusinessAutomation)
                .padding(8)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            row![
                text("Greeting message (first contact)").size(13).color(pal.text_primary),
                horizontal_space(),
                button(
                    text(if extras.greeting_enabled { "ON" } else { "OFF" })
                        .size(11)
                        .color(if extras.greeting_enabled { pal.on_accent } else { pal.text_primary }),
                )
                .padding([4, 12])
                .style(move |_t, s| {
                    if extras.greeting_enabled { primary_btn(pal, s) } else { subtle_btn(pal, s) }
                })
                .on_press(UiMsg::ToggleGreetingMessage),
            ]
            .align_y(Alignment::Center),
            text_input("Greeting auto-reply message...", extras.greeting_text)
                .on_input(UiMsg::GreetingMessageTextChanged)
                .on_submit(UiMsg::SaveBusinessAutomation)
                .padding(8)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            row![
                horizontal_space(),
                button(text("Save automation rules").size(12).color(pal.on_accent))
                    .padding([7, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SaveBusinessAutomation),
            ],
        ]
        .spacing(8),
    );

    let day_names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let days_row = row((0..7).map(|idx| {
        let on = extras.schedule_days[idx];
        button(text(day_names[idx]).size(11).color(if on { pal.on_accent } else { pal.text_muted }))
            .padding([5, 9])
            .style(move |_t, s| if on { primary_btn(pal, s) } else { subtle_btn(pal, s) })
            .on_press(UiMsg::ToggleBizScheduleDay(idx))
            .into()
    }))
    .spacing(6);
    let hours_card = card(
        pal,
        "Business Hours Schedule (Mon-Sun)",
        column![
            days_row,
            row![
                text_input("Open (09:00)", extras.schedule_open_draft)
                    .on_input(UiMsg::BizScheduleOpenChanged)
                    .padding(7)
                    .size(12)
                    .width(Length::Fixed(110.0))
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Close (18:00)", extras.schedule_close_draft)
                    .on_input(UiMsg::BizScheduleCloseChanged)
                    .padding(7)
                    .size(12)
                    .width(Length::Fixed(110.0))
                    .style(move |_t, s| input_style(pal, s)),
                button(
                    text(if extras.schedule_24h { "Open 24h: ON" } else { "Open 24h" })
                        .size(11)
                        .color(if extras.schedule_24h { pal.on_accent } else { pal.text_primary }),
                )
                .padding([6, 10])
                .style(move |_t, s| if extras.schedule_24h { primary_btn(pal, s) } else { subtle_btn(pal, s) })
                .on_press(UiMsg::ToggleBizSchedule24h),
                text_input("Hours note (optional)", extras.schedule_note_draft)
                    .on_input(UiMsg::BizScheduleNoteChanged)
                    .padding(7)
                    .size(12)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Sync Hours").size(12).color(pal.on_accent))
                    .padding([7, 14])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SubmitBusinessSchedule),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        ]
        .spacing(10),
    );

    let mut manage_prods = column![
        row![
            text_input("Product name", extras.prod_name_draft)
                .on_input(UiMsg::BizProdNameChanged)
                .padding(7)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            text_input("Price (e.g. 29.99)", extras.prod_price_draft)
                .on_input(UiMsg::BizProdPriceChanged)
                .padding(7)
                .size(12)
                .width(Length::Fixed(120.0))
                .style(move |_t, s| input_style(pal, s)),
            text_input("USD", extras.prod_currency_draft)
                .on_input(UiMsg::BizProdCurrencyChanged)
                .padding(7)
                .size(12)
                .width(Length::Fixed(64.0))
                .style(move |_t, s| input_style(pal, s)),
        ]
        .spacing(8),
        row![
            text_input("Description", extras.prod_desc_draft)
                .on_input(UiMsg::BizProdDescChanged)
                .padding(7)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            text_input("Product URL (optional)", extras.prod_url_draft)
                .on_input(UiMsg::BizProdUrlChanged)
                .padding(7)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            button(text("+ Add Product").size(12).color(pal.on_accent))
                .padding([7, 14])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::SubmitCatalogProduct),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    ]
    .spacing(8);
    for prod in catalog.iter().take(12) {
        let del_pid = prod.id.clone();
        manage_prods = manage_prods.push(
            row![
                text(if prod.price_display.is_empty() {
                    prod.name.clone()
                } else {
                    format!("{} · {}", prod.name, prod.price_display)
                })
                    .size(12)
                    .color(pal.text_primary),
                horizontal_space(),
                button(text("Delete").size(11).color(pal.danger))
                    .padding([4, 9])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::DeleteCatalogProduct(del_pid)),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        );
    }
    let catalog_crud_card = card(pal, "Catalog Manager (Create / Delete Products)", manage_prods);

    let mut suite_items = column![
        labels_card,
        qr_card,
        automation_card,
        hours_card,
        catalog_crud_card,
        catalog_card,
        cart_card,
        order_card,
        profile_card
    ]
    .spacing(14);
    if !biz_categories.is_empty() || !biz_short_links.is_empty() {
        suite_items = suite_items.push(card(pal, "Categories & Profile Short Links", extra_biz_col));
    }

    pane_shell(
        pal,
        icons::STOREFRONT,
        "Business tools",
        "Labels, Quick replies, Catalogue, Cart & Orders, Categories, Short Links, AI Auto-Reply & Profile",
        suite_items,
    )
}

pub fn view_broadcast_pane<'a>(
    pal: Palette,
    chats: &'a [ChatRow],
    labels: &'a [BusinessLabel],
    selected_targets: &'a HashSet<String>,
    draft: &'a str,
) -> Element<'a, UiMsg> {
    let mut label_picks = row![].spacing(6);
    for lbl in labels {
        let lid = lbl.id.clone();
        label_picks = label_picks.push(
            button(
                row![
                    icons::icon(icons::LABEL_TAG, 13.0, label_color(lbl.color)),
                    text(&lbl.name).size(12).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(5),
            )
            .padding([5, 10])
            .style(move |_t, s| subtle_btn(pal, s))
            .on_press(UiMsg::SelectBroadcastLabel(lid)),
        );
    }

    let mut chat_picks = column![].spacing(6);
    for c in chats.iter().filter(|c| !c.jid.as_str().ends_with("@g.us")).take(30) {
        let jid_str = c.jid.as_str().to_string();
        let checked = selected_targets.contains(&jid_str);
        let clean_name = if c.name.contains('@') || c.name.trim().is_empty() {
            formatting::format_jid_human(c.jid.as_str())
        } else {
            c.name.clone()
        };
        let clean_phone = formatting::format_jid_human(c.jid.as_str());
        chat_picks = chat_picks.push(
            button(
                row![
                    text(if checked { "[Selected]" } else { "[  ]" })
                        .size(12)
                        .color(if checked { pal.accent } else { pal.text_muted }),
                    text(clean_name)
                        .size(13)
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_primary),
                    horizontal_space(),
                    text(clean_phone).size(11).color(pal.text_muted),
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .style(move |_t, s| subtle_btn(pal, s))
            .on_press(UiMsg::ToggleBroadcastTarget(jid_str)),
        );
    }

    let body = column![
        card(
            pal,
            "Compose Business Broadcast",
            column![
                text(format!("{} recipient(s) selected", selected_targets.len()))
                    .size(12)
                    .color(pal.accent),
                label_picks,
                text_input("Type broadcast message...", draft)
                    .on_input(UiMsg::BroadcastDraftChanged)
                    .on_submit(UiMsg::SendBroadcast)
                    .padding(10)
                    .style(move |_t, s| input_style(pal, s)),
                row![
                    button(text("Save synced list").size(12).color(pal.text_primary))
                        .padding([8, 12])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::SaveBroadcastList),
                    horizontal_space(),
                    button(text("Send broadcast").size(13).color(pal.on_accent))
                        .padding([8, 16])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::SendBroadcast),
                ],
            ]
            .spacing(10),
        ),
        card(pal, "Select recipients", chat_picks),
    ]
    .spacing(14);

    pane_shell(
        pal,
        icons::BROADCAST,
        "Business Broadcast",
        "Send targeted encrypted messages to labeled customer lists",
        body,
    )
}

pub fn view_advertise_pane<'a>(pal: Palette) -> Element<'a, UiMsg> {
    let body = column![card(
        pal,
        "Click-to-WhatsApp Ads",
        column![
            text("Create and manage Facebook and Instagram ads that open directly into your WhatsApp Business inbox.")
                .size(13)
                .color(pal.text_primary),
            text("Meta Ads Manager runs in your system browser with your Meta Business account.")
                .size(12)
                .color(pal.text_muted),
            button(
                row![
                    icons::icon(icons::EXTERNAL_OPEN, 15.0, pal.on_accent),
                    text("Open Meta Ads Manager").size(13).color(pal.on_accent),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            )
            .padding([9, 16])
            .style(move |_t, s| primary_btn(pal, s))
            .on_press(UiMsg::OpenExternalUrl("https://adsmanager.facebook.com".to_string())),
        ]
        .spacing(12),
    )]
    .spacing(14);

    pane_shell(pal, icons::ADVERTISE, "Advertise", "Meta Ads Manager integration", body)
}

fn pane_shell<'a>(
    pal: Palette,
    icon_bytes: &'static [u8],
    title: &'a str,
    subtitle: &'a str,
    body: impl Into<Element<'a, UiMsg>>,
) -> Element<'a, UiMsg> {
    let header = container(
        row![
            icons::icon(icon_bytes, 22.0, pal.accent),
            column![
                text(title).size(20).color(pal.text_primary),
                text(subtitle).size(12).color(pal.text_muted),
            ]
            .spacing(2),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([16, 24])
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_chrome)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });

    container(
        column![
            header,
            scrollable(
                container(container(body.into()).max_width(820.0).width(Length::Fill))
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .padding(24),
            )
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_app)),
        ..Default::default()
    })
    .into()
}

fn sidebar_shell<'a>(
    pal: Palette,
    title: &'a str,
    sub_bar: impl Into<Element<'a, UiMsg>>,
    content: impl Into<Element<'a, UiMsg>>,
) -> Element<'a, UiMsg> {
    container(
        column![
            container(text(title).size(22).color(pal.text_primary)).padding([14, 16]),
            container(sub_bar.into()).padding([0, 12]),
            content.into(),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_list)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

fn sidebar_shell_with_action<'a>(
    pal: Palette,
    title: &'a str,
    action: impl Into<Element<'a, UiMsg>>,
    sub_bar: impl Into<Element<'a, UiMsg>>,
    content: impl Into<Element<'a, UiMsg>>,
) -> Element<'a, UiMsg> {
    container(
        column![
            container(
                row![
                    text(title).size(22).color(pal.text_primary),
                    horizontal_space(),
                    action.into(),
                ]
                .align_y(Alignment::Center),
            )
            .padding([14, 16]),
            container(sub_bar.into()).padding([0, 12]),
            content.into(),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_list)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

fn empty_detail_stage<'a>(
    pal: Palette,
    icon_bytes: &'static [u8],
    title: &'a str,
    subtitle: &'a str,
    action: Option<(&'a str, UiMsg)>,
) -> Element<'a, UiMsg> {
    let mut center_col = column![
        container(icons::icon(icon_bytes, 40.0, pal.accent))
            .center_x(Length::Fixed(84.0))
            .center_y(Length::Fixed(84.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.accent_dim)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 42.0.into(),
                },
                ..Default::default()
            }),
        text(title)
            .size(24)
            .font(iced::Font {
                weight: iced::font::Weight::Medium,
                ..iced::Font::DEFAULT
            })
            .color(pal.text_primary),
        container(text(subtitle).size(13).color(pal.text_muted)).max_width(420.0),
    ]
    .align_x(Alignment::Center)
    .spacing(12);

    if let Some((btn_label, msg)) = action {
        center_col = center_col.push(
            button(text(btn_label).size(13).color(pal.on_accent))
                .padding([9, 20])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(msg),
        );
    }

    let footer = row![
        icons::icon(icons::LOCK, 12.0, pal.text_muted),
        text("End-to-end encrypted · Native Rust Desktop")
            .size(11)
            .color(pal.text_muted),
    ]
    .align_y(Alignment::Center)
    .spacing(6);

    container(
        column![
            iced::widget::vertical_space(),
            center_col.padding(24),
            iced::widget::vertical_space(),
            container(footer).padding([18, 0]),
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_app)),
        ..Default::default()
    })
    .into()
}

fn list_row_btn(pal: Palette, active: bool, status: button::Status) -> button::Style {
    let bg = if active {
        pal.bg_hover
    } else if matches!(status, button::Status::Hovered) {
        pal.bg_chrome
    } else {
        Color::TRANSPARENT
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.text_primary,
        border: Border {
            radius: 10.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn pill_toggle<'a>(
    pal: Palette,
    label: &'a str,
    active: bool,
    msg: UiMsg,
) -> Element<'a, UiMsg> {
    button(
        text(label)
            .size(12)
            .color(if active { pal.accent } else { pal.text_muted }),
    )
    .padding([4, 12])
    .style(move |_t, s| button::Style {
        background: Some(Background::Color(if active {
            pal.accent_dim
        } else if matches!(s, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        })),
        text_color: if active { pal.accent } else { pal.text_muted },
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 14.0.into(),
        },
        ..Default::default()
    })
    .on_press(msg)
    .into()
}

fn card<'a>(
    pal: Palette,
    title: &'a str,
    content: impl Into<Element<'a, UiMsg>>,
) -> Element<'a, UiMsg> {
    container(
        column![
            text(title).size(14).color(pal.accent),
            content.into(),
        ]
        .spacing(12),
    )
    .width(Length::Fill)
    .padding(18)
    .style(move |_| surface_card(pal))
    .into()
}

fn surface_card(pal: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(pal.bg_list)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    }
}

fn inner_surface(pal: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(pal.bg_card_inner)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn primary_btn(pal: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Color { a: 0.88, ..pal.accent },
        _ => pal.accent,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.on_accent,
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn subtle_btn(pal: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => pal.bg_hover,
        _ => pal.bg_chrome,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.text_primary,
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn input_style(pal: Palette, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(pal.bg_chrome),
        border: Border {
            color: if matches!(status, text_input::Status::Focused) {
                pal.accent
            } else {
                pal.border_subtle
            },
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text_primary,
        selection: pal.accent_dim,
    }
}
