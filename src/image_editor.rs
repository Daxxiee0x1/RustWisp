//! Pure-Rust pre-send screenshot editor:
//! - Crop rectangle (normalized drag selection)
//! - Permanent Blur / Pixelate Redaction Brush (burns mosaic blocks directly into RGBA pixels)
//! - Highlight Arrow (anti-aliased thick red/amber vector arrow burned into RGBA pixels)
//! - Undo & Reset stack with interactive `iced::widget::canvas::Program` overlay.

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Event, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};
use std::path::Path as FsPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTool {
    None,
    Crop,
    BlurBrush,
    HighlightArrow,
    DrawPen,
}

#[derive(Debug, Clone)]
pub enum ImageEditOp {
    Crop {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    BlurStroke {
        points: Vec<(f32, f32)>,
        radius_norm: f32,
    },
    HighlightArrow {
        start: (f32, f32),
        end: (f32, f32),
    },
    DrawStroke {
        points: Vec<(f32, f32)>,
        color: [u8; 4],
    },
    /// Smart corner-seeded flood-fill background cutout for Sticker Maker transparency.
    StickerCutout {
        tolerance: u8,
    },
    /// Clean anti-aliased circular transparent mask for round avatar/sticker creation.
    CircleMask,
    /// Burns crisp bold text with a dark rounded pill directly onto the image/sticker.
    TextLabel {
        text: String,
        x_norm: f32,
        y_norm: f32,
        color: [u8; 4],
    },
}

/// Applies an ordered stack of edit operations onto a fresh RGBA image loaded from `src_path`,
/// burning redaction pixelation, arrows, and crops permanently into the pixel buffer.
pub fn render_edited_rgba(src_path: &FsPath, ops: &[ImageEditOp]) -> anyhow::Result<::image::RgbaImage> {
    let bytes = std::fs::read(src_path)?;
    let mut img = ::image::load_from_memory(&bytes)?.to_rgba8();
    for op in ops {
        match op {
            ImageEditOp::BlurStroke { points, radius_norm } => {
                apply_pixelate_stroke(&mut img, points, *radius_norm);
            }
            ImageEditOp::HighlightArrow { start, end } => {
                apply_highlight_arrow(&mut img, *start, *end);
            }
            ImageEditOp::DrawStroke { points, color } => {
                apply_draw_stroke(&mut img, points, ::image::Rgba(*color));
            }
            ImageEditOp::StickerCutout { tolerance } => {
                apply_sticker_cutout(&mut img, *tolerance);
            }
            ImageEditOp::CircleMask => {
                apply_circle_mask(&mut img);
            }
            ImageEditOp::TextLabel {
                text,
                x_norm,
                y_norm,
                color,
            } => {
                apply_text_label(&mut img, text, *x_norm, *y_norm, ::image::Rgba(*color));
            }
            ImageEditOp::Crop { x0, y0, x1, y1 } => {
                let (w, h) = (img.width() as f32, img.height() as f32);
                let lx = (x0.min(*x1).clamp(0.0, 0.98) * w).round() as u32;
                let ty = (y0.min(*y1).clamp(0.0, 0.98) * h).round() as u32;
                let rx = (x0.max(*x1).clamp(0.02, 1.0) * w).round() as u32;
                let by = (y0.max(*y1).clamp(0.02, 1.0) * h).round() as u32;
                let cw = rx.saturating_sub(lx).max(16).min(img.width().saturating_sub(lx));
                let ch = by.saturating_sub(ty).max(16).min(img.height().saturating_sub(ty));
                if cw >= 16 && ch >= 16 {
                    img = ::image::imageops::crop_imm(&img, lx, ty, cw, ch).to_image();
                }
            }
        }
    }
    Ok(img)
}

fn apply_pixelate_stroke(img: &mut ::image::RgbaImage, points: &[(f32, f32)], radius_norm: f32) {
    let (w, h) = (img.width(), img.height());
    if w < 8 || h < 8 || points.is_empty() {
        return;
    }
    let min_dim = w.min(h) as f32;
    let radius = (min_dim * radius_norm).clamp(8.0, 96.0);
    let block = ((min_dim * 0.022).round() as u32).clamp(8, 24);
    let src = img.clone();

    let mut bx = 0u32;
    while bx < w {
        let mut by = 0u32;
        while by < h {
            let cx = bx as f32 + block as f32 * 0.5;
            let cy = by as f32 + block as f32 * 0.5;
            let hit = points.iter().any(|&(px, py)| {
                let dx = cx - px * w as f32;
                let dy = cy - py * h as f32;
                dx * dx + dy * dy <= radius * radius
            });
            if hit {
                let x_end = (bx + block).min(w);
                let y_end = (by + block).min(h);
                let mut r_sum = 0u64;
                let mut g_sum = 0u64;
                let mut b_sum = 0u64;
                let mut a_sum = 0u64;
                let mut cnt = 0u64;
                for y in by..y_end {
                    for x in bx..x_end {
                        let px = src.get_pixel(x, y);
                        r_sum += u64::from(px[0]);
                        g_sum += u64::from(px[1]);
                        b_sum += u64::from(px[2]);
                        a_sum += u64::from(px[3]);
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let avg = ::image::Rgba([
                        (r_sum / cnt) as u8,
                        (g_sum / cnt) as u8,
                        (b_sum / cnt) as u8,
                        (a_sum / cnt) as u8,
                    ]);
                    for y in by..y_end {
                        for x in bx..x_end {
                            img.put_pixel(x, y, avg);
                        }
                    }
                }
            }
            by += block;
        }
        bx += block;
    }
}

fn apply_highlight_arrow(img: &mut ::image::RgbaImage, start: (f32, f32), end: (f32, f32)) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x0 = start.0 * w;
    let y0 = start.1 * h;
    let x1 = end.0 * w;
    let y1 = end.1 * h;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 6.0 {
        return;
    }
    let thickness = (w.min(h) * 0.012).clamp(3.0, 14.0);
    let color = ::image::Rgba([0xFF, 0x3B, 0x30, 0xFF]); // crisp annotation red
    draw_thick_segment(img, x0, y0, x1, y1, thickness, color);

    // Arrowhead wings
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (thickness * 4.5).min(len * 0.45);
    let px = -uy;
    let py = ux;
    let left_x = x1 - ux * head_len + px * head_len * 0.55;
    let left_y = y1 - uy * head_len + py * head_len * 0.55;
    let right_x = x1 - ux * head_len - px * head_len * 0.55;
    let right_y = y1 - uy * head_len - py * head_len * 0.55;
    draw_thick_segment(img, x1, y1, left_x, left_y, thickness, color);
    draw_thick_segment(img, x1, y1, right_x, right_y, thickness, color);
}

fn apply_draw_stroke(img: &mut ::image::RgbaImage, points: &[(f32, f32)], color: ::image::Rgba<u8>) {
    if points.is_empty() {
        return;
    }
    let (w, h) = (img.width() as f32, img.height() as f32);
    let thickness = (w.min(h) * 0.01_f32).clamp(3.0, 12.0);
    if points.len() == 1 {
        let p = points[0];
        draw_thick_segment(img, p.0 * w, p.1 * h, p.0 * w, p.1 * h, thickness, color);
        return;
    }
    for seg in points.windows(2) {
        draw_thick_segment(
            img,
            seg[0].0 * w,
            seg[0].1 * h,
            seg[1].0 * w,
            seg[1].1 * h,
            thickness,
            color,
        );
    }
}

/// Removes uniform/near-uniform background connected to image borders via BFS flood-fill,
/// with a 1px soft alpha edge feather so stickers blend smoothly onto any WhatsApp wallpaper.
fn apply_sticker_cutout(img: &mut ::image::RgbaImage, tolerance: u8) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 4 || h < 4 {
        return;
    }
    let corners = [
        *img.get_pixel(0, 0),
        *img.get_pixel((w - 1) as u32, 0),
        *img.get_pixel(0, (h - 1) as u32),
        *img.get_pixel((w - 1) as u32, (h - 1) as u32),
    ];
    let tol = i32::from(tolerance.max(12));
    let matches_bg = |px: ::image::Rgba<u8>| -> bool {
        corners.iter().any(|c| {
            (i32::from(px[0]) - i32::from(c[0])).abs() <= tol
                && (i32::from(px[1]) - i32::from(c[1])).abs() <= tol
                && (i32::from(px[2]) - i32::from(c[2])).abs() <= tol
        })
    };
    let mut visited = vec![false; w * h];
    let mut queue = std::collections::VecDeque::new();
    for x in 0..w {
        for &y in &[0, h - 1] {
            let idx = y * w + x;
            if !visited[idx] && matches_bg(*img.get_pixel(x as u32, y as u32)) {
                visited[idx] = true;
                queue.push_back((x, y));
            }
        }
    }
    for y in 1..h.saturating_sub(1) {
        for &x in &[0, w - 1] {
            let idx = y * w + x;
            if !visited[idx] && matches_bg(*img.get_pixel(x as u32, y as u32)) {
                visited[idx] = true;
                queue.push_back((x, y));
            }
        }
    }
    while let Some((cx, cy)) = queue.pop_front() {
        let p = img.get_pixel_mut(cx as u32, cy as u32);
        p[3] = 0;
        let neighbors = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in neighbors {
            if nx < w && ny < h {
                let idx = ny * w + nx;
                if !visited[idx] {
                    visited[idx] = true;
                    let npx = *img.get_pixel(nx as u32, ny as u32);
                    if matches_bg(npx) {
                        queue.push_back((nx, ny));
                    } else {
                        // Soft 1px feather at foreground edge.
                        let p_edge = img.get_pixel_mut(nx as u32, ny as u32);
                        p_edge[3] = ((u16::from(p_edge[3]) * 3) / 4) as u8;
                    }
                }
            }
        }
    }
}

fn apply_circle_mask(img: &mut ::image::RgbaImage) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let cx = w * 0.5;
    let cy = h * 0.5;
    let r = (w.min(h) * 0.49).max(2.0);
    for y in 0..img.height() {
        for x in 0..img.width() {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r + 1.0 {
                img.get_pixel_mut(x, y)[3] = 0;
            } else if dist > r - 1.0 {
                let alpha_scale = ((r + 1.0 - dist) * 0.5).clamp(0.0, 1.0);
                let p = img.get_pixel_mut(x, y);
                p[3] = (p[3] as f32 * alpha_scale) as u8;
            }
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        _ => [0; 7],
    }
}

fn apply_text_label(
    img: &mut ::image::RgbaImage,
    label: &str,
    x_norm: f32,
    y_norm: f32,
    color: ::image::Rgba<u8>,
) {
    let clean = label.trim();
    if clean.is_empty() || img.width() < 16 || img.height() < 16 {
        return;
    }
    let (w, h) = (img.width() as i32, img.height() as i32);
    let chars: Vec<char> = clean.chars().take(28).collect();
    let scale = ((w.min(h) / 140).clamp(2, 10)) as i32;
    let glyph_w = 6 * scale;
    let text_w = chars.len() as i32 * glyph_w;
    let text_h = 7 * scale;
    let pad_x = scale * 3;
    let pad_y = scale * 2;
    let cx = (x_norm.clamp(0.08, 0.92) * w as f32) as i32;
    let cy = (y_norm.clamp(0.08, 0.92) * h as f32) as i32;
    let x0 = (cx - text_w / 2).clamp(pad_x, (w - text_w - pad_x).max(pad_x));
    let y0 = (cy - text_h / 2).clamp(pad_y, (h - text_h - pad_y).max(pad_y));

    // Translucent dark pill backing for legibility over bright or busy photos/stickers.
    for py in (y0 - pad_y).max(0)..(y0 + text_h + pad_y).min(h) {
        for px in (x0 - pad_x).max(0)..(x0 + text_w + pad_x).min(w) {
            let p = img.get_pixel_mut(px as u32, py as u32);
            p[0] = ((u16::from(p[0]) * 35) / 100) as u8;
            p[1] = ((u16::from(p[1]) * 35) / 100) as u8;
            p[2] = ((u16::from(p[2]) * 35) / 100) as u8;
            p[3] = p[3].max(210);
        }
    }
    for (idx, ch) in chars.iter().enumerate() {
        let rows = glyph_5x7(*ch);
        let gx = x0 + idx as i32 * glyph_w;
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = gx + rx * scale + sx;
                            let py = y0 + ry as i32 * scale + sy;
                            if px >= 0 && px < w && py >= 0 && py < h {
                                img.put_pixel(px as u32, py as u32, color);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn draw_thick_segment(
    img: &mut ::image::RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    color: ::image::Rgba<u8>,
) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let steps = ((x1 - x0).hypot(y1 - y0).ceil() as i32).max(1);
    let r_i = radius.ceil() as i32;
    let r2 = radius * radius;
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let cx = x0 + (x1 - x0) * t;
        let cy = y0 + (y1 - y0) * t;
        let min_x = (cx as i32 - r_i).max(0);
        let max_x = (cx as i32 + r_i).min(w - 1);
        let min_y = (cy as i32 - r_i).max(0);
        let max_y = (cy as i32 + r_i).min(h - 1);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                if dx * dx + dy * dy <= r2 {
                    img.put_pixel(x as u32, y as u32, color);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct EditorDragState {
    dragging: bool,
    start: Option<(f32, f32)>,
    current: Option<(f32, f32)>,
    stroke: Vec<(f32, f32)>,
}

/// Interactive overlay canvas sitting directly on top of the Media Composer image preview.
pub struct ImageEditorOverlay<Message> {
    pub tool: EditTool,
    pub accent: Color,
    pub on_commit: Box<dyn Fn(ImageEditOp) -> Message>,
}

impl<Message> canvas::Program<Message> for ImageEditorOverlay<Message> {
    type State = EditorDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        if self.tool == EditTool::None {
            state.dragging = false;
            return (canvas::event::Status::Ignored, None);
        }
        let norm = |p: Point| -> (f32, f32) {
            (
                ((p.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0),
                ((p.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0),
            )
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    let pt = norm(Point::new(bounds.x + pos.x, bounds.y + pos.y));
                    state.dragging = true;
                    state.start = Some(pt);
                    state.current = Some(pt);
                    state.stroke.clear();
                    state.stroke.push(pt);
                    return (canvas::event::Status::Captured, None);
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging => {
                if let Some(pos) = cursor.position() {
                    let pt = norm(pos);
                    state.current = Some(pt);
                    if matches!(self.tool, EditTool::BlurBrush | EditTool::DrawPen) {
                        let push = state
                            .stroke
                            .last()
                            .map(|last| (last.0 - pt.0).hypot(last.1 - pt.1) > 0.01_f32)
                            .unwrap_or(true);
                        if push {
                            state.stroke.push(pt);
                        }
                    }
                    return (canvas::event::Status::Captured, None);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                let start = state.start.take();
                let end = state.current.take();
                let stroke = std::mem::take(&mut state.stroke);
                let op = match self.tool {
                    EditTool::Crop => {
                        if let (Some(a), Some(b)) = (start, end) {
                            if (a.0 - b.0).abs() > 0.05 && (a.1 - b.1).abs() > 0.05 {
                                Some(ImageEditOp::Crop {
                                    x0: a.0,
                                    y0: a.1,
                                    x1: b.0,
                                    y1: b.1,
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    EditTool::HighlightArrow => {
                        if let (Some(a), Some(b)) = (start, end) {
                            if (a.0 - b.0).hypot(a.1 - b.1) > 0.03 {
                                Some(ImageEditOp::HighlightArrow { start: a, end: b })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    EditTool::BlurBrush => {
                        if !stroke.is_empty() {
                            Some(ImageEditOp::BlurStroke {
                                points: stroke,
                                radius_norm: 0.045,
                            })
                        } else {
                            None
                        }
                    }
                    EditTool::DrawPen => {
                        if !stroke.is_empty() {
                            Some(ImageEditOp::DrawStroke {
                                points: stroke,
                                color: [33, 192, 99, 255],
                            })
                        } else {
                            None
                        }
                    }
                    EditTool::None => None,
                };
                if let Some(op) = op {
                    return (canvas::event::Status::Captured, Some((self.on_commit)(op)));
                }
                return (canvas::event::Status::Captured, None);
            }
            _ => {}
        }
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        if !state.dragging {
            return vec![frame.into_geometry()];
        }
        let to_px = |pt: (f32, f32)| Point::new(pt.0 * bounds.width, pt.1 * bounds.height);
        match self.tool {
            EditTool::Crop => {
                if let (Some(a), Some(b)) = (state.start, state.current) {
                    let pa = to_px(a);
                    let pb = to_px(b);
                    let x = pa.x.min(pb.x);
                    let y = pa.y.min(pb.y);
                    let w = (pa.x - pb.x).abs();
                    let h = (pa.y - pb.y).abs();
                    frame.fill_rectangle(
                        Point::new(x, y),
                        Size::new(w, h),
                        Color::from_rgba(0.129, 0.753, 0.388, 0.16),
                    );
                    frame.stroke(
                        &Path::rectangle(Point::new(x, y), Size::new(w, h)),
                        Stroke::default().with_color(self.accent).with_width(2.0),
                    );
                }
            }
            EditTool::HighlightArrow => {
                if let (Some(a), Some(b)) = (state.start, state.current) {
                    let pa = to_px(a);
                    let pb = to_px(b);
                    let line = Path::line(pa, pb);
                    frame.stroke(
                        &line,
                        Stroke::default()
                            .with_color(Color::from_rgb(1.0, 0.23, 0.19))
                            .with_width(3.5),
                    );
                }
            }
            EditTool::BlurBrush => {
                let r = bounds.width.min(bounds.height) * 0.045;
                for &pt in &state.stroke {
                    frame.fill(
                        &Path::circle(to_px(pt), r),
                        Color::from_rgba(1.0, 1.0, 1.0, 0.32),
                    );
                }
            }
            EditTool::DrawPen => {
                for seg in state.stroke.windows(2) {
                    let line = Path::line(to_px(seg[0]), to_px(seg[1]));
                    frame.stroke(
                        &line,
                        Stroke::default()
                            .with_color(Color::from_rgb(0.129, 0.753, 0.388))
                            .with_width(3.5),
                    );
                }
            }
            EditTool::None => {}
        }
        vec![frame.into_geometry()]
    }
}

pub fn image_editor_canvas<'a, Message: 'a>(
    tool: EditTool,
    accent: Color,
    on_commit: impl Fn(ImageEditOp) -> Message + 'static,
) -> Element<'a, Message> {
    Canvas::new(ImageEditorOverlay {
        tool,
        accent,
        on_commit: Box::new(on_commit),
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
