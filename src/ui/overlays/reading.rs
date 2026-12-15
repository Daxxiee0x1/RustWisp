use super::*;
use crate::file_preview::{
    FilePreviewState,
    reading::{self, Block, Card, Chapter, Token},
};
use gpui::{FontWeight, HighlightStyle, InteractiveText, StyledText};

pub(super) fn mono() -> &'static str {
    if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}
fn panel(width: f32, pal: Palette) -> gpui::Div {
    div()
        .w(px(width))
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(pal.bg_list)
        .text_color(pal.text_primary)
        .text_size(px(14.))
}
fn code(line: &str, ext: &str, pal: Palette) -> StyledText {
    StyledText::new(line.to_owned()).with_highlights(reading::syntax(line, ext).into_iter().map(
        |(range, kind)| {
            let (light, dark) = match kind {
                Token::String => (0x08755e, 0x93d6b7),
                Token::Keyword => (0x873ba5, 0xe3a8ff),
                Token::Number => (0xa04417, 0xffb478),
                Token::Comment => (0x637280, 0x92a6af),
                Token::Function => (0x125dae, 0x84c9ff),
            };
            (
                range,
                HighlightStyle {
                    color: Some(rgb(if pal.is_dark { dark } else { light }).into()),
                    ..Default::default()
                },
            )
        },
    ))
}

pub(super) fn text(
    fp: &FilePreviewState,
    query: &str,
    width: f32,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let FilePreviewContent::Text {
        lines,
        subtitle,
        monospace,
        ..
    } = &fp.content
    else {
        return div().into_any_element();
    };
    let width = width.min(1200.);
    let mut scroll = div()
        .id(SharedString::from(format!(
            "source-{}-{query}",
            fp.word_wrap
        )))
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_scroll()
        .flex()
        .flex_col()
        .py(px(12.));
    let mut hits = 0;
    let mut longest = 0;
    if !fp.word_wrap {
        longest = lines
            .iter()
            .map(|s| s.chars().count())
            .max()
            .unwrap_or_default();
    }
    for (i, line) in lines.iter().enumerate() {
        if !query.is_empty() && !line.to_lowercase().contains(query) {
            continue;
        }
        hits += 1;
        let cell = div()
            .flex_1()
            .min_w_0()
            .when(fp.word_wrap, |d| d.whitespace_normal())
            .when(!fp.word_wrap, |d| d.whitespace_nowrap());
        let cell = if *monospace {
            cell.font_family(mono())
                .child(code(line, &fp.kind_badge, pal))
        } else {
            cell.child(line.clone())
        };
        scroll = scroll.child(
            div()
                .flex()
                .flex_shrink_0()
                .min_h(px(21.))
                .line_height(px(21.))
                .text_size(px(13.))
                .gap(px(14.))
                .pr(px(14.))
                .w(px(width.max(longest as f32 * 8.5 + 96.)))
                .hover(move |d| d.bg(pal.bg_hover))
                .child(
                    div()
                        .w(px(54.))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(px(12.))
                        .text_color(pal.text_muted)
                        .child((i + 1).to_string()),
                )
                .child(cell),
        );
    }
    if hits == 0 {
        scroll = scroll.child(div().px(px(20.)).child("No matching lines"));
    }
    let toolbar = div()
        .bg(pal.bg_chrome)
        .flex()
        .flex_shrink_0()
        .items_center()
        .p(px(12.))
        .gap(px(12.))
        .text_size(px(12.))
        .child(
            div()
                .flex_1()
                .text_color(pal.text_secondary)
                .child(subtitle.to_string()),
        )
        .when(!query.is_empty(), |d| {
            d.child(format!("{hits} matching lines"))
        })
        .child(choice_chip(
            "wrap",
            "Word wrap",
            fp.word_wrap,
            pal,
            cx.listener(|app, _, _, cx| {
                if let Some(fp) = &mut app.file_preview {
                    fp.word_wrap = !fp.word_wrap;
                    cx.notify();
                }
            }),
        ));
    panel(width, pal)
        .child(toolbar)
        .child(scroll)
        .into_any_element()
}

pub(super) fn markdown(blocks: &[Block], query: &str, width: f32, pal: Palette) -> AnyElement {
    let mut list = panel(width.min(900.), pal)
        .id(SharedString::from(format!("markdown-{query}")))
        .overflow_y_scroll()
        .p(px(30.))
        .line_height(px(23.));
    for (i, b) in blocks.iter().enumerate() {
        if !b
            .cells
            .iter()
            .any(|c| c.text.to_lowercase().contains(query))
        {
            continue;
        }
        let table = b.cells.len() > 1 || b.header;
        let mut row = div()
            .flex()
            .w_full()
            .flex_shrink_0()
            .when(!table, |d| d.mb(px(12.)))
            .when(b.header, |d| {
                d.bg(pal.bg_chrome).font_weight(FontWeight::SEMIBOLD)
            })
            .when(b.heading > 0, |d| {
                let size = (32. - 3. * b.heading as f32).max(16.);
                d.mt(px(12.))
                    .text_size(px(size))
                    .line_height(px(size * 1.3))
                    .font_weight(FontWeight::BOLD)
            })
            .when(b.code, |d| {
                d.font_family(mono())
                    .text_size(px(13.))
                    .bg(pal.bg_gutter)
                    .p(px(14.))
                    .rounded(px(8.))
            });
        for (j, c) in b.cells.iter().enumerate() {
            let styled = StyledText::new(c.text.clone()).with_highlights(c.links.iter().map(
                |(range, _)| {
                    (
                        range.clone(),
                        HighlightStyle {
                            color: Some(pal.mention_blue.into()),
                            underline: Some(gpui::UnderlineStyle {
                                thickness: px(1.),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )
                },
            ));
            let (ranges, urls): (Vec<_>, Vec<_>) = c.links.iter().cloned().unzip();
            let body = InteractiveText::new(SharedString::from(format!("md-{i}-{j}")), styled)
                .on_click(ranges, move |ix, _, _| {
                    if let Some(url) = urls.get(ix) {
                        let _ = crate::os_integration::open_url_in_browser(url);
                    }
                });
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .when(table, |d| {
                        d.border_1().border_color(pal.border_hairline).p(px(7.))
                    })
                    .child(body),
            );
        }
        list = list.child(row);
    }
    list.into_any_element()
}

pub(super) fn book(
    chapters: &[Chapter],
    active: usize,
    font: u8,
    width: f32,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut nav = div()
        .id("book-nav")
        .w(px((width * 0.26).min(240.)))
        .flex_shrink_0()
        .h_full()
        .bg(pal.bg_chrome)
        .overflow_y_scroll()
        .p(px(10.));
    for (i, c) in chapters.iter().enumerate() {
        nav = nav.child(
            div()
                .id(("chapter", i))
                .truncate()
                .text_size(px(13.))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.bg_hover))
                .when(active == i, |d| {
                    d.bg(pal.bg_selected).text_color(pal.accent)
                })
                .child(format!("{}. {}", i + 1, c.title))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(FilePreviewContent::Book { active, .. }) =
                        app.file_preview.as_mut().map(|p| &mut p.content)
                    {
                        *active = i;
                        cx.notify();
                    }
                })),
        );
    }
    let mut toolbar = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.))
        .p(px(12.))
        .text_size(px(12.))
        .text_color(pal.text_secondary)
        .child(div().flex_1().child(format!(
            "Chapter {} / {}  ·  {font} px",
            active + 1,
            chapters.len()
        )));
    for (id, next) in [
        ("A−", font.saturating_sub(2).max(11)),
        ("A+", (font + 2).min(33)),
    ] {
        toolbar = toolbar.child(subtle_btn(
            id,
            id,
            pal,
            cx.listener(move |app, _, _, cx| {
                if let Some(FilePreviewContent::Book { font, .. }) =
                    app.file_preview.as_mut().map(|p| &mut p.content)
                {
                    *font = next;
                    cx.notify();
                }
            }),
        ));
    }
    let chapter = &chapters[active];
    let page = div()
        .id(("chapter-body", active))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(28.))
        .py(px(20.))
        .text_size(px(font as f32))
        .line_height(px(font as f32 * 1.65))
        .child(
            div()
                .text_size(px(font as f32 * 1.45))
                .font_weight(FontWeight::BOLD)
                .mb(px(24.))
                .child(chapter.title.clone()),
        )
        .children(
            chapter
                .paragraphs
                .iter()
                .map(|p| div().mb(px(14.)).child(p.clone())),
        );
    panel(width.min(1040.), pal)
        .flex_row()
        .child(nav)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(toolbar)
                .child(page),
        )
        .into_any_element()
}

pub(super) fn cards(cards: &[Card], width: f32, pal: Palette) -> AnyElement {
    let mut list = div()
        .id("preview-cards")
        .w(px(width.min(500.)))
        .max_h_full()
        .overflow_y_scroll()
        .py(px(12.));
    for c in cards {
        let mut card = div()
            .flex()
            .flex_col()
            .text_color(pal.text_primary)
            .bg(pal.bg_list)
            .rounded(px(16.))
            .p(px(24.))
            .gap(px(14.))
            .mb(px(12.))
            .when_some(c.photo.clone(), |d, photo| {
                d.child(img(photo).size(px(84.)))
            })
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(21.))
                    .child(c.title.clone()),
            );
        for (key, value) in &c.fields {
            card = card.child(
                div()
                    .border_t_1()
                    .border_color(pal.border_hairline)
                    .pt(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_color(pal.accent).text_size(px(12.)).child(*key))
                    .child(div().text_size(px(15.)).child(value.clone())),
            );
        }
        list = list.child(card);
    }
    list.into_any_element()
}
