use super::*;
use crate::message_text::{MessageText, PREVIEW_LINES, Selection, Style};
use gpui::{
    App, ClipboardItem, CursorStyle, DispatchPhase, Entity, HitboxBehavior, KeyDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce, TextLayout, TextRun, WeakEntity,
    Window, canvas,
};
use std::{cell::RefCell, rc::Rc};

const FONT_SIZE: f32 = 14.2;

type RowState = Entity<(SharedString, Selection)>;

struct VisibleText {
    state: RowState,
    text: SharedString,
    layout: TextLayout,
}

// Rebuilt in paint order for one pane. Never include hidden/collapsed text,
// offscreen measurement rows, the other conversation, or the info drawer.
#[derive(Clone, Default)]
pub(crate) struct SelectionGroup(Rc<RefCell<Vec<VisibleText>>>);

impl SelectionGroup {
    fn extend(&self, origin: &RowState, point: Point<Pixels>, cx: &mut App) {
        let rows = self.0.borrow();
        let Some(start) = rows.iter().position(|row| row.state == *origin) else {
            return;
        };
        let by_word = origin.read(cx).1.by_word();
        for (i, row) in rows.iter().enumerate() {
            let hit = row.layout.index_for_position(point);
            let index = hit.unwrap_or_else(|ix| ix);
            if i == start {
                origin.update(cx, |(text, selection), cx| {
                    if text == &row.text && selection.extend(text, index) {
                        cx.notify();
                    }
                });
            } else {
                let forward = i > start;
                let (old_text, old) = row.state.read(cx);
                if old.range().is_empty()
                    && hit.is_err()
                    && ((forward && index == 0) || (!forward && index >= row.text.len()))
                {
                    continue;
                }
                let next =
                    Selection::continuation(&row.text, index, forward, by_word && hit.is_ok());
                if old_text != &row.text || old.range() != next.range() {
                    row.state.update(cx, |state, cx| {
                        *state = (row.text.clone(), next);
                        cx.notify();
                    });
                }
            }
        }
    }

    fn copy(&self, cx: &mut App) {
        let rows = self.0.borrow();
        let text = rows
            .iter()
            .filter_map(|row| {
                let (text, selection) = row.state.read(cx);
                let range = selection.range();
                (text == &row.text && !range.is_empty()).then(|| &row.text[range])
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}

fn runs(
    body: &MessageText,
    window: &Window,
    pal: Palette,
    selection: Range<usize>,
) -> Vec<TextRun> {
    let mut base = window.text_style();
    base.color = pal.text_primary.into();
    let mut runs = Vec::with_capacity(body.spans.len() + 2);
    for (range, style) in &body.spans {
        let mut run = base.to_run(range.len());
        match style {
            Style::Plain => {}
            Style::Bold => run.font.weight = gpui::FontWeight::BOLD,
            Style::Italic => run.font.style = FontStyle::Italic,
            Style::Strike => {
                run.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                });
            }
            Style::Code => run.background_color = Some(pal.bg_quote.into()),
            Style::Mention => {
                run.color = pal.mention_blue.into();
                run.font.weight = gpui::FontWeight::MEDIUM;
            }
            Style::Link => {
                run.color = pal.mention_blue.into();
                run.underline = Some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                });
            }
        }
        let start = range.start.max(selection.start);
        let end = range.end.min(selection.end);
        if start >= end {
            runs.push(run);
            continue;
        }
        if start > range.start {
            runs.push(TextRun {
                len: start - range.start,
                ..run.clone()
            });
        }
        runs.push(TextRun {
            len: end - start,
            color: pal.bg_app.into(),
            background_color: Some(pal.text_primary.into()),
            ..run.clone()
        });
        if end < range.end {
            run.len = range.end - end;
            runs.push(run);
        }
    }
    runs
}

/// Measure with the same fonts, runs and available width used for painting.
pub(super) fn measure(
    body: &mut MessageText,
    limit: f32,
    expanded: bool,
    window: &Window,
    pal: Palette,
) -> (f32, bool) {
    let cap = body.preview_limit();
    if let Some(cut) = cap {
        if expanded {
            return (limit, true);
        }
        body.collapse_at(cut);
    }
    let Ok(lines) = window.text_system().shape_text(
        body.plain.clone().into(),
        px(FONT_SIZE),
        &runs(body, window, pal, 0..0),
        Some(px(limit)),
        None,
    ) else {
        return (limit, cap.is_some());
    };
    let mut width = 0_f32;
    let mut remaining = PREVIEW_LINES;
    let mut start = 0;
    for line in &lines {
        width = width.max(f32::from(line.width()).ceil());
        let count = line.wrap_boundaries().len() + 1;
        if count > remaining {
            if !expanded {
                let cut = if remaining == 0 {
                    start
                } else {
                    let wrap = line.wrap_boundaries()[remaining - 1];
                    start + line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index
                };
                body.collapse_at(cut);
            }
            return (limit, true);
        }
        remaining -= count;
        start += line.len() + 1;
    }
    // Expanding a hard-capped preview must not change its wrapping width.
    if cap.is_some() {
        (limit, true)
    } else {
        (width + 2., false)
    }
}

#[derive(IntoElement)]
pub(super) struct FormattedText {
    pub id: SharedString,
    pub body: MessageText,
    pub pal: Palette,
    pub blur: Blur,
    pub selectable: bool,
    pub group: SelectionGroup,
    pub owner: WeakEntity<WaGpuiApp>,
}

impl RenderOnce for FormattedText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            body,
            pal,
            blur,
            selectable,
            group,
            owner,
        } = self;
        // State is scoped to this rendered row, not the app or another chat pane.
        let state = window.use_keyed_state(id.clone(), cx, |_, _| {
            (SharedString::default(), Selection::default())
        });
        let (previous, selection) = state.read(cx);
        let selected = if selectable && previous.as_ref() == body.plain {
            selection.range()
        } else {
            0..0
        };
        let runs = runs(&body, window, pal, selected.clone());
        let plain = SharedString::from(body.plain);
        let styled = StyledText::new(plain.clone()).with_runs(runs);
        let layout = styled.layout().clone();
        let paint_layout = layout.clone();
        let links: Vec<_> = body
            .spans
            .into_iter()
            .filter(|(_, kind)| matches!(kind, Style::Link | Style::Mention))
            .collect();
        let down = state.clone();
        let down_layout = layout.clone();
        let down_text = plain.clone();
        let copy = group.clone();
        let outside = state.clone();
        let content = div()
            .id(id)
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .whitespace_normal()
            .flex_shrink_0()
            .text_size(px(FONT_SIZE))
            .line_height(px(19.5))
            .when(selectable, |d| d.focusable().cursor(CursorStyle::IBeam))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let index = down_layout
                    .index_for_position(event.position)
                    .unwrap_or_else(|i| i);
                down.update(cx, |state, cx| {
                    *state = (
                        down_text.clone(),
                        Selection::begin(&down_text, index, event.click_count),
                    );
                    cx.notify();
                });
            })
            .when(!selected.is_empty(), |d| {
                d.on_mouse_down_out(move |_, _, cx| {
                    outside.update(cx, |state, cx| {
                        *state = Default::default();
                        cx.notify();
                    });
                })
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let key = &event.keystroke;
                    if key.key == "c"
                        && (key.modifiers.control || key.modifiers.platform)
                        && !key.modifiers.alt
                        && !key.modifiers.shift
                    {
                        copy.copy(cx);
                        cx.stop_propagation();
                    }
                })
            })
            .child(styled)
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, window, _| {
                        if selectable {
                            group.0.borrow_mut().push(VisibleText {
                                state: state.clone(),
                                text: plain.clone(),
                                layout: layout.clone(),
                            });
                        }
                        if !links.is_empty()
                            && let Ok(index) = layout.index_for_position(window.mouse_position())
                            && links.iter().any(|(range, _)| range.contains(&index))
                        {
                            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                        }
                        // Keep receiving drag and release events outside the text bounds.
                        let drag = state.clone();
                        let dragging = group.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture
                                || !event.dragging()
                                || !drag.read(cx).1.dragging
                            {
                                return;
                            }
                            if selectable {
                                dragging.extend(&drag, event.position, cx);
                            }
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !state.read(cx).1.dragging
                            {
                                return;
                            }
                            let index = layout.index_for_position(event.position);
                            if selectable {
                                group.extend(&state, event.position, cx);
                            }
                            let clicked = state.update(cx, |(text, selection), _| {
                                selection.dragging = false;
                                !selection.by_word() && !selection.moved && text == &plain
                            });
                            if clicked
                                && hitbox.is_hovered(window)
                                && let Ok(index) = index
                                && let Some((range, kind)) =
                                    links.iter().find(|(r, _)| r.contains(&index))
                            {
                                let value = &plain[range.clone()];
                                if *kind == Style::Mention {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.inspect_mention_in_drawer(value, cx)
                                    });
                                } else {
                                    let _ = crate::os_integration::open_url_in_browser(value);
                                }
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        blur.formatted(content, paint_layout, Some(pal.text_primary))
    }
}
