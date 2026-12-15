//! 2-Column Split-Pane Settings View matching GitHub RustWisp (`settings_view.rs`) 1:1.
//! Left sidebar (~380px): search bar, profile card, 10 `SettingsSection` rows, Log out.
//! Right detail canvas: header bar + centered flat `detail_card` blocks with native toggle switches.

use crate::audio_engine::{self, AudioCue};
use crate::formatting;
use crate::media_cache;
use crate::os_integration;
use crate::types::{
    AccountKind, AppLockTimeout, AppTheme, DisappearingTimer, LinkPlatformMode, PaletteStyle,
    PrivacyAudience, SettingsSection, WallpaperPreset,
};
use crate::ui::app::{SidebarTab, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::theme::Palette;
use crate::wa_bridge::{PrivacySettingField, WaCommand};
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, ObjectFit, SharedString, Styled, StyledImage,
    Window, div, img, prelude::*, px, rgb, svg,
};

fn section_icon(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::MetaOne => "icons/meta_one.svg",
        SettingsSection::BusinessTools => "icons/business.svg",
        SettingsSection::General => "icons/laptop.svg",
        SettingsSection::Account => "icons/key.svg",
        SettingsSection::Privacy => "icons/lock.svg",
        SettingsSection::Chats => "icons/chats.svg",
        SettingsSection::VideoVoice => "icons/video.svg",
        SettingsSection::Notifications => "icons/bell.svg",
        SettingsSection::KeyboardShortcuts => "icons/keyboard.svg",
        SettingsSection::HelpAndFeedback => "icons/help.svg",
    }
}

pub fn render_settings_view(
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
        .child(render_settings_sidebar(app, pal, cx))
        .child(render_settings_detail(app, pal, cx))
        .into_any_element();

    canvas_fx::fade_in_panel("settings_view_anim", view, 140, app.settings.reduced_motion)
}

fn render_settings_sidebar(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let display_name = if app.own_push_name.trim().is_empty() {
        app.account_registry.active().label.clone()
    } else {
        app.own_push_name.clone()
    };
    let about_line = app
        .own_jid
        .as_deref()
        .and_then(|j| app.user_about_by_jid.get(j).cloned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| match &app.account_kind {
            AccountKind::Business(_) => "WhatsApp Business account".to_string(),
            AccountKind::Personal => "Hey there! I am using WhatsApp.".to_string(),
            AccountKind::Unknown => "Account not yet linked".to_string(),
        });
    let my_initial = display_name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "M".to_string());
    let own_av = app
        .own_jid
        .as_deref()
        .and_then(|j| app.lookup_avatar(j))
        .or_else(|| app.lookup_avatar("me"));

    let avatar_el: AnyElement = if let Some(h) = own_av {
        img(h)
            .w(px(52.0))
            .h(px(52.0))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        div()
            .w(px(52.0))
            .h(px(52.0))
            .rounded_full()
            .bg(pal.bg_hover)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(18.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(pal.text_secondary)
            .child(my_initial)
            .into_any_element()
    };

    let search_bar = div().px(px(12.0)).child(
        div()
            .flex()
            .flex_row()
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
                    .size(px(15.0))
                    .text_color(pal.text_muted),
            )
            .child(div().flex_1().child(app.settings_search_input.clone())),
    );

    let profile_card = div().px(px(12.0)).child(
        div()
            .id("settings_profile_card")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(12.0))
            .bg(pal.bg_chrome)
            .border_1()
            .border_color(pal.border_hairline)
            .cursor_pointer()
            .hover(|s| s.bg(pal.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.active_tab = SidebarTab::Profile;
                cx.notify();
            }))
            .child(avatar_el)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_hidden()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .truncate()
                            .child(display_name),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.text_muted)
                            .truncate()
                            .child(about_line),
                    ),
            ),
    );

    let q = app
        .settings_search_input
        .read(cx)
        .value()
        .trim()
        .to_lowercase();

    let mut sections = vec![SettingsSection::MetaOne];
    if app.account_kind.is_business() {
        sections.push(SettingsSection::BusinessTools);
    }
    sections.extend(SettingsSection::for_account(&AccountKind::Personal));

    let mut list = div()
        .id("settings_nav_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(2.0));

    let mut matched_any = false;
    for section in sections {
        let title = if section == SettingsSection::MetaOne {
            "Accounts & Meta One"
        } else {
            section.title()
        };
        let subtitle = if section == SettingsSection::MetaOne {
            "Multi-account switcher & Meta One"
        } else {
            section.subtitle()
        };
        if !q.is_empty()
            && !title.to_lowercase().contains(&q)
            && !subtitle.to_lowercase().contains(&q)
        {
            continue;
        }
        matched_any = true;
        let is_active = app.active_settings_section == section;
        let icon_color = if is_active {
            pal.accent
        } else {
            pal.text_muted
        };
        list = list.child(
            div()
                .id(SharedString::from(format!("set_sec_{:?}", section)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(16.0))
                .px(px(12.0))
                .py(px(11.0))
                .rounded(px(10.0))
                .bg(if is_active { pal.bg_hover } else { pal.bg_list })
                .cursor_pointer()
                .hover(|s| {
                    s.bg(if is_active {
                        pal.bg_hover
                    } else {
                        pal.bg_chrome
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_settings_section = section;
                    this.confirm_clear_all_chats = false;
                    if section == SettingsSection::Account || section == SettingsSection::Privacy {
                        this.send_cmd(WaCommand::FetchBlocklist);
                        this.send_cmd(WaCommand::FetchOwnUsername);
                    }
                    cx.notify();
                }))
                .child(
                    svg()
                        .path(section_icon(section))
                        .size(px(19.0))
                        .text_color(icon_color),
                )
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
                                .font_weight(if is_active {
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
                                .child(subtitle),
                        ),
                ),
        );
    }

    if !matched_any {
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .px(px(12.0))
                .py(px(16.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_primary)
                        .child("No matching settings"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Clear the search filter to see all sections."),
                ),
        );
    }

    list = list
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(6.0))
                .bg(pal.border_hairline),
        )
        .child(
            div()
                .id("settings_sidebar_logout")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(16.0))
                .px(px(12.0))
                .py(px(12.0))
                .rounded(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(cx.listener(|this, _, _, _| {
                    this.send_cmd(WaCommand::Logout);
                }))
                .child(
                    svg()
                        .path("icons/logout.svg")
                        .size(px(19.0))
                        .text_color(pal.danger),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(pal.danger)
                        .child("Log out"),
                ),
        );

    div()
        .flex()
        .flex_col()
        .w(px(380.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .gap(px(6.0))
        .child(
            div()
                .px(px(16.0))
                .pt(px(14.0))
                .pb(px(6.0))
                .text_size(px(22.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.text_primary)
                .child("Settings"),
        )
        .child(search_bar)
        .child(profile_card)
        .child(list)
        .into_any_element()
}

fn render_settings_detail(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let section = app.active_settings_section;
    let account_badge = match &app.account_kind {
        AccountKind::Business(_) => "WhatsApp Business",
        AccountKind::Personal => "WhatsApp Personal",
        AccountKind::Unknown => "Account not yet linked",
    };

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(24.0))
        .py(px(16.0))
        .bg(pal.bg_chrome)
        .border_b_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    svg()
                        .path(section_icon(section))
                        .size(px(22.0))
                        .text_color(pal.accent),
                )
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
                                .child(if section == SettingsSection::MetaOne {
                                    "Accounts & Meta One"
                                } else {
                                    section.title()
                                }),
                        )
                        .child(div().text_size(px(12.0)).text_color(pal.text_muted).child(
                            if section == SettingsSection::MetaOne {
                                "Switch between Personal & Business sessions or manage Meta One"
                            } else {
                                section.subtitle()
                            },
                        )),
                ),
        )
        .child(
            div()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(pal.accent_dim)
                .border_1()
                .border_color(pal.border_hairline)
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(pal.accent)
                .child(account_badge),
        );

    let body: AnyElement = match section {
        SettingsSection::MetaOne => render_section_meta_one(app, pal, cx),
        SettingsSection::BusinessTools => render_section_business_tools(app, pal, cx),
        SettingsSection::General => render_section_general(app, pal, cx),
        SettingsSection::Account => render_section_account(app, account_badge, pal, cx),
        SettingsSection::Privacy => render_section_privacy(app, pal, cx),
        SettingsSection::Chats => render_section_chats(app, pal, cx),
        SettingsSection::VideoVoice => render_section_video_voice(app, pal, cx),
        SettingsSection::Notifications => render_section_notifications(app, pal, cx),
        SettingsSection::KeyboardShortcuts => render_section_shortcuts(pal),
        SettingsSection::HelpAndFeedback => render_section_help(app, pal, cx),
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .bg(pal.bg_app)
        .child(header)
        .child(
            div()
                .id("settings_detail_scroll")
                .flex()
                .flex_col()
                .flex_1()
                .overflow_y_scroll()
                .items_center()
                .p(px(24.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(760.0))
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(body),
                ),
        )
        .into_any_element()
}

fn render_section_meta_one(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut acc_list = div().flex().flex_col().gap(px(8.0));
    let total_accounts = app.account_registry.accounts.len();
    for acc in &app.account_registry.accounts {
        let is_active = acc.id == app.account_registry.active_id;
        let id_switch = acc.id.clone();
        let id_remove = acc.id.clone();
        let badge = if acc.is_business {
            "Business"
        } else {
            "Personal"
        };
        let sub = if acc.phone_hint.is_empty() {
            badge.to_string()
        } else {
            format!("{badge} · {}", acc.phone_hint)
        };
        acc_list = acc_list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(10.0))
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
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(acc.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_muted)
                                .child(sub),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(if is_active {
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.accent)
                                .child("Active")
                                .into_any_element()
                        } else {
                            primary_btn(
                                SharedString::from(format!("set_sw_{}", acc.id)),
                                "Switch",
                                pal,
                                cx.listener(move |this, _, window, cx| {
                                    this.switch_account(&id_switch, window, cx);
                                }),
                            )
                        })
                        .when(total_accounts > 1, |d| {
                            d.child(subtle_danger_btn(
                                SharedString::from(format!("set_rm_{}", acc.id)),
                                "Remove",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    this.account_registry
                                        .remove_account(&this.root_data_dir, &id_remove);
                                    cx.notify();
                                }),
                            ))
                        }),
                ),
        );
    }

    let accounts_card = detail_card(
        "WhatsApp Accounts (Multi-Account Switcher)",
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.text_muted)
                    .child("Run isolated Personal and Business WhatsApp accounts inside one native RustWisp instance."),
            )
            .child(acc_list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(input_wrap(app.new_account_input.clone(), pal))
                    .child(primary_btn(
                        "set_add_account",
                        "+ Add Account",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let label = this.new_account_input.read(cx).value().trim().to_string();
                            let n = this.account_registry.accounts.len() + 1;
                            let lbl = if label.is_empty() {
                                format!("Account {n}")
                            } else {
                                label
                            };
                            this.account_registry.add_account(&this.root_data_dir, lbl);
                            this.new_account_input.update(cx, |i, cx| i.clear(cx));
                            cx.notify();
                        }),
                    ))
                    .child(subtle_btn(
                        "set_open_switcher_pop",
                        "Quick Switcher",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.show_account_switcher = true;
                            cx.notify();
                        }),
                    )),
            ),
        pal,
    );

    let meta_one_card = detail_card(
        "Meta One for WhatsApp Business",
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(pal.text_primary)
                    .child("Meta Verified and premium business benefits are managed from your primary WhatsApp Business mobile app."),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.text_muted)
                    .child("Includes verified badge, multi-agent linked device seats, and custom wa.me business page."),
            )
            .child(
                div().flex().gap(px(8.0)).child(primary_btn(
                    "meta_open_biz",
                    "Open Business tools",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = SidebarTab::BusinessTools;
                        cx.notify();
                    }),
                )),
            ),
        pal,
    );

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(accounts_card)
        .child(meta_one_card)
        .into_any_element()
}

fn render_section_business_tools(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut qr_list = div().flex().flex_col().w_full().min_w_0().gap(px(8.0));
    if app.quick_replies.is_empty() {
        qr_list = qr_list.child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_muted)
                .child("No quick replies saved yet. Add a shortcut like /thanks below to insert it into chats."),
        );
    } else {
        for (ix, qr) in app.quick_replies.iter().enumerate() {
            let qr_id = qr.id.clone();
            let sc = qr.shortcut.clone();
            let msg_val = qr.message.clone();
            qr_list = qr_list.child(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_normal()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.accent)
                                    .child(format!("/{}", qr.shortcut.trim_start_matches('/'))),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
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
                                SharedString::from(format!("set_qr_ins_{ix}")),
                                "Insert",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    this.composer_input
                                        .update(cx, |i, cx| i.set_value(msg_val.clone(), cx));
                                    this.active_tab = SidebarTab::Chats;
                                    cx.notify();
                                }),
                            ))
                            .child(subtle_danger_btn(
                                SharedString::from(format!("set_qr_del_{ix}")),
                                "Delete",
                                pal,
                                cx.listener(move |this, _, _, cx| {
                                    let _ = this.store.delete_quick_reply(&sc);
                                    this.quick_replies.retain(|r| r.shortcut != sc);
                                    this.send_cmd(WaCommand::DeleteQuickReply {
                                        id: qr_id.clone(),
                                    });
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }
    }

    let desc = app
        .account_kind
        .business_info()
        .and_then(|b| b.description.as_deref())
        .unwrap_or("Edit in Business tools tab");

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Quick replies",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(px(180.0))
                                .child(input_wrap(app.qr_shortcut_input.clone(), pal)),
                        )
                        .child(input_wrap(app.qr_message_input.clone(), pal))
                        .child(primary_btn(
                            "set_qr_save",
                            "Save",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let sc = this
                                    .qr_shortcut_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .trim_start_matches('/')
                                    .to_string();
                                let msg = this.qr_message_input.read(cx).value().trim().to_string();
                                if !sc.is_empty() && !msg.is_empty() {
                                    let id = format!("qr_{}", crate::ui::app::now_ms());
                                    let _ = this.store.upsert_quick_reply(&id, &sc, &msg);
                                    this.quick_replies = this.store.list_quick_replies();
                                    this.send_cmd(WaCommand::UpsertQuickReply {
                                        id,
                                        shortcut: sc,
                                        message: msg,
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
        .child(detail_card(
            "Business profile & tools",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(info_row("Business description", desc, pal))
                .child(div().flex().child(primary_btn(
                    "set_open_biz_suite",
                    "Open full Business suite (Labels, Catalogue, CRM, Profile)",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = SidebarTab::BusinessTools;
                        cx.notify();
                    }),
                ))),
            pal,
        ))
        .into_any_element()
}

fn render_section_general(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut link_modes = div().flex().flex_wrap().gap(px(6.0));
    for mode in LinkPlatformMode::ALL {
        link_modes = link_modes.child(choice_chip(
            SharedString::from(format!("lpm_{}", mode.as_str())),
            mode.label(),
            app.settings.link_platform_mode == mode,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.link_platform_mode = mode;
                let _ = this.store.save_setting("link_platform_mode", mode.as_str());
                this.send_cmd(WaCommand::SetLinkPlatformMode(mode));
                cx.notify();
            }),
        ));
    }

    let mut lock_timeouts = div().flex().flex_wrap().gap(px(6.0));
    for opt in AppLockTimeout::ALL {
        lock_timeouts = lock_timeouts.child(choice_chip(
            SharedString::from(format!("gen_lock_t_{}", opt.as_str())),
            opt.label(),
            app.settings.app_lock_timeout == opt,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.app_lock_timeout = opt;
                let _ = this.store.save_setting("app_lock_timeout", opt.as_str());
                cx.notify();
            }),
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Startup and close",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(toggle_switch_row(
                    "gen_start_login",
                    "Start RustWisp at login",
                    "Writes or removes your OS login autostart entry immediately.",
                    app.settings.start_at_login,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.start_at_login = !this.settings.start_at_login;
                        let _ = this.store.save_setting(
                            "start_at_login",
                            if this.settings.start_at_login { "1" } else { "0" },
                        );
                        let _ = os_integration::set_start_at_login(this.settings.start_at_login);
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "gen_min_tray",
                    "Minimize to System Tray on close",
                    "Hides to the OS tray with an unread badge instead of exiting, keeping messages live at 0% idle CPU.",
                    app.settings.minimize_to_tray,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.minimize_to_tray = !this.settings.minimize_to_tray;
                        let _ = this.store.save_setting(
                            "minimize_to_tray",
                            if this.settings.minimize_to_tray { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "gen_24h",
                    "24-hour clock",
                    "Display timestamps as 14:30 instead of 2:30 PM (synced via App State).",
                    app.settings.time_format_24h,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.time_format_24h = !this.settings.time_format_24h;
                        let _ = this.store.save_setting(
                            "time_format_24h",
                            if this.settings.time_format_24h { "1" } else { "0" },
                        );
                        formatting::set_time_format_24h(this.settings.time_format_24h);
                        this.send_cmd(WaCommand::SetTimeFormat24h(this.settings.time_format_24h));
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .text_color(pal.text_primary)
                                .child("App Lock timeout"),
                        )
                        .child(lock_timeouts),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(subtle_btn(
                            "gen_resync",
                            "Force App State Resync",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::ResyncAppState);
                            }),
                        ))
                        .child(subtle_btn(
                            "gen_full_hist",
                            "Sync Full History (90d)",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::RequestFullHistorySync {
                                    duration_days: Some(90),
                                });
                            }),
                        ))
                        .child(subtle_btn(
                            "gen_sync_groups",
                            "Resync Group Titles",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::SyncParticipatingGroups);
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Typing & Network Hygiene",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(toggle_switch_row(
                    "gen_repl_em",
                    "Replace text with emoji",
                    "Converts emoticons like :) and <3 into Unicode emoji on send.",
                    app.settings.replace_text_with_emoji,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.replace_text_with_emoji = !this.settings.replace_text_with_emoji;
                        let _ = this.store.save_setting(
                            "replace_text_with_emoji",
                            if this.settings.replace_text_with_emoji { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "gen_tenor",
                    "Enable remote GIF search",
                    "Disable to keep 100% of outbound traffic strictly to WhatsApp servers.",
                    app.settings.tenor_gifs_enabled,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.tenor_gifs_enabled = !this.settings.tenor_gifs_enabled;
                        let _ = this.store.save_setting(
                            "tenor_gifs_enabled",
                            if this.settings.tenor_gifs_enabled { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.gif_api_key_input.clone(), pal))
                        .child(primary_btn(
                            "gen_save_gif_key",
                            "Save key",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let k = this.gif_api_key_input.read(cx).value().trim().to_string();
                                this.settings.gif_api_key = k.clone();
                                let _ = this.store.save_setting("gif_api_key", &k);
                                this.notice_banner = Some("GIF API key saved locally.".into());
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.whisper_cli_input.clone(), pal))
                        .child(primary_btn(
                            "gen_save_stt",
                            "Save STT",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let p = this.whisper_cli_input.read(cx).value().trim().to_string();
                                this.settings.whisper_cli_path = p.clone();
                                let _ = this.store.save_setting("whisper_cli_path", &p);
                                this.notice_banner = Some("Offline Whisper STT path saved.".into());
                                cx.notify();
                            }),
                        )),
                )
                .child(info_row(
                    "Telemetry",
                    "Strictly disabled and absent (0 WAM, 0 Sentry, 0 analytics, 0 WebView)",
                    pal,
                ))
                .child(info_row("Language", "System default (English)", pal)),
            pal,
        ))
        .child(detail_card(
            "Linked Device Identity",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Choose how this companion reports itself in Linked Devices."),
                )
                .child(link_modes),
            pal,
        ))
        .into_any_element()
}

fn render_section_account(
    app: &WaGpuiApp,
    account_badge: &str,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut blocked_col = div().flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(pal.text_muted)
                    .child(format!("{} blocked contact(s)", app.blocklist.len())),
            )
            .child(subtle_btn(
                "acc_refresh_bl",
                "Refresh",
                pal,
                cx.listener(|this, _, _, _| {
                    this.send_cmd(WaCommand::FetchBlocklist);
                }),
            )),
    );
    for (ix, bjid) in app.blocklist.iter().enumerate() {
        let j_unblock = bjid.clone();
        blocked_col = blocked_col.child(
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
                        .text_size(px(12.5))
                        .text_color(pal.text_primary)
                        .child(formatting::format_jid_human(bjid)),
                )
                .child(subtle_btn(
                    SharedString::from(format!("acc_unblk_{ix}")),
                    "Unblock",
                    pal,
                    cx.listener(move |this, _, _, cx| {
                        this.send_cmd(WaCommand::SetBlocked {
                            jid: j_unblock.clone(),
                            blocked: false,
                        });
                        this.blocklist.retain(|x| x != &j_unblock);
                        cx.notify();
                    }),
                )),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Security notifications & Signal protocol",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(toggle_switch_row(
                    "acc_sec_notif",
                    "Show security notifications on this computer",
                    "Shows an alert when a contact's Signal encryption key changes.",
                    app.settings.security_notifications,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.security_notifications =
                            !this.settings.security_notifications;
                        let _ = this.store.save_setting(
                            "security_notifications",
                            if this.settings.security_notifications {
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
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(subtle_btn(
                            "acc_rotate_spk",
                            "Rotate Signed Pre-Key",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::RotateSignedPreKey);
                            }),
                        ))
                        .child(subtle_btn(
                            "acc_resync_state",
                            "Resync App State",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::ResyncAppState);
                            }),
                        ))
                        .child(subtle_btn(
                            "acc_req_full_hist",
                            "Request Full History (90d)",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::RequestFullHistorySync {
                                    duration_days: Some(90),
                                });
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Account info",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(info_row("Account mode", account_badge, pal))
                .child(info_row(
                    "Display name",
                    if app.own_push_name.is_empty() {
                        "Not linked yet"
                    } else {
                        app.own_push_name.as_str()
                    },
                    pal,
                ))
                .child(info_row(
                    "Linked Phone",
                    &app.own_jid
                        .as_deref()
                        .map(formatting::format_jid_human)
                        .unwrap_or_else(|| "Not linked yet".to_string()),
                    pal,
                ))
                .child(info_row(
                    "Transport encryption",
                    "Noise_XX + Signal Double Ratchet",
                    pal,
                ))
                .child(info_row(
                    "WhatsApp @username",
                    &app.own_username
                        .as_deref()
                        .map(|u| format!("@{u}"))
                        .unwrap_or_else(|| "Not set".to_string()),
                    pal,
                )),
            pal,
        ))
        .child(detail_card("Blocked contacts", blocked_col, pal))
        .child(detail_card(
            "Session control",
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .child(subtle_danger_btn(
                    "acc_logout",
                    "Log Out Current Account",
                    pal,
                    cx.listener(|this, _, _, _| {
                        this.send_cmd(WaCommand::Logout);
                    }),
                ))
                .child(subtle_danger_btn(
                    "acc_logout_quit",
                    "Log Out & Quit",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.send_cmd(WaCommand::LogoutAndShutdown);
                        cx.quit();
                    }),
                )),
            pal,
        ))
        .into_any_element()
}

fn render_section_privacy(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let audience_row = |label: &'static str,
                        id_prefix: &'static str,
                        field: PrivacySettingField,
                        current: PrivacyAudience,
                        cx: &mut Context<WaGpuiApp>|
     -> AnyElement {
        let mut pills = div().flex().flex_wrap().gap(px(6.0));
        for aud in PrivacyAudience::ALL {
            pills = pills.child(choice_chip(
                SharedString::from(format!("priv_{id_prefix}_{}", aud.as_str())),
                aud.label(),
                current == aud,
                pal,
                cx.listener(move |this, _, _, cx| {
                    match field {
                        PrivacySettingField::LastSeen => {
                            this.settings.last_seen = aud;
                            let _ = this.store.save_setting("last_seen", aud.as_str());
                        }
                        PrivacySettingField::ProfilePhoto => {
                            this.settings.profile_photo_visibility = aud;
                            let _ = this
                                .store
                                .save_setting("profile_photo_visibility", aud.as_str());
                        }
                        PrivacySettingField::About => {
                            this.settings.about_visibility = aud;
                            let _ = this.store.save_setting("about_visibility", aud.as_str());
                        }
                        PrivacySettingField::GroupAdd => {
                            this.settings.group_add_visibility = aud;
                            let _ = this
                                .store
                                .save_setting("group_add_visibility", aud.as_str());
                        }
                        _ => {}
                    }
                    this.send_cmd(WaCommand::UpdatePrivacy {
                        field,
                        audience: aud,
                        enabled: true,
                    });
                    cx.notify();
                }),
            ));
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(13.5))
                    .text_color(pal.text_primary)
                    .child(label),
            )
            .child(pills)
            .into_any_element()
    };

    let mut timer_pills = div().flex().flex_wrap().gap(px(6.0));
    for opt in DisappearingTimer::ALL {
        timer_pills = timer_pills.child(choice_chip(
            SharedString::from(format!("priv_dis_{}", opt.as_str())),
            opt.label(),
            app.pending_default_timer
                .unwrap_or(app.settings.disappearing_timer)
                == opt,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.request_default_timer(opt, cx);
            }),
        ));
    }

    let mut timeout_pills = div().flex().flex_wrap().gap(px(6.0));
    for opt in AppLockTimeout::ALL {
        timeout_pills = timeout_pills.child(choice_chip(
            SharedString::from(format!("priv_lkt_{}", opt.as_str())),
            opt.label(),
            app.settings.app_lock_timeout == opt,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.app_lock_timeout = opt;
                let _ = this.store.save_setting("app_lock_timeout", opt.as_str());
                cx.notify();
            }),
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Who can see my personal info (all 9/9 WhatsApp Privacy fields)",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(audience_row(
                    "Last seen and online",
                    "last_seen",
                    PrivacySettingField::LastSeen,
                    app.settings.last_seen,
                    cx,
                ))
                .child(audience_row(
                    "Profile photo",
                    "profile_photo",
                    PrivacySettingField::ProfilePhoto,
                    app.settings.profile_photo_visibility,
                    cx,
                ))
                .child(audience_row(
                    "About",
                    "about",
                    PrivacySettingField::About,
                    app.settings.about_visibility,
                    cx,
                ))
                .child(audience_row(
                    "Who can add me to groups",
                    "group_add",
                    PrivacySettingField::GroupAdd,
                    app.settings.group_add_visibility,
                    cx,
                ))
                .child(toggle_switch_row(
                    "priv_online_sw",
                    "Online status visible to Everyone",
                    "When off, Online visibility matches your Last Seen setting.",
                    app.settings.online_visibility_everyone,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.online_visibility_everyone =
                            !this.settings.online_visibility_everyone;
                        let _ = this.store.save_setting(
                            "online_visibility_everyone",
                            if this.settings.online_visibility_everyone {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::Online,
                            audience: if this.settings.online_visibility_everyone {
                                PrivacyAudience::Everyone
                            } else {
                                PrivacyAudience::MyContacts
                            },
                            enabled: this.settings.online_visibility_everyone,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_rr_sw",
                    "Read receipts",
                    "If turned off, you won't send or receive read receipts in 1:1 chats.",
                    app.settings.read_receipts,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.read_receipts = !this.settings.read_receipts;
                        let _ = this.store.save_setting(
                            "read_receipts",
                            if this.settings.read_receipts {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::ReadReceipts,
                            audience: PrivacyAudience::Everyone,
                            enabled: this.settings.read_receipts,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_call_add_sw",
                    "Silence unknown callers",
                    "Restrict incoming calls to known contacts (synced via WhatsApp Privacy IQ).",
                    app.settings.call_add_known_only,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.call_add_known_only = !this.settings.call_add_known_only;
                        let _ = this.store.save_setting(
                            "call_add_known_only",
                            if this.settings.call_add_known_only {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::CallAdd,
                            audience: PrivacyAudience::MyContacts,
                            enabled: this.settings.call_add_known_only,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_msgs_sw",
                    "Block unknown account messages",
                    "Restrict unsolicited messages from unknown accounts (synced).",
                    app.settings.messages_contacts_only,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.messages_contacts_only =
                            !this.settings.messages_contacts_only;
                        let _ = this.store.save_setting(
                            "messages_contacts_only",
                            if this.settings.messages_contacts_only {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::Messages,
                            audience: PrivacyAudience::MyContacts,
                            enabled: this.settings.messages_contacts_only,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_defense_sw",
                    "Strict defense mode",
                    "Enable account defense protection against unknown high-volume senders.",
                    app.settings.defense_mode_enabled,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.defense_mode_enabled = !this.settings.defense_mode_enabled;
                        let _ = this.store.save_setting(
                            "defense_mode_enabled",
                            if this.settings.defense_mode_enabled {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::DefenseMode,
                            audience: PrivacyAudience::MyContacts,
                            enabled: this.settings.defense_mode_enabled,
                        });
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.privacy_disallow_input.clone(), pal))
                        .child(primary_btn(
                            "priv_dis_excl",
                            "Exclude",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let raw = this
                                    .privacy_disallow_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .to_string();
                                if !raw.is_empty() {
                                    let jid = if raw.contains('@') {
                                        raw
                                    } else {
                                        format!("{}@s.whatsapp.net", raw.trim_start_matches('+'))
                                    };
                                    this.send_cmd(WaCommand::UpdatePrivacyDisallowedList {
                                        field: PrivacySettingField::LastSeen,
                                        add_jids: vec![jid],
                                        remove_jids: Vec::new(),
                                    });
                                    this.privacy_disallow_input.update(cx, |i, cx| i.clear(cx));
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "priv_dis_allow",
                            "Allow",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let raw = this
                                    .privacy_disallow_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .to_string();
                                if !raw.is_empty() {
                                    let jid = if raw.contains('@') {
                                        raw
                                    } else {
                                        format!("{}@s.whatsapp.net", raw.trim_start_matches('+'))
                                    };
                                    this.send_cmd(WaCommand::UpdatePrivacyDisallowedList {
                                        field: PrivacySettingField::LastSeen,
                                        add_jids: Vec::new(),
                                        remove_jids: vec![jid],
                                    });
                                    this.privacy_disallow_input.update(cx, |i, cx| i.clear(cx));
                                }
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Username (@handle), Username PIN & Phone-Number Sharing",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.profile_name_input.clone(), pal))
                        .child(subtle_btn(
                            "priv_chk_un",
                            "Check @",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let u = this
                                    .profile_name_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .trim_start_matches('@')
                                    .to_string();
                                if !u.is_empty() {
                                    this.send_cmd(WaCommand::CheckUsernameAvailability {
                                        username: u,
                                    });
                                }
                            }),
                        ))
                        .child(primary_btn(
                            "priv_set_un",
                            "Save @",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let u = this
                                    .profile_name_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .trim_start_matches('@')
                                    .to_string();
                                if !u.is_empty() {
                                    this.send_cmd(WaCommand::SetOwnUsername { username: u });
                                }
                            }),
                        )),
                )
                .when_some(app.username_status.as_ref(), |d, st| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.accent)
                            .child(st.clone()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.username_pin_input.clone(), pal))
                        .child(primary_btn(
                            "priv_set_pin",
                            "Set Username PIN",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let pin =
                                    this.username_pin_input.read(cx).value().trim().to_string();
                                if !pin.is_empty() {
                                    this.send_cmd(WaCommand::SetUsernameKey { pin });
                                    this.username_pin_input.update(cx, |i, cx| i.clear(cx));
                                }
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(subtle_btn(
                            "priv_fetch_un",
                            "Fetch My @username",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchOwnUsername);
                            }),
                        ))
                        .child(subtle_btn(
                            "priv_pn_share",
                            "Refresh Phone-Number Sharing",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchPhoneNumberSharing);
                            }),
                        ))
                        .child(subtle_btn(
                            "priv_sync_all",
                            "Sync Server Privacy & Blocklist",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::FetchPrivacy);
                                this.send_cmd(WaCommand::FetchBlocklist);
                            }),
                        ))
                        .child(subtle_btn(
                            "priv_go_offline",
                            "Go Offline (Unavailable)",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::SetPresenceUnavailable);
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Disappearing messages, Calls, Chat Lock & App Lock",
            div()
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
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .text_color(pal.text_primary)
                                        .child("Default message timer"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_muted)
                                        .child("Start new chats with disappearing messages."),
                                ),
                        )
                        .child(timer_pills),
                )
                .child(toggle_switch_row(
                    "priv_ip_sw",
                    "Protect IP address in calls",
                    "Relay VoIP calls through WhatsApp servers to hide your IP address (synced).",
                    app.settings.protect_ip_in_calls,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.protect_ip_in_calls = !this.settings.protect_ip_in_calls;
                        let _ = this.store.save_setting(
                            "protect_ip_in_calls",
                            if this.settings.protect_ip_in_calls {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::SetProtectIpInCalls {
                            enabled: this.settings.protect_ip_in_calls,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_hide_lock_sw",
                    "Hide locked chats",
                    "Hide locked chats from the main inbox list via WhatsApp Chat Lock (synced).",
                    app.settings.chat_lock_hide_chats,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.chat_lock_hide_chats = !this.settings.chat_lock_hide_chats;
                        let _ = this.store.save_setting(
                            "chat_lock_hide_chats",
                            if this.settings.chat_lock_hide_chats {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::SetChatLockHideChats {
                            hide: this.settings.chat_lock_hide_chats,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_keep_arch_sw",
                    "Keep chats archived",
                    "Archived chats remain archived when new messages arrive.",
                    app.settings.keep_chats_archived,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.keep_chats_archived = !this.settings.keep_chats_archived;
                        let _ = this.store.save_setting(
                            "keep_chats_archived",
                            if this.settings.keep_chats_archived {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::SetKeepChatsArchived(
                            this.settings.keep_chats_archived,
                        ));
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_no_lp_sw",
                    "Disable link previews",
                    "Prevent generating rich previews for URLs you send (synced across devices).",
                    app.settings.disable_link_previews,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.disable_link_previews = !this.settings.disable_link_previews;
                        let _ = this.store.save_setting(
                            "disable_link_previews",
                            if this.settings.disable_link_previews {
                                "1"
                            } else {
                                "0"
                            },
                        );
                        this.send_cmd(WaCommand::SetLinkPreviewsDisabled {
                            disabled: this.settings.disable_link_previews,
                        });
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "priv_applock_sw",
                    "App lock",
                    "Require your local passcode after inactivity or when locking manually.",
                    app.settings.app_lock_enabled,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.app_lock_enabled = !this.settings.app_lock_enabled;
                        let _ = this.store.save_setting(
                            "app_lock_enabled",
                            if this.settings.app_lock_enabled {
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
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.app_lock_input.clone(), pal))
                        .child(primary_btn(
                            "priv_set_passcode",
                            "Set passcode",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let p = this.app_lock_input.read(cx).value().trim().to_string();
                                if p.len() >= 4 {
                                    let hash = crate::types::hash_app_lock_passcode(&p);
                                    this.settings.app_lock_hash = hash.clone();
                                    this.settings.app_lock_enabled = true;
                                    let _ = this.store.save_setting("app_lock_hash", &hash);
                                    let _ = this.store.save_setting("app_lock_enabled", "1");
                                    this.app_lock_input.update(cx, |i, cx| i.clear(cx));
                                    this.notice_banner = Some("App Lock passcode updated.".into());
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "priv_lock_now",
                            "Lock Now",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                if !this.settings.app_lock_hash.is_empty() {
                                    this.app_locked = true;
                                    cx.notify();
                                } else {
                                    this.notice_banner =
                                        Some("Set a passcode (min 4 chars) first.".into());
                                    cx.notify();
                                }
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.text_primary)
                                .child("Auto-lock timeout"),
                        )
                        .child(timeout_pills),
                ),
            pal,
        ))
        .into_any_element()
}

fn render_section_chats(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let mut wp_pills = div().flex().flex_wrap().gap(px(6.0));
    for preset in WallpaperPreset::ALL {
        wp_pills = wp_pills.child(choice_chip(
            SharedString::from(format!("chat_wp_{}", preset.as_str())),
            preset.label(),
            app.settings.wallpaper == preset,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.wallpaper = preset;
                let _ = this.store.save_setting("wallpaper", preset.as_str());
                cx.notify();
            }),
        ));
    }

    let mut dim_pills = div().flex().flex_wrap().gap(px(6.0));
    for pct in [0u8, 20, 40, 60, 80] {
        let lbl = match pct {
            0 => "0%",
            20 => "20%",
            40 => "40%",
            60 => "60%",
            _ => "80%",
        };
        dim_pills = dim_pills.child(choice_chip(
            SharedString::from(format!("chat_dim_{pct}")),
            lbl,
            app.settings.custom_bg_dim == pct,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.custom_bg_dim = pct;
                let _ = this.store.save_setting("custom_bg_dim", &pct.to_string());
                cx.notify();
            }),
        ));
    }

    let mut swatches = div().flex().flex_wrap().gap(px(6.0));
    for (hex, lbl) in [
        ("#0b141a", "Obsidian"),
        ("#101828", "Deep Navy"),
        ("#0f1f1a", "Pine"),
        ("#1f1423", "Plum"),
        ("#1f1916", "Espresso"),
        ("#efeae2", "Sand"),
    ] {
        let active = app.settings.custom_bg_color.eq_ignore_ascii_case(hex);
        swatches = swatches.child(choice_chip(
            SharedString::from(format!("chat_sw_{lbl}")),
            lbl,
            active,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.custom_bg_color = hex.to_string();
                let _ = this.store.save_setting("custom_bg_color", hex);
                this.custom_bg_hex_input
                    .update(cx, |i, cx| i.set_value(hex, cx));
                cx.notify();
            }),
        ));
    }

    let has_img = !app.settings.custom_bg_path.trim().is_empty();

    let clear_control: AnyElement = if app.confirm_clear_all_chats {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(pal.danger)
                    .child("Clear all locally cached chats and messages?"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(subtle_btn(
                        "chat_clr_cancel",
                        "Cancel",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.confirm_clear_all_chats = false;
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("chat_clr_confirm")
                            .px(px(12.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(pal.danger)
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xFFFFFF))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.store.clear_all();
                                this.chats.clear();
                                this.sidebar_rows = None;
                                this.messages.clear();
                                this.selected_jid = None;
                                this.message_list_state.reset(0);
                                this.confirm_clear_all_chats = false;
                                this.notice_banner = Some("Local SQLite cache cleared.".into());
                                cx.notify();
                            }))
                            .child("Confirm clear"),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(pal.text_primary)
                            .child("Local SQLite WAL cache"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.text_muted)
                            .child("Remove local message history from this computer only."),
                    ),
            )
            .child(subtle_danger_btn(
                "chat_clr_req",
                "Clear local history",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.confirm_clear_all_chats = true;
                    cx.notify();
                }),
            ))
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Theme & Wallpaper",
            div()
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
                                .flex_col()
                                .gap(px(2.0))
                                .child(div().text_size(px(13.5)).text_color(pal.text_primary).child("Theme"))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_muted)
                                        .child("Charcoal Dark (2025/26), Classic Teal Dark, or Crisp Light."),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(choice_chip(
                                    "chat_th_charcoal",
                                    "Charcoal Dark",
                                    app.settings.theme == AppTheme::Dark
                                        && app.settings.palette_style == PaletteStyle::Refreshed,
                                    pal,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.theme = AppTheme::Dark;
                                        this.settings.palette_style = PaletteStyle::Refreshed;
                                        let _ = this.store.save_setting("theme", "dark");
                                        let _ = this.store.save_setting("palette_style", "refreshed");
                                        cx.notify();
                                    }),
                                ))
                                .child(choice_chip(
                                    "chat_th_teal",
                                    "Classic Teal",
                                    app.settings.theme == AppTheme::Dark
                                        && app.settings.palette_style == PaletteStyle::ClassicTeal,
                                    pal,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.theme = AppTheme::Dark;
                                        this.settings.palette_style = PaletteStyle::ClassicTeal;
                                        let _ = this.store.save_setting("theme", "dark");
                                        let _ = this.store.save_setting("palette_style", "classic");
                                        cx.notify();
                                    }),
                                ))
                                .child(choice_chip(
                                    "chat_th_light",
                                    "Crisp Light",
                                    app.settings.theme == AppTheme::Light,
                                    pal,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.theme = AppTheme::Light;
                                        let _ = this.store.save_setting("theme", "light");
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .text_color(pal.text_primary)
                                        .child("Chat wallpaper"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_muted)
                                        .child("Applies to the active conversation canvas."),
                                ),
                        )
                        .child(wp_pills),
                )
                .child(toggle_switch_row(
                    "chat_doodles_sw",
                    "WhatsApp doodle wallpaper",
                    "Render the procedural GPU doodle behind conversations.",
                    app.settings.show_doodles,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.show_doodles = !this.settings.show_doodles;
                        let _ = this.store.save_setting(
                            "show_doodles",
                            if this.settings.show_doodles { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "chat_red_motion_sw",
                    "Reduced motion",
                    "Disable UI slide/fade animations and keep idle CPU strictly at 0%.",
                    app.settings.reduced_motion,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.reduced_motion = !this.settings.reduced_motion;
                        let _ = this.store.save_setting(
                            "reduced_motion",
                            if this.settings.reduced_motion { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                )),
            pal,
        ))
        .child(detail_card(
            "Custom Background (Image & Color)",
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .text_color(pal.text_primary)
                                        .child("Custom background image"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.text_muted)
                                        .child(if has_img {
                                            "Custom wallpaper active (auto-scaled to max 1920px, Cover fit)."
                                        } else {
                                            "Recommended: 1920x1080 landscape or 1600x1600 square (PNG/JPG/WebP)."
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(primary_btn(
                                    "chat_pick_wp",
                                    "Choose image...",
                                    pal,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(src) = rfd::FileDialog::new()
                                            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                            .pick_file()
                                            && let Ok(dest) = media_cache::prepare_custom_wallpaper(
                                                &src,
                                                &this.paths.data_dir,
                                            )
                                        {
                                            let p_str = dest.to_string_lossy().to_string();
                                            this.settings.custom_bg_path = p_str.clone();
                                            let _ = this.store.save_setting("custom_bg_path", &p_str);
                                            this.decode_image_async(dest, Some(1920), cx);
                                            cx.notify();
                                        }
                                    }),
                                ))
                                .when(has_img, |d| {
                                    d.child(subtle_danger_btn(
                                        "chat_rm_wp",
                                        "Remove",
                                        pal,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.custom_bg_path.clear();
                                            let _ = this.store.save_setting("custom_bg_path", "");
                                            cx.notify();
                                        }),
                                    ))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(pal.text_primary)
                                        .child("Background dimming"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.text_muted)
                                        .child("Darken custom image so message bubbles stay crisp."),
                                ),
                        )
                        .child(dim_pills),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.text_primary)
                                .child("Quick solid colors"),
                        )
                        .child(swatches),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(input_wrap(app.custom_bg_hex_input.clone(), pal))
                        .child(primary_btn(
                            "chat_apply_hex",
                            "Apply color",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                let hex = this.custom_bg_hex_input.read(cx).value().trim().to_string();
                                if crate::ui::theme::parse_hex_color(&hex).is_some() {
                                    this.settings.custom_bg_color = hex.clone();
                                    let _ = this.store.save_setting("custom_bg_color", &hex);
                                    cx.notify();
                                } else {
                                    this.notice_banner =
                                        Some("Enter a valid #RRGGBB hex color.".into());
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(subtle_btn(
                            "chat_reset_hex",
                            "Reset",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.settings.custom_bg_color.clear();
                                let _ = this.store.save_setting("custom_bg_color", "");
                                this.custom_bg_hex_input.update(cx, |i, cx| i.clear(cx));
                                cx.notify();
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Chat settings & Media auto-download",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(toggle_switch_row(
                    "chat_enter_send",
                    "Enter is send",
                    "Press Enter to send messages immediately.",
                    app.settings.enter_is_send,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.enter_is_send = !this.settings.enter_is_send;
                        let _ = this.store.save_setting(
                            "enter_is_send",
                            if this.settings.enter_is_send { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "chat_dl_photos",
                    "Auto-download photos",
                    "Download incoming images into the bounded local preview cache.",
                    app.settings.auto_download_photos,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.auto_download_photos = !this.settings.auto_download_photos;
                        let _ = this.store.save_setting(
                            "auto_download_photos",
                            if this.settings.auto_download_photos { "1" } else { "0" },
                        );
                        this.send_cmd(WaCommand::UpdateAutoDownload(
                            this.settings.auto_download_config(),
                        ));
                        this.schedule_media_sync(cx);
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "chat_dl_docs",
                    "Auto-download documents",
                    "Download incoming PDFs and files so Preview works immediately.",
                    app.settings.auto_download_documents,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.auto_download_documents = !this.settings.auto_download_documents;
                        let _ = this.store.save_setting(
                            "auto_download_documents",
                            if this.settings.auto_download_documents { "1" } else { "0" },
                        );
                        this.send_cmd(WaCommand::UpdateAutoDownload(
                            this.settings.auto_download_config(),
                        ));
                        this.schedule_media_sync(cx);
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "chat_dl_audio",
                    "Auto-download audio",
                    "Download incoming voice notes and audio clips automatically.",
                    app.settings.auto_download_audio,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.auto_download_audio = !this.settings.auto_download_audio;
                        let _ = this.store.save_setting(
                            "auto_download_audio",
                            if this.settings.auto_download_audio { "1" } else { "0" },
                        );
                        this.send_cmd(WaCommand::UpdateAutoDownload(
                            this.settings.auto_download_config(),
                        ));
                        this.schedule_media_sync(cx);
                        cx.notify();
                    }),
                ))
                .child(toggle_switch_row(
                    "chat_dl_videos",
                    "Auto-download videos",
                    "Include videos, video notes and GIFs when syncing media.",
                    app.settings.auto_download_videos,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.auto_download_videos = !this.settings.auto_download_videos;
                        let _ = this.store.save_setting(
                            "auto_download_videos",
                            if this.settings.auto_download_videos { "1" } else { "0" },
                        );
                        this.send_cmd(WaCommand::UpdateAutoDownload(
                            this.settings.auto_download_config(),
                        ));
                        this.schedule_media_sync(cx);
                        cx.notify();
                    }),
                ))
                .child(div().h(px(1.0)).w_full().bg(pal.border_hairline))
                .child(div().text_size(px(12.)).text_color(pal.text_muted)
                    .child("Sync missing files up to 25 MiB using the choices above. Larger files are available on request."))
                .child(div().flex().child(subtle_btn(
                    "sync_missing_media",
                    "Sync missing media",
                    pal,
                    cx.listener(|this, _, _, cx| this.retry_media_sync(cx)),
                )))
                .child(clear_control),
            pal,
        ))
        .into_any_element()
}

fn render_section_video_voice(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut mic_col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(device_option_row(
            "vv_mic_def",
            "System Default Microphone",
            app.settings.audio_input_device.is_empty(),
            pal,
            cx.listener(|this, _, _, cx| {
                this.settings.audio_input_device.clear();
                let _ = this.store.save_setting("audio_input_device", "");
                this.send_cmd(WaCommand::UpdateAudioDevices {
                    input: String::new(),
                    output: this.settings.audio_output_device.clone(),
                });
                cx.notify();
            }),
        ));
    for (ix, dev) in app.audio_input_devices.iter().enumerate() {
        let selected = app.settings.audio_input_device == *dev;
        let name = dev.clone();
        mic_col = mic_col.child(device_option_row(
            SharedString::from(format!("vv_mic_{ix}")),
            dev,
            selected,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.audio_input_device = name.clone();
                let _ = this.store.save_setting("audio_input_device", &name);
                this.send_cmd(WaCommand::UpdateAudioDevices {
                    input: name.clone(),
                    output: this.settings.audio_output_device.clone(),
                });
                cx.notify();
            }),
        ));
    }

    let mut spk_col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(device_option_row(
            "vv_spk_def",
            "System Default Speaker",
            app.settings.audio_output_device.is_empty(),
            pal,
            cx.listener(|this, _, _, cx| {
                this.settings.audio_output_device.clear();
                let _ = this.store.save_setting("audio_output_device", "");
                this.send_cmd(WaCommand::UpdateAudioDevices {
                    input: this.settings.audio_input_device.clone(),
                    output: String::new(),
                });
                cx.notify();
            }),
        ));
    for (ix, dev) in app.audio_output_devices.iter().enumerate() {
        let selected = app.settings.audio_output_device == *dev;
        let name = dev.clone();
        spk_col = spk_col.child(device_option_row(
            SharedString::from(format!("vv_spk_{ix}")),
            dev,
            selected,
            pal,
            cx.listener(move |this, _, _, cx| {
                this.settings.audio_output_device = name.clone();
                let _ = this.store.save_setting("audio_output_device", &name);
                this.send_cmd(WaCommand::UpdateAudioDevices {
                    input: this.settings.audio_input_device.clone(),
                    output: name.clone(),
                });
                cx.notify();
            }),
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Audio Devices (Native cpal, Zero ffmpeg)",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(div().text_size(px(12.0)).text_color(pal.text_muted).child("Microphone input"))
                .child(mic_col)
                .child(div().pt(px(6.0)).text_size(px(12.0)).text_color(pal.text_muted).child("Speaker output"))
                .child(spk_col)
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .pt(px(6.0))
                        .child(subtle_btn(
                            "vv_refresh_devs",
                            "Refresh devices",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.audio_input_devices = audio_engine::list_input_devices();
                                this.audio_output_devices = audio_engine::list_output_devices();
                                this.notice_banner = Some(format!(
                                    "Detected {} mic(s), {} speaker(s).",
                                    this.audio_input_devices.len(),
                                    this.audio_output_devices.len()
                                ));
                                cx.notify();
                            }),
                        ))
                        .child(primary_btn(
                            "vv_test_chime",
                            "Test WhatsApp chime",
                            pal,
                            cx.listener(|this, _, _, _| {
                                audio_engine::play_wa_chime(
                                    AudioCue::Incoming,
                                    this.settings.audio_output_device.clone(),
                                );
                            }),
                        )),
                ),
            pal,
        ))
        .child(detail_card(
            "Voice & Video Calling (Pure-Rust VoIP + OpenH264)",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(info_row(
                    "Live 1:1 & Group Voice Calls",
                    "Active (Pure-Rust MLOW E2EE + cpal WASAPI/CoreAudio/ALSA)",
                    pal,
                ))
                .child(info_row(
                    "Video & Webcam Capture",
                    if cfg!(feature = "voip-camera") {
                        "Active (OpenH264 + native nokhwa V4L2/AVFoundation/MediaFoundation)"
                    } else {
                        "OpenH264 decode + screen share (rebuild with --features voip-camera for webcam)"
                    },
                    pal,
                ))
                .child(info_row(
                    "Voice Note Recording & Player",
                    "100% Pure-Rust cpal + Ogg/Opus (no ffmpeg required)",
                    pal,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .pt(px(4.0))
                        .child(primary_btn(
                            "vv_open_calls",
                            "Open Calls Hub",
                            pal,
                            cx.listener(|this, _, _, cx| {
                                this.active_tab = SidebarTab::Calls;
                                cx.notify();
                            }),
                        ))
                        .child(subtle_btn(
                            "vv_create_link",
                            "Create Voice Call Link",
                            pal,
                            cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::CreateCallLink { video: false });
                            }),
                        )),
                ),
            pal,
        ))
        .into_any_element()
}

fn render_section_notifications(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    detail_card(
        "Messages, groups, calls, sounds (native OS alerts)",
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(toggle_switch_row(
                "ntf_msgs",
                "Message notifications",
                "Show native OS desktop alerts for incoming direct messages.",
                app.settings.notify_messages,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_messages = !this.settings.notify_messages;
                    let _ = this.store.save_setting(
                        "notify_messages",
                        if this.settings.notify_messages {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_groups",
                "Group notifications",
                "Show native OS alerts for incoming group messages.",
                app.settings.notify_groups,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_groups = !this.settings.notify_groups;
                    let _ = this.store.save_setting(
                        "notify_groups",
                        if this.settings.notify_groups {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_calls",
                "Call alerts",
                "Show desktop alert on incoming voice and video calls.",
                app.settings.notify_calls,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_calls = !this.settings.notify_calls;
                    let _ = this.store.save_setting(
                        "notify_calls",
                        if this.settings.notify_calls { "1" } else { "0" },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_prev",
                "Show message previews",
                "Display sender name and message preview inside desktop alerts.",
                app.settings.notify_previews,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_previews = !this.settings.notify_previews;
                    let _ = this.store.save_setting(
                        "notify_previews",
                        if this.settings.notify_previews {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_rx",
                "Reaction notifications",
                "Notify when someone reacts to your messages.",
                app.settings.notify_reactions,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.notify_reactions = !this.settings.notify_reactions;
                    let _ = this.store.save_setting(
                        "notify_reactions",
                        if this.settings.notify_reactions {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_in_snd",
                "Incoming sounds",
                "Play native system tone on received messages.",
                app.settings.incoming_sounds,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.incoming_sounds = !this.settings.incoming_sounds;
                    let _ = this.store.save_setting(
                        "incoming_sounds",
                        if this.settings.incoming_sounds {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "ntf_out_snd",
                "Outgoing sounds",
                "Play subtle system tone when sending messages.",
                app.settings.outgoing_sounds,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.outgoing_sounds = !this.settings.outgoing_sounds;
                    let _ = this.store.save_setting(
                        "outgoing_sounds",
                        if this.settings.outgoing_sounds {
                            "1"
                        } else {
                            "0"
                        },
                    );
                    cx.notify();
                }),
            ))
            .child(div().flex().child(subtle_btn(
                "ntf_test",
                "Send test notification",
                pal,
                cx.listener(|this, _, _, _| {
                    os_integration::send_desktop_notification(
                        "RustWisp".to_string(),
                        "Native OS notifications are active (zero telemetry).".to_string(),
                    );
                    os_integration::play_sound_cue(true, &this.settings.audio_output_device);
                }),
            ))),
        pal,
    )
}

fn render_section_shortcuts(pal: Palette) -> AnyElement {
    let shortcuts = [
        ("Ctrl + Up (empty composer)", "Edit your last sent message"),
        (
            "Ctrl + Shift + F",
            "Open Power Lab FTS5 Cross-Account Super Search",
        ),
        ("Ctrl + F", "Search in active chat (Right drawer)"),
        ("Ctrl + Alt + N", "Start new chat / new group"),
        ("Ctrl + Alt + E", "Archive / unarchive active chat"),
        ("Ctrl + Alt + P", "Pin / unpin active chat"),
        ("Ctrl + Alt + Shift + U", "Mark active chat as unread"),
        ("Ctrl + Shift + B", "Toggle Privacy Blur"),
        (
            "Ctrl + V (with screenshot)",
            "Paste clipboard image into Media Composer",
        ),
        ("Shift + Enter", "Insert newline in message composer"),
        ("Esc", "Close overlay, popover, drawer, modal, or lightbox"),
        ("Enter", "Send message (when Enter is send is enabled)"),
    ];
    let mut rows = div().flex().flex_col().gap(px(10.0));
    for (keys, desc) in shortcuts {
        rows = rows.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .py(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .child(desc),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(pal.bg_card_inner)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .text_size(px(12.0))
                        .text_color(pal.text_secondary)
                        .child(keys),
                ),
        );
    }
    detail_card("Keyboard shortcuts", rows, pal)
}

fn render_section_help(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let mut links = div().flex().flex_col().gap(px(4.));
    for (id, label, url) in [
        (
            "github-profile",
            "GitHub profile · Daxxiee0x1",
            "https://github.com/Daxxiee0x1",
        ),
        (
            "github-repo",
            "RustWisp repository",
            env!("CARGO_PKG_REPOSITORY"),
        ),
    ] {
        links = links.child(
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(10.))
                .py(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .text_size(px(14.))
                .text_color(pal.text_primary)
                .child(label)
                .child(
                    svg()
                        .path("icons/external_open.svg")
                        .size(px(17.))
                        .text_color(pal.text_secondary),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if os_integration::open_url_in_browser(url).is_err() {
                        app.notice_banner = Some(format!("Could not open {url} in your browser."));
                        cx.notify();
                    }
                })),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card("Help and feedback", links, pal))
        .child(detail_card(
            "Runtime & Zero Telemetry Verification",
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(info_row("Application", concat!("RustWisp v", env!("CARGO_PKG_VERSION"), " (GPUI Native Edition)"), pal))
                .child(info_row(
                    "Renderer",
                    "Pure native Rust (gpui 0.2.2 GPU, zero WebView, zero Electron)",
                    pal,
                ))
                .child(info_row(
                    "Protocol Engine",
                    "whatsapp-rust rev 90a60d6b (Noise_XX + Signal E2EE + MLOW VoIP)",
                    pal,
                ))
                .child(info_row(
                    "Telemetry",
                    "Disabled and absent (0 WAM, 0 Sentry, 0 analytics)",
                    pal,
                ))
                .child(info_row(
                    "SQLite Cache",
                    "WAL mode + FTS5 local full-text index (4 MiB page cache)",
                    pal,
                ))
                .child(info_row(
                    "Local data folder",
                    &app.paths.data_dir.to_string_lossy(),
                    pal,
                )),
            pal,
        ))
        .child(detail_card(
            "Help centre & Privacy policy",
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .child("All WhatsApp messages stay end-to-end encrypted directly between your machine and WhatsApp servers via whatsapp-rust."),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Media previews, Anti-Revoke archive, FTS5 transcripts, and settings remain strictly on your local drive inside the data folder above."),
                ),
            pal,
        ))
        .into_any_element()
}

pub fn detail_card(title: &str, content: impl IntoElement, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .w_full()
        .p(px(18.0))
        .rounded(px(12.0))
        .bg(pal.bg_list)
        .border_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.accent)
                .child(title.to_string()),
        )
        .child(content)
        .into_any_element()
}

pub fn toggle_switch_row(
    id: impl Into<SharedString>,
    title: &str,
    desc: &str,
    checked: bool,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let track = div()
        .flex()
        .flex_row()
        .items_center()
        .when(checked, |d| d.justify_end())
        .when(!checked, |d| d.justify_start())
        .w(px(38.0))
        .h(px(20.0))
        .px(px(2.0))
        .rounded_full()
        .bg(if checked { pal.accent } else { pal.bg_chrome })
        .border_1()
        .border_color(if checked {
            pal.accent
        } else {
            pal.border_hairline
        })
        .child(div().w(px(14.0)).h(px(14.0)).rounded_full().bg(if checked {
            pal.on_accent
        } else {
            pal.text_muted
        }));

    div()
        .id(id.into())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .py(px(2.0))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .text_color(pal.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child(desc.to_string()),
                ),
        )
        .child(track)
        .into_any_element()
}

pub fn info_row(label: &str, value: &str, pal: Palette) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_primary)
                .child(value.to_string()),
        )
        .into_any_element()
}

pub fn choice_chip(
    id: impl Into<SharedString>,
    label: &str,
    active: bool,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .bg(if active {
            pal.accent_dim
        } else {
            pal.bg_chrome
        })
        .border_1()
        .border_color(if active {
            pal.accent
        } else {
            pal.border_hairline
        })
        .text_size(px(12.0))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if active { pal.accent } else { pal.text_muted })
        .cursor_pointer()
        .hover(|s| s.bg(if active { pal.accent_dim } else { pal.bg_hover }))
        .on_click(on_click)
        .child(label.to_string())
        .into_any_element()
}

pub fn primary_btn(
    id: impl Into<SharedString>,
    label: &str,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .px(px(14.0))
        .py(px(7.5))
        .rounded(px(8.0))
        .bg(pal.accent)
        .text_size(px(12.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(pal.on_accent)
        .cursor_pointer()
        .on_click(on_click)
        .child(label.to_string())
        .into_any_element()
}

pub fn subtle_btn(
    id: impl Into<SharedString>,
    label: &str,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .bg(pal.bg_chrome)
        .border_1()
        .border_color(pal.border_hairline)
        .text_size(px(12.0))
        .text_color(pal.text_primary)
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(label.to_string())
        .into_any_element()
}

pub fn subtle_danger_btn(
    id: impl Into<SharedString>,
    label: &str,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .bg(pal.bg_chrome)
        .border_1()
        .border_color(pal.border_hairline)
        .text_size(px(12.0))
        .text_color(pal.danger)
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(on_click)
        .child(label.to_string())
        .into_any_element()
}

pub fn input_wrap(input: impl IntoElement, pal: Palette) -> AnyElement {
    div()
        .flex_1()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .bg(pal.bg_chrome)
        .border_1()
        .border_color(pal.border_hairline)
        .child(input)
        .into_any_element()
}

fn device_option_row(
    id: impl Into<SharedString>,
    label: &str,
    selected: bool,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id.into())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(if selected {
            pal.accent_dim
        } else {
            pal.bg_card_inner
        })
        .border_1()
        .border_color(if selected {
            pal.accent
        } else {
            pal.border_hairline
        })
        .cursor_pointer()
        .hover(|s| {
            s.bg(if selected {
                pal.accent_dim
            } else {
                pal.bg_hover
            })
        })
        .on_click(on_click)
        .child(
            div()
                .text_size(px(12.5))
                .text_color(if selected {
                    pal.accent
                } else {
                    pal.text_primary
                })
                .child(label.to_string()),
        )
        .when(selected, |d| {
            d.child(
                div()
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent)
                    .child("Active"),
            )
        })
        .into_any_element()
}
