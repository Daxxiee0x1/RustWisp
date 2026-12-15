//! Native timeline rows, including formatted text, media and interactions.

use crate::emoji_sprites;
use crate::formatting;
use crate::message_text::MessageText;
use crate::store::sqlite::MessageRow;
use crate::types::{
    InteractiveReplyKind, MediaAttachment, MediaKind, MessageDirection, MessageStatus,
};
use crate::ui::app::{ContextMenuState, PaneView, WaGpuiApp, chat_listener};
use crate::ui::canvas_fx;
use crate::ui::theme::{Palette, file_badge_color, label_color, sender_name_color};
use crate::wa_bridge::WaCommand;
use gpui::{
    AnyElement, Context, FontStyle, IntoElement, MouseButton,
    MouseDownEvent, ObjectFit, RenderImage, SharedString, StrikethroughStyle, Styled, StyledImage,
    StyledText, UnderlineStyle, div, img, prelude::*, px, rgb, rgba, svg,
};
use std::ops::Range;
use std::sync::Arc;

mod privacy;
mod text;
use privacy::Blur;
pub(crate) use text::SelectionGroup;
use text::FormattedText;

// The list asks for min-content height. A message is instead a complete vertical
// stack at one definite logical width. Lay out its real subtree once, and give
// the list a leaf with that exact extent. Prepaint and paint reuse those nodes.
struct TimelineRow {
    content: AnyElement,
    width: gpui::Pixels,
}

impl IntoElement for TimelineRow {
    type Element = Self;
    fn into_element(self) -> Self { self }
}

impl gpui::Element for TimelineRow {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }

    fn request_layout(
        &mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>,
        window: &mut gpui::Window, cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        let extent = self.content.layout_as_root(
            gpui::size(gpui::AvailableSpace::Definite(self.width), gpui::AvailableSpace::MaxContent),
            window, cx,
        );
        let mut style = gpui::Style::default();
        style.size.width = self.width.into();
        style.size.height = extent.height.ceil().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>, _: &mut (), window: &mut gpui::Window, cx: &mut gpui::App,
    ) {
        let _ = self.content.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>, _: &mut (), _: &mut (),
        window: &mut gpui::Window, cx: &mut gpui::App,
    ) {
        self.content.paint(window, cx);
    }
}

pub(crate) fn render_message_row(
    app: &WaGpuiApp,
    pane: &PaneView<'_>,
    width: f32,
    m: &MessageRow,
    is_group: bool,
    is_first_in_burst: bool,
    show_date_divider: bool,
    info: bool,
    pal: Palette,
    window: &mut gpui::Window,
    cx: &mut Context<WaGpuiApp>,
    selection: SelectionGroup,
    on_visible: impl Fn(bool, f32) + 'static,
) -> AnyElement {
    let _timer = crate::profile::Timer::new("message_row");
    let width = width.floor().max(1.);
    let row = |content| TimelineRow { content, width: px(width) }.into_any_element();
    let is_out = m.direction == MessageDirection::Outgoing;
    let msg_id = m.id.clone();
    let sender_raw = m.sender.clone();
    let row_group: SharedString = SharedString::from(format!("mgrp_{}_{}", m.chat_jid, m.id.as_str()));
    let config = app.privacy_blur;
    let privacy = Blur::new(config);
    let messages = privacy.when_enabled(config.blur_messages);
    let contacts = privacy.when_enabled(config.blur_contacts);
    let avatars = privacy.when_enabled(config.blur_profile_pics);

    let inset = (width * 0.045).clamp(10., 52.);
    let reserve = if is_group && !is_out { 46. } else { 10. };
    let actions = if info { 0. } else { 96. };
    let bubble_limit =
        (width - inset * 2. - reserve - actions - if pane.multi_select_mode { 26. } else { 0. })
            .clamp(128., 520.);
    let mut wrapper = div()
        .on_children_prepainted(move |children, window, _| {
            let mask = window.content_mask().bounds;
            // The last child is the message; a divider by itself is not a read.
            let Some(b) = children.last().filter(|b| b.intersects(&mask)) else { return };
            let height = f32::from(b.bottom().min(mask.bottom()) - b.top().max(mask.top()));
            let extent = f32::from(b.size.height.min(mask.size.height));
            on_visible(extent > 0. && height >= extent * 0.55, f32::from(b.bottom() - mask.bottom()));
        })
        .id(SharedString::from(format!("msg_row_{}_{}", m.chat_jid, m.id.as_str())))
        .group(row_group.clone())
        .flex()
        .flex_col()
        .w(px(width))
        .flex_shrink_0()
        .px(px(inset))
        .pt(px(if is_first_in_burst { 10.0 } else { 2.0 }))
        .pb(px(1.0));

    if show_date_divider {
        wrapper = wrapper.child(
            div().w(px((width - 2. * inset).max(1.))).flex().justify_center().py(px(8.0)).child(
                div()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .bg(pal.bg_date_pill)
                    .text_size(px(12.0))
                    .text_color(pal.text_muted)
                    .child(formatting::format_date_divider(m.ts)),
            ),
        );
    }

    if !info && pane.unread_divider_msg_id.as_deref() == Some(m.id.as_str()) && pane.unread_divider_count > 0
    {
        let label = if pane.unread_divider_count == 1 {
            "1 UNREAD MESSAGE".to_string()
        } else {
            format!("{} UNREAD MESSAGES", pane.unread_divider_count)
        };
        wrapper = wrapper.child(
            div().w(px((width - 2. * inset).max(1.))).flex().justify_center().py(px(8.0)).child(
                div()
                    .px(px(14.0))
                    .py(px(5.0))
                    .rounded(px(14.0))
                    .bg(pal.accent_dim)
                    .border_1()
                    .border_color(pal.accent)
                    .text_size(px(11.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(pal.accent)
                    .child(label),
            ),
        );
    }

    if let Some(key) = m.rich.setting_notice.as_deref() {
        let timer = key == "timer";
        let notice = div()
            .id("setting_notice")
            .max_w(px((width - 2. * inset).clamp(1., 460.)))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(pal.bg_date_pill)
            .text_size(px(12.5))
            .text_color(pal.text_secondary)
            .text_center()
            .child(m.body.clone())
            .when(timer, |d| {
                d.cursor_pointer()
                    .on_click(chat_listener(cx, &m.chat_jid, |this, _, _, cx| {
                        this.inspected_contact_jid = None;
                        this.right_drawer = crate::ui::app::RightDrawerMode::Disappearing;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .mt(px(3.))
                            .text_color(pal.accent)
                            .child("Change timer"),
                    )
            });
        return row(
            wrapper
                .child(div().flex().justify_center().py(px(4.)).child(notice))
                .into_any_element(),
        );
    }

    // Sticker messages render frameless (no bubble background) just like WhatsApp Web.
    let is_sticker = m
        .media
        .as_ref()
        .is_some_and(|a| a.kind == MediaKind::Sticker);

    if is_sticker && !m.deleted && !m.rich.view_once {
        return row(wrapper
            .child(render_sticker_row(
                app,
                m,
                row_group,
                width,
                info,
                is_out,
                is_group,
                is_first_in_burst,
                &privacy,
                pal,
                cx,
            ))
            .into_any_element());
    }

    let bubble_bg = if is_out {
        pal.bg_outgoing
    } else {
        pal.bg_incoming
    };

    // Keep legacy loading labels out of the caption without changing stored text.
    let caption = if m.media.as_ref().is_some_and(|a| a.kind == MediaKind::Image)
        && matches!(m.body.trim(), "Loading photo..." | "Loading photo…") {
        ""
    } else { m.body.as_str() };
    let mut extra_width: f32 = if m.reply_to.is_some() { 240. } else { 0. };
    if m.forwarded {
        extra_width = extra_width.max(108.);
    }
    if m.rich.poll.is_some()
        || m.rich.event.is_some()
        || m.rich.comment.is_some()
        || m.rich.contact.is_some()
        || m.rich.product.is_some()
        || m.rich.order.is_some()
        || m.rich.group_invite.is_some()
        || m.rich.call_bubble.is_some()
        || m.rich.location.is_some()
        || m.rich.live_location.is_some()
        || m.rich.interactive.is_some()
        || m.rich.link_preview.is_some()
        || m.rich.undecryptable
        || m.deleted
        || m.rich.view_once
    {
        extra_width = extra_width.max(290.);
    }
    let mut bubble = div()
        .id(SharedString::from(format!("bub_{}", m.id.as_str())))
        .relative()
        .when_some(privacy.hover_target(), |d, target| d.child(target))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .max_w(px(bubble_limit))
        .bg(bubble_bg)
        .rounded_tl(px(if !is_out && is_first_in_burst {
            2.0
        } else {
            8.0
        }))
        .rounded_tr(px(if is_out && is_first_in_burst {
            2.0
        } else {
            8.0
        }))
        .rounded_bl(px(8.0))
        .rounded_br(px(8.0))
        .px(px(9.0))
        .pt(px(6.0))
        .pb(px(6.0))
        .gap(px(3.0));

    let ctx_mid = m.id.clone();
    let ctx_jid = m.chat_jid.clone();
    let ctx_body = m.body.clone();
    let ctx_starred = m.starred;
    let ctx_ts = m.ts;
    bubble = bubble.on_mouse_down(
        MouseButton::Right,
        chat_listener(cx, &m.chat_jid, move |this, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.show_chat_menu = false;
            this.show_header_menu = false;
            this.message_actions_target = None;
            this.context_menu = Some(ContextMenuState::Message {
                msg_id: ctx_mid.clone(),
                chat_jid: ctx_jid.clone(),
                body: ctx_body.clone(),
                outgoing: is_out,
                starred: ctx_starred,
                ts: ctx_ts,
                pos: ev.position,
            });
            cx.notify();
        }),
    );

    // Group incoming sender header: clicking opens Contact Info drawer WITHOUT leaving the group!
    if is_group && !is_out && is_first_in_burst {
        let (sender_label, sender_sub) = app.resolve_group_sender_header(&m.sender);
        let sender_width = measure_line(window, &sender_label, 12.8, pal) * 1.12
            + sender_sub
                .as_deref()
                .map_or(0., |v| 12. + measure_line(window, v, 11., pal));
        extra_width = extra_width.max(sender_width);
        let name_col = sender_name_color(&m.sender, pal.is_dark);
        let click_sender = sender_raw.clone();
        let mut hdr = div()
            .id(SharedString::from(format!("snd_hdr_{}", m.id.as_str())))
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .justify_between()
            .gap(px(10.0))
            .cursor_pointer()
            .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                this.inspect_contact_in_drawer(&click_sender, cx);
            }))
            .child(
                div()
                    .text_size(px(12.8))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(name_col).min_w_0().truncate()
                    .child(contacts.text(sender_label)),
            );
        if let Some(sub) = sender_sub {
            hdr = hdr.child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_muted)
                    .child(contacts.text(sub)),
            );
        }
        bubble = bubble.child(hdr);
    }

    if m.forwarded && !m.deleted {
        bubble = bubble.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .child(
                    svg()
                        .path("icons/forward.svg")
                        .size(px(12.0))
                        .text_color(pal.text_muted),
                )
                .child("Forwarded"),
        );
    }

    // Reply quote block
    if let Some(q) = &m.reply_to {
        let q_sender = app.resolve_contact_label(&q.sender);
        let q_col = sender_name_color(&q.sender, pal.is_dark);
        let q_target_id = q.message_id.clone();
        let q_prev_resolved =
            formatting::strip_mention_markers(&app.resolve_message_body(&q.preview));
        bubble = bubble.child(
            div()
                .id(SharedString::from(format!("rep_q_{}", m.id.as_str())))
                .flex()
                .flex_col()
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.jump_to_message(&q_target_id, cx);
                }))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(pal.bg_quote)
                .border_l_4()
                .border_color(q_col)
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(q_col)
                        .child(contacts.text(q_sender)),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_muted)
                        .truncate()
                        .child(messages.text(q_prev_resolved)),
                ),
        );
    }

    // Media payload (Photo, Video, Audio, Document, View-Once)
    let mut overlaid_media_timestamp = false;
    let mut visual_width = None;
    if m.rich.view_once && !m.deleted {
        bubble = bubble.child(render_view_once_card(m, pal, cx));
    } else if let Some(att) = &m.media
        && !m.deleted
    {
        let has_caption = !caption.trim().is_empty() || app.failed_sends.contains(&m.id);
        let media_limit = (bubble_limit - 18.).min(310.);
        let card_size = match att.kind {
            MediaKind::Image => {
                let cached_size = |path: &std::path::PathBuf| {
                    let size = app.media_images.get(path)?.size(0);
                    Some((size.width.0 as u32, size.height.0 as u32))
                };
                crate::preview_layout::photo_box(
                    att.width.zip(att.height),
                    att.local_path.as_ref().and_then(cached_size),
                    att.thumb_path.as_ref().and_then(cached_size),
                    media_limit,
                )
            }
            MediaKind::Video if m.rich.is_ptv => (media_limit.min(220.), media_limit.min(220.)),
            MediaKind::Video | MediaKind::Gif => fit_box(att.width, att.height, media_limit, 260.),
            _ => (media_limit.min(300.), 0.),
        };
        let card_width = card_size.0;
        if matches!(att.kind, MediaKind::Image | MediaKind::Video | MediaKind::Gif) {
            visual_width = Some(card_width);
            extra_width = card_width;
        } else {
            extra_width = extra_width.max(card_width);
        }
        let (media_el, has_overlay_ts) = render_media_block(
            app,
            m,
            att,
            card_size,
            is_out,
            !has_caption,
            &privacy,
            pal,
            cx,
        );
        overlaid_media_timestamp = has_overlay_ts;
        bubble = bubble.child(media_el);
    }

    // Rich structured payloads (Polls, Events, Locations, Live Locations, Contacts, Products, Interactive)
    if !m.deleted {
        if let Some(cmt) = &m.rich.comment {
            let parent_id = cmt.parent_msg_id.clone();
            let parent_prev = if cmt.parent_preview.is_empty() {
                "Thread reply".to_string()
            } else {
                formatting::strip_mention_markers(&cmt.parent_preview)
            };
            bubble = bubble.child(
                div()
                    .id(SharedString::from(format!("cmt_p_{}", m.id.as_str())))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(pal.bg_quote)
                    .border_l_2()
                    .border_color(pal.accent)
                    .cursor_pointer()
                    .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                        this.jump_to_message(&parent_id, cx);
                    }))
                    .child(
                        svg()
                            .path("icons/reply.svg")
                            .size(px(12.0))
                            .text_color(pal.accent),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(pal.text_muted)
                            .child(messages.text(format!("Thread: {parent_prev}"))),
                    ),
            );
        }
        if let Some(poll) = &m.rich.poll {
            bubble = bubble.child(render_poll_card(m, poll, &messages, pal, cx));
        }
        if let Some(ev) = &m.rich.event {
            bubble = bubble.child(render_event_card(m, ev, &messages, pal, cx));
        }
        if let Some(contact) = &m.rich.contact {
            let mask = privacy.when_enabled(config.blur_messages || config.blur_contacts);
            bubble = bubble.child(render_contact_card(m, contact, &mask, pal, cx));
        }
        if let Some(prod) = &m.rich.product {
            bubble = bubble.child(render_product_card(app, m, prod, &privacy, pal, cx));
        }
        if let Some(ord) = &m.rich.order {
            bubble = bubble.child(render_order_card(m, ord, &messages, pal, cx));
        }
        if let Some(ginv) = &m.rich.group_invite {
            bubble = bubble.child(render_group_invite_card(m, ginv, &messages, pal, cx));
        }
        if let Some(cb) = &m.rich.call_bubble {
            bubble = bubble.child(render_call_bubble_card(app, m, cb, &messages, pal, cx));
        }
        if let Some(loc) = &m.rich.location {
            bubble = bubble.child(render_location_card(
                loc.name.as_deref().unwrap_or("Shared location"),
                loc.address.as_deref().unwrap_or(""),
                loc.latitude,
                loc.longitude,
                false,
                &messages,
                pal,
            ));
        }
        if let Some(live) = &m.rich.live_location {
            bubble = bubble.child(render_location_card(
                "Live location",
                live.caption
                    .as_deref()
                    .unwrap_or("Real-time shared coordinates"),
                live.latitude,
                live.longitude,
                true,
                &messages,
                pal,
            ));
        }
        if let Some(card) = &m.rich.interactive {
            bubble = bubble.child(render_interactive_card(m, card, &messages, pal, cx));
        }
        if let Some(lp) = &m.rich.link_preview {
            bubble = bubble.child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(pal.bg_quote)
                    .border_l_4()
                    .border_color(pal.accent)
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(messages.text(lp.title.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.text_muted)
                            .child(messages.text(lp.domain.clone())),
                    ),
            );
        }
    }

    let meta_width = if app.failed_sends.contains(&m.id) {
        measure_line(window, "Not sent", 11., pal).ceil() + 2.
    } else {
        measure_line(window, &formatting::format_local_time(m.ts), 11., pal).ceil() + 2.
            + if is_out { 18. } else { 0. }
            + if m.edited { measure_line(window, "Edited", 11., pal).ceil() + 3. } else { 0. }
            + if m.starred { 14. } else { 0. }
            + if m.rich.kept { 13. } else { 0. }
    };
    let mut body_width = meta_width;
    let mut inline_meta = None;
    let time_meta = if app.failed_sends.contains(&m.id) {
        div()
            .text_size(px(11.))
            .text_color(pal.danger)
            .child("Not sent")
            .into_any_element()
    } else {
        render_timestamp_ticks(m, is_out, pal, false)
    };
    if m.deleted {
        let preserved = app
            .revoked_originals
            .get(m.id.as_str())
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .or_else(|| {
                (app.settings.anti_revoke_enabled && !m.body.trim().is_empty())
                    .then(|| m.body.clone())
            });
        if let Some(orig) = preserved {
            bubble = bubble
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded(px(6.0))
                        .bg(pal.accent_dim)
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.accent)
                        .child(
                            svg()
                                .path("icons/shield_alert.svg")
                                .size(px(12.5))
                                .text_color(pal.accent),
                        )
                        .child("Deleted by sender · Kept locally"),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .text_color(pal.text_secondary)
                        .child(messages.text(formatting::strip_mention_markers(
                            &app.resolve_message_body(&orig),
                        ))),
                )
                .child(div().flex().justify_end().child(time_meta));
        } else {
            bubble = bubble.child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(pal.text_muted)
                            .child("This message was deleted"),
                    )
                    .child(time_meta),
            );
        }
    } else if !caption.trim().is_empty() {
        let resolved_body = app.resolve_message_body(caption);
        let text_limit = visual_width.unwrap_or(bubble_limit - 18.);
        let key = format!("chat_{}_{}", m.chat_jid, m.id.as_str());
        let is_expanded = info || app.expanded_messages.contains(&key);
        let mut body = MessageText::parse(&resolved_body);
        let (measured, long) = text::measure(&mut body, text_limit, is_expanded, window, pal);
        let is_long = long && !info;
        let jumbo = formatting::is_jumbo_emoji_only(&resolved_body);
        body_width = if visual_width.is_some() {
            text_limit
        } else if let Some(count) = jumbo {
            count as f32 * 46.
        } else {
            measured
        };
        let is_short_inline = visual_width.is_none() && !is_long
            && jumbo.is_none()
            && formatting::inline_text_fits(&body.plain, body_width, meta_width, bubble_limit);
        let formatted = FormattedText {
            id: format!("msg_txt_{key}_{info}").into(),
            body,
            pal,
            blur: messages.clone(),
            selectable: !pane.multi_select_mode,
            group: selection,
            owner: cx.weak_entity(),
        };

        let text_el: AnyElement = if jumbo.is_some() {
            let parts = emoji_sprites::split_jumbo_emojis(&resolved_body);
            if !parts.is_empty() {
                emoji_sprites::warm_batch(parts.iter().map(String::as_str));
                let mut jrow = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .py(px(2.0));
                for e in parts {
                    jrow = jrow.child(messages.jumbo(e));
                }
                jrow.into_any_element()
            } else {
                formatted.into_any_element()
            }
        } else {
            formatted.into_any_element()
        };
        if is_short_inline && !overlaid_media_timestamp {
            inline_meta = Some(meta_width);
            bubble = bubble.child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .gap(px(10.0))
                    .child(div().w(px(body_width)).flex_shrink_0().child(text_el))
                    .child(time_meta),
            );
        } else {
            body_width = body_width.max(meta_width);
            let column = (body_width.max(extra_width).ceil()).min(text_limit);
            bubble = bubble.child(div().w(px(column)).flex_shrink_0().child(text_el));
            if is_long {
                let mid_exp = msg_id.clone();
                bubble = bubble.child(
                    div()
                        .id(SharedString::from(format!("readmore_{}", m.id.as_str())))
                        .text_size(px(13.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(pal.mention_blue)
                        .cursor_pointer()
                        .tab_index(0)
                        .hover(|s| s.underline())
                        .focus(|s| s.underline())
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            let expanding = !this.expanded_messages.remove(&key);
                            if expanding {
                                this.expanded_messages.insert(key.clone());
                            }
                            if let Some(ix) = this.messages.iter().position(|m| m.id == mid_exp) {
                                let list = &this.message_list_state;
                                // A bottom-aligned list reports a sentinel *after* the last row.
                                // Resolve it to the actual first visible pixel before resizing.
                                if list.logical_scroll_top().item_ix == list.item_count() {
                                    list.scroll_by(-list.viewport_bounds().size.height);
                                }
                                let mut anchor = list.logical_scroll_top();
                                if !expanding && anchor.item_ix == ix {
                                    // A position deep inside the expanded body no longer exists.
                                    anchor.offset_in_item = px(0.);
                                }
                                list.splice(ix..ix + 1, 1);
                                list.scroll_to(anchor);
                            }
                            cx.notify();
                        }))
                        .child(if is_expanded { "Show less" } else { "Read more" }),
                );
            }
            if !overlaid_media_timestamp {
                bubble = bubble.child(div().flex().justify_end().child(time_meta));
            }
        }
    } else if !overlaid_media_timestamp {
        bubble = bubble.child(div().flex().justify_end().child(time_meta));
    }

    // Undecryptable placeholder retry button
    if !m.deleted
        && (m.rich.undecryptable
            || m.body.contains("Waiting for this message")
            || m.body.contains("decrypt"))
    {
        let mid_retry = msg_id.clone();
        bubble = bubble.child(
            div()
                .id(SharedString::from(format!("retry_dec_{}", m.id.as_str())))
                .mt(px(2.0))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(8.0))
                .bg(pal.accent_dim)
                .text_size(px(11.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.accent)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, _| {
                    this.send_cmd(WaCommand::RetryUndecryptableMessage {
                        message_id: mid_retry.as_str().to_string(),
                    });
                }))
                .child("Retry decryption"),
        );
    }

    // Message-level Business Label chips (synced via WaEvent::MessageLabelSynced + persisted rich.label_ids)
    let mut merged_labels: Vec<String> = m.rich.label_ids.clone();
    if let Some(live_ids) = app.message_labels.get(m.id.as_str()) {
        for lid in live_ids {
            if !merged_labels.contains(lid) {
                merged_labels.push(lid.clone());
            }
        }
    }
    if !merged_labels.is_empty() {
        let mut lrow = div().flex().flex_wrap().gap(px(4.0)).pt(px(2.0));
        for lid in &merged_labels {
            let (lname, lcol) = app
                .labels
                .iter()
                .find(|l| &l.id == lid)
                .map(|l| (l.name.clone(), label_color(l.color)))
                .unwrap_or_else(|| (format!("Label #{lid}"), pal.accent));
            lrow = lrow.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(8.0))
                    .bg(pal.bg_quote)
                    .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(lcol))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(pal.text_secondary)
                            .child(lname),
                    ),
            );
        }
        bubble = bubble.child(lrow);
    }

    let bubble_width = visual_width.map_or_else(
        || formatting::bubble_width(bubble_limit, body_width, inline_meta, extra_width),
        |w| (w.ceil() + 18.).min(bubble_limit),
    );
    bubble = bubble.w(px(bubble_width));

    // Reaction pills directly under bubble
    let bubble_el: AnyElement = if !m.reactions.is_empty() && !m.deleted {
        emoji_sprites::warm_batch(m.reactions.iter().take(6).map(|r| r.emoji.as_str()));
        let mut r_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .mt(px(-4.0));
        for rx in m.reactions.iter().take(6) {
            r_row = r_row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded_full()
                    .bg(pal.bg_popover)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .child(emoji_sprites::render_emoji_cached_gpui(&rx.emoji, 14.0)),
            );
        }
        div()
            .flex()
            .flex_col()
            .when(is_out, |d| d.items_end())
            .when(!is_out, |d| d.items_start())
            .flex_shrink_0()
            .child(bubble)
            .child(r_row.flex_wrap().max_w(px(bubble_width)))
            .into_any_element()
    } else {
        bubble.into_any_element()
    };

    if info {
        return row(wrapper.child(div().w_full().flex().justify_center().child(bubble_el)).into_any_element());
    }
    let action_bar = render_compact_hover_actions(m, row_group, pal, cx);

    // Keep the gutter even without a tail so successive bubbles align.
    let bubble_with_tail: AnyElement = if is_first_in_burst {
        if is_out {
            div()
                .flex()
                .flex_row()
                .items_start()
                .flex_shrink_0()
                .child(bubble_el)
                .child(canvas_fx::bubble_tail(true, bubble_bg))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .flex_shrink_0()
                .child(canvas_fx::bubble_tail(false, bubble_bg))
                .child(bubble_el)
                .into_any_element()
        }
    } else {
        div().flex().items_start().flex_shrink_0()
            .when(is_out, |d| d.pr(px(8.)))
            .when(!is_out, |d| d.pl(px(8.)))
            .child(bubble_el).into_any_element()
    };

    let bubble_with_tail = div().relative().flex().flex_shrink_0()
        .child(bubble_with_tail).child(action_bar);
    let is_selected_ms = pane.selected_message_ids.contains(m.id.as_str());
    let select_checkbox: Option<AnyElement> = if pane.multi_select_mode {
        let sel_mid = m.id.as_str().to_string();
        Some(
            div()
                .id(SharedString::from(format!("ms_chk_{}", m.id.as_str())))
                .w(px(20.0))
                .h(px(20.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if is_selected_ms {
                    pal.accent
                } else {
                    pal.text_muted
                })
                .bg(if is_selected_ms {
                    pal.accent
                } else {
                    pal.bg_chrome
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(pal.on_accent)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.toggle_message_selection(&sel_mid, cx);
                }))
                .child(if is_selected_ms { "✓" } else { "" })
                .into_any_element(),
        )
    } else {
        None
    };

    // Group incoming avatar beside first message of burst (click -> Contact Info drawer!)
    let row_inner = if is_group && !is_out {
        let av_slot: AnyElement = if is_first_in_burst {
            let click_sender = m.sender.clone();
            let av_img = app.lookup_avatar(&m.sender);
            let initial = app
                .resolve_contact_label(&m.sender)
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "?".into());
            div()
                .id(SharedString::from(format!("grp_av_{}", m.id.as_str())))
                .w(px(28.0))
                .h(px(28.0))
                .rounded_full()
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.inspect_contact_in_drawer(&click_sender, cx);
                }))
                .child(if let Some(h) = av_img {
                    avatars.image(
                        img(h).size(px(28.)).rounded_full().object_fit(ObjectFit::Cover),
                        app.lookup_blurred_avatar(&m.sender),
                        ObjectFit::Cover,
                        14.,
                    )
                } else {
                    div()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded_full()
                        .bg(pal.bg_hover)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .text_color(pal.text_secondary)
                        .child(avatars.text(initial))
                        .into_any_element()
                })
                .into_any_element()
        } else {
            div().w(px(28.0)).into_any_element()
        };
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(8.0))
            .when_some(select_checkbox, |d, cb| d.child(cb))
            .child(av_slot)
            .child(bubble_with_tail)
    } else if is_out {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .when_some(select_checkbox, |d, cb| d.child(cb))
            .child(bubble_with_tail)
    } else {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .when_some(select_checkbox, |d, cb| d.child(cb))
            .child(bubble_with_tail)
    };

    let row_el = row_inner.w(px(width - 2. * inset)).flex_shrink_0().into_any_element();
    let final_row = if pane.jumped_message_id.as_deref() == Some(m.id.as_str()) {
        canvas_fx::highlight_flash_wrap(
            SharedString::from(format!("jmp_flash_{}", m.id.as_str())),
            row_el,
            pal.accent,
            app.settings.reduced_motion,
        )
    } else {
        row_el
    };
    row(wrapper.child(final_row).into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn render_sticker_row(
    app: &WaGpuiApp,
    m: &MessageRow,
    row_group: SharedString,
    width: f32,
    info: bool,
    is_out: bool,
    is_group: bool,
    is_first_in_burst: bool,
    privacy: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let att = m.media.as_ref().unwrap();
    let media = privacy.when_enabled(app.privacy_blur.blur_media);
    let contacts = privacy.when_enabled(app.privacy_blur.blur_contacts);
    let messages = privacy.when_enabled(app.privacy_blur.blur_messages);
    let avatars = privacy.when_enabled(app.privacy_blur.blur_profile_pics);
    let preview: Option<Arc<RenderImage>> = att
        .local_path
        .as_ref()
        .and_then(|p| {
            app.anim_cache
                .current_frame(p)
                .cloned()
                .or_else(|| app.media_images.get(p).cloned())
        })
        .or_else(|| att.thumb_path.as_ref().and_then(|p| app.media_images.get(p).cloned()));

    let target = m.chat_jid.clone();
    let retry = m.id.clone();
    let local_prev_opt = att
        .local_path
        .clone()
        .filter(|_| app.media_label(m) == "Open");
    let sticker_box: AnyElement = if let Some(h) = preview {
        div()
            .id(SharedString::from(format!("stk_open_{}", m.id.as_str())))
            .relative()
            .when_some(privacy.hover_target(), |d, target| d.child(target))
            .w(px(148.0))
            .h(px(148.0))
            .cursor_pointer()
            .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                if let Some(p) = local_prev_opt.clone() {
                    this.preview_sticker(p, target.clone(), cx);
                } else {
                    this.request_download_media(&retry, cx);
                }
            }))
            .child(media.image(
                if !app.settings.reduced_motion
                    && let Some(view) = att
                        .local_path
                        .as_deref()
                        .and_then(|p| app.anim_cache.surface(p))
                {
                    view.into_any_element()
                } else {
                    img(h)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element()
                },
                att.local_path.iter().chain(&att.thumb_path).find_map(|p| app.lookup_blurred_media(p)),
                ObjectFit::Contain,
                0.,
            ))
            .into_any_element()
    } else {
        let mid = m.id.clone();
        div()
            .id(SharedString::from(format!("stk_dl_{}", m.id.as_str())))
            .relative()
            .when_some(privacy.hover_target(), |d, target| d.child(target))
            .w(px(148.0))
            .h(px(148.0))
            .rounded(px(14.0))
            .bg(rgba(0xFFFFFF0A))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .cursor_pointer()
            .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                this.request_download_media(&mid, cx);
            }))
            .child(
                svg()
                    .path("icons/sticker.svg")
                    .size(px(28.0))
                    .text_color(pal.text_muted),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_muted)
                    .child(app.media_label(m)),
            )
            .into_any_element()
    };

    let ctx_mid = m.id.clone();
    let ctx_jid = m.chat_jid.clone();
    let ctx_body = m.body.clone();
    let ctx_starred = m.starred;
    let ctx_ts = m.ts;

    let mut content = div()
        .flex_shrink_0()
        .id(SharedString::from(format!("stk_wrap_{}", m.id.as_str())))
        .flex()
        .flex_col()
        .when(is_out, |d| d.items_end())
        .when(!is_out, |d| d.items_start())
        .gap(px(4.0))
        .on_mouse_down(
            MouseButton::Right,
            chat_listener(cx, &m.chat_jid, move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.context_menu = Some(ContextMenuState::Message {
                    msg_id: ctx_mid.clone(),
                    chat_jid: ctx_jid.clone(),
                    body: ctx_body.clone(),
                    outgoing: is_out,
                    starred: ctx_starred,
                    ts: ctx_ts,
                    pos: ev.position,
                });
                cx.notify();
            }),
        );

    // Replied sticker quote card above the frameless sticker (exact WhatsApp Web parity!)
    if let Some(q) = &m.reply_to {
        let q_sender = app.resolve_contact_label(&q.sender);
        let q_col = sender_name_color(&q.sender, pal.is_dark);
        let q_target = q.message_id.clone();
        content = content.child(
            div()
                .id(SharedString::from(format!("stk_rep_{}", m.id.as_str())))
                .max_w(px(260.0))
                .px(px(9.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(if is_out {
                    pal.bg_outgoing
                } else {
                    pal.bg_incoming
                })
                .border_l_4()
                .border_color(q_col)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.jump_to_message(&q_target, cx);
                }))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(q_col)
                        .child(contacts.text(q_sender)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .truncate()
                        .child(messages.text(formatting::strip_mention_markers(&q.preview))),
                ),
        );
    }

    content = content.child(sticker_box).child(
        div()
            .px(px(7.0))
            .py(px(2.0))
            .rounded(px(10.0))
            .bg(pal.bg_date_pill)
            .child(render_timestamp_ticks(m, is_out, pal, false)),
    );

    if !m.reactions.is_empty() {
        emoji_sprites::warm_batch(m.reactions.iter().take(6).map(|r| r.emoji.as_str()));
        let mut r_row = div().flex().items_center().gap(px(4.0));
        for rx in m.reactions.iter().take(6) {
            r_row = r_row.child(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded_full()
                    .bg(pal.bg_popover)
                    .border_1()
                    .border_color(pal.border_hairline)
                    .child(emoji_sprites::render_emoji_cached_gpui(&rx.emoji, 14.0)),
            );
        }
        content = content.child(r_row);
    }

    let content_el: AnyElement = if is_group && !is_out && is_first_in_burst {
        let sender_raw = m.sender.clone();
        let (sname, ssub) = app.resolve_group_sender_header(&m.sender);
        let scol = sender_name_color(&m.sender, pal.is_dark);
        div()
            .flex()
            .flex_col()
            .items_start().max_w(px((width * 0.91 - 148.).clamp(148., 260.)))
            .flex_shrink_0()
            .gap(px(4.0))
            .child(
                div()
                    .id(SharedString::from(format!("stk_snd_{}", m.id.as_str())))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .rounded_tl(px(2.0))
                    .bg(pal.bg_incoming)
                    .cursor_pointer()
                    .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                        this.inspect_contact_in_drawer(&sender_raw, cx);
                    }))
                    .child({
                        let mut hdr = div().flex().flex_wrap().items_center().gap(px(8.0)).child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(scol)
                                .child(contacts.text(sname)),
                        );
                        if let Some(sub) = ssub {
                            hdr = hdr.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.text_muted)
                                    .child(contacts.text(sub)),
                            );
                        }
                        hdr.into_any_element()
                    }),
            )
            .child(content)
            .into_any_element()
    } else {
        content.into_any_element()
    };

    if info {
        return div().w_full().flex().justify_center().child(content_el).into_any_element();
    }
    let actions = render_compact_hover_actions(m, row_group, pal, cx);
    let content_el = div().relative().flex().flex_shrink_0()
        .when(is_out, |d| d.pr(px(8.)))
        .when(!is_out, |d| d.pl(px(8.)))
        .child(content_el).child(actions);
    if is_out {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w_full()
            .gap(px(6.0))
            .child(content_el)
            .into_any_element()
    } else {
        let stk_av: Option<AnyElement> = if is_group {
            if is_first_in_burst {
                let click_s = m.sender.clone();
                let av_h = app.lookup_avatar(&m.sender);
                let init = app
                    .resolve_contact_label(&m.sender)
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .unwrap_or_else(|| "?".into());
                Some(
                    div()
                        .id(SharedString::from(format!("stk_av_{}", m.id.as_str())))
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded_full()
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            this.inspect_contact_in_drawer(&click_s, cx);
                        }))
                        .child(if let Some(h) = av_h {
                            avatars.image(
                                img(h).size(px(28.)).rounded_full().object_fit(ObjectFit::Cover),
                                app.lookup_blurred_avatar(&m.sender),
                                ObjectFit::Cover,
                                14.,
                            )
                        } else {
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded_full()
                                .bg(pal.bg_hover)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.5))
                                .text_color(pal.text_secondary)
                                .child(avatars.text(init))
                                .into_any_element()
                        })
                        .into_any_element(),
                )
            } else {
                Some(div().w(px(28.0)).into_any_element())
            }
        } else {
            None
        };
        div()
            .flex()
            .flex_row()
            .items_start()
            .w_full()
            .gap(px(8.0))
            .when_some(stk_av, |d, a| d.child(a))
            .child(content_el)
            .into_any_element()
    }
}

fn render_compact_hover_actions(
    m: &MessageRow,
    row_group: SharedString,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mid_react = m.id.clone();
    let mid_reply = m.id.clone();
    let mid_more = m.id.clone();
    let outgoing = m.direction == MessageDirection::Outgoing;
    div()
        .absolute()
        .top_0()
        .when(outgoing, |d| d.left(px(-94.)))
        .when(!outgoing, |d| d.right(px(-94.)))
        .w(px(88.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .px(px(5.0))
        .py(px(3.0))
        .rounded_full()
        .bg(pal.bg_popover)
        .border_1()
        .border_color(pal.border_hairline)
        .shadow_sm()
        .opacity(0.0)
        .group_hover(row_group, |s| s.opacity(1.0))
        .hover(|s| s.opacity(1.0))
        .child(
            div()
                .id(SharedString::from(format!("qreact_{}", m.id.as_str())))
                .w(px(24.0))
                .h(px(24.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.send_reaction(&mid_react, "❤️", cx);
                }))
                .child(emoji_sprites::render_emoji_gpui("❤️", 14.5)),
        )
        .child(
            div()
                .id(SharedString::from(format!("qreply_{}", m.id.as_str())))
                .w(px(24.0))
                .h(px(24.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.start_reply(&mid_reply, cx);
                }))
                .child(
                    svg()
                        .path("icons/reply.svg")
                        .size(px(14.0))
                        .text_color(pal.text_secondary),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("qmore_{}", m.id.as_str())))
                .w(px(24.0))
                .h(px(24.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.context_menu = None;
                    this.show_chat_menu = false;
                    this.show_header_menu = false;
                    this.message_actions_target = Some(mid_more.clone());
                    cx.notify();
                }))
                .child(
                    svg()
                        .path("icons/chevron_down.svg")
                        .size(px(14.0))
                        .text_color(pal.text_secondary),
                ),
        )
        .into_any_element()
}

fn render_view_once_card(m: &MessageRow, pal: Palette, cx: &mut Context<WaGpuiApp>) -> AnyElement {
    let opened = m.rich.view_once_opened || m.rich.view_once_unavailable;
    let kind_lbl = match m.media.as_ref().map(|a| a.kind) {
        Some(MediaKind::Video) => "Video",
        Some(MediaKind::Audio) => "Voice message",
        _ => "Photo",
    };
    let mid = m.id.clone();
    div()
        .id(SharedString::from(format!("vo_card_{}", m.id.as_str())))
        .flex()
        .items_center()
        .gap(px(10.0))
        .w(px(230.0))
        .max_w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .cursor_pointer()
        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
            if opened {
                return;
            }
            this.open_once(mid.clone(), cx);
        }))
        .child(
            div()
                .w(px(26.0))
                .h(px(26.0))
                .rounded_full()
                .border_2()
                .border_color(if opened { pal.text_muted } else { pal.accent })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(if opened { pal.text_muted } else { pal.accent })
                .child("1"),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(if opened {
                            pal.text_muted
                        } else {
                            pal.text_primary
                        })
                        .child(if opened {
                            format!("Opened {kind_lbl}")
                        } else {
                            format!("View-once {kind_lbl}")
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .child(if opened {
                            "Media expired after viewing"
                        } else {
                            "Click to view once"
                        }),
                ),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_media_block(
    app: &WaGpuiApp,
    m: &MessageRow,
    att: &MediaAttachment,
    card_size: (f32, f32),
    is_out: bool,
    overlay_timestamp: bool,
    privacy: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> (AnyElement, bool) {
    let card_width = card_size.0;
    let media = privacy.when_enabled(app.privacy_blur.blur_media);
    match att.kind {
        MediaKind::Image => {
            let (w, h) = card_size;
            let display_img = att.local_path.iter().chain(&att.thumb_path)
                .find_map(|p| app.media_images.get(p).cloned());
            let mid_click = m.id.clone();
            let local_opt = att
                .local_path
                .clone()
                .filter(|_| app.media_label(m) == "Open");

            let mut frame = div()
                .id(SharedString::from(format!("img_{}", m.id.as_str())))
                .relative()
                .flex_shrink_0()
                .w(px(w))
                .h(px(h))
                .rounded(px(7.0))
                .overflow_hidden()
                .bg(pal.bg_card_inner)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    if let Some(p) = &local_opt {
                        this.open_lightbox(p.clone(), mid_click.clone(), cx);
                    } else {
                        this.request_download_media(&mid_click, cx);
                    }
                }));

            if let Some(handle) = display_img {
                // A GPUI img supplies an intrinsic aspect ratio during flex layout. Paint
                // inside the measured row instead so the parent never clips a taller child.
                let photo = gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let fit = ObjectFit::Contain.get_bounds(bounds, handle.size(0));
                        let _ = window.paint_image(fit, px(7.).into(), handle, 0, false);
                    },
                ).size_full();
                frame = frame.child(media.image(
                    photo,
                    att.local_path.iter().chain(&att.thumb_path).find_map(|p| app.lookup_blurred_media(p)),
                    ObjectFit::Contain,
                    7.,
                ));
            } else {
                frame = frame.child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(
                            svg()
                                .path("icons/photo.svg")
                                .size(px(24.))
                                .text_color(pal.text_muted),
                        )
                        .child(div().text_size(px(11.5)).text_color(pal.text_muted).child(app.media_label(m))),
                );
            }

            if matches!(app.media_label(m), "Download" | "Retry download" | "Downloading…") {
                let mid_dl = m.id.clone();
                frame = frame.child(
                    div()
                        .id(SharedString::from(format!("img_dl_{}", m.id.as_str())))
                        .absolute()
                        .bottom(px(8.0))
                        .left(px(8.0))
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(rgba(0x000000A6))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(11.0))
                        .text_color(rgb(0xFFFFFF))
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.request_download_media(&mid_dl, cx);
                        }))
                        .child(
                            svg()
                                .path("icons/download.svg")
                                .size(px(12.0))
                                .text_color(rgb(0xFFFFFF)),
                        )
                        .child(if app.media_label(m) == "Download" {
                            format_bytes(att.file_size)
                        } else { app.media_label(m).to_owned() }),
                );
            }

            if overlay_timestamp {
                frame = frame.child(
                    div()
                        .absolute()
                        .bottom(px(6.0))
                        .right(px(6.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .bg(rgba(0x00000099))
                        .child(render_timestamp_ticks(m, is_out, pal, true)),
                );
                return (frame.into_any_element(), true);
            }
            (frame.into_any_element(), false)
        }
        MediaKind::Video | MediaKind::Gif => {
            let is_ptv = m.rich.is_ptv;
            let (w, h) = card_size;
            let thumb = att.thumb_path.as_ref().and_then(|p| app.media_images.get(p).cloned());
            let thumb =
                if att.kind == MediaKind::Gif && !app.settings.reduced_motion {
                    att.local_path
                        .as_ref()
                        .and_then(|p| app.anim_cache.current_frame(p).cloned())
                        .or(thumb)
                } else {
                    thumb
                };
            let mid_play = m.id.clone();
            let mid_pip = m.id.clone();
            let local_p = att.local_path.clone();
            let local_pip = att.local_path.clone();
            let mut frame = div()
                .id(SharedString::from(format!("vid_{}", m.id.as_str())))
                .relative()
                .w(px(w))
                .h(px(h))
                .rounded(px(if is_ptv { 110.0 } else { 7.0 }))
                .overflow_hidden()
                .bg(pal.bg_card_inner)
                .when(is_ptv, |d| d.border_2().border_color(pal.accent))
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    if let Some(p) = &local_p {
                        this.open_lightbox(p.clone(), mid_play.clone(), cx);
                    } else {
                        this.request_download_media(&mid_play, cx);
                    }
                }));
            if let Some(th) = thumb {
                frame = frame.child(media.image(
                    img(th).w_full().h_full().object_fit(ObjectFit::Cover),
                    att.thumb_path.iter().chain(&att.local_path).find_map(|p| app.lookup_blurred_media(p)),
                    ObjectFit::Cover,
                    if is_ptv { 110. } else { 7. },
                ));
            }
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(48.0))
                            .h(px(48.0))
                            .rounded_full()
                            .bg(rgba(0x00000099))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(if att.local_path.is_some() {
                                        "icons/play.svg"
                                    } else {
                                        "icons/download.svg"
                                    })
                                    .size(px(22.0))
                                    .text_color(rgb(0xFFFFFF)),
                            ),
                    ),
            );
            if m.rich.video_duration_secs > 0 && !is_ptv {
                let dur = m.rich.video_duration_secs;
                frame = frame.child(
                    div()
                        .absolute()
                        .bottom(px(6.0))
                        .left(px(6.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .bg(rgba(0x00000099))
                        .text_size(px(11.0))
                        .text_color(rgb(0xFFFFFF))
                        .child(format!("{}:{:02}", dur / 60, dur % 60)),
                );
            }
            if let Some(p_pip) = local_pip
                && !is_ptv
            {
                frame = frame.child(
                    div()
                        .id(SharedString::from(format!("vid_pip_{}", m.id.as_str())))
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(8.0))
                        .bg(rgba(0x00000099))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(0xFFFFFF))
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_video_pip(p_pip.clone(), &mid_pip, cx);
                        }))
                        .child("PiP"),
                );
            }
            if overlay_timestamp {
                frame = frame.child(
                    div()
                        .absolute()
                        .bottom(px(6.0))
                        .right(px(6.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .bg(rgba(0x00000099))
                        .child(render_timestamp_ticks(m, is_out, pal, true)),
                );
                return (frame.into_any_element(), true);
            }
            (frame.into_any_element(), false)
        }
        MediaKind::Audio => {
            let mid = m.id.clone();
            let mid_scrub = m.id.clone();
            let mid_tr = m.id.clone();
            let is_playing = app.playing_audio_id.as_deref() == Some(m.id.as_str());
            let progress = if is_playing {
                app.active_audio_player
                    .as_ref()
                    .map(|p| p.progress())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let peaks: Vec<f32> = app
                .audio_peaks_cache
                .get(m.id.as_str())
                .cloned()
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    (!m.rich.audio_waveform.is_empty()).then(|| {
                        m.rich
                            .audio_waveform
                            .iter()
                            .step_by((m.rich.audio_waveform.len() / 28).max(1))
                            .take(28)
                            .map(|&b| (b as f32 / 100.0).clamp(0.14, 1.0))
                            .collect()
                    })
                })
                .unwrap_or_default();
            let dur = m.rich.audio_duration_secs;
            let dur_str = format!("{}:{:02}", dur / 60, dur % 60);
            let speed_label = match app.voice_speed_x10 {
                15 => "1.5x",
                20 => "2x",
                _ => "1x",
            };
            let sender_av = if is_out {
                app.own_jid
                    .as_deref()
                    .and_then(|j| app.lookup_avatar(j))
                    .or_else(|| app.lookup_avatar("me"))
            } else {
                app.lookup_avatar(&m.sender)
            };
            let sender_init = if is_out {
                "Y".to_string()
            } else {
                app.resolve_contact_label(&m.sender)
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .unwrap_or_else(|| "V".into())
            };
            let avatars = privacy.when_enabled(app.privacy_blur.blur_profile_pics);
            let transcript = app.voice_transcripts.get(m.id.as_str());
            let audio_local = att.local_path.clone();
            let entity_scrub = cx.entity();
            let mut card_col = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w(px(card_width))
                .py(px(4.0));
            let top_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .id(SharedString::from(format!("aud_{}", m.id.as_str())))
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(pal.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            this.toggle_voice_playback(&mid, cx);
                        }))
                        .child(
                            svg()
                                .path(if is_playing {
                                    "icons/pause.svg"
                                } else {
                                    "icons/play.svg"
                                })
                                .size(px(16.0))
                                .text_color(pal.on_accent),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(4.0))
                        .child(canvas_fx::scrubbable_waveform(
                            format!("wf_{}", m.id.as_str()),
                            &peaks,
                            progress,
                            is_playing,
                            pal,
                            move |ratio, _window, cx| {
                                let mid_c = mid_scrub.clone();
                                entity_scrub.update(cx, |this, cx| {
                                    this.scrub_voice_playback(&mid_c, ratio, cx);
                                });
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(11.0))
                                .text_color(pal.text_muted)
                                .child(dur_str)
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "aud_spd_{}",
                                            m.id.as_str()
                                        )))
                                        .px(px(7.0))
                                        .py(px(1.5))
                                        .rounded(px(10.0))
                                        .bg(pal.bg_quote)
                                        .text_size(px(10.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.text_primary)
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &m.chat_jid,
                                            |this, _, _, cx| {
                                                this.cycle_voice_speed(cx);
                                            },
                                        ))
                                        .child(speed_label),
                                ),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_shrink_0()
                        .child(if let Some(h) = sender_av {
                            let jid = if is_out { app.own_jid.as_deref().unwrap_or("me") } else { &m.sender };
                            avatars.image(
                                img(h).size(px(36.)).rounded_full().object_fit(ObjectFit::Cover),
                                app.lookup_blurred_avatar(jid),
                                ObjectFit::Cover,
                                18.,
                            )
                        } else {
                            div()
                                .w(px(36.0))
                                .h(px(36.0))
                                .rounded_full()
                                .bg(pal.bg_quote)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_secondary)
                                .child(avatars.text(sender_init))
                                .into_any_element()
                        })
                        .child(
                            div()
                                .absolute()
                                .bottom(px(-1.0))
                                .left(px(-2.0))
                                .w(px(15.0))
                                .h(px(15.0))
                                .rounded_full()
                                .bg(pal.bg_incoming)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(svg().path("icons/mic.svg").size(px(9.5)).text_color(
                                    if m.status == MessageStatus::Played {
                                        pal.tick_read
                                    } else {
                                        pal.accent
                                    },
                                )),
                        ),
                );
            card_col = card_col.child(top_row);
            if let Some(tr_text) = transcript {
                card_col = card_col.child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(pal.bg_quote)
                        .border_l_2()
                        .border_color(pal.accent)
                        .text_size(px(12.0))
                        .text_color(pal.text_secondary)
                        .child(privacy.when_enabled(app.privacy_blur.blur_messages).text(tr_text.clone())),
                );
            } else if let Some(ap) = audio_local {
                card_col = card_col.child(
                    div()
                        .id(SharedString::from(format!("aud_tr_{}", m.id.as_str())))
                        .text_size(px(11.0))
                        .text_color(pal.accent)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, _| {
                            this.send_cmd(WaCommand::TranscribeVoiceNote {
                                message_id: mid_tr.clone(),
                                path: ap.clone(),
                                whisper_cli: this.settings.whisper_cli_path.clone(),
                            });
                        }))
                        .child("Transcribe voice note"),
                );
            }
            (card_col.into_any_element(), false)
        }
        _ => {
            let fname =
                formatting::document_name(att.file_name.as_deref(), None, att.mime_type.as_deref());
            let ext = fname
                .rsplit('.')
                .next()
                .filter(|e| e.len() <= 5 && *e != fname.as_str())
                .or_else(|| formatting::document_extension(att.mime_type.as_deref()))
                .unwrap_or("FILE")
                .to_ascii_uppercase();
            let badge_col = file_badge_color(&ext);
            let mut meta_sub = if m.rich.doc_page_count > 0 {
                format!(
                    "{ext} · {} · {} pages",
                    format_bytes(att.file_size),
                    m.rich.doc_page_count
                )
            } else {
                format!("{ext} · {}", format_bytes(att.file_size))
            };
            if matches!(app.media_label(m), "Downloading…" | "Retry download") {
                meta_sub.push_str(" · ");
                meta_sub.push_str(app.media_label(m));
            }
            let doc_thumb = att.thumb_path.as_ref().and_then(|p| app.media_images.get(p).cloned());
            let document_id = m.id.clone();
            let show_icon = card_width >= 200.;
            let label_width = (card_width - if show_icon { 106. } else { 66. }).max(1.);
            let card = div()
                .id(SharedString::from(format!("doc_{}", m.id.as_str())))
                .flex()
                .flex_col()
                .w(px(card_width))
                .rounded(px(8.0))
                .overflow_hidden()
                .bg(pal.bg_quote)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.request_document(&document_id, cx);
                }))
                .when_some(doc_thumb, |d, th| {
                    d.child(
                        div()
                            .w_full()
                            .h(px(110.0))
                            .overflow_hidden()
                            .bg(pal.bg_card_inner)
                            .child(media.image(
                                img(th).size_full().object_fit(ObjectFit::Cover),
                                att.thumb_path.as_ref().and_then(|p| app.lookup_blurred_media(p)),
                                ObjectFit::Cover,
                                0.,
                            )),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .w(px(card_width))
                        .items_center()
                        .gap(px(10.0))
                        .p(px(10.0))
                        .when(show_icon, |row| row.child(
                            div()
                                .w(px(38.0))
                                .h(px(44.0))
                                .flex_shrink_0()
                                .rounded(px(6.0))
                                .bg(badge_col)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(ext),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(label_width))
                                .flex_shrink_0()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .w(px(label_width))
                                        .flex_shrink_0()
                                        .whitespace_normal()
                                        .line_height(px(17.))
                                        .text_size(px(13.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(pal.text_primary)
                                        .child(media.text(fname)),
                                )
                                .child(
                                    div()
                                        .w(px(label_width))
                                        .line_height(px(15.))
                                        .text_size(px(11.5))
                                        .text_color(pal.text_muted)
                                        .child(meta_sub),
                                ),
                        )
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(28.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .border_1()
                                .border_color(pal.border_hairline)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    svg()
                                        .path(if app.media_label(m) == "Open" {
                                            "icons/external_open.svg"
                                        } else {
                                            "icons/download.svg"
                                        })
                                        .size(px(14.0))
                                        .text_color(pal.text_secondary),
                                ),
                        ),
                );
            (card.into_any_element(), false)
        }
    }
}

pub(crate) fn render_formatted_spans(
    _app: &WaGpuiApp,
    msg_id: &str,
    text: &str,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    FormattedText {
        id: format!("msg_txt_{msg_id}").into(),
        body: MessageText::parse(text),
        pal,
        blur: Blur::default(),
        selectable: true,
        group: SelectionGroup::default(),
        owner: cx.weak_entity(),
    }
    .into_any_element()
}

fn render_timestamp_ticks(
    m: &MessageRow,
    is_out: bool,
    pal: Palette,
    on_media: bool,
) -> AnyElement {
    let ts_col = if on_media {
        rgb(0xFFFFFF)
    } else {
        pal.text_muted
    };
    let mut row = div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .text_size(px(11.0))
        .text_color(ts_col);

    if m.edited {
        row = row.child("Edited");
    }
    if m.rich.kept {
        row = row.child(
            svg()
                .path("icons/pin.svg")
                .size(px(10.0))
                .text_color(ts_col),
        );
    }
    if m.starred {
        row = row.child(
            svg()
                .path("icons/starred.svg")
                .size(px(10.5))
                .text_color(rgb(0xF5A623)),
        );
    }
    row = row.child(formatting::format_local_time(m.ts));

    if is_out {
        let (icon_path, col) = match m.status {
            MessageStatus::Pending => ("icons/clock.svg", ts_col),
            MessageStatus::Sent => ("icons/tick_single.svg", ts_col),
            MessageStatus::Delivered => ("icons/tick_double.svg", ts_col),
            MessageStatus::Read => ("icons/tick_double.svg", pal.tick_read),
            MessageStatus::Played => ("icons/tick_double.svg", pal.tick_read),
        };
        row = row.child(
            svg()
                .path(icon_path)
                .w(px(15.0))
                .h(px(10.0))
                .text_color(col),
        );
    }
    row.into_any_element()
}

fn render_poll_card(
    m: &MessageRow,
    poll: &crate::types::PollData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let total: u32 = poll.options.iter().map(|o| o.votes).sum();
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w(px(290.0))
        .max_w_full()
        .p(px(8.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.text_primary)
                .child(blur.text(poll.question.clone())),
        );
    for (ix, opt) in poll.options.iter().enumerate() {
        let mid = m.id.clone();
        let opt_name = opt.name.clone();
        let frac = if total > 0 {
            (opt.votes as f32 / total as f32) * 260.0
        } else {
            0.0
        };
        card = card.child(
            div()
                .id(SharedString::from(format!("poll_{}_{ix}", m.id.as_str())))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.vote_poll(&mid, &opt_name, cx);
                }))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(13.0))
                        .text_color(pal.text_primary)
                        .child(blur.text(opt.name.clone()))
                        .child(format!("{}", opt.votes)),
                )
                .child(
                    div()
                        .h(px(5.0))
                        .w_full()
                        .rounded_full()
                        .bg(pal.border_hairline)
                        .child(div().h_full().w(px(frac)).rounded_full().bg(pal.accent)),
                ),
        );
    }
    card.into_any_element()
}

fn render_event_card(
    m: &MessageRow,
    ev: &crate::types::EventData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mid_g = m.id.clone();
    let mid_n = m.id.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w(px(280.0))
        .max_w_full()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    svg()
                        .path("icons/calendar.svg")
                        .size(px(16.0))
                        .text_color(pal.accent),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(ev.name.clone())),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(
                    div()
                        .id(SharedString::from(format!("ev_go_{}", m.id.as_str())))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(12.0))
                        .bg(pal.accent_dim)
                        .text_size(px(12.0))
                        .text_color(pal.accent)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            this.rsvp_event(&mid_g, "GOING", cx);
                        }))
                        .child("Going"),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("ev_no_{}", m.id.as_str())))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(12.0))
                        .bg(pal.bg_chrome)
                        .text_size(px(12.0))
                        .text_color(pal.text_muted)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            this.rsvp_event(&mid_n, "NOT_GOING", cx);
                        }))
                        .child("Can't go"),
                ),
        )
        .into_any_element()
}

fn render_location_card(
    title: &str,
    sub: &str,
    lat: f64,
    lon: f64,
    is_live: bool,
    blur: &Blur,
    pal: Palette,
) -> AnyElement {
    let maps_url = format!("https://maps.google.com/?q={lat:.6},{lon:.6}");
    div()
        .id(SharedString::from(format!("loc_{lat:.4}_{lon:.4}")))
        .flex()
        .items_center()
        .gap(px(10.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .cursor_pointer()
        .on_click(move |_, _, _| {
            let _ = crate::os_integration::open_url_in_browser(&maps_url);
        })
        .child(
            svg()
                .path("icons/location.svg")
                .size(px(22.0))
                .text_color(if is_live {
                    pal.accent
                } else {
                    pal.mention_blue
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(title.to_string())),
                )
                .child(div().text_size(px(11.5)).text_color(pal.text_muted).child(
                    blur.text(if sub.is_empty() {
                        format!("{lat:.5}, {lon:.5}")
                    } else {
                        sub.to_string()
                    }),
                )),
        )
        .into_any_element()
}

fn render_interactive_card(
    m: &MessageRow,
    card: &crate::types::InteractiveCardData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.text_primary)
                .child(blur.text(card.header.clone().unwrap_or_else(|| "Interactive".into()))),
        );
    if !card.body.is_empty() {
        col = col.child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_secondary)
                .child(blur.text(card.body.clone())),
        );
    }
    for (ix, btn_label) in card.buttons.iter().enumerate() {
        let label_c = btn_label.clone();
        let sel_id = format!("btn_{ix}");
        col = col.child(
            div()
                .id(SharedString::from(format!("ibtn_{}_{ix}", m.id.as_str())))
                .py(px(6.0))
                .px(px(12.0))
                .rounded(px(8.0))
                .bg(pal.bg_chrome)
                .text_size(px(13.0))
                .text_color(pal.accent)
                .flex()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.send_interactive_reply(
                        InteractiveReplyKind::QuickReplyButton,
                        sel_id.clone(),
                        label_c.clone(),
                        cx,
                    );
                }))
                .child(blur.text(btn_label.clone())),
        );
    }
    col.into_any_element()
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn portrait_image_does_not_expand_to_caption_width() {
        let (w, h) = fit_box(Some(800), Some(1600), 310., 290.);
        assert_eq!((w, h), (145., 290.));
    }
}

fn fit_box(w: Option<u32>, h: Option<u32>, max_w: f32, max_h: f32) -> (f32, f32) {
    match (w, h) {
        (Some(ww), Some(hh)) if ww > 0 && hh > 0 => {
            let scale = (max_w / ww as f32).min(max_h / hh as f32).min(1.0);
            ((ww as f32 * scale).max(112.).min(max_w), (hh as f32 * scale).max(1.))
        }
        _ => (max_w.min(270.), max_h.min(200.)),
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        "Download".into()
    } else if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
fn render_contact_card(
    m: &MessageRow,
    c: &crate::types::ContactCardData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let phone_digits: String = c.phone.chars().filter(|ch| ch.is_ascii_digit()).collect();
    let dm_jid = format!("{phone_digits}@s.whatsapp.net");
    let save_jid = dm_jid.clone();
    let save_name = c.display_name.clone();
    let init = c
        .display_name
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "C".into());
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w(px(270.0))
        .max_w_full()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(38.0))
                        .h(px(38.0))
                        .rounded_full()
                        .bg(pal.accent_dim)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(15.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.accent)
                        .child(blur.text(init)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .truncate()
                                .child(blur.text(c.display_name.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_muted)
                                .child(blur.text(c.phone.clone())),
                        ),
                ),
        )
        .when(!phone_digits.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(pal.border_hairline)
                    .child(
                        div()
                            .id(SharedString::from(format!("vc_msg_{}", m.id.as_str())))
                            .flex_1()
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(pal.bg_chrome)
                            .flex()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.accent)
                            .cursor_pointer()
                            .on_click(chat_listener(
                                cx,
                                &m.chat_jid,
                                move |this, _, window, cx| {
                                    this.open_dm_chat(&dm_jid, window, cx);
                                },
                            ))
                            .child("Message"),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("vc_save_{}", m.id.as_str())))
                            .flex_1()
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(pal.bg_chrome)
                            .flex()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_primary)
                            .cursor_pointer()
                            .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                                this.send_cmd(WaCommand::SaveContact {
                                    jid: save_jid.clone(),
                                    full_name: save_name.clone(),
                                });
                                this.notice_banner = Some("Contact saved.".into());
                                cx.notify();
                            }))
                            .child("Save"),
                    ),
            )
        })
        .into_any_element()
}

fn render_product_card(
    app: &WaGpuiApp,
    m: &MessageRow,
    prod: &crate::types::ProductCardData,
    privacy: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let blur = privacy.when_enabled(app.privacy_blur.blur_messages);
    let media = privacy.when_enabled(app.privacy_blur.blur_media);
    let thumb = prod
        .thumb_path
        .as_ref()
        .and_then(|p| app.media_images.get(p).cloned());
    let pid = prod.product_id.clone();
    let pname = prod.title.clone();
    let pdesc = prod.description.clone();
    let pprice = prod.price_display.clone();
    let pret = prod.retailer_id.clone();
    let purl = prod.url.clone();
    let pimg = prod.thumb_path.clone();
    div()
        .flex()
        .flex_col()
        .w(px(270.0))
        .max_w_full()
        .rounded(px(8.0))
        .overflow_hidden()
        .bg(pal.bg_quote)
        .when_some(thumb, |d, th| {
            d.child(media.image(
                img(th).w_full().h(px(130.0)).object_fit(ObjectFit::Cover),
                prod.thumb_path.as_ref().and_then(|p| app.lookup_blurred_media(p)),
                ObjectFit::Cover,
                0.,
            ))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(10.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(prod.title.clone())),
                )
                .when(!prod.price_display.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(pal.accent)
                            .child(blur.text(prod.price_display.clone())),
                    )
                })
                .when(!prod.description.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.text_muted)
                            .truncate()
                            .child(blur.text(prod.description.clone())),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("prod_cart_{}", m.id.as_str())))
                        .mt(px(4.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(pal.accent_dim)
                        .flex()
                        .justify_center()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.accent)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                            if let Some(ex) =
                                this.cart_items.iter_mut().find(|i| i.product.id == pid)
                            {
                                ex.quantity += 1;
                            } else {
                                this.cart_items.push(crate::types::CartItem {
                                    product: crate::types::CatalogProduct {
                                        id: pid.clone(),
                                        retailer_id: pret.clone(),
                                        name: pname.clone(),
                                        description: pdesc.clone(),
                                        price_display: pprice.clone(),
                                        url: purl.clone(),
                                        image_path: pimg.clone(),
                                    },
                                    quantity: 1,
                                });
                            }
                            this.notice_banner = Some(format!("Added {} to cart.", pname));
                            cx.notify();
                        }))
                        .child("Add to Cart"),
                ),
        )
        .into_any_element()
}

fn render_order_card(
    m: &MessageRow,
    ord: &crate::types::OrderCardData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let bjid = ord.seller_jid.clone();
    let oid = ord.order_id.clone();
    let tok = ord.token.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w(px(270.0))
        .max_w_full()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    svg()
                        .path("icons/catalogue.svg")
                        .size(px(18.0))
                        .text_color(pal.accent),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(if ord.title.is_empty() {
                            format!("Order · {} item(s)", ord.item_count)
                        } else {
                            ord.title.clone()
                        })),
                ),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_muted)
                .child(blur.text(format!(
                    "{} item(s) · {} {}",
                    ord.item_count, ord.total_display, ord.status
                ))),
        )
        .child(
            div()
                .id(SharedString::from(format!("ord_view_{}", m.id.as_str())))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(pal.bg_chrome)
                .flex()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(pal.accent)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.send_cmd(WaCommand::FetchOrder {
                        business_jid: bjid.clone(),
                        order_id: oid.clone(),
                        token: tok.clone(),
                    });
                    this.active_tab = crate::ui::app::SidebarTab::BusinessTools;
                    cx.notify();
                }))
                .child("View Order"),
        )
        .into_any_element()
}

fn render_group_invite_card(
    m: &MessageRow,
    ginv: &crate::types::GroupInviteCardData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let gjid = ginv.group_jid.clone();
    let code = ginv.invite_code.clone();
    let exp = ginv.expiration;
    let admin = ginv.admin_jid.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w(px(270.0))
        .max_w_full()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    svg()
                        .path("icons/communities.svg")
                        .size(px(18.0))
                        .text_color(pal.accent),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(ginv.group_name.clone())),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .child("WhatsApp Group Invite"),
        )
        .child(
            div()
                .id(SharedString::from(format!("ginv_join_{}", m.id.as_str())))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(pal.accent_dim)
                .flex()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(pal.accent)
                .cursor_pointer()
                .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
                    this.send_cmd(WaCommand::JoinGroupInviteV4 {
                        group_jid: gjid.clone(),
                        code: code.clone(),
                        expiration: exp,
                        admin_jid: admin.clone(),
                    });
                    this.notice_banner = Some("Joining invited group…".into());
                    cx.notify();
                }))
                .child("Join Group"),
        )
        .into_any_element()
}

fn render_call_bubble_card(
    app: &WaGpuiApp,
    m: &MessageRow,
    cb: &crate::types::CallBubbleData,
    blur: &Blur,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let peer_jid = if cb.peer_jid.is_empty() {
        m.chat_jid.as_str().to_string()
    } else {
        cb.peer_jid.clone()
    };
    let peer_name = app.resolve_contact_label(&peer_jid);
    let is_video = cb.is_video;
    let is_group = peer_jid.ends_with("@g.us");
    let icon = if cb.missed {
        "icons/call_missed.svg"
    } else if cb.is_video {
        "icons/video.svg"
    } else if cb.outgoing {
        "icons/call_outgoing.svg"
    } else {
        "icons/call_incoming.svg"
    };
    let title = if cb.missed {
        if is_video {
            "Missed video call"
        } else {
            "Missed voice call"
        }
    } else if is_video {
        "Video call"
    } else {
        "Voice call"
    };
    let sub = if cb.duration_secs > 0 {
        format!("{}:{:02}", cb.duration_secs / 60, cb.duration_secs % 60)
    } else if !cb.outcome.is_empty() {
        cb.outcome.clone()
    } else {
        "Click to call back".to_string()
    };
    div()
        .id(SharedString::from(format!("call_bub_{}", m.id.as_str())))
        .flex()
        .items_center()
        .gap(px(10.0))
        .w(px(240.0))
        .max_w_full()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.bg_quote)
        .cursor_pointer()
        .on_click(chat_listener(cx, &m.chat_jid, move |this, _, _, cx| {
            this.start_call(&peer_jid, &peer_name, is_video, is_group, cx);
        }))
        .child(
            div()
                .w(px(34.0))
                .h(px(34.0))
                .rounded_full()
                .bg(if cb.missed {
                    rgba(0xF15C6D24)
                } else {
                    pal.accent_dim
                })
                .flex()
                .items_center()
                .justify_center()
                .child(svg().path(icon).size(px(17.0)).text_color(if cb.missed {
                    pal.danger
                } else {
                    pal.accent
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text_primary)
                        .child(blur.text(title)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_muted)
                        .child(blur.text(sub)),
                ),
        )
        .into_any_element()
}

fn measure_line(window: &gpui::Window, text: &str, size: f32, pal: Palette) -> f32 {
    let line = text.split('\n').next().unwrap_or_default();
    if line.is_empty() {
        return 0.;
    }
    let run = gpui::TextRun {
        len: line.len(),
        font: window.text_style().font(),
        color: pal.text_primary.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(SharedString::from(line.to_owned()), px(size), &[run], None)
            .width,
    )
}
