#![allow(dead_code)]
use crate::types::{
    MediaAttachment, MediaKind, infer_mime_and_ext, is_image_extension, is_video_extension,
};
use anyhow::Context;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const INLINE_PREVIEW_MAX_EDGE: u32 = 360;
const COMPOSER_PREVIEW_MAX_EDGE: u32 = 1920;
pub const EDITOR_MAX_EDGE: u32 = 4096;
const WHATSAPP_THUMB_MAX_EDGE: u32 = 120;
const WHATSAPP_STANDARD_PHOTO_MAX_EDGE: u32 = 1600;
const WHATSAPP_HD_PHOTO_MAX_EDGE: u32 = 4096;

pub struct PreparedOutgoingMedia {
    pub attachment: MediaAttachment,
    pub wa_jpeg_thumb: Option<Vec<u8>>,
    pub preview_bytes: Option<Vec<u8>>,
}

/// A clipboard file belongs to the pending edit/upload until a sent message uses it.
#[derive(Debug, Clone)]
pub struct UploadPath(Arc<UploadFile>);

#[derive(Debug)]
struct UploadFile {
    path: PathBuf,
    temporary: AtomicBool,
}

impl Drop for UploadFile {
    fn drop(&mut self) {
        if *self.temporary.get_mut() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl From<PathBuf> for UploadPath {
    fn from(path: PathBuf) -> Self {
        Self(Arc::new(UploadFile {
            path,
            temporary: AtomicBool::new(false),
        }))
    }
}

impl std::ops::Deref for UploadPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0.path
    }
}

impl UploadPath {
    pub fn same_file(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn generated(path: PathBuf) -> Self {
        Self(Arc::new(UploadFile {
            path,
            temporary: AtomicBool::new(true),
        }))
    }

    pub fn retain(&self) {
        self.0.temporary.store(false, Ordering::Relaxed);
    }

    pub fn clipboard_bytes(directory: &Path, bytes: &[u8]) -> anyhow::Result<Self> {
        let pixels = decode_preview(Cursor::new(bytes), 96 * 1024 * 1024)
            .context("Invalid or oversized clipboard image")?
            .into_rgba8();
        Self::clipboard_png(
            directory,
            pixels.width() as usize,
            pixels.height() as usize,
            &pixels,
        )
    }

    pub fn clipboard_png(
        directory: &Path,
        width: usize,
        height: usize,
        pixels: &[u8],
    ) -> anyhow::Result<Self> {
        Self::temporary_png(directory, "clipboard", width, height, pixels)
    }

    pub fn edited_png(directory: &Path, image: &image::RgbaImage) -> anyhow::Result<Self> {
        Self::temporary_png(
            directory, "edit", image.width() as usize, image.height() as usize, image,
        )
    }

    fn temporary_png(
        directory: &Path,
        prefix: &str,
        width: usize,
        height: usize,
        pixels: &[u8],
    ) -> anyhow::Result<Self> {
        let len = width.checked_mul(height).and_then(|n| n.checked_mul(4));
        anyhow::ensure!(
            !pixels.is_empty() && len == Some(pixels.len()),
            "Invalid image dimensions"
        );
        let (width, height) = (u32::try_from(width)?, u32::try_from(height)?);
        std::fs::create_dir_all(directory)?;
        let path = directory.join(format!("{}.png", unique_stem(prefix)));
        let file = std::fs::File::create_new(&path)?;
        let source = Self::generated(path);
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new_with_quality(
                file,
                image::codecs::png::CompressionType::Fast,
                image::codecs::png::FilterType::Adaptive,
            ),
            pixels,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(source)
    }
}

fn unique_stem(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}_{nanos}")
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(40)
        .collect();
    if cleaned.is_empty() {
        unique_stem("media")
    } else {
        cleaned
    }
}

pub fn encode_jpeg_thumbnail(
    img: &::image::DynamicImage,
    max_edge: u32,
) -> anyhow::Result<Vec<u8>> {
    let resized = img.thumbnail(max_edge, max_edge).to_rgb8();
    let mut out = Cursor::new(Vec::new());
    ::image::DynamicImage::ImageRgb8(resized)
        .write_to(&mut out, ::image::ImageFormat::Jpeg)
        .context("failed to encode JPEG preview thumbnail")?;
    Ok(out.into_inner())
}

pub struct PhotoUpload {
    pub dimensions: Option<(u32, u32)>,
    pub thumbnail: Option<Vec<u8>>,
    /// None means stream the original file, including lossless clipboard PNGs.
    pub compressed: Option<Vec<u8>>,
}

pub fn photo_upload(path: &Path, hd: bool, need_thumbnail: bool) -> PhotoUpload {
    let mut photo = PhotoUpload {
        dimensions: None,
        thumbnail: None,
        compressed: None,
    };
    let Ok(file) = std::fs::File::open(path) else { return photo };
    let Ok(meta) = file.metadata() else { return photo };
    if !meta.is_file() { return photo; }
    let raster = if !hd || need_thumbnail {
        decode_preview(std::io::BufReader::new(file), 96 * 1024 * 1024)
    } else {
        None
    };
    let Some(image) = raster else {
        photo.dimensions = image::ImageReader::open(path).ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.into_dimensions().ok());
        return photo;
    };
    photo.dimensions = Some((image.width(), image.height()));
    if need_thumbnail {
        photo.thumbnail = encode_jpeg_thumbnail(&image, WHATSAPP_THUMB_MAX_EDGE).ok();
    }
    if !hd
        && let Ok(jpeg) = encode_jpeg_with_quality(&image, 1280, 78)
        && (jpeg.len() as u64) < meta.len()
        && let Ok(dimensions) = image::ImageReader::with_format(
            Cursor::new(&jpeg), image::ImageFormat::Jpeg,
        ).into_dimensions()
    {
        photo.dimensions = Some(dimensions);
        photo.compressed = Some(jpeg);
    }
    photo
}

pub fn status_photo(path: &Path) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let file = std::fs::File::open(path)?;
    let image = decode_preview(std::io::BufReader::new(file), 128 * 1024 * 1024)
        .context("Cannot decode the selected status photo")?;
    let photo = encode_jpeg_with_quality(&image, WHATSAPP_STANDARD_PHOTO_MAX_EDGE, 90)?;
    let thumbnail = encode_jpeg_thumbnail(&image, 160)?;
    Ok((photo, thumbnail))
}

/// Encodes a crisp high-quality JPEG using Lanczos3 downscaling only when exceeding `max_edge`,
/// preventing screenshot text blur in both the pre-send editor and sent photos.
pub fn encode_jpeg_with_quality(
    img: &::image::DynamicImage,
    max_edge: u32,
    quality: u8,
) -> anyhow::Result<Vec<u8>> {
    let rgb = if img.width() > max_edge || img.height() > max_edge {
        img.resize(max_edge, max_edge, ::image::imageops::FilterType::Lanczos3)
            .to_rgb8()
    } else {
        img.to_rgb8()
    };
    let mut out = Vec::new();
    let mut encoder = ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .encode_image(&rgb)
        .context("failed to encode high-quality JPEG")?;
    Ok(out)
}

/// Encodes a crisp PNG preview (up to `COMPOSER_PREVIEW_MAX_EDGE`) for the full-screen media editor
/// so pasted screenshots (e.g. `Ctrl+V` / `Win+Shift+S`) stay razor-sharp at native pixel density.
pub fn encode_crisp_preview(img: &::image::DynamicImage) -> anyhow::Result<Vec<u8>> {
    let scaled =
        if img.width() > COMPOSER_PREVIEW_MAX_EDGE || img.height() > COMPOSER_PREVIEW_MAX_EDGE {
            img.resize(
                COMPOSER_PREVIEW_MAX_EDGE,
                COMPOSER_PREVIEW_MAX_EDGE,
                ::image::imageops::FilterType::Lanczos3,
            )
        } else {
            img.clone()
        };
    // Fast crisp Q92 JPEG for large photos, lossless PNG for sharp UI screenshots <= 1920px.
    if scaled.width() <= 1600 && scaled.height() <= 1600 {
        let mut out = Cursor::new(Vec::new());
        scaled
            .write_to(&mut out, ::image::ImageFormat::Png)
            .context("failed to encode crisp PNG preview")?;
        Ok(out.into_inner())
    } else {
        encode_jpeg_with_quality(&scaled, COMPOSER_PREVIEW_MAX_EDGE, 92)
    }
}

/// Converts any image (plus optional crop/redaction ops) into a 512x512 transparent-padded
/// WebP sticker suitable for WhatsApp's Custom Sticker Maker.
pub fn encode_webp_sticker(
    src_path: &Path,
    ops: &[crate::image_editor::ImageEditOp],
) -> anyhow::Result<Vec<u8>> {
    let rgba = crate::image_editor::render_edited_rgba(src_path, ops)?;
    let dyn_img = ::image::DynamicImage::ImageRgba8(rgba);
    let fitted = dyn_img
        .resize(512, 512, ::image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut canvas = ::image::RgbaImage::from_pixel(512, 512, ::image::Rgba([0, 0, 0, 0]));
    let ox = (512u32.saturating_sub(fitted.width())) / 2;
    let oy = (512u32.saturating_sub(fitted.height())) / 2;
    ::image::imageops::overlay(&mut canvas, &fitted, i64::from(ox), i64::from(oy));
    let mut out = Cursor::new(Vec::new());
    ::image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut out, ::image::ImageFormat::WebP)
        .context("failed to encode 512x512 WebP sticker")?;
    Ok(out.into_inner())
}

pub fn decode_preview(
    input: impl std::io::BufRead + std::io::Seek,
    limit: u64,
) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(input).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(limit);
    reader.limits(limits);
    reader.decode().ok()
}

/// Decodes avatar bytes, center-crops to square, resizes to `target_size`, and applies a smooth
/// anti-aliased circular alpha mask so GPU image widgets render a crisp circle (not a square).
pub fn circular_avatar_rgba(bytes: &[u8], target_size: u32) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() || target_size == 0 {
        return None;
    }
    let decoded = decode_preview(Cursor::new(bytes), 32 * 1024 * 1024)?;
    let (w, h) = (decoded.width(), decoded.height());
    let side = w.min(h);
    if side == 0 {
        return None;
    }
    let cropped = decoded.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let mut rgba = cropped
        .resize_exact(
            target_size,
            target_size,
            ::image::imageops::FilterType::Triangle,
        )
        .to_rgba8();
    let center = (target_size as f32) * 0.5;
    let radius = center - 0.5;
    for y in 0..target_size {
        let dy = (y as f32 + 0.5) - center;
        for x in 0..target_size {
            let dx = (x as f32 + 0.5) - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius + 0.75 {
                rgba.get_pixel_mut(x, y)[3] = 0;
            } else if dist > radius - 0.75 {
                let coverage = ((radius + 0.75 - dist) / 1.5).clamp(0.0, 1.0);
                let px = rgba.get_pixel_mut(x, y);
                px[3] = ((px[3] as f32) * coverage).round() as u8;
            }
        }
    }
    Some((target_size, target_size, rgba.into_raw()))
}

/// Decodes avatar bytes, center-crops to square, applies a real Gaussian blur (`fast_blur`),
/// and masks to an anti-aliased circle so blurred avatars match Privacy Extension for WhatsApp Web.
pub fn circular_blurred_avatar_rgba(
    bytes: &[u8],
    target_size: u32,
    sigma: f32,
) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() || target_size == 0 {
        return None;
    }
    let decoded = ::image::load_from_memory(bytes).ok()?;
    let (w, h) = (decoded.width(), decoded.height());
    let side = w.min(h);
    if side == 0 {
        return None;
    }
    let cropped = decoded.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let resized = cropped
        .resize_exact(
            target_size,
            target_size,
            ::image::imageops::FilterType::Triangle,
        )
        .to_rgba8();
    let mut rgba = ::image::imageops::fast_blur(&resized, sigma.clamp(1.5, 24.0));
    let center = (target_size as f32) * 0.5;
    let radius = center - 0.5;
    for y in 0..target_size {
        let dy = (y as f32 + 0.5) - center;
        for x in 0..target_size {
            let dx = (x as f32 + 0.5) - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius + 0.75 {
                rgba.get_pixel_mut(x, y)[3] = 0;
            } else if dist > radius - 0.75 {
                let coverage = ((radius + 0.75 - dist) / 1.5).clamp(0.0, 1.0);
                let px = rgba.get_pixel_mut(x, y);
                px[3] = ((px[3] as f32) * coverage).round() as u8;
            }
        }
    }
    Some((target_size, target_size, rgba.into_raw()))
}

/// Produces a compact real Gaussian-blurred RGBA thumbnail (`fast_blur`) for Privacy Blur media.
/// Decodes image bytes and downscales to at most `max_edge` px before uploading to `iced_wgpu`,
/// preventing 4K photos from allocating 48+ MB GPU RGBA textures for 260px inline chat bubbles.
pub fn downscaled_preview_rgba(bytes: &[u8], max_edge: u32) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() || max_edge == 0 {
        return None;
    }
    let decoded = ::image::load_from_memory(bytes).ok().or_else(|| {
        use ::image::AnimationDecoder;
        // Animated WebP (VP8X/ANIM stickers) and animated GIFs fail static load_from_memory;
        // decode the first animation frame as a crisp RGBA fallback handle.
        if let Ok(dec) = ::image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(bytes)) {
            if let Some(Ok(frame)) = dec.into_frames().next() {
                return Some(::image::DynamicImage::ImageRgba8(frame.into_buffer()));
            }
        }
        if let Ok(dec) = ::image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)) {
            if let Some(Ok(frame)) = dec.into_frames().next() {
                return Some(::image::DynamicImage::ImageRgba8(frame.into_buffer()));
            }
        }
        None
    })?;
    let resized = if decoded.width() > max_edge || decoded.height() > max_edge {
        decoded.resize(max_edge, max_edge, ::image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

pub fn blur_pixels(w: u32, h: u32, data: &[u8], sigma: f32) -> Option<image::RgbaImage> {
    if w == 0
        || h == 0
        || !sigma.is_finite()
        || (w as usize).checked_mul(h as usize)?.checked_mul(4)? != data.len()
    {
        return None;
    }
    let rgba = image::RgbaImage::from_raw(w, h, data.to_vec())?;
    let small = if w.max(h) > 144 {
        image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(144, 144)
            .into_rgba8()
    } else {
        rgba
    };
    Some(image::imageops::fast_blur(&small, sigma.clamp(2., 24.)))
}

pub fn gaussian_blur_media_bytes(bytes: &[u8], sigma: f32) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() {
        return None;
    }
    let decoded = ::image::load_from_memory(bytes).ok()?;
    let small = decoded.thumbnail(144, 144).to_rgba8();
    let blurred = ::image::imageops::fast_blur(&small, sigma.clamp(2.0, 24.0));
    Some((blurred.width(), blurred.height(), blurred.into_raw()))
}
pub fn prepare_outgoing_media(
    media_dir: &Path,
    src_path: &Path,
    requested_kind: MediaKind,
) -> anyhow::Result<PreparedOutgoingMedia> {
    prepare_outgoing_media_with_quality(media_dir, src_path, requested_kind, false)
}

pub fn prepare_outgoing_media_with_quality(
    media_dir: &Path,
    src_path: &Path,
    requested_kind: MediaKind,
    hd: bool,
) -> anyhow::Result<PreparedOutgoingMedia> {
    let _ = std::fs::create_dir_all(media_dir);
    let bytes = std::fs::read(src_path)
        .with_context(|| format!("failed to read selected file {}", src_path.display()))?;
    let mut file_size = bytes.len() as u64;
    let mut file_name = src_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "attachment".to_string());
    let (mut mime_type, ext) = infer_mime_and_ext(src_path);

    let effective_kind = match requested_kind {
        MediaKind::Image if is_video_extension(src_path) => MediaKind::Video,
        other => other,
    };

    let stem = unique_stem(effective_kind.as_str());
    let mut cached_path = media_dir.join(format!(
        "{stem}.{}",
        if ext.is_empty() { "bin" } else { ext.as_str() }
    ));

    let mut thumb_path = None;
    let mut wa_jpeg_thumb = None;
    let mut preview_bytes = None;
    let mut width = None;
    let mut height = None;

    if effective_kind == MediaKind::Image {
        if let Ok(decoded) = ::image::load_from_memory(&bytes) {
            // Convert outgoing photos (PNG/WebP/JPEG) into standard WhatsApp JPEG so WhatsApp
            // mobile/web always renders them as native Photos instead of raw PNG files.
            let max_edge = if hd {
                WHATSAPP_HD_PHOTO_MAX_EDGE
            } else {
                WHATSAPP_STANDARD_PHOTO_MAX_EDGE
            };
            let jpeg_q = if hd { 95 } else { 90 };
            let final_img = if decoded.width() > max_edge || decoded.height() > max_edge {
                decoded.resize(max_edge, max_edge, ::image::imageops::FilterType::Lanczos3)
            } else {
                decoded
            };
            width = Some(final_img.width());
            height = Some(final_img.height());
            if let Ok(wa_jpg) = encode_jpeg_with_quality(&final_img, max_edge, jpeg_q) {
                cached_path = media_dir.join(format!("{stem}.jpg"));
                let _ = std::fs::write(&cached_path, &wa_jpg);
                file_size = wa_jpg.len() as u64;
                mime_type = "image/jpeg".to_string();
                let stem_name = Path::new(&file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Photo");
                file_name = format!("{stem_name}.jpg");
            } else {
                let _ = std::fs::write(&cached_path, &bytes);
            }
            if let Ok(inline_jpg) = encode_jpeg_thumbnail(&final_img, INLINE_PREVIEW_MAX_EDGE) {
                let t_path = media_dir.join(format!("{stem}_thumb.jpg"));
                if std::fs::write(&t_path, &inline_jpg).is_ok() {
                    thumb_path = Some(t_path);
                }
            }
            preview_bytes = encode_crisp_preview(&final_img).ok().or_else(|| {
                encode_jpeg_with_quality(&final_img, COMPOSER_PREVIEW_MAX_EDGE, 92).ok()
            });
            if let Ok(small_jpg) = encode_jpeg_thumbnail(&final_img, WHATSAPP_THUMB_MAX_EDGE) {
                wa_jpeg_thumb = Some(small_jpg);
            }
        } else {
            let _ = std::fs::write(&cached_path, &bytes);
        }
    } else if effective_kind == MediaKind::Sticker
        || (effective_kind == MediaKind::Document && is_image_extension(src_path))
    {
        let _ = std::fs::write(&cached_path, &bytes);
        if let Ok(decoded) = ::image::load_from_memory(&bytes) {
            width = Some(decoded.width());
            height = Some(decoded.height());
            if let Ok(inline_jpg) = encode_jpeg_thumbnail(&decoded, INLINE_PREVIEW_MAX_EDGE) {
                let t_path = media_dir.join(format!("{stem}_thumb.jpg"));
                if std::fs::write(&t_path, &inline_jpg).is_ok() {
                    thumb_path = Some(t_path);
                }
            }
            preview_bytes = encode_crisp_preview(&decoded)
                .ok()
                .or_else(|| encode_jpeg_with_quality(&decoded, COMPOSER_PREVIEW_MAX_EDGE, 92).ok());
            if let Ok(small_jpg) = encode_jpeg_thumbnail(&decoded, WHATSAPP_THUMB_MAX_EDGE) {
                wa_jpeg_thumb = Some(small_jpg);
            }
        }
    } else {
        let _ = std::fs::write(&cached_path, &bytes);
    }

    Ok(PreparedOutgoingMedia {
        attachment: MediaAttachment {
            kind: effective_kind,
            local_path: Some(cached_path),
            thumb_path,
            file_name: Some(file_name),
            mime_type: Some(mime_type),
            file_size,
            width,
            height,
        },
        wa_jpeg_thumb,
        preview_bytes,
    })
}

/// Rotates a staged photo 90 degrees clockwise in place and re-encodes WhatsApp JPEG + thumbnails.
pub fn rotate_staged_image(
    media_dir: &Path,
    current_path: &Path,
    hd: bool,
) -> anyhow::Result<PreparedOutgoingMedia> {
    let input = std::io::BufReader::new(std::fs::File::open(current_path)?);
    let decoded = decode_preview(input, 96 * 1024 * 1024)
        .context("failed to decode staged image for rotation")?;
    let rotated = decoded.rotate90();
    drop(decoded);
    let max_edge = if hd {
        WHATSAPP_HD_PHOTO_MAX_EDGE
    } else {
        WHATSAPP_STANDARD_PHOTO_MAX_EDGE
    };
    let jpeg_q = if hd { 95 } else { 90 };
    let wa_jpg = encode_jpeg_with_quality(&rotated, max_edge, jpeg_q)?;
    let stem = unique_stem("image_rot");
    let cached_path = media_dir.join(format!("{stem}.jpg"));
    std::fs::write(&cached_path, &wa_jpg)?;
    let inline_jpg = encode_jpeg_thumbnail(&rotated, INLINE_PREVIEW_MAX_EDGE)?;
    let t_path = media_dir.join(format!("{stem}_thumb.jpg"));
    let _ = std::fs::write(&t_path, &inline_jpg);
    let crisp_preview = encode_crisp_preview(&rotated).unwrap_or(inline_jpg);
    let small_jpg = encode_jpeg_thumbnail(&rotated, WHATSAPP_THUMB_MAX_EDGE).ok();
    Ok(PreparedOutgoingMedia {
        attachment: MediaAttachment {
            kind: MediaKind::Image,
            local_path: Some(cached_path),
            thumb_path: Some(t_path),
            file_name: current_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .or_else(|| Some("Photo.jpg".to_string())),
            mime_type: Some("image/jpeg".to_string()),
            file_size: wa_jpg.len() as u64,
            width: Some(rotated.width()),
            height: Some(rotated.height()),
        },
        wa_jpeg_thumb: small_jpg,
        preview_bytes: Some(crisp_preview),
    })
}

pub fn persist_inline_thumbnail(
    media_dir: &Path,
    msg_id: &str,
    thumb_bytes: &[u8],
) -> Option<PathBuf> {
    if thumb_bytes.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(media_dir);
    let path = media_dir.join(format!("{}_thumb.jpg", sanitize_id(msg_id)));
    std::fs::write(&path, thumb_bytes).ok()?;
    Some(path)
}

pub fn persist_media_bytes(
    media_dir: &Path,
    msg_id: &str,
    kind: MediaKind,
    ext_hint: &str,
    bytes: &[u8],
) -> anyhow::Result<(PathBuf, Option<PathBuf>, Option<u32>, Option<u32>)> {
    std::fs::create_dir_all(media_dir)?;
    let mut file = tempfile::NamedTempFile::new_in(media_dir)?;
    std::io::Write::write_all(&mut file, bytes)?;
    persist_media_file(media_dir, msg_id, kind, ext_hint, file)
}

pub fn persist_media_file(
    media_dir: &Path,
    msg_id: &str,
    kind: MediaKind,
    ext_hint: &str,
    file: tempfile::NamedTempFile,
) -> anyhow::Result<(PathBuf, Option<PathBuf>, Option<u32>, Option<u32>)> {
    let safe_id = sanitize_id(msg_id);
    let clean_ext = ext_hint
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect::<String>();
    let ext = if clean_ext.is_empty() {
        match kind {
            MediaKind::Image => "jpg",
            MediaKind::Video | MediaKind::Gif => "mp4",
            MediaKind::Audio => "ogg",
            MediaKind::Sticker => "webp",
            MediaKind::Document => "bin",
        }
    } else {
        clean_ext.as_str()
    };

    if file.as_file().metadata()?.len() == 0 {
        anyhow::bail!("Empty media response");
    }
    let local_path = media_dir.join(format!("{safe_id}.{ext}"));
    let mut thumb_path = None;
    let mut width = None;
    let mut height = None;

    if matches!(kind, MediaKind::Image | MediaKind::Sticker) {
        {
            let reader = image::ImageReader::new(std::io::BufReader::new(file.reopen()?))
                .with_guessed_format()?;
            let (w, h) = reader.into_dimensions().context("Invalid downloaded image")?;
            width = Some(w);
            height = Some(h);
            if kind == MediaKind::Sticker {
                // Stickers are already <= 512px WebP and keep alpha transparency.
                thumb_path = Some(local_path.clone());
            } else if let Some(decoded) = decode_preview(std::io::BufReader::new(file.reopen()?), 128 * 1024 * 1024)
                && let Ok(inline_jpg) = encode_jpeg_thumbnail(&decoded, INLINE_PREVIEW_MAX_EDGE)
            {
                let t_path = media_dir.join(format!("{safe_id}_preview.jpg"));
                if std::fs::write(&t_path, &inline_jpg).is_ok() {
                    thumb_path = Some(t_path);
                }
            }
        }
    }

    file.persist(&local_path)?;
    Ok((local_path, thumb_path, width, height))
}

pub fn ext_from_mime_or_name(mime: Option<&str>, file_name: Option<&str>) -> String {
    if let Some(name) = file_name {
        if let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) {
            let lower = ext.to_ascii_lowercase();
            if !lower.is_empty() {
                return lower;
            }
        }
    }
    match mime
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
    {
        "image/png" => "png".to_string(),
        "image/webp" => "webp".to_string(),
        "image/gif" => "gif".to_string(),
        "image/jpeg" | "image/jpg" => "jpg".to_string(),
        "video/mp4" => "mp4".to_string(),
        "video/quicktime" => "mov".to_string(),
        "video/webm" => "webm".to_string(),
        "audio/mpeg" => "mp3".to_string(),
        "audio/ogg" => "ogg".to_string(),
        "audio/wav" => "wav".to_string(),
        "application/pdf" => "pdf".to_string(),
        "application/zip" => "zip".to_string(),
        "text/plain" => "txt".to_string(),
        _ => crate::formatting::document_extension(mime).unwrap_or("bin").to_string(),
    }
}

pub fn open_in_os(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        anyhow::bail!("File no longer exists at {}", path.display());
    }
    #[cfg(target_os = "windows")]
    {
        crate::os_integration::shell_execute_open(&path.to_string_lossy())
            .context("failed to open file with Windows shell")?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .context("failed to open file with macOS open")?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .context("failed to open file with xdg-open")?;
    }
    Ok(())
}

/// Opens the OS native "Open with..." application chooser across Windows, macOS, and Linux.
pub fn open_with_in_os(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        anyhow::bail!("File no longer exists at {}", path.display());
    }
    #[cfg(target_os = "windows")]
    {
        crate::os_integration::shell_execute_open_with(&path.to_string_lossy())
            .context("failed to launch Windows Open With dialog")?;
    }
    #[cfg(target_os = "macos")]
    {
        let escaped = path.to_string_lossy().replace('"', "\\\"");
        let script = format!(
            "set chosenApp to choose application with prompt \"Open document with:\"\n\
             set appPath to POSIX path of (path to chosenApp)\n\
             do shell script \"open -a \" & quoted form of appPath & \" \" & quoted form of \"{escaped}\""
        );
        let launched = std::process::Command::new("osascript")
            .args(["-e", &script])
            .spawn();
        if launched.is_err() {
            std::process::Command::new("open")
                .arg(path)
                .spawn()
                .context("failed to open file with macOS open")?;
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        // Prefer native XDG Desktop Portal OpenURI (`ask = true`) on Wayland/Omarchy/GNOME/KDE/Parrot,
        // falling back cleanly to `xdg-open`.
        let uri = format!("file://{}", path.to_string_lossy());
        let portal_ok = std::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.OpenURI.OpenURI",
                "",
                &uri,
                "{'ask': <true>}",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !portal_ok {
            std::process::Command::new("xdg-open")
                .arg(path)
                .spawn()
                .context("failed to open file with xdg-open")?;
        }
    }
    Ok(())
}

/// Optimizes a user-chosen background image (PNG/JPG/WebP) to max 1920px on the longest edge
/// and persists it inside the app data directory so texture RAM stays bounded (~4-8 MB).
pub fn prepare_custom_wallpaper(src: &Path, data_dir: &Path) -> anyhow::Result<PathBuf> {
    let raw = std::fs::read(src)?;
    let img = ::image::load_from_memory(&raw)?;
    let (w, h) = (img.width(), img.height());
    const MAX_WALLPAPER_EDGE: u32 = 1920;
    let scaled = if w > MAX_WALLPAPER_EDGE || h > MAX_WALLPAPER_EDGE {
        img.resize(
            MAX_WALLPAPER_EDGE,
            MAX_WALLPAPER_EDGE,
            ::image::imageops::FilterType::Lanczos3,
        )
    } else {
        img
    };
    let _ = std::fs::create_dir_all(data_dir);
    let dest = data_dir.join("custom_wallpaper.jpg");
    let rgb = scaled.to_rgb8();
    let mut out = Vec::new();
    let mut encoder = ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    encoder.encode_image(&rgb)?;
    std::fs::write(&dest, &out)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hd_keeps_clipboard_pixels_and_sd_reports_the_actual_encoded_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut seed = 1u32;
        let source = image::RgbaImage::from_fn(1920, 240, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let [r, g, b, _] = seed.to_be_bytes();
            image::Rgba([r, g, b, 255])
        });
        let path = UploadPath::clipboard_png(dir.path(), 1920, 240, &source).unwrap();
        let hd = photo_upload(&path, true, true);
        assert!(hd.compressed.is_none());
        assert_eq!(hd.dimensions, Some((1920, 240)));
        let thumb = image::load_from_memory(&hd.thumbnail.unwrap()).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (120, 15));
        let sd = photo_upload(&path, false, false);
        assert!(sd.thumbnail.is_none());
        assert_eq!(sd.dimensions, Some((1280, 160)));
        let encoded = image::load_from_memory(&sd.compressed.unwrap()).unwrap();
        assert_eq!(sd.dimensions, Some((encoded.width(), encoded.height())));
        assert_eq!(image::open(&*path).unwrap().into_rgba8(), source);
        let once = photo_upload(&path, true, false);
        assert_eq!(once.dimensions, hd.dimensions);
        assert!(once.thumbnail.is_none() && once.compressed.is_none());
    }

    #[test]
    fn clipboard_png_lives_through_upload_and_only_persists_on_ack() {
        let dir = std::env::temp_dir().join(unique_stem("clipboard_test"));
        let pixels = [12, 34, 56, 78, 90, 111, 222, 255];
        assert!(UploadPath::clipboard_png(&dir, 0, 1, &[]).is_err());
        assert!(UploadPath::clipboard_png(&dir, usize::MAX, 2, &pixels).is_err());
        assert!(UploadPath::clipboard_png(&dir, 2, 2, &pixels).is_err());
        let staged = UploadPath::clipboard_png(&dir, 2, 1, &pixels).unwrap();
        let path = staged.to_path_buf();
        assert!(is_image_extension(&path));
        let queued = staged.clone();
        drop(staged);
        assert_eq!(image::open(&path).unwrap().to_rgba8().as_raw(), &pixels);
        let bytes = std::fs::read(&path).unwrap();
        drop(queued);
        assert!(!path.exists());
        assert!(UploadPath::clipboard_bytes(&dir, b"not a picture").is_err());
        let sent = UploadPath::clipboard_bytes(&dir, &bytes).unwrap();
        let kept = sent.to_path_buf();
        assert_eq!(image::open(&kept).unwrap().to_rgba8().as_raw(), &pixels);
        sent.retain();
        drop(sent);
        drop(UploadPath::from(kept.clone()));
        assert!(kept.is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn blur_is_bounded_and_rejects_invalid_pixels() {
        assert!(blur_pixels(0, 5, &[], 2.).is_none());
        assert!(blur_pixels(4, 5, &[0; 4], 2.).is_none());
        let data = vec![255; 320 * 240 * 4];
        let result = blur_pixels(320, 240, &data, 8.).unwrap();
        assert_eq!(result.dimensions(), (144, 108));
        assert_eq!(data[0], 255);
    }

    #[test]
    fn portrait_and_landscape_status_thumbnails_have_a_clear_ring_margin() {
        for (w, h) in [(60, 240), (240, 60)] {
            let img = image::RgbImage::from_fn(w, h, |x, y| {
                if x.abs_diff(w / 2) < 30 && y.abs_diff(h / 2) < 30 {
                    image::Rgb([0, 255, 0])
                } else {
                    image::Rgb([255, 0, 0])
                }
            });
            let mut encoded = Cursor::new(Vec::new());
            img.write_to(&mut encoded, image::ImageFormat::Png).unwrap();
            let (width, height, rgba) = circular_avatar_rgba(encoded.get_ref(), 96).unwrap();
            assert_eq!((width, height), (96, 96));
            for (x, y) in [(0, 0), (95, 0), (0, 95), (95, 95)] {
                assert_eq!(rgba[4 * (y * 96 + x) + 3], 0);
            }
            for (x, y) in [(48, 48), (48, 8), (8, 48)] {
                let i = 4 * (y * 96 + x);
                assert_eq!(&rgba[i..i + 4], &[0, 255, 0, 255]);
            }
        }
    }

    #[test]
    fn photo_status_uses_jpeg_and_keeps_the_original() {
        let path = std::env::temp_dir().join(format!("{}.png", unique_stem("status")));
        image::RgbImage::from_pixel(360, 480, image::Rgb([20, 140, 110]))
            .save(&path)
            .unwrap();
        let (photo, thumbnail) = status_photo(&path).unwrap();
        assert_eq!(
            image::guess_format(&photo).unwrap(),
            image::ImageFormat::Jpeg
        );
        assert_eq!(
            image::guess_format(&thumbnail).unwrap(),
            image::ImageFormat::Jpeg
        );
        let small = image::load_from_memory(&thumbnail).unwrap();
        assert_eq!((small.width(), small.height()), (120, 160));
        assert_eq!(
            image::guess_format(&std::fs::read(&path).unwrap()).unwrap(),
            image::ImageFormat::Png
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn prepare_outgoing_image_generates_bounded_preview_and_thumb() {
        let tmp = std::env::temp_dir().join(unique_stem("wa_media_test"));
        let _ = std::fs::create_dir_all(&tmp);
        let src = tmp.join("sample.png");
        let img = ::image::RgbImage::from_pixel(800, 600, ::image::Rgb([20, 140, 110]));
        ::image::DynamicImage::ImageRgb8(img)
            .save(&src)
            .expect("write test png");

        let media_dir = tmp.join("cache");
        let prepared = prepare_outgoing_media(&media_dir, &src, MediaKind::Image)
            .expect("prepare outgoing image");

        assert_eq!(prepared.attachment.kind, MediaKind::Image);
        assert_eq!(prepared.attachment.width, Some(800));
        assert_eq!(prepared.attachment.height, Some(600));
        assert!(
            prepared
                .attachment
                .local_path
                .as_ref()
                .is_some_and(|p| p.exists())
        );
        assert!(
            prepared
                .attachment
                .thumb_path
                .as_ref()
                .is_some_and(|p| p.exists())
        );
        assert!(
            prepared
                .wa_jpeg_thumb
                .as_ref()
                .is_some_and(|b| !b.is_empty())
        );
        assert!(
            prepared
                .preview_bytes
                .as_ref()
                .is_some_and(|b| !b.is_empty())
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
