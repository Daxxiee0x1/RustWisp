use crate::types::{infer_mime_and_ext, is_image_extension, is_video_extension, MediaAttachment, MediaKind};
use anyhow::Context;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const INLINE_PREVIEW_MAX_EDGE: u32 = 360;
const COMPOSER_PREVIEW_MAX_EDGE: u32 = 1920;
const WHATSAPP_THUMB_MAX_EDGE: u32 = 120;
const WHATSAPP_STANDARD_PHOTO_MAX_EDGE: u32 = 1600;
const WHATSAPP_HD_PHOTO_MAX_EDGE: u32 = 4096;

pub struct PreparedOutgoingMedia {
    pub attachment: MediaAttachment,
    pub wa_jpeg_thumb: Option<Vec<u8>>,
    pub preview_bytes: Option<Vec<u8>>,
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

pub fn encode_jpeg_thumbnail(img: &::image::DynamicImage, max_edge: u32) -> anyhow::Result<Vec<u8>> {
    let resized = img.thumbnail(max_edge, max_edge).to_rgb8();
    let mut out = Cursor::new(Vec::new());
    ::image::DynamicImage::ImageRgb8(resized)
        .write_to(&mut out, ::image::ImageFormat::Jpeg)
        .context("failed to encode JPEG preview thumbnail")?;
    Ok(out.into_inner())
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
    let scaled = if img.width() > COMPOSER_PREVIEW_MAX_EDGE || img.height() > COMPOSER_PREVIEW_MAX_EDGE {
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
    let rgba = if ops.is_empty() {
        let bytes = std::fs::read(src_path)?;
        ::image::load_from_memory(&bytes)?.to_rgba8()
    } else {
        crate::image_editor::render_edited_rgba(src_path, ops)?
    };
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

/// Decodes avatar bytes, center-crops to square, resizes to `target_size`, and applies a smooth
/// anti-aliased circular alpha mask so `iced::widget::image` renders a true circle (not a square).
pub fn circular_avatar_rgba(bytes: &[u8], target_size: u32) -> Option<(u32, u32, Vec<u8>)> {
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
    let mut rgba = cropped
        .resize_exact(target_size, target_size, ::image::imageops::FilterType::Triangle)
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
        .resize_exact(target_size, target_size, ::image::imageops::FilterType::Triangle)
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
            preview_bytes = encode_crisp_preview(&final_img)
                .ok()
                .or_else(|| encode_jpeg_with_quality(&final_img, COMPOSER_PREVIEW_MAX_EDGE, 92).ok());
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
    let bytes = std::fs::read(current_path)
        .with_context(|| format!("failed to read staged image {}", current_path.display()))?;
    let decoded = ::image::load_from_memory(&bytes)
        .context("failed to decode staged image for rotation")?;
    let rotated = decoded.rotate90();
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
    let _ = std::fs::create_dir_all(media_dir);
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

    let local_path = media_dir.join(format!("{safe_id}.{ext}"));
    std::fs::write(&local_path, bytes)?;

    let mut thumb_path = None;
    let mut width = None;
    let mut height = None;

    if matches!(kind, MediaKind::Image | MediaKind::Sticker) {
        if let Ok(decoded) = ::image::load_from_memory(bytes) {
            width = Some(decoded.width());
            height = Some(decoded.height());
            if kind == MediaKind::Sticker {
                // Stickers are already <= 512px WebP and keep alpha transparency.
                thumb_path = Some(local_path.clone());
            } else if let Ok(inline_jpg) = encode_jpeg_thumbnail(&decoded, INLINE_PREVIEW_MAX_EDGE) {
                let t_path = media_dir.join(format!("{safe_id}_preview.jpg"));
                if std::fs::write(&t_path, &inline_jpg).is_ok() {
                    thumb_path = Some(t_path);
                }
            }
        }
    }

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
    match mime.unwrap_or_default().split(';').next().unwrap_or_default().trim() {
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
        _ => "bin".to_string(),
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
        assert!(prepared.attachment.local_path.as_ref().is_some_and(|p| p.exists()));
        assert!(prepared.attachment.thumb_path.as_ref().is_some_and(|p| p.exists()));
        assert!(prepared.wa_jpeg_thumb.as_ref().is_some_and(|b| !b.is_empty()));
        assert!(prepared.preview_bytes.as_ref().is_some_and(|b| !b.is_empty()));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
