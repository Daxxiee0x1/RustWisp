use super::*;
use crate::file_preview::pdf::{self, Document, Tile};
use std::sync::Arc;

fn current<'a>(app: &'a mut WaGpuiApp, bytes: &Arc<Vec<u8>>) -> Option<&'a mut Document> {
    match &mut app.file_preview.as_mut()?.content {
        FilePreviewContent::Pdf(doc) if Arc::ptr_eq(&doc.bytes, bytes) => Some(doc),
        _ => None,
    }
}

// Schedule only the next missing tile. Re-evaluate the viewport after each completion
// so a long scroll cannot queue hundreds of stale page renders.
fn schedule(
    doc: &Document,
    wanted: Vec<Tile>,
    search: bool,
    window: &Window,
    cx: &mut Context<WaGpuiApp>,
) {
    if search && !doc.indexing && doc.index.is_none() {
        let bytes = doc.bytes.clone();
        cx.defer_in(window, move |app, _, cx| {
            let Some(doc) = current(app, &bytes) else {
                return;
            };
            if doc.indexing || doc.index.is_some() {
                return;
            }
            doc.indexing = true;
            let input = bytes.clone();
            cx.spawn(async move |weak, cx| {
                let index = cx
                    .background_executor()
                    .spawn(async move { pdf::text_index(input) })
                    .await;
                let _ = weak.update(cx, |app, cx| {
                    if let Some(doc) = current(app, &bytes) {
                        doc.index = Some(index);
                        doc.indexing = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }
    if doc.rendering || wanted.iter().all(|t| doc.tiles.contains_key(t)) {
        return;
    }
    let bytes = doc.bytes.clone();
    cx.defer_in(window, move |app, window, cx| {
        let Some(doc) = current(app, &bytes) else {
            return;
        };
        if doc.rendering {
            return;
        }
        let Some(&tile) = wanted.iter().find(|t| !doc.tiles.contains_key(t)) else {
            return;
        };
        doc.tiles.retain(|key, value| {
            let keep = wanted.contains(key);
            if !keep && let Ok(image) = value {
                let _ = window.drop_image(image.clone());
            }
            keep
        });
        doc.rendering = true;
        let input = bytes.clone();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { pdf::render(input, tile) })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if let Some(doc) = current(app, &bytes) {
                    doc.tiles.insert(tile, result);
                    doc.rendering = false;
                    cx.notify();
                }
            });
        })
        .detach();
    });
}

pub(super) fn render(
    app: &WaGpuiApp,
    doc: &Document,
    query: &str,
    pal: Palette,
    window: &Window,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let zoom = app.file_preview.as_ref().unwrap().zoom_pct;
    let pages = doc.visible_pages(query);
    let top = app.pdf_scroll.top_item().min(pages.len().saturating_sub(1));
    let thumb_top = app.pdf_thumbs.top_item().min(pages.len().saturating_sub(1));
    let mut wanted = Vec::new();
    for (thumbnail, start, count) in [(false, top, 5), (true, thumb_top, 24)] {
        wanted.extend(
            pages
                .iter()
                .skip(start)
                .take(count)
                .map(|&index| Tile { index, thumbnail }),
        );
    }
    schedule(doc, wanted, !query.is_empty(), window, cx);
    let mut toolbar = div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .py(px(8.))
        .bg(pal.bg_chrome)
        .child(subtle_btn(
            "pdf-prev",
            "Prev",
            pal,
            cx.listener(|app, _, _, cx| app.step_pdf_preview(-1, cx)),
        ))
        .child(
            div()
                .text_size(px(13.))
                .text_color(pal.text_primary)
                .child(format!(
                    "Page {} / {}",
                    pages.get(top).map_or(0, |i| i + 1),
                    doc.dimensions.len()
                )),
        )
        .child(subtle_btn(
            "pdf-next",
            "Next",
            pal,
            cx.listener(|app, _, _, cx| app.step_pdf_preview(1, cx)),
        ));
    for (id, label, delta) in [("out", "−", -25), ("fit", "Fit width", 0), ("in", "+", 25)] {
        toolbar = toolbar.child(subtle_btn(
            id,
            label,
            pal,
            cx.listener(move |app, _, _, cx| app.zoom_pdf_preview(delta, cx)),
        ));
    }
    toolbar = toolbar.child(
        div()
            .text_color(pal.text_secondary)
            .text_size(px(12.))
            .child(format!("{zoom}%")),
    );
    if !query.is_empty() {
        toolbar = toolbar.child(
            div()
                .text_color(pal.accent)
                .text_size(px(12.))
                .child(format!("{} matching pages", pages.len())),
        );
    }
    let mut side = div()
        .id("pdf-side")
        .w(px(124.))
        .h_full()
        .flex_shrink_0()
        .bg(pal.bg_chrome)
        .flex()
        .flex_col()
        .track_scroll(&app.pdf_thumbs)
        .overflow_y_scroll();
    let mut main = div()
        .id("pdf-main")
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .track_scroll(&app.pdf_scroll)
        .overflow_scroll();
    let width = (f32::from(window.viewport_size().width) - 160.).max(100.) * zoom as f32 / 100.;
    if pages.is_empty() {
        main = main.child(div().p(px(24.)).text_color(rgb(0xffffff)).child(
            if doc.index.is_none() {
                "Reading text layer…"
            } else {
                "No matching text. Scanned pages require OCR."
            },
        ));
    }
    for (pos, &index) in pages.iter().enumerate() {
        let (w, h) = doc.dimensions[index];
        let height = width * (h.max(1.) / w.max(1.)).clamp(0.1, 10.);
        let page = |thumbnail| {
            let mut body = div()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .bg(rgb(0xffffff))
                .text_color(rgb(0x475569))
                .text_size(px(12.));
            body = if thumbnail {
                body.w(px(82.)).h(px(104.))
            } else {
                body.w(px(width)).h(px(height)).shadow_md()
            };
            match doc.tiles.get(&Tile { index, thumbnail }) {
                Some(Ok(image)) => body.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
                Some(Err(err)) => body.child(err.clone()),
                None => body.child(format!("{}", index + 1)),
            }
        };
        side = side.child(
            div()
                .id(("pdf-thumb", pos))
                .flex()
                .flex_col()
                .items_center()
                .py(px(8.))
                .gap(px(4.))
                .flex_shrink_0()
                .cursor_pointer()
                .bg(if top == pos {
                    pal.bg_hover
                } else {
                    pal.bg_chrome
                })
                .hover(move |s| s.bg(pal.bg_hover))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.jump_pdf_preview(pos, cx);
                }))
                .child(page(true))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(if top == pos {
                            pal.accent
                        } else {
                            pal.text_secondary
                        })
                        .child(format!("{}", index + 1)),
                ),
        );
        main = main.child(
            div()
                .min_w_full()
                .w(px(width + 32.))
                .h(px(height + 18.))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .pt(px(12.))
                .child(page(false)),
        );
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(
            div().w_full().flex_1().min_h_0().flex().child(side).child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(main)
                    .child(crate::ui::scrollbar::pixels(app.pdf_scroll.clone(), pal)),
            ),
        )
        .into_any_element()
}
