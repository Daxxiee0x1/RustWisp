//! Pure-Rust Animated GIF, Animated WebP Sticker, and Streaming H.264 MP4-GIF cache.
//! Tightly bounded for minimal RAM (only 1 RGBA frame held per MP4-GIF; compact caps on GIF/WebP)
//! and completely paused/evicted when hidden or minimized (0% idle CPU).

use crate::video_engine::InlineVideoPlayer;
use ::image::AnimationDecoder;
use iced::widget::image;
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const MAX_ANIM_SLOTS: usize = 16;
const MAX_FRAMES_PER_ANIM: usize = 64;
const MAX_FRAME_EDGE: u32 = 256;
const MAX_MP4_GIF_SLOTS: usize = 4;
const MAX_MP4_GIF_EDGE: u32 = 320;

#[derive(Clone)]
pub struct DecodedAnimation {
    pub frames: Vec<(image::Handle, u32)>, // (RGBA handle, delay_ms)
}

pub struct AnimatedMediaCache {
    entries: HashMap<PathBuf, Option<DecodedAnimation>>,
    order: VecDeque<PathBuf>,
    mp4_gifs: HashMap<PathBuf, Option<InlineVideoPlayer>>,
    mp4_order: VecDeque<PathBuf>,
}

impl Default for AnimatedMediaCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            mp4_gifs: HashMap::new(),
            mp4_order: VecDeque::new(),
        }
    }
}

impl AnimatedMediaCache {
    /// Ensures a GIF, animated WebP, or MP4-GIF path has been probed/opened for inline animation.
    pub fn ensure_loaded(&mut self, path: &Path) {
        self.ensure_loaded_with_key(path, path);
    }

    /// Stores decoded animation frames under `cache_key` while reading bytes from `actual_path`.
    pub fn ensure_loaded_with_key(&mut self, cache_key: &Path, actual_path: &Path) {
        let ext = actual_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "mp4" {
            if self.mp4_gifs.contains_key(cache_key) {
                return;
            }
            let player = InlineVideoPlayer::open(
                cache_key.to_string_lossy().into_owned(),
                actual_path.to_path_buf(),
                true,
                MAX_MP4_GIF_EDGE,
            )
            .ok();
            if self.mp4_order.len() >= MAX_MP4_GIF_SLOTS {
                if let Some(evict) = self.mp4_order.pop_front() {
                    self.mp4_gifs.remove(&evict);
                }
            }
            self.mp4_order.push_back(cache_key.to_path_buf());
            self.mp4_gifs.insert(cache_key.to_path_buf(), player);
            return;
        }
        if self.entries.contains_key(cache_key) {
            return;
        }
        let decoded = decode_animated_frames(actual_path);
        if self.order.len() >= MAX_ANIM_SLOTS {
            if let Some(evict) = self.order.pop_front() {
                self.entries.remove(&evict);
            }
        }
        self.order.push_back(cache_key.to_path_buf());
        self.entries.insert(cache_key.to_path_buf(), decoded);
    }

    /// Advances all active streaming MP4-GIF slots by `dt_ms` (called on 60ms MotionPulse).
    pub fn tick_mp4_gifs(&mut self, dt_ms: u64) {
        for slot in self.mp4_gifs.values_mut().flatten() {
            let _ = slot.advance(dt_ms);
        }
    }

    pub fn current_frame(&self, path: &Path, elapsed_ms: u64) -> Option<&image::Handle> {
        if let Some(Some(player)) = self.mp4_gifs.get(path) {
            return player.current_handle();
        }
        let anim = self.entries.get(path)?.as_ref()?;
        if anim.frames.len() <= 1 {
            return anim.frames.first().map(|(h, _)| h);
        }
        let total_ms: u64 = anim.frames.iter().map(|(_, d)| u64::from(*d)).sum::<u64>().max(100);
        let mut t = elapsed_ms % total_ms;
        for (h, delay) in &anim.frames {
            let d = u64::from(*delay);
            if t < d {
                return Some(h);
            }
            t -= d;
        }
        anim.frames.first().map(|(h, _)| h)
    }

    pub fn has_any_animated(&self) -> bool {
        self.entries
            .values()
            .any(|v| v.as_ref().is_some_and(|a| a.frames.len() > 1))
            || self.mp4_gifs.values().any(Option::is_some)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.mp4_gifs.clear();
        self.mp4_order.clear();
    }
}

fn decode_animated_frames(path: &Path) -> Option<DecodedAnimation> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "gif" && ext != "webp" {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }

    let raw_frames: Vec<::image::Frame> = if ext == "gif" {
        let dec = ::image::codecs::gif::GifDecoder::new(Cursor::new(&bytes)).ok()?;
        dec.into_frames()
            .take(MAX_FRAMES_PER_ANIM)
            .filter_map(Result::ok)
            .collect()
    } else {
        let dec = ::image::codecs::webp::WebPDecoder::new(Cursor::new(&bytes)).ok()?;
        if !dec.has_animation() {
            return None;
        }
        dec.into_frames()
            .take(MAX_FRAMES_PER_ANIM)
            .filter_map(Result::ok)
            .collect()
    };

    if raw_frames.len() <= 1 {
        return None;
    }

    let mut frames = Vec::with_capacity(raw_frames.len());
    for frame in raw_frames {
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = if den == 0 {
            80
        } else {
            (num / den).clamp(30, 1000)
        };
        let rgba = frame.into_buffer();
        let (w, h) = (rgba.width(), rgba.height());
        let (fw, fh, raw_px) = if w > MAX_FRAME_EDGE || h > MAX_FRAME_EDGE {
            let resized = ::image::DynamicImage::ImageRgba8(rgba)
                .thumbnail(MAX_FRAME_EDGE, MAX_FRAME_EDGE)
                .to_rgba8();
            (resized.width(), resized.height(), resized.into_raw())
        } else {
            (w, h, rgba.into_raw())
        };
        frames.push((image::Handle::from_rgba(fw, fh, raw_px), delay_ms));
    }

    if frames.len() > 1 {
        Some(DecodedAnimation { frames })
    } else {
        None
    }
}
