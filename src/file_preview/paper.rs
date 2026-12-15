use super::package::*;
use super::*;
use anyhow::{Result, ensure};
use roxmltree::{Document, Node};
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Section {
    pub paper: Paper,
    pub header: String,
    pub footer: String,
}
#[derive(Debug, Clone)]
pub struct Cell {
    pub content: Vec<DocParagraph>,
    pub start: usize,
    pub span: usize,
    pub fill: Option<u32>,
    pub continuation: bool,
}

pub fn page_label(template: &str, page: usize, pages: usize) -> String {
    template
        .replace("\u{1}PAGE\u{1}", &page.to_string())
        .replace("\u{1}NUMPAGES\u{1}", &pages.to_string())
}
fn field(s: &str) -> Option<&'static str> {
    match s.split_whitespace().next()?.to_ascii_uppercase().as_str() {
        "PAGE" => Some("\u{1}PAGE\u{1}"),
        "NUMPAGES" => Some("\u{1}NUMPAGES\u{1}"),
        _ => None,
    }
}
fn margin_text(xml: &str) -> String {
    let Ok(doc) = Document::parse(xml) else {
        return String::new();
    };
    let mut text = String::new();
    let mut skip = false;
    for n in doc.descendants().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "fldSimple" => {
                if let Some(value) = attr(n, "instr").and_then(field) {
                    text.push_str(value);
                }
            }
            "instrText" => {
                if let Some(value) = n.text().and_then(field) {
                    text.push_str(value);
                    skip = true;
                }
            }
            "fldChar" if attr(n, "fldCharType") == Some("end") => skip = false,
            "t" if !skip
                && !n.ancestors().any(|p| {
                    p.has_tag_name("fldSimple") && attr(p, "instr").and_then(field).is_some()
                }) =>
            {
                text.push_str(n.text().unwrap_or_default())
            }
            "tab" => text.push_str("    "),
            "p" if !text.is_empty() => text.push('\n'),
            _ => {}
        }
    }
    text
}

fn section(
    node: Node<'_, '_>,
    pkg: &mut Package,
    rels: &HashMap<String, String>,
    prev: &mut Section,
) -> DocBlock {
    prev.paper = Paper::from_section(node);
    for (tag, value) in [
        ("headerReference", &mut prev.header),
        ("footerReference", &mut prev.footer),
    ] {
        let reference = node
            .children()
            .filter(|n| n.has_tag_name(tag))
            .max_by_key(|n| attr(*n, "type") == Some("default"));
        if let Some(part) = reference
            .and_then(|n| attr(n, "id"))
            .and_then(|id| rels.get(id))
        {
            *value = margin_text(&pkg.xml(part));
        }
    }
    DocBlock::SectionEnd(prev.clone())
}

pub fn family(n: Node<'_, '_>) -> Option<String> {
    attr(n, "ascii")
        .or_else(|| attr(n, "hAnsi"))
        .or_else(|| attr(n, "eastAsia"))
        .map(str::to_owned)
}
fn paragraph(n: Node<'_, '_>, families: &HashMap<String, String>) -> Option<DocParagraph> {
    let mut p = parse_docx_paragraph(n)?;
    if p.family.is_none() {
        let style = find(n, "pStyle")
            .and_then(|s| attr(s, "val"))
            .unwrap_or("Normal");
        p.family = families
            .get(style)
            .or_else(|| families.get("Normal"))
            .or_else(|| families.get(""))
            .cloned();
    }
    Some(p)
}

fn table(n: Node<'_, '_>, families: &HashMap<String, String>, raw: &mut Vec<String>) -> DocBlock {
    let mut widths: Vec<_> = child(n, "tblGrid")
        .into_iter()
        .flat_map(|g| g.children())
        .filter(|c| c.has_tag_name("gridCol"))
        .take(64)
        .map(|c| num(c, "w").unwrap_or(1440.).clamp(10., 30000.))
        .collect();
    let mut rows = Vec::new();
    for tr in n
        .children()
        .filter(|c| c.has_tag_name("tr"))
        .take(MAX_TABLE_ROWS)
    {
        let mut row = Vec::new();
        let mut start = 0;
        let mut text = Vec::new();
        for tc in tr.children().filter(|c| c.has_tag_name("tc")).take(64) {
            if start >= 64 {
                break;
            }
            let prop = |tag| child(tc, "tcPr").and_then(|p| child(p, tag));
            let span = (prop("gridSpan").and_then(|n| num(n, "val")).unwrap_or(1.) as usize)
                .clamp(1, 64 - start);
            let fill = prop("shd").and_then(|s| attr(s, "fill")).and_then(color);
            let continuation = prop("vMerge").is_some_and(|v| attr(v, "val") != Some("restart"));
            let content: Vec<_> = tc
                .descendants()
                .filter(|p| p.has_tag_name("p"))
                .filter_map(|p| paragraph(p, families))
                .collect();
            text.push(
                content
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            if start + span > widths.len() {
                let w = prop("tcW")
                    .and_then(|s| num(s, "w"))
                    .unwrap_or(1440. * span as f32);
                widths.resize(start + span, (w / span as f32).clamp(10., 30000.));
            }
            row.push(Cell {
                start,
                span,
                fill,
                continuation,
                content,
            });
            start += span;
        }
        if !row.is_empty() {
            raw.push(text.join("\t"));
            rows.push(row);
        }
    }
    DocBlock::Table { rows, widths }
}

pub fn docx(mut pkg: Package) -> Result<FilePreviewContent> {
    let part = "word/document.xml";
    let rels = pkg.rels(part);
    let xml = pkg.xml(part);
    let doc = Document::parse(&xml)?;
    let mut families = HashMap::new();
    let styles = pkg.xml("word/styles.xml");
    if let Ok(styles) = Document::parse(&styles) {
        for style in styles
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "style" | "docDefaults"))
        {
            if let Some(name) = find(style, "rFonts").and_then(family) {
                families.insert(attr(style, "styleId").unwrap_or_default().to_owned(), name);
            }
        }
    }
    let mut blocks = Vec::new();
    let mut raw = Vec::new();
    let mut margins = Section::default();
    let body = find(doc.root_element(), "body").unwrap_or_else(|| doc.root_element());
    for n in body
        .children()
        .filter(|n| n.is_element())
        .take(MAX_PREVIEW_LINES)
    {
        match n.tag_name().name() {
            "p" => {
                if find(n, "pageBreakBefore")
                    .is_some_and(|p| !matches!(attr(p, "val"), Some("0" | "false")))
                {
                    blocks.push(DocBlock::PageBreak);
                }
                if let Some(mut p) = paragraph(n, &families) {
                    let text = std::mem::take(&mut p.text);
                    for (i, s) in text.split('\u{c}').enumerate() {
                        if i > 0 {
                            blocks.push(DocBlock::PageBreak);
                        }
                        if !s.is_empty() {
                            raw.push(s.to_owned());
                            blocks.push(DocBlock::Paragraph(DocParagraph {
                                text: s.to_owned(),
                                ..p.clone()
                            }));
                        }
                    }
                }
                for blip in n.descendants().filter(|b| b.has_tag_name("blip")) {
                    if let Some(path) = attr(blip, "embed").and_then(|id| rels.get(id))
                        && let Some(mut pic) = pkg.picture(path)
                    {
                        if let Some(ext) = blip
                            .ancestors()
                            .find(|n| n.has_tag_name("drawing"))
                            .and_then(|d| find(d, "extent"))
                            && let (Some(w), Some(h)) = (num(ext, "cx"), num(ext, "cy"))
                        {
                            pic.width = (w / 9525.).clamp(1., 8192.);
                            pic.height = (h / 9525.).clamp(1., 8192.);
                        }
                        blocks.push(DocBlock::Image(pic));
                    }
                }
                if let Some(sec) = child(n, "pPr").and_then(|p| child(p, "sectPr")) {
                    blocks.push(section(sec, &mut pkg, &rels, &mut margins));
                }
            }
            "tbl" => blocks.push(table(n, &families, &mut raw)),
            "sectPr" => blocks.push(section(n, &mut pkg, &rels, &mut margins)),
            _ => {}
        }
    }
    ensure!(
        !raw.is_empty() || blocks.iter().any(|b| matches!(b, DocBlock::Image(_))),
        "No readable content found"
    );
    Ok(FilePreviewContent::RichDoc {
        blocks,
        raw_copy_text: raw.join("\n\n"),
        subtitle: "Word document".into(),
    })
}

fn length(s: &str) -> Option<f32> {
    for (unit, scale) in [
        ("cm", 96. / 2.54),
        ("mm", 96. / 25.4),
        ("in", 96.),
        ("pt", 96. / 72.),
        ("px", 1.),
    ] {
        if let Some(v) = s.strip_suffix(unit) {
            return v
                .parse::<f32>()
                .ok()
                .map(|v| v * scale)
                .filter(|v| v.is_finite() && (0.0..=4096.).contains(v));
        }
    }
    None
}
fn odt_paper(xml: &str) -> Option<Paper> {
    let doc = Document::parse(xml).ok()?;
    let n = find(doc.root_element(), "page-layout-properties")?;
    let val = |name| attr(n, name).and_then(length);
    let mut paper = Paper::default();
    paper.width = val("page-width").unwrap_or(paper.width).max(144.);
    paper.height = val("page-height").unwrap_or(paper.height).max(144.);
    if attr(n, "print-orientation") == Some("landscape") && paper.width < paper.height {
        std::mem::swap(&mut paper.width, &mut paper.height);
    }
    let margin = val("margin").unwrap_or(96.);
    paper.left = val("margin-left").unwrap_or(margin).min(paper.width * 0.4);
    paper.right = val("margin-right").unwrap_or(margin).min(paper.width * 0.4);
    paper.top = val("margin-top").unwrap_or(margin).min(paper.height * 0.4);
    paper.bottom = val("margin-bottom")
        .unwrap_or(margin)
        .min(paper.height * 0.4);
    Some(paper)
}
pub fn odt(mut pkg: Package) -> Result<FilePreviewContent> {
    let xml = pkg.xml("content.xml");
    let paper = odt_paper(&pkg.xml("styles.xml"))
        .or_else(|| odt_paper(&xml))
        .unwrap_or_default();
    let doc = Document::parse(&xml)?;
    let mut blocks = vec![];
    let mut raw = Vec::new();
    for n in doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "p" | "h"))
        .take(MAX_PREVIEW_LINES)
    {
        let mut text = String::new();
        for t in n.descendants() {
            if t.is_text() {
                text.push_str(t.text().unwrap_or_default());
            }
            match t.tag_name().name() {
                "s" => text.push(' '),
                "tab" => text.push_str("    "),
                "line-break" => text.push('\n'),
                _ => {}
            }
        }
        if text.is_empty() {
            continue;
        }
        raw.push(text.clone());
        let heading = n.has_tag_name("h");
        blocks.push(DocBlock::Paragraph(DocParagraph {
            text,
            font_size: if heading { 21. } else { 15. },
            family: None,
            bold: heading,
            italic: false,
            monospace: false,
            align: DocAlign::Left,
            indent_px: 0.,
            list_marker: None,
            bottom_rule: false,
        }));
    }
    ensure!(!raw.is_empty(), "No readable text found");
    blocks.push(DocBlock::SectionEnd(Section {
        paper,
        ..Default::default()
    }));
    Ok(FilePreviewContent::RichDoc {
        blocks,
        raw_copy_text: raw.join("\n\n"),
        subtitle: "OpenDocument Text".into(),
    })
}
