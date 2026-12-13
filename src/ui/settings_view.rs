use crate::formatting;
use crate::types::{
    AccountKind, AppLockTimeout, AppSettings, AppTheme, DisappearingTimer, LinkPlatformMode,
    PaletteStyle, PrivacyAudience, QuickReply, SettingsSection, WallpaperPreset,
};
use crate::ui::app::{SettingToggle, SidebarTab, UiMsg};
use crate::ui::icons;
use crate::ui::palette::Palette;
use iced::widget::{
    button, column, container, horizontal_space, row, scrollable, text, text_input, toggler,
};
use iced::{Alignment, Background, Border, Color, Element, Length};
use std::path::Path;

fn section_icon(section: SettingsSection) -> &'static [u8] {
    match section {
        SettingsSection::MetaOne => icons::META_ONE,
        SettingsSection::BusinessTools => icons::STOREFRONT,
        SettingsSection::General => icons::LAPTOP,
        SettingsSection::Account => icons::KEY,
        SettingsSection::Privacy => icons::LOCK,
        SettingsSection::Chats => icons::CHATS,
        SettingsSection::VideoVoice => icons::VIDEO,
        SettingsSection::Notifications => icons::BELL,
        SettingsSection::KeyboardShortcuts => icons::KEYBOARD,
        SettingsSection::HelpAndFeedback => icons::HELP,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn view_settings_sidebar<'a>(
    pal: Palette,
    account_kind: &'a AccountKind,
    display_name: String,
    about_line: String,
    avatar: Element<'static, UiMsg>,
    search_query: &'a str,
    active_section: SettingsSection,
) -> Element<'a, UiMsg> {
    let search_bar = container(
        row![
            icons::icon(icons::SEARCH, 15.0, pal.text_muted),
            text_input("Search settings", search_query)
                .on_input(UiMsg::SettingsSearchChanged)
                .padding(8)
                .style(move |_theme, _status| text_input::Style {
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
        .padding([0, 12]),
    )
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_chrome)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 20.0.into(),
        },
        ..Default::default()
    });

    let profile_card = button(
        row![
            avatar,
            column![
                text(display_name).size(15).color(pal.text_primary),
                text(about_line).size(12).color(pal.text_muted),
            ]
            .spacing(3),
        ]
        .align_y(Alignment::Center)
        .spacing(14),
    )
    .width(Length::Fill)
    .padding([12, 14])
    .style(move |_theme, status| {
        let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        }
    })
    .on_press(UiMsg::SelectTab(SidebarTab::Profile));

    let q = search_query.trim().to_lowercase();
    let sections = SettingsSection::for_account(account_kind);
    let mut list = column![].spacing(2).padding([6, 10]);
    let mut matched_any = false;

    for section in sections {
        let title = section.title();
        let subtitle = section.subtitle();
        if !q.is_empty()
            && !title.to_lowercase().contains(&q)
            && !subtitle.to_lowercase().contains(&q)
        {
            continue;
        }
        matched_any = true;
        let is_active = section == active_section;
        let icon_color = if is_active { pal.accent } else { pal.text_muted };
        list = list.push(
            button(
                row![
                    icons::icon(section_icon(section), 19.0, icon_color),
                    column![
                        text(title).size(14).color(pal.text_primary),
                        text(subtitle).size(12).color(pal.text_muted),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                ]
                .align_y(Alignment::Center)
                .spacing(16),
            )
            .width(Length::Fill)
            .padding([11, 12])
            .style(move |_theme, status| {
                let bg = if is_active {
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
            })
            .on_press(UiMsg::SelectSettingsSection(section)),
        );
    }

    if !matched_any {
        list = list.push(
            container(
                column![
                    text("No matching settings").size(14).color(pal.text_primary),
                    text("Clear the filter to see all sections.").size(12).color(pal.text_muted),
                ]
                .spacing(4),
            )
            .padding([16, 12]),
        );
    }

    list = list.push(
        container(text(""))
            .width(Length::Fill)
            .height(1)
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.border_subtle)),
                ..Default::default()
            }),
    );

    list = list.push(
        button(
            row![
                icons::icon(icons::LOGOUT, 19.0, pal.danger),
                text("Log out").size(14).color(pal.danger),
            ]
            .align_y(Alignment::Center)
            .spacing(16),
        )
        .width(Length::Fill)
        .padding([12, 12])
        .style(move |_theme, status| {
            let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                pal.bg_hover
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: pal.danger,
                border: Border {
                    radius: 10.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        })
        .on_press(UiMsg::Logout),
    );

    container(
        column![
            container(text("Settings").size(22).color(pal.text_primary)).padding([14, 16]),
            container(search_bar).padding([0, 12]),
            container(profile_card).padding([6, 12]),
            scrollable(list).height(Length::Fill),
        ]
        .spacing(6),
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

#[allow(clippy::too_many_arguments)]
pub fn view_settings_detail<'a>(
    pal: Palette,
    section: SettingsSection,
    settings: &'a AppSettings,
    account_kind: &'a AccountKind,
    own_jid: Option<&'a str>,
    push_name: &'a str,
    data_dir: &'a Path,
    quick_replies: &'a [QuickReply],
    qr_shortcut_draft: &'a str,
    qr_message_draft: &'a str,
    app_lock_draft: &'a str,
    gif_api_key_draft: &'a str,
    blocklist: &'a [String],
    confirm_clear_all: bool,
    custom_bg_hex_draft: &'a str,
    input_devices: &'a [String],
    output_devices: &'a [String],
    own_username: Option<&'a str>,
    own_username_draft: &'a str,
    username_status: Option<&'a str>,
    privacy_disallow_draft: &'a str,
) -> Element<'a, UiMsg> {
    let account_badge = match account_kind {
        AccountKind::Business(_) => "WhatsApp Business",
        AccountKind::Personal => "WhatsApp Personal",
        AccountKind::Unknown => "Account not yet linked",
    };

    let header = container(
        row![
            icons::icon(section_icon(section), 22.0, pal.accent),
            column![
                text(section.title()).size(20).color(pal.text_primary),
                text(section.subtitle()).size(12).color(pal.text_muted),
            ]
            .spacing(2),
            horizontal_space(),
            container(text(account_badge).size(12).color(pal.accent))
                .padding([5, 10])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.accent_dim)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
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

    let body: Element<'a, UiMsg> = match section {
        SettingsSection::MetaOne => column![
            detail_card(
                pal,
                "Meta One for WhatsApp Business",
                column![
                    text("Meta Verified and premium business benefits are managed from your primary WhatsApp Business mobile app.")
                        .size(13)
                        .color(pal.text_primary),
                    text("Includes verified badge, multi-agent linked device seats, and custom wa.me business page.")
                        .size(12)
                        .color(pal.text_muted),
                    button(text("Open Business tools").size(13).color(pal.on_accent))
                        .padding([8, 16])
                        .style(move |_t, status| primary_btn(pal, status))
                        .on_press(UiMsg::SelectSettingsSection(SettingsSection::BusinessTools)),
                ]
                .spacing(12),
            ),
        ]
        .spacing(16)
        .into(),

        SettingsSection::BusinessTools => {
            let mut qr_list = column![].spacing(8);
            if quick_replies.is_empty() {
                qr_list = qr_list.push(
                    text("No quick replies saved yet. Add a shortcut like /thanks below to insert it into chats.")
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
                                    text(format!("/{}", qr.shortcut))
                                        .size(13)
                                        .color(pal.accent),
                                    text(qr.message.as_str())
                                        .size(13)
                                        .color(pal.text_primary),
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
                        .padding([10, 12])
                        .style(move |_| inner_surface(pal)),
                    );
                }
            }

            column![
                detail_card(
                    pal,
                    "Quick replies",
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
                            button(text("Save").size(13).color(pal.on_accent))
                                .padding([8, 16])
                                .style(move |_t, s| primary_btn(pal, s))
                                .on_press(UiMsg::SaveQuickReply),
                        ]
                        .spacing(8),
                        qr_list,
                    ]
                    .spacing(12),
                ),
                detail_card(
                    pal,
                    "Business profile & tools",
                    column![
                        info_row(
                            pal,
                            "Business description",
                            account_kind
                                .business_info()
                                .and_then(|b| b.description.as_deref())
                                .unwrap_or("Edit in Business tools tab"),
                        ),
                        button(text("Open full Business suite (Labels, Catalogue, Profile)").size(13).color(pal.on_accent))
                            .padding([8, 14])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SelectTab(SidebarTab::BusinessTools)),
                    ]
                    .spacing(10),
                ),
            ]
            .spacing(16)
            .into()
        }

        SettingsSection::General => column![
            detail_card(
                pal,
                "Startup and close",
                column![
                    toggle_row(
                        pal,
                        "Start WhatsApp at login",
                        "Writes or removes your OS login autostart entry immediately.",
                        settings.start_at_login,
                        SettingToggle::StartAtLogin,
                    ),
                    toggle_row(
                        pal,
                        "Minimize to System Tray on close",
                        "Hides to the OS tray with an unread badge instead of exiting, keeping messages and calls live at sub-1% CPU.",
                        settings.minimize_to_tray,
                        SettingToggle::MinimizeToTray,
                    ),
                    row![
                        button(text("Force App State Resync").size(12).color(pal.accent))
                            .padding([7, 14])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::ResyncAppState),
                        button(text("Sync Full History (90d)").size(12).color(pal.text_primary))
                            .padding([7, 14])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::RequestFullHistorySync),
                    ]
                    .spacing(8),
                ]
                .spacing(14),
            ),
            detail_card(
                pal,
                "Typing & Network Hygiene",
                column![
                    toggle_row(
                        pal,
                        "Replace text with emoji",
                        "Converts emoticons like :) and <3 into Unicode emoji on send.",
                        settings.replace_text_with_emoji,
                        SettingToggle::ReplaceTextWithEmoji,
                    ),
                    toggle_row(
                        pal,
                        "Enable remote GIF search",
                        "Disable this to keep 100% of outbound traffic strictly to WhatsApp servers.",
                        settings.tenor_gifs_enabled,
                        SettingToggle::TenorGifs,
                    ),
                    row![
                        text_input(
                            "Tenor v2 (AIza...) or Giphy API key (optional)",
                            gif_api_key_draft,
                        )
                        .secure(true)
                        .on_input(UiMsg::GifApiKeyDraftChanged)
                        .on_submit(UiMsg::SaveGifApiKey)
                        .padding(8)
                        .style(move |_t, s| input_style(pal, s)),
                        button(text("Save key").size(12).color(pal.on_accent))
                            .padding([8, 14])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SaveGifApiKey),
                    ]
                    .spacing(8),
                    row![
                        text_input(
                            "Offline voice STT binary path (e.g. whisper-cli, optional)",
                            &settings.whisper_cli_path,
                        )
                        .on_input(UiMsg::WhisperCliDraftChanged)
                        .on_submit(UiMsg::SaveWhisperCliPath)
                        .padding(8)
                        .style(move |_t, s| input_style(pal, s)),
                        button(text("Save STT").size(12).color(pal.on_accent))
                            .padding([8, 14])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SaveWhisperCliPath),
                    ]
                    .spacing(8),
                    info_row(pal, "Language", "System default (English)"),
                ]
                .spacing(14),
            ),
            detail_card(
                pal,
                "Linked Device Identity",
                column![
                    text("Choose how this companion reports itself in Linked Devices. View-once media: open on your primary phone (withheld from Web companions by WhatsApp).")
                        .size(12)
                        .color(pal.text_muted),
                    row(LinkPlatformMode::ALL.into_iter().map(|mode| {
                        choice_pill(
                            pal,
                            mode.label(),
                            settings.link_platform_mode == mode,
                            UiMsg::SetLinkPlatformMode(mode),
                        )
                    }))
                    .spacing(6)
                    .wrap(),
                ]
                .spacing(10),
            ),
        ]
        .spacing(16)
        .into(),

        SettingsSection::Account => {
            #[allow(unused_mut)]
            let mut acct_hdr = row![
                text(format!("{} blocked contact(s)", blocklist.len()))
                    .size(13)
                    .color(pal.text_muted),
                horizontal_space(),
                button(text("Refresh").size(12).color(pal.accent))
                    .padding([5, 10])
                    .style(move |_t, s| subtle_btn(pal, s))
                    .on_press(UiMsg::RefreshBlocklist),
            ]
            .align_y(Alignment::Center)
            .spacing(8);
            #[cfg(feature = "passkey")]
            {
                acct_hdr = acct_hdr.push(
                    button(text("Confirm Passkey").size(12).color(pal.accent))
                        .padding([5, 10])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::ConfirmPasskey),
                );
            }
            let mut blocked_col = column![acct_hdr].spacing(8);
            for bjid in blocklist {
                let j_clone = bjid.clone();
                blocked_col = blocked_col.push(
                    row![
                        text(formatting::format_jid_human(bjid))
                            .size(12)
                            .color(pal.text_primary),
                        horizontal_space(),
                        button(text("Unblock").size(11).color(pal.accent))
                            .padding([4, 9])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::SetBlockedContact(j_clone, false)),
                    ]
                    .align_y(Alignment::Center),
                );
            }

            column![
            detail_card(
                pal,
                "Security notifications",
                column![
                    toggle_row(
                        pal,
                        "Show security notifications on this computer",
                        "Shows a banner and alert when a contact's Signal encryption key changes.",
                        settings.security_notifications,
                        SettingToggle::SecurityNotifications,
                    ),
                ]
                .spacing(12),
            ),
            detail_card(
                pal,
                "Account info",
                column![
                    info_row(pal, "Account mode", account_badge),
                    info_row(
                        pal,
                        "Display name",
                        if push_name.is_empty() {
                            "Not linked yet"
                        } else {
                            push_name
                        },
                    ),
                    info_row(
                        pal,
                        "Linked Phone",
                        own_jid
                            .map(formatting::format_jid_human)
                            .unwrap_or_else(|| "Not linked yet".to_string()),
                    ),
                    info_row(pal, "Transport encryption", "Noise_XX + Signal Double Ratchet"),
                    info_row(
                        pal,
                        "WhatsApp @username",
                        own_username
                            .map(|u| format!("@{u}"))
                            .unwrap_or_else(|| "Not set".to_string()),
                    ),
                ]
                .spacing(10),
            ),
            detail_card(
                pal,
                "Username (@handle)",
                column![
                    text("Check availability or claim your WhatsApp username (synced via MEX).")
                        .size(12)
                        .color(pal.text_muted),
                    row![
                        text_input("Desired username (without @)", own_username_draft)
                            .on_input(UiMsg::OwnUsernameDraftChanged)
                            .on_submit(UiMsg::CheckOwnUsernameAvailability)
                            .padding(8)
                            .style(move |_t, s| input_style(pal, s)),
                        button(text("Check").size(12).color(pal.text_primary))
                            .padding([8, 12])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::CheckOwnUsernameAvailability),
                        button(text("Save @").size(12).color(pal.on_accent))
                            .padding([8, 12])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SetOwnUsername),
                    ]
                    .spacing(8),
                    if let Some(st) = username_status {
                        Element::from(text(st).size(12).color(pal.accent))
                    } else {
                        Element::from(text("").size(1))
                    },
                ]
                .spacing(8),
            ),
            detail_card(pal, "Blocked contacts", blocked_col),
        ]
        .spacing(16)
        .into()
        }

        SettingsSection::Privacy => {
            let timeout_row = row(AppLockTimeout::ALL.into_iter().map(|opt| {
                choice_pill(
                    pal,
                    opt.label(),
                    settings.app_lock_timeout == opt,
                    UiMsg::SetAppLockTimeout(opt),
                )
            }))
            .spacing(6);

            column![
            detail_card(
                pal,
                "Who can see my personal info (synced to WhatsApp servers)",
                column![
                    audience_picker(
                        pal,
                        "Last seen and online",
                        settings.last_seen,
                        UiMsg::SetLastSeen,
                    ),
                    audience_picker(
                        pal,
                        "Profile photo",
                        settings.profile_photo_visibility,
                        UiMsg::SetProfilePhotoVisibility,
                    ),
                    audience_picker(
                        pal,
                        "About",
                        settings.about_visibility,
                        UiMsg::SetAboutVisibility,
                    ),
                    audience_picker(
                        pal,
                        "Who can add me to groups",
                        settings.group_add_visibility,
                        UiMsg::SetGroupAddVisibility,
                    ),
                    toggle_row(
                        pal,
                        "Online status visible to Everyone",
                        "When turned off, Online visibility matches your Last Seen setting.",
                        settings.online_visibility_everyone,
                        SettingToggle::OnlineVisibilityEveryone,
                    ),
                    toggle_row(
                        pal,
                        "Read receipts",
                        "If turned off, you won't send or receive read receipts in 1:1 chats.",
                        settings.read_receipts,
                        SettingToggle::ReadReceipts,
                    ),
                    toggle_row(
                        pal,
                        "Silence unknown callers",
                        "Restrict incoming calls to known contacts (synced via WhatsApp Privacy IQ).",
                        settings.call_add_known_only,
                        SettingToggle::CallAddKnownOnly,
                    ),
                    toggle_row(
                        pal,
                        "Block unknown account messages",
                        "Enable anti-brigading message restriction to contacts only (synced).",
                        settings.messages_contacts_only,
                        SettingToggle::MessagesContactsOnly,
                    ),
                    toggle_row(
                        pal,
                        "Strict defense mode",
                        "Enable WhatsApp account defense protection against unknown high-volume senders.",
                        settings.defense_mode_enabled,
                        SettingToggle::DefenseMode,
                    ),
                    row![
                        text_input("Exclude phone/JID from Last Seen...", privacy_disallow_draft)
                            .on_input(UiMsg::PrivacyDisallowDraftChanged)
                            .on_submit(UiMsg::UpdatePrivacyDisallowed(true))
                            .padding(8)
                            .style(move |_t, s| input_style(pal, s)),
                        button(text("Exclude").size(11).color(pal.on_accent))
                            .padding([7, 11])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::UpdatePrivacyDisallowed(true)),
                        button(text("Allow").size(11).color(pal.text_primary))
                            .padding([7, 11])
                            .style(move |_t, s| subtle_btn(pal, s))
                            .on_press(UiMsg::UpdatePrivacyDisallowed(false)),
                    ]
                    .spacing(8),
                ]
                .spacing(14),
            ),
            detail_card(
                pal,
                "Disappearing messages & App lock",
                column![
                    timer_picker(pal, settings.disappearing_timer),
                    toggle_row(
                        pal,
                        "App lock",
                        "Require your local passcode after inactivity or when locking manually (Ctrl+L).",
                        settings.app_lock_enabled,
                        SettingToggle::AppLock,
                    ),
                    toggle_row(
                        pal,
                        "Disable link previews",
                        "Prevent WhatsApp from generating rich previews for URLs you send (synced across devices).",
                        settings.disable_link_previews,
                        SettingToggle::DisableLinkPreviews,
                    ),
                    toggle_row(
                        pal,
                        "Protect IP address in calls",
                        "Relay all VoIP calls through WhatsApp servers to hide your IP address (synced).",
                        settings.protect_ip_in_calls,
                        SettingToggle::ProtectIpInCalls,
                    ),
                    toggle_row(
                        pal,
                        "Hide locked chats",
                        "Hide locked chats from the main inbox list via WhatsApp Chat Lock settings (synced).",
                        settings.chat_lock_hide_chats,
                        SettingToggle::HideLockedChats,
                    ),
                    row![
                        text_input(
                            if settings.app_lock_hash.is_empty() {
                                "Set app lock passcode (min 4 chars)"
                            } else {
                                "Enter new passcode to replace existing"
                            },
                            app_lock_draft,
                        )
                        .secure(true)
                        .on_input(UiMsg::AppLockPasscodeDraftChanged)
                        .on_submit(UiMsg::SaveAppLockPasscode)
                        .padding(8)
                        .style(move |_t, s| input_style(pal, s)),
                        button(text("Set passcode").size(12).color(pal.on_accent))
                            .padding([8, 14])
                            .style(move |_t, s| primary_btn(pal, s))
                            .on_press(UiMsg::SaveAppLockPasscode),
                    ]
                    .spacing(8),
                    row![
                        text("Auto-lock timeout").size(13).color(pal.text_primary),
                        horizontal_space(),
                        timeout_row,
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                ]
                .spacing(14),
            ),
        ]
        .spacing(16)
        .into()
        }

        SettingsSection::Chats => {
            let theme_row = row![
                choice_pill(
                    pal,
                    "Dark",
                    settings.theme == AppTheme::Dark,
                    UiMsg::SetTheme(AppTheme::Dark),
                ),
                choice_pill(
                    pal,
                    "Light",
                    settings.theme == AppTheme::Light,
                    UiMsg::SetTheme(AppTheme::Light),
                ),
            ]
            .spacing(8);

            let style_row = row![
                choice_pill(
                    pal,
                    PaletteStyle::Refreshed.label(),
                    settings.palette_style == PaletteStyle::Refreshed,
                    UiMsg::SetPaletteStyle(PaletteStyle::Refreshed),
                ),
                choice_pill(
                    pal,
                    PaletteStyle::ClassicTeal.label(),
                    settings.palette_style == PaletteStyle::ClassicTeal,
                    UiMsg::SetPaletteStyle(PaletteStyle::ClassicTeal),
                ),
            ]
            .spacing(8);

            let wallpaper_row = row(WallpaperPreset::ALL.into_iter().map(|preset| {
                choice_pill(
                    pal,
                    preset.label(),
                    settings.wallpaper == preset,
                    UiMsg::SetWallpaper(preset),
                )
            }))
            .spacing(8);

            let clear_control: Element<'a, UiMsg> = if confirm_clear_all {
                row![
                    text("Clear all locally cached chats and messages?")
                        .size(13)
                        .color(pal.danger),
                    horizontal_space(),
                    button(text("Cancel").size(12).color(pal.text_muted))
                        .padding([6, 12])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::CancelClearAllChats),
                    button(text("Confirm clear").size(12).color(Color::WHITE))
                        .padding([6, 12])
                        .style(move |_t, _s| button::Style {
                            background: Some(Background::Color(pal.danger)),
                            text_color: Color::WHITE,
                            border: Border {
                                radius: 8.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .on_press(UiMsg::ConfirmClearAllChats),
                ]
                .align_y(Alignment::Center)
                .spacing(8)
                .into()
            } else {
                row![
                    column![
                        text("Local SQLite WAL cache").size(14).color(pal.text_primary),
                        text("Remove local message history from this computer only.")
                            .size(12)
                            .color(pal.text_muted),
                    ]
                    .spacing(2),
                    horizontal_space(),
                    button(text("Clear local history").size(12).color(pal.danger))
                        .padding([7, 14])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::RequestClearAllChats),
                ]
                .align_y(Alignment::Center)
                .spacing(12)
                .into()
            };

            column![
                detail_card(
                    pal,
                    "Theme & Wallpaper",
                    column![
                        row![
                            column![
                                text("Theme").size(14).color(pal.text_primary),
                                text("Switch between dark and light native surfaces.")
                                    .size(12)
                                    .color(pal.text_muted),
                            ]
                            .spacing(2),
                            horizontal_space(),
                            theme_row,
                        ]
                        .align_y(Alignment::Center),
                        row![
                            column![
                                text("Dark palette").size(14).color(pal.text_primary),
                                text("Switch between 2025 Charcoal refresh and Classic Teal.")
                                    .size(12)
                                    .color(pal.text_muted),
                            ]
                            .spacing(2),
                            horizontal_space(),
                            style_row,
                        ]
                        .align_y(Alignment::Center),
                        row![
                            column![
                                text("Chat wallpaper").size(14).color(pal.text_primary),
                                text("Applies to the active conversation canvas.")
                                    .size(12)
                                    .color(pal.text_muted),
                            ]
                            .spacing(2),
                            horizontal_space(),
                            wallpaper_row,
                        ]
                        .align_y(Alignment::Center),
                        toggle_row(
                            pal,
                            "WhatsApp doodle wallpaper",
                            "Render the cached 16-motif procedural GPU doodle behind conversations.",
                            settings.show_doodles,
                            SettingToggle::ShowDoodles,
                        ),
                        toggle_row(
                            pal,
                            "Reduced motion",
                            "Disable UI slide/fade animations and keep idle CPU strictly at 0%.",
                            settings.reduced_motion,
                            SettingToggle::ReducedMotion,
                        ),
                        toggle_row(
                            pal,
                            "24-hour time format",
                            "Display timestamps as 14:30 instead of 2:30 PM (synced via App State).",
                            settings.time_format_24h,
                            SettingToggle::TimeFormat24h,
                        ),
                        toggle_row(
                            pal,
                            "Keep chats archived",
                            "Archived chats stay archived when new messages arrive (synced via App State).",
                            settings.keep_chats_archived,
                            SettingToggle::KeepChatsArchived,
                        ),
                    ]
                    .spacing(14),
                ),
                detail_card(
                    pal,
                    "Custom Background (Image & Color)",
                    {
                        let has_img = !settings.custom_bg_path.trim().is_empty();
                        let dim_row = row([0u8, 20, 40, 60, 80].into_iter().map(|pct| {
                            choice_pill(
                                pal,
                                match pct {
                                    0 => "0%",
                                    20 => "20%",
                                    40 => "40%",
                                    60 => "60%",
                                    _ => "80%",
                                },
                                settings.custom_bg_dim == pct,
                                UiMsg::SetCustomBgDim(pct),
                            )
                        }))
                        .spacing(6);

                        let quick_swatches = row(
                            [
                                ("#0b141a", "Obsidian"),
                                ("#101828", "Deep Navy"),
                                ("#0f1f1a", "Pine"),
                                ("#1f1423", "Plum"),
                                ("#1f1916", "Espresso"),
                                ("#efeae2", "Sand"),
                            ]
                            .into_iter()
                            .map(|(hex, lbl)| {
                                let active = settings.custom_bg_color.eq_ignore_ascii_case(hex);
                                choice_pill(
                                    pal,
                                    lbl,
                                    active,
                                    UiMsg::SetCustomBgHexPreset(hex.to_string()),
                                )
                            }),
                        )
                        .spacing(6);

                        column![
                            row![
                                column![
                                    text("Custom background image").size(14).color(pal.text_primary),
                                    text(if has_img {
                                        "Custom wallpaper active (auto-scaled to max 1920px, Cover fit)."
                                    } else {
                                        "Recommended: 1920x1080 landscape, 1080x1920 portrait, or 1600x1600 square (PNG/JPG/WebP)."
                                    })
                                    .size(11)
                                    .color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                                button(text("Choose image...").size(12).color(pal.on_accent))
                                    .padding([7, 14])
                                    .style(move |_t, s| primary_btn(pal, s))
                                    .on_press(UiMsg::PickCustomWallpaper),
                                if has_img {
                                    Element::from(
                                        button(text("Remove").size(12).color(pal.danger))
                                            .padding([7, 12])
                                            .style(move |_t, s| subtle_btn(pal, s))
                                            .on_press(UiMsg::ClearCustomWallpaper),
                                    )
                                } else {
                                    Element::from(text(""))
                                },
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                            row![
                                column![
                                    text("Background dimming").size(13).color(pal.text_primary),
                                    text("Darken custom image so message bubbles remain crisp.")
                                        .size(11)
                                        .color(pal.text_muted),
                                ]
                                .spacing(2),
                                horizontal_space(),
                                dim_row,
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                            row![
                                text("Quick solid colors").size(13).color(pal.text_primary),
                                horizontal_space(),
                                quick_swatches,
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                            row![
                                text_input("Custom #RRGGBB hex (e.g. #101820)", custom_bg_hex_draft)
                                    .on_input(UiMsg::CustomBgHexChanged)
                                    .on_submit(UiMsg::ApplyCustomBgHex)
                                    .padding(8)
                                    .width(Length::Fill)
                                    .style(move |_t, s| input_style(pal, s)),
                                button(text("Apply color").size(12).color(pal.on_accent))
                                    .padding([8, 14])
                                    .style(move |_t, s| primary_btn(pal, s))
                                    .on_press(UiMsg::ApplyCustomBgHex),
                                button(text("Reset").size(12).color(pal.text_muted))
                                    .padding([8, 12])
                                    .style(move |_t, s| subtle_btn(pal, s))
                                    .on_press(UiMsg::ClearCustomBgHex),
                            ]
                            .spacing(8),
                        ]
                        .spacing(12)
                    },
                ),
                detail_card(
                    pal,
                    "Chat settings & Media auto-download",
                    column![
                        toggle_row(
                            pal,
                            "Enter is send",
                            "Press Enter to send messages immediately.",
                            settings.enter_is_send,
                            SettingToggle::EnterIsSend,
                        ),
                        toggle_row(
                            pal,
                            "Auto-download photos",
                            "Download incoming images into the bounded local preview cache.",
                            settings.auto_download_photos,
                            SettingToggle::AutoDownloadPhotos,
                        ),
                        toggle_row(
                            pal,
                            "Auto-download documents",
                            "Download incoming PDFs and files so Open works immediately.",
                            settings.auto_download_documents,
                            SettingToggle::AutoDownloadDocuments,
                        ),
                        toggle_row(
                            pal,
                            "Auto-download audio",
                            "Download incoming voice notes and audio clips automatically.",
                            settings.auto_download_audio,
                            SettingToggle::AutoDownloadAudio,
                        ),
                        toggle_row(
                            pal,
                            "Auto-download videos",
                            "Keep off to save disk space and RAM on large clips.",
                            settings.auto_download_videos,
                            SettingToggle::AutoDownloadVideos,
                        ),
                        clear_control,
                    ]
                    .spacing(14),
                ),
            ]
            .spacing(16)
            .into()
        }

        SettingsSection::VideoVoice => {
            let mut mic_col = column![
                button(
                    text(if settings.audio_input_device.is_empty() {
                        "System Default Microphone (Active)"
                    } else {
                        "System Default Microphone"
                    })
                    .size(12)
                    .color(if settings.audio_input_device.is_empty() {
                        pal.on_accent
                    } else {
                        pal.text_primary
                    }),
                )
                .padding([6, 12])
                .style(move |_t, s| {
                    if settings.audio_input_device.is_empty() {
                        primary_btn(pal, s)
                    } else {
                        subtle_btn(pal, s)
                    }
                })
                .on_press(UiMsg::SelectAudioInput(String::new())),
            ]
            .spacing(6);
            for dev in input_devices {
                let selected = settings.audio_input_device == *dev;
                let name_clone = dev.clone();
                mic_col = mic_col.push(
                    button(
                        text(dev)
                            .size(12)
                            .color(if selected { pal.on_accent } else { pal.text_primary }),
                    )
                    .padding([6, 12])
                    .style(move |_t, s| if selected { primary_btn(pal, s) } else { subtle_btn(pal, s) })
                    .on_press(UiMsg::SelectAudioInput(name_clone)),
                );
            }

            let mut spk_col = column![
                button(
                    text(if settings.audio_output_device.is_empty() {
                        "System Default Speaker (Active)"
                    } else {
                        "System Default Speaker"
                    })
                    .size(12)
                    .color(if settings.audio_output_device.is_empty() {
                        pal.on_accent
                    } else {
                        pal.text_primary
                    }),
                )
                .padding([6, 12])
                .style(move |_t, s| {
                    if settings.audio_output_device.is_empty() {
                        primary_btn(pal, s)
                    } else {
                        subtle_btn(pal, s)
                    }
                })
                .on_press(UiMsg::SelectAudioOutput(String::new())),
            ]
            .spacing(6);
            for dev in output_devices {
                let selected = settings.audio_output_device == *dev;
                let name_clone = dev.clone();
                spk_col = spk_col.push(
                    button(
                        text(dev)
                            .size(12)
                            .color(if selected { pal.on_accent } else { pal.text_primary }),
                    )
                    .padding([6, 12])
                    .style(move |_t, s| if selected { primary_btn(pal, s) } else { subtle_btn(pal, s) })
                    .on_press(UiMsg::SelectAudioOutput(name_clone)),
                );
            }

            column![
                detail_card(
                    pal,
                    "Audio Devices (Native cpal, Zero ffmpeg)",
                    column![
                        text("Microphone input").size(12).color(pal.text_muted),
                        mic_col,
                        text("Speaker output").size(12).color(pal.text_muted),
                        spk_col,
                        row![
                            button(text("Refresh devices").size(12).color(pal.text_primary))
                                .padding([7, 14])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::RefreshAudioDevices),
                            button(text("Test WhatsApp chime").size(12).color(pal.on_accent))
                                .padding([7, 14])
                                .style(move |_t, s| primary_btn(pal, s))
                                .on_press(UiMsg::TestAudioChime),
                        ]
                        .spacing(8),
                    ]
                    .spacing(10),
                ),
                detail_card(
                    pal,
                    "Voice & Group Calling (Pure-Rust VoIP)",
                    column![
                        info_row(pal, "Live 1:1 & Group Voice Calls", "Active (Pure-Rust MLOW E2EE + cpal WASAPI/CoreAudio/ALSA)"),
                        info_row(pal, "Voice Note Recording & Player", "100% Pure-Rust cpal + Ogg/Opus (no ffmpeg required)"),
                        info_row(pal, "Call Links", "Active (Create & join shareable https://call.whatsapp.com links)"),
                        row![
                            button(text("Open Calls Hub").size(13).color(pal.on_accent))
                                .padding([8, 16])
                                .style(move |_t, s| primary_btn(pal, s))
                                .on_press(UiMsg::SelectTab(SidebarTab::Calls)),
                            button(text("Create Voice Call Link").size(13).color(pal.accent))
                                .padding([8, 16])
                                .style(move |_t, s| subtle_btn(pal, s))
                                .on_press(UiMsg::CreateCallLink(false)),
                        ]
                        .spacing(10),
                    ]
                    .spacing(12),
                ),
            ]
            .spacing(16)
            .into()
        }

        SettingsSection::Notifications => column![
            detail_card(
                pal,
                "Messages, groups, calls, sounds (native OS alerts)",
                column![
                    toggle_row(
                        pal,
                        "Message notifications",
                        "Show native OS desktop alerts for incoming direct messages.",
                        settings.notify_messages,
                        SettingToggle::NotifyMessages,
                    ),
                    toggle_row(
                        pal,
                        "Group notifications",
                        "Show native OS alerts for incoming group messages.",
                        settings.notify_groups,
                        SettingToggle::NotifyGroups,
                    ),
                    toggle_row(
                        pal,
                        "Call alerts",
                        "Show desktop alert on incoming voice and video calls.",
                        settings.notify_calls,
                        SettingToggle::NotifyCalls,
                    ),
                    toggle_row(
                        pal,
                        "Show message previews",
                        "Display sender name and message preview inside desktop alerts.",
                        settings.notify_previews,
                        SettingToggle::NotifyPreviews,
                    ),
                    toggle_row(
                        pal,
                        "Reaction notifications",
                        "Notify when someone reacts to your messages.",
                        settings.notify_reactions,
                        SettingToggle::NotifyReactions,
                    ),
                    toggle_row(
                        pal,
                        "Incoming sounds",
                        "Play native system tone on received messages.",
                        settings.incoming_sounds,
                        SettingToggle::IncomingSounds,
                    ),
                    toggle_row(
                        pal,
                        "Outgoing sounds",
                        "Play subtle system tone when sending messages.",
                        settings.outgoing_sounds,
                        SettingToggle::OutgoingSounds,
                    ),
                    button(text("Send test notification").size(12).color(pal.accent))
                        .padding([7, 14])
                        .style(move |_t, s| subtle_btn(pal, s))
                        .on_press(UiMsg::SendTestNotification),
                ]
                .spacing(14),
            ),
        ]
        .spacing(16)
        .into(),

        SettingsSection::KeyboardShortcuts => {
            let shortcuts = [
                ("Up Arrow (empty composer)", "Edit your last sent message"),
                ("Ctrl + Tab / Ctrl + Shift + Tab", "Cycle next / previous chat"),
                ("Ctrl + V (with screenshot)", "Paste clipboard image into Media Composer"),
                ("Ctrl + B / Ctrl + I / Ctrl + S", "Format selection *bold*, _italic_, ~strike~"),
                ("Ctrl + Shift + M", "Mute / unmute active chat"),
                ("Ctrl + Shift + E", "Archive / unarchive active chat"),
                ("Ctrl + Shift + P", "Pin / unpin active chat"),
                ("Ctrl + N", "New chat"),
                ("Ctrl + F", "Search in active chat (Right drawer)"),
                ("Ctrl + K", "Toggle global message search"),
                ("Ctrl + ,", "Open Settings"),
                ("Ctrl + L", "Lock WhatsApp immediately"),
                ("Ctrl + Shift + U", "Mark all chats as read"),
                ("Ctrl + Shift + B", "Toggle Privacy Blur"),
                ("Shift + Enter", "Insert newline in message composer"),
                ("Esc", "Close overlay, drawer, modal, or lightbox"),
                ("Enter", "Send message (when Enter is send is enabled)"),
            ];
            let mut list = column![].spacing(10);
            for (keys, desc) in shortcuts {
                list = list.push(
                    row![
                        text(desc).size(13).color(pal.text_primary),
                        horizontal_space(),
                        container(text(keys).size(12).color(pal.text_primary))
                            .padding([4, 10])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.bg_card_inner)),
                                border: Border {
                                    color: pal.border_subtle,
                                    width: 1.0,
                                    radius: 6.0.into(),
                                },
                                ..Default::default()
                            }),
                    ]
                    .align_y(Alignment::Center),
                );
            }
            column![detail_card(pal, "Quick actions", list)]
                .spacing(16)
                .into()
        }

        SettingsSection::HelpAndFeedback => column![
            detail_card(
                pal,
                "Runtime & Privacy",
                column![
                    info_row(pal, "Application", "RustWisp v1.0.0"),
                    info_row(pal, "Renderer", "Pure native Rust (iced 0.13 + wgpu + cached GPU canvas, zero WebView2)"),
                    info_row(pal, "OS Alerts", "Native Win32 MessageBeep / ShellExecuteW + CREATE_NO_WINDOW (zero flashes)"),
                    info_row(pal, "Telemetry", "Disabled and removed (zero analytics, zero metrics)"),
                    info_row(pal, "SQLite cache cap", "4 MiB page cache, mmap disabled (WAL mode)"),
                    info_row(
                        pal,
                        "Local data folder",
                        data_dir.to_string_lossy().into_owned(),
                    ),
                ]
                .spacing(10),
            ),
            detail_card(
                pal,
                "Help centre & Privacy policy",
                column![
                    text("All WhatsApp messages stay end-to-end encrypted directly between your machine and WhatsApp servers via whatsapp-rust.")
                        .size(13)
                        .color(pal.text_primary),
                    text("Media previews and settings are stored strictly on your local drive inside the data folder above.")
                        .size(12)
                        .color(pal.text_muted),
                ]
                .spacing(8),
            ),
        ]
        .spacing(16)
        .into(),
    };

    container(
        column![
            header,
            scrollable(
                container(container(body).max_width(760.0).width(Length::Fill))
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

fn detail_card<'a>(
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
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_list)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn toggle_row<'a>(
    pal: Palette,
    title: &'a str,
    desc: &'a str,
    checked: bool,
    kind: SettingToggle,
) -> Element<'a, UiMsg> {
    row![
        column![
            text(title).size(14).color(pal.text_primary),
            text(desc).size(12).color(pal.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        toggler(checked)
            .on_toggle(move |val| UiMsg::ToggleSetting(kind, val))
            .size(20.0),
    ]
    .align_y(Alignment::Center)
    .spacing(14)
    .into()
}

fn info_row<'a>(
    pal: Palette,
    label: &'a str,
    value: impl Into<String>,
) -> Element<'a, UiMsg> {
    row![
        text(label).size(13).color(pal.text_muted),
        horizontal_space(),
        text(value.into()).size(13).color(pal.text_primary),
    ]
    .align_y(Alignment::Center)
    .spacing(12)
    .into()
}

fn audience_picker<'a>(
    pal: Palette,
    label: &'a str,
    current: PrivacyAudience,
    on_select: fn(PrivacyAudience) -> UiMsg,
) -> Element<'a, UiMsg> {
    let pills = row(PrivacyAudience::ALL.into_iter().map(|opt| {
        choice_pill(pal, opt.label(), opt == current, on_select(opt))
    }))
    .spacing(6);

    row![
        text(label).size(14).color(pal.text_primary),
        horizontal_space(),
        pills,
    ]
    .align_y(Alignment::Center)
    .spacing(12)
    .into()
}

fn timer_picker<'a>(pal: Palette, current: DisappearingTimer) -> Element<'a, UiMsg> {
    let pills = row(DisappearingTimer::ALL.into_iter().map(|opt| {
        choice_pill(
            pal,
            opt.label(),
            opt == current,
            UiMsg::SetDisappearingTimer(opt),
        )
    }))
    .spacing(6);

    row![
        column![
            text("Default message timer").size(14).color(pal.text_primary),
            text("Start new chats with disappearing messages.")
                .size(12)
                .color(pal.text_muted),
        ]
        .spacing(2),
        horizontal_space(),
        pills,
    ]
    .align_y(Alignment::Center)
    .spacing(12)
    .into()
}

fn choice_pill<'a>(
    pal: Palette,
    label: &'a str,
    is_active: bool,
    msg: UiMsg,
) -> Element<'a, UiMsg> {
    button(
        text(label)
            .size(12)
            .color(if is_active { pal.accent } else { pal.text_muted }),
    )
    .padding([5, 11])
    .style(move |_t, status| {
        let bg = if is_active {
            pal.accent_dim
        } else if matches!(status, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if is_active { pal.accent } else { pal.text_muted },
            border: Border {
                color: if is_active { pal.accent } else { pal.border_subtle },
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }
    })
    .on_press(msg)
    .into()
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
        button::Status::Hovered | button::Status::Pressed => Color {
            a: 0.88,
            ..pal.accent
        },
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
