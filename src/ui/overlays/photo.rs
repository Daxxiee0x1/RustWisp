use super::*;
use crate::preview_layout::PhotoView;
use gpui::{
    Bounds, CursorStyle, DispatchPhase, HitboxBehavior, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderImage, ScrollWheelEvent, canvas, point, size,
};
use std::sync::Arc;

pub(in crate::ui) fn render(
    frame: Arc<RenderImage>,
    mut view: PhotoView,
    cx: &Context<WaGpuiApp>,
) -> AnyElement {
    let owner = cx.weak_entity();
    canvas(
        |bounds, window, cx| {
            let drag = window.use_keyed_state("photo-pan", cx, |_, _| None::<Point<Pixels>>);
            (window.insert_hitbox(bounds, HitboxBehavior::Normal), drag)
        },
        move |bounds, (hit, drag), window, cx| {
            if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }
            let fit = ObjectFit::Contain.get_bounds(bounds, frame.size(0)).size;
            let viewport = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
            let fitted = [f32::from(fit.width), f32::from(fit.height)];
            view.constrain(viewport, fitted);
            let scaled = size(fit.width * view.zoom, fit.height * view.zoom);
            let center = bounds.center();
            let origin = point(
                center.x + px(view.offset[0]) - scaled.width / 2.,
                center.y + px(view.offset[1]) - scaled.height / 2.,
            );
            let _ = window.paint_image(Bounds::new(origin, scaled), Default::default(), frame, 0, false);

            let wheel = owner.clone();
            let wheel_hit = hit.clone();
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !wheel_hit.should_handle_scroll(window) {
                    return;
                }
                cx.stop_propagation();
                let dy = f32::from(event.delta.pixel_delta(px(40.)).y);
                if dy == 0. {
                    return;
                }
                let anchor = event.position - center;
                let _ = wheel.update(cx, |app, cx| {
                    app.lightbox_view.wheel(
                        dy,
                        [anchor.x.into(), anchor.y.into()],
                        viewport,
                        fitted,
                    );
                    cx.notify();
                });
            });
            if view.zoom <= 1. {
                if drag.read(cx).is_some() {
                    drag.update(cx, |last, _| *last = None);
                }
                return;
            }
            let active = drag.read(cx).is_some();
            window.set_cursor_style(if active { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }, &hit);
            let start = drag.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left && hit.is_hovered(window) {
                    start.update(cx, |last, cx| {
                        *last = Some(ev.position);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            });
            let motion = drag.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || !ev.dragging() {
                    return;
                }
                let Some(last) = *motion.read(cx) else { return };
                let delta = ev.position - last;
                motion.update(cx, |last, _| *last = Some(ev.position));
                let _ = owner.update(cx, |app, cx| {
                    let view = &mut app.lightbox_view;
                    view.offset[0] += f32::from(delta.x);
                    view.offset[1] += f32::from(delta.y);
                    view.constrain(viewport, fitted);
                    cx.notify();
                });
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left && drag.read(cx).is_some() {
                    drag.update(cx, |last, cx| {
                        *last = None;
                        cx.notify();
                    });
                }
            });
        },
    ).size_full().into_any_element()
}
