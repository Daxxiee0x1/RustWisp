//! Shared GPUI `RenderImage` conversion utilities.
//!
//! GPUI's GPU image pipeline expects premultiplied/straight BGRA pixel frames wrapped in
//! `SmallVec<[image::Frame; 1]>`. Every raster producer (video decoder, animated WebP/GIF,
//! Apple emoji sprite slicer, PDF renderer, image editor, QR code generator, avatar cache)
//! routes through this module so Red/Blue channels are never inverted.

pub use gpui::RenderImage;
use smallvec::SmallVec;
use std::path::Path;
use std::sync::Arc;

pub(crate) fn blur(source: &RenderImage, sigma: f32) -> Option<Arc<RenderImage>> {
    let _timer = crate::profile::Timer::new("blur");
    let size = source.size(0);
    // Convolution is channel-independent. Keep GPUI's BGRA order throughout.
    let pixels = crate::media_cache::blur_pixels(
        size.width.0 as u32,
        size.height.0 as u32,
        source.as_bytes(0)?,
        sigma,
    )?;
    let frames = SmallVec::from_elem(image::Frame::new(pixels), 1);
    Some(Arc::new(RenderImage::new(frames)))
}

/// Converts a straight RGBA8 buffer (`width * height * 4`) into a GPUI `Arc<RenderImage>` (BGRA8).
pub fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Arc<RenderImage>> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.len() < expected {
        return None;
    }
    rgba.truncate(expected);
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buf = ::image::RgbaImage::from_raw(width, height, rgba)?;
    let frames = SmallVec::from_elem(::image::Frame::new(buf), 1);
    Some(Arc::new(RenderImage::new(frames)))
}

pub(crate) fn render_preview(img: image::DynamicImage, max_edge: Option<u32>) -> Option<Arc<RenderImage>> {
    let resized = match max_edge {
        Some(limit) if limit == crate::media_cache::EDITOR_MAX_EDGE
            && img.width().max(img.height()) > limit =>
        {
            img.resize(limit, limit, image::imageops::FilterType::Lanczos3)
        }
        Some(limit) if img.width() > limit || img.height() > limit => img.thumbnail(limit, limit),
        _ => img,
    };
    let rgba = resized.into_rgba8();
    let (w, h) = rgba.dimensions();
    from_rgba(w, h, rgba.into_raw())
}

/// Decodes a disk image file into a GPUI `Arc<RenderImage>` with optional max dimension cap.
pub fn from_path(path: &Path, max_edge: Option<u32>) -> Option<Arc<RenderImage>> {
    let file = std::fs::File::open(path).ok()?;
    let img = crate::media_cache::decode_preview(std::io::BufReader::new(file), 128 * 1024 * 1024)?;
    render_preview(img, max_edge)
}

/// Produces an anti-aliased circular avatar `Arc<RenderImage>` from encoded avatar bytes.
pub fn circular_avatar_from_bytes(bytes: &[u8], target_size: u32) -> Option<Arc<RenderImage>> {
    let (w, h, rgba) = crate::media_cache::circular_avatar_rgba(bytes, target_size)?;
    from_rgba(w, h, rgba)
}

/// Renders a crisp high-contrast WhatsApp pairing QR code directly into a GPUI `Arc<RenderImage>`.
pub fn render_qr_code(payload: &str, target_px: u32) -> Option<Arc<RenderImage>> {
    let code = qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let modules = code.width() as u32;
    let quiet = 4u32;
    let total_modules = modules + quiet * 2;
    let scale = (target_px / total_modules).max(4);
    let size = total_modules * scale;
    let mut rgba = vec![255u8; (size * size * 4) as usize];

    for my in 0..modules {
        for mx in 0..modules {
            if code[(mx as usize, my as usize)] == qrcode::Color::Dark {
                let x0 = (mx + quiet) * scale;
                let y0 = (my + quiet) * scale;
                for dy in 0..scale {
                    let row = ((y0 + dy) * size) as usize;
                    for dx in 0..scale {
                        let idx = (row + (x0 + dx) as usize) * 4;
                        rgba[idx] = 17;
                        rgba[idx + 1] = 27;
                        rgba[idx + 2] = 33;
                        rgba[idx + 3] = 255;
                    }
                }
            }
        }
    }
    from_rgba(size, size, rgba)
}
