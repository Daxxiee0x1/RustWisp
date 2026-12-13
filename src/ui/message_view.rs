use crate::anim_media::AnimatedMediaCache;
use crate::emoji_sprites;
use crate::formatting::{self, RichSpan};
use crate::store::sqlite::MessageRow;
use crate::types::{
    format_file_size, MediaAttachment, MediaKind, MessageDirection, MessageId, MessageStatus,
    PrivacyBlurConfig,
};
use crate::ui::app::UiMsg;
use crate::ui::canvas_fx;
use crate::ui::icons;
use crate::ui::palette::{file_badge_color, sender_name_color, Palette};
use iced::border::Radius;
use iced::widget::{
    button, column, container, horizontal_space, image, mouse_area, rich_text, row, slider, span,
    stack, text, text_editor,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Shadow, Vector};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

/// Snapshot of the in-app `cpal` voice-note playback state passed into `render_message_row`.
pub struct AudioBubbleState<'a> {
    pub active_msg_id: Option<&'a str>,
    pub is_playing: bool,
    pub progress: f32,
    pub elapsed_secs: f32,
    pub duration_secs: f32,
    pub active_peaks: Option<&'a [f32]>,
    pub speed_x10: u8,
    pub transcripts: &'a HashMap<String, String>,
}

/// Snapshot of the in-app streaming MP4/H.264 video player passed into `render_message_row`.
pub struct VideoBubbleState<'a> {
    pub active_msg_id: Option<&'a str>,
    pub frame: Option<&'a image::Handle>,
    pub playing: bool,
    pub muted: bool,
    pub volume_pct: u8,
    pub progress: f32,
    pub position_secs: u32,
    pub duration_secs: u32,
}

#[derive(Clone, Default)]
pub struct BubbleAnimState<'a> {
    /// `0.0 -> 1.0` entrance slide-up progress (1.0 = settled).
    pub entrance: f32,
    /// `0.0 -> 1.0` smooth hover action bar reveal progress.
    pub hover_anim: f32,
    /// `0.0 -> 1.0` smooth tick read-color transition (`text_muted` -> `tick_read`).
    pub tick_read_anim: f32,
    /// Optional `(emoji, 0.0..=1.0)` burst animation when a reaction lands.
    pub reaction_burst: Option<(&'a str, f32)>,
    /// Whether a long message has been expanded via "Baca selengkapnya".
    pub is_expanded: bool,
    /// Resolved quote sender `(display_name, optional_phone)` so raw `@lid` never leaks into reply boxes.
    pub quote_sender: Option<(String, Option<String>)>,
    /// Resolved quote preview text (mentions resolved to human names).
    pub quote_preview: Option<String>,
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let k = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.r + (b.r - a.r) * k,
        a.g + (b.g - a.g) * k,
        a.b + (b.b - a.b) * k,
        a.a + (b.a - a.a) * k,
    )
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

pub fn render_status_tick<'a>(pal: Palette, status: MessageStatus, size: f32) -> Element<'a, UiMsg> {
    render_status_tick_animated(pal, status, size, 1.0)
}

pub fn render_status_tick_animated<'a>(
    pal: Palette,
    status: MessageStatus,
    size: f32,
    read_anim: f32,
) -> Element<'a, UiMsg> {
    match status {
        MessageStatus::Pending => icons::icon(icons::CLOCK, size, pal.text_muted).into(),
        MessageStatus::Sent => icons::icon(icons::CHECK_SINGLE, size, pal.text_muted).into(),
        MessageStatus::Delivered => icons::icon(icons::CHECK_ALL, size, pal.text_muted).into(),
        MessageStatus::Read | MessageStatus::Played => {
            let col = lerp_color(pal.text_muted, pal.tick_read, ease_out_cubic(read_anim));
            icons::icon(icons::CHECK_ALL, size, col).into()
        }
    }
}

pub fn render_date_divider<'a>(pal: Palette, label: String) -> Element<'a, UiMsg> {
    container(
        container(text(label).size(11).color(pal.text_muted))
            .padding([4, 12])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_date_pill)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }),
    )
    .center_x(Length::Fill)
    .padding([6, 0])
    .into()
}

pub fn render_unread_divider<'a>(pal: Palette, unread_count: usize) -> Element<'a, UiMsg> {
    let label = if unread_count == 1 {
        "1 UNREAD MESSAGE".to_string()
    } else {
        format!("{unread_count} UNREAD MESSAGES")
    };
    container(
        container(text(label).size(11).color(pal.accent))
            .padding([5, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_date_pill)),
                border: Border {
                    color: pal.accent,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                ..Default::default()
            }),
    )
    .center_x(Length::Fill)
    .width(Length::Fill)
    .padding([8, 0])
    .into()
}

/// Groups 2+ consecutive photos from the same sender into a compact WhatsApp-style 2x1 / 2x2 photo album collage.
#[allow(clippy::too_many_arguments)]
pub fn render_photo_album_row<'a>(
    pal: Palette,
    is_dark: bool,
    photos: &'a [MessageRow],
    is_group: bool,
    is_cluster_first: bool,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    blurred_media: &'a HashMap<PathBuf, image::Handle>,
    blur_media: bool,
    clean_sender: String,
    sender_phone: Option<String>,
    sender_avatar: Option<Element<'static, UiMsg>>,
) -> Element<'a, UiMsg> {
    let Some(first) = photos.first() else {
        return container(text("")).into();
    };
    let last = photos.last().unwrap_or(first);
    let is_out = matches!(first.direction, MessageDirection::Outgoing);
    let bubble_bg = if is_out {
        pal.bg_outgoing
    } else {
        pal.bg_incoming
    };
    let sender_color = sender_name_color(&first.sender, is_dark);

    let make_tile = |m: &'a MessageRow, w: f32, h: f32, overflow_extra: usize| -> Element<'a, UiMsg> {
        let att = m.media.as_ref();
        let handle = att.and_then(|a| a.preview_path()).and_then(|p| {
            if blur_media {
                blurred_media.get(p).or_else(|| media_handles.get(p))
            } else {
                media_handles.get(p)
            }
        })
        .cloned();
        let tile_inner: Element<'a, UiMsg> = if let Some(hd) = handle {
            image(hd)
                .content_fit(ContentFit::Contain)
                .width(Length::Fixed(w))
                .height(Length::Fixed(h))
                .into()
        } else {
            container(icons::icon(icons::PHOTO, 24.0, pal.text_muted))
                .center_x(Length::Fixed(w))
                .center_y(Length::Fixed(h))
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_card_inner)),
                    ..Default::default()
                })
                .into()
        };
        let framed: Element<'a, UiMsg> = if overflow_extra > 0 {
            stack![
                tile_inner,
                container(text(format!("+{overflow_extra}")).size(22).color(Color::WHITE))
                    .center_x(Length::Fixed(w))
                    .center_y(Length::Fixed(h))
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.56))),
                        ..Default::default()
                    })
            ]
            .into()
        } else {
            tile_inner
        };
        let clipped = container(framed)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .style(|_| container::Style {
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        if let Some(a) = att {
            if let Some(dp) = a.local_path.clone().or_else(|| a.thumb_path.clone()) {
                let fname = a.file_name.clone().unwrap_or_else(|| "Photo.jpg".to_string());
                let meta = format_file_size(a.file_size);
                return button(clipped)
                    .padding(0)
                    .style(|_t, _s| button::Style::default())
                    .on_press(UiMsg::OpenLightbox(dp, fname, meta, a.local_path.clone()))
                    .into();
            }
            return button(clipped)
                .padding(0)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::RequestDownloadMedia(m.id.clone()))
                .into();
        }
        clipped.into()
    };

    let grid: Element<'a, UiMsg> = match photos.len() {
        2 => row![make_tile(&photos[0], 144.0, 144.0, 0), make_tile(&photos[1], 144.0, 144.0, 0)]
            .spacing(4)
            .into(),
        3 => column![
            row![make_tile(&photos[0], 144.0, 128.0, 0), make_tile(&photos[1], 144.0, 128.0, 0)].spacing(4),
            make_tile(&photos[2], 292.0, 134.0, 0),
        ]
        .spacing(4)
        .into(),
        _ => {
            let extra = photos.len().saturating_sub(4);
            column![
                row![make_tile(&photos[0], 144.0, 136.0, 0), make_tile(&photos[1], 144.0, 136.0, 0)].spacing(4),
                row![make_tile(&photos[2], 144.0, 136.0, 0), make_tile(&photos[3], 144.0, 136.0, extra)].spacing(4),
            ]
            .spacing(4)
            .into()
        }
    };

    let mut body_col = column![].spacing(4);
    if is_group && !is_out && is_cluster_first {
        if blur_media {
            body_col = body_col.push(canvas_fx::gaussian_blurred_text(
                &clean_sender,
                sender_color,
                12.0,
                6.5,
                180.0,
                1,
            ));
        } else {
            let mut hdr_row = row![
                text(clean_sender)
                    .size(12)
                    .font(iced::Font {
                        weight: iced::font::Weight::Bold,
                        ..iced::Font::DEFAULT
                    })
                    .shaping(text::Shaping::Advanced)
                    .color(sender_color),
            ]
            .align_y(Alignment::Center)
            .spacing(6);
            if let Some(phone) = sender_phone {
                hdr_row = hdr_row.push(text(phone).size(11).color(pal.text_muted));
            }
            body_col = body_col.push(hdr_row);
        }
    }
    body_col = body_col.push(grid);

    let mut footer_row = row![
        text(format!("{} photos · {}", photos.len(), formatting::format_local_time(last.ts)))
            .size(10)
            .color(pal.text_muted),
    ]
    .align_y(Alignment::Center)
    .spacing(4);
    if is_out {
        footer_row = footer_row.push(render_status_tick(pal, last.status, 13.0));
    }

    let radius = Radius {
        top_left: if is_cluster_first && !is_out { 0.0 } else { 10.0 },
        top_right: if is_cluster_first && is_out { 0.0 } else { 10.0 },
        bottom_right: 10.0,
        bottom_left: 10.0,
    };
    let bubble = container(column![body_col, footer_row].spacing(4).align_x(Alignment::End))
        .padding([6, 6])
        .style(move |_| container::Style {
            background: Some(Background::Color(bubble_bg)),
            border: Border {
                radius,
                ..Default::default()
            },
            ..Default::default()
        });
    let with_tail: Element<'a, UiMsg> = if is_cluster_first {
        if is_out {
            row![bubble, canvas_fx::bubble_tail(true, bubble_bg)]
                .align_y(Alignment::Start)
                .into()
        } else {
            row![canvas_fx::bubble_tail(false, bubble_bg), bubble]
                .align_y(Alignment::Start)
                .into()
        }
    } else if is_out {
        row![bubble, container(text("")).width(Length::Fixed(8.0))].into()
    } else {
        row![container(text("")).width(Length::Fixed(8.0)), bubble].into()
    };
    let with_av: Element<'a, UiMsg> = if !is_out && is_group {
        let av = sender_avatar.unwrap_or_else(|| container(text("")).width(Length::Fixed(28.0)).into());
        row![av, with_tail].align_y(Alignment::Start).spacing(6).into()
    } else {
        with_tail
    };
    container(with_av)
        .width(Length::Fill)
        .align_x(if is_out { Alignment::End } else { Alignment::Start })
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn render_message_row<'a>(
    pal: Palette,
    is_dark: bool,
    m: &'a MessageRow,
    is_group: bool,
    is_cluster_first: bool,
    highlight_alpha: f32,
    is_hovered: bool,
    multi_select_mode: bool,
    is_selected: bool,
    audio_state: &AudioBubbleState<'a>,
    video_state: &VideoBubbleState<'a>,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    blurred_media: &'a HashMap<PathBuf, image::Handle>,
    anim_cache: &'a AnimatedMediaCache,
    anim_ms: u64,
    selecting_editor: Option<&'a text_editor::Content>,
    clean_sender: String,
    sender_phone: Option<String>,
    resolved_body: String,
    sender_avatar: Option<Element<'static, UiMsg>>,
    privacy_blur: PrivacyBlurConfig,
    bubble_max_w: f32,
    bubble_anim: BubbleAnimState<'a>,
) -> Element<'a, UiMsg> {
    let blur_sigma = privacy_blur.strength.sigma_px();
    let blur_text_now = privacy_blur.enabled && privacy_blur.blur_messages && !is_hovered && !m.deleted;
    let blur_media_now = privacy_blur.enabled && privacy_blur.blur_media && !is_hovered && !m.deleted;
    let is_out = matches!(m.direction, MessageDirection::Outgoing);
    let bubble_bg = if is_out {
        pal.bg_outgoing
    } else {
        pal.bg_incoming
    };
    let is_sticker = m
        .media
        .as_ref()
        .is_some_and(|a| a.kind == MediaKind::Sticker)
        && !m.deleted;
    let sender_color = sender_name_color(&m.sender, is_dark);

    // Clean WhatsApp compact footer: NO horizontal_space() (Length::Fill would stretch bubbles!).
    let mut footer_row = row![].align_y(Alignment::Center).spacing(4);
    if m.edited && !m.deleted {
        footer_row = footer_row.push(text("Edited").size(10).color(pal.text_muted));
    }
    if m.starred {
        footer_row = footer_row.push(icons::icon(icons::STAR, 11.0, pal.text_muted));
    }
    footer_row = footer_row.push(
        text(formatting::format_local_time(m.ts))
            .size(10)
            .color(pal.text_muted),
    );
    if is_out {
        footer_row = footer_row.push(render_status_tick_animated(
            pal,
            m.status,
            13.0,
            bubble_anim.tick_read_anim,
        ));
    }

    let footer_el: Element<'a, UiMsg> = if is_sticker {
        container(footer_row)
            .padding([2, 7])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_date_pill)),
                border: Border {
                    radius: 10.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    } else {
        footer_row.into()
    };

    let has_rich = m.rich.poll.is_some()
        || m.rich.event.is_some()
        || m.rich.contact.is_some()
        || m.rich.location.is_some()
        || m.rich.live_location.is_some()
        || m.rich.link_preview.is_some()
        || m.rich.call_bubble.is_some()
        || m.rich.product.is_some()
        || m.rich.order.is_some()
        || m.rich.interactive.is_some()
        || m.rich.group_invite.is_some()
        || m.rich.undecryptable
        || m.rich.is_ptv
        || m.rich.view_once;
    let show_sender_header = !is_out && is_group && is_cluster_first;
    let is_compact_inline_text = !m.deleted
        && m.media.is_none()
        && !has_rich
        && m.reply_to.is_none()
        && !m.forwarded
        && !show_sender_header
        && !resolved_body.contains('\n')
        && resolved_body.chars().count() <= 40;

    let bubble_inner: Element<'a, UiMsg> = if is_compact_inline_text {
        // Short single-line text message: place text and timestamp on one snug WhatsApp row.
        let inline_body: Element<'a, UiMsg> = if blur_text_now {
            canvas_fx::gaussian_blurred_text(
                &resolved_body,
                pal.text_primary,
                14.0,
                blur_sigma,
                (bubble_max_w - 86.0).max(76.0),
                2,
            )
        } else {
            render_rich_body(pal, resolved_body)
        };
        row![inline_body, footer_el]
            .align_y(Alignment::End)
            .spacing(10)
            .into()
    } else {
        let body_narrower_than_footer = !has_rich
            && m.media.is_none()
            && m.reply_to.is_none()
            && !m.forwarded
            && !show_sender_header
            && !m.deleted
            && resolved_body.lines().all(|l| l.chars().count() < 12);
        let mut body_col = column![].spacing(5).align_x(Alignment::Start);

        if show_sender_header {
            if privacy_blur.enabled && privacy_blur.blur_contacts && !is_hovered {
                body_col = body_col.push(canvas_fx::gaussian_blurred_text(
                    &clean_sender,
                    sender_color,
                    12.0,
                    blur_sigma,
                    180.0,
                    1,
                ));
            } else {
                let mut hdr_row = row![
                    text(clean_sender.clone())
                        .size(12)
                        .font(iced::Font {
                            weight: iced::font::Weight::Bold,
                            ..iced::Font::DEFAULT
                        })
                        .shaping(text::Shaping::Advanced)
                        .color(sender_color),
                ]
                .align_y(Alignment::Center)
                .spacing(6);
                if let Some(phone) = sender_phone {
                    hdr_row = hdr_row.push(horizontal_space());
                    hdr_row = hdr_row.push(text(phone).size(11).color(pal.text_muted));
                }
                body_col = body_col.push(
                    button(hdr_row)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(UiMsg::OpenSenderContactInfo(m.sender.clone())),
                );
            }
        }

        if m.forwarded && !m.deleted {
            body_col = body_col.push(
                row![
                    icons::icon(icons::FORWARD, 12.0, pal.text_muted),
                    text("Forwarded").size(11).color(pal.text_muted),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            );
        }

        if let Some(quote) = &m.reply_to {
            if !m.deleted {
                let target_id = MessageId::new(quote.message_id.clone());
                let (q_name, q_phone) = bubble_anim
                    .quote_sender
                    .clone()
                    .unwrap_or_else(|| (quote.sender.clone(), None));
                let q_sender_el: Element<'a, UiMsg> = if privacy_blur.enabled && privacy_blur.blur_contacts && !is_hovered {
                    canvas_fx::gaussian_blurred_text(&q_name, pal.accent, 11.0, blur_sigma, 180.0, 1)
                } else {
                    let mut qs_row = row![
                        text(q_name)
                            .size(11)
                            .font(iced::Font {
                                weight: iced::font::Weight::Bold,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8);
                    if let Some(qp) = q_phone {
                        qs_row = qs_row.push(horizontal_space());
                        qs_row = qs_row.push(text(qp).size(10).color(pal.text_muted));
                    }
                    qs_row.into()
                };
                let raw_prev = bubble_anim
                    .quote_preview
                    .as_deref()
                    .unwrap_or(&quote.preview);
                let q_prev_str = truncate_preview(raw_prev, 64);
                let q_prev_el: Element<'a, UiMsg> = if blur_text_now {
                    canvas_fx::gaussian_blurred_text(&q_prev_str, pal.text_muted, 12.0, blur_sigma, 220.0, 1)
                } else {
                    text(q_prev_str)
                        .size(12)
                        .shaping(text::Shaping::Advanced)
                        .color(pal.text_muted)
                        .into()
                };
                let quote_box = button(
                    row![
                        container(text(""))
                            .width(Length::Fixed(3.0))
                            .height(Length::Fixed(34.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.accent)),
                                border: Border {
                                    radius: 2.0.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                        column![q_sender_el, q_prev_el].spacing(2),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([6, 8])
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(pal.bg_quote)),
                    text_color: pal.text_primary,
                    border: Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .on_press(UiMsg::JumpToMessage(target_id));
                body_col = body_col.push(quote_box);
            }
        }

        if m.deleted {
            body_col = body_col.push(
                row![
                    icons::icon(icons::BLOCK, 13.0, pal.text_muted),
                    text("This message was deleted").size(13).color(pal.text_muted),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );
        } else {
            if let Some(poll) = &m.rich.poll {
                let total_votes: u32 = poll
                    .options
                    .iter()
                    .map(|o| o.votes)
                    .sum::<u32>()
                    .max(poll.my_selected.len() as u32);
                let mut p_col = column![
                    row![
                        icons::icon(icons::POLL, 15.0, pal.accent),
                        if blur_text_now {
                            canvas_fx::gaussian_blurred_text(&poll.question, pal.text_primary, 14.0, blur_sigma, 240.0, 2)
                        } else {
                            text(&poll.question)
                                .size(14)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Medium,
                                    ..iced::Font::DEFAULT
                                })
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary)
                                .into()
                        },
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                    text(if poll.selectable_count == 1 {
                        "Select one"
                    } else {
                        "Select one or more"
                    })
                    .size(11)
                    .color(pal.text_muted),
                ]
                .spacing(6);
                for (opt_idx, opt) in poll.options.iter().enumerate() {
                    let picked = poll.my_selected.contains(&opt_idx);
                    let eff_votes = opt.votes.max(u32::from(picked));
                    let frac = if total_votes > 0 {
                        (eff_votes as f32 / total_votes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let fill_w = (248.0 * frac).max(if picked { 6.0 } else { 0.0 });
                    let mid = m.id.clone();
                    p_col = p_col.push(
                        button(
                            column![
                                row![
                                    container(text(if picked { "✓" } else { "" }).size(10).color(pal.on_accent))
                                        .center_x(Length::Fixed(16.0))
                                        .center_y(Length::Fixed(16.0))
                                        .style(move |_| container::Style {
                                            background: Some(Background::Color(if picked {
                                                pal.accent
                                            } else {
                                                Color::TRANSPARENT
                                            })),
                                            border: Border {
                                                color: if picked { pal.accent } else { pal.text_muted },
                                                width: 1.5,
                                                radius: 8.0.into(),
                                            },
                                            ..Default::default()
                                        }),
                                    text(&opt.name)
                                        .size(13)
                                        .shaping(text::Shaping::Advanced)
                                        .color(pal.text_primary),
                                    horizontal_space(),
                                    text(format!("{eff_votes}"))
                                        .size(11)
                                        .color(if picked { pal.accent } else { pal.text_muted }),
                                ]
                                .align_y(Alignment::Center)
                                .spacing(8),
                                container(
                                    container(text(""))
                                        .width(Length::Fixed(fill_w))
                                        .height(Length::Fixed(4.0))
                                        .style(move |_| container::Style {
                                            background: Some(Background::Color(pal.accent)),
                                            border: Border {
                                                radius: 2.0.into(),
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }),
                                )
                                .width(Length::Fixed(248.0))
                                .height(Length::Fixed(4.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(pal.border_subtle)),
                                    border: Border {
                                        radius: 2.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                            ]
                            .spacing(5),
                        )
                        .width(Length::Fixed(272.0))
                        .padding([6, 10])
                        .style(move |_t, s| button::Style {
                            background: Some(Background::Color(if picked {
                                pal.accent_dim
                            } else if matches!(s, button::Status::Hovered) {
                                pal.bg_hover
                            } else {
                                pal.bg_quote
                            })),
                            text_color: pal.text_primary,
                            border: Border {
                                color: if picked { pal.accent } else { pal.border_subtle },
                                width: 1.0,
                                radius: 8.0.into(),
                            },
                            ..Default::default()
                        })
                        .on_press(UiMsg::VotePollOption(mid, opt_idx)),
                    );
                }
                body_col = body_col.push(p_col);
            }

            if let Some(ev) = &m.rich.event {
                let when = ev
                    .start_time
                    .map(|t| {
                        format!(
                            "{} at {}",
                            formatting::format_date_divider(t),
                            formatting::format_local_time(t)
                        )
                    })
                    .unwrap_or_else(|| "Time TBD".to_string());
                let mut ev_col = column![
                    row![
                        icons::icon(icons::EVENT, 16.0, pal.accent),
                        if blur_text_now {
                            canvas_fx::gaussian_blurred_text(&ev.name, pal.text_primary, 14.0, blur_sigma, 220.0, 2)
                        } else {
                            text(&ev.name).size(14).color(pal.text_primary).into()
                        },
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                    text(when).size(12).color(pal.accent),
                ]
                .spacing(4);
                if let Some(loc) = ev.location.as_deref().filter(|s| !s.is_empty()) {
                    ev_col = ev_col.push(if blur_text_now {
                        canvas_fx::gaussian_blurred_text(loc, pal.text_muted, 12.0, blur_sigma, 220.0, 1)
                    } else {
                        text(loc).size(12).color(pal.text_muted).into()
                    });
                }
                if let Some(desc) = ev.description.as_deref().filter(|s| !s.is_empty()) {
                    ev_col = ev_col.push(if blur_text_now {
                        canvas_fx::gaussian_blurred_text(desc, pal.text_primary, 12.0, blur_sigma, 220.0, 2)
                    } else {
                        text(desc).size(12).color(pal.text_primary).into()
                    });
                }
                let cur_rsvp = ev.my_rsvp.as_deref().unwrap_or("");
                let rsvp_row = row(["Going", "Maybe", "Can't go"].into_iter().map(|choice| {
                    let active = cur_rsvp == choice;
                    let mid = m.id.clone();
                    button(
                        text(choice)
                            .size(11)
                            .color(if active { pal.on_accent } else { pal.text_primary }),
                    )
                    .padding([4, 9])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if active {
                            pal.accent
                        } else if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_quote
                        })),
                        text_color: if active { pal.on_accent } else { pal.text_primary },
                        border: Border {
                            color: if active { pal.accent } else { pal.border_subtle },
                            width: 1.0,
                            radius: 12.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::RsvpEvent(mid, choice.to_string()))
                    .into()
                }))
                .spacing(6);
                ev_col = ev_col.push(rsvp_row);
                body_col = body_col.push(
                    container(ev_col)
                        .width(Length::Fixed(280.0))
                        .padding(10)
                        .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(ct) = &m.rich.contact {
                let digits: String = ct.phone.chars().filter(|c| c.is_ascii_digit()).collect();
                let mut card_col = column![
                    row![
                        icons::icon(icons::CONTACT, 20.0, pal.accent),
                        column![
                            if blur_text_now || (privacy_blur.enabled && privacy_blur.blur_contacts && !is_hovered) {
                                canvas_fx::gaussian_blurred_text(&ct.display_name, pal.text_primary, 14.0, blur_sigma, 200.0, 1)
                            } else {
                                text(&ct.display_name).size(14).color(pal.text_primary).into()
                            },
                            if blur_text_now || (privacy_blur.enabled && privacy_blur.blur_contacts && !is_hovered) {
                                canvas_fx::gaussian_blurred_text(&ct.phone, pal.text_muted, 12.0, blur_sigma, 180.0, 1)
                            } else {
                                text(&ct.phone).size(12).color(pal.text_muted).into()
                            },
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                ]
                .spacing(8);
                if !digits.is_empty() {
                    card_col = card_col.push(
                        button(text("Message contact").size(12).color(pal.accent))
                            .width(Length::Fill)
                            .padding([6, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SelectChat(crate::types::Jid::new(format!(
                                "{digits}@s.whatsapp.net"
                            )))),
                    );
                }
                body_col = body_col.push(
                    container(card_col)
                        .width(Length::Fixed(272.0))
                        .padding(10)
                        .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(loc) = &m.rich.location {
                let maps_url = format!(
                    "https://www.openstreetmap.org/?mlat={}&mlon={}#map=15/{}/{}",
                    loc.latitude, loc.longitude, loc.latitude, loc.longitude
                );
                let title = loc.name.as_deref().unwrap_or("Shared location");
                let coords = format!("{:.5}, {:.5}", loc.latitude, loc.longitude);
                let sub_line = loc.address.clone().unwrap_or(coords);
                body_col = body_col.push(
                    container(
                        column![
                            row![
                                icons::icon(icons::LOCATION, 18.0, pal.accent),
                                column![
                                    if blur_text_now {
                                        canvas_fx::gaussian_blurred_text(title, pal.text_primary, 13.0, blur_sigma, 210.0, 1)
                                    } else {
                                        text(title).size(13).color(pal.text_primary).into()
                                    },
                                    if blur_text_now {
                                        canvas_fx::gaussian_blurred_text(&sub_line, pal.text_muted, 11.0, blur_sigma, 210.0, 1)
                                    } else {
                                        text(sub_line).size(11).color(pal.text_muted).into()
                                    },
                                ]
                                .spacing(2),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                            button(text("Open in Map").size(12).color(pal.accent))
                                .padding([5, 10])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::OpenExternalUrl(maps_url)),
                        ]
                        .spacing(6),
                    )
                    .width(Length::Fixed(272.0))
                    .padding(10)
                    .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(lp) = &m.rich.link_preview {
                let target_url = lp.url.clone();
                let mut lp_text_col = column![
                    if blur_text_now {
                        canvas_fx::gaussian_blurred_text(&lp.domain, pal.tick_read, 11.0, blur_sigma, 220.0, 1)
                    } else {
                        text(&lp.domain).size(11).color(pal.tick_read).into()
                    },
                    if blur_text_now {
                        canvas_fx::gaussian_blurred_text(&truncate_preview(&lp.title, 52), pal.text_primary, 12.0, blur_sigma, 220.0, 2)
                    } else {
                        text(truncate_preview(&lp.title, 52))
                            .size(12)
                            .color(pal.text_primary)
                            .into()
                    },
                ]
                .spacing(2);
                if let Some(desc) = &lp.description {
                    lp_text_col = lp_text_col.push(
                        if blur_text_now {
                            canvas_fx::gaussian_blurred_text(&truncate_preview(desc, 72), pal.text_muted, 11.0, blur_sigma, 220.0, 2)
                        } else {
                            text(truncate_preview(desc, 72))
                                .size(11)
                                .color(pal.text_muted)
                                .into()
                        },
                    );
                }
                let mut lp_row = row![
                    container(text(""))
                        .width(Length::Fixed(3.0))
                        .height(Length::Fixed(if lp.description.is_some() { 48.0 } else { 36.0 }))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.tick_read)),
                            border: Border {
                                radius: 2.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    lp_text_col,
                ]
                .align_y(Alignment::Center)
                .spacing(8);
                if let Some(tp) = &lp.thumb_path {
                    if let Some(h) = media_handles.get(tp) {
                        lp_row = lp_row.push(horizontal_space()).push(
                            container(
                                image(h.clone())
                                    .content_fit(ContentFit::Contain)
                                    .width(Length::Fixed(48.0))
                                    .height(Length::Fixed(48.0)),
                            )
                            .style(move |_| container::Style {
                                border: Border {
                                    radius: 6.0.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                        );
                    }
                }
                body_col = body_col.push(
                    button(lp_row)
                    .width(Length::Fixed(288.0))
                    .padding([6, 8])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_quote
                        })),
                        text_color: pal.text_primary,
                        border: Border {
                            radius: 7.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::OpenExternalUrl(target_url)),
                );
            }

            if let Some(prod) = &m.rich.product {
                let mut pcol = column![
                    row![
                        icons::icon(icons::STOREFRONT, 14.0, pal.accent),
                        text("Catalog Product").size(11).color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5),
                    text(&prod.title).size(13).color(pal.text_primary),
                    text(&prod.price_display).size(12).color(pal.accent),
                ]
                .spacing(4);
                if !prod.description.is_empty() {
                    pcol = pcol.push(
                        text(truncate_preview(&prod.description, 88))
                            .size(11)
                            .color(pal.text_muted),
                    );
                }
                if let Some(tp) = &prod.thumb_path {
                    if let Some(h) = media_handles.get(tp) {
                        pcol = column![
                            container(
                                image(h.clone())
                                    .content_fit(ContentFit::Contain)
                                    .width(Length::Fixed(256.0))
                                    .height(Length::Fixed(136.0)),
                            )
                            .style(move |_| container::Style {
                                border: Border { radius: 6.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                            pcol,
                        ]
                        .spacing(6);
                    }
                }
                if let Some(u) = &prod.url {
                    pcol = pcol.push(
                        button(text("Open product link").size(11).color(pal.tick_read))
                            .padding([4, 8])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::OpenExternalUrl(u.clone())),
                    );
                }
                body_col = body_col.push(
                    container(pcol)
                        .width(Length::Fixed(272.0))
                        .padding(8)
                        .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(ord) = &m.rich.order {
                let seller = ord.seller_jid.clone();
                let oid = ord.order_id.clone();
                let tok = ord.token.clone();
                body_col = body_col.push(
                    container(
                        column![
                            row![
                                icons::icon(icons::CATALOGUE, 15.0, pal.accent),
                                text(&ord.title).size(13).color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                            text(format!(
                                "{} item(s) · {} · {}",
                                ord.item_count, ord.total_display, ord.status
                            ))
                            .size(12)
                            .color(pal.text_muted),
                            button(text("Inspect order details").size(12).color(pal.on_accent))
                                .padding([5, 12])
                                .style(move |_t, _s| button::Style {
                                    background: Some(Background::Color(pal.accent)),
                                    text_color: pal.on_accent,
                                    border: Border { radius: 8.0.into(), ..Default::default() },
                                    ..Default::default()
                                })
                                .on_press(UiMsg::InspectOrderFromCard {
                                    seller_jid: seller,
                                    order_id: oid,
                                    token: tok,
                                }),
                        ]
                        .spacing(6),
                    )
                    .width(Length::Fixed(272.0))
                    .padding(10)
                    .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(gi) = &m.rich.group_invite {
                let gjid = gi.group_jid.clone();
                let code = gi.invite_code.clone();
                let exp = gi.expiration;
                let admin = gi.admin_jid.clone();
                body_col = body_col.push(
                    container(
                        column![
                            row![
                                icons::icon(icons::COMMUNITIES, 15.0, pal.accent),
                                text(&gi.group_name).size(13).color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                            text("WhatsApp Group Invite").size(11).color(pal.text_muted),
                            button(text("Join group").size(12).color(pal.on_accent))
                                .padding([5, 12])
                                .style(move |_t, _s| button::Style {
                                    background: Some(Background::Color(pal.accent)),
                                    text_color: pal.on_accent,
                                    border: Border { radius: 8.0.into(), ..Default::default() },
                                    ..Default::default()
                                })
                                .on_press(UiMsg::JoinGroupInviteV4 {
                                    group_jid: gjid,
                                    code,
                                    expiration: exp,
                                    admin_jid: admin,
                                }),
                        ]
                        .spacing(6),
                    )
                    .width(Length::Fixed(264.0))
                    .padding(10)
                    .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(ll) = &m.rich.live_location {
                let maps_url = format!(
                    "https://www.openstreetmap.org/?mlat={}&mlon={}#map=16/{}/{}",
                    ll.latitude, ll.longitude, ll.latitude, ll.longitude
                );
                body_col = body_col.push(
                    container(
                        column![
                            row![
                                icons::icon(icons::LOCATION, 15.0, pal.accent),
                                text("Live Location").size(13).color(pal.accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                            text(format!("{:.5}, {:.5}", ll.latitude, ll.longitude))
                                .size(11)
                                .color(pal.text_muted),
                            button(text("Open in Map").size(11).color(pal.tick_read))
                                .padding([4, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::OpenExternalUrl(maps_url)),
                        ]
                        .spacing(4),
                    )
                    .width(Length::Fixed(256.0))
                    .padding(8)
                    .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(ic) = &m.rich.interactive {
                let mut icol = column![].spacing(4);
                if let Some(hdr) = &ic.header {
                    icol = icol.push(text(hdr).size(13).color(pal.text_primary));
                }
                if !ic.body.is_empty() {
                    icol = icol.push(render_rich_body(pal, ic.body.clone()));
                }
                if let Some(ftr) = &ic.footer {
                    icol = icol.push(text(ftr).size(11).color(pal.text_muted));
                }
                if !ic.buttons.is_empty() {
                    let mut brow = row![].spacing(6);
                    for b in ic.buttons.iter().take(3) {
                        brow = brow.push(
                            container(text(b).size(11).color(pal.accent))
                                .padding([4, 8])
                                .style(move |_| inner_card_style(pal)),
                        );
                    }
                    icol = icol.push(brow);
                }
                body_col = body_col.push(
                    container(icol)
                        .width(Length::Fixed(272.0))
                        .padding(8)
                        .style(move |_| inner_card_style(pal)),
                );
            }

            if let Some(cm) = &m.rich.comment {
                body_col = body_col.push(
                    row![
                        icons::icon(icons::COMMENT, 12.0, pal.accent),
                        text(format!("Comment on: {}", truncate_preview(&cm.parent_preview, 32)))
                            .size(11)
                            .color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5),
                );
            }

            if m.rich.undecryptable {
                body_col = body_col.push(
                    button(
                        row![
                            icons::icon(icons::REFRESH, 13.0, pal.on_accent),
                            text("Retry from phone (PDO)").size(11).color(pal.on_accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(5),
                    )
                    .padding([5, 10])
                    .style(move |_t, _s| button::Style {
                        background: Some(Background::Color(pal.accent)),
                        text_color: pal.on_accent,
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::RetryUndecryptableMessage(m.id.clone())),
                );
            }

            if m.rich.is_ptv {
                let dur = m.rich.video_duration_secs;
                body_col = body_col.push(
                    row![
                        container(icons::icon(icons::VIDEO, 13.0, pal.on_accent))
                            .center_x(Length::Fixed(24.0))
                            .center_y(Length::Fixed(24.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.accent)),
                                border: Border { radius: 12.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                        text(format!("Video note · {:02}:{:02}", dur / 60, dur % 60))
                            .size(11)
                            .color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                );
            }

            if let Some(cb) = &m.rich.call_bubble {
                let outcome_low = cb.outcome.trim().to_ascii_lowercase();
                let is_declined = outcome_low == "declined" || outcome_low == "rejected";
                let call_title = match (cb.missed, cb.is_video) {
                    (true, false) => "Missed voice call",
                    (true, true) => "Missed video call",
                    (false, false) => "Voice call",
                    (false, true) => "Video call",
                };
                let call_sub = if cb.missed {
                    "Click to call back".to_string()
                } else if is_declined {
                    "Declined".to_string()
                } else if cb.duration_secs > 0 {
                    let secs = cb.duration_secs;
                    if secs < 60 {
                        if secs == 1 {
                            "1 second".to_string()
                        } else {
                            format!("{secs} seconds")
                        }
                    } else if secs < 3600 {
                        let m = secs / 60;
                        let s = secs % 60;
                        if s == 0 {
                            if m == 1 { "1 minute".to_string() } else { format!("{m} minutes") }
                        } else {
                            format!("{m} min {s} sec")
                        }
                    } else {
                        let h = secs / 3600;
                        let m = (secs % 3600) / 60;
                        format!("{h} hr {m} min")
                    }
                } else if !cb.outcome.is_empty() {
                    cb.outcome.clone()
                } else if cb.outgoing || is_out {
                    "No answer".to_string()
                } else {
                    "Call ended".to_string()
                };
                let icon_svg = if cb.missed || is_declined {
                    icons::CALL_MISSED
                } else if cb.is_video {
                    icons::VIDEO
                } else if cb.outgoing || is_out {
                    icons::CALL_OUTGOING
                } else {
                    icons::CALLS
                };
                let icon_fg = if cb.missed || is_declined {
                    pal.danger
                } else if is_out {
                    Color::WHITE
                } else {
                    pal.text_primary
                };
                let badge_bg = if is_out {
                    Color::from_rgba(0.0, 0.0, 0.0, 0.22)
                } else {
                    pal.bg_hover
                };
                let card_bg = if is_out {
                    Color::from_rgba(0.0, 0.0, 0.0, 0.14)
                } else {
                    pal.bg_card_inner
                };
                let card_hover_bg = if is_out {
                    Color::from_rgba(0.0, 0.0, 0.0, 0.24)
                } else {
                    pal.bg_hover
                };
                let target_jid = if cb.peer_jid.is_empty() {
                    m.chat_jid.as_str().to_string()
                } else {
                    cb.peer_jid.clone()
                };
                let target_name = if clean_sender.is_empty() || clean_sender == "You" {
                    formatting::format_jid_human(&target_jid)
                } else {
                    clean_sender.clone()
                };
                let is_grp_call = target_jid.ends_with("@g.us");
                let callback_msg = if cb.is_video {
                    UiMsg::StartVideoCall(target_jid, target_name, is_grp_call)
                } else {
                    UiMsg::StartVoiceCall(target_jid, target_name, is_grp_call)
                };
                body_col = body_col.push(
                    button(
                        row![
                            container(icons::icon(icon_svg, 18.0, icon_fg))
                                .center_x(Length::Fixed(38.0))
                                .center_y(Length::Fixed(38.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(badge_bg)),
                                    border: Border {
                                        radius: 19.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                            column![
                                text(call_title)
                                    .size(14)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Medium,
                                        ..iced::Font::DEFAULT
                                    })
                                    .color(pal.text_primary),
                                text(call_sub).size(12).color(pal.text_muted),
                            ]
                            .spacing(2),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(12),
                    )
                    .width(Length::Fixed(264.0))
                    .padding([10, 12])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            card_hover_bg
                        } else {
                            card_bg
                        })),
                        text_color: pal.text_primary,
                        border: Border {
                            radius: 8.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(callback_msg),
                );
            }

            if m.rich.view_once {
                let kind_lbl = match m.media.as_ref().map(|a| a.kind) {
                    Some(MediaKind::Image) => "Photo",
                    Some(MediaKind::Video) => "Video",
                    Some(MediaKind::Audio) => if m.rich.is_ptt { "Voice message" } else { "Audio" },
                    Some(MediaKind::Document) => "Document",
                    _ => "Media",
                };
                if m.rich.view_once_unavailable {
                    body_col = body_col.push(
                        container(
                            row![
                                container(text("1").size(11).color(pal.text_muted))
                                    .center_x(Length::Fixed(20.0))
                                    .center_y(Length::Fixed(20.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.bg_hover)),
                                        border: Border {
                                            color: pal.border_subtle,
                                            width: 1.0,
                                            radius: 10.0.into(),
                                        },
                                        ..Default::default()
                                    }),
                                column![
                                    text(format!("View-once {kind_lbl}")).size(13).color(pal.text_primary),
                                    text("View-once media: open on your primary phone (withheld from Web companions by WhatsApp)")
                                        .size(11)
                                        .color(pal.text_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([8, 12])
                        .style(move |_| inner_card_style(pal)),
                    );
                } else if m.rich.view_once_opened {
                    body_col = body_col.push(
                        container(
                            row![
                                icons::icon(icons::LOCK, 13.0, pal.text_muted),
                                text(format!("Opened · View-once {kind_lbl}"))
                                    .size(12)
                                    .color(pal.text_muted),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .padding([7, 10])
                        .style(move |_| inner_card_style(pal)),
                    );
                } else if is_out {
                    body_col = body_col.push(
                        container(
                            row![
                                container(text("1").size(11).color(pal.on_accent))
                                    .center_x(Length::Fixed(20.0))
                                    .center_y(Length::Fixed(20.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.accent)),
                                        border: Border { radius: 10.0.into(), ..Default::default() },
                                        ..Default::default()
                                    }),
                                text(format!("{kind_lbl} · Sent as View once"))
                                    .size(13)
                                    .color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([8, 12])
                        .style(move |_| inner_card_style(pal)),
                    );
                } else {
                    let action_verb = if matches!(m.media.as_ref().map(|a| a.kind), Some(MediaKind::Audio)) {
                        "Click to listen once"
                    } else {
                        "Click to view once"
                    };
                    body_col = body_col.push(
                        button(
                            row![
                                container(text("1").size(11).color(pal.on_accent))
                                    .center_x(Length::Fixed(20.0))
                                    .center_y(Length::Fixed(20.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.accent)),
                                        border: Border {
                                            radius: 10.0.into(),
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    }),
                                text(format!("{kind_lbl} · {action_verb}"))
                                    .size(13)
                                    .color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([8, 12])
                        .style(move |_t, s| button::Style {
                            background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                                pal.bg_hover
                            } else {
                                pal.bg_card_inner
                            })),
                            text_color: pal.text_primary,
                            border: Border {
                                color: pal.accent,
                                width: 1.0,
                                radius: 10.0.into(),
                            },
                            ..Default::default()
                        })
                        .on_press(UiMsg::OpenViewOnce(m.id.clone())),
                    );
                }
            } else if let Some(att) = &m.media {
                body_col = body_col.push(render_media_attachment(
                    pal,
                    &m.id,
                    att,
                    m.rich.is_ptt,
                    &m.rich.audio_waveform,
                    m.rich.audio_duration_secs,
                    m.rich.doc_page_count,
                    is_out,
                    audio_state,
                    video_state,
                    hash_str(m.id.as_str()),
                    media_handles,
                    blurred_media,
                    blur_media_now,
                    blur_sigma,
                    anim_cache,
                    anim_ms,
                ));
            }

            if !resolved_body.trim().is_empty() && !m.rich.view_once {
                if blur_text_now {
                    body_col = body_col.push(canvas_fx::gaussian_blurred_text(
                        &resolved_body,
                        pal.text_primary,
                        14.0,
                        blur_sigma,
                        (bubble_max_w - 22.0).max(120.0),
                        0,
                    ));
                } else if let Some(sel_content) = selecting_editor {
                    body_col = body_col.push(
                        column![
                            text_editor(sel_content)
                                .on_action(UiMsg::BubbleSelectAction)
                                .size(14)
                                .padding(2)
                                .style(move |_t, _s| text_editor::Style {
                                    background: Background::Color(Color::TRANSPARENT),
                                    border: Border {
                                        color: pal.accent,
                                        width: 1.0,
                                        radius: 6.0.into(),
                                    },
                                    icon: pal.text_muted,
                                    placeholder: pal.text_muted,
                                    value: pal.text_primary,
                                    selection: pal.accent_dim,
                                }),
                            row![
                                text("Drag-select & Ctrl+C").size(10).color(pal.text_muted),
                                horizontal_space(),
                                button(text("Done").size(10).color(pal.accent))
                                    .padding([2, 6])
                                    .style(move |_t, s| ghost_btn(pal, s))
                                    .on_press(UiMsg::CloseBubbleTextSelect),
                            ]
                            .align_y(Alignment::Center),
                        ]
                        .spacing(4),
                    );
                } else {
                    let char_cnt = resolved_body.chars().count();
                    let line_cnt = resolved_body.lines().count();
                    let is_long = !bubble_anim.is_expanded && (char_cnt > 560 || line_cnt > 14);
                    if is_long {
                        let truncated = truncate_long_message(&resolved_body, 520, 12);
                        body_col = body_col.push(render_rich_body(pal, truncated));
                        body_col = body_col.push(
                            button(
                                text("Baca selengkapnya")
                                    .size(12)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Semibold,
                                        ..iced::Font::DEFAULT
                                    })
                                    .color(pal.accent),
                            )
                            .padding([2, 0])
                            .style(|_t, _s| button::Style::default())
                            .on_press(UiMsg::ToggleExpandMessage(m.id.clone())),
                        );
                    } else {
                        body_col = body_col.push(render_rich_body(pal, resolved_body));
                    }
                }
            }
        }

        let doc_att_for_bar = (!m.deleted && !m.rich.view_once)
            .then(|| m.media.as_ref().filter(|a| a.kind == MediaKind::Document))
            .flatten();
        if let Some(doc_att) = doc_att_for_bar {
            let doc_name = doc_att
                .file_name
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Document".to_string());
            let divider_col = Color::from_rgba(1.0, 1.0, 1.0, if is_out { 0.14 } else { 0.08 });
            let hover_col = Color::from_rgba(1.0, 1.0, 1.0, if is_out { 0.10 } else { 0.06 });
            let split_bar: Element<'a, UiMsg> = if let Some(lp) = &doc_att.local_path {
                row![
                    button(
                        container(
                            text("View")
                                .size(13)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Semibold,
                                    ..iced::Font::DEFAULT
                                })
                                .color(pal.text_primary),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(36.0)),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            hover_col
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: pal.text_primary,
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::OpenFilePreview(lp.clone(), doc_name.clone())),
                    button(
                        container(
                            text("Open with...")
                                .size(13)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Semibold,
                                    ..iced::Font::DEFAULT
                                })
                                .color(pal.text_primary),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(36.0)),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            hover_col
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: pal.text_primary,
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::OpenMediaFile(lp.clone())),
                    button(
                        container(
                            text("Save as...")
                                .size(13)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Semibold,
                                    ..iced::Font::DEFAULT
                                })
                                .color(pal.text_primary),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(36.0)),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            hover_col
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: pal.text_primary,
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::SaveMediaAs(lp.clone(), doc_name)),
                ]
                .width(Length::Fixed(308.0))
                .into()
            } else {
                row![
                    button(
                        container(
                            row![
                                icons::icon(icons::DOWNLOAD, 14.0, pal.text_primary),
                                text("Download")
                                    .size(13)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Semibold,
                                        ..iced::Font::DEFAULT
                                    })
                                    .color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(36.0)),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            hover_col
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: pal.text_primary,
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::RequestDownloadMedia(m.id.clone())),
                    button(
                        container(
                            text("Re-upload")
                                .size(12)
                                .color(pal.text_muted),
                        )
                        .center_x(Length::Fill)
                        .center_y(Length::Fixed(36.0)),
                    )
                    .width(Length::Fixed(96.0))
                    .padding(0)
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            hover_col
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: pal.text_muted,
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::RequestMediaReupload(m.id.clone())),
                ]
                .width(Length::Fixed(308.0))
                .into()
            };
            column![
                column![body_col, container(footer_el).padding([0, 6])]
                    .spacing(3)
                    .align_x(Alignment::End),
                container(text(""))
                    .width(Length::Fixed(308.0))
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(divider_col)),
                        ..Default::default()
                    }),
                split_bar,
            ]
            .spacing(2)
            .align_x(Alignment::Center)
            .into()
        } else {
            column![body_col, footer_el]
                .spacing(4)
                .align_x(if body_narrower_than_footer {
                    Alignment::Start
                } else {
                    Alignment::End
                })
                .into()
        }
    };

    let radius = if is_cluster_first {
        if is_out {
            Radius {
                top_left: 12.0,
                top_right: 0.0,
                bottom_right: 12.0,
                bottom_left: 12.0,
            }
        } else {
            Radius {
                top_left: 0.0,
                top_right: 12.0,
                bottom_right: 12.0,
                bottom_left: 12.0,
            }
        }
    } else {
        Radius::from(12.0)
    };

    let is_doc_bubble = !m.deleted
        && !m.rich.view_once
        && m.media.as_ref().is_some_and(|a| a.kind == MediaKind::Document);
    let bubble_base = container(bubble_inner)
        .width(Length::Shrink)
        .padding(if is_sticker {
            [2, 2]
        } else if is_doc_bubble {
            [4, 4]
        } else {
            [8, 12]
        })
        .max_width(bubble_max_w.clamp(210.0, 420.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(if is_sticker {
                Color::TRANSPARENT
            } else {
                bubble_bg
            })),
            border: Border {
                radius,
                ..Default::default()
            },
            shadow: if is_sticker {
                Shadow::default()
            } else {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.16),
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 1.5,
                }
            },
            ..Default::default()
        });

    let bubble: Element<'a, UiMsg> = bubble_base.into();

    // Attach GPU curved speech tail on the first bubble in a sender cluster.
    let bubble_with_tail: Element<'a, UiMsg> = if is_cluster_first && !is_sticker {
        if is_out {
            row![bubble, canvas_fx::bubble_tail(true, bubble_bg)]
                .align_y(Alignment::Start)
                .into()
        } else {
            row![canvas_fx::bubble_tail(false, bubble_bg), bubble]
                .align_y(Alignment::Start)
                .into()
        }
    } else if is_out {
        row![bubble, container(text("")).width(Length::Fixed(8.0))].into()
    } else {
        row![container(text("")).width(Length::Fixed(8.0)), bubble].into()
    };

    // In group chats, place a 28px circular sender avatar beside incoming clusters (WhatsApp Web parity).
    let bubble_with_avatar: Element<'a, UiMsg> = if !is_out && is_group {
        let av_slot: Element<'a, UiMsg> = if let Some(av) = sender_avatar {
            button(av)
                .padding(0)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::OpenSenderContactInfo(m.sender.clone()))
                .into()
        } else {
            container(text("")).width(Length::Fixed(28.0)).into()
        };
        row![av_slot, bubble_with_tail]
            .align_y(Alignment::Start)
            .spacing(6)
            .into()
    } else {
        bubble_with_tail
    };

    // Floating WhatsApp Web hover quick-react strip + chevron action menu beside the bubble
    let bubble_line: Element<'a, UiMsg> = if is_hovered && !m.deleted {
        let h_eased = ease_out_cubic(bubble_anim.hover_anim.max(0.15));
        let mut qbar = row![].align_y(Alignment::Center).spacing(1);
        let quick = ["👍", "❤️", "😂", "😮", "😢", "🙏"];
        emoji_sprites::warm_batch(quick);
        for em in quick {
            let em_s = em.to_string();
            qbar = qbar.push(
                button(emoji_sprites::render_emoji(em, 17.0))
                    .padding([4, 4])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ReactToMessage(m.id.clone(), em_s)),
            );
        }
        qbar = qbar
            .push(
                button(icons::icon(icons::REPLY, 14.0, pal.text_muted))
                    .padding(5)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::BeginReply(m.id.clone())),
            );
        if is_group {
            qbar = qbar.push(
                button(icons::icon(icons::COMMENT, 13.0, pal.text_muted))
                    .padding(5)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::BeginComment(m.id.clone())),
            );
        }
        qbar = qbar.push(
            button(icons::icon(icons::CHEVRON_DOWN, 14.0, pal.text_muted))
                .padding(5)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::OpenMessageActions(m.id.clone())),
        );

        let pill_bg = Color {
            a: (0.98 * h_eased).clamp(0.12, 0.98),
            ..pal.bg_popover
        };
        let pill_border = Color {
            a: (pal.border_subtle.a * h_eased).clamp(0.08, 1.0),
            ..pal.border_subtle
        };
        let slide_pad = ((1.0 - h_eased) * 8.0) as u16;
        let pill = container(
            container(qbar).padding([2, 4]).style(move |_| container::Style {
                background: Some(Background::Color(pill_bg)),
                border: Border {
                    color: pill_border,
                    width: 1.0,
                    radius: 16.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.22 * h_eased),
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 8.0,
                },
                ..Default::default()
            }),
        )
        .padding(iced::Padding {
            top: slide_pad as f32,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

        if is_out {
            row![pill, bubble_with_avatar]
                .align_y(Alignment::Center)
                .spacing(6)
                .into()
        } else {
            row![bubble_with_avatar, pill]
                .align_y(Alignment::Center)
                .spacing(6)
                .into()
        }
    } else {
        bubble_with_avatar
    };

    // Optional floating emoji burst above bubble on fresh reaction
    let mut full_unit = column![].spacing(2);
    if let Some((burst_emoji, burst_t)) = bubble_anim.reaction_burst {
        let b = ease_out_cubic(burst_t);
        let lift_pad = ((1.0 - b) * 14.0).max(0.0);
        let burst_alpha = (1.0 - burst_t).clamp(0.0, 1.0);
        let burst_pill = container(emoji_sprites::render_emoji(burst_emoji, 18.0 + b * 4.0))
            .padding([2, 8])
            .style(move |_| container::Style {
                background: Some(Background::Color(Color {
                    a: 0.85 * burst_alpha,
                    ..pal.bg_popover
                })),
                border: Border {
                    color: Color { a: 0.9 * burst_alpha, ..pal.accent },
                    width: 1.2,
                    radius: 12.0.into(),
                },
                ..Default::default()
            });
        full_unit = full_unit
            .align_x(if is_out { Alignment::End } else { Alignment::Start })
            .push(container(burst_pill).padding(iced::Padding {
                top: 0.0,
                right: 14.0,
                bottom: lift_pad,
                left: 14.0,
            }));
    }
    full_unit = full_unit.push(bubble_line);
    if !m.reactions.is_empty() && !m.deleted {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for r in &m.reactions {
            *counts.entry(r.emoji.as_str()).or_insert(0) += 1;
        }
        let burst_pulse = bubble_anim
            .reaction_burst
            .map(|(_, t)| (1.0 - t).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let mut pills = row![].spacing(4);
        for (emoji, count) in counts {
            let mid = m.id.clone();
            let em_owned = emoji.to_string();
            let is_burst_target = bubble_anim
                .reaction_burst
                .is_some_and(|(be, _)| be == emoji);
            let extra_pad = if is_burst_target { (burst_pulse * 3.0).round() as u16 } else { 0 };
            let mut pill_content = row![emoji_sprites::render_emoji(
                emoji,
                14.0 + if is_burst_target { burst_pulse * 2.5 } else { 0.0 }
            )]
                .align_y(Alignment::Center)
                .spacing(4);
            if count > 1 {
                pill_content = pill_content.push(
                    text(count.to_string())
                        .size(11)
                        .color(pal.text_muted),
                );
            }
            pills = pills.push(
                button(pill_content)
                .padding([3 + extra_pad, 7 + extra_pad])
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(pal.bg_popover)),
                    text_color: pal.text_primary,
                    border: Border {
                        color: if is_burst_target && burst_pulse > 0.05 {
                            lerp_color(pal.border_subtle, pal.accent, burst_pulse)
                        } else {
                            pal.border_subtle
                        },
                        width: if is_burst_target && burst_pulse > 0.05 { 1.6 } else { 1.0 },
                        radius: 12.0.into(),
                    },
                    ..Default::default()
                })
                .on_press(UiMsg::ReactToMessage(mid, em_owned)),
            );
        }
        full_unit = full_unit
            .align_x(if is_out { Alignment::End } else { Alignment::Start })
            .push(container(pills).padding([0, 10]));
    }

    // Right-click & hover-to-reveal bind ONLY to the bubble unit itself (Shrink), NOT empty wallpaper space!
    let bubble_interactive: Element<'a, UiMsg> = mouse_area(full_unit)
        .on_enter(UiMsg::HoverMessage(Some(m.id.clone())))
        .on_exit(UiMsg::LeaveMessage(m.id.clone()))
        .on_right_press(UiMsg::OpenMessageActions(m.id.clone()))
        .into();

    // Smooth bubble entrance slide-up (`0.0 -> 1.0`) when a message is sent or arrives.
    let entrance_offset = ((1.0 - ease_out_cubic(bubble_anim.entrance)) * 14.0).max(0.0);
    let bubble_animated: Element<'a, UiMsg> = if entrance_offset > 0.25 {
        container(bubble_interactive)
            .padding(iced::Padding {
                top: entrance_offset,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    } else {
        bubble_interactive
    };

    // Outer alignment container: outgoing flush right, incoming flush left, bubble stays Shrink!
    let aligned: Element<'a, UiMsg> = if multi_select_mode {
        let mid_sel = m.id.clone();
        let check = button(
            container(text(if is_selected { "✓" } else { "" }).size(11).color(pal.on_accent))
                .center_x(Length::Fixed(20.0))
                .center_y(Length::Fixed(20.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(if is_selected {
                        pal.accent
                    } else {
                        Color::TRANSPARENT
                    })),
                    border: Border {
                        color: if is_selected { pal.accent } else { pal.text_muted },
                        width: 1.5,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                }),
        )
        .padding(4)
        .style(move |_t, s| ghost_btn(pal, s))
        .on_press(UiMsg::ToggleSelectMessage(mid_sel));

        row![
            check,
            container(bubble_animated)
                .width(Length::Fill)
                .align_x(if is_out { Alignment::End } else { Alignment::Start }),
        ]
        .align_y(Alignment::Center)
        .spacing(8)
        .width(Length::Fill)
        .into()
    } else {
        container(bubble_animated)
            .width(Length::Fill)
            .align_x(if is_out { Alignment::End } else { Alignment::Start })
            .into()
    };

    let interactive: Element<'a, UiMsg> = aligned;

    if highlight_alpha > 0.01_f32 || is_selected {
        let flash_color = if is_selected {
            pal.highlight_flash
        } else {
            Color {
                a: pal.highlight_flash.a * highlight_alpha.clamp(0.0, 1.0),
                ..pal.highlight_flash
            }
        };
        container(interactive)
            .width(Length::Fill)
            .padding([3, 6])
            .style(move |_| container::Style {
                background: Some(Background::Color(flash_color)),
                border: Border {
                    radius: 8.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    } else {
        interactive
    }
}

/// Compact WhatsApp-style animated in-chat typing / voice-recording bubble:
/// - In 1:1 chats: left-tailed rounded incoming bubble with animated bouncing `• • •` dots only.
/// - In group chats: circular profile picture(s) of typing member(s) on the left + left-tailed
///   rounded incoming bubble with animated bouncing `• • •` dots only (no text inside the bubble).
pub fn render_typing_bubble_row<'a>(
    pal: Palette,
    is_dark: bool,
    is_group: bool,
    is_recording_audio: bool,
    sender_avatars: Vec<Element<'static, UiMsg>>,
    motion_phase: f32,
    entrance: f32,
) -> Element<'a, UiMsg> {
    let t = entrance.clamp(0.05_f32, 1.0_f32);
    let eased = 1.0 - (1.0 - t).powi(3);
    let bubble_bg = Color {
        a: pal.bg_incoming.a * eased,
        ..pal.bg_incoming
    };
    let dot_col = Color {
        a: pal.text_muted.a * eased,
        ..pal.text_muted
    };
    let accent_col = Color {
        a: pal.accent.a * eased,
        ..pal.accent
    };

    let inner: Element<'a, UiMsg> = if is_recording_audio {
        row![
            icons::icon(icons::MIC, 14.0, accent_col),
            canvas_fx::typing_bubble_dots(accent_col, motion_phase),
        ]
        .align_y(Alignment::Center)
        .spacing(5)
        .into()
    } else {
        canvas_fx::typing_bubble_dots(dot_col, motion_phase)
    };

    let bubble = container(inner)
        .padding([9, 13])
        .style(move |_| container::Style {
            background: Some(Background::Color(bubble_bg)),
            border: Border {
                radius: Radius {
                    top_left: 0.0,
                    top_right: 14.0,
                    bottom_right: 14.0,
                    bottom_left: 14.0,
                },
                ..Default::default()
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, if is_dark { 0.22 * eased } else { 0.08 * eased }),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 2.5,
            },
            ..Default::default()
        });

    let with_tail: Element<'a, UiMsg> = row![canvas_fx::bubble_tail(false, bubble_bg), bubble]
        .align_y(Alignment::Start)
        .into();

    let row_el: Element<'a, UiMsg> = if is_group && !sender_avatars.is_empty() {
        let av_strip: Element<'a, UiMsg> = if sender_avatars.len() == 1 {
            sender_avatars.into_iter().next().unwrap()
        } else {
            row(sender_avatars).spacing(2).align_y(Alignment::Center).into()
        };
        row![av_strip, with_tail]
            .align_y(Alignment::Center)
            .spacing(6)
            .into()
    } else {
        with_tail
    };

    let rise_pad = ((1.0 - eased) * 8.0).max(0.0);
    container(row_el)
        .width(Length::Fill)
        .align_x(Alignment::Start)
        .padding(iced::Padding {
            top: 8.0 + rise_pad,
            right: 0.0,
            bottom: 4.0,
            left: 0.0,
        })
        .into()
}

pub fn render_rich_body<'a>(pal: Palette, body: String) -> Element<'a, UiMsg> {
    // Jumbo emoji rendering for 1-3 emoji-only messages (matches web.whatsapp.com).
    if let Some(emoji_count) = formatting::is_jumbo_emoji_only(&body) {
        let sz: f32 = match emoji_count {
            1 => 40.0,
            2 => 34.0,
            _ => 28.0,
        };
        let parts = emoji_sprites::split_jumbo_emojis(&body);
        if !parts.is_empty() {
            emoji_sprites::warm_batch(parts.iter().map(String::as_str));
            let r = row(parts.into_iter().map(|e| emoji_sprites::render_emoji(&e, sz)))
                .align_y(Alignment::Center)
                .spacing(4);
            return r.into();
        }
        return text(body.trim().to_string())
            .size(sz)
            .shaping(text::Shaping::Advanced)
            .into();
    }
    let mut lines_col = column![].spacing(2);
    let mut in_code_fence = false;
    let mut code_buf: Vec<String> = Vec::new();

    for line in body.lines().map(ToString::to_string) {
        if line.trim().starts_with("```") {
            if in_code_fence {
                let block_txt = code_buf.join("\n");
                code_buf.clear();
                in_code_fence = false;
                lines_col = lines_col.push(
                    container(
                        text(block_txt)
                            .size(12)
                            .font(iced::Font::MONOSPACE)
                            .color(pal.text_primary),
                    )
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_quote)),
                        border: Border {
                            radius: 6.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                );
            } else {
                in_code_fence = true;
            }
            continue;
        }
        if in_code_fence {
            code_buf.push(line);
            continue;
        }
        if let Some(quoted) = line.strip_prefix("> ") {
            let bar = container(text(""))
                .width(Length::Fixed(3.0))
                .height(Length::Fixed(18.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.accent)),
                    border: Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            lines_col = lines_col.push(
                container(
                    row![
                        bar,
                        text(quoted.to_string())
                            .size(13)
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .padding([4, 8])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_quote)),
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
            continue;
        }
        let mut numbered_prefix: Option<String> = None;
        let (is_bullet, content_line) = if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            (true, rest.to_string())
        } else if let Some((num_part, rest)) = line.split_once(". ") {
            if !num_part.is_empty() && num_part.len() <= 3 && num_part.chars().all(|c| c.is_ascii_digit()) {
                numbered_prefix = Some(format!("{num_part}."));
                (false, rest.to_string())
            } else {
                (false, line)
            }
        } else {
            (false, line)
        };
        let spans = formatting::parse_wa_spans(&content_line);
        let has_special = spans.iter().any(|s| !matches!(s, RichSpan::Plain(_)));
        let rendered_line: Element<'a, UiMsg> = if !has_special {
            text(content_line)
                .size(14)
                .shaping(text::Shaping::Advanced)
                .color(pal.text_primary)
                .into()
        } else {
            let rich_spans: Vec<iced::widget::text::Span<'a, UiMsg>> = spans
                .into_iter()
                .map(|sp| match sp {
                    RichSpan::Plain(s) => span(s).color(pal.text_primary),
                    RichSpan::Bold(s) => span(s)
                        .font(iced::Font {
                            weight: iced::font::Weight::Bold,
                            ..iced::Font::DEFAULT
                        })
                        .color(pal.text_primary),
                    RichSpan::Italic(s) => span(s)
                        .font(iced::Font {
                            style: iced::font::Style::Italic,
                            ..iced::Font::DEFAULT
                        })
                        .color(pal.text_primary),
                    RichSpan::Strike(s) => span(s).strikethrough(true).color(pal.text_muted),
                    RichSpan::Code(s) => span(s)
                        .font(iced::Font::MONOSPACE)
                        .size(13)
                        .background(pal.bg_quote)
                        .padding([1, 4])
                        .color(pal.text_primary),
                    RichSpan::Link(u) => {
                        let target = u.clone();
                        span(u)
                            .color(pal.tick_read)
                            .underline(true)
                            .link(UiMsg::OpenExternalUrl(target))
                    }
                    RichSpan::Mention(tag) => span(tag)
                        .font(iced::Font {
                            weight: iced::font::Weight::Medium,
                            ..iced::Font::DEFAULT
                        })
                        .color(pal.tick_read),
                })
                .collect();
            rich_text(rich_spans).size(14).into()
        };
        if is_bullet {
            lines_col = lines_col.push(
                row![
                    text("•").size(14).color(pal.accent),
                    rendered_line,
                ]
                .spacing(6),
            );
        } else if let Some(num) = numbered_prefix {
            lines_col = lines_col.push(
                row![
                    text(num).size(13).color(pal.accent),
                    rendered_line,
                ]
                .spacing(6),
            );
        } else {
            lines_col = lines_col.push(rendered_line);
        }
    }
    if !code_buf.is_empty() {
        lines_col = lines_col.push(
            text(code_buf.join("\n"))
                .size(12)
                .font(iced::Font::MONOSPACE)
                .color(pal.text_primary),
        );
    }
    lines_col.into()
}

#[allow(clippy::too_many_arguments)]
fn render_media_attachment<'a>(
    pal: Palette,
    msg_id: &'a MessageId,
    att: &'a MediaAttachment,
    is_ptt: bool,
    wa_waveform: &'a [u8],
    wa_duration_secs: u32,
    doc_page_count: u32,
    is_out: bool,
    audio_state: &AudioBubbleState<'a>,
    video_state: &VideoBubbleState<'a>,
    seed: u64,
    media_handles: &'a HashMap<PathBuf, image::Handle>,
    blurred_media: &'a HashMap<PathBuf, image::Handle>,
    blur_media: bool,
    blur_sigma: f32,
    anim_cache: &'a AnimatedMediaCache,
    anim_ms: u64,
) -> Element<'a, UiMsg> {
    let preview_handle = if blur_media {
        att.preview_path()
            .and_then(|p| blurred_media.get(p).or_else(|| media_handles.get(p)))
            .cloned()
    } else {
        att.local_path
            .as_deref()
            .and_then(|p| anim_cache.current_frame(p, anim_ms))
            .cloned()
            .or_else(|| {
                att.preview_path()
                    .and_then(|p| media_handles.get(p))
                    .cloned()
            })
    };

    match att.kind {
        MediaKind::Image => {
            let file_name = att
                .file_name
                .clone()
                .unwrap_or_else(|| "Photo.jpg".to_string());
            let mut parts = Vec::new();
            if let (Some(w), Some(h)) = (att.width, att.height) {
                parts.push(format!("{w}x{h}"));
            }
            if att.file_size > 0 {
                parts.push(format_file_size(att.file_size));
            }
            let meta_line = parts.join(" · ");
            let full_or_thumb = att.local_path.clone().or_else(|| att.thumb_path.clone());

            if let Some(handle) = preview_handle {
                let (w, h) = fit_preview_box(att.width, att.height, 290.0, 260.0);
                let img_frame = container(
                    image(handle)
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(w))
                        .height(Length::Fixed(h)),
                )
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_card_inner)),
                    border: Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });

                if let Some(display_path) = full_or_thumb {
                    let clickable = button(img_frame)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(UiMsg::OpenLightbox(
                            display_path,
                            file_name.clone(),
                            meta_line,
                            att.local_path.clone(),
                        ));
                    if att.local_path.is_some() {
                        clickable.into()
                    } else {
                        let dl_btn = button(
                            row![
                                icons::icon(icons::DOWNLOAD, 12.0, pal.accent),
                                text("Download HD").size(11).color(pal.accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                        )
                        .padding([3, 7])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::RequestDownloadMedia(msg_id.clone()));
                        column![clickable, dl_btn].spacing(4).into()
                    }
                } else {
                    img_frame.into()
                }
            } else {
                render_file_card(pal, msg_id, att, icons::PHOTO, "Photo", blur_media, blur_sigma)
            }
        }
        MediaKind::Sticker => {
            if let Some(handle) = preview_handle {
                let sticker_img = image(handle)
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fixed(136.0))
                    .height(Length::Fixed(136.0));
                if let Some(sp) = att.local_path.clone().or_else(|| att.thumb_path.clone()) {
                    button(sticker_img)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(UiMsg::OpenStickerPreview(sp))
                        .into()
                } else {
                    sticker_img.into()
                }
            } else {
                button(
                    container(
                        column![
                            icons::icon(icons::STICKER, 28.0, pal.text_muted),
                            text("Load sticker").size(11).color(pal.text_muted),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(6),
                    )
                    .center_x(Length::Fixed(128.0))
                    .center_y(Length::Fixed(128.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.04))),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 16.0.into(),
                        },
                        ..Default::default()
                    }),
                )
                .padding(0)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::RequestDownloadMedia(msg_id.clone()))
                .into()
            }
        }
        MediaKind::Gif => {
            if let Some(handle) = preview_handle {
                let frame = container(
                    image(handle)
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(248.0))
                        .height(Length::Fixed(164.0)),
                )
                .style(move |_| container::Style {
                    border: Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
                let mut col = column![frame, text("GIF").size(11).color(pal.text_muted)].spacing(4);
                if let Some(p) = &att.local_path {
                    let fname = att.file_name.clone().unwrap_or_else(|| "Animation.mp4".to_string());
                    col = col.push(
                        row![
                            button(text("Play").size(11).color(pal.accent))
                                .padding([3, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::OpenMediaFile(p.clone())),
                            button(
                                row![
                                    icons::icon(icons::DOWNLOAD, 12.0, pal.accent),
                                    text("Save").size(11).color(pal.accent),
                                ]
                                .align_y(Alignment::Center)
                                .spacing(4),
                            )
                            .padding([3, 8])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SaveMediaAs(p.clone(), fname)),
                        ]
                        .spacing(6),
                    );
                } else {
                    col = col.push(
                        button(
                            row![
                                icons::icon(icons::DOWNLOAD, 12.0, pal.accent),
                                text("Download GIF").size(11).color(pal.accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                        )
                        .padding([3, 8])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::RequestDownloadMedia(msg_id.clone())),
                    );
                }
                col.into()
            } else {
                render_file_card(pal, msg_id, att, icons::PLAY, "GIF", blur_media, blur_sigma)
            }
        }
        MediaKind::Video => {
            let is_active_vid = video_state.active_msg_id == Some(msg_id.as_str());
            let active_frame = if is_active_vid && !blur_media {
                video_state.frame.cloned().or(preview_handle)
            } else {
                preview_handle
            };
            let frame_bg: Element<'a, UiMsg> = if let Some(handle) = active_frame {
                image(handle)
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fixed(280.0))
                    .height(Length::Fixed(168.0))
                    .into()
            } else {
                container(text(""))
                    .width(Length::Fixed(280.0))
                    .height(Length::Fixed(168.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgb(0.08, 0.09, 0.10))),
                        ..Default::default()
                    })
                    .into()
            };

            if let Some(lp) = &att.local_path {
                let mid_play = msg_id.clone();
                let lp_play = lp.clone();
                let mid_frame = msg_id.clone();
                let lp_frame = lp.clone();
                let mid_lb = msg_id.clone();
                let lp_lb = lp.clone();
                let fname = att.file_name.clone().unwrap_or_else(|| "Video.mp4".to_string());
                let fname_lb = fname.clone();
                let meta_lb = if att.file_size > 0 {
                    format_file_size(att.file_size)
                } else {
                    "MP4 Video".to_string()
                };
                let mid_lb2 = msg_id.clone();
                let lp_lb2 = lp.clone();
                let fname_lb2 = fname.clone();
                let meta_lb2 = meta_lb.clone();
                let lp_save = lp.clone();
                let lp_ext = lp.clone();
                let status_str = if is_active_vid {
                    format!(
                        "{:02}:{:02} / {:02}:{:02}",
                        video_state.position_secs / 60,
                        video_state.position_secs % 60,
                        video_state.duration_secs / 60,
                        video_state.duration_secs % 60
                    )
                } else {
                    if att.file_size > 0 {
                        format!("Video · {}", format_file_size(att.file_size))
                    } else {
                        "MP4 Video".to_string()
                    }
                };
                let pct = if is_active_vid {
                    (video_state.progress * 100.0).round() as u16
                } else {
                    0
                };
                let video_surface: Element<'a, UiMsg> = if is_active_vid && video_state.playing {
                    button(frame_bg)
                        .padding(0)
                        .style(|_t, _s| button::Style::default())
                        .on_press(UiMsg::OpenVideoLightbox(mid_frame, lp_frame, fname_lb, meta_lb))
                        .into()
                } else {
                    let play_circle = container(icons::icon(icons::PLAY, 22.0, Color::WHITE))
                        .center_x(Length::Fixed(48.0))
                        .center_y(Length::Fixed(48.0))
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.58))),
                            border: Border {
                                color: Color::from_rgba(1.0, 1.0, 1.0, 0.25),
                                width: 1.0,
                                radius: 24.0.into(),
                            },
                            ..Default::default()
                        });
                    button(
                        stack![
                            frame_bg,
                            container(play_circle)
                                .center_x(Length::Fixed(280.0))
                                .center_y(Length::Fixed(168.0)),
                        ]
                        .width(Length::Fixed(280.0))
                        .height(Length::Fixed(168.0)),
                    )
                    .padding(0)
                    .style(|_t, _s| button::Style::default())
                    .on_press(UiMsg::OpenVideoLightbox(mid_lb, lp_lb, fname_lb, meta_lb))
                    .into()
                };
                let rounded_frame = container(video_surface)
                    .width(Length::Fixed(280.0))
                    .height(Length::Fixed(168.0))
                    .style(|_| container::Style {
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                let prog_bar: Element<'a, UiMsg> = if is_active_vid {
                    slider(0.0..=1.0, video_state.progress, UiMsg::SeekVideo)
                        .step(0.01_f32)
                        .width(Length::Fixed(280.0))
                        .into()
                } else {
                    container(
                        row![
                            container(text(""))
                                .width(Length::FillPortion(pct.max(1)))
                                .height(Length::Fixed(3.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(if pct > 0 {
                                        pal.accent
                                    } else {
                                        Color::TRANSPARENT
                                    })),
                                    border: Border { radius: 2.0.into(), ..Default::default() },
                                    ..Default::default()
                                }),
                            container(text(""))
                                .width(Length::FillPortion((100u16.saturating_sub(pct)).max(1)))
                                .height(Length::Fixed(3.0)),
                        ]
                        .width(Length::Fill),
                    )
                    .width(Length::Fixed(280.0))
                    .height(Length::Fixed(3.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.border_subtle)),
                        border: Border { radius: 2.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
                };
                let col = column![
                    rounded_frame,
                    prog_bar,
                    row![
                        button(
                            row![
                                icons::icon(
                                    if is_active_vid && video_state.playing {
                                        icons::PAUSE
                                    } else {
                                        icons::PLAY
                                    },
                                    13.0,
                                    pal.on_accent,
                                ),
                                text(if is_active_vid && video_state.playing {
                                    "Pause"
                                } else {
                                    "Play"
                                })
                                .size(11)
                                .color(pal.on_accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                        )
                        .padding([4, 10])
                        .style(move |_t, _s| button::Style {
                            background: Some(Background::Color(pal.accent)),
                            text_color: pal.on_accent,
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                        .on_press(UiMsg::TogglePlayVideo(mid_play, lp_play)),
                        text(status_str).size(11).color(pal.text_muted),
                        horizontal_space(),
                        if is_active_vid {
                            Element::from(
                                row![
                                    button(
                                        text(if video_state.muted {
                                            "Muted".to_string()
                                        } else {
                                            format!("Vol {}%", video_state.volume_pct)
                                        })
                                        .size(10)
                                        .color(pal.text_primary),
                                    )
                                    .padding([3, 6])
                                    .style(move |_t, s| ghost_btn(pal, s))
                                    .on_press(UiMsg::ToggleVideoMute),
                                    button(text("PiP").size(10).color(pal.accent))
                                        .padding([3, 6])
                                        .style(move |_t, s| ghost_btn(pal, s))
                                        .on_press(UiMsg::ToggleVideoPip),
                                ]
                                .spacing(4)
                                .align_y(Alignment::Center),
                            )
                        } else {
                            Element::from(text("").size(1))
                        },
                        button(icons::icon(icons::EXTERNAL_OPEN, 12.0, pal.text_muted))
                            .padding([4, 6])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::OpenMediaFile(lp_ext)),
                        button(text("Full").size(10).color(pal.accent))
                            .padding([4, 7])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::OpenVideoLightbox(mid_lb2, lp_lb2, fname_lb2, meta_lb2)),
                        button(icons::icon(icons::DOWNLOAD, 12.0, pal.accent))
                            .padding([4, 6])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SaveMediaAs(lp_save, fname)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6)
                    .width(Length::Fixed(280.0)),
                ]
                .spacing(6);
                return col.into();
            }
            // Undownloaded WhatsApp Web video bubble: centered Play/Download pill directly on the 16:9 video frame
            let size_lbl = if att.file_size > 0 {
                format_file_size(att.file_size)
            } else {
                "Video".to_string()
            };
            let dl_pill = container(
                row![
                    icons::icon(icons::DOWNLOAD, 16.0, Color::WHITE),
                    text(size_lbl).size(12).color(Color::WHITE),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .padding([8, 16])
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.62))),
                border: Border {
                    color: Color::from_rgba(1.0, 1.0, 1.0, 0.22),
                    width: 1.0,
                    radius: 20.0.into(),
                },
                ..Default::default()
            });
            let video_badge = container(
                row![
                    icons::icon(icons::VIDEO, 11.0, Color::WHITE),
                    text("Video").size(10).color(Color::WHITE),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            )
            .padding([2, 7])
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.56))),
                border: Border { radius: 8.0.into(), ..Default::default() },
                ..Default::default()
            });
            let clickable_video = button(
                stack![
                    frame_bg,
                    container(dl_pill)
                        .center_x(Length::Fixed(280.0))
                        .center_y(Length::Fixed(168.0)),
                    container(column![iced::widget::vertical_space(), video_badge].padding(8))
                        .width(Length::Fixed(280.0))
                        .height(Length::Fixed(168.0)),
                ]
                .width(Length::Fixed(280.0))
                .height(Length::Fixed(168.0)),
            )
            .padding(0)
            .style(|_t, _s| button::Style::default())
            .on_press(UiMsg::RequestDownloadMedia(msg_id.clone()));

            container(clickable_video)
                .width(Length::Fixed(280.0))
                .height(Length::Fixed(168.0))
                .style(|_| container::Style {
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        }
        MediaKind::Audio => {
            // Native Pure-Rust In-App Voice Note Player (`cpal` + real amplitude peaks + scrub + 1x/1.5x/2x)
            let is_active = audio_state.active_msg_id == Some(msg_id.as_str());
            let is_playing = is_active && audio_state.is_playing;
            let progress = if is_active { audio_state.progress } else { 0.0 };

            let play_btn: Element<'a, UiMsg> = if let Some(path) = &att.local_path {
                button(
                    container(icons::icon(
                        if is_playing { icons::STOP_SQUARE } else { icons::PLAY },
                        if is_playing { 13.0 } else { 16.0 },
                        pal.on_accent,
                    ))
                        .center_x(Length::Fixed(34.0))
                        .center_y(Length::Fixed(34.0)),
                )
                .padding(0)
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(pal.accent)),
                    border: Border {
                        radius: 17.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .on_press(UiMsg::TogglePlayVoiceNote(msg_id.clone(), path.clone()))
                .into()
            } else {
                button(
                    container(icons::icon(icons::DOWNLOAD, 16.0, pal.accent))
                        .center_x(Length::Fixed(34.0))
                        .center_y(Length::Fixed(34.0)),
                )
                .padding(0)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::RequestDownloadMedia(msg_id.clone()))
                .into()
            };
            let peaks: Vec<f32> = if let Some(active_p) = is_active.then_some(audio_state.active_peaks).flatten() {
                active_p.to_vec()
            } else if !wa_waveform.is_empty() {
                let step = (wa_waveform.len() as f32 / 32.0).max(1.0);
                (0..32)
                    .map(|i| {
                        let idx = ((i as f32 * step) as usize).min(wa_waveform.len() - 1);
                        (0.14 + (f32::from(wa_waveform[idx]) / 100.0) * 0.86).clamp(0.14, 1.0)
                    })
                    .collect()
            } else {
                (0..32)
                    .map(|i| {
                        let h = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add((i as u64) * 1442695040888963407);
                        0.20 + (((h >> 16) % 100) as f32 / 100.0) * 0.72
                    })
                    .collect()
            };
            let fmt_mmss = |secs: u32| format!("{}:{:02}", secs / 60, secs % 60);
            let time_label = if is_active {
                format!(
                    "{} / {}",
                    fmt_mmss(audio_state.elapsed_secs.round() as u32),
                    fmt_mmss(audio_state.duration_secs.round().max(1.0) as u32)
                )
            } else if wa_duration_secs > 0 {
                fmt_mmss(wa_duration_secs)
            } else if is_ptt {
                "Voice note".to_string()
            } else {
                att.file_name.as_deref().unwrap_or("Audio").to_string()
            };
            let speed_label = match audio_state.speed_x10 {
                15 => "1.5x",
                20 => "2x",
                _ => "1x",
            };
            let seek_cb: Option<Box<dyn Fn(f32) -> UiMsg>> = att.local_path.clone().map(|p| {
                let mid_seek = msg_id.clone();
                Box::new(move |frac: f32| UiMsg::SeekVoiceNote(mid_seek.clone(), p.clone(), frac))
                    as Box<dyn Fn(f32) -> UiMsg>
            });
            let mut audio_row = row![
                play_btn,
                column![
                    canvas_fx::scrubbable_waveform(
                        peaks,
                        pal.text_muted,
                        pal.accent,
                        progress,
                        seek_cb,
                    ),
                    row![
                        if blur_media {
                            canvas_fx::gaussian_blurred_text(&time_label, pal.text_muted, 10.0, blur_sigma, 110.0, 1)
                        } else {
                            text(time_label).size(10).color(pal.text_muted).into()
                        },
                        horizontal_space(),
                        button(text(speed_label).size(10).color(pal.accent))
                            .padding([1, 6])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::CycleAudioSpeed),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fixed(164.0)),
                ]
                .spacing(3),
            ]
            .align_y(Alignment::Center)
            .spacing(10);
            if let Some(path) = &att.local_path {
                let fname = att.file_name.clone().unwrap_or_else(|| "voice_note.ogg".to_string());
                audio_row = audio_row.push(
                    button(text("Aa").size(10).color(pal.accent))
                        .padding([3, 6])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::TranscribeVoiceNote(msg_id.clone(), path.clone())),
                );
                audio_row = audio_row.push(
                    button(icons::icon(icons::DOWNLOAD, 14.0, pal.accent))
                        .padding(5)
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::SaveMediaAs(path.clone(), fname)),
                );
            }
            let mut audio_col = column![audio_row].spacing(6);
            if let Some(tr) = audio_state.transcripts.get(msg_id.as_str()) {
                audio_col = audio_col.push(
                    container(
                        text(tr)
                            .size(12)
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                    )
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_quote)),
                        border: Border {
                            radius: 6.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                );
            }
            container(audio_col)
            .padding([8, 10])
            .style(move |_| inner_card_style(pal))
            .into()
        }
        MediaKind::Document => {
            let ext = att.extension_badge();
            let badge_bg = file_badge_color(&ext);
            let name = att
                .file_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Document");
            let size_part = if att.file_size > 0 {
                format_file_size(att.file_size)
            } else {
                String::new()
            };
            let meta = match (doc_page_count > 0, !size_part.is_empty()) {
                (true, true) => format!(
                    "{doc_page_count} {} · {ext} · {size_part}",
                    if doc_page_count == 1 { "page" } else { "pages" }
                ),
                (true, false) => format!(
                    "{doc_page_count} {} · {ext}",
                    if doc_page_count == 1 { "page" } else { "pages" }
                ),
                (false, true) => format!("{ext} · {size_part}"),
                (false, false) => ext.clone(),
            };
            let mut card_col = column![].spacing(0).width(Length::Fixed(308.0));
            if let Some(handle) = preview_handle {
                // Use `ContentFit::Contain` without `.clip(true)` inside the chat `scrollable`:
                // in `iced 0.13` `wgpu`, `.clip(true)` spawns a nested `with_layer()` that ignores
                // the parent scrollable's bottom scissor rect and lets tall A4 thumbnails bleed
                // over the bottom `Type a message` composer bar.
                let preview_box = container(
                    image(handle)
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(308.0))
                        .height(Length::Fixed(122.0)),
                )
                .center_x(Length::Fixed(308.0))
                .center_y(Length::Fixed(122.0))
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    border: Border {
                        radius: Radius {
                            top_left: 7.0,
                            top_right: 7.0,
                            bottom_right: 0.0,
                            bottom_left: 0.0,
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                });
                card_col = card_col.push(preview_box);
            }

            let badge_lbl = if blur_media { "•••".to_string() } else { ext };
            let badge = container(
                text(badge_lbl)
                    .size(10)
                    .font(iced::Font {
                        weight: iced::font::Weight::Bold,
                        ..iced::Font::DEFAULT
                    })
                    .color(Color::WHITE),
            )
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(40.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(badge_bg)),
                border: Border {
                    radius: Radius {
                        top_left: 6.0,
                        top_right: 12.0,
                        bottom_right: 6.0,
                        bottom_left: 6.0,
                    },
                    ..Default::default()
                },
                ..Default::default()
            });

            let name_el: Element<'a, UiMsg> = if blur_media {
                canvas_fx::gaussian_blurred_line(name, pal.text_primary, 13.0, blur_sigma)
            } else {
                text(name)
                    .size(14)
                    .font(iced::Font {
                        weight: iced::font::Weight::Medium,
                        ..iced::Font::DEFAULT
                    })
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary)
                    .into()
            };
            let meta_el: Element<'a, UiMsg> = if blur_media {
                canvas_fx::gaussian_blurred_line(&meta, pal.text_muted, 11.0, blur_sigma)
            } else {
                text(meta).size(12).color(pal.text_muted).into()
            };

            let info_bg = if is_out {
                Color::from_rgba(0.0, 0.0, 0.0, 0.14)
            } else {
                pal.bg_card_inner
            };
            let info_bar = container(
                row![
                    badge,
                    column![name_el, meta_el].spacing(3).width(Length::Fill),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fixed(308.0))
            .padding([10, 12])
            .style(move |_| container::Style {
                background: Some(Background::Color(info_bg)),
                border: Border {
                    radius: Radius {
                        top_left: 0.0,
                        top_right: 0.0,
                        bottom_right: 6.0,
                        bottom_left: 6.0,
                    },
                    ..Default::default()
                },
                ..Default::default()
            });
            card_col = card_col.push(info_bar);

            if let Some(lp) = att.local_path.clone() {
                button(card_col)
                    .padding(0)
                    .style(|_t, _s| button::Style::default())
                    .on_press(UiMsg::OpenFilePreview(lp, name.to_string()))
                    .into()
            } else {
                button(card_col)
                    .padding(0)
                    .style(|_t, _s| button::Style::default())
                    .on_press(UiMsg::RequestDownloadMedia(msg_id.clone()))
                    .into()
            }
        }
    }
}

fn render_file_card<'a>(
    pal: Palette,
    msg_id: &'a MessageId,
    att: &'a MediaAttachment,
    icon_bytes: &'static [u8],
    fallback_name: &'a str,
    blur_media: bool,
    blur_sigma: f32,
) -> Element<'a, UiMsg> {
    let ext = att.extension_badge();
    let badge_bg = file_badge_color(&ext);
    let name = att
        .file_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name);
    let meta = if att.file_size > 0 {
        format!("{} · {}", format_file_size(att.file_size), ext)
    } else {
        ext.clone()
    };

    let badge_lbl = if blur_media { "•••".to_string() } else { ext };
    let badge = container(
        column![
            icons::icon(icon_bytes, 16.0, Color::WHITE),
            text(badge_lbl).size(10).color(Color::WHITE),
        ]
        .align_x(Alignment::Center)
        .spacing(2),
    )
    .center_x(Length::Fixed(46.0))
    .center_y(Length::Fixed(48.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(badge_bg)),
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    });

    let short_name = truncate_preview(name, 32);
    let name_el: Element<'a, UiMsg> = if blur_media {
        canvas_fx::gaussian_blurred_line(&short_name, pal.text_primary, 13.0, blur_sigma)
    } else {
        text(short_name).size(13).color(pal.text_primary).into()
    };
    let meta_el: Element<'a, UiMsg> = if blur_media {
        canvas_fx::gaussian_blurred_line(&meta, pal.text_muted, 11.0, blur_sigma)
    } else {
        text(meta).size(11).color(pal.text_muted).into()
    };

    let mut card_row = row![
        badge,
        column![name_el, meta_el]
        .spacing(3)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .spacing(10);

    if let Some(path) = &att.local_path {
        let save_name = name.to_string();
        let preview_name = name.to_string();
        card_row = card_row.push(
            button(
                row![
                    icons::icon(icons::DOCUMENT, 13.0, pal.accent),
                    text("Preview").size(11).color(pal.accent),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            )
            .padding([5, 8])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::OpenFilePreview(path.clone(), preview_name)),
        );
        card_row = card_row.push(
            button(icons::icon(icons::EXTERNAL_OPEN, 13.0, pal.text_muted))
            .padding([5, 6])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::OpenMediaFile(path.clone())),
        );
        card_row = card_row.push(
            button(
                row![
                    icons::icon(icons::DOWNLOAD, 13.0, pal.text_primary),
                    text("Save").size(11).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            )
            .padding([5, 8])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::SaveMediaAs(path.clone(), save_name)),
        );
    } else {
        card_row = card_row.push(
            button(
                row![
                    icons::icon(icons::DOWNLOAD, 13.0, pal.accent),
                    text("Download").size(11).color(pal.accent),
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            )
            .padding([5, 9])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::RequestDownloadMedia(msg_id.clone())),
        );
        card_row = card_row.push(
            button(text("Re-upload").size(10).color(pal.text_muted))
                .padding([5, 7])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::RequestMediaReupload(msg_id.clone())),
        );
    }

    container(card_row)
        .width(Length::Fixed(336.0))
        .padding([8, 10])
        .style(move |_| inner_card_style(pal))
        .into()
}

fn fit_preview_box(w: Option<u32>, h: Option<u32>, max_w: f32, max_h: f32) -> (f32, f32) {
    match (w, h) {
        (Some(iw), Some(ih)) if iw > 0 && ih > 0 => {
            let rw = iw as f32;
            let rh = ih as f32;
            let scale = (max_w / rw).min(max_h / rh).min(1.0);
            ((rw * scale).max(120.0), (rh * scale).max(96.0))
        }
        _ => (260.0, 180.0),
    }
}

fn hash_str(s: &str) -> u64 {
    s.bytes().fold(14695981039346656037u64, |acc, b| {
        acc.wrapping_mul(1099511628211).wrapping_add(b as u64)
    })
}

fn truncate_preview(input: &str, max_chars: usize) -> String {
    let flat: String = input
        .chars()
        .map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c })
        .collect();
    let mut out = String::new();
    for (i, ch) in flat.trim().chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn truncate_long_message(s: &str, max_chars: usize, max_lines: usize) -> String {
    let mut out = String::new();
    let mut char_count = 0usize;
    for (line_idx, line) in s.lines().enumerate() {
        if line_idx >= max_lines {
            break;
        }
        if line_idx > 0 {
            out.push('\n');
            char_count += 1;
        }
        for ch in line.chars() {
            if char_count >= max_chars {
                out.push_str("...");
                return out;
            }
            out.push(ch);
            char_count += 1;
        }
    }
    if out.len() < s.len() {
        out.push_str("...");
    }
    out
}

fn inner_card_style(pal: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(pal.bg_card_inner)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 8.0.into(),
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
