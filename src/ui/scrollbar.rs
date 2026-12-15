use super::theme::Palette;
use crate::runtime::{ScrollThumb, WheelMotion};
use gpui::{
    AnyElement, Bounds, DispatchPhase, HitboxBehavior, ListOffset, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollHandle, ScrollWheelEvent,
    UniformList, UniformListScrollHandle, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::time::Instant;

/// Native horizontal scrolling handles wheels and trackpads. Mouse dragging starts
/// only after a small threshold so a click still selects the chip under it.
pub(super) fn tags(
    id: &'static str,
    row: gpui::Div,
    scroll: &ScrollHandle,
    pal: Palette,
) -> AnyElement {
    let arrow = |forward: bool| {
        let handle = scroll.clone();
        div()
            .id(if forward { "next" } else { "previous" })
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .w(px(21.))
            .h(px(30.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(pal.bg_hover))
            .child(gpui::svg().path(if forward {
                "icons/chevron_right.svg"
            } else {
                "icons/chevron_left.svg"
            }).size(px(15.)).text_color(pal.text_secondary))
            .on_click(move |_, window, _| {
                let step = handle.bounds().size.width * if forward { -0.72 } else { 0.72 };
                let x = (handle.offset().x + step).clamp(-handle.max_offset().width, px(0.));
                handle.set_offset(point(x, px(0.)));
                window.refresh();
            })
    };
    let handle = scroll.clone();
    let drag = canvas(
        |_, window, cx| window.use_keyed_state("tag-drag", cx, |_, _| None::<(gpui::Pixels, gpui::Pixels, bool)>),
        move |_, state, window, _| {
            let start = state.clone();
            let track = handle.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left
                    && track.bounds().contains(&ev.position)
                {
                    start.update(cx, |s, _| *s = Some((ev.position.x, track.offset().x, false)));
                }
            });
            let motion = state.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture { return; }
                let Some((x, offset, moved)) = *motion.read(cx) else { return };
                if !ev.dragging() {
                    motion.update(cx, |s, _| *s = None);
                    return;
                }
                let dx = ev.position.x - x;
                if moved || dx.abs() > px(5.) {
                    motion.update(cx, |s, _| *s = Some((x, offset, true)));
                    handle.set_offset(point((offset + dx).clamp(-handle.max_offset().width, px(0.)), px(0.)));
                    window.refresh();
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left
                    && state.update(cx, |s, _| s.take()).is_some_and(|(_, _, moved)| moved)
                {
                    cx.stop_propagation();
                }
            });
        },
    ).absolute().inset_0();
    div().id(id).relative().flex().items_center().w_full().min_w_0().flex_shrink_0()
        .px(px(3.)).child(arrow(false))
        .child(row.id("tag-viewport").flex_1().min_w_0().whitespace_nowrap()
            .overflow_x_scroll().track_scroll(scroll))
        .child(arrow(true)).child(drag).into_any_element()
}

pub(super) fn sidebar(
    list: UniformList,
    handle: UniformListScrollHandle,
    pal: Palette,
    reduced_motion: bool,
) -> AnyElement {
    let scroll = handle.0.borrow().base_handle.clone();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(list.track_scroll(handle).flex_1().min_h_0())
        .child(bar(pal, Some(reduced_motion), move || {
            Target::Pixels(scroll)
        }))
        .into_any_element()
}

pub(super) fn pixels(scroll: ScrollHandle, pal: Palette) -> AnyElement {
    bar(pal, None, move || Target::Pixels(scroll))
}

pub(super) fn document(
    id: impl Into<gpui::ElementId>,
    content: impl IntoElement,
    pal: Palette,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> AnyElement {
    let handle = window.use_keyed_state(id.into(), cx, |_, _| ScrollHandle::new());
    let scroll = handle.read(cx).clone();
    div()
        .id("preview-viewport")
        .relative()
        .w_full()
        .h_full()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .id("preview-pages")
                .size_full()
                .flex()
                .flex_col()
                .track_scroll(&scroll)
                .overflow_scroll()
                .child(content),
        )
        .child(pixels(scroll, pal))
        .into_any_element()
}

pub(super) fn messages(
    list: ListState,
    visible_rows: impl FnOnce() -> usize + 'static,
    pal: Palette,
    reduced_motion: bool,
) -> AnyElement {
    bar(pal, Some(reduced_motion), move || {
        // GPUI's pixel range omits unmeasured messages. Use logical offsets for
        // virtual rows, and pixels when all messages (e.g. one tall post) are visible.
        let visible = visible_rows();
        if visible == 0 || visible >= list.item_count() {
            return Target::Measured(list);
        }
        let top = list.logical_scroll_top();
        let viewport = list.viewport_bounds();
        let part = |index, y: gpui::Pixels| {
            list.bounds_for_item(index).map_or(0., |b| {
                ((y - b.top()) / b.size.height.max(px(1.))).clamp(0., 1.)
            })
        };
        let start = top.item_ix as f32 + part(top.item_ix, viewport.top());
        let last = top.item_ix + visible - 1;
        let span = if top.item_ix >= list.item_count() {
            visible as f32
        } else {
            (last as f32 + part(last, viewport.bottom()) - start).max(0.01)
        };
        Target::Rows(list, start, span)
    })
}

#[derive(Clone)]
enum Target {
    Pixels(ScrollHandle),
    Measured(ListState),
    Rows(ListState, f32, f32),
}

impl Target {
    fn wheel_by(&self, distance: f32) -> bool {
        // Re-read the measured range each frame: leading overdraw can grow while scrolling up.
        match self {
            Self::Pixels(handle) => {
                let mut offset = handle.offset();
                let Some(next) = WheelMotion::destination(
                    (-offset.y).into(),
                    handle.max_offset().height.into(),
                    distance,
                ) else {
                    return false;
                };
                offset.y = px(-next);
                handle.set_offset(offset);
            }
            Self::Rows(list, ..) | Self::Measured(list) => {
                let Some(next) = WheelMotion::destination(
                    (-list.scroll_px_offset_for_scrollbar().y).into(),
                    list.max_offset_for_scrollbar().height.into(),
                    distance,
                ) else {
                    return false;
                };
                list.set_offset_from_scrollbar(point(px(0.), px(-next)));
            }
        }
        true
    }

    fn metrics(&self) -> (f32, f32, f32) {
        match self {
            Self::Pixels(h) => (
                h.bounds().size.height.into(),
                h.max_offset().height.into(),
                (-h.offset().y).into(),
            ),
            Self::Measured(list) => (
                list.viewport_bounds().size.height.into(),
                list.max_offset_for_scrollbar().height.into(),
                (-list.scroll_px_offset_for_scrollbar().y).into(),
            ),
            Self::Rows(list, start, span) => (*span, list.item_count() as f32 - span, *start),
        }
    }

    fn seek(&self, fraction: f32) {
        let (visible, max, _) = self.metrics();
        let offset = max * fraction;
        match self {
            Self::Pixels(h) => h.set_offset(point(h.offset().x, px(-offset))),
            Self::Measured(list) => list.set_offset_from_scrollbar(point(px(0.), px(-offset))),
            Self::Rows(list, ..) => {
                let item_ix = offset as usize;
                let height = list.bounds_for_item(item_ix).map_or_else(
                    || list.viewport_bounds().size.height / visible,
                    |b| b.size.height,
                );
                list.scroll_to(ListOffset {
                    item_ix: if fraction >= 1. {
                        list.item_count()
                    } else {
                        item_ix
                    },
                    offset_in_item: height * offset.fract(),
                });
            }
        }
    }
}

fn animate_wheel(
    window: &Window,
    motion: gpui::WeakEntity<WheelMotion>,
    target: Target,
    view: gpui::EntityId,
) {
    window.on_next_frame(move |window, cx| {
        let Ok((step, more)) = motion.update(cx, |m, _| m.tick(Instant::now())) else {
            return;
        };
        if step != 0. {
            if !target.wheel_by(step) {
                let _ = motion.update(cx, |m, _| *m = WheelMotion::default());
                return;
            }
            cx.notify(view);
        }
        if more {
            animate_wheel(window, motion, target, view);
        }
    });
}

fn bar(
    pal: Palette,
    chat_reduced_motion: Option<bool>,
    target: impl FnOnce() -> Target + 'static,
) -> AnyElement {
    canvas(
        move |bounds, window, cx| {
            let target = target();
            let (visible, max, offset) = target.metrics();
            let length = f32::from(bounds.size.height) - 8.;
            let thumb = ScrollThumb::new(length, visible, max, offset)?;
            let drag = window.use_keyed_state("scrollbar-grab", cx, |_, _| None::<f32>);
            let area = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            let track = window.insert_hitbox(
                Bounds::new(
                    point(bounds.right() - px(12.), bounds.top() + px(4.)),
                    size(px(12.), px(length)),
                ),
                HitboxBehavior::BlockMouseExceptScroll,
            );
            let wheel = chat_reduced_motion.map(|reduced| {
                let motion =
                    window.use_keyed_state("chat-wheel", cx, |_, _| WheelMotion::default());
                (motion, reduced)
            });
            Some((target, thumb, drag, area, track, wheel))
        },
        move |_, state, window, cx| {
            let Some((target, thumb, drag, area, track, wheel)) = state else {
                return;
            };
            let view = window.current_view();
            if let Some((motion, reduced)) = wheel {
                let hit = area.clone();
                let scroll = target.clone();
                let cancel = motion.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        cancel.update(cx, |m, _| *m = WheelMotion::default());
                    }
                });
                // This canvas paints after the list. Consume the event before
                // GPUI's own bubble handler applies its instantaneous offset.
                window.on_mouse_event(move |ev: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hit.should_handle_scroll(window) {
                        return;
                    }
                    let dy = match ev.delta {
                        ScrollDelta::Lines(delta) => delta.y,
                        ScrollDelta::Pixels(delta) => f32::from(delta.y),
                    };
                    let precise = ev.delta.precise();
                    let distance = WheelMotion::distance(dy, precise);
                    if distance == 0. {
                        return;
                    }
                    cx.stop_propagation();
                    if reduced {
                        if scroll.wheel_by(distance) {
                            cx.notify(view);
                        }
                    } else if motion.update(cx, |m, _| m.push(distance, precise, Instant::now())) {
                        animate_wheel(window, motion.downgrade(), scroll.clone(), view);
                    }
                });
            }
            let over = area.should_handle_scroll(window);
            let hot = track.is_hovered(window);
            let active = drag.read(cx).is_some();
            let y = track.bounds.top();
            let width = if active || hot { 6. } else { 4. };
            let mut color = pal.text_secondary;
            color.a = if active {
                0.72
            } else if hot {
                0.55
            } else if over {
                0.32
            } else {
                0.18
            };
            let rect = Bounds::new(
                point(track.bounds.center().x - px(width / 2.), y + px(thumb.top)),
                size(px(width), px(thumb.length)),
            );
            window.paint_quad(fill(rect, color).corner_radii(px(width / 2.)));
            let hit = track.clone();
            let start = drag.clone();
            let jump = target.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hit.is_hovered(window)
                {
                    return;
                }
                let pos = f32::from(ev.position.y - y);
                let mut grab = pos - thumb.top;
                if !(0. ..=thumb.length).contains(&grab) {
                    grab = thumb.length / 2.;
                    jump.seek(thumb.fraction(pos, grab));
                }
                start.update(cx, |s, cx| {
                    *s = Some(grab);
                    cx.notify();
                });
                cx.stop_propagation();
            });
            let motion = drag.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if let Some(grab) = *motion.read(cx) {
                    if ev.dragging() {
                        target.seek(thumb.fraction(f32::from(ev.position.y - y), grab));
                        cx.notify(view);
                        cx.stop_propagation();
                    } else {
                        motion.update(cx, |s, cx| {
                            *s = None;
                            cx.notify();
                        });
                    }
                } else if over != area.should_handle_scroll(window)
                    || hot != track.is_hovered(window)
                {
                    cx.notify(view);
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && ev.button == MouseButton::Left
                    && drag.read(cx).is_some()
                {
                    drag.update(cx, |s, cx| {
                        *s = None;
                        cx.notify();
                    });
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
