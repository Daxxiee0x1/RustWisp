#![allow(dead_code)]
//! Image edits in normalized coordinates, relative to the result of the previous operation.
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
    Rotate90,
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

#[derive(Clone, Debug, Default)]
pub struct EditHistory {
    applied: Vec<ImageEditOp>,
    undone: Vec<ImageEditOp>,
}

impl EditHistory {
    pub fn operations(&self) -> &[ImageEditOp] {
        &self.applied
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn push(&mut self, op: ImageEditOp) {
        self.undone.clear();
        self.applied.push(op);
    }

    pub fn undo(&mut self) -> bool {
        let Some(op) = self.applied.pop() else {
            return false;
        };
        self.undone.push(op);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(op) = self.undone.pop() else {
            return false;
        };
        self.applied.push(op);
        true
    }
}

/// Applies an ordered stack of edit operations onto a fresh RGBA image loaded from `src_path`,
/// burning redaction pixelation, arrows, and crops permanently into the pixel buffer.
pub fn render_edited_rgba(
    src_path: &FsPath,
    ops: &[ImageEditOp],
) -> anyhow::Result<::image::RgbaImage> {
    let input = std::io::BufReader::new(std::fs::File::open(src_path)?);
    let decoded = crate::media_cache::decode_preview(input, 96 * 1024 * 1024)
        .ok_or_else(|| anyhow::anyhow!("Unsupported or oversized image"))?;
    let mut img = decoded.into_rgba8();
    for op in ops {
        match op {
            ImageEditOp::Rotate90 => img = image::imageops::rotate90(&img),
            ImageEditOp::BlurStroke {
                points,
                radius_norm,
            } => {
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
                let lx = (x0.min(*x1).clamp(0., 1.) * w).round() as u32;
                let ty = (y0.min(*y1).clamp(0., 1.) * h).round() as u32;
                let rx = (x0.max(*x1).clamp(0., 1.) * w).round() as u32;
                let by = (y0.max(*y1).clamp(0., 1.) * h).round() as u32;
                anyhow::ensure!(rx > lx && by > ty, "Select a larger crop");
                img = image::imageops::crop_imm(&img, lx, ty, rx - lx, by - ty).to_image();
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
    // Mark whole blocks along each segment, including fast drags with few pointer events.
    let cols = w.div_ceil(block);
    let mut hit = vec![false; (cols * h.div_ceil(block)) as usize];
    let mut prev = points[0];
    for &next in points {
        let (x, y) = (prev.0 * w as f32, prev.1 * h as f32);
        let (dx, dy) = ((next.0 - prev.0) * w as f32, (next.1 - prev.1) * h as f32);
        let steps = (dx.hypot(dy) / (radius * 0.5)).ceil().max(1.) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (cx, cy) = (x + dx * t, y + dy * t);
            let rows =
                (cy - radius) as u32 / block..=(cy + radius).min((h - 1) as f32) as u32 / block;
            for row in rows {
                for col in
                    (cx - radius) as u32 / block..=(cx + radius).min((w - 1) as f32) as u32 / block
                {
                    let bx = (col * block) as f32;
                    let by = (row * block) as f32;
                    let dist_x = cx - cx.clamp(bx, bx + block as f32);
                    let dist_y = cy - cy.clamp(by, by + block as f32);
                    if dist_x * dist_x + dist_y * dist_y <= radius * radius {
                        hit[(row * cols + col) as usize] = true;
                    }
                }
            }
        }
        prev = next;
    }
    for (index, marked) in hit.into_iter().enumerate() {
        if marked {
            let bx = (index as u32 % cols) * block;
            let by = (index as u32 / cols) * block;
            let x_end = (bx + block).min(w);
            let y_end = (by + block).min(h);
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut a_sum = 0u64;
            let mut cnt = 0u64;
            for y in by..y_end {
                for x in bx..x_end {
                    let px = img.get_pixel(x, y);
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
    if len < 1.0 {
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

fn apply_draw_stroke(
    img: &mut ::image::RgbaImage,
    points: &[(f32, f32)],
    color: ::image::Rgba<u8>,
) {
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
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '?' => [
            0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        ',' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropRect {
    pub min: (f32, f32),
    pub max: (f32, f32),
}

impl CropRect {
    pub fn operation(self) -> ImageEditOp {
        let (x0, y0) = self.min;
        let (x1, y1) = self.max;
        ImageEditOp::Crop { x0, y0, x1, y1 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EditorDragState {
    pub dragging: bool,
    pub start: Option<(f32, f32)>,
    pub current: Option<(f32, f32)>,
    pub stroke: Vec<(f32, f32)>,
    pub selection: Option<CropRect>,
}

impl EditorDragState {
    pub fn crop_rect(&self) -> Option<CropRect> {
        if !self.dragging {
            return self.selection;
        }
        let (a, b) = (self.start?, self.current?);
        Some(CropRect {
            min: (a.0.min(b.0), a.1.min(b.1)),
            max: (a.0.max(b.0), a.1.max(b.1)),
        })
    }

    pub fn begin_crop(&mut self, pt: (f32, f32), tolerance: (f32, f32)) {
        self.begin(pt);
        if let Some(CropRect { min, max }) = self.selection {
            for (x, opposite_x) in [(min.0, max.0), (max.0, min.0)] {
                for (y, opposite_y) in [(min.1, max.1), (max.1, min.1)] {
                    if (pt.0 - x).abs() < tolerance.0 && (pt.1 - y).abs() < tolerance.1 {
                        self.start = Some((opposite_x, opposite_y));
                        self.current = Some((x, y));
                        return;
                    }
                }
            }
        }
    }

    pub fn begin(&mut self, pt: (f32, f32)) {
        self.dragging = true;
        self.start = Some(pt);
        self.current = Some(pt);
        self.stroke.clear();
        self.stroke.push(pt);
    }

    pub fn move_to(&mut self, tool: EditTool, pt: (f32, f32)) {
        if !self.dragging {
            return;
        }
        self.current = Some(pt);
        if matches!(tool, EditTool::BlurBrush | EditTool::DrawPen) {
            let push = self
                .stroke
                .last()
                .map(|last| (last.0 - pt.0).hypot(last.1 - pt.1) > 0.001)
                .unwrap_or(true);
            if push {
                self.stroke.push(pt);
            }
        }
    }

    pub fn finish(&mut self, tool: EditTool) -> Option<ImageEditOp> {
        if !self.dragging {
            return None;
        }
        if tool == EditTool::Crop
            && let Some(rect) = self.crop_rect()
            && rect.max.0 - rect.min.0 >= 0.002
            && rect.max.1 - rect.min.1 >= 0.002
        {
            self.selection = Some(rect);
        }
        self.dragging = false;
        let start = self.start.take();
        let end = self.current.take();
        let stroke = std::mem::take(&mut self.stroke);
        match tool {
            EditTool::Crop => None,
            EditTool::HighlightArrow => {
                let (a, b) = (start?, end?);
                ((a.0 - b.0).hypot(a.1 - b.1) > 0.005)
                    .then_some(ImageEditOp::HighlightArrow { start: a, end: b })
            }
            EditTool::BlurBrush => (!stroke.is_empty()).then_some(ImageEditOp::BlurStroke {
                points: stroke,
                radius_norm: 0.045,
            }),
            EditTool::DrawPen => (!stroke.is_empty()).then_some(ImageEditOp::DrawStroke {
                points: stroke,
                color: [33, 192, 99, 255],
            }),
            EditTool::None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn crop_release_does_not_commit() {
        let mut drag = EditorDragState::default();
        drag.begin((0.8, 0.9));
        drag.move_to(EditTool::Crop, (0.1, 0.2));
        assert!(drag.finish(EditTool::Crop).is_none());
        let rect = drag.selection.unwrap();
        assert_eq!(rect.min, (0.1, 0.2));
        assert_eq!(rect.max, (0.8, 0.9));
        drag.begin_crop((0.8, 0.2), (0.02, 0.02));
        drag.move_to(EditTool::Crop, (0.65, 0.3));
        assert!(drag.finish(EditTool::Crop).is_none());
        let resized = drag.selection.unwrap();
        assert_eq!(resized.min, (0.1, 0.3));
        assert_eq!(resized.max, (0.65, 0.9));
    }

    #[test]
    fn history_replays_at_original_resolution_and_branches_after_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.png");
        let original = RgbaImage::from_fn(1600, 80, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        original.save(&path).unwrap();
        let mut history = EditHistory::default();
        history.push(ImageEditOp::Crop {
            x0: 1.,
            y0: 0.75,
            x1: 0.5,
            y1: 0.25,
        });
        let cropped = render_edited_rgba(&path, history.operations()).unwrap();
        assert_eq!(cropped.dimensions(), (800, 40));
        assert_eq!(cropped.get_pixel(0, 0), original.get_pixel(800, 20));
        history.push(ImageEditOp::Rotate90);
        assert_eq!(
            render_edited_rgba(&path, history.operations())
                .unwrap()
                .dimensions(),
            (40, 800)
        );
        assert!(history.undo());
        assert_eq!(
            render_edited_rgba(&path, history.operations()).unwrap(),
            cropped
        );
        assert!(history.undo());
        assert!(!history.undo());
        assert_eq!(
            render_edited_rgba(&path, history.operations()).unwrap(),
            original
        );
        assert!(history.redo());
        assert_eq!(
            render_edited_rgba(&path, history.operations()).unwrap(),
            cropped
        );
        history.push(ImageEditOp::CircleMask);
        assert!(!history.redo());
    }

    #[test]
    fn pen_and_arrow_are_separate_reversible_pixel_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.png");
        let blank = RgbaImage::from_pixel(200, 100, Rgba([255; 4]));
        blank.save(&path).unwrap();
        let mut history = EditHistory::default();
        let mut drag = EditorDragState::default();
        drag.begin((0.1, 0.2));
        drag.move_to(EditTool::DrawPen, (0.9, 0.2));
        history.push(drag.finish(EditTool::DrawPen).unwrap());
        let pen = render_edited_rgba(&path, history.operations()).unwrap();
        assert_eq!(pen[(100, 20)], Rgba([33, 192, 99, 255]));
        drag.begin((0.5, 0.3));
        drag.move_to(EditTool::HighlightArrow, (0.5, 0.9));
        history.push(drag.finish(EditTool::HighlightArrow).unwrap());
        let both = render_edited_rgba(&path, history.operations()).unwrap();
        assert_eq!(both[(100, 20)], pen[(100, 20)]);
        assert_eq!(both[(100, 80)], Rgba([255, 59, 48, 255]));
        assert!(history.undo());
        assert_eq!(
            render_edited_rgba(&path, history.operations()).unwrap(),
            pen
        );
        assert!(history.redo());
        assert_eq!(
            render_edited_rgba(&path, history.operations()).unwrap(),
            both
        );
        assert_eq!(image::open(&path).unwrap().into_rgba8(), blank);
    }

    #[test]
    fn fast_redaction_covers_pixels_between_events() {
        let mut img = RgbaImage::from_fn(320, 80, |x, _| Rgba([255 * (x % 2) as u8, 0, 0, 255]));
        apply_pixelate_stroke(&mut img, &[(0.05, 0.5), (0.95, 0.5)], 0.045);
        assert_eq!(img.get_pixel(160, 40)[0], 127);
        assert_eq!(img.get_pixel(160, 0)[0], 0);
    }
}
