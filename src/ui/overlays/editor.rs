use super::*;
use crate::image_editor::{CropRect, EditorDragState};
use gpui::{
    Bounds, ContentMask, CursorStyle, DispatchPhase, HitboxBehavior, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, RenderImage, canvas, fill, point,
    size,
};
use std::sync::Arc;

type Rect = Bounds<Pixels>;
type Position = Point<Pixels>;

fn tool_button(
    label: &'static str,
    icon: &'static str,
    active: bool,
    enabled: bool,
    pal: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let color = if active { pal.accent } else { pal.text_primary };
    div()
        .id(SharedString::from(format!("edit_{label}")))
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .py(px(7.))
        .rounded_full()
        .when(active, |d| d.bg(pal.accent_dim))
        .when(!enabled, |d| d.opacity(0.4))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(on_click)
        })
        .text_size(px(12.5))
        .text_color(color)
        .child(svg().path(icon).size(px(18.)).text_color(color))
        .child(label)
        .into_any_element()
}

pub(super) fn toolbar(
    app: &WaGpuiApp,
    index: usize,
    pal: Palette,
    cx: &Context<WaGpuiApp>,
) -> AnyElement {
    let item = &app.staged_files[index];
    let ready = !app.attachment_busy && app.media_images.contains_key(&*item.path);
    let mut row = div().flex().flex_wrap().items_center().gap(px(3.));
    if item.tool == EditTool::Crop {
        let selection = item.drag.selection;
        return row
            .child(
                div()
                    .text_color(pal.text_secondary)
                    .text_size(px(13.))
                    .mr(px(10.))
                    .child(if selection.is_some() {
                        "Drag a corner to resize or draw a new selection"
                    } else {
                        "Drag over the area you want to keep"
                    }),
            )
            .child(subtle_btn(
                "crop_cancel",
                "Cancel",
                pal,
                cx.listener(|app, _, _, cx| {
                    app.select_edit_tool(EditTool::None, cx);
                }),
            ))
            .child(
                div()
                    .when(!ready || selection.is_none(), |d| d.opacity(0.4))
                    .child(primary_btn(
                        "crop_apply",
                        "Apply crop",
                        pal,
                        cx.listener(move |app, _, _, cx| {
                            if ready && let Some(rect) = selection {
                                app.edit_attachment(
                                    index,
                                    AttachmentEdit::Apply(rect.operation()),
                                    cx,
                                );
                            }
                        }),
                    )),
            )
            .into_any_element();
    }
    for (label, icon, tool) in [
        ("Crop", "icons/crop.svg", EditTool::Crop),
        ("Draw", "icons/edit.svg", EditTool::DrawPen),
        ("Arrow", "icons/arrow.svg", EditTool::HighlightArrow),
        ("Blur", "icons/blur.svg", EditTool::BlurBrush),
    ] {
        row = row.child(tool_button(
            label,
            icon,
            item.tool == tool,
            ready,
            pal,
            cx.listener(move |app, _, _, cx| app.select_edit_tool(tool, cx)),
        ));
    }
    let divider = || {
        div()
            .mx(px(5.))
            .w(px(1.))
            .h(px(20.))
            .bg(pal.border_hairline)
    };
    row = row
        .child(tool_button(
            "Rotate",
            "icons/rotate.svg",
            false,
            ready,
            pal,
            cx.listener(move |app, _, _, cx| {
                app.edit_attachment(index, AttachmentEdit::Apply(ImageEditOp::Rotate90), cx);
            }),
        ))
        .child(divider())
        .child(tool_button(
            "Undo",
            "icons/undo.svg",
            false,
            ready && !item.history.operations().is_empty(),
            pal,
            cx.listener(move |app, _, _, cx| app.edit_attachment(index, AttachmentEdit::Undo, cx)),
        ))
        .child(tool_button(
            "Redo",
            "icons/redo.svg",
            false,
            ready && item.history.can_redo(),
            pal,
            cx.listener(move |app, _, _, cx| app.edit_attachment(index, AttachmentEdit::Redo, cx)),
        ))
        .child(divider());

    for (id, label, op) in [
        (
            "mc_cutout",
            "Cutout BG",
            ImageEditOp::StickerCutout { tolerance: 34 },
        ),
        ("mc_circle", "Circle Mask", ImageEditOp::CircleMask),
    ] {
        row = row.child(subtle_btn(
            id,
            label,
            pal,
            cx.listener(move |app, _, _, cx| {
                app.edit_attachment(index, AttachmentEdit::Apply(op.clone()), cx);
            }),
        ));
    }
    if !item.caption.trim().is_empty() {
        row = row.child(subtle_btn(
            "mc_text",
            "Stamp caption",
            pal,
            cx.listener(move |app, _, _, cx| {
                let text = app.media_caption_input.read(cx).value().trim().to_owned();
                if !text.is_empty() {
                    app.edit_attachment(
                        index,
                        AttachmentEdit::Apply(ImageEditOp::TextLabel {
                            text,
                            x_norm: 0.5,
                            y_norm: 0.82,
                            color: [255; 4],
                        }),
                        cx,
                    );
                }
            }),
        ));
    }
    row.child(subtle_btn(
        "mc_as_stk",
        "Send as Sticker",
        pal,
        cx.listener(move |app, _, _, cx| {
            app.edit_attachment(index, AttachmentEdit::Sticker, cx);
        }),
    ))
    .into_any_element()
}

// Both painting and hit testing use this rectangle, not the letterboxed canvas.
fn image_bounds(bounds: Rect, frame: &RenderImage, scale: f32) -> Rect {
    let pixels = frame.size(0);
    let (w, h) = (pixels.width.0 as f32, pixels.height.0 as f32);
    let factor = (f32::from(bounds.size.width) / w)
        .min(f32::from(bounds.size.height) / h)
        .min(1. / scale);
    let snap = |v: f32| px((v * scale).round() / scale);
    let width = snap(w * factor).max(px(1. / scale));
    let height = snap(h * factor).max(px(1. / scale));
    let origin = point(
        snap((bounds.center().x - width / 2.).into()),
        snap((bounds.center().y - height / 2.).into()),
    );
    Bounds::new(origin, size(width, height))
}

fn normalized(rect: Rect, position: Position) -> (f32, f32) {
    let pos = position - rect.origin;
    (
        (pos.x / rect.size.width).clamp(0., 1.),
        (pos.y / rect.size.height).clamp(0., 1.),
    )
}

fn position(rect: Rect, (x, y): (f32, f32)) -> Position {
    rect.origin + point(rect.size.width * x, rect.size.height * y)
}

fn paint_crop(window: &mut Window, rect: Rect, selection: CropRect) {
    let a = position(rect, selection.min);
    let b = position(rect, selection.max);
    let (w, h) = (b.x - a.x, b.y - a.y);
    let mut quad = |x, y, width, height, color| {
        if width > px(0.) && height > px(0.) {
            window.paint_quad(fill(
                Bounds::new(point(x, y), size(width, height)),
                rgba(color),
            ));
        }
    };
    let shade = 0x00000099;
    quad(
        rect.left(),
        rect.top(),
        rect.size.width,
        a.y - rect.top(),
        shade,
    );
    quad(
        rect.left(),
        b.y,
        rect.size.width,
        rect.bottom() - b.y,
        shade,
    );
    quad(rect.left(), a.y, a.x - rect.left(), h, shade);
    quad(b.x, a.y, rect.right() - b.x, h, shade);
    for fraction in [0., 1. / 3., 2. / 3., 1.] {
        let color = if fraction == 0. || fraction == 1. {
            0xffffffff
        } else {
            0xffffff99
        };
        quad(a.x + w * fraction, a.y, px(1.), h, color);
        quad(a.x, a.y + h * fraction, w, px(1.), color);
    }
    for x in [a.x, b.x] {
        for y in [a.y, b.y] {
            quad(x - px(5.), y - px(5.), px(10.), px(10.), 0x00000099);
            quad(x - px(4.), y - px(4.), px(8.), px(8.), 0xffffffff);
        }
    }
}

fn paint_gesture(
    window: &mut Window,
    rect: Rect,
    frame: &RenderImage,
    tool: EditTool,
    drag: &EditorDragState,
) {
    if tool == EditTool::Crop {
        if let Some(selection) = drag.crop_rect() {
            paint_crop(window, rect, selection);
        }
        return;
    }
    let (Some(start), Some(end)) = (drag.start, drag.current) else {
        return;
    };
    let pixels = frame.size(0);
    let short = pixels.width.0.min(pixels.height.0) as f32;
    let scale = f32::from(rect.size.width) / pixels.width.0 as f32;
    let (radius, color) = match tool {
        EditTool::DrawPen => ((short * 0.01).clamp(3., 12.), 0x21c063ff),
        EditTool::BlurBrush => ((short * 0.045).clamp(8., 96.), 0x70828dcc),
        EditTool::HighlightArrow => ((short * 0.012).clamp(3., 14.), 0xff3b30ff),
        _ => return,
    };
    let radius = (radius * scale).max(0.5);
    let mut path = PathBuilder::stroke(px(2. * radius));
    let a = position(rect, start);
    let b = position(rect, end);
    path.move_to(a);
    if tool == EditTool::HighlightArrow {
        path.line_to(b);
        let (dx, dy) = (f32::from(b.x - a.x), f32::from(b.y - a.y));
        let length = dx.hypot(dy).max(0.01);
        let head = (4.5 * radius / length).min(0.45);
        for side in [-0.55, 0.55] {
            path.move_to(b);
            path.line_to(b - point(px((dx + side * dy) * head), px((dy - side * dx) * head)));
        }
    } else {
        for &pt in drag.stroke.iter().skip(1) {
            path.line_to(position(rect, pt));
        }
        window.paint_quad(
            fill(
                Bounds::new(
                    b - point(px(radius), px(radius)),
                    size(px(2. * radius), px(2. * radius)),
                ),
                rgba(color),
            )
            .corner_radii(px(radius)),
        );
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, rgba(color));
    }
}

pub(super) fn render(
    app: &WaGpuiApp,
    index: usize,
    frame: Arc<RenderImage>,
    cx: &Context<WaGpuiApp>,
) -> AnyElement {
    let item = &app.staged_files[index];
    let tool = item.tool;
    let drag = item.drag.clone();
    let interactive = !app.attachment_busy && tool != EditTool::None;
    let owner = cx.weak_entity();
    let layout_frame = frame.clone();
    canvas(
        move |bounds, window, _| {
            let rect = image_bounds(bounds, &layout_frame, window.scale_factor());
            (rect, window.insert_hitbox(rect, HitboxBehavior::Normal))
        },
        move |_, (rect, hit), window, _| {
            let _ = window.paint_image(rect, Default::default(), frame.clone(), 0, false);
            window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
                paint_gesture(window, rect, &frame, tool, &drag);
            });
            if !interactive {
                return;
            }
            window.set_cursor_style(CursorStyle::Crosshair, &hit);
            let down = owner.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hit.is_hovered(window)
                {
                    return;
                }
                let _ = down.update(cx, |app, cx| {
                    let Some(item) = app.staged_files.get_mut(index) else {
                        return;
                    };
                    let pt = normalized(rect, ev.position);
                    if tool == EditTool::Crop {
                        item.drag.begin_crop(
                            pt,
                            (px(12.) / rect.size.width, px(12.) / rect.size.height),
                        );
                    } else {
                        item.drag.begin(pt);
                    }
                    cx.notify();
                });
                cx.stop_propagation();
            });
            let motion = owner.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || !ev.dragging() {
                    return;
                }
                let _ = motion.update(cx, |app, cx| {
                    let Some(item) = app.staged_files.get_mut(index) else {
                        return;
                    };
                    if item.drag.dragging {
                        item.drag.move_to(tool, normalized(rect, ev.position));
                        cx.notify();
                    }
                });
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                    return;
                }
                let _ = owner.update(cx, |app, cx| {
                    let Some(item) = app.staged_files.get_mut(index) else {
                        return;
                    };
                    if !item.drag.dragging {
                        return;
                    }
                    item.drag.move_to(tool, normalized(rect, ev.position));
                    if let Some(op) = item.drag.finish(tool) {
                        app.edit_attachment(index, AttachmentEdit::Apply(op), cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                });
            });
        },
    )
    .size_full()
    .into_any_element()
}
