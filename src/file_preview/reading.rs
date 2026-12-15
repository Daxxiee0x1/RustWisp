use super::package::{Package, resolve};
use super::*;
use anyhow::{Context, Result, ensure};
use base64::Engine;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Default)]
pub struct Card {
    pub title: String,
    pub fields: Vec<(&'static str, String)>,
    pub photo: Option<Arc<RenderImage>>,
}

fn date(value: &str, params: &str) -> String {
    let digits = value.trim_end_matches('Z');
    if !matches!(digits.len(), 8 | 13 | 15) || !digits.is_ascii() {
        return value.to_owned();
    }
    let mut s = format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..8]);
    if digits.len() > 8 {
        s.push_str(&format!("  {}:{}", &digits[9..11], &digits[11..13]));
        if value.ends_with('Z') {
            s.push_str(" UTC");
        } else if let Some(zone) = params.split(';').find_map(|p| p.strip_prefix("TZID=")) {
            s.push(' ');
            s.push_str(zone);
        }
    }
    s
}

pub fn cards(raw: &str, calendar: bool) -> Vec<Card> {
    let unfolded = raw
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let kind = if calendar { "VEVENT" } else { "VCARD" };
    let mut cards = Vec::new();
    let mut current = None;
    for line in unfolded.lines() {
        let Some((params, v)) = line.trim_start_matches('\u{feff}').split_once(':') else {
            continue;
        };
        let tag = params
            .split(';')
            .next()
            .unwrap_or_default()
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        if tag == "BEGIN" && v.eq_ignore_ascii_case(kind) {
            current = Some(Card::default());
            continue;
        }
        if tag == "END" && v.eq_ignore_ascii_case(kind) {
            if let Some(mut c) = current.take() {
                if c.title.is_empty() {
                    c.title = if calendar { "Event" } else { "Contact" }.into();
                }
                cards.push(c);
                if cards.len() >= 100 {
                    break;
                }
            }
            continue;
        }
        let Some(card) = current.as_mut() else {
            continue;
        };
        let value = v
            .replace("\\n", "\n")
            .replace("\\,", ",")
            .replace("\\;", ";")
            .replace("\\\\", "\\");
        match tag.as_str() {
            "FN" | "SUMMARY" => card.title = value,
            "N" if card.title.is_empty() => {
                card.title = value
                    .split(';')
                    .filter(|s| !s.is_empty())
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            "TEL" => card
                .fields
                .push(("Phone", value.trim_start_matches("tel:").to_string())),
            "EMAIL" => card.fields.push(("Email", value)),
            "ORG" => card.fields.push(("Company", value)),
            "PHOTO" if !calendar => {
                if let Ok(data) = base64::engine::general_purpose::STANDARD
                    .decode(v.split_once(',').map_or(v, |(_, s)| s))
                {
                    card.photo = gpui_image::circular_avatar_from_bytes(&data, 160);
                }
            }
            "DTSTART" => card.fields.push(("Starts", date(&value, params))),
            "DTEND" => card.fields.push(("Ends", date(&value, params))),
            "LOCATION" => card.fields.push(("Location", value)),
            "DESCRIPTION" => card.fields.push(("Details", value)),
            _ => {}
        }
    }
    cards
}

pub fn svg(path: &Path, size: u64) -> Result<Arc<RenderImage>> {
    use resvg::{tiny_skia, usvg};
    ensure!(size <= 4 << 20, "SVG exceeds 4 MB preview limit.");
    let src = std::fs::read_to_string(path)?;
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    if src.contains("<text") {
        options.fontdb_mut().load_system_fonts();
    }
    let tree = usvg::Tree::from_str(&src, &options)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let scale = 2048. / w.max(h);
    let mut image = tiny_skia::Pixmap::new(
        (w * scale).round().max(1.) as u32,
        (h * scale).round().max(1.) as u32,
    )
    .context("Invalid SVG size")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    let rgba = image
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    gpui_image::from_rgba(image.width(), image.height(), rgba).context("Cannot display SVG")
}

#[derive(Clone)]
pub struct Chapter {
    pub title: String,
    pub paragraphs: Vec<String>,
}

fn spine(pkg: &mut Package) -> Vec<String> {
    let container = pkg.xml("META-INF/container.xml");
    let Ok(doc) = roxmltree::Document::parse(&container) else {
        return vec![];
    };
    let Some(opf) = doc
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
    else {
        return vec![];
    };
    let manifest = pkg.xml(opf);
    let Ok(doc) = roxmltree::Document::parse(&manifest) else {
        return vec![];
    };
    let items: HashMap<_, _> = doc
        .descendants()
        .filter(|n| n.has_tag_name("item"))
        .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?)))
        .collect();
    doc.descendants()
        .filter(|n| n.has_tag_name("itemref"))
        .filter_map(|n| resolve(opf, items.get(n.attribute("idref")?)?))
        .take(256)
        .collect()
}

pub fn epub(mut pkg: Package) -> Result<FilePreviewContent> {
    let mut paths = spine(&mut pkg);
    if paths.is_empty() {
        paths = pkg.paths("", ".xhtml");
        paths.extend(pkg.paths("", ".html"));
        paths.extend(pkg.paths("", ".htm"));
        paths.sort();
    }
    let mut chapters = Vec::new();
    for path in paths.into_iter().take(256) {
        let html = pkg.xml(&path).replace("&nbsp;", " ");
        let mut paragraphs = Vec::new();
        let mut title = None;
        if let Ok(doc) = roxmltree::Document::parse(&html) {
            for n in doc.descendants().filter(|n| {
                matches!(
                    n.tag_name().name(),
                    "h1" | "h2" | "h3" | "h4" | "p" | "pre" | "li"
                )
            }) {
                if n.has_tag_name("li") && n.descendants().any(|d| d.has_tag_name("p")) {
                    continue;
                }
                let text: String = n
                    .descendants()
                    .filter(|t| t.is_text())
                    .filter_map(|t| t.text())
                    .collect();
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                if title.is_none() && n.tag_name().name().starts_with('h') {
                    title = Some(text.to_string());
                } else {
                    paragraphs.push(text.to_owned());
                }
                if paragraphs.len() >= MAX_PREVIEW_LINES {
                    break;
                }
            }
        }
        if paragraphs.is_empty() && title.is_none() {
            paragraphs = strip_html_tags(&html)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(MAX_PREVIEW_LINES)
                .map(str::to_owned)
                .collect();
        }
        if !paragraphs.is_empty() || title.is_some() {
            chapters.push(Chapter {
                title: title.unwrap_or_else(|| format!("Chapter {}", chapters.len() + 1)),
                paragraphs,
            });
        }
    }
    ensure!(!chapters.is_empty(), "No readable chapters found");
    Ok(FilePreviewContent::Book {
        chapters,
        active: 0,
        font: 17,
    })
}

#[derive(Clone, Default)]
pub struct Inline {
    pub text: String,
    pub links: Vec<(Range<usize>, String)>,
}
#[derive(Clone, Default)]
pub struct Block {
    pub heading: u8,
    pub code: bool,
    pub header: bool,
    pub cells: Vec<Inline>,
}

pub fn markdown(raw: &str) -> Vec<Block> {
    let mut blocks = vec![];
    let mut block = Block::default();
    let mut cell = Inline::default();
    let mut link = None;
    for event in Parser::new_ext(raw, Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => block.heading = level as u8,
            Event::Start(Tag::CodeBlock(_)) => block.code = true,
            Event::Start(Tag::Item) => cell.text.push_str("• "),
            Event::Start(Tag::TableHead) => block.header = true,
            Event::Start(Tag::Link { dest_url, .. })
                if dest_url.starts_with("https://") || dest_url.starts_with("http://") =>
            {
                link = Some((cell.text.len(), dest_url.into_string()))
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, url)) = link.take()
                    && start < cell.text.len()
                {
                    cell.links.push((start..cell.text.len(), url));
                }
            }
            Event::Text(t) | Event::Code(t) => cell.text.push_str(&t),
            Event::SoftBreak => cell.text.push(' '),
            Event::HardBreak => cell.text.push('\n'),
            Event::End(TagEnd::TableCell) => block.cells.push(std::mem::take(&mut cell)),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::TableHead
                | TagEnd::TableRow,
            ) => {
                if !cell.text.is_empty() {
                    block.cells.push(std::mem::take(&mut cell));
                }
                if !block.cells.is_empty() {
                    blocks.push(std::mem::take(&mut block));
                }
                if blocks.len() >= MAX_PREVIEW_LINES {
                    break;
                }
            }
            _ => {}
        }
    }
    blocks
}

#[derive(Debug, PartialEq, Eq)]
pub enum Token {
    String,
    Comment,
    Keyword,
    Number,
    Function,
}

pub fn syntax(line: &str, ext: &str) -> Vec<(Range<usize>, Token)> {
    let mut tokens = Vec::new();
    let mut it = line.char_indices().peekable();
    while let Some((start, c)) = it.next() {
        let token = if (c == '/' && it.peek().is_some_and(|p| p.1 == '/'))
            || (c == '#'
                && matches!(
                    ext,
                    "PY" | "RB" | "SH" | "BASH" | "PS1" | "YML" | "YAML" | "TOML" | "ZSH"
                ))
            || (ext == "SQL" && line[start..].starts_with("--"))
        {
            tokens.push((start..line.len(), Token::Comment));
            break;
        } else if matches!(c, '\'' | '"' | '`') {
            while let Some((_, next)) = it.next() {
                if next == '\\' {
                    it.next();
                } else if next == c {
                    break;
                }
            }
            Token::String
        } else if c.is_ascii_digit() {
            while it
                .peek()
                .is_some_and(|p| p.1.is_ascii_alphanumeric() || matches!(p.1, '.' | '_'))
            {
                it.next();
            }
            Token::Number
        } else if c.is_alphabetic() || c == '_' {
            while it
                .peek()
                .is_some_and(|p| p.1.is_alphanumeric() || p.1 == '_')
            {
                it.next();
            }
            let word = &line[start..it.peek().map_or(line.len(), |p| p.0)];
            match word.to_ascii_lowercase().as_str() {
                "as" | "async" | "await" | "break" | "case" | "class" | "const" | "continue"
                | "crate" | "def" | "else" | "enum" | "export" | "false" | "fn" | "for"
                | "from" | "func" | "function" | "if" | "impl" | "import" | "in" | "int"
                | "interface" | "let" | "match" | "mod" | "move" | "mut" | "new" | "none"
                | "null" | "private" | "pub" | "public" | "return" | "select" | "self"
                | "static" | "struct" | "switch" | "this" | "throw" | "trait" | "true" | "type"
                | "use" | "var" | "void" | "where" | "while" => Token::Keyword,
                _ if it.peek().is_some_and(|p| matches!(p.1, '(' | '!')) => Token::Function,
                _ => continue,
            }
        } else {
            continue;
        };
        tokens.push((start..it.peek().map_or(line.len(), |p| p.0), token));
    }
    tokens
}
