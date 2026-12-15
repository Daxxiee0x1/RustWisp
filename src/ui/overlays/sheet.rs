use super::*;
use crate::file_preview::sheet::{Sheet, column};
use gpui::{FontWeight, ScrollHandle};

const HEIGHT: f32 = 29.;
const GUTTER: f32 = 52.;

pub(super) fn render(
    sheets: &[Sheet],
    active: usize,
    query: &str,
    pal: Palette,
    window: &mut Window,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let sheet = &sheets[active];
    let (row, col) = sheet.selected;
    let toolbar = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(12.))
        .bg(pal.bg_chrome)
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .text_color(pal.accent)
                .font_weight(FontWeight::SEMIBOLD)
                .w(px(52.))
                .child(format!("{}{}", column(col), row + 1)),
        )
        .child(
            div()
                .flex_1()
                .truncate()
                .child(sheet.value(row, col).to_string()),
        );
    let mut tabs = div()
        .id("sheet-tabs")
        .flex()
        .flex_shrink_0()
        .overflow_x_scroll()
        .gap(px(6.))
        .p(px(8.))
        .bg(pal.bg_chrome);
    for (i, s) in sheets.iter().enumerate() {
        tabs = tabs.child(choice_chip(
            SharedString::from(format!("sheet-tab-{i}")),
            &s.name,
            active == i,
            pal,
            cx.listener(move |app, _, _, cx| {
                if let Some(fp) = &mut app.file_preview {
                    fp.select_sheet(i);
                    cx.notify();
                }
            }),
        ));
    }
    let id = SharedString::from(format!("grid-{active}-{query}"));
    let scroll = window
        .use_keyed_state(id.clone(), cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let dx = f32::from(-scroll.offset().x);
    let dy = f32::from(-scroll.offset().y);
    let vw = f32::from(window.viewport_size().width);
    let vh = f32::from(window.viewport_size().height);
    let mut positions = vec![GUTTER];
    for w in &sheet.widths {
        positions.push(positions.last().copied().unwrap() + w);
    }
    let rows: Vec<_> = (0..sheet.rows.len().max(24))
        .filter(|&r| {
            query.is_empty()
                || r < sheet.frozen.0
                || sheet
                    .rows
                    .get(r)
                    .is_some_and(|row| row.iter().any(|s| s.to_lowercase().contains(query)))
        })
        .collect();
    let frozen_rows = sheet.frozen.0.min((vh / HEIGHT / 2.) as usize);
    let frozen_cols = sheet.frozen.1.min(
        positions
            .iter()
            .take_while(|x| **x < vw * 0.6)
            .count()
            .saturating_sub(1),
    );
    // A single scroll offset drives the body, frozen bands and corner, in paint order.
    let mut layers: [Vec<AnyElement>; 4] = Default::default();
    let header = |x: f32, y: f32, w: f32, text: String| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(HEIGHT))
            .bg(pal.bg_chrome)
            .border_1()
            .border_color(pal.border_hairline)
            .flex()
            .items_center()
            .justify_center()
            .text_color(pal.text_secondary)
            .child(text)
            .into_any_element()
    };
    for (i, &r) in rows.iter().enumerate() {
        let fixed_y = r < frozen_rows;
        let y = (i + 1) as f32 * HEIGHT + if fixed_y { dy } else { 0. };
        if y > dy + vh + HEIGHT {
            continue;
        }
        for (c, &x) in positions[..sheet.widths.len()].iter().enumerate() {
            let (rs, cs) = sheet.spans.get(&(r, c)).copied().unwrap_or((1, 1));
            if cs == 0 {
                continue;
            }
            let w = positions[c + cs] - x;
            let h = HEIGHT * if query.is_empty() { rs as f32 } else { 1. };
            let fixed_x = c < frozen_cols;
            let x = x + if fixed_x { dx } else { 0. };
            if x + w < dx || x > dx + vw || y + h < dy {
                continue;
            }
            let style = sheet.styles.get(&(r, c)).copied().unwrap_or_default();
            let selected = sheet.selected == (r, c);
            let layer = fixed_x as usize + 2 * fixed_y as usize;
            let value = sheet.value(r, c);
            let bg = style.fill.map(rgb).unwrap_or_else(|| {
                if style.ink.is_some() {
                    rgb(0xffffff)
                } else {
                    pal.bg_list
                }
            });
            let ink = style.ink.map(rgb).unwrap_or_else(|| {
                if style.fill.is_none() {
                    pal.text_primary
                } else if bg.r * 0.3 + bg.g * 0.6 + bg.b * 0.1 > 0.52 {
                    rgb(0x182022)
                } else {
                    rgb(0xffffff)
                }
            });
            layers[layer].push(
                div()
                    .id(("sheet-cell", r * 128 + c))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .bg(bg)
                    .text_color(ink)
                    .border_b_1()
                    .border_r_1()
                    .border_color(pal.border_hairline)
                    .when(fixed_y && r + 1 == frozen_rows, |d| {
                        d.border_b_2().border_color(pal.text_muted)
                    })
                    .when(fixed_x && c + cs == frozen_cols, |d| {
                        d.border_r_2().border_color(pal.text_muted)
                    })
                    .when(selected, |d| d.border_2().border_color(pal.accent))
                    .when(style.bold, |d| d.font_weight(FontWeight::BOLD))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .when(value.parse::<f64>().is_ok(), |d| d.text_right())
                            .child(value.to_string()),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(FilePreviewContent::Spreadsheet { sheets, .. }) =
                            app.file_preview.as_mut().map(|p| &mut p.content)
                            && let Some(sheet) = sheets.get_mut(active)
                        {
                            sheet.selected = (r, c);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }
    }
    let mut grid = div()
        .relative()
        .flex_shrink_0()
        .w(px(*positions.last().unwrap()))
        .h(px((rows.len() + 1) as f32 * HEIGHT))
        .children(layers.into_iter().flatten());
    for pinned in [false, true] {
        for (i, &r) in rows
            .iter()
            .enumerate()
            .filter(|(_, r)| (**r < frozen_rows) == pinned)
        {
            let y = (i + 1) as f32 * HEIGHT + if pinned { dy } else { 0. };
            if y + HEIGHT >= dy && y < dy + vh {
                grid = grid.child(header(dx, y, GUTTER, (r + 1).to_string()));
            }
        }
        for (c, &w) in sheet
            .widths
            .iter()
            .enumerate()
            .filter(|(c, _)| (*c < frozen_cols) == pinned)
        {
            grid = grid.child(header(
                positions[c] + if pinned { dx } else { 0. },
                dy,
                w,
                column(c),
            ));
        }
    }
    grid = grid.child(header(dx, dy, GUTTER, String::new()));
    div()
        .flex()
        .flex_col()
        .size_full()
        .text_size(px(13.))
        .bg(pal.bg_list)
        .text_color(pal.text_primary)
        .child(toolbar)
        .child(
            div()
                .id(id)
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .track_scroll(&scroll)
                .child(grid),
        )
        .child(tabs)
        .into_any_element()
}
