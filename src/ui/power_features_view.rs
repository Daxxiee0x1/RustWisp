//! Dedicated 2-Column Split-Pane RustWisp Power Lab View (Non-WhatsApp Web Native Extensions).
//! Uses the exact same 2-column split-pane geometry, `Palette` tokens, `detail_card`, and native
//! toggle switches as `settings_view.rs`.

use crate::formatting;
use crate::types::Jid;
use crate::ui::app::{PowerLabSection, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::settings_view::{
    choice_chip, detail_card, info_row, input_wrap, primary_btn, subtle_btn, subtle_danger_btn,
    toggle_switch_row,
};
use crate::ui::theme::Palette;
use gpui::{AnyElement, Context, IntoElement, SharedString, Styled, div, prelude::*, px, svg};

fn power_section_meta(sec: PowerLabSection) -> (&'static str, &'static str, &'static str) {
    match sec {
        PowerLabSection::AntiRevoke => (
            "Anti-Revoke Archive",
            "Local SQLite vault for deleted messages",
            "icons/shield_alert.svg",
        ),
        PowerLabSection::SuperSearch => (
            "FTS5 Cross-Account Super Search",
            "Search all accounts & voice transcripts",
            "icons/search.svg",
        ),
        PowerLabSection::SplitAndUnified => (
            "Split-Pane & Unified Inbox",
            "Multi-chat side-by-side & merged inbox",
            "icons/split_pane.svg",
        ),
    }
}

pub fn render_power_features_view(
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
        .child(render_power_sidebar(app, pal, cx))
        .child(render_power_detail(app, pal, cx))
        .into_any_element();

    canvas_fx::fade_in_panel("power_lab_anim", view, 140, app.settings.reduced_motion)
}

fn render_power_sidebar(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let sections = [
        PowerLabSection::AntiRevoke,
        PowerLabSection::SuperSearch,
        PowerLabSection::SplitAndUnified,
    ];

    let mut list = div()
        .flex()
        .flex_col()
        .flex_1()
        .px(px(10.0))
        .py(px(8.0))
        .gap(px(4.0));

    for sec in sections {
        let (title, sub, icon_path) = power_section_meta(sec);
        let active = app.active_power_section == sec;
        let status_dot_on = match sec {
            PowerLabSection::AntiRevoke => app.settings.anti_revoke_enabled,
            PowerLabSection::SuperSearch => app.settings.fts5_super_search_enabled,
            PowerLabSection::SplitAndUnified => {
                app.settings.split_pane_enabled || app.settings.unified_inbox_enabled
            }
        };
        list = list.child(
            div()
                .id(SharedString::from(format!("pwr_sec_{:?}", sec)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .px(px(12.0))
                .py(px(12.0))
                .rounded(px(10.0))
                .bg(if active { pal.bg_hover } else { pal.bg_list })
                .cursor_pointer()
                .hover(|s| s.bg(if active { pal.bg_hover } else { pal.bg_chrome }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_power_section = sec;
                    if sec == PowerLabSection::AntiRevoke {
                        this.revoked_archive = this.store.list_revoked_archive(100);
                    } else if sec == PowerLabSection::SplitAndUnified {
                        this.refresh_unified_inbox(cx);
                        return;
                    }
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
                                .child(sub),
                        ),
                )
                .child(
                    div()
                        .w(px(7.0))
                        .h(px(7.0))
                        .rounded_full()
                        .bg(if status_dot_on {
                            pal.accent
                        } else {
                            pal.border_hairline
                        }),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .w(px(380.0))
        .h_full()
        .bg(pal.bg_list)
        .border_r_1()
        .border_color(pal.border_hairline)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .px(px(16.0))
                .pt(px(14.0))
                .pb(px(12.0))
                .border_b_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            svg()
                                .path("icons/power_lab.svg")
                                .size(px(20.0))
                                .text_color(pal.accent),
                        )
                        .child(
                            div()
                                .text_size(px(21.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(pal.text_primary)
                                .child("Power Lab"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .child("Exclusive native-Rust extensions · Zero cloud · Zero telemetry"),
                ),
        )
        .child(list)
        .into_any_element()
}

fn render_power_detail(app: &WaGpuiApp, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let sec = app.active_power_section;
    let (title, sub, icon_path) = power_section_meta(sec);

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
                .items_center()
                .gap(px(12.0))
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
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_muted)
                                .child(sub),
                        ),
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
                .child("Local-First"),
        );

    let body: AnyElement = match sec {
        PowerLabSection::AntiRevoke => render_anti_revoke_detail(app, pal, cx),
        PowerLabSection::SuperSearch => render_super_search_detail(app, pal, cx),
        PowerLabSection::SplitAndUnified => render_split_unified_detail(app, pal, cx),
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
                .id("power_detail_scroll")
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

fn render_anti_revoke_detail(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let controls = detail_card(
        "Vault Settings",
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(toggle_switch_row(
                "pwr_ar_sw",
                "Enable Anti-Revoke Archive",
                "Preserves original text and local media path in SQLite whenever a sender revokes a message (Delete for Everyone).",
                app.settings.anti_revoke_enabled,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.anti_revoke_enabled = !this.settings.anti_revoke_enabled;
                    let _ = this.store.save_setting(
                        "anti_revoke_enabled",
                        if this.settings.anti_revoke_enabled { "1" } else { "0" },
                    );
                    this.revoked_archive = this.store.list_revoked_archive(100);
                    cx.notify();
                }),
            ))
            .child(info_row(
                "Archived messages",
                &format!("{} item(s) stored strictly on disk", app.revoked_archive.len()),
                pal,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(subtle_btn(
                        "pwr_ar_refresh",
                        "Refresh Vault",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.revoked_archive = this.store.list_revoked_archive(100);
                            cx.notify();
                        }),
                    ))
                    .child(subtle_danger_btn(
                        "pwr_ar_clear",
                        "Clear Vault",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            let _ = this.store.clear_revoked_archive();
                            this.revoked_archive.clear();
                            this.revoked_originals.clear();
                            this.notice_banner = Some("Anti-Revoke Archive cleared.".into());
                            cx.notify();
                        }),
                    )),
            ),
        pal,
    );

    let mut vault_rows = div().flex().flex_col().gap(px(8.0));
    if app.revoked_archive.is_empty() {
        vault_rows = vault_rows.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("No revoked messages archived yet. Turn on Anti-Revoke Archive above to capture future revocations."),
        );
    } else {
        for (ix, item) in app.revoked_archive.iter().take(40).enumerate() {
            let jid_open = Jid::new(item.chat_jid.clone());
            let mid_jump = item.msg_id.clone();
            let sender_lbl = app.resolve_contact_label(&item.sender);
            let chat_lbl = app.resolve_contact_label(&item.chat_jid);
            vault_rows = vault_rows.child(
                div()
                    .id(SharedString::from(format!("ar_item_{ix}")))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_card_inner)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_chat(jid_open.clone(), window, cx);
                        this.jump_to_message(&mid_jump, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(pal.text_muted)
                            .child(format!("{sender_lbl} in {chat_lbl}"))
                            .child(format!(
                                "Revoked {}",
                                formatting::format_chat_list_time(item.revoked_at)
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.text_primary)
                            .child(if item.original_body.is_empty() {
                                item.media_path
                                    .as_deref()
                                    .map(|p| format!("[Media kept locally: {p}]"))
                                    .unwrap_or_else(|| "[Empty / media message]".to_string())
                            } else {
                                formatting::strip_mention_markers(&item.original_body)
                            }),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(controls)
        .child(detail_card("Archived Revoked Messages", vault_rows, pal))
        .into_any_element()
}

fn render_super_search_detail(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let settings_card = detail_card(
        "SQLite FTS5 Engine & Offline Voice-Note Indexing",
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(toggle_switch_row(
                "pwr_fts_sw",
                "Enable Cross-Account FTS5 Super Search",
                "Indexes messages and transcripts across all Personal & Business SQLite stores.",
                app.settings.fts5_super_search_enabled,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.fts5_super_search_enabled = !this.settings.fts5_super_search_enabled;
                    let _ = this.store.save_setting(
                        "fts5_super_search_enabled",
                        if this.settings.fts5_super_search_enabled { "1" } else { "0" },
                    );
                    cx.notify();
                }),
            ))
            .child(toggle_switch_row(
                "pwr_stt_sw",
                "Auto-Transcribe Voice Notes (Offline Whisper)",
                "Automatically transcribes incoming voice notes using your local Whisper binary for instant text search.",
                app.settings.auto_transcribe_voice_notes,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.settings.auto_transcribe_voice_notes =
                        !this.settings.auto_transcribe_voice_notes;
                    let _ = this.store.save_setting(
                        "auto_transcribe_voice_notes",
                        if this.settings.auto_transcribe_voice_notes { "1" } else { "0" },
                    );
                    cx.notify();
                }),
            ))
            .child(
                div().flex().gap(px(8.0)).child(subtle_btn(
                    "pwr_fts_rebuild",
                    "Rebuild FTS5 Index",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        let count = this.store.rebuild_fts5_index();
                        this.notice_banner = Some(format!(
                            "SQLite FTS5 index rebuilt ({count} messages + transcripts indexed)."
                        ));
                        cx.notify();
                    }),
                )),
            ),
        pal,
    );

    let mut results_col = div().flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(input_wrap(app.super_search_input.clone(), pal))
            .child(choice_chip(
                "pwr_fts_voice_only",
                "Voice Notes Only",
                app.super_search_voice_only,
                pal,
                cx.listener(|this, _, _, cx| {
                    this.super_search_voice_only = !this.super_search_voice_only;
                    this.run_cross_account_super_search(cx);
                }),
            ))
            .child(primary_btn(
                "pwr_fts_run",
                "Search",
                pal,
                cx.listener(|this, _, _, cx| {
                    this.run_cross_account_super_search(cx);
                }),
            )),
    );

    if app.super_search_hits.is_empty() {
        results_col = results_col.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_muted)
                .child("Enter a keyword and press Enter or click Search to query every linked account simultaneously."),
        );
    } else {
        for (ix, hit) in app.super_search_hits.iter().take(40).enumerate() {
            let acc_id = hit.account_id.clone();
            let chat_jid = Jid::new(hit.chat_jid.clone());
            let msg_id = hit.msg_id.clone();
            let acc_badge = if hit.is_business {
                format!("Business · {}", hit.account_label)
            } else {
                format!("Personal · {}", hit.account_label)
            };
            results_col = results_col.child(
                div()
                    .id(SharedString::from(format!("fts_hit_{ix}")))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(pal.bg_card_inner)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.account_registry.active_id != acc_id {
                            this.switch_account(&acc_id, window, cx);
                            return;
                        }
                        this.select_chat(chat_jid.clone(), window, cx);
                        this.jump_to_message(&msg_id, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(6.0))
                                            .bg(pal.accent_dim)
                                            .text_size(px(10.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(pal.accent)
                                            .child(acc_badge),
                                    )
                                    .when(hit.is_voice_note, |d| {
                                        d.child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(6.0))
                                                .bg(pal.bg_popover)
                                                .text_size(px(10.5))
                                                .text_color(pal.mention_blue)
                                                .child("Voice Transcript"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(pal.text_secondary)
                                            .child(app.resolve_contact_label(&hit.sender)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.text_muted)
                                    .child(formatting::format_chat_list_time(hit.ts)),
                            ),
                    )
                    .when(!hit.body.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.text_primary)
                                .child(formatting::strip_mention_markers(&hit.body)),
                        )
                    })
                    .when(!hit.transcript.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.accent)
                                .child(format!("Transcript: {}", hit.transcript)),
                        )
                    }),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(settings_card)
        .child(detail_card(
            "Cross-Account Search Workspace",
            results_col,
            pal,
        ))
        .into_any_element()
}

fn render_split_unified_detail(
    app: &WaGpuiApp,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let sec_status = app
        .right_jid()
        .map(|j| app.resolve_contact_label(j.as_str()))
        .unwrap_or_else(|| "None open (right-click any chat -> Open in Split Pane)".to_string());

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(detail_card(
            "Split-Pane Multi-Chat",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(toggle_switch_row(
                    "pwr_split_sw",
                    "Enable Split-Pane Multi-Chat",
                    "Open two WhatsApp conversations side-by-side natively in GPUI.",
                    app.settings.split_pane_enabled,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        if this.settings.split_pane_enabled && !this.close_split(cx) { return; }
                        this.settings.split_pane_enabled = !this.settings.split_pane_enabled;
                        let _ = this.store.save_setting(
                            "split_pane_enabled",
                            if this.settings.split_pane_enabled { "1" } else { "0" },
                        );
                        cx.notify();
                    }),
                ))
                .child(info_row("Active secondary chat", &sec_status, pal))
                .when(app.right_jid().is_some(), |d| {
                    d.child(div().flex().child(subtle_btn(
                        "pwr_close_split",
                        "Close Split Pane",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.close_split(cx);
                            cx.notify();
                        }),
                    )))
                }),
            pal,
        ))
        .child(detail_card(
            "Unified Multi-Account Inbox",
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(toggle_switch_row(
                    "pwr_uni_sw",
                    "Enable Unified Multi-Account Inbox",
                    "Adds a Unified filter pill to the Chats sidebar merging Personal & Business chats chronologically.",
                    app.settings.unified_inbox_enabled,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.settings.unified_inbox_enabled = !this.settings.unified_inbox_enabled;
                        let _ = this.store.save_setting(
                            "unified_inbox_enabled",
                            if this.settings.unified_inbox_enabled { "1" } else { "0" },
                        );
                        this.refresh_unified_inbox(cx);
                    }),
                ))
                .child(info_row(
                    "Indexed chats across accounts",
                    &format!(
                        "{} chat(s) across {} account(s)",
                        app.unified_chats.len(),
                        app.account_registry.accounts.len()
                    ),
                    pal,
                ))
                .child(
                    div().flex().gap(px(8.0)).child(subtle_btn(
                        "pwr_uni_refresh",
                        "Refresh Unified Inbox",
                        pal,
                        cx.listener(|this, _, _, cx| {
                            this.refresh_unified_inbox(cx);
                            this.notice_banner = Some(format!(
                                "Unified Inbox refreshed ({} chats across {} accounts).",
                                this.unified_chats.len(),
                                this.account_registry.accounts.len()
                            ));
                            cx.notify();
                        }),
                    )),
                ),
            pal,
        ))
        .into_any_element()
}
