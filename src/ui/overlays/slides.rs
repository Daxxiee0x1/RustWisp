use super::*;
use crate::file_preview::slides::Slide;

pub(super) fn render(
    slides: &[Slide],
    active: usize,
    pal: Palette,
    window: &Window,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let view = window.viewport_size();
    let width = (f32::from(view.width) - 48.)
        .min((f32::from(view.height) - 182.) * 16. / 9.)
        .max(100.);
    let height = width * 9. / 16.;
    let slide = &slides[active];
    let mut stage = div()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .overflow_hidden()
        .shadow_md()
        .bg(rgb(slide.background));
    if let Some(bg) = &slide.picture {
        stage = stage.child(
            img(bg.image.clone())
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
    }
    for shape in &slide.shapes {
        let [x, y, w, h] = shape.bounds;
        let size = (shape.font * width).max(5.);
        let mut layer = div()
            .absolute()
            .left(px(x * width))
            .top(px(y * height))
            .w(px((w * width).max(1.)))
            .h(px((h * height).max(1.)))
            .overflow_hidden()
            .when_some(shape.fill, |d, col| d.bg(rgb(col)))
            .when_some(shape.border, |d, col| d.border_1().border_color(rgb(col)))
            .when(shape.kind == "ellipse", |d| d.rounded_full())
            .when(shape.kind == "roundRect", |d| d.rounded(px(12.)));
        if let Some(pic) = &shape.picture {
            layer = layer.child(
                img(pic.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        if !shape.text.is_empty() {
            layer = layer.child(
                div()
                    .absolute()
                    .inset_0()
                    .p(px(width * 0.006))
                    .text_size(px(size))
                    .line_height(px(size * 1.16))
                    .text_color(rgb(shape.ink))
                    .when(shape.bold, |d| d.font_weight(gpui::FontWeight::BOLD))
                    .when(shape.center, |d| {
                        d.text_center().flex().flex_col().justify_center()
                    })
                    .child(shape.text.clone()),
            );
        }
        stage = stage.child(layer);
    }
    let step = |delta| {
        cx.listener(move |app, _, _, cx| {
            if let Some(fp) = &mut app.file_preview {
                fp.step_slide(delta);
                cx.notify();
            }
        })
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(18.))
        .child(stage)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .text_color(rgb(0xffffff))
                .text_size(px(13.))
                .child(subtle_btn("slide-prev", "Prev slide", pal, step(-1)))
                .child(format!("Slide {} / {}", active + 1, slides.len()))
                .child(subtle_btn("slide-next", "Next slide", pal, step(1))),
        )
        .into_any_element()
}
