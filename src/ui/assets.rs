//! Embedded GPUI `AssetSource` for RustWisp's compiled-in WDS SVG icons and logo PNG.

use crate::ui::icons;
use anyhow::Result;
use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

const APP_LOGO_PNG: &[u8] = include_bytes!("../../assets/rustwisp.png");

pub struct RustWispAssets;

impl AssetSource for RustWispAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "assets/rustwisp.png" {
            return Ok(Some(Cow::Borrowed(APP_LOGO_PNG)));
        }
        if let Some(svg_bytes) = icons::lookup(path) {
            return Ok(Some(Cow::Borrowed(svg_bytes)));
        }
        if std::path::Path::new(path).exists() {
            return Ok(Some(Cow::Owned(std::fs::read(path)?)));
        }
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
