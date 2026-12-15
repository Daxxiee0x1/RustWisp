//! Status list, publisher and viewport-constrained native story viewer.

use crate::emoji_sprites;
use crate::formatting;
use crate::types::{MediaKind, StatusAudience, StatusFont, StatusUpdateItem};
use crate::ui::app::{StatusAttachment, WaGpuiApp};
use crate::ui::canvas_fx;
use crate::ui::theme::{Palette, argb_to_hsla};
use gpui::{
    AnyElement, Context, IntoElement, ObjectFit, SharedString, Styled, StyledImage, div, img,
    prelude::*, px, rgb, rgba, svg,
};

pub fn render_status_split_view(
    app: &mut WaGpuiApp,
    window: &gpui::Window,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let narrow = f32::from(window.viewport_size().width) < app.settings.sidebar_width as f32 + 500.;
    if app.story_fullscreen {
        return div().size_full().bg(pal.bg_app).into_any_element();
    }
    if narrow {
        return if app.selected_status_id.is_some() || app.status_editing {
            render_status_stage(app, window, pal, cx)
        } else {
            render_status_sidebar(app, true, pal, cx)
        };
    }
    let view = div()
        .flex()
        .flex_row()
        .size_full()
        .child(render_status_sidebar(app, false, pal, cx))
        .child(render_status_stage(app, window, pal, cx))
        .into_any_element();
    canvas_fx::fade_in_panel("status_view_anim", view, 160, app.settings.reduced_motion)
}

fn render_status_sidebar(
    app: &WaGpuiApp,
    narrow: bool,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let groups = app.status_groups();
    let own = groups.iter().find(|group| group.own);
    let first_own = own.map(|g| g.start().id.clone());
    let own_label = own.map_or_else(
        || "Click to add status update".to_owned(),
        |g| {
            let time = formatting::format_chat_list_time(g.items.last().unwrap().ts);
            format!("{time} · View my status")
        },
    );

    let mut list = div()
        .id("status_sidebar_scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll();

    // My status row
    let own_av = if app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics {
        app.lookup_blurred_avatar("me")
    } else {
        app.lookup_avatar("me")
    };
    list = list.child(
        div()
            .id("btn_my_status_post")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(12.0))
            .cursor_pointer()
            .hover(|s| s.bg(pal.bg_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(id) = &first_own {
                    this.select_status(id, cx);
                } else {
                    this.close_status(cx);
                    this.status_editing = true;
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(48.0))
                    .h(px(48.0))
                    .rounded_full()
                    .bg(pal.bg_chrome)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if let Some(h) = own_av {
                        img(h)
                            .w(px(48.0))
                            .h(px(48.0))
                            .rounded_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        svg()
                            .path("icons/status.svg")
                            .size(px(22.0))
                            .text_color(pal.accent)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .id("status_avatar_add")
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_status(cx);
                                this.status_editing = true;
                            }))
                            .absolute()
                            .bottom(px(0.0))
                            .right(px(0.0))
                            .w(px(18.0))
                            .h(px(18.0))
                            .rounded_full()
                            .bg(pal.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path("icons/plus.svg")
                                    .size(px(11.0))
                                    .text_color(pal.on_accent),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .child("My status"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text_muted)
                            .child(own_label),
                    ),
            ),
    );

    if groups.iter().all(|g| g.own) {
        list = list.child(
            div()
                .p(px(16.))
                .text_color(pal.text_muted)
                .text_size(px(13.))
                .child("No recent updates from contacts."),
        );
    }
    for section in ["Recent updates", "Viewed updates", "Muted updates"] {
        let muted = section == "Muted updates";
        let recent = section == "Recent updates";
        let rows: Vec<_> = groups
            .iter()
            .filter(|g| !g.own && g.muted == muted && (muted || g.first_unseen.is_some() == recent))
            .collect();
        if rows.is_empty() {
            continue;
        }
        let heading = div()
            .px(px(16.))
            .pt(px(16.))
            .pb(px(6.))
            .flex_shrink_0()
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(if recent { pal.accent } else { pal.text_muted });
        if muted {
            list = list.child(
                heading
                    .id("status_muted_toggle")
                    .flex()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .child(format!("{section} ({})", rows.len()))
                    .child(if app.status_muted_open {
                        "Hide"
                    } else {
                        "Show"
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.status_muted_open = !app.status_muted_open;
                        cx.notify();
                    })),
            );
            if !app.status_muted_open {
                continue;
            }
        } else {
            list = list.child(heading.child(section));
        }
        for group in rows {
            list = list.child(render_status_contact_row(app, group, pal, cx));
        }
    }

    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .when(narrow, |d| d.w_full())
        .when(!narrow, |d| d.w(px(app.settings.sidebar_width as f32)))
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
                .child(
                    div()
                        .text_size(px(21.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .child("Status"),
                )
                .child(
                    div()
                        .id("btn_status_new")
                        .p(px(7.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.bg_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_status(cx);
                            this.status_editing = true;
                        }))
                        .child(
                            svg()
                                .path("icons/plus.svg")
                                .size(px(18.0))
                                .text_color(pal.text_secondary),
                        ),
                ),
        )
        .child(list)
        .into_any_element()
}

fn render_status_contact_row(
    app: &WaGpuiApp,
    group: &crate::status::Group<'_>,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let items = &group.items;
    let latest = items[items.len() - 1];
    let target_id = group.start().id.clone();
    let is_selected = app
        .selected_status_id
        .as_deref()
        .is_some_and(|sel| items.iter().any(|u| u.id == sel));
    let name = app.resolve_status_sender_name(latest);
    let blur_av = app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics;
    let blur_name = app.privacy_blur.enabled && app.privacy_blur.blur_contacts;
    let thumb = latest
        .media
        .as_ref()
        .and_then(|m| m.thumb_path.as_ref())
        .filter(|_| !blur_av && !(app.privacy_blur.enabled && app.privacy_blur.blur_media));
    let av = if blur_av {
        app.lookup_blurred_avatar(&latest.sender_jid)
    } else {
        thumb
            .and_then(|path| app.status_thumbnail(path).cloned().flatten())
            .or_else(|| app.lookup_avatar(&latest.sender_jid))
    };
    let seen_count = items
        .iter()
        .filter(|u| app.viewed_status_ids.contains(&u.id))
        .count();
    let day_label = formatting::format_date_divider(latest.ts);
    let hm_label = formatting::format_local_time(latest.ts);
    let time_fmt = if !day_label.is_empty() && !hm_label.is_empty() {
        format!("{day_label} at {hm_label}")
    } else {
        formatting::format_chat_list_time(latest.ts)
    };
    let count_badge = if items.len() > 1 {
        format!("{time_fmt} · {} updates", items.len())
    } else {
        time_fmt
    };

    let pending = thumb.filter(|p| app.status_thumbnail(p).is_none()).cloned();
    let weak = cx.weak_entity();
    div()
        .on_children_prepainted(move |children, window, cx| {
            let Some(path) = &pending else {
                return;
            };
            if !children
                .iter()
                .any(|b| b.intersects(&window.content_mask().bounds))
            {
                return;
            }
            let path = path.clone();
            let weak = weak.clone();
            window.defer(cx, move |_, cx| {
                let _ = weak.update(cx, |app, cx| app.prepare_status_thumbnail(path, cx));
            });
        })
        .id(SharedString::from(format!("st_row_{}", latest.id)))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(10.0))
        .bg(if is_selected {
            pal.bg_selected
        } else {
            pal.bg_list
        })
        .cursor_pointer()
        .hover(|s| s.bg(pal.bg_hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_status(&target_id, cx);
        }))
        .child(
            div()
                .relative()
                .w(px(50.0))
                .h(px(50.0))
                .flex_shrink_0()
                .overflow_hidden()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .child(canvas_fx::status_ring_arcs(
                    items.len(),
                    if group.muted { items.len() } else { seen_count },
                    50.0,
                    pal,
                ))
                .child(
                    if latest.media.is_none()
                        && !blur_av
                        && !(app.privacy_blur.enabled
                            && (app.privacy_blur.blur_media || app.privacy_blur.blur_messages))
                    {
                        div()
                            .size(px(42.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(argb_to_hsla(latest.background_argb.unwrap_or(0xff144d37)))
                            .text_size(px(15.))
                            .text_color(rgb(0xffffff))
                            .child("Aa")
                            .into_any_element()
                    } else if let Some(h) = av {
                        img(h)
                            .size(px(42.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else if blur_av {
                        canvas_fx::blurred_initial_avatar(pal.bg_hover, pal.text_secondary, 42.0)
                    } else {
                        crate::ui::ecosystem_views::visible_avatar(
                            app,
                            &latest.sender_jid,
                            42.,
                            pal,
                            cx,
                        )
                    },
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .overflow_hidden()
                .child(if blur_name {
                    canvas_fx::gaussian_blurred_line(
                        &name,
                        pal.text_primary,
                        15.0,
                        app.privacy_blur.strength.sigma_px(),
                    )
                } else {
                    div()
                        .text_size(px(15.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(pal.text_primary)
                        .truncate()
                        .child(name)
                        .into_any_element()
                })
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_muted)
                        .truncate()
                        .child(count_badge),
                ),
        )
        .into_any_element()
}

fn render_status_stage(
    app: &mut WaGpuiApp,
    window: &gpui::Window,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    if let Some(st) = app
        .selected_status_id
        .as_ref()
        .and_then(|id| app.status_updates.iter().find(|u| &u.id == id))
        .cloned()
    {
        return render_status_viewer_card(app, &st, window, pal, false, cx);
    }

    if !app.status_editing {
        return div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .bg(pal.bg_app)
            .text_color(pal.text_muted)
            .child(
                svg()
                    .path("icons/status.svg")
                    .size(px(58.))
                    .text_color(pal.text_muted),
            )
            .child(
                div()
                    .text_size(px(22.))
                    .text_color(pal.text_primary)
                    .child("Status"),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .child("Select an update to view it. Updates disappear after 24 hours."),
            )
            .child(
                div()
                    .id("create_status")
                    .mt(px(8.))
                    .cursor_pointer()
                    .rounded_full()
                    .px(px(18.))
                    .py(px(9.))
                    .bg(pal.accent)
                    .text_color(pal.on_accent)
                    .text_size(px(14.))
                    .child("Add status")
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.status_editing = true;
                        cx.notify();
                    })),
            )
            .into_any_element();
    }

    let contacts = app.status_contacts();
    let count = app.status_audience.recipients(&contacts).len();
    let summary = format!("{} · {count} recipients", app.status_audience.mode.label());
    let narrow = f32::from(window.viewport_size().width) < app.settings.sidebar_width as f32 + 500.;
    let available = f32::from(window.viewport_size().width)
        - crate::runtime::RAIL
        - if narrow {
            0.
        } else {
            app.settings.sidebar_width as f32
        };
    let content_w = (available - 32.).clamp(200., 410.);
    let bg_colors: [u32; 6] = [
        0xFF144D37, 0xFF1E3A8A, 0xFF6B21A8, 0xFF9F1239, 0xFFB45309, 0xFF1F2937,
    ];
    let mut swatches = div().flex().items_center().gap(px(8.0));
    for c in bg_colors {
        let sel = app.status_bg_argb == c;
        swatches = swatches.child(
            div()
                .id(SharedString::from(format!("st_bg_{c:x}")))
                .w(px(28.0))
                .h(px(28.0))
                .rounded_full()
                .bg(argb_to_hsla(c))
                .border_2()
                .border_color(if sel { rgb(0xFFFFFF) } else { rgba(0x00000000) })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.status_bg_argb = c;
                    cx.notify();
                })),
        );
    }

    let mut aud_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(6.0));
    for aud in StatusAudience::ALL {
        let active = app.status_audience.mode == aud;
        aud_row = aud_row.child(
            div()
                .id(SharedString::from(format!("st_aud_{:?}", aud)))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(14.0))
                .bg(if active {
                    pal.accent_dim
                } else {
                    pal.bg_chrome
                })
                .text_size(px(12.0))
                .text_color(if active { pal.accent } else { pal.text_muted })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.status_audience.mode != aud {
                        this.status_audience.mode = aud;
                        this.status_audience.selected.clear();
                    }
                    cx.notify();
                }))
                .child(aud.label()),
        );
    }

    if app.status_picker_open {
        let mode = app.status_audience.mode;
        let query = app
            .status_contact_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let hide_contacts = app.privacy_blur.enabled && app.privacy_blur.blur_contacts;
        let mut rows = div()
            .id("status_recipients")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if contacts.is_empty() {
            rows = rows.child(
                div()
                    .p(px(14.))
                    .child("No saved contacts with a synced phone number."),
            );
        } else if hide_contacts {
            rows = rows.child(
                div()
                    .p(px(14.))
                    .child("Turn off contact blur to choose recipients."),
            );
        } else {
            let mut matches = 0;
            for (jid, label) in contacts {
                if !query.is_empty()
                    && !label.to_lowercase().contains(&query)
                    && !jid
                        .split('@')
                        .next()
                        .unwrap_or_default()
                        .contains(query.trim_start_matches('+'))
                {
                    continue;
                }
                matches += 1;
                let selected =
                    mode == StatusAudience::Contacts || app.status_audience.selected.contains(&jid);
                rows = rows.child(
                    div()
                        .id(SharedString::from(format!("st_contact_{jid}")))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(12.))
                        .h(px(44.))
                        .when(mode != StatusAudience::Contacts, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(pal.bg_hover))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if !app.status_audience.selected.remove(&jid) {
                                        app.status_audience.selected.insert(jid.clone());
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .size(px(16.))
                                .rounded_full()
                                .border_2()
                                .border_color(if selected { pal.accent } else { pal.text_muted })
                                .when(selected, |d| d.bg(pal.accent)),
                        )
                        .child(div().flex_1().truncate().child(label)),
                );
            }
            if matches == 0 {
                rows = rows.child(div().p(px(14.)).child("No matching contacts."));
            }
        }
        return div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(pal.bg_app)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(content_w))
                    .h_full()
                    .max_h(px(610.))
                    .flex()
                    .flex_col()
                    .py(px(20.))
                    .gap(px(12.))
                    .text_color(pal.text_primary)
                    .text_size(px(14.))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Status privacy"),
                    )
                    .child(aud_row)
                    .child(div().text_color(pal.text_secondary).child(match mode {
                        StatusAudience::Contacts => {
                            "All saved contacts with a synced phone number."
                        }
                        StatusAudience::AllowList => "Select the contacts who can see this status.",
                        StatusAudience::DenyList => "Select contacts to exclude from this status.",
                    }))
                    .when(!hide_contacts, |d| {
                        d.child(
                            div()
                                .w_full()
                                .rounded(px(10.))
                                .bg(pal.bg_list)
                                .px(px(12.))
                                .py(px(9.))
                                .child(app.status_contact_search.clone()),
                        )
                    })
                    .child(rows)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(format!("{count} recipients"))
                            .child(
                                div()
                                    .id("status_privacy_done")
                                    .rounded_full()
                                    .bg(pal.accent)
                                    .text_color(pal.on_accent)
                                    .px(px(20.))
                                    .py(px(9.))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.status_picker_open = false;
                                        app.save_audience();
                                        cx.notify();
                                    }))
                                    .child("Done"),
                            ),
                    ),
            )
            .into_any_element();
    }

    let mut font_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(6.0));
    for ft in StatusFont::ALL {
        let active = app.status_font == ft;
        font_row = font_row.child(
            div()
                .id(SharedString::from(format!("st_fnt_{:?}", ft)))
                .px(px(10.0))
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
                    this.status_font = ft;
                    cx.notify();
                }))
                .child(ft.label()),
        );
    }

    let attachment = app.status_attachment.as_ref();
    let voice = matches!(attachment, Some(StatusAttachment::Voice(_)));
    let card_height = (f32::from(window.viewport_size().height) - 295.).clamp(240., 520.);
    div()
        .id("status_composer")
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(pal.bg_app)
        .p(px(16.0))
        .gap(px(12.0))
        .child(
            div()
                .w(px(content_w))
                .flex()
                .justify_between()
                .items_center()
                .text_color(pal.text_primary)
                .child("Add status")
                .child(
                    div()
                        .id("status_cancel")
                        .cursor_pointer()
                        .p(px(8.))
                        .child(
                            svg()
                                .path("icons/close.svg")
                                .size(px(18.))
                                .text_color(pal.text_primary),
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.close_status(cx))),
                ),
        )
        .child(
            div()
                .w(px(content_w.min(360.)))
                .h(px(card_height))
                .flex_shrink_0()
                .rounded(px(18.0))
                .bg(if attachment.is_some() {
                    pal.bg_chrome.into()
                } else {
                    argb_to_hsla(app.status_bg_argb)
                })
                .p(px(16.0))
                .gap(px(10.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .shadow_lg()
                .when_some(attachment, |d, item| {
                    let hidden = app.privacy_blur.enabled && app.privacy_blur.blur_media;
                    let (path, frame, duration) = match item {
                        StatusAttachment::Photo(path, frame) => (path, Some(frame), None),
                        StatusAttachment::Video(path, frame, _, seconds) => {
                            (path, Some(frame), Some(seconds))
                        }
                        StatusAttachment::Voice(path) => (path, None, None),
                    };
                    let name = if hidden {
                        "Selected file".into()
                    } else {
                        let file = path.file_name().unwrap_or_default().to_string_lossy();
                        match duration {
                            Some(s) => format!("{}:{:02} · {file}", s / 60, s % 60),
                            None => file.into_owned(),
                        }
                    };
                    d.when_some(frame.filter(|_| !hidden), |d, frame| {
                        d.child(
                            img(frame.clone())
                                .w_full()
                                .h(px(card_height - 160.))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_center()
                            .text_size(px(13.))
                            .text_color(pal.text_primary)
                            .child(name),
                    )
                    .child(
                        div()
                            .id("remove_status_attachment")
                            .text_color(pal.accent)
                            .text_size(px(13.))
                            .cursor_pointer()
                            .child("Remove file")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.cancel_status_pick();
                                app.status_attachment = None;
                                cx.notify();
                            })),
                    )
                    .when(!voice, |d| {
                        d.child(
                            div()
                                .text_size(px(13.))
                                .text_color(pal.text_muted)
                                .child("Caption (optional)"),
                        )
                    })
                })
                .when(!voice, |d| {
                    d.child(
                        div()
                            .w_full()
                            .rounded(px(12.))
                            .bg(pal.bg_list)
                            .px(px(12.))
                            .py(px(9.))
                            .child(app.status_draft_input.clone()),
                    )
                }),
        )
        .when(attachment.is_none(), |d| d.child(swatches).child(font_row))
        .child(
            div()
                .id("status_privacy")
                .cursor_pointer()
                .text_size(px(13.))
                .px(px(14.))
                .py(px(8.))
                .rounded_full()
                .bg(pal.bg_chrome)
                .text_color(pal.accent)
                .child(summary)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.status_contact_search
                        .update(cx, |input, cx| input.clear(cx));
                    app.status_picker_open = true;
                    cx.notify();
                })),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .w(px(content_w))
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .id("btn_st_post_text")
                        .px(px(18.0))
                        .py(px(9.0))
                        .rounded(px(20.0))
                        .bg(pal.accent)
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.on_accent)
                        .when(!app.status_picking, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.publish_status(cx)))
                        })
                        .child(if app.status_picking {
                            "Preparing…"
                        } else {
                            "Post status"
                        }),
                )
                .child(
                    div()
                        .id("btn_st_post_photo")
                        .px(px(14.0))
                        .py(px(9.0))
                        .rounded(px(20.0))
                        .bg(pal.bg_chrome)
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_status_file(MediaKind::Image, cx);
                        }))
                        .child("Photo"),
                )
                .child(
                    div()
                        .id("btn_st_post_video")
                        .px(px(14.0))
                        .py(px(9.0))
                        .rounded(px(20.0))
                        .bg(pal.bg_chrome)
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_status_file(MediaKind::Video, cx);
                        }))
                        .child("Video"),
                )
                .child(
                    div()
                        .id("btn_st_post_audio")
                        .px(px(14.0))
                        .py(px(9.0))
                        .rounded(px(20.0))
                        .bg(pal.bg_chrome)
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_status_file(MediaKind::Audio, cx);
                        }))
                        .child("Voice note"),
                ),
        )
        .into_any_element()
}

/// Shared inline and fullscreen status viewer.
pub fn render_status_viewer_card(
    app: &WaGpuiApp,
    st: &StatusUpdateItem,
    window: &gpui::Window,
    pal: Palette,
    fullscreen: bool,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let sender_user = app.avatar_key(&st.sender_jid);
    let sender_items: Vec<&StatusUpdateItem> = app
        .status_updates
        .iter()
        .rev()
        .filter(|u| app.avatar_key(&u.sender_jid) == sender_user)
        .collect();
    let active_pos = sender_items.iter().position(|u| u.id == st.id).unwrap_or(0);

    let viewport = window.viewport_size();
    let (card_w, card_h) = crate::runtime::status_card_size(
        viewport.width.into(),
        viewport.height.into(),
        app.settings.sidebar_width as f32,
        fullscreen,
    );
    let own_status = app.is_own_jid(&st.sender_jid);
    let hidden = app.privacy_blur.enabled && app.privacy_blur.blur_media;
    let display_name = if own_status {
        "My status".into()
    } else if app.privacy_blur.enabled && app.privacy_blur.blur_contacts {
        "Status".into()
    } else {
        app.resolve_status_sender_name(st)
    };
    let avatar = if app.privacy_blur.enabled && app.privacy_blur.blur_profile_pics {
        app.lookup_blurred_avatar(&st.sender_jid)
    } else {
        app.lookup_avatar(&st.sender_jid)
    };
    let progress = app.story_progress;

    // Segmented progress bar at top of 9:16 card
    let count = sender_items.len().max(1);
    let gap = (card_w / (count as f32 * 3.)).clamp(0., 4.);
    let mut segs = div().flex().flex_row().gap(px(gap)).w_full();
    for (i, item) in sender_items.iter().enumerate() {
        let id = item.id.clone();
        let fill_pct = if i < active_pos {
            1.0
        } else if i == active_pos {
            progress.clamp(0., 1.)
        } else {
            0.0
        };
        segs = segs.child(
            div()
                .id(("story-segment", i))
                .flex_1()
                .py(px(5.))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, _, cx| app.select_status(&id, cx)))
                .child(
                    div()
                        .h(px(3.))
                        .w_full()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(rgba(0xFFFFFF44))
                        .child(div().h_full().w(gpui::relative(fill_pct)).bg(rgb(0xFFFFFF))),
                ),
        );
    }

    // Resolve visual content: playing video frame -> full-res image -> blurred thumbnail (while downloading) -> styled text card
    let video_frame = app
        .story_video_player
        .as_ref()
        .filter(|v| v.id == st.id)
        .and_then(|v| v.current_handle().cloned());
    let full_img = st
        .media
        .as_ref()
        .and_then(|a| a.local_path.as_ref())
        .and_then(|p| app.media_images.get(p).cloned());
    let thumb_img = st
        .media
        .as_ref()
        .and_then(|a| a.thumb_path.as_ref())
        .and_then(|p| app.media_images.get(p).cloned());

    let is_video = st
        .media
        .as_ref()
        .is_some_and(|a| matches!(a.kind, MediaKind::Video | MediaKind::Gif));
    let is_audio = st
        .media
        .as_ref()
        .is_some_and(|a| a.kind == MediaKind::Audio);
    let downloading =
        app.status_downloads.active(&st.id) || app.story_audio_pending.as_ref() == Some(&st.id);
    let unavailable = st.media.as_ref().is_some_and(|a| {
        if let Some(path) = &a.local_path {
            if is_video {
                app.story_video_player.is_none()
            } else if is_audio {
                !downloading && app.story_audio.is_none()
            } else {
                app.image_failed(path)
            }
        } else {
            !downloading
        }
    });

    let has_caption = st.media.is_some()
        && !st.body.trim().is_empty()
        && !(app.privacy_blur.enabled && app.privacy_blur.blur_messages);
    let caption_height = (card_h * 0.18).min(104.);
    let header = 84.;
    let footer =
        (if own_status { 60. } else { 116. }) + if has_caption { caption_height + 8. } else { 0. };
    let stage_visual: AnyElement = if (hidden && st.media.is_some())
        || (app.privacy_blur.enabled && app.privacy_blur.blur_messages && st.media.is_none())
    {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(pal.bg_chrome)
            .text_color(pal.text_muted)
            .child("Status hidden")
            .into_any_element()
    } else if is_audio && let Some(audio) = app.story_audio.as_ref() {
        let length = audio.duration_secs.round() as u32;
        let weak = cx.weak_entity();
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(14.))
            .bg(pal.bg_chrome)
            .text_color(pal.text_primary)
            .child(format!("Voice update · {}:{:02}", length / 60, length % 60))
            .child(canvas_fx::scrubbable_waveform(
                format!("status_voice_{}", st.id),
                &audio.peaks,
                audio.progress(),
                audio.is_playing(),
                pal,
                move |fraction, _, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        if let Some(player) = app.story_audio.as_ref() {
                            player.seek_fraction(fraction);
                            app.story_progress = fraction;
                            cx.notify();
                        }
                    });
                },
            ))
            .into_any_element()
    } else if st.media.is_some() {
        let id = st.id.clone();
        let frame = video_frame.or(full_img).or(thumb_img);
        div()
            .relative()
            .size_full()
            .when_some(frame, |d, image| {
                d.child(img(image).size_full().object_fit(ObjectFit::Contain))
            })
            .when(downloading || unavailable, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id("status_media_state")
                                .px(px(14.))
                                .py(px(8.))
                                .rounded_full()
                                .bg(rgba(0x000000B0))
                                .text_size(px(12.5))
                                .text_color(rgb(0xFFFFFF))
                                .when(unavailable, |d| {
                                    d.cursor_pointer().on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            cx.stop_propagation();
                                            app.retry_status(&id, cx);
                                        },
                                    ))
                                })
                                .child(if unavailable {
                                    "Media unavailable · Retry"
                                } else {
                                    "Downloading…"
                                }),
                        ),
                )
            })
            .into_any_element()
    } else {
        let bg = argb_to_hsla(st.background_argb.unwrap_or(0xFF144D37));
        let link = if app.settings.disable_link_previews {
            None
        } else {
            formatting::extract_urls(&st.body).into_iter().next()
        };
        let link_height = if link.is_some() { 52. } else { 0. };
        div()
            .size_full()
            .bg(bg)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(status_text(
                window,
                &st.body,
                card_w - 36.,
                (card_h - header - footer - link_height).max(18.),
                32,
                &st.id,
            ))
            .when_some(link, |d, url| {
                d.child(
                    div()
                        .id("story-link")
                        .mt(px(10.))
                        .rounded(px(10.))
                        .w(px((card_w - 36.).max(1.)))
                        .px(px(12.))
                        .py(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .bg(rgba(0x00000066))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0x00000088)))
                        .text_color(rgb(0xffffff))
                        .text_size(px(13.))
                        .child(
                            svg()
                                .path("icons/link_chain.svg")
                                .size(px(16.))
                                .text_color(rgb(0xffffff)),
                        )
                        .child(div().min_w_0().flex_1().truncate().child(url.clone()))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            if !app.story_paused {
                                app.toggle_story_pause(cx);
                            }
                            if crate::os_integration::open_url_in_browser(&url).is_err() {
                                app.notice_banner =
                                    Some("Could not open the link in your browser.".into());
                                cx.notify();
                            }
                        })),
                )
            })
            .into_any_element()
    };

    let st_id_like = st.id.clone();
    let st_sender_like = st.sender_jid.clone();
    let st_id_reply = st.id.clone();
    let st_sender_reply = st.sender_jid.clone();
    let st_prev_reply = st.body.clone();
    let st_sender_mute = st.sender_jid.clone();
    let st_id_rev = st.id.clone();
    let muted = app.status_muted(&st.sender_jid);

    // Quick emoji reaction bar (Apple sprites — zero tofu!)
    let st_quick = ["😍", "😂", "😮", "😢", "🙏", "👏", "🎉", "💯"];
    emoji_sprites::warm_batch(st_quick);
    let reaction_size = ((card_w - 28.) / 8. - 8.).clamp(12., 24.);
    let mut quick_rx = div().flex().items_center().justify_between();
    for em in st_quick {
        let em_s = em.to_string();
        let sid = st.id.clone();
        let sjid = st.sender_jid.clone();
        quick_rx = quick_rx.child(
            div()
                .id(SharedString::from(format!("st_rx_{em}")))
                .p(px(4.0))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xFFFFFF22)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.react_to_status(&sid, &sjid, &em_s, cx);
                }))
                .child(emoji_sprites::render_emoji_cached_gpui(em, reaction_size)),
        );
    }

    let pending_view =
        (app.status_ready() && !app.viewed_status_ids.contains(&st.id)).then(|| st.id.clone());
    let weak = cx.weak_entity();
    let liked = app.liked_status_ids.contains(&st.id);
    let story_card = div()
        .on_children_prepainted(move |children, window, cx| {
            let Some(id) = &pending_view else { return };
            if !window.is_window_active()
                || !children
                    .first()
                    .is_some_and(|bounds| bounds.intersects(&window.content_mask().bounds))
            {
                return;
            }
            let weak = weak.clone();
            let id = id.clone();
            window.defer(cx, move |window, cx| {
                if window.is_window_active() {
                    let _ = weak.update(cx, |app, cx| app.status_displayed(&id, cx));
                }
            });
        })
        .relative()
        .w(px(card_w))
        .h(px(card_h))
        .rounded(px(16.0))
        .overflow_hidden()
        .bg(rgb(0x090A0A))
        .shadow_lg()
        .child(
            div()
                .id("status_visual")
                .size_full()
                .pt(px(header))
                .pb(px(footer))
                .overflow_hidden()
                .child(stage_visual)
                .when(!fullscreen, |d| {
                    d.cursor_pointer().on_click(cx.listener(|app, _, _, cx| {
                        app.story_fullscreen = true;
                        app.ensure_motion_loop_if_needed(cx);
                        cx.notify();
                    }))
                }),
        )
        // Top overlay header (progress bars + avatar + resolved contact name + controls)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .px(px(14.0))
                .pt(px(7.0))
                .pb(px(16.0))
                .bg(rgba(0x00000088))
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(segs)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .flex_1()
                                .min_w_0()
                                .child(if let Some(h) = avatar {
                                    img(h)
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .rounded_full()
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element()
                                } else {
                                    div()
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .rounded_full()
                                        .bg(pal.bg_hover)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(rgb(0xFFFFFF))
                                        .child(
                                            display_name
                                                .chars()
                                                .next()
                                                .unwrap_or('?')
                                                .to_ascii_uppercase()
                                                .to_string(),
                                        )
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_1()
                                        .min_w_0()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(14.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(rgb(0xFFFFFF))
                                                .truncate()
                                                .child(display_name),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .truncate()
                                                .text_color(rgba(0xFFFFFFBB))
                                                .child(format!(
                                                    "{} at {}",
                                                    formatting::format_date_divider(st.ts),
                                                    formatting::format_local_time(st.ts)
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("st_btn_pause")
                                        .p(px(6.0))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_story_pause(cx);
                                        }))
                                        .child(
                                            svg()
                                                .path(if app.story_paused {
                                                    "icons/play.svg"
                                                } else {
                                                    "icons/pause.svg"
                                                })
                                                .size(px(16.0))
                                                .text_color(rgb(0xFFFFFF)),
                                        ),
                                )
                                .when_some(app.story_video_player.as_ref(), |d, player| {
                                    d.child(
                                        div()
                                            .id("st_video_sound")
                                            .p(px(6.))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgba(0xffffff22)))
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                if let Some(video) = app.story_video_player.as_mut()
                                                {
                                                    video.toggle_mute();
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                svg()
                                                    .path(if player.muted {
                                                        "icons/mute.svg"
                                                    } else {
                                                        "icons/volume.svg"
                                                    })
                                                    .size(px(16.))
                                                    .text_color(rgb(0xffffff)),
                                            ),
                                    )
                                })
                                .when(!own_status, |d| {
                                    d.child(
                                        div()
                                            .id("st_btn_mute")
                                            .p(px(6.0))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.mute_status_sender(&st_sender_mute, cx);
                                            }))
                                            .text_size(px(12.))
                                            .text_color(rgb(0xffffff))
                                            .child(if muted { "Unmute" } else { "Mute" }),
                                    )
                                })
                                .when(own_status, |d| {
                                    d.child(
                                        div()
                                            .id("st_btn_revoke")
                                            .p(px(6.0))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.revoke_status(&st_id_rev, cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/delete.svg")
                                                    .size(px(16.0))
                                                    .text_color(pal.danger),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("st_btn_close")
                                        .p(px(6.0))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.close_status(cx);
                                        }))
                                        .child(
                                            svg()
                                                .path("icons/close.svg")
                                                .size(px(18.0))
                                                .text_color(rgb(0xFFFFFF)),
                                        ),
                                ),
                        ),
                ),
        )
        // Bottom overlay (caption + quick reactions + reply bar + heart like)
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .px(px(14.0))
                .py(px(12.0))
                .bg(rgba(0x000000AA))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .when(has_caption, |d| {
                    d.child(div().flex().justify_center().child(status_text(
                        window,
                        &st.body,
                        card_w - 32.,
                        caption_height,
                        15,
                        &st.id,
                    )))
                })
                .when(own_status, |d| {
                    let viewers = app.status_viewers.len();
                    let mut d = d;
                    if app.show_status_viewers {
                        let mut rows = div()
                            .id("story_viewer_list")
                            .max_h(px(card_h * 0.4))
                            .overflow_y_scroll()
                            .text_color(rgb(0xffffff))
                            .text_size(px(13.));
                        for viewer in &app.status_viewers {
                            let name = if app.privacy_blur.enabled && app.privacy_blur.blur_contacts
                            {
                                "Contact".into()
                            } else {
                                app.resolve_contact_label(&viewer.viewer_jid)
                            };
                            rows = rows.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .py(px(7.))
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .when(viewer.liked, |row| {
                                        row.child(
                                            svg()
                                                .path("icons/heart.svg")
                                                .size(px(16.))
                                                .text_color(rgb(0xff6383)),
                                        )
                                    })
                                    .child(formatting::format_local_time(viewer.ts)),
                            );
                        }
                        d = d.child(rows);
                    }
                    d.child(
                        div()
                            .id("status_viewers_toggle")
                            .text_center()
                            .text_color(rgb(0xffffff))
                            .text_size(px(14.))
                            .when(viewers > 0, |d| {
                                d.cursor_pointer().on_click(cx.listener(|app, _, _, cx| {
                                    app.show_status_viewers = !app.show_status_viewers;
                                    if app.show_status_viewers && !app.story_paused {
                                        app.toggle_story_pause(cx);
                                    }
                                    cx.notify();
                                }))
                            })
                            .child(if app.show_status_viewers {
                                "Hide viewers".into()
                            } else {
                                format!("Viewed by {viewers}")
                            }),
                    )
                })
                .when(!own_status, |d| {
                    d.child(quick_rx).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .rounded_full()
                                    .bg(rgba(0xFFFFFF1F))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|app, _, _, cx| {
                                            if !app.story_paused {
                                                app.toggle_story_pause(cx);
                                            }
                                        }),
                                    )
                                    .child(app.status_reply_input.clone()),
                            )
                            .child(
                                div()
                                    .id("st_btn_like")
                                    .p(px(9.0))
                                    .rounded_full()
                                    .bg(if liked {
                                        rgb(0xb52142)
                                    } else {
                                        rgba(0xFFFFFF1F)
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xFFFFFF33)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.like_status(&st_id_like, &st_sender_like, cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/heart.svg")
                                            .size(px(17.0))
                                            .text_color(rgb(0xffffff)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("st_btn_send_reply")
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .rounded_full()
                                    .bg(pal.accent)
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.send_status_reply(
                                            &st_sender_reply,
                                            &st_id_reply,
                                            &st_prev_reply,
                                            cx,
                                        );
                                    }))
                                    .child("Send"),
                            ),
                    )
                }),
        );

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_1()
        .size_full()
        .bg(if fullscreen {
            rgba(0x000000EC)
        } else {
            pal.bg_app
        })
        .gap(px(10.0))
        .child(
            div()
                .id("st_prev_btn")
                .w(px(42.0))
                .h(px(42.0))
                .rounded_full()
                .bg(rgba(0xFFFFFF1C))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xFFFFFF30)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.step_status(-1, cx);
                }))
                .child(
                    svg()
                        .path("icons/chevron_left.svg")
                        .size(px(22.0))
                        .text_color(rgb(0xFFFFFF)),
                ),
        )
        .child(story_card)
        .child(
            div()
                .id("st_next_btn")
                .w(px(42.0))
                .h(px(42.0))
                .rounded_full()
                .bg(rgba(0xFFFFFF1C))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xFFFFFF30)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.step_status(1, cx);
                }))
                .child(
                    svg()
                        .path("icons/chevron_right.svg")
                        .size(px(22.0))
                        .text_color(rgb(0xFFFFFF)),
                ),
        )
        .into_any_element()
}

fn status_text(
    window: &gpui::Window,
    text: &str,
    width: f32,
    height: f32,
    max: u32,
    id: &str,
) -> AnyElement {
    let width = width.max(1.);
    let text = SharedString::from(text.replace("\r\n", "\n"));
    let run = gpui::TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color: rgb(0xFFFFFF).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let fits = |size: u32| {
        let line_height = px((size as f32 * 1.36).ceil());
        window
            .text_system()
            .shape_text(
                text.clone(),
                px(size as f32),
                std::slice::from_ref(&run),
                Some(px(width)),
                None,
            )
            .is_ok_and(|lines| {
                let mut used = 0.;
                for line in lines {
                    let bounds = line.size(line_height);
                    if bounds.width > px(width) {
                        return false;
                    }
                    used += f32::from(bounds.height);
                }
                used <= height
            })
    };
    let mut low = 13;
    let mut high = max;
    while low < high {
        let mid = (low + high).div_ceil(2);
        if fits(mid) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let size = low as f32;
    let content = div()
        .w(px(width))
        .flex_shrink_0()
        .text_center()
        .whitespace_normal()
        .line_height(px((size * 1.36).ceil()))
        .text_size(px(size))
        .text_color(rgb(0xFFFFFF))
        .child(text.clone());
    div()
        .id(SharedString::from(format!("status_text_{id}")))
        .w(px(width))
        .h(px(height))
        .flex()
        .flex_col()
        .when(fits(low), |d| d.justify_center())
        .overflow_y_scroll()
        .child(content)
        .into_any_element()
}
