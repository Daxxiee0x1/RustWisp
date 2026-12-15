use super::package::*;
use super::*;
use anyhow::{Result, ensure};
use roxmltree::Document;
use std::collections::HashMap;

const COLS: usize = 64;
type Position = (usize, usize);

#[derive(Clone, Copy, Default)]
pub struct Style {
    pub fill: Option<u32>,
    pub ink: Option<u32>,
    pub bold: bool,
}
#[derive(Clone, Default)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub styles: HashMap<Position, Style>,
    pub widths: Vec<f32>,
    pub frozen: Position,
    pub spans: HashMap<Position, Position>,
    pub selected: Position,
}
impl Sheet {
    pub fn plain(name: String, rows: Vec<Vec<String>>) -> Self {
        let columns = rows.iter().map(Vec::len).max().unwrap_or_default().max(8);
        Self {
            name,
            rows,
            widths: vec![120.; columns],
            ..Default::default()
        }
    }
    pub fn value(&self, row: usize, col: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .map_or("", String::as_str)
    }
}

pub fn column(mut n: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    name
}
fn address(s: &str) -> Option<Position> {
    let s = s.replace('$', "");
    let i = s.find(|c: char| c.is_ascii_digit())?;
    let mut col = 0usize;
    for b in s[..i].bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        col = col
            .checked_mul(26)?
            .checked_add((b.to_ascii_uppercase() - b'A' + 1) as usize)?;
    }
    Some((
        s[i..].parse::<usize>().ok()?.checked_sub(1)?,
        col.checked_sub(1)?,
    ))
}

fn styles(xml: &str) -> Vec<Style> {
    let Ok(doc) = Document::parse(xml) else {
        return vec![];
    };
    let nodes = |tag| {
        child(doc.root_element(), tag)
            .into_iter()
            .flat_map(|n| n.children())
            .filter(|n| n.is_element())
    };
    let rgb = |node, tag| {
        find(node, tag)
            .and_then(|n| n.attribute("rgb"))
            .and_then(color)
    };
    let fills: Vec<_> = nodes("fills")
        .map(|n| rgb(n, "fgColor").or_else(|| rgb(n, "bgColor")))
        .collect();
    let fonts: Vec<_> = nodes("fonts")
        .map(|n| {
            (
                rgb(n, "color"),
                child(n, "b").is_some_and(|b| b.attribute("val") != Some("0")),
            )
        })
        .collect();
    nodes("cellXfs")
        .map(|n| {
            let (ink, bold) = fonts
                .get(num(n, "fontId").unwrap_or(0.) as usize)
                .copied()
                .unwrap_or_default();
            let fill = fills
                .get(num(n, "fillId").unwrap_or(0.) as usize)
                .copied()
                .flatten();
            Style { fill, ink, bold }
        })
        .collect()
}

fn parse(
    name: String,
    xml: &str,
    strings: &[String],
    formats: &[Style],
    budget: &mut usize,
) -> Result<Sheet> {
    let doc = Document::parse(xml)?;
    let mut sheet = Sheet {
        name,
        ..Default::default()
    };
    let mut widths = vec![96.; COLS];
    let mut columns = 8;
    let mut next_row = 0;
    for node in doc.descendants() {
        match node.tag_name().name() {
            "pane" if matches!(node.attribute("state"), Some("frozen" | "frozenSplit")) => {
                sheet.frozen = (
                    num(node, "ySplit").unwrap_or(0.) as usize,
                    num(node, "xSplit").unwrap_or(0.) as usize,
                );
            }
            "col" => {
                let start = (num(node, "min").unwrap_or(1.) as usize).saturating_sub(1);
                let end = (num(node, "max").unwrap_or(1.) as usize).min(COLS);
                if let Some(slice) = widths.get_mut(start..end) {
                    slice.fill((num(node, "width").unwrap_or(13.) * 7. + 5.).clamp(24., 520.));
                }
            }
            "row" => {
                let r = node
                    .attribute("r")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(next_row + 1)
                    .saturating_sub(1);
                if r >= MAX_TABLE_ROWS {
                    continue;
                }
                next_row = r + 1;
                let mut next_col = 0;
                for cell in node.children().filter(|n| n.has_tag_name("c")) {
                    let (row, col) = cell
                        .attribute("r")
                        .and_then(address)
                        .unwrap_or((r, next_col));
                    if col >= COLS || row >= MAX_TABLE_ROWS {
                        continue;
                    }
                    next_col = col + 1;
                    columns = columns.max(col + 1);
                    let raw = child(cell, "v").and_then(|v| v.text()).unwrap_or("");
                    let value = match cell.attribute("t") {
                        Some("s") => raw
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| strings.get(i))
                            .map(String::as_str)
                            .unwrap_or("")
                            .chars()
                            .take(8192)
                            .collect(),
                        Some("inlineStr") => cell
                            .descendants()
                            .filter(|n| n.has_tag_name("t"))
                            .filter_map(|n| n.text())
                            .collect::<String>(),
                        Some("b") => {
                            if raw == "1" {
                                "TRUE".into()
                            } else {
                                "FALSE".into()
                            }
                        }
                        _ => raw.to_owned(),
                    };
                    ensure!(
                        value.len() <= *budget,
                        "Spreadsheet text exceeds preview limit"
                    );
                    *budget -= value.len();
                    if sheet.rows.len() <= row {
                        sheet.rows.resize_with(row + 1, Vec::new);
                    }
                    let row_values = &mut sheet.rows[row];
                    if row_values.len() <= col {
                        row_values.resize(col + 1, String::new());
                    }
                    row_values[col] = value;
                    if let Some(style) = formats.get(num(cell, "s").unwrap_or(0.) as usize) {
                        sheet.styles.insert((row, col), *style);
                    }
                }
            }
            "mergeCell" => {
                let Some((a, b)) = node.attribute("ref").and_then(|s| s.split_once(':')) else {
                    continue;
                };
                let (Some((r, c)), Some((end_r, end_c))) = (address(a), address(b)) else {
                    continue;
                };
                if r >= MAX_TABLE_ROWS
                    || c >= COLS
                    || end_r < r
                    || end_c < c
                    || sheet.spans.contains_key(&(r, c))
                {
                    continue;
                }
                let (bottom, right) = (end_r.min(MAX_TABLE_ROWS - 1), end_c.min(COLS - 1));
                for y in r..=bottom {
                    for x in c..=right {
                        sheet.spans.insert((y, x), (0, 0));
                    }
                }
                sheet.spans.insert((r, c), (bottom - r + 1, right - c + 1));
                columns = columns.max(right + 1);
                if sheet.rows.len() <= bottom {
                    sheet.rows.resize_with(bottom + 1, Vec::new);
                }
            }
            _ => {}
        }
    }
    widths.truncate(columns);
    sheet.widths = widths;
    Ok(sheet)
}

pub fn xlsx(mut pkg: Package) -> Result<FilePreviewContent> {
    let formats = styles(&pkg.xml("xl/styles.xml"));
    let mut strings = Vec::new();
    let shared = pkg.xml("xl/sharedStrings.xml");
    if let Ok(doc) = Document::parse(&shared) {
        for n in doc.descendants().filter(|n| n.has_tag_name("si")) {
            strings.push(
                n.descendants()
                    .filter(|t| t.has_tag_name("t"))
                    .filter_map(|t| t.text())
                    .collect(),
            );
        }
    }
    let workbook = "xl/workbook.xml";
    let rels = pkg.rels(workbook);
    let xml = pkg.xml(workbook);
    let mut paths = Vec::new();
    if let Ok(doc) = Document::parse(&xml) {
        for n in doc.descendants().filter(|n| n.has_tag_name("sheet")) {
            if let Some(path) = attr(n, "id").and_then(|id| rels.get(id)) {
                paths.push((
                    n.attribute("name").unwrap_or("Sheet").to_owned(),
                    path.clone(),
                ));
            }
        }
    }
    if paths.is_empty() {
        paths = pkg
            .paths("xl/worksheets/sheet", ".xml")
            .into_iter()
            .enumerate()
            .map(|(i, p)| (format!("Sheet {}", i + 1), p))
            .collect();
    }
    let mut sheets = Vec::new();
    let mut budget = 16 << 20;
    for (name, path) in paths.into_iter().take(12) {
        let xml = pkg.xml(&path);
        if !xml.is_empty() {
            sheets.push(parse(name, &xml, &strings, &formats, &mut budget)?);
        }
    }
    ensure!(!sheets.is_empty(), "No readable worksheets found.");
    Ok(FilePreviewContent::Spreadsheet {
        sheets,
        active_sheet: 0,
    })
}
