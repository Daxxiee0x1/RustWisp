//! Document geometry at 96 logical pixels per inch, before fitting to the window.
#[derive(Clone, Copy, Debug)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Default for Paper {
    fn default() -> Self {
        Self {
            width: 210. * 96. / 25.4,
            height: 297. * 96. / 25.4,
            left: 96.,
            right: 96.,
            top: 96.,
            bottom: 96.,
        }
    }
}

impl Paper {
    pub fn from_section(section: roxmltree::Node<'_, '_>) -> Self {
        let mut page = Self::default();
        for node in section.children().filter(|n| n.is_element()) {
            let attr = |key: &str| node.attributes().find(|a| a.name() == key).map(|a| a.value());
            let twips = |key: &str| {
                attr(key)
                    .and_then(|v| v.parse::<i32>().ok())
                    .map(|v| v.unsigned_abs() as f32 / 15.)
            };
            match node.tag_name().name() {
                "pgSz" => {
                    if let (Some(w), Some(h)) = (twips("w"), twips("h"))
                        && (144.0..=4096.).contains(&w)
                        && (144.0..=4096.).contains(&h)
                    {
                        page.width = w;
                        page.height = h;
                    }
                    if attr("orient") == Some("landscape") && page.width < page.height {
                        std::mem::swap(&mut page.width, &mut page.height);
                    }
                }
                "pgMar" => {
                    page.left = twips("left").unwrap_or(page.left) + twips("gutter").unwrap_or(0.);
                    page.right = twips("right").unwrap_or(page.right);
                    page.top = twips("top").unwrap_or(page.top);
                    page.bottom = twips("bottom").unwrap_or(page.bottom);
                }
                _ => {}
            }
        }
        if page.left + page.right > page.width - 72. {
            page.left = page.width * 0.12;
            page.right = page.left;
        }
        if page.top + page.bottom > page.height - 72. {
            page.top = page.height * 0.1;
            page.bottom = page.top;
        }
        page
    }

    pub fn fit(self, available: f32, zoom_pct: u16) -> (Self, f32) {
        let scale = (available / self.width).clamp(0.4, 1.) * zoom_pct.clamp(50, 200) as f32 / 100.;
        (
            Self {
                width: self.width * scale,
                height: self.height * scale,
                left: self.left * scale,
                right: self.right * scale,
                top: self.top * scale,
                bottom: self.bottom * scale,
            },
            scale,
        )
    }

    pub fn content_width(self) -> f32 {
        self.width - self.left - self.right
    }

    pub fn content_height(self) -> f32 {
        self.height - self.top - self.bottom
    }
}

/// Start a fresh page when the entire block fits there, splitting only oversized blocks.
pub fn lines_that_fit(lines: usize, line_height: f32, padding: f32, free: f32, full: f32) -> usize {
    let capacity = |height: f32| ((height - padding) / line_height).floor() as usize;
    if lines <= capacity(free) {
        lines
    } else if free < full && lines <= capacity(full) {
        0
    } else if free >= full {
        capacity(full).max(1).min(lines)
    } else {
        capacity(free)
    }
}

pub fn photo_box(
    metadata: Option<(u32, u32)>,
    decoded: Option<(u32, u32)>,
    thumbnail: Option<(u32, u32)>,
    max_width: f32,
) -> (f32, f32) {
    let valid = |&(w, h): &(u32, u32)| w != 0 && h != 0;
    let full_size = decoded.filter(valid).or_else(|| metadata.filter(valid));
    let Some((width, height)) = full_size.or_else(|| thumbnail.filter(valid)) else {
        return (max_width.min(270.), 200.);
    };
    let (w, h) = (width as f32, height as f32);
    let fit = (max_width / w).min(290. / h);
    let scale = if full_size.is_some() { fit.min(1.) } else { fit };
    // Narrow shots need a minimum frame width for the timestamp, not a wider bitmap.
    ((w * scale).max(112.).min(max_width), (h * scale).max(1.))
}

#[derive(Clone, Copy, Debug)]
pub struct PhotoView {
    pub zoom: f32,
    pub offset: [f32; 2],
}

impl Default for PhotoView {
    fn default() -> Self {
        Self { zoom: 1., offset: [0.; 2] }
    }
}

impl PhotoView {
    pub fn wheel(&mut self, delta: f32, anchor: [f32; 2], viewport: [f32; 2], fitted: [f32; 2]) {
        if !delta.is_finite() || delta == 0. {
            return;
        }
        self.constrain(viewport, fitted);
        self.zoom_to(
            self.zoom * 1.2_f32.powf((delta / 40.).clamp(-2., 2.)),
            anchor,
        );
        self.constrain(viewport, fitted);
    }

    /// Anchor is the pointer relative to the centre of the viewport.
    pub fn zoom_to(&mut self, zoom: f32, anchor: [f32; 2]) {
        let zoom = zoom.clamp(0.5, 4.);
        let ratio = zoom / self.zoom;
        for (offset, at) in self.offset.iter_mut().zip(anchor) {
            *offset = if zoom <= 1. { 0. } else { at + (*offset - at) * ratio };
        }
        self.zoom = zoom;
    }

    pub fn constrain(&mut self, viewport: [f32; 2], fitted: [f32; 2]) {
        for axis in 0..2 {
            let limit = ((fitted[axis] * self.zoom - viewport[axis]) * 0.5).max(0.);
            self.offset[axis] = self.offset[axis].clamp(-limit, limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(xml: &str) -> Paper {
        Paper::from_section(roxmltree::Document::parse(xml).unwrap().root_element())
    }

    #[test]
    fn cached_photos_supersede_missing_or_incorrect_message_dimensions() {
        assert_eq!(photo_box(None, Some((800, 800)), None, 310.), (290., 290.));
        assert_eq!(
            photo_box(Some((270, 200)), Some((800, 1600)), None, 310.),
            (145., 290.)
        );
        assert_eq!(photo_box(Some((0, 0)), None, Some((60, 120)), 310.), (145., 290.));
        assert_eq!(photo_box(Some((1920, 960)), None, None, 240.), (240., 120.));
        assert_eq!(photo_box(None, Some((100, 2900)), None, 310.), (112., 290.));
    }

    #[test]
    fn missing_geometry_uses_a4_and_scales_margins_with_paper() {
        let paper = parse("<sectPr/>");
        assert!((paper.height / paper.width - 297. / 210.).abs() < 0.001);
        let (fit, scale) = paper.fit(640., 100);
        assert!((fit.width - 640.).abs() < 0.01);
        assert_eq!(fit.top, 96. * scale);
        assert!((fit.content_width() - paper.content_width() * scale).abs() < 0.01);
        let (zoomed, _) = paper.fit(640., 150);
        assert!((zoomed.height - fit.height * 1.5).abs() < 0.01);
        assert!((zoomed.left - fit.left * 1.5).abs() < 0.01);
    }

    #[test]
    fn docx_dimensions_and_asymmetric_margins_are_in_twips() {
        let p = parse(r#"<w:sectPr xmlns:w="word">
            <w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>
            <w:pgMar w:top="720" w:right="1440" w:bottom="900" w:left="1080" w:gutter="180"/>
        </w:sectPr>"#);
        assert_eq!((p.width, p.height), (1056., 816.));
        assert_eq!((p.top, p.right, p.bottom, p.left), (48., 96., 60., 84.));
        let p = parse(r#"<sectPr><pgMar left="9999999"/><pgSz orient="landscape"/></sectPr>"#);
        assert!(p.width > p.height && p.content_width() > 72.);
    }

    #[test]
    fn page_flow_preserves_rows_and_splits_long_content() {
        assert_eq!(lines_that_fit(3, 20., 12., 72., 800.), 3);
        assert_eq!(lines_that_fit(3, 20., 12., 71., 800.), 0);
        assert_eq!(lines_that_fit(50, 20., 12., 800., 800.), 39);
        assert_eq!(lines_that_fit(50, 20., 12., 5., 800.), 0);
    }

    #[test]
    fn wheel_zoom_anchors_at_cursor_and_pan_cannot_lose_the_image() {
        let mut photo = PhotoView::default();
        photo.wheel(40., [100., 0.], [1000., 800.], [1000., 800.]);
        assert!((photo.zoom - 1.2).abs() < 0.001);
        assert!((photo.offset[0] + 20.).abs() < 0.001);
        photo.wheel(-40., [100., 0.], [1000., 800.], [1000., 800.]);
        assert!((photo.zoom - 1.).abs() < 0.001);
        assert_eq!(photo.offset, [0.; 2]);
        photo.zoom_to(2., [100., -25.]);
        assert_eq!(photo.offset, [-100., 25.]);
        photo.constrain([1200., 800.], [400., 800.]);
        assert_eq!(photo.offset, [0., 25.]);
        photo.zoom_to(9., [0.; 2]);
        photo.offset = [5000., -5000.];
        photo.constrain([1200., 800.], [400., 800.]);
        assert_eq!(photo.zoom, 4.);
        assert_eq!(photo.offset, [200., -1200.]);
        photo.zoom_to(0., [90., 30.]);
        assert_eq!(photo.zoom, 0.5);
        assert_eq!(photo.offset, [0.; 2]);
    }
}
