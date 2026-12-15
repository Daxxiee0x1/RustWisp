//! Offsets for wrapping, links and selection all refer to the visible UTF-8 text.
use crate::formatting::{MENTION_END, MENTION_START, RichSpan, parse_wa_spans};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub const PREVIEW_LINES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Mention,
}

#[derive(Default)]
pub struct MessageText {
    pub plain: String,
    pub spans: Vec<(Range<usize>, Style)>,
}

impl MessageText {
    pub fn parse(text: &str) -> Self {
        let mut result = Self::default();
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                result.push("\n", Style::Plain);
            }
            for span in parse_wa_spans(line.trim_end_matches('\r')) {
                let (mut value, style) = match span {
                    RichSpan::Plain(s) => (s, Style::Plain),
                    RichSpan::Bold(s) => (s, Style::Bold),
                    RichSpan::Italic(s) => (s, Style::Italic),
                    RichSpan::Strike(s) => (s, Style::Strike),
                    RichSpan::Code(s) => (s, Style::Code),
                    RichSpan::Link(s) => (s, Style::Link),
                    RichSpan::Mention(s) => (s, Style::Mention),
                };
                // A formatting span can itself contain a resolved mention.
                value.retain(|c| c != MENTION_START && c != MENTION_END);
                if !value.is_empty() {
                    result.push(&value, style);
                }
            }
        }
        result
    }

    fn push(&mut self, value: &str, style: Style) {
        let start = self.plain.len();
        self.plain.push_str(value);
        self.spans.push((start..self.plain.len(), style));
    }

    // Bound how much text the window has to shape before it knows the wrap points.
    pub fn preview_limit(&self) -> Option<usize> {
        let mut lines = 1;
        let mut cut = 0;
        for (i, (offset, cluster)) in self.plain.grapheme_indices(true).enumerate() {
            if cluster == "\n" {
                if lines == PREVIEW_LINES {
                    return Some(offset);
                }
                lines += 1;
            }
            if i == 540 {
                cut = offset;
            } else if i == 560 {
                return Some(cut);
            }
        }
        None
    }

    pub fn collapse_at(&mut self, offset: usize) {
        let mut cut = boundary(&self.plain, offset);
        if let Some((range, _)) = self.spans.iter().find(|(r, style)| {
            r.start < cut && cut < r.end && matches!(style, Style::Link | Style::Mention)
        }) && !self.plain[..range.start].trim().is_empty()
        {
            cut = range.start;
        }
        cut = self.plain[..cut].trim_end().len();
        self.plain.truncate(cut);
        self.spans.retain(|(range, _)| range.start < cut);
        if let Some((range, style)) = self.spans.last_mut()
            && range.end > cut
        {
            range.end = cut;
            // A single very long URL can fill the entire preview. Never open a partial URL.
            if matches!(style, Style::Link | Style::Mention) {
                *style = Style::Plain;
            }
        }
        self.push("…", Style::Plain);
    }
}

fn boundary(text: &str, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .take_while(|(i, _)| *i <= offset)
        .last()
        .map_or(0, |(i, _)| i)
}

#[derive(Default, Debug)]
pub struct Selection {
    anchor: usize,
    head: usize,
    initial_word: Option<Range<usize>>,
    pub dragging: bool,
    pub moved: bool,
}

fn word_at(text: &str, index: usize) -> Range<usize> {
    text.split_word_bound_indices()
        .find(|(i, word)| index < i + word.len())
        .map_or(index..index, |(i, word)| i..i + word.len())
}

impl Selection {
    pub fn begin(text: &str, offset: usize, clicks: usize) -> Self {
        let index = boundary(text, offset);
        let range = match clicks {
            0 | 1 => index..index,
            2 => word_at(text, index),
            _ => 0..text.len(),
        };
        Self {
            anchor: range.start,
            head: range.end,
            initial_word: (clicks == 2).then_some(range),
            dragging: matches!(clicks, 1 | 2),
            moved: false,
        }
    }

    pub fn by_word(&self) -> bool {
        self.initial_word.is_some()
    }

    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }

    // A drag which began in a different bubble enters at one end of this one.
    pub fn continuation(text: &str, offset: usize, forward: bool, by_word: bool) -> Self {
        let index = boundary(text, offset);
        let anchor = if forward { 0 } else { text.len() };
        let head = if by_word {
            let word = word_at(text, index);
            if forward { word.end } else { word.start }
        } else {
            index
        };
        Self {
            anchor,
            head,
            ..Self::default()
        }
    }

    pub fn extend(&mut self, text: &str, offset: usize) -> bool {
        if !self.dragging {
            return false;
        }
        let index = boundary(text, offset);
        // Keep the whole starting word even when the pointer crosses back over it.
        let (anchor, head) = match &self.initial_word {
            Some(start) if index < start.start => (start.end, word_at(text, index).start),
            Some(start) if index >= start.end => (start.start, word_at(text, index).end),
            Some(start) => (start.start, start.end),
            None => (self.anchor, index),
        };
        if (self.anchor, self.head) == (anchor, head) {
            return false;
        }
        self.anchor = anchor;
        self.head = head;
        self.moved = true;
        true
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_keeps_formatting_and_clusters() {
        let text = format!("{} *{}*", "a".repeat(530), "e\u{301}".repeat(60));
        let mut preview = MessageText::parse(&text);
        preview.collapse_at(preview.preview_limit().unwrap());
        assert!(preview.plain.ends_with("\u{301}…"));
        assert_eq!(preview.spans[1].1, Style::Bold);
        assert_eq!(
            &preview.plain[preview.spans[1].0.clone()],
            "e\u{301}".repeat(9)
        );
        assert!(!preview.plain.contains('*'));
    }

    #[test]
    fn hard_breaks_and_wrapped_lines_can_be_collapsed_without_changing_the_original() {
        let ten = ["line"; 10].join("\n");
        assert_eq!(MessageText::parse(&ten).preview_limit(), None);
        let full = format!("{ten}\nlast");
        let mut body = MessageText::parse(&full);
        body.collapse_at(body.preview_limit().unwrap());
        assert_eq!(body.plain, format!("{ten}…"));
        assert_eq!(MessageText::parse(&full).plain, full);
        let mut wrapped = MessageText::parse("the *quick* fox");
        wrapped.collapse_at(8);
        assert_eq!(wrapped.plain, "the quic…");
        assert_eq!(wrapped.spans[1], (4..8, Style::Bold));
    }

    #[test]
    fn truncation_never_makes_partial_links_clickable() {
        let mut body = MessageText::parse("open https://example.org");
        body.collapse_at(15);
        assert_eq!(body.plain, "open…");
        let mut url = MessageText::parse("https://example.org");
        url.collapse_at(12);
        assert!(url.spans.iter().all(|(_, style)| *style == Style::Plain));
    }

    #[test]
    fn backward_drag_copies_visible_words_across_lines_and_mentions() {
        let body = MessageText::parse(&format!(
            "one *two*\r\n\n{MENTION_START}@Ana Lee{MENTION_END} three"
        ));
        assert_eq!(body.plain, "one two\n\n@Ana Lee three");
        let mut selection = Selection::begin(&body.plain, body.plain.find(" three").unwrap(), 1);
        assert!(selection.extend(&body.plain, 4));
        assert_eq!(&body.plain[selection.range()], "two\n\n@Ana Lee");
        assert!(selection.moved);
    }

    #[test]
    fn copying_a_formatted_mention_omits_internal_markers() {
        let body = MessageText::parse(&format!("*Hi {MENTION_START}@Ana Lee{MENTION_END}*"));
        assert_eq!(body.plain, "Hi @Ana Lee");
        assert_eq!(body.spans, [(0..11, Style::Bold)]);
    }

    #[test]
    fn selection_snaps_to_graphemes_and_double_click_selects_one_word() {
        let text = "a e\u{301}cole, fin";
        let mut selection = Selection::begin(text, 3, 1);
        assert!(selection.extend(text, 5));
        assert_eq!(&text[selection.range()], "e\u{301}");
        let word = Selection::begin(text, 6, 2);
        assert_eq!(&text[word.range()], "e\u{301}cole");
        assert_eq!(Selection::begin(text, 2, 3).range(), 0..text.len());
        assert!(selection.extend(text, usize::MAX));
        assert_eq!(&text[selection.range()], "e\u{301}cole, fin");
    }

    #[test]
    fn double_click_drag_reverses_without_losing_the_original_word() {
        let text = "satu e\u{301}cole\ntiga empat";
        let mut s = Selection::begin(text, 6, 2);
        assert!(s.dragging && s.by_word());
        assert!(!s.extend(text, 8));
        assert!(s.extend(text, text.find("tiga").unwrap() + 1));
        assert_eq!(&text[s.range()], "e\u{301}cole\ntiga");
        assert!(s.extend(text, 2));
        assert!(s.reversed());
        assert_eq!(&text[s.range()], "satu e\u{301}cole");
        assert!(s.extend(text, 7));
        assert_eq!(&text[s.range()], "e\u{301}cole");
        s.dragging = false;
        assert!(!s.extend(text, text.len()));
    }

    #[test]
    fn continuation_selects_whole_words_at_either_end_of_another_message() {
        let text = "apa kabar semua";
        let range = |offset, forward| Selection::continuation(text, offset, forward, true).range();
        assert_eq!(&text[range(6, true)], "apa kabar");
        assert_eq!(&text[range(6, false)], "kabar semua");
        assert_eq!(range(usize::MAX, true), 0..text.len());
        assert_eq!(&text[range(0, true)], "apa");
        assert!(
            Selection::continuation(text, 0, true, false)
                .range()
                .is_empty()
        );
        assert!(range(text.len(), false).is_empty());
    }
}
