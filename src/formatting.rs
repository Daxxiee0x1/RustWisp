use jiff::tz::TimeZone;
use jiff::Timestamp;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Private-use sentinel markers wrapping resolved `@mention` spans so multi-word names and
/// formatted phone numbers (e.g. `@+62 851-8368-5250`) stay highlighted as one unbroken tag.
pub const MENTION_START: char = '\u{E000}';
pub const MENTION_END: char = '\u{E001}';

static LOCAL_TZ: OnceLock<TimeZone> = OnceLock::new();
static USE_24H_TIME: AtomicBool = AtomicBool::new(true);

pub fn set_time_format_24h(enabled: bool) {
    USE_24H_TIME.store(enabled, Ordering::Relaxed);
}

fn format_hm(hour: i8, minute: i8) -> String {
    if USE_24H_TIME.load(Ordering::Relaxed) {
        format!("{hour:02}:{minute:02}")
    } else {
        let pm = hour >= 12;
        let h12 = match hour % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{minute:02} {}", if pm { "PM" } else { "AM" })
    }
}

fn system_tz() -> &'static TimeZone {
    LOCAL_TZ.get_or_init(TimeZone::system)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichSpan {
    Plain(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link(String),
    Mention(String),
}

/// Returns `Some(count)` (`1..=3`) when a message consists purely of 1-3 emoji graphemes + whitespace,
/// matching WhatsApp Web's jumbo emoji bubble rendering.
pub fn is_jumbo_emoji_only(text: &str) -> Option<usize> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 48 {
        return None;
    }
    let mut count = 0usize;
    let mut rest = trimmed;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let mut matched_len = 0usize;
        for (idx, ch) in rest.char_indices() {
            let end = idx + ch.len_utf8();
            if emojis::get(&rest[..end]).is_some() {
                matched_len = end;
            }
            if idx > 28 {
                break;
            }
        }
        if matched_len == 0 {
            return None;
        }
        count += 1;
        if count > 3 {
            return None;
        }
        rest = &rest[matched_len..];
    }
    if (1..=3).contains(&count) {
        Some(count)
    } else {
        None
    }
}

/// Live `:shortcode` emoji autocomplete lookup backed by the bundled `emojis` crate.
pub fn search_emoji_shortcodes(query: &str, limit: usize) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_ascii_lowercase();
    if q.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in emojis::iter() {
        if let Some(sc) = e.shortcode() {
            if sc.contains(&q) || e.name().to_ascii_lowercase().contains(&q) {
                out.push((e.as_str(), sc));
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out
}

/// Formats a Unix timestamp (seconds) in the local system timezone (24h or 12h AM/PM).
pub fn format_local_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    if let Ok(stamp) = Timestamp::from_second(ts) {
        let local = stamp.to_zoned_datetime(system_tz().clone());
        return format_hm(local.hour(), local.minute());
    }
    let secs_in_day = ts.rem_euclid(86_400);
    format_hm((secs_in_day / 3_600) as i8, ((secs_in_day % 3_600) / 60) as i8)
}

/// Formats a local calendar day key `(year, month, day)` for grouping message date dividers.
pub fn local_day_key(ts: i64) -> Option<(i16, i8, i8)> {
    if ts <= 0 {
        return None;
    }
    let stamp = Timestamp::from_second(ts).ok()?;
    let local = stamp.to_zoned_datetime(system_tz().clone());
    Some((local.year(), local.month(), local.day()))
}

/// Formats the floating WhatsApp Web date divider pill (`Today`, `Yesterday`, weekday, or `DD/MM/YYYY`).
pub fn format_date_divider(ts: i64) -> String {
    let Ok(stamp) = Timestamp::from_second(ts) else {
        return String::new();
    };
    let tz = system_tz().clone();
    let msg_z = stamp.to_zoned_datetime(tz.clone());
    let now_z = Timestamp::now().to_zoned_datetime(tz);
    let msg_date = msg_z.date();
    let today = now_z.date();

    if msg_date == today {
        return "Today".to_string();
    }
    if let Ok(yesterday) = today.yesterday() {
        if msg_date == yesterday {
            return "Yesterday".to_string();
        }
    }
    let days_ago = today.since(msg_date).map(|s| s.get_days()).unwrap_or(99);
    if (2..=6).contains(&days_ago) {
        return format!("{:?}", msg_date.weekday());
    }
    format!("{:02}/{:02}/{}", msg_date.day(), msg_date.month(), msg_date.year())
}

/// Formats the right-aligned chat-list timestamp (`14:22`, `Yesterday`, `Monday`, or `12/04/2026`).
pub fn format_chat_list_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Ok(stamp) = Timestamp::from_second(ts) else {
        return String::new();
    };
    let tz = system_tz().clone();
    let msg_z = stamp.to_zoned_datetime(tz.clone());
    let now_z = Timestamp::now().to_zoned_datetime(tz);
    if msg_z.date() == now_z.date() {
        format_hm(msg_z.hour(), msg_z.minute())
    } else {
        format_date_divider(ts)
    }
}

/// Formats a relative last-seen subtitle matching WhatsApp Web.
pub fn format_last_seen(ts: i64) -> String {
    let day = format_date_divider(ts);
    let time = format_local_time(ts);
    if day == "Today" {
        format!("last seen today at {time}")
    } else if day == "Yesterday" {
        format!("last seen yesterday at {time}")
    } else if !day.is_empty() {
        format!("last seen {day} at {time}")
    } else {
        "offline".to_string()
    }
}

/// Replaces typed ASCII emoticons with Unicode emoji when `replace_text_with_emoji` is enabled.
pub fn replace_emoticons(input: &str) -> String {
    let rules = [
        (":-)", "🙂"),
        (":)", "🙂"),
        (":-D", "😄"),
        (":D", "😄"),
        (":-(", "🙁"),
        (":(", "🙁"),
        (";-)", "😉"),
        (";)", "😉"),
        (":-P", "😛"),
        (":P", "😛"),
        (":-p", "😛"),
        (":p", "😛"),
        (":-O", "😮"),
        (":O", "😮"),
        (":'(", "😢"),
        ("<3", "❤️"),
        ("</3", "💔"),
        (":thumbsup:", "👍"),
        (":fire:", "🔥"),
    ];
    let mut out = String::with_capacity(input.len());
    for (idx, token) in input.split(' ').enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let mut replaced = token;
        for (pat, emoji) in rules {
            if token == pat {
                replaced = emoji;
                break;
            }
        }
        out.push_str(replaced);
    }
    out
}

/// Extracts all HTTP/HTTPS URLs from a message body.
pub fn extract_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for word in text.split_whitespace() {
        let trimmed = word.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ',' | '.' | ';' | '"' | '\''));
        if (trimmed.starts_with("https://") || trimmed.starts_with("http://")) && trimmed.len() > 10 {
            urls.push(trimmed.to_string());
        }
    }
    urls
}

/// Parses WhatsApp inline markdown (`*bold*`, `_italic_`, `~strike~`, `` `code` ``, and URLs).
pub fn parse_wa_spans(text: &str) -> Vec<RichSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    let flush_plain = |plain: &mut String, spans: &mut Vec<RichSpan>| {
        if !plain.is_empty() {
            spans.push(RichSpan::Plain(std::mem::take(plain)));
        }
    };

    while i < bytes.len() {
        let rest = &text[i..];
        if rest.starts_with(MENTION_START) {
            let start_len = MENTION_START.len_utf8();
            if let Some(rel_end) = rest[start_len..].find(MENTION_END) {
                let tag = &rest[start_len..start_len + rel_end];
                if !tag.is_empty() {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(RichSpan::Mention(tag.to_string()));
                    i += start_len + rel_end + MENTION_END.len_utf8();
                    continue;
                }
            }
        }
        if rest.starts_with('@') {
            let after = &rest[1..];
            // If formatted E.164 mention like `@+62 851-8368-5250`, consume the spaced phone body too.
            let end = if after.starts_with('+') {
                let mut idx = 1;
                while idx < after.len() {
                    let ch = after[idx..].chars().next().unwrap();
                    if ch.is_ascii_digit() || matches!(ch, '-' | '(' | ')') {
                        idx += ch.len_utf8();
                    } else if ch == ' '
                        && after[idx + 1..]
                            .chars()
                            .next()
                            .is_some_and(|next| next.is_ascii_digit() || next == '(')
                    {
                        idx += 1;
                    } else {
                        break;
                    }
                }
                idx
            } else {
                after
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '+' | '.')))
                    .unwrap_or(after.len())
            };
            let token = &after[..end];
            if !token.is_empty() {
                flush_plain(&mut plain, &mut spans);
                spans.push(RichSpan::Mention(format!("@{token}")));
                i += 1 + end;
                continue;
            }
        }
        if rest.starts_with("https://") || rest.starts_with("http://") {
            flush_plain(&mut plain, &mut spans);
            let end = rest
                .find(|c: char| c.is_whitespace())
                .unwrap_or(rest.len());
            let raw = &rest[..end];
            let clean = raw.trim_end_matches(|c: char| matches!(c, '.' | ',' | ')' | ']' | ';'));
            if !clean.is_empty() {
                spans.push(RichSpan::Link(clean.to_string()));
            }
            if clean.len() < raw.len() {
                plain.push_str(&raw[clean.len()..]);
            }
            i += end;
            continue;
        }

        if rest.starts_with("```") {
            if let Some(rel_end) = rest[3..].find("```") {
                let inner = &rest[3..3 + rel_end];
                if !inner.is_empty() {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(RichSpan::Code(inner.to_string()));
                    i += 6 + rel_end;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        if matches!(ch, '*' | '_' | '~' | '`') {
            let after = &rest[ch.len_utf8()..];
            if let Some(rel_end) = after.find(ch) {
                let inner = &after[..rel_end];
                let valid = !inner.is_empty()
                    && !inner.starts_with(' ')
                    && !inner.ends_with(' ')
                    && (ch == '`' || !inner.contains('\n'));
                if valid {
                    flush_plain(&mut plain, &mut spans);
                    let span = match ch {
                        '*' => RichSpan::Bold(inner.to_string()),
                        '_' => RichSpan::Italic(inner.to_string()),
                        '~' => RichSpan::Strike(inner.to_string()),
                        _ => RichSpan::Code(inner.to_string()),
                    };
                    spans.push(span);
                    i += ch.len_utf8() * 2 + rel_end;
                    continue;
                }
            }
        }

        plain.push(ch);
        i += ch.len_utf8();
    }
    flush_plain(&mut plain, &mut spans);
    spans
}

/// Replaces raw `@<digits>` LID/PN mentions in message text with resolved display names or formatted phone numbers.
/// Wraps resolved tags in `MENTION_START..MENTION_END` so `parse_wa_spans` highlights the entire
/// resolved name or spaced E.164 phone number as a single unbroken blue mention.
pub fn resolve_mentions_in_text<F>(text: &str, resolver: F) -> String
where
    F: Fn(&str) -> Option<String>,
{
    if !text.contains('@') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        let rest = &text[i..];
        if rest.starts_with('@') {
            let after = &rest[1..];
            let digit_len = after
                .bytes()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if (8..=20).contains(&digit_len) {
                let id_str = &after[..digit_len];
                if let Some(resolved) = resolver(id_str) {
                    out.push(MENTION_START);
                    out.push('@');
                    out.push_str(&resolved);
                    out.push(MENTION_END);
                    i += 1 + digit_len;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strips invisible mention delimiters for plain-text contexts (sidebar previews, copy, notifications).
pub fn strip_mention_markers(input: &str) -> String {
    if !input.contains(MENTION_START) && !input.contains(MENTION_END) {
        return input.to_string();
    }
    input
        .chars()
        .filter(|&c| c != MENTION_START && c != MENTION_END)
        .collect()
}

/// Extracts the bare user/digits portion of any WhatsApp JID (`user:device@server` -> `user`).
pub fn strip_jid_user(raw: &str) -> &str {
    let before_at = raw.split('@').next().unwrap_or(raw);
    before_at.split(':').next().unwrap_or(before_at).trim()
}

/// Formats international E.164 phone digits into WhatsApp-style spaced groups (`+62 851-8368-5250`).
pub fn format_e164_digits(digits: &str) -> String {
    if !digits.chars().all(|c| c.is_ascii_digit()) || digits.len() < 8 || digits.len() > 15 {
        return digits.to_string();
    }
    if let Some(rest) = digits.strip_prefix("62") {
        if rest.len() >= 9 {
            let (a, tail) = rest.split_at(3);
            let (b, c) = tail.split_at(tail.len() / 2);
            return format!("+62 {a}-{b}-{c}");
        }
        return format!("+62 {rest}");
    }
    if let Some(rest) = digits.strip_prefix('1') {
        if rest.len() == 10 {
            return format!("+1 ({}) {}-{}", &rest[0..3], &rest[3..6], &rest[6..10]);
        }
    }
    let (cc, rest) = digits.split_at(2);
    if rest.len() >= 7 {
        let (a, tail) = rest.split_at(3);
        let (b, c) = tail.split_at(tail.len() / 2);
        format!("+{cc} {a}-{b}-{c}")
    } else {
        format!("+{cc} {rest}")
    }
}

/// Formats any JID safely for human display, never exposing `@g.us`, `@s.whatsapp.net`, or `@lid`.
pub fn format_jid_human(raw: &str) -> String {
    if raw.ends_with("@g.us") {
        return "Group".to_string();
    }
    let base = strip_jid_user(raw);
    if raw.ends_with("@lid") {
        return base.to_string();
    }
    if base.chars().all(|c| c.is_ascii_digit()) && (8..=15).contains(&base.len()) {
        format_e164_digits(base)
    } else {
        base.to_string()
    }
}

/// Extracts all raw numeric `@<id>` mention tokens (8..=20 digits) so the worker can resolve unknown LIDs.
pub fn extract_numeric_mentions(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        let rest = &text[i..];
        if rest.starts_with('@') {
            let after = &rest[1..];
            let digit_len = after.bytes().take_while(|b| b.is_ascii_digit()).count();
            if (8..=20).contains(&digit_len) {
                ids.push(after[..digit_len].to_string());
                i += 1 + digit_len;
                continue;
            }
        }
        i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    ids
}

/// Builds an RFC 2426 vCard 3.0 payload for WhatsApp `ContactMessage`.
pub fn build_vcard(display_name: &str, phone_raw: &str) -> String {
    let clean_name = display_name.replace(['\r', '\n', ';'], " ").trim().to_string();
    let digits: String = phone_raw.chars().filter(|c| c.is_ascii_digit()).collect();
    let tel_display = if digits.is_empty() {
        phone_raw.trim().to_string()
    } else {
        format!("+{digits}")
    };
    format!(
        "BEGIN:VCARD\nVERSION:3.0\nN:;{clean_name};;;\nFN:{clean_name}\nTEL;type=CELL;type=VOICE;waid={digits}:{tel_display}\nEND:VCARD"
    )
}

/// Extracts `(display_name, phone)` from a vCard payload.
pub fn parse_vcard(vcard: &str) -> (String, String) {
    let mut name = String::new();
    let mut phone = String::new();
    for line in vcard.lines() {
        let trimmed = line.trim();
        if let Some(fn_val) = trimmed.strip_prefix("FN:") {
            name = fn_val.trim().to_string();
        } else if trimmed.starts_with("TEL") {
            if let Some((_, val)) = trimmed.split_once(':') {
                phone = val.trim().to_string();
            }
        }
    }
    if name.is_empty() {
        name = "Contact".to_string();
    }
    (name, phone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whatsapp_inline_markdown_and_links() {
        let spans = parse_wa_spans("Check *bold* and `code` at https://whatsapp.com/dl.");
        assert_eq!(
            spans,
            vec![
                RichSpan::Plain("Check ".into()),
                RichSpan::Bold("bold".into()),
                RichSpan::Plain(" and ".into()),
                RichSpan::Code("code".into()),
                RichSpan::Plain(" at ".into()),
                RichSpan::Link("https://whatsapp.com/dl".into()),
                RichSpan::Plain(".".into()),
            ]
        );
    }

    #[test]
    fn replaces_emoticons_cleanly() {
        assert_eq!(replace_emoticons("Hello :) <3"), "Hello 🙂 ❤️");
    }

    #[test]
    fn roundtrips_vcard() {
        let v = build_vcard("Operator", "+62 812-3456-7890");
        let (n, p) = parse_vcard(&v);
        assert_eq!(n, "Operator");
        assert_eq!(p, "+6281234567890");
    }

    #[test]
    fn resolves_numeric_lid_mentions_and_parses_mention_span() {
        let resolved = resolve_mentions_in_text("hello @177661389353024 check this", |id| {
            (id == "177661389353024").then(|| "+62 851-8368-5250".to_string())
        });
        let spans = parse_wa_spans(&resolved);
        assert!(spans.contains(&RichSpan::Mention("@+62 851-8368-5250".to_string())));
        assert_eq!(strip_mention_markers(&resolved), "hello @+62 851-8368-5250 check this");
    }
}
