use super::*;
use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, HitboxBehavior, HitboxId, MouseMoveEvent,
    Pixels, Rgba, TextLayout, Window, canvas,
};
use std::{cell::Cell, rc::Rc};

// The same message can be on screen twice (timeline and info drawer).
// Share a hitbox only within this instance, never by message ID.
#[derive(Clone, Default)]
pub(super) struct Blur {
    sigma: Option<f32>,
    target: Option<Rc<Cell<Option<HitboxId>>>>,
}

impl Blur {
    pub fn new(config: crate::types::PrivacyBlurConfig) -> Self {
        Self {
            sigma: config.enabled.then(|| config.strength.sigma_px()),
            target: (config.enabled && config.unblur_on_hover).then(Default::default),
        }
    }

    pub fn when_enabled(&self, enabled: bool) -> Self {
        if enabled {
            self.clone()
        } else {
            Self::default()
        }
    }

    pub fn hover_target(&self) -> Option<AnyElement> {
        let target = self.target.clone()?;
        Some(
            canvas(
                move |bounds, window, _| {
                    let id = window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
                    target.set(Some(id));
                    id
                },
                |_, id, window, _| {
                    let hovered = id.is_hovered(window);
                    let view = window.current_view();
                    window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && id.is_hovered(window) != hovered {
                            cx.notify(view);
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }

    fn protect(
        &self,
        content: impl IntoElement,
        paint: impl FnOnce(Bounds<Pixels>, f32, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let content = content.into_any_element();
        let Some(sigma) = self.sigma else {
            return content;
        };
        Protected {
            content,
            target: self.target.clone(),
            paint: Some(move |bounds, window: &mut Window, cx: &mut App| {
                paint(bounds, sigma, window, cx);
            }),
        }
        .into_any_element()
    }

    pub fn text(&self, value: impl Into<SharedString>) -> AnyElement {
        let text = StyledText::new(value);
        let layout = text.layout().clone();
        self.formatted(text, layout, None)
    }

    pub fn formatted(
        &self,
        content: impl IntoElement,
        layout: TextLayout,
        color: Option<Rgba>,
    ) -> AnyElement {
        self.protect(content, move |_, sigma, window, cx| {
            let color = color.unwrap_or_else(|| window.text_style().color.into());
            canvas_fx::paint_blurred_layout(&layout, color, sigma, window, cx);
        })
    }

    pub fn jumbo(&self, emoji: String) -> AnyElement {
        const SIZE: f32 = 42.;
        if let Some(sigma) = self.sigma {
            let Some(tile) = emoji_sprites::blurred_tile(&emoji, SIZE, sigma) else {
                return div()
                    .text_size(px(SIZE))
                    .line_height(px(SIZE))
                    .child(self.text(emoji))
                    .into_any_element();
            };
            return self.image(
                emoji_sprites::render_emoji_cached_gpui(&emoji, SIZE),
                Some(tile),
                ObjectFit::Contain,
                0.,
            );
        }
        emoji_sprites::render_emoji_cached_gpui(&emoji, SIZE)
    }

    pub fn image(
        &self,
        content: impl IntoElement,
        blurred: Option<Arc<RenderImage>>,
        fit: ObjectFit,
        radius: f32,
    ) -> AnyElement {
        self.protect(content, move |bounds, _, window, _| {
            // Never fall back to the clear frame while a blur job is pending.
            if let Some(image) = blurred {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    let rect = fit.get_bounds(bounds, image.size(0));
                    let _ = window.paint_image(rect, px(radius).into(), image, 0, false);
                });
            }
        })
    }
}

struct Protected<F> {
    content: AnyElement,
    target: Option<Rc<Cell<Option<HitboxId>>>>,
    paint: Option<F>,
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> IntoElement for Protected<F> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> Element for Protected<F> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        // Reuse the actual layout node, including its flex constraints and line breaks.
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.content.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // GPUI resolves hit testing after prepaint, including clipping and scrolling.
        if window.is_window_active()
            && window.is_window_hovered()
            && self
                .target
                .as_ref()
                .and_then(|id| id.get())
                .is_some_and(|id| id.is_hovered(window))
        {
            self.content.paint(window, cx);
        } else if let Some(paint) = self.paint.take() {
            paint(bounds, window, cx);
        }
    }
}
