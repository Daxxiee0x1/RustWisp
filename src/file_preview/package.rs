//! Bounded, in-memory access to parts shared by OOXML, ODF and EPUB. No network or filesystem relationships.
use super::*;
use roxmltree::Node;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

pub struct Package {
    zip: zip::ZipArchive<Cursor<Vec<u8>>>,
    remaining: usize,
    pixels: usize,
    images: HashMap<String, Picture>,
}

pub fn resolve(part: &str, target: &str) -> Option<String> {
    if target.contains([':', '\\']) || target.is_empty() {
        return None;
    }
    let mut dirs: Vec<_> = part.split('/').collect();
    dirs.pop();
    if target.starts_with('/') {
        dirs.clear();
    }
    for segment in target.split('#').next()?.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                dirs.pop()?;
            }
            s => dirs.push(s),
        }
    }
    Some(dirs.join("/").replace("%20", " "))
}

pub fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
pub fn num(node: Node<'_, '_>, name: &str) -> Option<f32> {
    attr(node, name)?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}
pub fn child<'a, 'b>(node: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|n| n.tag_name().name() == tag)
}
pub fn find<'a, 'b>(node: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    node.descendants().find(|n| n.tag_name().name() == tag)
}
pub fn color(hex: &str) -> Option<u32> {
    let hex = hex.trim_start_matches('#');
    if !matches!(hex.len(), 6 | 8) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|v| v & 0xffffff)
}
impl Package {
    pub fn new(path: &Path, file_size: u64) -> anyhow::Result<Self> {
        let bytes = read_zip_bytes(path, file_size).map_err(anyhow::Error::msg)?;
        Ok(Self {
            zip: zip::ZipArchive::new(Cursor::new(bytes))?,
            remaining: 48 << 20,
            pixels: 12_000_000,
            images: HashMap::new(),
        })
    }
    pub fn paths(&self, prefix: &str, suffix: &str) -> Vec<String> {
        let mut names: Vec<_> = self
            .zip
            .file_names()
            .filter(|s| s.starts_with(prefix) && s.ends_with(suffix))
            .map(str::to_owned)
            .take(1000)
            .collect();
        names.sort_by_key(|s| {
            s[prefix.len()..]
                .trim_end_matches(suffix)
                .parse::<u32>()
                .unwrap_or(u32::MAX)
        });
        names
    }
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let file = self.zip.by_name(path).ok()?;
        let size = usize::try_from(file.size()).ok()?;
        if size > self.remaining.min(12 << 20) {
            return None;
        }
        self.remaining -= size;
        let mut bytes = Vec::with_capacity(size);
        file.take(size as u64 + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() == size).then_some(bytes)
    }
    pub fn xml(&mut self, path: &str) -> String {
        self.read(path)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
    }
    pub fn rels(&mut self, part: &str) -> HashMap<String, String> {
        let (dir, filename) = part.rsplit_once('/').unwrap_or(("", part));
        let xml = self.xml(&format!("{dir}/_rels/{filename}.rels"));
        let mut rels = HashMap::new();
        if let Ok(doc) = roxmltree::Document::parse(&xml) {
            for n in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
                if n.attribute("TargetMode") != Some("External")
                    && let Some(id) = n.attribute("Id")
                    && let Some(path) = n.attribute("Target").and_then(|s| resolve(part, s))
                {
                    rels.insert(id.to_owned(), path);
                }
            }
        }
        rels
    }
    pub fn picture(&mut self, part: &str) -> Option<Picture> {
        if let Some(pic) = self.images.get(part) {
            return Some(pic.clone());
        }
        if self.pixels < 1024 {
            return None;
        }
        let data = self.read(part)?;
        let decoded = crate::media_cache::decode_preview(Cursor::new(data), 64 << 20)?;
        let edge = (self.pixels as f32).sqrt().min(1600.) as u32;
        let decoded = if decoded.width().max(decoded.height()) > edge {
            decoded.thumbnail(edge, edge)
        } else {
            decoded
        };
        let (w, h) = (decoded.width(), decoded.height());
        self.pixels -= (w * h) as usize;
        let pic = Picture {
            image: gpui_image::from_rgba(w, h, decoded.into_rgba8().into_raw())?,
            width: w as f32,
            height: h as f32,
        };
        self.images.insert(part.to_owned(), pic.clone());
        Some(pic)
    }
}
