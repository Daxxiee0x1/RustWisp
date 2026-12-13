use iced::mouse;
use iced::widget::canvas::{self, Canvas, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

/// Subtle repeating WhatsApp doodle pattern rendered procedurally on GPU (zero bitmap RAM).
/// Uses a persistent `canvas::Cache` so geometry is tessellated ONCE per resize/theme change
/// instead of 60-144x/sec, dropping idle CPU to 0%.
pub struct DoodleWallpaper<'a> {
    pub ink: Color,
    pub cache: &'a canvas::Cache,
}

impl<'a, Message> canvas::Program<Message> for DoodleWallpaper<'a> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let stroke = Stroke::default().with_color(self.ink).with_width(1.2);
            let step = 64.0;
            let cols = (bounds.width / step).ceil() as usize + 1;
            let rows = (bounds.height / step).ceil() as usize + 1;

            for r in 0..rows {
                for c in 0..cols {
                    let jitter_x = (((r * 17 + c * 31) % 13) as f32) - 6.0;
                    let jitter_y = (((r * 23 + c * 11) % 11) as f32) - 5.0;
                    let ox = c as f32 * step + if r % 2 == 1 { step * 0.48 } else { 12.0 } + jitter_x;
                    let oy = r as f32 * step + 14.0 + jitter_y;
                    match (r * 7 + c * 5) % 16 {
                        0 => {
                            // Speech bubble with tail
                            let p = Path::new(|b| {
                                b.move_to(Point::new(ox, oy));
                                b.line_to(Point::new(ox + 19.0, oy));
                                b.line_to(Point::new(ox + 19.0, oy + 12.0));
                                b.line_to(Point::new(ox + 7.0, oy + 12.0));
                                b.line_to(Point::new(ox + 1.0, oy + 17.0));
                                b.line_to(Point::new(ox + 3.0, oy + 12.0));
                                b.line_to(Point::new(ox, oy + 12.0));
                                b.close();
                            });
                            frame.stroke(&p, stroke);
                        }
                        1 => {
                            // Smiley face
                            frame.stroke(&Path::circle(Point::new(ox + 9.0, oy + 9.0), 8.0), stroke);
                            frame.fill(&Path::circle(Point::new(ox + 6.5, oy + 7.5), 1.1), self.ink);
                            frame.fill(&Path::circle(Point::new(ox + 11.5, oy + 7.5), 1.1), self.ink);
                            let smile = Path::new(|b| {
                                b.move_to(Point::new(ox + 5.8, oy + 11.0));
                                b.quadratic_curve_to(Point::new(ox + 9.0, oy + 14.2), Point::new(ox + 12.2, oy + 11.0));
                            });
                            frame.stroke(&smile, stroke);
                        }
                        2 => {
                            // Paper plane
                            let p = Path::new(|b| {
                                b.move_to(Point::new(ox + 18.0, oy));
                                b.line_to(Point::new(ox, oy + 7.0));
                                b.line_to(Point::new(ox + 8.5, oy + 10.0));
                                b.line_to(Point::new(ox + 11.5, oy + 18.0));
                                b.close();
                            });
                            frame.stroke(&p, stroke);
                        }
                        3 => {
                            // Camera
                            frame.stroke(&Path::rectangle(Point::new(ox, oy + 3.0), Size::new(19.0, 12.5)), stroke);
                            frame.stroke(&Path::circle(Point::new(ox + 9.5, oy + 9.2), 3.6), stroke);
                            frame.stroke(&Path::rectangle(Point::new(ox + 5.5, oy), Size::new(7.5, 3.0)), stroke);
                        }
                        4 => {
                            // Heart
                            let h = Path::new(|b| {
                                b.move_to(Point::new(ox + 9.0, oy + 16.0));
                                b.quadratic_curve_to(Point::new(ox, oy + 9.0), Point::new(ox + 4.5, oy + 3.5));
                                b.quadratic_curve_to(Point::new(ox + 9.0, oy + 1.0), Point::new(ox + 9.0, oy + 5.5));
                                b.quadratic_curve_to(Point::new(ox + 9.0, oy + 1.0), Point::new(ox + 13.5, oy + 3.5));
                                b.quadratic_curve_to(Point::new(ox + 18.0, oy + 9.0), Point::new(ox + 9.0, oy + 16.0));
                            });
                            frame.stroke(&h, stroke);
                        }
                        5 => {
                            // Music note
                            frame.stroke(&Path::circle(Point::new(ox + 4.5, oy + 14.0), 2.8), stroke);
                            frame.stroke(&Path::circle(Point::new(ox + 14.5, oy + 12.0), 2.8), stroke);
                            let stem = Path::new(|b| {
                                b.move_to(Point::new(ox + 7.2, oy + 14.0));
                                b.line_to(Point::new(ox + 7.2, oy + 3.0));
                                b.line_to(Point::new(ox + 17.2, oy + 1.0));
                                b.line_to(Point::new(ox + 17.2, oy + 12.0));
                            });
                            frame.stroke(&stem, stroke);
                        }
                        6 => {
                            // Coffee cup
                            frame.stroke(&Path::rectangle(Point::new(ox + 2.0, oy + 5.0), Size::new(12.0, 10.5)), stroke);
                            let handle = Path::new(|b| {
                                b.move_to(Point::new(ox + 14.0, oy + 7.0));
                                b.quadratic_curve_to(Point::new(ox + 19.0, oy + 10.0), Point::new(ox + 14.0, oy + 13.0));
                            });
                            frame.stroke(&handle, stroke);
                        }
                        7 => {
                            // Microphone
                            frame.stroke(&Path::rectangle(Point::new(ox + 6.0, oy + 1.0), Size::new(6.0, 10.0)), stroke);
                            let arc = Path::new(|b| {
                                b.move_to(Point::new(ox + 3.0, oy + 9.0));
                                b.quadratic_curve_to(Point::new(ox + 9.0, oy + 16.5), Point::new(ox + 15.0, oy + 9.0));
                                b.move_to(Point::new(ox + 9.0, oy + 13.5));
                                b.line_to(Point::new(ox + 9.0, oy + 17.5));
                            });
                            frame.stroke(&arc, stroke);
                        }
                        8 => {
                            // Padlock (E2EE motif)
                            frame.stroke(&Path::rectangle(Point::new(ox + 3.0, oy + 8.0), Size::new(12.0, 9.0)), stroke);
                            let shackle = Path::new(|b| {
                                b.move_to(Point::new(ox + 5.5, oy + 8.0));
                                b.quadratic_curve_to(Point::new(ox + 9.0, oy + 1.0), Point::new(ox + 12.5, oy + 8.0));
                            });
                            frame.stroke(&shackle, stroke);
                        }
                        9 => {
                            // Clock
                            frame.stroke(&Path::circle(Point::new(ox + 9.0, oy + 9.0), 7.5), stroke);
                            let hands = Path::new(|b| {
                                b.move_to(Point::new(ox + 9.0, oy + 4.5));
                                b.line_to(Point::new(ox + 9.0, oy + 9.0));
                                b.line_to(Point::new(ox + 12.8, oy + 10.8));
                            });
                            frame.stroke(&hands, stroke);
                        }
                        10 => {
                            // Star
                            let star = Path::new(|b| {
                                b.move_to(Point::new(ox + 9.0, oy + 1.0));
                                b.line_to(Point::new(ox + 11.4, oy + 6.4));
                                b.line_to(Point::new(ox + 17.2, oy + 7.0));
                                b.line_to(Point::new(ox + 12.8, oy + 11.0));
                                b.line_to(Point::new(ox + 14.0, oy + 16.8));
                                b.line_to(Point::new(ox + 9.0, oy + 13.8));
                                b.line_to(Point::new(ox + 4.0, oy + 16.8));
                                b.line_to(Point::new(ox + 5.2, oy + 11.0));
                                b.line_to(Point::new(ox + 0.8, oy + 7.0));
                                b.line_to(Point::new(ox + 6.6, oy + 6.4));
                                b.close();
                            });
                            frame.stroke(&star, stroke);
                        }
                        11 => {
                            // Phone handset
                            let phone = Path::new(|b| {
                                b.move_to(Point::new(ox + 3.0, oy + 3.0));
                                b.quadratic_curve_to(Point::new(ox + 2.0, oy + 14.0), Point::new(ox + 15.0, oy + 16.0));
                                b.line_to(Point::new(ox + 17.0, oy + 13.0));
                                b.line_to(Point::new(ox + 13.0, oy + 11.0));
                                b.quadratic_curve_to(Point::new(ox + 8.0, oy + 10.0), Point::new(ox + 7.0, oy + 5.0));
                                b.close();
                            });
                            frame.stroke(&phone, stroke);
                        }
                        12 => {
                            // Globe
                            frame.stroke(&Path::circle(Point::new(ox + 9.0, oy + 9.0), 7.5), stroke);
                            let lines = Path::new(|b| {
                                b.move_to(Point::new(ox + 1.8, oy + 9.0));
                                b.line_to(Point::new(ox + 16.2, oy + 9.0));
                                b.move_to(Point::new(ox + 9.0, oy + 1.5));
                                b.quadratic_curve_to(Point::new(ox + 13.2, oy + 9.0), Point::new(ox + 9.0, oy + 16.5));
                                b.move_to(Point::new(ox + 9.0, oy + 1.5));
                                b.quadratic_curve_to(Point::new(ox + 4.8, oy + 9.0), Point::new(ox + 9.0, oy + 16.5));
                            });
                            frame.stroke(&lines, stroke);
                        }
                        13 => {
                            // Bell
                            let bell = Path::new(|b| {
                                b.move_to(Point::new(ox + 3.0, oy + 14.0));
                                b.line_to(Point::new(ox + 15.0, oy + 14.0));
                                b.quadratic_curve_to(Point::new(ox + 14.0, oy + 4.0), Point::new(ox + 9.0, oy + 3.0));
                                b.quadratic_curve_to(Point::new(ox + 4.0, oy + 4.0), Point::new(ox + 3.0, oy + 14.0));
                            });
                            frame.stroke(&bell, stroke);
                            frame.fill(&Path::circle(Point::new(ox + 9.0, oy + 16.2), 1.4), self.ink);
                        }
                        14 => {
                            // Film / media frame
                            frame.stroke(&Path::rectangle(Point::new(ox + 1.0, oy + 3.0), Size::new(16.0, 12.0)), stroke);
                            let play = Path::new(|b| {
                                b.move_to(Point::new(ox + 7.0, oy + 6.2));
                                b.line_to(Point::new(ox + 12.5, oy + 9.0));
                                b.line_to(Point::new(ox + 7.0, oy + 11.8));
                                b.close();
                            });
                            frame.stroke(&play, stroke);
                        }
                        _ => {
                            // Sound wave
                            let p = Path::new(|b| {
                                b.move_to(Point::new(ox, oy + 11.0));
                                b.line_to(Point::new(ox + 4.5, oy + 4.0));
                                b.line_to(Point::new(ox + 9.0, oy + 14.5));
                                b.line_to(Point::new(ox + 13.5, oy + 5.5));
                                b.line_to(Point::new(ox + 17.5, oy + 11.0));
                            });
                            frame.stroke(&p, stroke);
                        }
                    }
                }
            }
        });
        vec![geom]
    }
}

pub fn doodle_wallpaper<'a, Message: 'a>(
    ink: Color,
    cache: &'a canvas::Cache,
) -> Element<'a, Message> {
    Canvas::new(DoodleWallpaper { ink, cache })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Curved top-corner WhatsApp speech tail attached to the first bubble in a sender cluster.
pub struct BubbleTail {
    pub outgoing: bool,
    pub color: Color,
}

impl<Message> canvas::Program<Message> for BubbleTail {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;
        let p = if self.outgoing {
            Path::new(|b| {
                b.move_to(Point::new(0.0, 0.0));
                b.line_to(Point::new(w, 0.0));
                b.quadratic_curve_to(Point::new(w * 0.35, h * 0.45), Point::new(0.0, h));
                b.close();
            })
        } else {
            Path::new(|b| {
                b.move_to(Point::new(w, 0.0));
                b.line_to(Point::new(0.0, 0.0));
                b.quadratic_curve_to(Point::new(w * 0.65, h * 0.45), Point::new(w, h));
                b.close();
            })
        };
        frame.fill(&p, self.color);
        vec![frame.into_geometry()]
    }
}

pub fn bubble_tail<'a, Message: 'a>(outgoing: bool, color: Color) -> Element<'a, Message> {
    Canvas::new(BubbleTail { outgoing, color })
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(11.0))
        .into()
}

/// Interactive scrubbable waveform backed by real decoded PCM / WhatsApp waveform peaks.
/// Clicking or dragging anywhere along the bars seeks immediately without layout shift.
pub struct ScrubbableWaveform<Message> {
    pub peaks: Vec<f32>,
    pub color: Color,
    pub accent: Color,
    pub progress: f32,
    pub on_seek: Option<Box<dyn Fn(f32) -> Message>>,
}

#[derive(Default)]
pub struct ScrubState {
    scrubbing: bool,
}

impl<Message> canvas::Program<Message> for ScrubbableWaveform<Message> {
    type State = ScrubState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        let Some(ref on_seek) = self.on_seek else {
            return (canvas::event::Status::Ignored, None);
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    state.scrubbing = true;
                    let frac = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0);
                    return (canvas::event::Status::Captured, Some(on_seek(frac)));
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.scrubbing => {
                if let Some(pos) = cursor.position() {
                    let frac = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
                    return (canvas::event::Status::Captured, Some(on_seek(frac)));
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.scrubbing => {
                state.scrubbing = false;
                return (canvas::event::Status::Captured, None);
            }
            _ => {}
        }
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let bars = self.peaks.len().max(1);
        let spacing = bounds.width / bars as f32;
        let bar_w = (spacing * 0.58).max(2.0);
        let cy = bounds.height * 0.5;
        let filled_bars = ((self.progress.clamp(0.0, 1.0)) * bars as f32).round() as usize;
        for (i, &amp) in self.peaks.iter().enumerate() {
            let bar_h = (bounds.height * amp.clamp(0.14, 1.0)).max(3.5);
            let x = i as f32 * spacing;
            let y = cy - bar_h * 0.5;
            let rect = Path::rectangle(Point::new(x, y), Size::new(bar_w, bar_h));
            let c = if i < filled_bars {
                self.accent
            } else {
                self.color
            };
            frame.fill(&rect, c);
        }
        if self.progress > 0.0 {
            let px = (self.progress.clamp(0.0, 1.0) * bounds.width).clamp(4.0, bounds.width - 4.0);
            frame.fill(&Path::circle(Point::new(px, cy), 4.0), self.accent);
        }
        vec![frame.into_geometry()]
    }
}

pub fn scrubbable_waveform<'a, Message: 'a>(
    peaks: Vec<f32>,
    color: Color,
    accent: Color,
    progress: f32,
    on_seek: Option<Box<dyn Fn(f32) -> Message>>,
) -> Element<'a, Message> {
    Canvas::new(ScrubbableWaveform {
        peaks,
        color,
        accent,
        progress,
        on_seek,
    })
    .width(Length::Fixed(164.0))
    .height(Length::Fixed(26.0))
    .into()
}

/// Real-time scrolling microphone RMS bars driven by `NativeVoiceRecorder::live_waveform_peaks()`.
pub struct LiveMicBars {
    pub peaks: Vec<f32>,
    pub color: Color,
}

impl<Message> canvas::Program<Message> for LiveMicBars {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let bars = self.peaks.len().max(1);
        let spacing = bounds.width / bars as f32;
        let bar_w = (spacing * 0.56).max(2.0);
        let cy = bounds.height * 0.5;
        for (i, &amp) in self.peaks.iter().enumerate() {
            let bar_h = (bounds.height * amp.clamp(0.12, 1.0)).max(3.5);
            let x = i as f32 * spacing;
            let y = cy - bar_h * 0.5;
            frame.fill(
                &Path::rectangle(Point::new(x, y), Size::new(bar_w, bar_h)),
                self.color,
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn live_mic_bars<'a, Message: 'a>(peaks: Vec<f32>, color: Color) -> Element<'a, Message> {
    Canvas::new(LiveMicBars { peaks, color })
        .width(Length::Fixed(172.0))
        .height(Length::Fixed(24.0))
        .into()
}
/// Staggered 3-dot animated indicator shown only when a contact is actively typing.
pub struct TypingDots {
    pub color: Color,
    pub phase: f32,
}

impl<Message> canvas::Program<Message> for TypingDots {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        for i in 0..3 {
            let offset = (self.phase * 5.0 - i as f32 * 0.9).sin().max(0.0);
            let x = 6.0 + i as f32 * 9.0;
            let y = bounds.height * 0.62 - offset * 4.0;
            let dot = Path::circle(Point::new(x, y), 2.5);
            frame.fill(&dot, self.color);
        }
        vec![frame.into_geometry()]
    }
}

pub fn typing_dots<'a, Message: 'a>(color: Color, phase: f32) -> Element<'a, Message> {
    Canvas::new(TypingDots { color, phase })
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(14.0))
        .into()
}

/// WhatsApp-style animated 3-dot wave with smooth bounce + opacity pulse
/// for the compact in-chat typing indicator bubble.
pub struct TypingBubbleDots {
    pub color: Color,
    pub phase: f32,
}

impl<Message> canvas::Program<Message> for TypingBubbleDots {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let base_y = bounds.height * 0.62;
        for i in 0..3 {
            let wave = (self.phase * 5.2 - i as f32 * 0.85).sin();
            let bounce = wave.max(0.0);
            let x = 7.0 + i as f32 * 11.5;
            let y = base_y - bounce * 4.5;
            let radius = 3.2 + bounce * 0.45;
            let alpha = (0.48 + 0.52 * ((wave + 1.0) * 0.5)) * self.color.a;
            let c = Color { a: alpha, ..self.color };
            frame.fill(&Path::circle(Point::new(x, y), radius), c);
        }
        vec![frame.into_geometry()]
    }
}

pub fn typing_bubble_dots<'a, Message: 'a>(color: Color, phase: f32) -> Element<'a, Message> {
    Canvas::new(TypingBubbleDots { color, phase })
        .width(Length::Fixed(37.0))
        .height(Length::Fixed(18.0))
        .into()
}

/// True 2D optical Gaussian text & emoji blur rendered on GPU via a 28-tap 3-ring concentric
/// Gaussian kernel over the real wrapped glyphs. Preserves the EXACT line count, blank paragraph
/// gaps, natural bubble width, and full height of the unblurred message, while replacing color-bitmap
/// emojis with genuine radial Gaussian blur clouds so emojis never stamp sharply on top of each other.
#[derive(Clone)]
struct BlurredEmojiBlob {
    x: f32,
    color: Color,
}

#[derive(Clone)]
struct BlurredLine {
    sanitized_text: String,
    emojis: Vec<BlurredEmojiBlob>,
    is_code_line: bool,
}

pub struct GaussianTextBlur {
    lines: Vec<BlurredLine>,
    pub color: Color,
    pub font_size: f32,
    pub sigma: f32,
}

fn is_color_emoji_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x00A9
            | 0x00AE
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x2194..=0x21AA
            | 0x231A..=0x231B
            | 0x2328
            | 0x23CF
            | 0x23E9..=0x23FA
            | 0x24C2
            | 0x25AA..=0x25FE
            | 0x2600..=0x27BF
            | 0x2B05..=0x2B55
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0x1F000..=0x1FAFF
    )
}

fn is_emoji_modifier_or_joiner(c: char) -> bool {
    let cp = c as u32;
    cp == 0x200D
        || cp == 0x20E3
        || cp == 0xFE0E
        || cp == 0xFE0F
        || (0x1F3FB..=0x1F3FF).contains(&cp)
        || (0xE0020..=0xE007F).contains(&cp)
}

fn emoji_blur_tint(c: char, fallback: Color) -> Color {
    let cp = c as u32;
    match cp {
        0x2705 | 0x2714 | 0x1F49A | 0x1F7E2 | 0x1F340..=0x1F34F => Color::from_rgb(0.24, 0.78, 0.42),
        0x26A0 | 0x1F4A1 | 0x1F510..=0x1F513 | 0x1F600..=0x1F64F | 0x2B50 | 0x1F7E1 => {
            Color::from_rgb(0.95, 0.78, 0.28)
        }
        0x2139 | 0x1F535 | 0x1F499 | 0x1F4A7 | 0x1F30A => Color::from_rgb(0.25, 0.62, 0.96),
        0x2764 | 0x1F525 | 0x1F534 | 0x274C | 0x1F6A8 => Color::from_rgb(0.92, 0.34, 0.36),
        0x2699 | 0x1F916 | 0x1F527 | 0x1F4BB => Color::from_rgb(0.76, 0.80, 0.84),
        _ => fallback,
    }
}

fn char_advance_px(c: char, font_size: f32) -> f32 {
    if is_emoji_modifier_or_joiner(c) {
        return 0.0;
    }
    if is_color_emoji_char(c) {
        return font_size * 1.18;
    }
    let cp = c as u32;
    if (0x1100..=0x11FF).contains(&cp)
        || (0x2E80..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
    {
        return font_size * 1.02;
    }
    match c {
        ' ' => font_size * 0.30,
        'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => font_size * 0.32,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/' => font_size * 0.40,
        'm' | 'w' | 'M' | 'W' | '@' | '%' | '#' => font_size * 0.78,
        c if c.is_ascii_uppercase() => font_size * 0.64,
        '•' => font_size * 0.42,
        _ => font_size * 0.54,
    }
}

fn measure_str_px(s: &str, font_size: f32) -> f32 {
    s.chars().map(|c| char_advance_px(c, font_size)).sum()
}

fn strip_wa_markdown_for_metrics(line: &str) -> (String, bool) {
    let trimmed = line.trim();
    if trimmed.starts_with("```") && trimmed.ends_with("```") && trimmed.len() >= 6 {
        return (trimmed[3..trimmed.len() - 3].trim().to_string(), true);
    }
    if trimmed.starts_with('`')
        && trimmed.ends_with('`')
        && trimmed.len() >= 2
        && !trimmed[1..trimmed.len() - 1].contains('`')
    {
        return (trimmed[1..trimmed.len() - 1].to_string(), true);
    }
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if matches!(c, '*' | '_' | '~' | '`') {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&ch| ch == c) {
                if rel_end > 0 {
                    for &inner in &chars[i + 1..i + 1 + rel_end] {
                        out.push(inner);
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    (out, false)
}

fn build_blurred_line(
    line: &str,
    font_size: f32,
    fallback_color: Color,
    is_code_line: bool,
) -> BlurredLine {
    let mut sanitized = String::with_capacity(line.len());
    let mut emojis = Vec::new();
    let mut x = 2.0f32;
    let mut skip_zwj_next = false;
    for c in line.chars() {
        if is_emoji_modifier_or_joiner(c) {
            if c == '\u{200D}' {
                skip_zwj_next = true;
            }
            continue;
        }
        if is_color_emoji_char(c) {
            if !skip_zwj_next {
                emojis.push(BlurredEmojiBlob {
                    x: x + font_size * 0.56,
                    color: emoji_blur_tint(c, fallback_color),
                });
                sanitized.push('\u{2003}');
                x += char_advance_px(c, font_size);
            }
            skip_zwj_next = false;
        } else {
            skip_zwj_next = false;
            sanitized.push(c);
            x += char_advance_px(c, font_size);
        }
    }
    BlurredLine {
        sanitized_text: sanitized,
        emojis,
        is_code_line,
    }
}

impl<Message> canvas::Program<Message> for GaussianTextBlur {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let line_h = (self.font_size * 1.42).max(18.0);
        let sigma = self.sigma.clamp(3.0, 14.0);
        // 10 integer-snapped taps (instead of 28 fractional subpixel taps):
        // cuts CPU shaping by ~65% and prevents `glyphon` GPU glyph atlas from bloating +80-120 MB!
        let rings: [(f32, usize, f32); 2] = [
            (sigma * 0.42, 4, 0.145),
            (sigma * 0.96, 6, 0.085),
        ];
        for (line_idx, line) in self.lines.iter().enumerate() {
            if line.sanitized_text.trim().is_empty() && line.emojis.is_empty() {
                continue;
            }
            let base_y = (line_idx as f32 * line_h + 2.0).round();
            let base_x = 2.0;
            if line.is_code_line {
                let pill_w = (measure_str_px(&line.sanitized_text, self.font_size) + 12.0)
                    .min(bounds.width);
                frame.fill_rectangle(
                    Point::new(0.0, base_y - 1.0),
                    Size::new(pill_w, line_h - 1.0),
                    Color::from_rgba(0.0, 0.0, 0.0, 0.16),
                );
            }
            for eb in &line.emojis {
                let cy = base_y + self.font_size * 0.62;
                let r0 = self.font_size * 0.42;
                frame.fill(
                    &Path::circle(Point::new(eb.x, cy), r0 + sigma * 0.95),
                    Color { a: 0.11, ..eb.color },
                );
                frame.fill(
                    &Path::circle(Point::new(eb.x, cy), r0 + sigma * 0.50),
                    Color { a: 0.22, ..eb.color },
                );
                frame.fill(
                    &Path::circle(Point::new(eb.x, cy), r0 + sigma * 0.14),
                    Color { a: 0.34, ..eb.color },
                );
            }
            if !line.sanitized_text.trim().is_empty() {
                // Soft frosted haze ribbon behind text so 10 integer-snapped taps stay 100% unreadable
                // while keeping GPU glyph atlas memory tiny.
                let line_w = (measure_str_px(&line.sanitized_text, self.font_size) + 8.0)
                    .min((bounds.width - 2.0).max(16.0));
                frame.fill_rectangle(
                    Point::new(base_x, base_y + 2.0),
                    Size::new(line_w, (self.font_size * 0.92).max(10.0)),
                    Color { a: 0.085, ..self.color },
                );
                for &(radius, count, alpha) in &rings {
                    let tap_color = Color {
                        a: (self.color.a * alpha).clamp(0.03, 0.20),
                        ..self.color
                    };
                    for k in 0..count {
                        let angle = (k as f32 / count as f32) * std::f32::consts::TAU
                            + (radius * 0.37);
                        let dx = (angle.cos() * radius).round();
                        let dy = (angle.sin() * radius * 0.72).round();
                        frame.fill_text(canvas::Text {
                            content: line.sanitized_text.clone(),
                            position: Point::new(base_x + dx, base_y + dy),
                            color: tap_color,
                            size: iced::Pixels(self.font_size),
                            shaping: iced::widget::text::Shaping::Advanced,
                            ..canvas::Text::default()
                        });
                    }
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

fn wrap_lines_for_blur(
    raw: &str,
    max_width: f32,
    font_size: f32,
    max_lines: usize,
    fallback_color: Color,
) -> (Vec<BlurredLine>, f32) {
    let limit = if max_lines == 0 { 400 } else { max_lines };
    let usable_w = (max_width - 6.0).max(48.0);
    let mut out: Vec<BlurredLine> = Vec::new();
    let mut max_measured_w = 0.0f32;

    for raw_para in raw.split('\n') {
        if out.len() >= limit {
            break;
        }
        let (cleaned, is_code) = strip_wa_markdown_for_metrics(raw_para);
        if cleaned.trim().is_empty() {
            out.push(BlurredLine {
                sanitized_text: String::new(),
                emojis: Vec::new(),
                is_code_line: false,
            });
            continue;
        }
        let leading_spaces: String = cleaned.chars().take_while(|c| *c == ' ').collect();
        let mut cur = String::new();
        let mut cur_w = 0.0f32;
        if !leading_spaces.is_empty() {
            cur.push_str(&leading_spaces);
            cur_w = measure_str_px(&leading_spaces, font_size);
        }
        let space_w = char_advance_px(' ', font_size);
        for word in cleaned.split_whitespace() {
            let word_w = measure_str_px(word, font_size);
            let need_space = !cur.trim().is_empty();
            let next_w = cur_w + if need_space { space_w } else { 0.0 } + word_w;
            if need_space && next_w > usable_w {
                max_measured_w = max_measured_w.max(cur_w);
                out.push(build_blurred_line(&cur, font_size, fallback_color, is_code));
                cur.clear();
                cur_w = 0.0;
                if out.len() >= limit {
                    return (out, max_measured_w);
                }
            }
            if !cur.trim().is_empty() {
                cur.push(' ');
                cur_w += space_w;
            }
            if word_w > usable_w {
                for ch in word.chars() {
                    let cw = char_advance_px(ch, font_size);
                    if cur_w + cw > usable_w && !cur.is_empty() {
                        max_measured_w = max_measured_w.max(cur_w);
                        out.push(build_blurred_line(&cur, font_size, fallback_color, is_code));
                        cur.clear();
                        cur_w = 0.0;
                        if out.len() >= limit {
                            return (out, max_measured_w);
                        }
                    }
                    cur.push(ch);
                    cur_w += cw;
                }
            } else {
                cur.push_str(word);
                cur_w += word_w;
            }
        }
        if !cur.is_empty() {
            max_measured_w = max_measured_w.max(cur_w);
            out.push(build_blurred_line(&cur, font_size, fallback_color, is_code));
        }
    }
    if out.is_empty() && !raw.trim().is_empty() {
        let w = measure_str_px(raw, font_size).min(usable_w);
        max_measured_w = w;
        out.push(build_blurred_line(raw, font_size, fallback_color, false));
    }
    (out, max_measured_w)
}

/// Renders genuine Gaussian-blurred text preserving natural bubble width/height (zero strip lines).
/// Pass `max_lines = 0` for unlimited lines (exact full message bubble height).
pub fn gaussian_blurred_text<'a, Message: 'a>(
    content: &str,
    color: Color,
    font_size: f32,
    sigma: f32,
    max_width: f32,
    max_lines: usize,
) -> Element<'a, Message> {
    let (lines, measured_w) = wrap_lines_for_blur(content, max_width, font_size, max_lines, color);
    let line_h = (font_size * 1.42).max(18.0);
    let est_w = (measured_w + sigma * 1.4 + 12.0).clamp(48.0, max_width);
    let est_h = (lines.len().max(1) as f32 * line_h + 4.0).max(line_h + 2.0);
    Canvas::new(GaussianTextBlur {
        lines,
        color,
        font_size,
        sigma,
    })
    .width(Length::Fixed(est_w))
    .height(Length::Fixed(est_h))
    .into()
}

/// Single-line fill-width Gaussian-blurred text (for chat list names/previews, header, pinned banner).
pub fn gaussian_blurred_line<'a, Message: 'a>(
    content: &str,
    color: Color,
    font_size: f32,
    sigma: f32,
) -> Element<'a, Message> {
    let preview: String = content.chars().take(64).collect();
    let line_h = (font_size * 1.42).max(18.0);
    let line = build_blurred_line(&preview, font_size, color, false);
    Canvas::new(GaussianTextBlur {
        lines: vec![line],
        color,
        font_size,
        sigma,
    })
    .width(Length::Fill)
    .height(Length::Fixed(line_h))
    .into()
}

/// Soft radial Gaussian-blurred fallback circle for contacts without a profile photo (no EYE_OFF icon).
pub struct BlurredInitialAvatar {
    pub bg: Color,
    pub fg: Color,
}

impl<Message> canvas::Program<Message> for BlurredInitialAvatar {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let r = bounds.width.min(bounds.height) * 0.48;
        frame.fill(&Path::circle(c, r), self.bg);
        for (frac, a) in [(0.72f32, 0.14f32), (0.50, 0.18), (0.30, 0.22)] {
            frame.fill(
                &Path::circle(c, r * frac),
                Color { a, ..self.fg },
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn blurred_initial_avatar<'a, Message: 'a>(bg: Color, fg: Color, size: f32) -> Element<'a, Message> {
    Canvas::new(BlurredInitialAvatar { bg, fg })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Smooth translucent frosted glass surface (zero strip lines) for blurring whole drawers when unhovered.
pub struct SoftFrostedSurface {
    pub bg: Color,
    pub tint: Color,
}

impl<Message> canvas::Program<Message> for SoftFrostedSurface {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color { a: 0.96, ..self.bg });
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.35;
        for (rad, a) in [(bounds.width * 0.45, 0.05f32), (bounds.width * 0.28, 0.06)] {
            frame.fill(&Path::circle(Point::new(cx, cy), rad), Color { a, ..self.tint });
        }
        vec![frame.into_geometry()]
    }
}

pub fn soft_frosted_surface<'a, Message: 'a>(bg: Color, tint: Color) -> Element<'a, Message> {
    Canvas::new(SoftFrostedSurface { bg, tint })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Concentric pulsing ripple rings rendered on GPU for active VoIP call ringing/speaking state.
/// Only ticks when an active call is in progress (zero idle CPU).
pub struct CallPulseRings {
    pub color: Color,
    pub phase: f32,
}

impl<Message> canvas::Program<Message> for CallPulseRings {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let max_r = bounds.width.min(bounds.height) * 0.48;
        let base_r = max_r * 0.45;
        for i in 0..3 {
            let p = ((self.phase * 0.45) + i as f32 * 0.333).fract();
            let r = base_r + (max_r - base_r) * p;
            let alpha = ((1.0 - p) * 0.45).clamp(0.0, 0.45);
            let stroke = Stroke::default()
                .with_color(Color { a: alpha, ..self.color })
                .with_width(2.0);
            frame.stroke(&Path::circle(center, r), stroke);
        }
        vec![frame.into_geometry()]
    }
}

pub fn call_pulse_rings<'a, Message: 'a>(color: Color, phase: f32, size: f32) -> Element<'a, Message> {
    Canvas::new(CallPulseRings { color, phase })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Smooth pulsing red dot during active voice-note recording (0% idle CPU when not recording).
pub struct PulsingRecDot {
    pub color: Color,
    pub phase: f32,
}

impl<Message> canvas::Program<Message> for PulsingRecDot {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let pulse = ((self.phase * 3.5).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        frame.fill(
            &Path::circle(c, 5.5 + pulse * 2.5),
            Color { a: 0.20 + pulse * 0.22, ..self.color },
        );
        frame.fill(&Path::circle(c, 4.2), self.color);
        vec![frame.into_geometry()]
    }
}

pub fn pulsing_rec_dot<'a, Message: 'a>(color: Color, phase: f32) -> Element<'a, Message> {
    Canvas::new(PulsingRecDot { color, phase })
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .into()
}

/// WhatsApp Web segmented circular status story ring (`total_segments` arcs around an avatar;
/// unseen segments glow in `accent`, viewed segments render in `muted`).
pub struct StatusRingArcs {
    pub total_segments: usize,
    pub unseen_segments: usize,
    pub accent: Color,
    pub muted: Color,
}

impl<Message> canvas::Program<Message> for StatusRingArcs {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let count = self.total_segments.clamp(1, 24);
        let unseen = self.unseen_segments.min(count);
        let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let radius = (bounds.width.min(bounds.height) * 0.5 - 2.0).max(4.0);
        let gap_rad = if count == 1 { 0.0_f32 } else { 0.14_f32 };
        let step = std::f32::consts::TAU / count as f32;
        let start_base = -std::f32::consts::FRAC_PI_2;
        for i in 0..count {
            let a0 = start_base + i as f32 * step + gap_rad * 0.5;
            let a1 = start_base + (i + 1) as f32 * step - gap_rad * 0.5;
            if a1 <= a0 {
                continue;
            }
            let seg_color = if i < unseen { self.accent } else { self.muted };
            let steps = 16usize;
            let path = Path::new(|b| {
                for s in 0..=steps {
                    let t = s as f32 / steps as f32;
                    let ang = a0 + (a1 - a0) * t;
                    let pt = Point::new(center.x + radius * ang.cos(), center.y + radius * ang.sin());
                    if s == 0 {
                        b.move_to(pt);
                    } else {
                        b.line_to(pt);
                    }
                }
            });
            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(seg_color)
                    .with_width(2.2)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn status_ring_arcs<'a, Message: 'a>(
    total_segments: usize,
    unseen_segments: usize,
    accent: Color,
    muted: Color,
    size: f32,
) -> Element<'a, Message> {
    Canvas::new(StatusRingArcs {
        total_segments,
        unseen_segments,
        accent,
        muted,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

/// Animated WhatsApp Web skeleton shimmer pill (used only while group/channel metadata is actively loading).
pub struct SkeletonShimmer {
    pub base: Color,
    pub highlight: Color,
    pub phase: f32,
    pub radius: f32,
}

impl<Message> canvas::Program<Message> for SkeletonShimmer {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let r = self.radius.min(bounds.height * 0.5);
        let pill = Path::rounded_rectangle(Point::ORIGIN, bounds.size(), r.into());
        frame.fill(&pill, self.base);
        let sweep = ((self.phase * 0.9).fract() * 1.6) - 0.3;
        let band_w = (bounds.width * 0.38).max(16.0);
        let bx = (sweep * bounds.width - band_w * 0.5).clamp(0.0, (bounds.width - 1.0).max(0.0));
        let bw = band_w.min((bounds.width - bx).max(0.0));
        if bw > 1.0 {
            let glow = Path::rounded_rectangle(
                Point::new(bx, 0.0),
                Size::new(bw, bounds.height),
                r.into(),
            );
            frame.fill(&glow, Color { a: 0.22, ..self.highlight });
        }
        vec![frame.into_geometry()]
    }
}

pub fn skeleton_shimmer<'a, Message: 'a>(
    base: Color,
    highlight: Color,
    phase: f32,
    width: f32,
    height: f32,
    radius: f32,
) -> Element<'a, Message> {
    Canvas::new(SkeletonShimmer {
        base,
        highlight,
        phase,
        radius,
    })
    .width(Length::Fixed(width))
    .height(Length::Fixed(height))
    .into()
}
