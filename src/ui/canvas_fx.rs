//! Native GPUI 0.2.2 GPU Canvas FX & Micro-Interaction Animations for WhatsApp Web Parity:
//! - Tiled WhatsApp doodle wallpaper (`doodle_wallpaper`)
//! - Authentic curved SVG-style speech bubble tails (`bubble_tail`)
//! - Segmented circular Status story rings (`status_ring_arcs`)
//! - Interactive scrubbable voice-note RMS waveform (`scrubbable_waveform`)
//! - Animated live mic level bars & pulsing recording dot (`live_mic_bars`, `pulsing_rec_dot`)
//! - Animated 3-dot bouncing typing indicator (`typing_dots`, `typing_bubble_dots`)
//! - Concentric expanding VoIP call pulse rings (`call_pulse_rings`)
//! - Animated skeleton shimmer placeholders (`skeleton_shimmer`)
//! - Frosted multi-layer Privacy Blur veil (`privacy_blur_veil`)
//! - WhatsApp Web `cubic-bezier(0.2, 0, 0, 1)` panel/drawer/modal/highlight transitions.

use crate::types::BlurStrength;
use crate::ui::theme::Palette;
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, ContentMask, ElementId, Hsla, IntoElement,
    PathBuilder, Pixels, Rgba, SharedString, Styled, TextRun, Window, canvas, div, fill, point,
    prelude::*, px, rgb, size,
};
use std::f32::consts::PI;
use std::time::Duration;

/// Adjusts the alpha channel of a GPUI `Rgba` color without losing RGB precision.
#[inline]
pub fn with_alpha(mut color: Rgba, alpha: f32) -> Rgba {
    color.a = alpha.clamp(0.0, 1.0);
    color
}

/// Smooth WhatsApp Web deceleration curve (~`cubic-bezier(0.2, 0, 0, 1)`).
#[inline]
pub fn ease_wa(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Smooth 0 -> 1 -> 0 sine pulse for looping indicators.
#[inline]
pub fn ease_pulse(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (t * PI).sin()
}

/// Smooth fade-in wrapper for panels, banners, and sub-views (`160ms` ease-out).
pub fn fade_in_panel(
    id: impl Into<ElementId>,
    child: AnyElement,
    duration_ms: u64,
    reduced_motion: bool,
) -> AnyElement {
    if reduced_motion {
        return child;
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(child)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_wa),
            |el, delta| el.opacity(0.15 + 0.85 * delta),
        )
        .into_any_element()
}

/// WhatsApp Web right-drawer slide + opacity reveal (`180ms` ease-out).
pub fn slide_in_right_drawer(
    id: impl Into<ElementId>,
    child: AnyElement,
    target_width: f32,
    reduced_motion: bool,
) -> AnyElement {
    if reduced_motion {
        return div()
            .w(px(target_width))
            .h_full()
            .child(child)
            .into_any_element();
    }
    div()
        .h_full()
        .overflow_hidden()
        .child(child)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(180)).with_easing(ease_wa),
            move |el, delta| {
                let w = target_width * (0.72 + 0.28 * delta);
                el.w(px(w)).opacity(0.2 + 0.8 * delta)
            },
        )
        .into_any_element()
}

/// Crisp pop-in animation for floating context menus, pickers, and modals (`140ms`).
pub fn pop_in_overlay(
    id: impl Into<ElementId>,
    child: AnyElement,
    reduced_motion: bool,
) -> AnyElement {
    if reduced_motion {
        return child;
    }
    div()
        .child(child)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(140)).with_easing(ease_wa),
            |el, delta| el.opacity(0.1 + 0.9 * delta).mt(px((1.0 - delta) * 6.0)),
        )
        .into_any_element()
}

/// Message jump highlight pulse (`900ms`) when clicking a quoted reply or search match.
pub fn highlight_flash_wrap(
    id: impl Into<ElementId>,
    child: AnyElement,
    accent: Rgba,
    reduced_motion: bool,
) -> AnyElement {
    if reduced_motion {
        return div()
            .rounded(px(10.0))
            .bg(with_alpha(accent, 0.16))
            .child(child)
            .into_any_element();
    }
    div()
        .rounded(px(10.0))
        .child(child)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(900)).with_easing(ease_pulse),
            move |el, delta| el.bg(with_alpha(accent, 0.24 * delta)),
        )
        .into_any_element()
}

/// Subtle tiled WhatsApp Web doodle wallpaper rendered directly on GPU via `gpui::canvas`.
pub fn doodle_wallpaper(pal: Palette) -> AnyElement {
    let stroke_color = if pal.is_dark {
        with_alpha(pal.text_primary, 0.045)
    } else {
        with_alpha(gpui::rgb(0x473D30), 0.075)
    };
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            let x0 = f32::from(bounds.origin.x);
            let y0 = f32::from(bounds.origin.y);
            let step = 88.0_f32;
            let cols = (w / step).ceil() as i32 + 1;
            let rows = (h / step).ceil() as i32 + 1;
            let mut pb = PathBuilder::stroke(px(1.15));
            for r in 0..rows {
                for c in 0..cols {
                    let ox = x0 + (c as f32) * step + if r % 2 == 1 { step * 0.5 } else { 0.0 };
                    let oy = y0 + (r as f32) * step;
                    match (r + c * 3) % 4 {
                        0 => {
                            // Mini speech bubble
                            pb.move_to(point(px(ox + 10.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 28.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 28.0), px(oy + 24.0)));
                            pb.line_to(point(px(ox + 16.0), px(oy + 24.0)));
                            pb.line_to(point(px(ox + 10.0), px(oy + 29.0)));
                            pb.close();
                        }
                        1 => {
                            // Diamond / star sparkle
                            pb.move_to(point(px(ox + 18.0), px(oy + 8.0)));
                            pb.line_to(point(px(ox + 24.0), px(oy + 18.0)));
                            pb.line_to(point(px(ox + 18.0), px(oy + 28.0)));
                            pb.line_to(point(px(ox + 12.0), px(oy + 18.0)));
                            pb.close();
                        }
                        2 => {
                            // Crescent / smile curve
                            pb.move_to(point(px(ox + 10.0), px(oy + 18.0)));
                            pb.curve_to(
                                point(px(ox + 28.0), px(oy + 18.0)),
                                point(px(ox + 19.0), px(oy + 30.0)),
                            );
                            pb.move_to(point(px(ox + 14.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 16.0), px(oy + 12.0)));
                            pb.move_to(point(px(ox + 22.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 24.0), px(oy + 12.0)));
                        }
                        _ => {
                            // Camera / note frame
                            pb.move_to(point(px(ox + 10.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 26.0), px(oy + 12.0)));
                            pb.line_to(point(px(ox + 26.0), px(oy + 24.0)));
                            pb.line_to(point(px(ox + 10.0), px(oy + 24.0)));
                            pb.close();
                            pb.move_to(point(px(ox + 15.0), px(oy + 18.0)));
                            pb.line_to(point(px(ox + 21.0), px(oy + 18.0)));
                        }
                    }
                }
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, stroke_color);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

/// Authentic curved WhatsApp Web speech-bubble tail (`8x13 px`) attached to top corner of first bubble in a group.
pub fn bubble_tail(outgoing: bool, color: Rgba) -> AnyElement {
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _cx| {
            let x = f32::from(bounds.origin.x);
            let y = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let mut pb = PathBuilder::fill();
            if outgoing {
                pb.move_to(point(px(x), px(y)));
                pb.line_to(point(px(x + w), px(y)));
                pb.curve_to(
                    point(px(x + w * 0.15), px(y + h)),
                    point(px(x + w * 0.72), px(y + h * 0.35)),
                );
                pb.line_to(point(px(x), px(y + h)));
                pb.close();
            } else {
                pb.move_to(point(px(x + w), px(y)));
                pb.line_to(point(px(x), px(y)));
                pb.curve_to(
                    point(px(x + w * 0.85), px(y + h)),
                    point(px(x + w * 0.28), px(y + h * 0.35)),
                );
                pb.line_to(point(px(x + w), px(y + h)));
                pb.close();
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(8.0))
    .h(px(13.0))
    .flex_shrink_0()
    .into_any_element()
}

/// Segmented circular WhatsApp Status ring arcs around an avatar (`total_segments` stories, `seen_segments` viewed).
pub fn status_ring_arcs(
    total_segments: usize,
    seen_segments: usize,
    size_px: f32,
    pal: Palette,
) -> AnyElement {
    let total = total_segments.max(1).min(24);
    let seen = if seen_segments >= total_segments {
        total
    } else {
        seen_segments.saturating_mul(total) / total_segments.max(1)
    };
    let unseen_color = pal.accent;
    let seen_color = with_alpha(pal.text_muted, 0.55);

    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _cx| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let radius =
                (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5) - 2.0;
            if radius <= 2.0 {
                return;
            }
            let gap = if total == 1 { 0.0 } else { (2. * PI / total as f32 * 0.24).min(0.12) };
            let seg_arc = (2.0 * PI / total as f32) - gap;
            let start_base = -PI * 0.5;

            for idx in 0..total {
                let a0 = start_base + (idx as f32) * (seg_arc + gap) + gap * 0.5;
                let a1 = a0 + seg_arc;
                let steps = 96usize.div_ceil(total).max(6);
                let mut pb = PathBuilder::stroke(px(2.4));
                for s in 0..=steps {
                    let t = s as f32 / steps as f32;
                    let ang = a0 + (a1 - a0) * t;
                    let pt = point(px(cx + radius * ang.cos()), px(cy + radius * ang.sin()));
                    if s == 0 {
                        pb.move_to(pt);
                    } else {
                        pb.line_to(pt);
                    }
                }
                let col = if idx < seen { seen_color } else { unseen_color };
                if let Ok(path) = pb.build() {
                    window.paint_path(path, col);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .w(px(size_px))
    .h(px(size_px))
    .into_any_element()
}

/// Interactive scrubbable voice-note RMS amplitude waveform with played/unplayed accent split.
pub fn scrubbable_waveform<F>(
    id_prefix: String,
    peaks: &[f32],
    progress: f32,
    is_playing: bool,
    pal: Palette,
    on_scrub: F,
) -> AnyElement
where
    F: Fn(f32, &mut Window, &mut gpui::App) + 'static + Clone,
{
    let default_peaks: [f32; 28] = [
        0.24, 0.42, 0.68, 0.50, 0.85, 0.62, 0.35, 0.78, 0.94, 0.54, 0.40, 0.72, 0.88, 0.46, 0.30,
        0.66, 0.92, 0.74, 0.48, 0.38, 0.60, 0.84, 0.52, 0.44, 0.70, 0.36, 0.28, 0.22,
    ];
    let bars: Vec<f32> = if peaks.is_empty() {
        default_peaks.to_vec()
    } else {
        peaks.iter().copied().take(32).collect()
    };
    let total = bars.len().max(1);
    let clamped = progress.clamp(0.0, 1.0);
    let active_col = if is_playing {
        pal.accent
    } else {
        pal.tick_read
    };
    let idle_col = with_alpha(pal.text_muted, 0.48);

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .h(px(26.0))
        .flex_1();

    for (idx, amp) in bars.into_iter().enumerate() {
        let ratio = (idx as f32 + 0.5) / total as f32;
        let bar_h = (amp.clamp(0.14, 1.0) * 22.0).max(3.5);
        let played = ratio <= clamped;
        let cb = on_scrub.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!("{id_prefix}_bar_{idx}")))
                .w(px(3.0))
                .h(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    cb(ratio, window, cx);
                })
                .child(
                    div()
                        .w(px(3.0))
                        .h(px(bar_h))
                        .rounded(px(2.0))
                        .bg(if played { active_col } else { idle_col }),
                ),
        );
    }
    row.into_any_element()
}

/// Animated pulsing red recording dot for active voice recording.
pub fn pulsing_rec_dot(id: impl Into<ElementId>, pal: Palette, reduced_motion: bool) -> AnyElement {
    let base = div().w(px(10.0)).h(px(10.0)).rounded_full().bg(pal.danger);
    if reduced_motion {
        return base.into_any_element();
    }
    base.with_animation(
        id,
        Animation::new(Duration::from_millis(950))
            .repeat()
            .with_easing(ease_pulse),
        |el, delta| el.opacity(0.28 + 0.72 * delta),
    )
    .into_any_element()
}

/// Live microphone amplitude bars shown while recording a voice note.
pub fn live_mic_bars(
    id_prefix: &'static str,
    level: f32,
    pal: Palette,
    reduced_motion: bool,
) -> AnyElement {
    let lvl = level.clamp(0.15, 1.0);
    let mut row = div().flex().items_center().gap(px(2.5)).h(px(22.0));
    for idx in 0..10usize {
        let phase = idx as f32 * 0.35;
        let bar = div().w(px(3.0)).rounded(px(2.0)).bg(pal.danger);
        if reduced_motion {
            let h = 4.0 + (lvl * 14.0 * ((idx % 3 + 1) as f32 / 3.0));
            row = row.child(bar.h(px(h)));
        } else {
            row = row.child(
                bar.with_animation(
                    SharedString::from(format!("{id_prefix}_{idx}")),
                    Animation::new(Duration::from_millis(620 + (idx as u64 * 45)))
                        .repeat()
                        .with_easing(ease_pulse),
                    move |el, delta| {
                        let wave = ((delta * PI + phase).sin().abs()).max(0.2);
                        el.h(px(4.0 + lvl * 16.0 * wave))
                    },
                ),
            );
        }
    }
    row.into_any_element()
}

// Keep frame invalidation on a tiny child view, not on the whole timeline.
struct Dots(Palette);

impl Render for Dots {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        dot_canvas(self.0, false)
    }
}

pub fn typing_dots(pal: Palette, reduced_motion: bool, cx: &mut gpui::App) -> AnyElement {
    if reduced_motion { return dot_canvas(pal, true); }
    gpui::AnyView::from(cx.new(|_| Dots(pal)))
        .cached(gpui::StyleRefinement::default().w(px(21.)).h(px(14.)).flex_shrink_0())
        .into_any_element()
}

fn dot_canvas(pal: Palette, reduced_motion: bool) -> AnyElement {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        if !bounds.intersects(&window.content_mask().bounds) { return; }
        let moving = !reduced_motion && window.is_window_active();
        let t = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32() / 1.05;
        for i in 0..3 {
            let bounce = if moving { ease_pulse((t + 1. - i as f32 * 0.28).fract()) } else { 0.6 };
            let origin = bounds.origin + point(px(8. * i as f32), px(6. - bounce * 4.));
            window.paint_quad(fill(Bounds::new(origin, size(px(5.), px(5.))),
                with_alpha(pal.accent, 0.45 + 0.55 * bounce)).corner_radii(px(2.5)));
        }
        if moving { window.request_animation_frame(); }
    }).w(px(21.)).h(px(14.)).flex_shrink_0().into_any_element()
}

/// Incoming WhatsApp-style speech bubble containing animated 3-dot typing bounce.
pub fn typing_bubble_dots(pal: Palette, reduced_motion: bool, cx: &mut gpui::App) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .px(px(18.0))
        .py(px(6.0))
        .child(bubble_tail(false, pal.bg_incoming))
        .child(
            div()
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .rounded_tl(px(2.0))
                .bg(pal.bg_incoming)
                .child(typing_dots(pal, reduced_motion, cx)),
        )
        .into_any_element()
}

/// Concentric expanding pulse rings for incoming & ringing VoIP calls.
pub fn call_pulse_rings(id_prefix: &'static str, pal: Palette, reduced_motion: bool) -> AnyElement {
    if reduced_motion {
        return div()
            .w(px(96.0))
            .h(px(96.0))
            .rounded_full()
            .border_2()
            .border_color(with_alpha(pal.accent, 0.55))
            .into_any_element();
    }
    div()
        .relative()
        .w(px(116.0))
        .h(px(116.0))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .rounded_full()
                .border_2()
                .border_color(pal.accent)
                .with_animation(
                    SharedString::from(format!("{id_prefix}_r1")),
                    Animation::new(Duration::from_millis(1600))
                        .repeat()
                        .with_easing(ease_wa),
                    |el, delta| {
                        let sz = 62.0 + 52.0 * delta;
                        el.w(px(sz)).h(px(sz)).opacity((1.0 - delta) * 0.72)
                    },
                ),
        )
        .child(
            div()
                .absolute()
                .rounded_full()
                .border_2()
                .border_color(pal.accent)
                .with_animation(
                    SharedString::from(format!("{id_prefix}_r2")),
                    Animation::new(Duration::from_millis(1600)).repeat(),
                    |el, delta| {
                        let d = (delta + 0.5) % 1.0;
                        let sz = 62.0 + 52.0 * d;
                        el.w(px(sz)).h(px(sz)).opacity((1.0 - d) * 0.55)
                    },
                ),
        )
        .into_any_element()
}

/// Animated loading skeleton shimmer bar.
pub fn skeleton_shimmer(
    id: impl Into<ElementId>,
    width: f32,
    height: f32,
    pal: Palette,
    reduced_motion: bool,
) -> AnyElement {
    let bar = div()
        .w(px(width))
        .h(px(height))
        .rounded(px(6.0))
        .bg(pal.bg_hover);
    if reduced_motion {
        return bar.opacity(0.45).into_any_element();
    }
    bar.with_animation(
        id,
        Animation::new(Duration::from_millis(1300))
            .repeat()
            .with_easing(ease_pulse),
        |el, delta| el.opacity(0.28 + 0.44 * delta),
    )
    .into_any_element()
}

/// Smooth clipped translucent frosted-glass Privacy Blur surface (zero diagonal stripes, zero overflow).
/// Used for composer input masking and drawer privacy covers; lifts on hover when `unblur_on_hover` is enabled.
pub fn privacy_blur_veil_ex(
    strength: BlurStrength,
    pal: Palette,
    unblur_on_hover: bool,
) -> AnyElement {
    let alpha = match strength {
        BlurStrength::Soft => 0.82,
        BlurStrength::Heavy => 0.92,
        BlurStrength::Solid => 0.98,
    };
    let veil_bg = with_alpha(pal.bg_chrome, alpha);
    let cloud_a = with_alpha(pal.text_muted, if pal.is_dark { 0.10 } else { 0.12 });
    let cloud_b = with_alpha(pal.text_muted, if pal.is_dark { 0.06 } else { 0.08 });
    let painted = canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(fill(bounds, veil_bg));
                let x0 = f32::from(bounds.origin.x);
                let y0 = f32::from(bounds.origin.y);
                let band_h = (h * 0.36).clamp(6.0, 14.0);
                let band_y = y0 + (h - band_h) * 0.5;
                let pad_x = 10.0_f32.min(w * 0.1);
                let bw = (w - pad_x * 2.0).max(16.0);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(x0 + pad_x), px(band_y - 2.0)),
                        size(px(bw), px(band_h + 4.0)),
                    ),
                    cloud_b,
                ));
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(x0 + pad_x + 4.0), px(band_y)),
                        size(px((bw - 8.0).max(8.0)), px(band_h)),
                    ),
                    cloud_a,
                ));
            });
        },
    )
    .size_full();

    let mut wrap = div()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(8.0))
        .overflow_hidden()
        .child(painted);
    if unblur_on_hover {
        wrap = wrap.hover(|s| s.opacity(0.0));
    }
    wrap.into_any_element()
}

// ---- True 2D Optical Gaussian Text & Emoji Blur (1:1 GPUI port of GitHub RustWisp GaussianTextBlur) ----

#[derive(Clone)]
struct BlurredEmojiBlob {
    x: f32,
    color: Rgba,
}

#[derive(Clone)]
struct BlurredLine {
    sanitized_text: String,
    emojis: Vec<BlurredEmojiBlob>,
}

fn is_color_emoji_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x00A9
            | 0x00AE
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x2194..=0x21AA
            | 0x231A..=0x231B
            | 0x2328
            | 0x23CF
            | 0x23E9..=0x23FA
            | 0x24C2
            | 0x25AA..=0x25FE
            | 0x2600..=0x27BF
            | 0x2B05..=0x2B55
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0x1F000..=0x1FAFF
    )
}

fn is_emoji_modifier_or_joiner(c: char) -> bool {
    let cp = c as u32;
    cp == 0x200D
        || cp == 0x20E3
        || cp == 0xFE0E
        || cp == 0xFE0F
        || (0x1F3FB..=0x1F3FF).contains(&cp)
        || (0xE0020..=0xE007F).contains(&cp)
}

fn emoji_blur_tint(c: char, fallback: Rgba) -> Rgba {
    let cp = c as u32;
    match cp {
        0x2705 | 0x2714 | 0x1F49A | 0x1F7E2 | 0x1F340..=0x1F34F => rgb(0x3DC76B),
        0x26A0 | 0x1F4A1 | 0x1F510..=0x1F513 | 0x1F600..=0x1F64F | 0x2B50 | 0x1F7E1 => {
            rgb(0xF2C747)
        }
        0x2139 | 0x1F535 | 0x1F499 | 0x1F4A7 | 0x1F30A => rgb(0x409EF5),
        0x2764 | 0x1F525 | 0x1F534 | 0x274C | 0x1F6A8 => rgb(0xEB575C),
        0x2699 | 0x1F916 | 0x1F527 | 0x1F4BB => rgb(0xC2CCD6),
        _ => fallback,
    }
}

fn char_advance_px(c: char, font_size: f32) -> f32 {
    if is_emoji_modifier_or_joiner(c) {
        return 0.0;
    }
    if is_color_emoji_char(c) {
        return font_size * 1.18;
    }
    let cp = c as u32;
    if (0x1100..=0x11FF).contains(&cp)
        || (0x2E80..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
    {
        return font_size * 1.02;
    }
    match c {
        ' ' => font_size * 0.30,
        'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => font_size * 0.32,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/' => font_size * 0.40,
        'm' | 'w' | 'M' | 'W' | '@' | '%' | '#' => font_size * 0.78,
        c if c.is_ascii_uppercase() => font_size * 0.64,
        '•' => font_size * 0.42,
        _ => font_size * 0.54,
    }
}

fn measure_str_px(s: &str, font_size: f32) -> f32 {
    s.chars().map(|c| char_advance_px(c, font_size)).sum()
}

fn build_blurred_line(raw: &str, font_size: f32, fallback_color: Rgba) -> BlurredLine {
    let mut sanitized = String::with_capacity(raw.len());
    let mut emojis = Vec::new();
    let mut cursor_x = 0.0f32;
    for c in raw.chars() {
        if is_emoji_modifier_or_joiner(c) {
            continue;
        }
        if is_color_emoji_char(c) {
            emojis.push(BlurredEmojiBlob {
                x: cursor_x + font_size * 0.55,
                color: emoji_blur_tint(c, fallback_color),
            });
            sanitized.push_str("  ");
            cursor_x += font_size * 1.18;
        } else if c != '\r' && c != '\n' {
            sanitized.push(c);
            cursor_x += char_advance_px(c, font_size);
        }
    }
    BlurredLine {
        sanitized_text: sanitized,
        emojis,
    }
}

fn wrap_lines_for_blur(
    raw: &str,
    max_width: f32,
    font_size: f32,
    max_lines: usize,
    fallback_color: Rgba,
) -> (Vec<BlurredLine>, f32) {
    let limit = if max_lines == 0 { 80 } else { max_lines };
    let usable_w = (max_width - 10.0).max(48.0);
    let mut out: Vec<BlurredLine> = Vec::new();
    let mut max_measured_w = 0.0f32;

    for raw_para in raw.split('\n') {
        if out.len() >= limit {
            break;
        }
        let cleaned = raw_para.trim_end();
        if cleaned.trim().is_empty() {
            out.push(BlurredLine {
                sanitized_text: String::new(),
                emojis: Vec::new(),
            });
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0.0f32;
        let space_w = char_advance_px(' ', font_size);
        for word in cleaned.split_whitespace() {
            let word_w = measure_str_px(word, font_size);
            let need_space = !cur.is_empty();
            let next_w = cur_w + if need_space { space_w } else { 0.0 } + word_w;
            if need_space && next_w > usable_w {
                max_measured_w = max_measured_w.max(cur_w);
                out.push(build_blurred_line(&cur, font_size, fallback_color));
                cur.clear();
                cur_w = 0.0;
                if out.len() >= limit {
                    return (out, max_measured_w);
                }
            }
            if !cur.is_empty() {
                cur.push(' ');
                cur_w += space_w;
            }
            if word_w > usable_w {
                for ch in word.chars() {
                    let cw = char_advance_px(ch, font_size);
                    if cur_w + cw > usable_w && !cur.is_empty() {
                        max_measured_w = max_measured_w.max(cur_w);
                        out.push(build_blurred_line(&cur, font_size, fallback_color));
                        cur.clear();
                        cur_w = 0.0;
                        if out.len() >= limit {
                            return (out, max_measured_w);
                        }
                    }
                    cur.push(ch);
                    cur_w += cw;
                }
            } else {
                cur.push_str(word);
                cur_w += word_w;
            }
        }
        if !cur.is_empty() {
            max_measured_w = max_measured_w.max(cur_w);
            out.push(build_blurred_line(&cur, font_size, fallback_color));
        }
    }
    if out.is_empty() && !raw.trim().is_empty() {
        let w = measure_str_px(raw, font_size).min(usable_w);
        max_measured_w = w;
        out.push(build_blurred_line(raw, font_size, fallback_color));
    }
    (out, max_measured_w)
}

fn paint_circle_fill(window: &mut Window, cx: f32, cy: f32, radius: f32, color: Rgba) {
    if radius <= 0.5 {
        return;
    }
    let steps = 14usize;
    let mut pb = PathBuilder::fill();
    for s in 0..steps {
        let ang = (s as f32 / steps as f32) * std::f32::consts::TAU;
        let pt = point(px(cx + radius * ang.cos()), px(cy + radius * ang.sin()));
        if s == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_gaussian_lines(
    lines: &[BlurredLine],
    color: Rgba,
    font_size: f32,
    line_h: f32,
    sigma: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 1.0 || h <= 1.0 || lines.is_empty() {
        return;
    }
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let s = sigma.clamp(3.0, 14.0);
    // 3-ring concentric optical Gaussian kernel (matches CSS `filter: blur(8px)` like Privacy Extension for WhatsApp Web)
    let rings: [(f32, usize, f32); 3] = [
        (s * 0.28, 6, 0.145),
        (s * 0.62, 8, 0.095),
        (s * 1.00, 8, 0.055),
    ];
    let font = window.text_style().font();

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let clip = window.content_mask().bounds;
        for (li, line) in lines.iter().enumerate() {
            let base_y = y0 + 1.0 + (li as f32) * line_h;
            if base_y > f32::from(clip.bottom()) {
                break;
            }
            if base_y + line_h < f32::from(clip.top()) {
                continue;
            }
            let base_x = x0 + 2.0;
            // Radial Gaussian clouds for color emojis (never stamped sharply)
            for blob in &line.emojis {
                let ecx = base_x + blob.x;
                let ecy = base_y + line_h * 0.5;
                for (rf, a) in [(1.05_f32, 0.08_f32), (0.70, 0.14), (0.42, 0.20)] {
                    paint_circle_fill(
                        window,
                        ecx,
                        ecy,
                        (font_size * 0.55 + s * 0.35) * rf,
                        with_alpha(blob.color, a),
                    );
                }
            }
            if line.sanitized_text.trim().is_empty() {
                continue;
            }
            let line_w = measure_str_px(&line.sanitized_text, font_size).min((w - 4.0).max(12.0));
            // Subtle Gaussian ambient bed behind glyphs so strokes fuse into a true optical blur
            window.paint_quad(fill(
                Bounds::new(
                    point(px(base_x), px(base_y + font_size * 0.15)),
                    size(px(line_w), px((font_size * 0.85).max(9.0))),
                ),
                with_alpha(color, 0.085),
            ));
            let text_shared: SharedString = line.sanitized_text.clone().into();
            for &(radius, count, alpha) in &rings {
                let tap_hsla: Hsla = with_alpha(color, alpha.clamp(0.03, 0.18)).into();
                let run = TextRun {
                    len: text_shared.len(),
                    font: font.clone(),
                    color: tap_hsla,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    text_shared.clone(),
                    px(font_size),
                    &[run],
                    None,
                );
                for k in 0..count {
                    let angle = (k as f32 / count as f32) * std::f32::consts::TAU + (radius * 0.37);
                    let dx = (angle.cos() * radius).round();
                    let dy = (angle.sin() * radius * 0.70).round();
                    let _ = shaped.paint(
                        point(px(base_x + dx), px(base_y + dy)),
                        px(line_h),
                        window,
                        cx,
                    );
                }
            }
        }
    });
}

pub(super) fn paint_blurred_layout(
    layout: &gpui::TextLayout,
    color: Rgba,
    sigma: f32,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(first) = layout.line_layout_for_index(0) else { return };
    let font_size = f32::from(first.font_size());
    let lines: Vec<_> = layout
        .wrapped_text()
        .split('\n')
        .map(|line| build_blurred_line(line, font_size, color))
        .collect();
    paint_gaussian_lines(
        &lines,
        color,
        font_size,
        f32::from(layout.line_height()),
        sigma,
        layout.bounds(),
        window,
        cx,
    );
}

pub fn gaussian_blurred_text(
    content: &str,
    color: Rgba,
    font_size: f32,
    sigma: f32,
    max_width: f32,
    max_lines: usize,
) -> AnyElement {
    let (lines, measured_w) = wrap_lines_for_blur(content, max_width, font_size, max_lines, color);
    let line_h = (font_size * 1.38).max(16.0);
    let est_w = (measured_w + sigma * 1.4 + 14.0).clamp(48.0, max_width);
    let est_h = (lines.len().max(1) as f32 * line_h + 4.0).max(line_h + 2.0);
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, cx| {
            paint_gaussian_lines(&lines, color, font_size, line_h, sigma, bounds, window, cx);
        },
    )
    .w(px(est_w))
    .max_w_full()
    .h(px(est_h))
    .overflow_hidden()
    .into_any_element()
}

/// Single-line fill-width true optical Gaussian-blurred text (for chat list names/previews, headers, quotes).
pub fn gaussian_blurred_line(content: &str, color: Rgba, font_size: f32, sigma: f32) -> AnyElement {
    let preview: String = content.replace('\n', " ").chars().take(64).collect();
    let line_h = (font_size * 1.38).max(16.0);
    let line = build_blurred_line(&preview, font_size, color);
    let lines = vec![line];
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, cx| {
            paint_gaussian_lines(&lines, color, font_size, line_h, sigma, bounds, window, cx);
        },
    )
    .flex_1()
    .min_w_0()
    .h(px(line_h))
    .overflow_hidden()
    .into_any_element()
}

/// Soft radial Gaussian-blurred fallback circle for contacts without a profile photo (zero stripes, zero eye icon).
pub fn blurred_initial_avatar(bg: Rgba, fg: Rgba, size_px: f32) -> AnyElement {
    canvas(
        |bounds, _window, _cx| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _cx| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.49;
            paint_circle_fill(window, cx, cy, r, bg);
            for (frac, a) in [(0.74_f32, 0.14_f32), (0.50, 0.18), (0.28, 0.22)] {
                paint_circle_fill(window, cx, cy, r * frac, with_alpha(fg, a));
            }
        },
    )
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink_0()
    .rounded_full()
    .overflow_hidden()
    .into_any_element()
}
