//! Run the actual storage, formatting and cache tests without the GPUI/VoIP stack.
#![allow(dead_code)]

#[path = "../../src/accounts.rs"]
mod accounts;
#[cfg(test)]
#[path = "../../src/benchmarks.rs"]
mod benchmarks;
#[path = "../../src/chat_settings.rs"]
mod chat_settings;
#[path = "../../src/formatting.rs"]
mod formatting;
#[path = "../../src/image_editor.rs"]
mod image_editor;
#[path = "../../src/media_cache.rs"]
mod media_cache;
#[path = "../../src/memory.rs"]
mod memory;
#[path = "../../src/message_text.rs"]
mod message_text;
#[path = "../../src/preview_layout.rs"]
mod preview_layout;
#[path = "../../src/profile.rs"]
mod profile;
#[path = "../../src/runtime.rs"]
mod runtime;
#[path = "../../src/status.rs"]
mod status;
#[path = "../../src/store/mod.rs"]
mod store;
#[path = "../../src/types.rs"]
mod types;

#[path = "../../src/sticker.rs"]
mod sticker;

#[cfg(test)]
#[path = "../../src"]
mod native {
    pub mod file_preview;
}

// Exercise the native decoders without a GPU. Only the final GPU upload is replaced.
#[cfg(test)]
mod gpui_image {
    use std::sync::Arc;
    pub type RenderImage = image::RgbaImage;
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Arc<RenderImage>> {
        Some(Arc::new(RenderImage::from_raw(width, height, rgba)?))
    }
    pub fn circular_avatar_from_bytes(bytes: &[u8], size: u32) -> Option<Arc<RenderImage>> {
        let (w, h, data) = crate::media_cache::circular_avatar_rgba(bytes, size)?;
        from_rgba(w, h, data)
    }
}
