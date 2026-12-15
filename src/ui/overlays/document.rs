use super::*;
use crate::file_preview::{
    DocParagraph,
    package::Picture,
    paper::{Section, page_label},
};
use crate::preview_layout::{Paper, lines_that_fit};
use crate::ui::theme::system_font_family;
use gpui::{App, Bounds, ContentMask, Pixels, TextAlign, WrappedLine, canvas, point, size};
use std::rc::Rc;

struct Cell {
    lines: Vec<WrappedLine>,
    x: f32,
    width: f32,
    fill: Option<u32>,
    continuation: bool,
    continues: bool,
}

struct Row {
    cells: Vec<Cell>,
    picture: Option<Picture>,
    indent: f32,
    leading: f32,
    padding: f32,
    align: TextAlign,
    rule: bool,
}

struct Fragment {
    row: Rc<Row>,
    y: f32,
    skip: usize,
    height: f32,
}

struct Page {
    paper: Paper,
    used: f32,
    fragments: Vec<Fragment>,
    section: Rc<Section>,
}

impl Page {
    fn new(paper: Paper, section: Rc<Section>) -> Self {
        Self {
            paper,
            section,
            used: 0.,
            fragments: Vec::new(),
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        for part in &self.fragments {
            let row = &part.row;
            let y = bounds.top() + px(self.paper.top + part.y);
            if let Some(pic) = &row.picture {
                let x = bounds.left() + px(self.paper.left + row.indent);
                let rect = Bounds::new(point(x, y), size(px(pic.width), px(pic.height)));
                if window.content_mask().bounds.intersects(&rect) {
                    let _ =
                        window.paint_image(rect, Default::default(), pic.image.clone(), 0, false);
                }
                continue;
            }
            for cell in &row.cells {
                let x = bounds.left() + px(self.paper.left + row.indent + cell.x);
                let cell_bounds = Bounds::new(point(x, y), size(px(cell.width), px(part.height)));
                if !window.content_mask().bounds.intersects(&cell_bounds) {
                    continue;
                }
                if row.padding > 0. {
                    if let Some(fill) = cell.fill {
                        window.paint_quad(gpui::fill(cell_bounds, rgb(fill)));
                    }
                    let mut border =
                        gpui::outline(cell_bounds, rgb(0xCBD5E1), gpui::BorderStyle::Solid);
                    if cell.continuation {
                        border.border_widths.top = px(0.);
                    }
                    if cell.continues {
                        border.border_widths.bottom = px(0.);
                    }
                    window.paint_quad(border);
                }
                let pad = px(row.padding);
                let clip = Bounds::new(
                    point(x + pad, y + pad),
                    size(px(cell.width) - pad * 2., px(part.height) - pad * 2.),
                );
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    let mut origin = clip.origin;
                    origin.y -= px(part.skip as f32 * row.leading);
                    for line in &cell.lines {
                        let height = line.size(px(row.leading)).height;
                        if origin.y >= clip.bottom() {
                            break;
                        }
                        if origin.y + height > clip.top() {
                            let _ = line.paint(
                                origin,
                                px(row.leading),
                                row.align,
                                Some(clip),
                                window,
                                cx,
                            );
                        }
                        origin.y += height;
                    }
                });
                if row.rule {
                    window.paint_quad(gpui::fill(
                        Bounds::new(point(x, cell_bounds.bottom()), size(px(cell.width), px(1.))),
                        rgb(0xD8DEE2),
                    ));
                }
            }
        }
    }
}

fn wrap(
    window: &Window,
    text: String,
    width: f32,
    font_size: f32,
    paragraph: &DocParagraph,
) -> Vec<WrappedLine> {
    let mut style = window.text_style();
    style.color = rgb(0x111B21).into();
    style.font_family = paragraph
        .family
        .clone()
        .unwrap_or_else(|| {
            if paragraph.monospace {
                super::reading::mono()
            } else {
                system_font_family()
            }
            .to_string()
        })
        .into();
    if paragraph.bold {
        style.font_weight = gpui::FontWeight::BOLD;
    }
    if paragraph.italic {
        style.font_style = gpui::FontStyle::Italic;
    }
    let run = style.to_run(text.len());
    window
        .text_system()
        .shape_text(
            text.into(),
            px(font_size),
            &[run],
            Some(px(width.max(1.))),
            None,
        )
        .unwrap_or_default()
        .into_vec()
}

fn section_pages(
    window: &Window,
    blocks: &[DocBlock],
    section: Rc<Section>,
    available: f32,
    zoom_pct: u16,
    query: &str,
    pages: &mut Vec<Rc<Page>>,
) {
    let (paper, scale) = section.paper.fit(available, zoom_pct);
    let mut page = Page::new(paper, section.clone());
    let mut push = |page: &mut Page, row: Row| {
        let row = Rc::new(row);
        let count = row
            .cells
            .iter()
            .map(|cell| {
                cell.lines
                    .iter()
                    .map(|line| line.wrap_boundaries().len() + 1)
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0)
            .max(1);
        let mut skip = 0;
        while skip < count {
            let lines = lines_that_fit(
                count - skip,
                row.leading,
                row.padding * 2.,
                paper.content_height() - page.used,
                paper.content_height(),
            );
            if lines == 0 {
                pages.push(Rc::new(std::mem::replace(
                    page,
                    Page::new(paper, section.clone()),
                )));
                continue;
            }
            let height = lines as f32 * row.leading + row.padding * 2.;
            page.fragments.push(Fragment {
                row: row.clone(),
                y: page.used,
                skip,
                height,
            });
            page.used += height;
            skip += lines;
        }
        if row.padding == 0. {
            page.used += 7. * scale;
        }
    };
    let width = paper.content_width();
    for block in blocks {
        match block {
            DocBlock::Paragraph(p) => {
                if !query.is_empty() && !p.text.to_lowercase().contains(query) {
                    continue;
                }
                let text = match &p.list_marker {
                    Some(marker) => format!("{marker} {}", p.text),
                    None => p.text.clone(),
                };
                let indent = (p.indent_px * scale).min(width * 0.8);
                let font = p.font_size * scale;
                push(
                    &mut page,
                    Row {
                        cells: vec![Cell {
                            lines: wrap(window, text, width - indent, font, p),
                            x: 0.,
                            width: width - indent,
                            fill: None,
                            continuation: false,
                            continues: false,
                        }],
                        picture: None,
                        indent,
                        leading: font * 1.45,
                        padding: 0.,
                        align: match p.align {
                            DocAlign::Left => TextAlign::Left,
                            DocAlign::Center => TextAlign::Center,
                            DocAlign::Right => TextAlign::Right,
                        },
                        rule: p.bottom_rule,
                    },
                );
            }
            DocBlock::Image(image) if query.is_empty() => {
                let factor = scale
                    .min(width / image.width)
                    .min(paper.content_height() / image.height);
                let mut pic = image.clone();
                pic.width *= factor;
                pic.height *= factor;
                push(
                    &mut page,
                    Row {
                        cells: vec![],
                        indent: (width - pic.width) / 2.,
                        leading: pic.height,
                        padding: 0.,
                        align: TextAlign::Center,
                        rule: false,
                        picture: Some(pic),
                    },
                );
            }
            DocBlock::Table { rows, widths } => {
                let total: f32 = widths.iter().sum();
                let mut x = vec![0.];
                for w in widths {
                    x.push(x.last().copied().unwrap() + width * w / total);
                }
                for (i, row) in rows.iter().enumerate() {
                    if row.is_empty()
                        || !query.is_empty()
                            && !row
                                .iter()
                                .flat_map(|c| &c.content)
                                .any(|p| p.text.to_lowercase().contains(query))
                    {
                        continue;
                    }
                    let pad = (5. * scale).min(
                        widths.iter().copied().fold(f32::INFINITY, f32::min) * width / total / 4.,
                    );
                    let mut leading = 16. * scale;
                    let mut cells = vec![];
                    for cell in row {
                        let left = x[cell.start];
                        let cell_width = x[cell.start + cell.span] - left;
                        let mut lines = vec![];
                        for p in &cell.content {
                            leading = leading.max(p.font_size * 1.35 * scale);
                            lines.extend(wrap(
                                window,
                                p.text.clone(),
                                cell_width - 2. * pad,
                                p.font_size * scale,
                                p,
                            ));
                        }
                        let continues = rows.get(i + 1).is_some_and(|next| {
                            next.iter().any(|c| c.continuation && c.start == cell.start)
                        });
                        cells.push(Cell {
                            lines,
                            x: left,
                            width: cell_width,
                            fill: cell.fill,
                            continuation: cell.continuation,
                            continues,
                        });
                    }
                    push(
                        &mut page,
                        Row {
                            cells,
                            indent: 0.,
                            leading,
                            padding: pad,
                            align: TextAlign::Left,
                            rule: false,
                            picture: None,
                        },
                    );
                }
                page.used += 7. * scale;
            }
            DocBlock::PageBreak if query.is_empty() && !page.fragments.is_empty() => {
                page.used = paper.content_height();
            }
            _ => {}
        }
    }
    if !page.fragments.is_empty() {
        pages.push(Rc::new(page));
    }
}

pub(super) fn render(
    blocks: &[DocBlock],
    query: &str,
    zoom_pct: u16,
    pal: Palette,
    window: &mut Window,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let available = (f32::from(window.viewport_size().width) - 48.)
        .max(1.)
        .floor();
    // Cache the shaped text for this open document, not a bitmap of every page.
    let id = SharedString::from(format!("doc-pages-{available}-{zoom_pct}-{query}"));
    let layout = window.use_keyed_state(id, cx, |window, _| {
        let mut pages = Vec::new();
        for section in blocks.split_inclusive(|b| matches!(b, DocBlock::SectionEnd(_))) {
            let setup = Rc::new(match section.last() {
                Some(DocBlock::SectionEnd(setup)) => setup.clone(),
                _ => Section::default(),
            });
            section_pages(
                window, section, setup, available, zoom_pct, query, &mut pages,
            );
        }
        pages
    });
    let pages = layout.read(cx);
    let count = pages.len();
    let width = pages
        .iter()
        .map(|p| p.paper.width)
        .fold(available, f32::max);
    let mut stack = div()
        .flex()
        .flex_col()
        .items_center()
        .flex_shrink_0()
        .w(px(width + 40.))
        .min_w_full()
        .py(px(20.))
        .gap(px(18.));
    if pages.is_empty() {
        stack = stack.child(div().text_color(rgb(0xffffff)).child("No matching text"));
    }
    for (index, page) in pages.iter().enumerate() {
        let page = page.clone();
        let margin = |template: &str, top: bool| {
            let height = if top {
                page.paper.top
            } else {
                page.paper.bottom
            };
            let font = 12. * page.paper.width / page.section.paper.width;
            div()
                .absolute()
                .left(px(page.paper.left))
                .w(px(page.paper.content_width()))
                .h(px(height))
                .overflow_hidden()
                .when(top, |d| d.top(px(0.)))
                .when(!top, |d| d.bottom(px(0.)))
                .flex()
                .flex_col()
                .justify_center()
                .text_color(rgb(0x50606b))
                .text_size(px(font))
                .line_height(px(font * 1.25))
                .child(page_label(template, index + 1, count))
        };
        stack = stack
            .child(
                div()
                    .w(px(page.paper.width))
                    .h(px(page.paper.height))
                    .flex_shrink_0()
                    .min_h(px(page.paper.height))
                    .bg(rgb(0xffffff))
                    .shadow_md()
                    .relative()
                    .overflow_hidden()
                    .child(margin(&page.section.header, true))
                    .child(margin(&page.section.footer, false))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                page.paint(bounds, window, cx);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xc7ced2))
                    .child(format!("Page {} of {count}", index + 1)),
            );
    }
    let viewport = crate::ui::scrollbar::document(
        SharedString::from(format!("fp-rich-scroll-{query}")),
        stack,
        pal,
        window,
        cx,
    );
    let mut toolbar = div()
        .flex()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .gap(px(8.))
        .pt(px(10.));
    for (id, label, zoom) in [
        (
            "doc-smaller",
            "−".to_owned(),
            zoom_pct.saturating_sub(25).max(50),
        ),
        ("doc-fit", format!("{zoom_pct}%"), 100),
        ("doc-larger", "+".to_owned(), (zoom_pct + 25).min(200)),
    ] {
        toolbar = toolbar.child(subtle_btn(
            id,
            &label,
            pal,
            cx.listener(move |app, _, _, cx| {
                if let Some(fp) = app.file_preview.as_mut() {
                    fp.zoom_pct = zoom;
                    cx.notify();
                }
            }),
        ));
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .child(toolbar)
        .child(viewport)
        .into_any_element()
}
