#![allow(dead_code)]
//! Ultra-low-memory Pure-Rust In-App Document & File Previewer (zero WebView, zero external DLLs).
//! - PDF: multi-page rasterization via `hayro` (bounded viewport cache and text layer)
//! - Office Open XML & ODF: `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp` via `zip` + `roxmltree`
//! - Data & Code: `.csv`, `.tsv`, `.json` (pretty-printed), `.md`, `.txt`, `.xml`, `.yaml`, `.toml`, source code
//! - Archives & Books: `.zip`, `.jar`, `.apk`, `.rar`, `.7z`, `.epub`
//! - Vector art and structured cards: `.svg`, `.vcf`, `.ics`
//! - Any unknown binary: magic-byte detection, SHA-256 checksum, and formatted hex + ASCII preview.

pub mod archive;
pub mod package;
pub mod paper;
pub mod pdf;
pub mod reading;
pub mod sheet;
pub mod slides;
use package::Package;

use crate::gpui_image::{self, RenderImage};
use crate::preview_layout::Paper;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ZIP_BYTES: u64 = 48 * 1024 * 1024;
const MAX_TEXT_READ_BYTES: usize = 256 * 1024;
const MAX_PREVIEW_LINES: usize = 2000;
const MAX_TABLE_ROWS: usize = 300;
const MAX_TABLE_COLS: usize = 16;

#[derive(Clone)]
pub struct FilePreviewState {
    pub path: PathBuf,
    pub file_name: String,
    pub file_size: u64,
    pub kind_badge: String,
    pub zoom_pct: u16,
    pub sender_name: String,
    pub sender_key: String,
    pub time_label: String,
    pub message_id: Option<crate::types::MessageId>,
    pub starred: bool,
    pub show_edit_menu: bool,
    pub word_wrap: bool,
    pub search_open: bool,
    pub search_query: String,
    pub content: FilePreviewContent,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
pub struct DocParagraph {
    pub text: String,
    pub font_size: f32,
    pub family: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
    pub align: DocAlign,
    pub indent_px: f32,
    pub list_marker: Option<String>,
    pub bottom_rule: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum DocBlock {
    Paragraph(DocParagraph),
    Table {
        rows: Vec<Vec<paper::Cell>>,
        widths: Vec<f32>,
    },
    Image(package::Picture),
    PageBreak,
    SectionEnd(paper::Section),
}

#[allow(dead_code)]
#[derive(Clone)]
pub enum FilePreviewContent {
    Loading,
    Vector(Arc<RenderImage>),
    Cards(Vec<reading::Card>),
    Book {
        chapters: Vec<reading::Chapter>,
        active: usize,
        font: u8,
    },
    Markdown {
        raw: String,
        blocks: Vec<reading::Block>,
    },
    Pdf(pdf::Document),
    RichDoc {
        blocks: Vec<DocBlock>,
        raw_copy_text: String,
        subtitle: String,
    },
    Text {
        lines: Vec<String>,
        raw_copy_text: String,
        monospace: bool,
        subtitle: String,
    },
    Spreadsheet {
        sheets: Vec<sheet::Sheet>,
        active_sheet: usize,
    },
    Slides {
        slides: Vec<slides::Slide>,
        active_slide: usize,
    },
    Archive(archive::Tree),
    BinaryInfo {
        detected_type: String,
        sha256: String,
        hex_lines: Vec<String>,
    },
}

impl FilePreviewState {
    pub fn loading(path: &Path, display_name: &str) -> Self {
        let file_name = if display_name.trim().is_empty() {
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string()
        } else {
            display_name.to_string()
        };
        let ext = Path::new(&file_name)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|ext| !ext.is_empty() && !ext.eq_ignore_ascii_case("bin"))
            .or_else(|| path.extension().and_then(|e| e.to_str()))
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind_badge = if ext.is_empty() {
            "FILE".to_string()
        } else {
            ext.to_ascii_uppercase()
        };

        Self {
            path: path.to_path_buf(),
            file_name,
            file_size: 0,
            kind_badge,
            zoom_pct: 100,
            sender_name: "Document".to_string(),
            sender_key: "me".to_string(),
            time_label: String::new(),
            message_id: None,
            starred: false,
            show_edit_menu: false,
            word_wrap: true,
            search_open: false,
            search_query: String::new(),
            content: FilePreviewContent::Loading,
        }
    }

    pub fn open(path: &Path, display_name: &str) -> Self {
        let mut state = Self::loading(path, display_name);
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        state.file_size = file_size;
        state.content = match state.kind_badge.to_ascii_lowercase().as_str() {
            "pdf" => load_pdf_preview(path, file_size),
            "docx" => Package::new(path, file_size)
                .and_then(paper::docx)
                .unwrap_or_else(|e| text_error("DOCX", e.to_string())),
            "odt" => Package::new(path, file_size)
                .and_then(paper::odt)
                .unwrap_or_else(|e| text_error("ODT", e.to_string())),
            "xlsx" => Package::new(path, file_size)
                .and_then(sheet::xlsx)
                .unwrap_or_else(|e| text_error("XLSX", e.to_string())),
            "ods" => load_ods_preview(path, file_size),
            "pptx" => Package::new(path, file_size)
                .and_then(slides::pptx)
                .unwrap_or_else(|e| text_error("PPTX", e.to_string())),
            "odp" => load_odp_preview(path, file_size),
            "csv" => load_delimited_preview(path, ',', "CSV Table"),
            "tsv" => load_delimited_preview(path, '\t', "TSV Table"),
            "epub" => Package::new(path, file_size)
                .and_then(reading::epub)
                .unwrap_or_else(|e| text_error("EPUB", e.to_string())),
            "svg" => reading::svg(path, file_size)
                .map(FilePreviewContent::Vector)
                .unwrap_or_else(|e| text_error("SVG", e.to_string())),
            "ics" | "vcf" => match read_capped_utf8(path) {
                Ok(raw) => {
                    let cards = reading::cards(&raw, state.kind_badge == "ICS");
                    if cards.is_empty() {
                        text_error(&state.kind_badge, "No readable entries".into())
                    } else {
                        FilePreviewContent::Cards(cards)
                    }
                }
                Err(e) => text_error(&state.kind_badge, e),
            },
            "md" | "markdown" => match read_capped_utf8(path) {
                Ok(raw) => FilePreviewContent::Markdown {
                    blocks: reading::markdown(&raw),
                    raw,
                },
                Err(e) => text_error("Markdown", e),
            },
            "zip" | "jar" | "apk" | "7z" | "rar" => read_zip_bytes(path, file_size)
                .and_then(|bytes| archive::Tree::open(bytes).map_err(|e| e.to_string()))
                .map(FilePreviewContent::Archive)
                .unwrap_or_else(|e| text_error("Archive", e)),
            "json" => load_json_preview(path),
            e if is_text_extension(e) => {
                load_plain_text_preview(path, is_code_extension(e), &state.kind_badge)
            }
            _ => load_auto_or_binary_preview(path, file_size),
        };
        state
    }

    pub fn with_context(
        mut self,
        sender_name: String,
        sender_key: String,
        time_label: String,
        message_id: Option<crate::types::MessageId>,
        starred: bool,
    ) -> Self {
        self.sender_name = sender_name;
        self.sender_key = sender_key;
        self.time_label = time_label;
        self.message_id = message_id;
        self.starred = starred;
        self
    }

    pub fn select_sheet(&mut self, idx: usize) {
        if let FilePreviewContent::Spreadsheet {
            sheets,
            active_sheet,
        } = &mut self.content
            && idx < sheets.len()
        {
            *active_sheet = idx;
        }
    }

    pub fn step_slide(&mut self, delta: i32) {
        if let FilePreviewContent::Slides {
            slides,
            active_slide,
        } = &mut self.content
            && !slides.is_empty()
        {
            *active_slide =
                (*active_slide as i32 + delta).clamp(0, (slides.len() - 1) as i32) as usize;
        }
    }

    pub fn can_search(&self) -> bool {
        matches!(
            self.content,
            FilePreviewContent::Pdf(_)
                | FilePreviewContent::RichDoc { .. }
                | FilePreviewContent::Markdown { .. }
                | FilePreviewContent::Text { .. }
                | FilePreviewContent::Spreadsheet { .. }
                | FilePreviewContent::Archive(_)
        )
    }

    pub fn copyable_text(&self) -> Option<String> {
        match &self.content {
            FilePreviewContent::Markdown { raw, .. } => Some(raw.clone()),
            FilePreviewContent::Book {
                chapters, active, ..
            } => chapters
                .get(*active)
                .map(|c| format!("{}\n\n{}", c.title, c.paragraphs.join("\n\n"))),
            FilePreviewContent::Cards(cards) => Some(
                cards
                    .iter()
                    .map(|c| {
                        format!(
                            "{}\n{}",
                            c.title,
                            c.fields
                                .iter()
                                .map(|(key, v)| format!("{key}: {v}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            ),
            FilePreviewContent::RichDoc { raw_copy_text, .. } if !raw_copy_text.is_empty() => {
                Some(raw_copy_text.clone())
            }
            FilePreviewContent::Text { raw_copy_text, .. } if !raw_copy_text.is_empty() => {
                Some(raw_copy_text.clone())
            }
            FilePreviewContent::Spreadsheet {
                sheets,
                active_sheet,
            } => sheets.get(*active_sheet).map(|sheet| {
                sheet
                    .rows
                    .iter()
                    .map(|r| r.join("\t"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
            FilePreviewContent::Slides {
                slides,
                active_slide,
            } => slides.get(*active_slide).map(|slide| slide.text.clone()),
            _ => None,
        }
    }
}

pub fn is_video_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("mp4" | "m4v" | "mov")
    )
}

pub fn is_audio_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("mp3" | "wav" | "ogg" | "opus" | "m4a" | "aac")
    )
}

fn is_text_extension(ext: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "markdown"
            | "log"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "svg"
            | "rs"
            | "py"
            | "js"
            | "mjs"
            | "cjs"
            | "ts"
            | "tsx"
            | "jsx"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cc"
            | "cs"
            | "java"
            | "kt"
            | "go"
            | "rb"
            | "php"
            | "swift"
            | "sql"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "bat"
            | "cmd"
            | "dockerfile"
            | "gitignore"
            | "properties"
            | "gradle"
            | "rtf"
            | "vcf"
            | "ics"
    )
}

fn is_code_extension(ext: &str) -> bool {
    !matches!(ext, "txt" | "md" | "markdown" | "rtf")
}

fn load_pdf_preview(path: &Path, size: u64) -> FilePreviewContent {
    pdf::open(path, size)
        .map(FilePreviewContent::Pdf)
        .unwrap_or_else(|e| text_error("PDF", e.to_string()))
}

fn read_zip_bytes(path: &Path, file_size: u64) -> Result<Vec<u8>, String> {
    if file_size > MAX_ZIP_BYTES {
        return Err("File exceeds 48 MB in-app preview limit.".to_string());
    }
    std::fs::read(path).map_err(|e| format!("Failed to read file: {e}"))
}

fn parse_docx_paragraph(node: roxmltree::Node<'_, '_>) -> Option<DocParagraph> {
    let mut text_out = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut monospace = false;
    let mut family = None;
    let mut align = DocAlign::Left;
    let mut font_size = 13.5_f32;
    let mut indent_px = 0.0_f32;
    let mut list_marker: Option<String> = None;
    let mut bottom_rule = false;

    if let Some(ppr) = node.children().find(|n| n.tag_name().name() == "pPr") {
        for pr in ppr.children() {
            match pr.tag_name().name() {
                "pStyle" => {
                    let val = pr
                        .attributes()
                        .find(|a| a.name() == "val")
                        .map(|a| a.value().to_ascii_lowercase())
                        .unwrap_or_default();
                    if val.contains("title") || val == "heading1" || val == "1" {
                        font_size = 20.0;
                        bold = true;
                        bottom_rule = val.contains("title") || val == "heading1";
                    } else if val == "heading2" || val == "2" {
                        font_size = 16.5;
                        bold = true;
                    } else if val == "heading3" || val == "3" || val.contains("subtitle") {
                        font_size = 14.5;
                        bold = true;
                    } else if val.contains("code") || val.contains("preformatted") {
                        monospace = true;
                        font_size = 12.5;
                    } else if val.contains("list") {
                        list_marker = Some("•".to_string());
                        indent_px = 14.0;
                    }
                }
                "jc" => {
                    if let Some(val) = pr
                        .attributes()
                        .find(|a| a.name() == "val")
                        .map(|a| a.value())
                    {
                        align = match val {
                            "center" => DocAlign::Center,
                            "right" | "end" => DocAlign::Right,
                            _ => DocAlign::Left,
                        };
                    }
                }
                "numPr" => {
                    list_marker = Some("•".to_string());
                    indent_px = 16.0;
                }
                "pBdr" => {
                    if pr.children().any(|c| c.tag_name().name() == "bottom") {
                        bottom_rule = true;
                    }
                }
                "ind" => {
                    if let Some(left) = pr
                        .attributes()
                        .find(|a| a.name() == "left")
                        .and_then(|a| a.value().parse::<f32>().ok())
                        && left.is_finite()
                    {
                        indent_px = (left / 15.0).clamp(0.0, 480.0);
                    }
                }
                _ => {}
            }
        }
    }

    let mut total_runs = 0usize;
    let mut bold_runs = 0usize;
    let mut italic_runs = 0usize;
    let mut mono_runs = 0usize;
    for r in node.descendants().filter(|n| n.tag_name().name() == "r") {
        let mut run_text = String::new();
        for child in r.children() {
            match child.tag_name().name() {
                "t" => {
                    if let Some(t) = child.text() {
                        run_text.push_str(t);
                    }
                }
                "tab" => run_text.push_str("    "),
                "br" if child
                    .attributes()
                    .any(|a| a.name() == "type" && a.value() == "page") =>
                {
                    run_text.push('\u{c}');
                }
                "br" | "cr" => run_text.push('\n'),
                _ => {}
            }
        }
        if run_text.is_empty() {
            continue;
        }
        total_runs += 1;
        if let Some(rpr) = r.children().find(|n| n.tag_name().name() == "rPr") {
            for rp in rpr.children() {
                match rp.tag_name().name() {
                    "b" => {
                        let off = rp.attributes().any(|a| {
                            a.name() == "val" && (a.value() == "0" || a.value() == "false")
                        });
                        if !off {
                            bold_runs += 1;
                        }
                    }
                    "i" => {
                        let off = rp.attributes().any(|a| {
                            a.name() == "val" && (a.value() == "0" || a.value() == "false")
                        });
                        if !off {
                            italic_runs += 1;
                        }
                    }
                    "rFonts" => {
                        family = family.or_else(|| paper::family(rp));
                        if rp.attributes().any(|a| {
                            let v = a.value().to_ascii_lowercase();
                            v.contains("consolas") || v.contains("courier") || v.contains("mono")
                        }) {
                            mono_runs += 1;
                        }
                    }
                    "sz" => {
                        if let Some(half_pt) = rp
                            .attributes()
                            .find(|a| a.name() == "val")
                            .and_then(|a| a.value().parse::<f32>().ok())
                        {
                            let px = (half_pt * 2. / 3.).clamp(11.0, 36.0);
                            if px > font_size {
                                font_size = px;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        text_out.push_str(&run_text);
    }
    let trimmed = text_out
        .trim_end_matches(|c: char| c != '\u{c}' && c.is_whitespace())
        .to_string();
    if trimmed.is_empty() {
        return None;
    }
    if total_runs > 0 {
        if bold_runs * 2 >= total_runs {
            bold = true;
        }
        if italic_runs * 2 >= total_runs {
            italic = true;
        }
        if mono_runs * 2 >= total_runs {
            monospace = true;
        }
    }
    Some(DocParagraph {
        text: trimmed,
        font_size,
        family,
        bold,
        italic,
        monospace,
        align,
        indent_px,
        list_marker,
        bottom_rule,
    })
}

fn load_ods_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("OpenDocument Spreadsheet (.ods)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => {
            return text_error(
                "OpenDocument Spreadsheet (.ods)",
                format!("Invalid ODS: {e}"),
            );
        }
    };
    let mut xml = String::new();
    if let Ok(mut f) = archive.by_name("content.xml") {
        let _ = f.read_to_string(&mut xml);
    }
    let mut sheets = Vec::new();
    if let Ok(doc) = roxmltree::Document::parse(&xml) {
        for (idx, table) in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "table")
            .take(10)
            .enumerate()
        {
            let sname = table
                .attribute(("urn:oasis:names:tc:opendocument:xmlns:table:1.0", "name"))
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("Sheet {}", idx + 1));
            let mut rows = Vec::new();
            for tr in table
                .children()
                .filter(|n| n.tag_name().name() == "table-row")
            {
                let mut rvals = Vec::new();
                for tc in tr
                    .children()
                    .filter(|n| n.tag_name().name() == "table-cell")
                {
                    let txt: String = tc
                        .descendants()
                        .filter(|n| n.tag_name().name() == "p")
                        .filter_map(|n| n.text())
                        .collect::<Vec<_>>()
                        .join(" ");
                    rvals.push(txt);
                    if rvals.len() >= MAX_TABLE_COLS {
                        break;
                    }
                }
                if rvals.iter().any(|v| !v.is_empty()) {
                    rows.push(rvals);
                    if rows.len() >= MAX_TABLE_ROWS {
                        break;
                    }
                }
            }
            sheets.push(sheet::Sheet::plain(sname, rows));
        }
    }
    if sheets.is_empty() {
        return text_error(
            "OpenDocument Spreadsheet (.ods)",
            "No tables found.".to_string(),
        );
    }
    FilePreviewContent::Spreadsheet {
        sheets,
        active_sheet: 0,
    }
}

fn load_odp_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("Presentation (.odp)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("Presentation (.odp)", format!("Invalid ODP: {e}")),
    };
    let mut xml = String::new();
    if let Ok(mut f) = archive.by_name("content.xml") {
        let _ = f.read_to_string(&mut xml);
    }
    let mut slides = Vec::new();
    if let Ok(doc) = roxmltree::Document::parse(&xml) {
        for (idx, page) in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "page")
            .take(80)
            .enumerate()
        {
            let mut lines = Vec::new();
            for p in page.descendants().filter(|n| n.tag_name().name() == "p") {
                let txt: String = p.descendants().filter_map(|n| n.text()).collect();
                let trimmed = txt.trim().to_string();
                if !trimmed.is_empty() {
                    lines.push(trimmed);
                }
            }
            slides.push(slides::Slide::plain(format!("Slide {}", idx + 1), lines));
        }
    }
    if slides.is_empty() {
        return text_error("Presentation (.odp)", "No slides found.".to_string());
    }
    FilePreviewContent::Slides {
        slides,
        active_slide: 0,
    }
}

fn load_delimited_preview(path: &Path, sep: char, title: &str) -> FilePreviewContent {
    let raw = match read_capped_utf8(path) {
        Ok(s) => s,
        Err(e) => return text_error(title, e),
    };
    let mut rows = Vec::new();
    for line in raw.lines().take(MAX_TABLE_ROWS) {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<String> = parse_delimited_line(line, sep)
            .into_iter()
            .take(MAX_TABLE_COLS)
            .collect();
        rows.push(cols);
    }
    FilePreviewContent::Spreadsheet {
        sheets: vec![sheet::Sheet::plain(title.to_string(), rows)],
        active_sheet: 0,
    }
}

fn parse_delimited_line(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == sep && !in_quotes {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn load_json_preview(path: &Path) -> FilePreviewContent {
    let raw = match read_capped_utf8(path) {
        Ok(s) => s,
        Err(e) => return text_error("JSON", e),
    };
    let formatted = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or(raw);
    let lines: Vec<String> = formatted
        .lines()
        .take(MAX_PREVIEW_LINES)
        .map(ToString::to_string)
        .collect();
    FilePreviewContent::Text {
        subtitle: format!("JSON · {} line(s)", lines.len()),
        lines,
        raw_copy_text: formatted,
        monospace: true,
    }
}

fn load_plain_text_preview(path: &Path, monospace: bool, badge: &str) -> FilePreviewContent {
    let raw = match read_capped_utf8(path) {
        Ok(s) => s,
        Err(e) => return text_error(badge, e),
    };
    let lines: Vec<String> = raw
        .lines()
        .take(MAX_PREVIEW_LINES)
        .map(ToString::to_string)
        .collect();
    FilePreviewContent::Text {
        subtitle: format!("{badge} · {} line(s)", lines.len()),
        lines,
        raw_copy_text: raw,
        monospace,
    }
}

fn load_auto_or_binary_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => return text_error("File", format!("Cannot open file: {e}")),
    };
    let mut head = vec![0u8; 4096.min(file_size as usize).max(1)];
    let n = f.read(&mut head).unwrap_or(0);
    head.truncate(n);

    // Auto-detect PDF or plain UTF-8 text even if file has no extension.
    if head.starts_with(b"%PDF-") {
        return load_pdf_preview(path, file_size);
    }
    if !head.is_empty() && !head.contains(&0) && std::str::from_utf8(&head).is_ok() {
        return load_plain_text_preview(path, true, "TEXT");
    }

    let detected_type = detect_magic_type(&head).to_string();
    // Compute SHA-256 (streamed cleanly in 64 KiB chunks).
    let sha256 = compute_file_sha256(path).unwrap_or_else(|| "unavailable".to_string());
    let mut hex_lines = Vec::new();
    for (row_idx, chunk) in head
        .iter()
        .take(1024)
        .collect::<Vec<_>>()
        .chunks(16)
        .enumerate()
    {
        let mut hex_part = String::with_capacity(48);
        let mut ascii_part = String::with_capacity(16);
        for (i, &&b) in chunk.iter().enumerate() {
            if i == 8 {
                hex_part.push(' ');
            }
            hex_part.push_str(&format!("{b:02X} "));
            ascii_part.push(if (0x20..=0x7E).contains(&b) {
                b as char
            } else {
                '.'
            });
        }
        hex_lines.push(format!(
            "{:04X}: {:<49} |{ascii_part}|",
            row_idx * 16,
            hex_part
        ));
    }
    FilePreviewContent::BinaryInfo {
        detected_type,
        sha256,
        hex_lines,
    }
}

fn read_capped_utf8(path: &Path) -> Result<String, String> {
    let f = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let mut buf = Vec::new();
    f.take(MAX_TEXT_READ_BYTES as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read file: {e}"))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn compute_file_sha256(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Some(hex)
}

fn detect_magic_type(b: &[u8]) -> &'static str {
    if b.starts_with(b"%PDF-") {
        "PDF Document"
    } else if b.starts_with(b"PK\x03\x04") {
        "ZIP / Office / APK Archive"
    } else if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "PNG Image"
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "JPEG Image"
    } else if b.starts_with(b"RIFF") && b.len() >= 12 && &b[8..12] == b"WEBP" {
        "WebP Image"
    } else if b.starts_with(b"Rar!") {
        "RAR Archive"
    } else if b.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        "7-Zip Archive"
    } else if b.starts_with(&[0x1F, 0x8B]) {
        "GZIP Compressed Archive"
    } else if b.starts_with(b"SQLite format 3\0") {
        "SQLite 3 Database"
    } else if b.starts_with(b"MZ") {
        "Windows Executable / DLL (PE)"
    } else if b.starts_with(b"\x7FELF") {
        "Linux Binary (ELF)"
    } else if b.starts_with(b"OggS") {
        "Ogg Audio / Opus"
    } else if b.len() >= 8 && &b[4..8] == b"ftyp" {
        "ISO-BMFF Video / Audio (MP4 / M4A)"
    } else {
        "Binary File"
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len() / 2);
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
}

fn text_error(label: &str, msg: String) -> FilePreviewContent {
    FilePreviewContent::Text {
        subtitle: label.to_string(),
        lines: vec![msg.clone()],
        raw_copy_text: msg,
        monospace: false,
    }
}

#[cfg(test)]
mod tests;
