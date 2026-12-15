use super::*;
use hayro::hayro_interpret::{self as hi, font::GlyphRun, hayro_cmap::BfString, kurbo};
use hayro::hayro_syntax::Pdf;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tile {
    pub index: usize,
    pub thumbnail: bool,
}

#[derive(Clone)]
pub struct Document {
    pub bytes: Arc<Vec<u8>>,
    pub dimensions: Vec<(f32, f32)>,
    pub tiles: HashMap<Tile, Result<Arc<RenderImage>, String>>,
    pub rendering: bool,
    pub indexing: bool,
    pub index: Option<Vec<String>>,
}

impl Document {
    pub fn visible_pages(&self, query: &str) -> Vec<usize> {
        let query = query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        (0..self.dimensions.len())
            .filter(|&i| {
                query.is_empty()
                    || self
                        .index
                        .as_ref()
                        .is_some_and(|pages| pages.get(i).is_some_and(|s| s.contains(&query)))
            })
            .collect()
    }
}

pub fn open(path: &Path, file_size: u64) -> anyhow::Result<Document> {
    anyhow::ensure!(
        file_size <= MAX_PDF_BYTES,
        "PDF exceeds 64 MB preview limit."
    );
    let bytes = Arc::new(std::fs::read(path)?);
    let pdf = Pdf::new(bytes.clone()).map_err(|e| anyhow::anyhow!("Cannot read PDF: {e:?}"))?;
    let dimensions: Vec<_> = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
    anyhow::ensure!(!dimensions.is_empty(), "No pages found.");
    Ok(Document {
        bytes,
        dimensions,
        tiles: HashMap::new(),
        rendering: false,
        indexing: false,
        index: None,
    })
}

pub fn render(bytes: Arc<Vec<u8>>, tile: Tile) -> Result<Arc<RenderImage>, String> {
    let pdf = Pdf::new(bytes).map_err(|e| format!("PDF error: {e:?}"))?;
    let page = &pdf.pages()[tile.index];
    let (w, h) = page.render_dimensions();
    if !w.is_finite() || !h.is_finite() || w < 1. || h < 1. {
        return Err("Invalid page size".into());
    }
    let scale = if tile.thumbnail { 160. } else { 1800. } / w.max(h);
    let settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &hi::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &settings,
    );
    gpui_image::from_rgba(
        pixmap.width().into(),
        pixmap.height().into(),
        pixmap.data_as_u8_slice().to_vec(),
    )
    .ok_or_else(|| "Could not display page".to_owned())
}

// The interpreter resolves font encodings and ToUnicode maps. Never search compressed PDF bytes.
#[derive(Default)]
struct TextLayer {
    text: String,
    last_y: Option<f64>,
}
impl hi::Device<'_> for TextLayer {
    fn draw_glyph_run(
        &mut self,
        run: &GlyphRun<'_, '_>,
        props: hi::DrawProps<'_>,
        _: &hi::DrawMode,
    ) {
        for glyph in run.glyphs() {
            if self.text.len() >= 64 * 1024 {
                break;
            }
            let y = (props.transform * glyph.transform() * kurbo::Point::ZERO).y;
            if self.last_y.is_some_and(|prev| (prev - y).abs() > 3.) {
                self.text.push(' ');
            }
            self.last_y = Some(y);
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.text.push(c),
                Some(BfString::String(s)) => self.text.push_str(&s),
                None => self.text.push(' '),
            }
        }
    }
    fn draw_path(&mut self, _: &kurbo::BezPath, _: hi::DrawProps<'_>, _: &hi::DrawMode) {}
    fn push_clip_path(&mut self, _: &hi::ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<hi::SoftMask<'_>>,
        _: hi::BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_transparency_group(&mut self) {}
    fn draw_image(&mut self, _: hi::Image<'_, '_>, _: hi::ImageDrawProps<'_>) {}
}

pub fn text_index(bytes: Arc<Vec<u8>>) -> Vec<String> {
    let Ok(pdf) = Pdf::new(bytes) else {
        return vec![];
    };
    let mut budget = 16 * 1024 * 1024usize;
    let cache = hi::InterpreterCache::new();
    let mut index = Vec::new();
    for page in pdf.pages().iter() {
        if budget == 0 {
            break;
        }
        let (w, h) = page.render_dimensions();
        let mut context = hi::Context::new(
            kurbo::Affine::IDENTITY,
            kurbo::Rect::new(0., 0., w.into(), h.into()),
            &cache,
            pdf.xref(),
            hi::InterpreterSettings::default(),
        );
        let mut layer = TextLayer::default();
        hi::interpret_page(page, &mut context, &mut layer);
        let text = layer
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        budget = budget.saturating_sub(text.len());
        index.push(text);
    }
    index
}
