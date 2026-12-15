#![allow(dead_code)]
//! Native GPUI 0.2.2 `EntityInputHandler` text input component.
//! Supports full keyboard navigation, selection, IME composition, clipboard Copy/Cut/Paste,
//! Enter submit callbacks, masked passcode input, and zero idle CPU overhead.

use crate::message_text::Selection;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Rgba, ShapedLine, SharedString, Style,
    Styled, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*,
    px, relative, rgb, rgba, size,
};
use std::ops::Range;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    rustwisp_input,
    [
        Backspace,
        Delete,
        DeleteWordBackward,
        Left,
        Right,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
    ]
);

#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Changed(String),
    Submitted(String),
}

/// Only chat composers subscribe. Some platforms expose a bitmap via arboard but not GPUI.
pub struct ImagePaste(pub Option<Arc<gpui::Image>>);

pub fn bind_text_input_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("RustWispInput")),
        KeyBinding::new("delete", Delete, Some("RustWispInput")),
        KeyBinding::new("ctrl-backspace", DeleteWordBackward, Some("RustWispInput")),
        KeyBinding::new("alt-backspace", DeleteWordBackward, Some("RustWispInput")),
        KeyBinding::new("left", Left, Some("RustWispInput")),
        KeyBinding::new("right", Right, Some("RustWispInput")),
        KeyBinding::new("ctrl-left", WordLeft, Some("RustWispInput")),
        KeyBinding::new("alt-left", WordLeft, Some("RustWispInput")),
        KeyBinding::new("ctrl-right", WordRight, Some("RustWispInput")),
        KeyBinding::new("alt-right", WordRight, Some("RustWispInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("RustWispInput")),
        KeyBinding::new("shift-right", SelectRight, Some("RustWispInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("RustWispInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("RustWispInput")),
        KeyBinding::new("ctrl-c", Copy, Some("RustWispInput")),
        KeyBinding::new("cmd-c", Copy, Some("RustWispInput")),
        KeyBinding::new("ctrl-x", Cut, Some("RustWispInput")),
        KeyBinding::new("cmd-x", Cut, Some("RustWispInput")),
        KeyBinding::new("ctrl-v", Paste, Some("RustWispInput")),
        KeyBinding::new("cmd-v", Paste, Some("RustWispInput")),
        KeyBinding::new("home", Home, Some("RustWispInput")),
        KeyBinding::new("end", End, Some("RustWispInput")),
        KeyBinding::new("enter", Submit, Some("RustWispInput")),
    ]);
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    word_drag: Option<Selection>,
    pub masked: bool,
    pub text_color: Rgba,
    pub placeholder_color: Rgba,
    pub accent_color: Rgba,
    pub font_size: f32,
}

impl EventEmitter<TextInputEvent> for TextInput {}
impl EventEmitter<ImagePaste> for TextInput {}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            word_drag: None,
            masked: false,
            text_color: rgb(0xF1F2F3),
            placeholder_color: rgb(0x8696A0),
            accent_color: rgb(0x21C063),
            font_size: 14.2,
        }
    }

    pub fn with_colors(
        mut self,
        text: Rgba,
        placeholder: Rgba,
        accent: Rgba,
        font_size: f32,
    ) -> Self {
        self.text_color = text;
        self.placeholder_color = placeholder;
        self.accent_color = accent;
        self.font_size = font_size;
        self
    }

    pub fn value(&self) -> &str {
        self.content.as_ref()
    }

    pub fn set_value(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) {
        let s: SharedString = value.into();
        let len = s.len();
        self.content = s;
        self.word_drag = None;
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_value("", cx);
    }

    pub fn append_text(&mut self, extra: &str, cx: &mut Context<Self>) {
        let mut s = self.content.to_string();
        s.push_str(extra);
        self.set_value(s.clone(), cx);
        cx.emit(TextInputEvent::Changed(s));
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn prev_word_boundary(&self, offset: usize) -> usize {
        let slice = &self.content[..self.content.floor_char_boundary(offset)];
        let mut trimmed = slice.len();
        while trimmed > 0 {
            let ch = slice[..trimmed].chars().next_back().unwrap_or(' ');
            if !ch.is_whitespace() {
                break;
            }
            trimmed -= ch.len_utf8();
        }
        while trimmed > 0 {
            let ch = slice[..trimmed].chars().next_back().unwrap_or(' ');
            if ch.is_whitespace() {
                break;
            }
            trimmed -= ch.len_utf8();
        }
        trimmed
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let start = self.content.floor_char_boundary(offset);
        let bytes = self.content.as_str();
        let mut pos = start;
        while pos < bytes.len() {
            let ch = bytes[pos..].chars().next().unwrap_or(' ');
            if ch.is_whitespace() {
                break;
            }
            pos += ch.len_utf8();
        }
        while pos < bytes.len() {
            let ch = bytes[pos..].chars().next().unwrap_or(' ');
            if !ch.is_whitespace() {
                break;
            }
            pos += ch.len_utf8();
        }
        pos
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.prev_word_boundary(self.cursor_offset());
        self.move_to(target, cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.next_word_boundary(self.cursor_offset());
        self.move_to(target, cx);
    }

    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let target = self.prev_word_boundary(self.cursor_offset());
            self.select_to(target, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submitted(self.content.to_string()));
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        if let Some(text) = item.as_ref().and_then(ClipboardItem::text)
            && !text.is_empty()
        {
            self.replace_text_in_range(None, &text.replace('\r', ""), window, cx);
        } else {
            let image = item.and_then(|item| {
                item.into_entries().find_map(|entry| match entry {
                    gpui::ClipboardEntry::Image(image) => Some(Arc::new(image)),
                    _ => None,
                })
            });
            cx.emit(ImagePaste(image));
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        self.word_drag = None;
        let by_word = event.click_count >= 2 && !self.masked && !event.modifiers.shift;
        let index = self.index_for_mouse_position(event.position, by_word);
        if event.modifiers.shift {
            self.select_to(index, cx);
        } else if by_word {
            let selection = Selection::begin(&self.content, index, event.click_count);
            self.selected_range = selection.range();
            self.selection_reversed = false;
            self.word_drag = Some(selection);
            cx.notify();
        } else {
            self.move_to(index, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
        self.word_drag = None;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting && event.dragging() {
            let index = self.index_for_mouse_position(event.position, self.word_drag.is_some());
            if let Some(drag) = &mut self.word_drag {
                if drag.extend(&self.content, index) {
                    self.selected_range = drag.range();
                    self.selection_reversed = drag.reversed();
                    cx.notify();
                }
            } else {
                self.select_to(index, cx);
            }
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = self.content.floor_char_boundary(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>, by_word: bool) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let x = position.x - bounds.left();
        // The nearest caret on the last letter can belong to the following space.
        let index = if by_word {
            line.index_for_x(x).unwrap_or(line.text.len())
        } else {
            line.closest_index_for_x(x)
        };
        self.content_index(index)
    }

    fn content_index(&self, ix: usize) -> usize {
        if self.masked {
            return self.content.char_indices().nth(ix / '•'.len_utf8())
                .map_or(self.content.len(), |(i, _)| i);
        }
        self.content.floor_char_boundary(ix.min(self.content.len()))
    }

    fn layout_index(&self, offset: usize) -> usize {
        let offset = self.content.floor_char_boundary(offset);
        if self.masked {
            self.content[..offset].chars().count() * '•'.len_utf8()
        } else {
            offset
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = self.content.floor_char_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        utf16_byte(&self.content, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end.max(range.start))
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let updated =
            self.content[0..range.start].to_owned() + new_text + &self.content[range.end..];
        let cursor = range.start + new_text.len();
        self.content = updated.clone().into();
        self.word_drag = None;
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.emit(TextInputEvent::Changed(updated));
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let updated =
            self.content[0..range.start].to_owned() + new_text + &self.content[range.end..];
        self.content = updated.clone().into();
        self.word_drag = None;
        self.marked_range =
            (!new_text.is_empty()).then_some(range.start..range.start + new_text.len());
        // IME selection is relative to the inserted UTF-16 text, not the replaced range.
        let byte_offset = |units| range.start + utf16_byte(new_text, units);
        self.selection_reversed = false;
        self.selected_range = new_selected_range_utf16
            .map(|r| byte_offset(r.start)..byte_offset(r.end.max(r.start)))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        cx.emit(TextInputEvent::Changed(updated));
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + layout.x_for_index(self.layout_index(range.start)),
                bounds.top(),
            ),
            point(
                bounds.left() + layout.x_for_index(self.layout_index(range.end)),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.last_bounds?.localize(&pt)?;
        let layout = self.last_layout.as_ref()?;
        let utf8 = layout.index_for_x(local.x)?;
        Some(self.offset_to_utf16(self.content_index(utf8)))
    }
}

fn utf16_byte(text: &str, mut units: usize) -> usize {
    for (byte, ch) in text.char_indices() {
        if units < ch.len_utf16() { return byte; }
        units -= ch.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod offset_tests {
    use super::utf16_byte;

    #[test]
    fn surrogate_pairs_never_split_a_utf8_sequence() {
        let input = "a\u{1d11e}é";
        assert_eq!([0, 1, 2, 3, 4, usize::MAX].map(|n| utf16_byte(input, n)),
            [0, 1, 1, 5, 7, 7]);
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor_ix = input.layout_index(input.cursor_offset());
        let style = window.text_style();

        let (display_text, color): (SharedString, gpui::Hsla) = if content.is_empty() {
            (input.placeholder.clone(), input.placeholder_color.into())
        } else if input.masked {
            (
                "•".repeat(content.chars().count()).into(),
                input.text_color.into(),
            )
        } else {
            (content, input.text_color.into())
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if !input.masked
            && let Some(marked) = input.marked_range.as_ref()
            && marked.end <= display_text.len()
        {
            vec![
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = px(input.font_size);
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let safe_cursor = cursor_ix.min(line.text.len());
        let cursor_pos = line.x_for_index(safe_cursor);
        let (selection, cursor) = if selected_range.is_empty() || input.masked {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos, bounds.top()),
                        size(px(1.8), bounds.bottom() - bounds.top()),
                    ),
                    input.accent_color,
                )),
            )
        } else {
            let s = selected_range.start.min(line.text.len());
            let e = selected_range.end.min(line.text.len());
            (
                Some(fill(
                    Bounds::from_corners(
                        point(bounds.left() + line.x_for_index(s), bounds.top()),
                        point(bounds.left() + line.x_for_index(e), bounds.bottom()),
                    ),
                    rgba(0x21C06344),
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(sel) = prepaint.selection.take() {
            window.paint_quad(sel);
        }
        let line = prepaint.line.take().unwrap();
        let _ = line.paint(bounds.origin, window.line_height(), window, cx);
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fs = self.font_size;
        div()
            .flex()
            .items_center()
            .w_full()
            .key_context("RustWispInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .text_size(px(fs))
            .line_height(px(fs + 6.0))
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
