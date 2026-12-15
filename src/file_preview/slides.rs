use super::package::*;
use super::*;
use anyhow::{Result, ensure};
use roxmltree::{Document, Node};
use std::collections::HashMap;

#[derive(Clone)]
pub struct Slide {
    pub background: u32,
    pub picture: Option<Picture>,
    pub shapes: Vec<Shape>,
    pub text: String,
}
#[derive(Clone, Default)]
pub struct Shape {
    pub bounds: [f32; 4],
    pub fill: Option<u32>,
    pub border: Option<u32>,
    pub kind: String,
    pub picture: Option<Picture>,
    pub text: String,
    pub font: f32,
    pub bold: bool,
    pub center: bool,
    pub ink: u32,
}
impl Slide {
    pub fn plain(title: String, lines: Vec<String>) -> Self {
        let body = lines.join("\n");
        let text = format!("{title}\n{body}");
        Self {
            background: 0xffffff,
            picture: None,
            text,
            shapes: vec![
                Shape {
                    bounds: [0.06, 0.06, 0.88, 0.17],
                    bold: true,
                    font: 0.038,
                    text: title,
                    ..Default::default()
                },
                Shape {
                    bounds: [0.06, 0.24, 0.88, 0.72],
                    font: 0.022,
                    text: body,
                    ..Default::default()
                },
            ],
        }
    }
}

type Colors = HashMap<String, u32>;
fn theme(xml: &str) -> Colors {
    let mut colors = Colors::new();
    if let Ok(doc) = Document::parse(xml)
        && let Some(scheme) = find(doc.root_element(), "clrScheme")
    {
        for item in scheme.children().filter(|n| n.is_element()) {
            if let Some(n) = item.first_element_child()
                && let Some(rgb) = n
                    .attribute("lastClr")
                    .or_else(|| n.attribute("val"))
                    .and_then(color)
            {
                colors.insert(item.tag_name().name().to_owned(), rgb);
            }
        }
    }
    colors
}
fn fill(n: Node<'_, '_>, colors: &Colors) -> Option<u32> {
    if let Some(rgb) = find(n, "srgbClr")
        .and_then(|v| v.attribute("val"))
        .and_then(color)
    {
        return Some(rgb);
    }
    let key = find(n, "schemeClr")?.attribute("val")?;
    colors
        .get(match key {
            "tx1" => "dk1",
            "bg1" => "lt1",
            "tx2" => "dk2",
            "bg2" => "lt2",
            s => s,
        })
        .copied()
}
fn bounds(n: Node<'_, '_>, w: f32, h: f32) -> Option<[f32; 4]> {
    let xfrm = find(n, "xfrm")?;
    let off = child(xfrm, "off")?;
    let ext = child(xfrm, "ext")?;
    Some([
        (num(off, "x")? / w).clamp(-1., 1.),
        (num(off, "y")? / h).clamp(-1., 1.),
        (num(ext, "cx")? / w).clamp(0., 2.),
        (num(ext, "cy")? / h).clamp(0., 2.),
    ])
}
fn picture(
    node: Node<'_, '_>,
    rels: &HashMap<String, String>,
    pkg: &mut Package,
) -> Option<Picture> {
    let id = attr(find(node, "blip")?, "embed")?;
    pkg.picture(rels.get(id)?)
}
fn placeholder<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    let ph = find(n, "ph")?;
    Some(
        ph.attribute("idx")
            .or_else(|| ph.attribute("type"))
            .unwrap_or("0"),
    )
}

pub fn pptx(mut pkg: Package) -> Result<FilePreviewContent> {
    let colors = theme(&pkg.xml("ppt/theme/theme1.xml"));
    let main = "ppt/presentation.xml";
    let xml = pkg.xml(main);
    let rels = pkg.rels(main);
    let (mut w, mut h) = (12192000., 6858000.);
    let mut paths = Vec::new();
    if let Ok(doc) = Document::parse(&xml) {
        if let Some(dim) = find(doc.root_element(), "sldSz") {
            w = num(dim, "cx").unwrap_or(w).max(1.);
            h = num(dim, "cy").unwrap_or(h).max(1.);
        }
        for n in doc.descendants().filter(|n| n.has_tag_name("sldId")) {
            if let Some(p) = n
                .attributes()
                .filter(|a| a.name() == "id")
                .find_map(|a| rels.get(a.value()))
            {
                paths.push(p.clone());
            }
        }
    }
    if paths.is_empty() {
        paths = pkg.paths("ppt/slides/slide", ".xml");
    }
    let mut slides = Vec::new();
    let mut layouts = HashMap::new();
    for path in paths.into_iter().take(80) {
        let xml = pkg.xml(&path);
        let Ok(doc) = Document::parse(&xml) else {
            continue;
        };
        let rels = pkg.rels(&path);
        let mut layout = None;
        if let Some(part) = rels.values().find(|p| p.contains("/slideLayouts/")) {
            let entry = layouts.entry(part.clone()).or_insert_with(|| pkg.xml(part));
            layout = Document::parse(entry).ok();
        }
        let bg = find(doc.root_element(), "bg");
        let mut slide = Slide {
            background: bg
                .and_then(|n| fill(n, &colors))
                .or_else(|| {
                    layout
                        .as_ref()
                        .and_then(|l| find(l.root_element(), "bg"))
                        .and_then(|n| fill(n, &colors))
                })
                .unwrap_or(0xffffff),
            picture: bg.and_then(|n| picture(n, &rels, &mut pkg)),
            shapes: vec![],
            text: String::new(),
        };
        for n in doc
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "sp" | "pic" | "cxnSp" | "graphicFrame"))
            .take(256)
        {
            let mut text = Vec::new();
            for p in n.descendants().filter(|n| n.has_tag_name("p")) {
                let line: String = p
                    .descendants()
                    .filter(|n| n.has_tag_name("t"))
                    .filter_map(|n| n.text())
                    .collect();
                if !line.is_empty() {
                    text.push(line);
                }
            }
            let text = text.join("\n");
            if !text.is_empty() {
                slide.text.push_str(&text);
                slide.text.push('\n');
            }
            let title = find(n, "ph")
                .is_some_and(|ph| matches!(ph.attribute("type"), Some("title" | "ctrTitle")));
            let frame = bounds(n, w, h)
                .or_else(|| {
                    let key = placeholder(n)?;
                    let parent = layout
                        .as_ref()?
                        .descendants()
                        .find(|p| p.has_tag_name("sp") && placeholder(*p) == Some(key))?;
                    bounds(parent, w, h)
                })
                .unwrap_or(if title {
                    [0.06, 0.05, 0.88, 0.16]
                } else {
                    [0.06, 0.24, 0.88, 0.7]
                });
            let properties = child(n, "spPr");
            let background = properties
                .and_then(|p| child(p, "solidFill"))
                .and_then(|p| fill(p, &colors));
            let border = properties
                .and_then(|p| child(p, "ln"))
                .and_then(|p| fill(p, &colors));
            let kind = find(n, "prstGeom")
                .and_then(|g| g.attribute("prst"))
                .unwrap_or("rect");
            let run = find(n, "rPr").or_else(|| find(n, "defRPr"));
            let font = run
                .and_then(|r| num(r, "sz"))
                .map(|sz| sz * 127. / w)
                .unwrap_or(if title { 0.04 } else { 0.024 })
                .clamp(0.006, 0.2);
            let base = background.unwrap_or(slide.background);
            let dark = ((base >> 16) * 3 + ((base >> 8) & 255) * 6 + (base & 255)) < 1300;
            let ink = run.and_then(|r| fill(r, &colors)).unwrap_or(if dark {
                0xffffff
            } else {
                0x182433
            });
            let center = find(n, "pPr").and_then(|p| p.attribute("algn")) == Some("ctr");
            slide.shapes.push(Shape {
                bounds: frame,
                fill: background,
                border,
                kind: kind.to_owned(),
                picture: picture(n, &rels, &mut pkg),
                text,
                font,
                bold: title || run.is_some_and(|r| matches!(r.attribute("b"), Some("1" | "true"))),
                center,
                ink,
            });
        }
        slides.push(slide);
    }
    ensure!(!slides.is_empty(), "No readable slides found.");
    Ok(FilePreviewContent::Slides {
        slides,
        active_slide: 0,
    })
}
