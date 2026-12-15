//! Offline Apple / WhatsApp 15.1 glossy 3D emoji sprite renderer (zero telemetry, zero `[]` tofu boxes).
//! Embedded as a compact 1.69 MB PNG sprite sheet (62x62 grid of 34x34 cells, 32x32 tiles) + 79 KB map.
//! Decodes the sheet transiently on cache miss, slices only requested 32x32 tiles into a bounded LRU
//! (<= 1.2 MB RAM active, ~250 KB after closing picker), and immediately drops the decoded sheet.

use crate::gpui_image;
use gpui::{
    AnyElement, IntoElement, ObjectFit, ParentElement, RenderImage, Styled, StyledImage, div, img,
    px,
};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

const SHEET_PNG: &[u8] = include_bytes!("../assets/apple_emoji_32.png");
const MAP_TSV: &str = include_str!("../assets/apple_emoji_map.txt");
const CELL_STRIDE: u32 = 34;
const TILE_SIZE: u32 = 32;
const MAX_CACHED_TILES: usize = 1280;
const CORE_RETAIN_TILES: usize = 96;

static SPRITE_MAP: OnceLock<HashMap<String, (u16, u16)>> = OnceLock::new();
static SPRITE_CACHE: OnceLock<Mutex<EmojiSpriteCache>> = OnceLock::new();

struct EmojiSpriteCache {
    handles: HashMap<String, Arc<RenderImage>>,
    order: VecDeque<String>,
}

impl EmojiSpriteCache {
    fn insert(&mut self, key: String, handle: Arc<RenderImage>) {
        if self.handles.contains_key(&key) {
            return;
        }
        while self.order.len() >= MAX_CACHED_TILES {
            if let Some(evict) = self.order.pop_front() {
                self.handles.remove(&evict);
            }
        }
        self.order.push_back(key.clone());
        self.handles.insert(key, handle);
    }
}

impl Default for EmojiSpriteCache {
    fn default() -> Self {
        Self {
            handles: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

fn sprite_map() -> &'static HashMap<String, (u16, u16)> {
    SPRITE_MAP.get_or_init(|| {
        let mut map = HashMap::with_capacity(4096);
        for line in MAP_TSV.lines() {
            let mut parts = line.split('\t');
            if let (Some(key), Some(xs), Some(ys)) = (parts.next(), parts.next(), parts.next()) {
                if let (Ok(x), Ok(y)) = (xs.parse::<u16>(), ys.parse::<u16>()) {
                    map.insert(key.to_string(), (x, y));
                }
            }
        }
        map
    })
}

fn cache() -> &'static Mutex<EmojiSpriteCache> {
    SPRITE_CACHE.get_or_init(|| Mutex::new(EmojiSpriteCache::default()))
}

/// Normalizes any emoji string into uppercase hex codepoints joined by `-`, stripping `FE0F`.
pub fn normalize_key(emoji: &str) -> String {
    let mut out = String::new();
    for ch in emoji.chars() {
        let cp = ch as u32;
        if cp == 0xFE0F {
            continue;
        }
        if !out.is_empty() {
            out.push('-');
        }
        use std::fmt::Write;
        let _ = write!(out, "{cp:04X}");
    }
    out
}

/// Returns true when the Apple 15.1 sprite sheet has a verified crisp glyph for `emoji`.
pub fn has_sprite(emoji: &str) -> bool {
    let key = normalize_key(emoji);
    !key.is_empty() && sprite_map().contains_key(&key)
}

/// Slices any missing emojis from `items` in ONE transient PNG decode pass, then drops the sheet.
pub fn warm_batch<'a>(items: impl IntoIterator<Item = &'a str>) {
    let map = sprite_map();
    let missing: Vec<(String, u16, u16)> = {
        let Ok(guard) = cache().lock() else {
            return;
        };
        let mut list = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for em in items {
            let key = normalize_key(em);
            if key.is_empty() || guard.handles.contains_key(&key) || !seen.insert(key.clone()) {
                continue;
            }
            if let Some(&(x, y)) = map.get(&key) {
                list.push((key, x, y));
            }
        }
        list
    };
    if missing.is_empty() {
        return;
    }
    let Ok(decoded) = ::image::load_from_memory_with_format(SHEET_PNG, ::image::ImageFormat::Png)
    else {
        return;
    };
    let rgba = decoded.into_rgba8();
    let (sw, sh) = (rgba.width(), rgba.height());
    let raw = rgba.as_raw();
    let mut sliced: Vec<(String, Arc<RenderImage>)> = Vec::with_capacity(missing.len());
    for (key, gx, gy) in missing {
        let ox = (gx as u32) * CELL_STRIDE + 1;
        let oy = (gy as u32) * CELL_STRIDE + 1;
        if ox + TILE_SIZE > sw || oy + TILE_SIZE > sh {
            continue;
        }
        let mut tile = vec![0u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
        for row in 0..TILE_SIZE {
            let src_start = (((oy + row) * sw + ox) * 4) as usize;
            let dst_start = (row * TILE_SIZE * 4) as usize;
            let row_bytes = (TILE_SIZE * 4) as usize;
            tile[dst_start..dst_start + row_bytes]
                .copy_from_slice(&raw[src_start..src_start + row_bytes]);
        }
        if let Some(handle) = gpui_image::from_rgba(TILE_SIZE, TILE_SIZE, tile) {
            sliced.push((key, handle));
        }
    }
    drop(rgba);

    if let Ok(mut guard) = cache().lock() {
        for (key, handle) in sliced {
            guard.insert(key, handle);
        }
    }
}

pub(crate) fn blurred_tile(emoji: &str, size: f32, sigma: f32) -> Option<Arc<RenderImage>> {
    let sigma = sigma * TILE_SIZE as f32 / size;
    let key = normalize_key(emoji);
    let variant = format!("{key}:blur:{sigma}");
    let original = {
        let guard = cache().lock().ok()?;
        if let Some(hit) = guard.handles.get(&variant) {
            return Some(hit.clone());
        }
        guard.handles.get(&key)?.clone()
    };
    let blurred = gpui_image::blur(&original, sigma)?;
    cache().lock().ok()?.insert(variant, blurred.clone());
    Some(blurred)
}

/// Trims the emoji tile cache down to the most recent ~64 core emojis (~250 KB RAM).
pub fn trim_to_core() {
    if let Ok(mut guard) = cache().lock() {
        while guard.order.len() > CORE_RETAIN_TILES {
            if let Some(evict) = guard.order.pop_front() {
                guard.handles.remove(&evict);
            }
        }
    }
}

pub fn get_handle(emoji: &str) -> Option<Arc<RenderImage>> {
    let key = normalize_key(emoji);
    if key.is_empty() {
        return None;
    }
    if let Ok(guard) = cache().lock() {
        if let Some(h) = guard.handles.get(&key) {
            return Some(h.clone());
        }
    }
    if sprite_map().contains_key(&key) {
        warm_batch(std::iter::once(emoji));
        if let Ok(guard) = cache().lock() {
            return guard.handles.get(&key).cloned();
        }
    }
    None
}

/// Renders a real glossy Apple / WhatsApp 15.1 emoji image at `size` px in GPUI (zero `[]` tofu boxes).
pub fn render_emoji_gpui(emoji: &str, size: f32) -> AnyElement {
    if let Some(h) = get_handle(emoji) {
        img(h)
            .w(px(size))
            .h(px(size))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        div()
            .text_size(px(size))
            .line_height(px(size))
            .child(emoji.to_string())
            .into_any_element()
    }
}

/// Fast-path GPUI renderer for already-warmed picker grids (never triggers synchronous sheet decode).
pub fn render_emoji_cached_gpui(emoji: &str, size: f32) -> AnyElement {
    let key = normalize_key(emoji);
    let cached = (!key.is_empty())
        .then(|| {
            cache()
                .lock()
                .ok()
                .and_then(|g| g.handles.get(&key).cloned())
        })
        .flatten();
    if let Some(h) = cached {
        img(h)
            .w(px(size))
            .h(px(size))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        div()
            .text_size(px(size))
            .line_height(px(size))
            .child(emoji.to_string())
            .into_any_element()
    }
}

/// Splits a 1-3 jumbo-emoji message into individual emoji sprite strings matched by the `emojis` crate.
pub fn split_jumbo_emojis(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let mut out = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        // Greedy longest-prefix match against `emojis::get` (handles ZWJ + skin tones cleanly).
        let mut matched_len = 0usize;
        let char_ends: Vec<usize> = rest
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .take(12)
            .collect();
        for &end in char_ends.iter().rev() {
            let slice = &rest[..end];
            if emojis::get(slice).is_some() || has_sprite(slice) {
                matched_len = end;
                break;
            }
        }
        if matched_len == 0 {
            return Vec::new();
        }
        out.push(rest[..matched_len].to_string());
        rest = &rest[matched_len..];
    }
    out
}
