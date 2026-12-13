//! Ultra-low-memory Pure-Rust In-App Document & File Previewer (zero WebView, zero external DLLs).
//! - PDF: multi-page rasterization via `hayro` (1 page rendered on demand, dropped on close)
//! - Office Open XML & ODF: `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp` via `zip` + `roxmltree`
//! - Data & Code: `.csv`, `.tsv`, `.json` (pretty-printed), `.md`, `.txt`, `.xml`, `.yaml`, `.toml`, source code
//! - Archives & Books: `.zip`, `.jar`, `.apk`, `.epub`
//! - Any unknown binary: magic-byte detection, SHA-256 checksum, and formatted hex + ASCII preview.

use iced::widget::image;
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
        rows: Vec<Vec<Vec<DocParagraph>>>,
    },
}

#[allow(dead_code)]
#[derive(Clone)]
pub enum FilePreviewContent {
    Pdf {
        pdf_bytes: Arc<Vec<u8>>,
        page_index: usize,
        page_count: usize,
        rendered: Option<(image::Handle, u32, u32)>,
        loading: bool,
        error: Option<String>,
    },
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
        sheets: Vec<(String, Vec<Vec<String>>)>,
        active_sheet: usize,
    },
    Slides {
        slides: Vec<(String, Vec<String>)>,
        active_slide: usize,
    },
    Archive {
        entries: Vec<(String, u64, u64)>,
        total_files: usize,
        total_uncompressed: u64,
    },
    BinaryInfo {
        detected_type: String,
        sha256: String,
        hex_lines: Vec<String>,
    },
}

impl FilePreviewState {
    pub fn open(path: &Path, display_name: &str) -> Self {
        let file_name = if display_name.trim().is_empty() {
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string()
        } else {
            display_name.to_string()
        };
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .or_else(|| Path::new(&file_name).extension().and_then(|e| e.to_str()))
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind_badge = if ext.is_empty() {
            "FILE".to_string()
        } else {
            ext.to_ascii_uppercase()
        };

        let content = match ext.as_str() {
            "pdf" => load_pdf_preview(path, file_size),
            "docx" => load_docx_preview(path, file_size),
            "odt" => load_odf_text_preview(path, file_size, "OpenDocument Text"),
            "xlsx" => load_xlsx_preview(path, file_size),
            "ods" => load_ods_preview(path, file_size),
            "pptx" => load_pptx_preview(path, file_size),
            "odp" => load_odp_preview(path, file_size),
            "csv" => load_delimited_preview(path, ',', "CSV Table"),
            "tsv" => load_delimited_preview(path, '\t', "TSV Table"),
            "epub" => load_epub_preview(path, file_size),
            "zip" | "jar" | "apk" => load_zip_listing(path, file_size),
            "json" => load_json_preview(path),
            e if is_text_extension(e) => load_plain_text_preview(path, is_code_extension(e), &kind_badge),
            _ => load_auto_or_binary_preview(path, file_size),
        };

        Self {
            path: path.to_path_buf(),
            file_name,
            file_size,
            kind_badge,
            zoom_pct: 125,
            sender_name: "Document".to_string(),
            sender_key: "me".to_string(),
            time_label: String::new(),
            message_id: None,
            starred: false,
            show_edit_menu: false,
            search_open: false,
            search_query: String::new(),
            content,
        }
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

    pub fn pending_pdf_render_job(&self) -> Option<(Arc<Vec<u8>>, usize, u16)> {
        if let FilePreviewContent::Pdf {
            pdf_bytes,
            page_index,
            page_count,
            loading: true,
            ..
        } = &self.content
        {
            if *page_count > 0 && !pdf_bytes.is_empty() {
                return Some((Arc::clone(pdf_bytes), *page_index, self.zoom_pct));
            }
        }
        None
    }

    pub fn apply_pdf_render_result(
        &mut self,
        rendered_page: usize,
        rendered_zoom: u16,
        result: Result<(Vec<u8>, u32, u32), String>,
    ) {
        if self.zoom_pct != rendered_zoom {
            return;
        }
        if let FilePreviewContent::Pdf {
            page_index,
            rendered,
            loading,
            error,
            ..
        } = &mut self.content
        {
            if *page_index != rendered_page {
                return;
            }
            *loading = false;
            match result {
                Ok((rgba, w, h)) => {
                    *rendered = Some((image::Handle::from_rgba(w, h, rgba), w, h));
                    *error = None;
                }
                Err(e) => {
                    *error = Some(e);
                }
            }
        }
    }

    pub fn step_pdf_page(&mut self, delta: i32) -> Option<(Arc<Vec<u8>>, usize, u16)> {
        let zoom = self.zoom_pct;
        if let FilePreviewContent::Pdf {
            pdf_bytes,
            page_index,
            page_count,
            loading,
            error,
            ..
        } = &mut self.content
        {
            if *page_count == 0 {
                return None;
            }
            let next = (*page_index as i32 + delta).clamp(0, (*page_count - 1) as i32) as usize;
            if next != *page_index {
                *page_index = next;
                *loading = true;
                *error = None;
                return Some((Arc::clone(pdf_bytes), next, zoom));
            }
        }
        None
    }

    pub fn zoom_pdf(&mut self, delta: i16) -> Option<(Arc<Vec<u8>>, usize, u16)> {
        let new_zoom = if delta == 0 {
            125
        } else {
            (i32::from(self.zoom_pct) + i32::from(delta)).clamp(75, 225) as u16
        };
        if new_zoom == self.zoom_pct {
            return None;
        }
        self.zoom_pct = new_zoom;
        if let FilePreviewContent::Pdf {
            pdf_bytes,
            page_index,
            page_count,
            loading,
            error,
            ..
        } = &mut self.content
        {
            if *page_count > 0 && !pdf_bytes.is_empty() {
                *loading = true;
                *error = None;
                return Some((Arc::clone(pdf_bytes), *page_index, new_zoom));
            }
        }
        None
    }

    pub fn select_sheet(&mut self, idx: usize) {
        if let FilePreviewContent::Spreadsheet { sheets, active_sheet } = &mut self.content {
            if idx < sheets.len() {
                *active_sheet = idx;
            }
        }
    }

    pub fn step_slide(&mut self, delta: i32) {
        if let FilePreviewContent::Slides { slides, active_slide } = &mut self.content {
            if !slides.is_empty() {
                *active_slide = (*active_slide as i32 + delta).clamp(0, (slides.len() - 1) as i32) as usize;
            }
        }
    }

    pub fn copyable_text(&self) -> Option<String> {
        match &self.content {
            FilePreviewContent::RichDoc { raw_copy_text, .. } if !raw_copy_text.is_empty() => {
                Some(raw_copy_text.clone())
            }
            FilePreviewContent::Text { raw_copy_text, .. } if !raw_copy_text.is_empty() => {
                Some(raw_copy_text.clone())
            }
            FilePreviewContent::Spreadsheet { sheets, active_sheet } => {
                sheets.get(*active_sheet).map(|(_, rows)| {
                    rows.iter()
                        .map(|r| r.join("\t"))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            }
            FilePreviewContent::Slides { slides, active_slide } => {
                slides.get(*active_slide).map(|(title, lines)| {
                    if lines.is_empty() {
                        title.clone()
                    } else {
                        format!("{title}\n{}", lines.join("\n"))
                    }
                })
            }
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
        "txt" | "md" | "markdown" | "log" | "ini" | "cfg" | "conf" | "env" | "yaml" | "yml"
            | "toml" | "xml" | "html" | "htm" | "css" | "scss" | "svg" | "rs" | "py" | "js"
            | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs"
            | "java" | "kt" | "go" | "rb" | "php" | "swift" | "sql" | "sh" | "bash" | "zsh"
            | "ps1" | "bat" | "cmd" | "dockerfile" | "gitignore" | "properties" | "gradle"
            | "rtf" | "vcf" | "ics"
    )
}

fn is_code_extension(ext: &str) -> bool {
    !matches!(ext, "txt" | "md" | "markdown" | "rtf")
}

fn load_pdf_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    if file_size > MAX_PDF_BYTES {
        return FilePreviewContent::Pdf {
            pdf_bytes: Arc::new(Vec::new()),
            page_index: 0,
            page_count: 0,
            rendered: None,
            loading: false,
            error: Some("PDF exceeds 64 MB in-app preview limit. Use Open Externally.".to_string()),
        };
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => Arc::new(b),
        Err(e) => {
            return FilePreviewContent::Pdf {
                pdf_bytes: Arc::new(Vec::new()),
                page_index: 0,
                page_count: 0,
                rendered: None,
                loading: false,
                error: Some(format!("Failed to read PDF: {e}")),
            };
        }
    };
    let pdf = match hayro::hayro_syntax::Pdf::new(Arc::clone(&bytes)) {
        Ok(p) => p,
        Err(e) => {
            return FilePreviewContent::Pdf {
                pdf_bytes: bytes,
                page_index: 0,
                page_count: 0,
                rendered: None,
                loading: false,
                error: Some(format!("Could not parse PDF ({e:?}). Try Open Externally.")),
            };
        }
    };
    let page_count = pdf.pages().len();
    if page_count == 0 {
        return FilePreviewContent::Pdf {
            pdf_bytes: bytes,
            page_index: 0,
            page_count: 0,
            rendered: None,
            loading: false,
            error: Some("PDF has 0 pages.".to_string()),
        };
    }
    FilePreviewContent::Pdf {
        pdf_bytes: bytes,
        page_index: 0,
        page_count,
        rendered: None,
        loading: true,
        error: None,
    }
}

pub fn render_pdf_page_blocking(
    pdf_bytes: &Arc<Vec<u8>>,
    page_index: usize,
    zoom_pct: u16,
) -> Result<(Vec<u8>, u32, u32), String> {
    let pdf = hayro::hayro_syntax::Pdf::new(Arc::clone(pdf_bytes))
        .map_err(|e| format!("PDF parse failed: {e:?}"))?;
    let pages = pdf.pages();
    let page = pages
        .get(page_index)
        .ok_or_else(|| format!("Page {} out of range", page_index + 1))?;
    let (raw_w, raw_h) = page.render_dimensions();
    let requested_scale = (f32::from(zoom_pct) / 100.0).clamp(0.5, 2.5);
    let max_dim = raw_w.max(raw_h).max(1.0);
    // Cap maximum rasterized dimension at 1800px to keep RAM strictly bounded.
    let safe_scale = requested_scale.min(1800.0 / max_dim).max(0.25);
    let cache = hayro::RenderCache::new();
    let interp = hayro::hayro_interpret::InterpreterSettings::default();
    let render_settings = hayro::RenderSettings::default();
    let pixmap_settings = hayro::PixmapSettings {
        x_scale: safe_scale,
        y_scale: safe_scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let pixmap = hayro::render(page, &cache, &interp, &render_settings, &pixmap_settings);
    let w = u32::from(pixmap.width());
    let h = u32::from(pixmap.height());
    let rgba = pixmap.data_as_u8_slice().to_vec();
    Ok((rgba, w, h))
}

fn read_zip_bytes(path: &Path, file_size: u64) -> Result<Vec<u8>, String> {
    if file_size > MAX_ZIP_BYTES {
        return Err("File exceeds 48 MB in-app preview limit.".to_string());
    }
    std::fs::read(path).map_err(|e| format!("Failed to read file: {e}"))
}

fn load_docx_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("Word Document (.docx)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("Word Document (.docx)", format!("Invalid DOCX archive: {e}")),
    };
    let mut xml = String::new();
    match archive.by_name("word/document.xml") {
        Ok(mut f) => {
            if let Err(e) = f.read_to_string(&mut xml) {
                return text_error("Word Document (.docx)", format!("Read error: {e}"));
            }
        }
        Err(_) => return text_error("Word Document (.docx)", "Missing word/document.xml".to_string()),
    }
    let mut blocks: Vec<DocBlock> = Vec::new();
    let mut raw_lines: Vec<String> = Vec::new();
    let mut para_count: usize = 0;
    if let Ok(doc) = roxmltree::Document::parse(&xml) {
        let body_node = doc
            .descendants()
            .find(|n| n.tag_name().name() == "body")
            .unwrap_or_else(|| doc.root_element());
        for child in body_node.children() {
            match child.tag_name().name() {
                "p" => {
                    if let Some(dp) = parse_docx_paragraph(child) {
                        raw_lines.push(dp.text.clone());
                        blocks.push(DocBlock::Paragraph(dp));
                        para_count += 1;
                    }
                }
                "tbl" => {
                    let mut rows_out: Vec<Vec<Vec<DocParagraph>>> = Vec::new();
                    for tr in child.children().filter(|n| n.tag_name().name() == "tr").take(MAX_TABLE_ROWS) {
                        let mut row_cells: Vec<Vec<DocParagraph>> = Vec::new();
                        let mut row_txt: Vec<String> = Vec::new();
                        for tc in tr.children().filter(|n| n.tag_name().name() == "tc").take(MAX_TABLE_COLS) {
                            let mut cell_paras = Vec::new();
                            let mut cell_txt = Vec::new();
                            for p in tc.children().filter(|n| n.tag_name().name() == "p") {
                                if let Some(dp) = parse_docx_paragraph(p) {
                                    cell_txt.push(dp.text.clone());
                                    cell_paras.push(dp);
                                    para_count += 1;
                                }
                            }
                            row_txt.push(cell_txt.join(" "));
                            row_cells.push(cell_paras);
                        }
                        if !row_cells.is_empty() {
                            raw_lines.push(row_txt.join("\t"));
                            rows_out.push(row_cells);
                        }
                    }
                    if !rows_out.is_empty() {
                        blocks.push(DocBlock::Table { rows: rows_out });
                    }
                }
                _ => {}
            }
            if blocks.len() >= MAX_PREVIEW_LINES {
                break;
            }
        }
    }
    if blocks.is_empty() {
        let msg = "(No readable text found in document)".to_string();
        raw_lines.push(msg.clone());
        blocks.push(DocBlock::Paragraph(DocParagraph {
            text: msg,
            font_size: 13.5,
            bold: false,
            italic: true,
            monospace: false,
            align: DocAlign::Left,
            indent_px: 0.0,
            list_marker: None,
            bottom_rule: false,
        }));
    }
    FilePreviewContent::RichDoc {
        subtitle: format!("Word Document · {para_count} paragraph(s)"),
        blocks,
        raw_copy_text: raw_lines.join("\n\n"),
    }
}

fn parse_docx_paragraph(node: roxmltree::Node<'_, '_>) -> Option<DocParagraph> {
    let mut text_out = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut monospace = false;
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
                    if let Some(val) = pr.attributes().find(|a| a.name() == "val").map(|a| a.value()) {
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
                    {
                        indent_px = (left / 20.0).clamp(0.0, 64.0);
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
    for r in node.children().filter(|n| n.tag_name().name() == "r") {
        let mut run_text = String::new();
        for child in r.children() {
            match child.tag_name().name() {
                "t" => {
                    if let Some(t) = child.text() {
                        run_text.push_str(t);
                    }
                }
                "tab" => run_text.push_str("    "),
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
                        let off = rp.attributes().any(|a| a.name() == "val" && (a.value() == "0" || a.value() == "false"));
                        if !off {
                            bold_runs += 1;
                        }
                    }
                    "i" => {
                        let off = rp.attributes().any(|a| a.name() == "val" && (a.value() == "0" || a.value() == "false"));
                        if !off {
                            italic_runs += 1;
                        }
                    }
                    "rFonts" => {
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
                            let px = (half_pt * 0.65).clamp(11.0, 24.0);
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
    let trimmed = text_out.trim_end().to_string();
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
        bold,
        italic,
        monospace,
        align,
        indent_px,
        list_marker,
        bottom_rule,
    })
}

fn load_odf_text_preview(path: &Path, file_size: u64, label: &str) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error(label, e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error(label, format!("Invalid archive: {e}")),
    };
    let mut xml = String::new();
    if let Ok(mut f) = archive.by_name("content.xml") {
        let _ = f.read_to_string(&mut xml);
    }
    let mut lines = Vec::new();
    if let Ok(doc) = roxmltree::Document::parse(&xml) {
        for node in doc.descendants() {
            if matches!(node.tag_name().name(), "p" | "h") {
                let text_acc: String = node
                    .descendants()
                    .filter_map(|n| n.text())
                    .collect::<Vec<_>>()
                    .join("");
                let trimmed = text_acc.trim().to_string();
                if !trimmed.is_empty() {
                    lines.push(trimmed);
                    if lines.len() >= MAX_PREVIEW_LINES {
                        break;
                    }
                }
            }
        }
    }
    if lines.is_empty() {
        lines.push("(No readable text found)".to_string());
    }
    let raw = lines.join("\n\n");
    FilePreviewContent::Text {
        subtitle: format!("{label} · {} paragraph(s)", lines.len()),
        lines,
        raw_copy_text: raw,
        monospace: false,
    }
}

fn load_xlsx_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("Excel Spreadsheet (.xlsx)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("Excel Spreadsheet (.xlsx)", format!("Invalid XLSX: {e}")),
    };

    // Parse shared strings table if present.
    let mut shared_strings: Vec<String> = Vec::new();
    if let Ok(mut ss) = archive.by_name("xl/sharedStrings.xml") {
        let mut xml = String::new();
        if ss.read_to_string(&mut xml).is_ok() {
            if let Ok(doc) = roxmltree::Document::parse(&xml) {
                for si in doc.descendants().filter(|n| n.tag_name().name() == "si") {
                    let val: String = si
                        .descendants()
                        .filter(|n| n.tag_name().name() == "t")
                        .filter_map(|n| n.text())
                        .collect();
                    shared_strings.push(val);
                }
            }
        }
    }

    // Discover worksheet paths in numeric order.
    let mut sheet_paths: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
                let num = name
                    .trim_start_matches("xl/worksheets/sheet")
                    .trim_end_matches(".xml")
                    .parse::<usize>()
                    .unwrap_or(i + 1);
                sheet_paths.push((num, name));
            }
        }
    }
    sheet_paths.sort_by_key(|(n, _)| *n);

    let mut sheets = Vec::new();
    for (num, spath) in sheet_paths.into_iter().take(12) {
        let mut xml = String::new();
        if let Ok(mut f) = archive.by_name(&spath) {
            let _ = f.read_to_string(&mut xml);
        }
        let mut rows: Vec<Vec<String>> = Vec::new();
        if let Ok(doc) = roxmltree::Document::parse(&xml) {
            for row_node in doc.descendants().filter(|n| n.tag_name().name() == "row") {
                let mut row_vals = Vec::new();
                for cell in row_node.children().filter(|n| n.tag_name().name() == "c") {
                    let ctype = cell.attribute("t").unwrap_or("");
                    let val = if ctype == "s" {
                        cell.children()
                            .find(|n| n.tag_name().name() == "v")
                            .and_then(|n| n.text())
                            .and_then(|s| s.parse::<usize>().ok())
                            .and_then(|idx| shared_strings.get(idx))
                            .cloned()
                            .unwrap_or_default()
                    } else if ctype == "inlineStr" {
                        cell.descendants()
                            .filter(|n| n.tag_name().name() == "t")
                            .filter_map(|n| n.text())
                            .collect()
                    } else {
                        cell.children()
                            .find(|n| n.tag_name().name() == "v")
                            .and_then(|n| n.text())
                            .unwrap_or("")
                            .to_string()
                    };
                    row_vals.push(val);
                    if row_vals.len() >= MAX_TABLE_COLS {
                        break;
                    }
                }
                if row_vals.iter().any(|v| !v.is_empty()) {
                    rows.push(row_vals);
                    if rows.len() >= MAX_TABLE_ROWS {
                        break;
                    }
                }
            }
        }
        sheets.push((format!("Sheet {num}"), rows));
    }

    if sheets.is_empty() {
        return text_error("Excel Spreadsheet (.xlsx)", "No worksheets found.".to_string());
    }
    FilePreviewContent::Spreadsheet {
        sheets,
        active_sheet: 0,
    }
}

fn load_ods_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("OpenDocument Spreadsheet (.ods)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("OpenDocument Spreadsheet (.ods)", format!("Invalid ODS: {e}")),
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
            for tr in table.children().filter(|n| n.tag_name().name() == "table-row") {
                let mut rvals = Vec::new();
                for tc in tr.children().filter(|n| n.tag_name().name() == "table-cell") {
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
            sheets.push((sname, rows));
        }
    }
    if sheets.is_empty() {
        return text_error("OpenDocument Spreadsheet (.ods)", "No tables found.".to_string());
    }
    FilePreviewContent::Spreadsheet {
        sheets,
        active_sheet: 0,
    }
}

fn load_pptx_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("PowerPoint Presentation (.pptx)", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("PowerPoint Presentation (.pptx)", format!("Invalid PPTX: {e}")),
    };
    let mut slide_paths: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") {
                let num = name
                    .trim_start_matches("ppt/slides/slide")
                    .trim_end_matches(".xml")
                    .parse::<usize>()
                    .unwrap_or(i + 1);
                slide_paths.push((num, name));
            }
        }
    }
    slide_paths.sort_by_key(|(n, _)| *n);

    let mut slides = Vec::new();
    for (num, spath) in slide_paths.into_iter().take(80) {
        let mut xml = String::new();
        if let Ok(mut f) = archive.by_name(&spath) {
            let _ = f.read_to_string(&mut xml);
        }
        let mut lines = Vec::new();
        if let Ok(doc) = roxmltree::Document::parse(&xml) {
            for p in doc.descendants().filter(|n| n.tag_name().name() == "p") {
                let txt: String = p
                    .descendants()
                    .filter(|n| n.tag_name().name() == "t")
                    .filter_map(|n| n.text())
                    .collect();
                let trimmed = txt.trim().to_string();
                if !trimmed.is_empty() {
                    lines.push(trimmed);
                }
            }
        }
        let title = if lines.is_empty() {
            format!("Slide {num}")
        } else {
            let first = lines.remove(0);
            format!("Slide {num}: {first}")
        };
        slides.push((title, lines));
    }
    if slides.is_empty() {
        return text_error("PowerPoint Presentation (.pptx)", "No slides found.".to_string());
    }
    FilePreviewContent::Slides {
        slides,
        active_slide: 0,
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
            slides.push((format!("Slide {}", idx + 1), lines));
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

fn load_epub_preview(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("EPUB eBook", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("EPUB eBook", format!("Invalid EPUB: {e}")),
    };
    let mut chapter_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let n = f.name().to_string();
            if n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm") {
                chapter_names.push(n);
            }
        }
    }
    chapter_names.sort();
    let mut lines = Vec::new();
    for cname in chapter_names.into_iter().take(20) {
        let mut html = String::new();
        if let Ok(mut f) = archive.by_name(&cname) {
            let _ = f.read_to_string(&mut html);
        }
        let stripped = strip_html_tags(&html);
        for l in stripped.lines() {
            let t = l.trim();
            if !t.is_empty() {
                lines.push(t.to_string());
                if lines.len() >= MAX_PREVIEW_LINES {
                    break;
                }
            }
        }
        if lines.len() >= MAX_PREVIEW_LINES {
            break;
        }
    }
    if lines.is_empty() {
        lines.push("(No readable chapter text found)".to_string());
    }
    let raw = lines.join("\n");
    FilePreviewContent::Text {
        subtitle: format!("EPUB eBook · {} line(s)", lines.len()),
        lines,
        raw_copy_text: raw,
        monospace: false,
    }
}

fn load_zip_listing(path: &Path, file_size: u64) -> FilePreviewContent {
    let bytes = match read_zip_bytes(path, file_size) {
        Ok(b) => b,
        Err(e) => return text_error("ZIP Archive", e),
    };
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(e) => return text_error("ZIP Archive", format!("Invalid archive: {e}")),
    };
    let total_files = archive.len();
    let mut total_uncompressed = 0u64;
    let mut entries = Vec::new();
    for i in 0..total_files {
        if let Ok(f) = archive.by_index(i) {
            total_uncompressed = total_uncompressed.saturating_add(f.size());
            if entries.len() < 400 {
                entries.push((f.name().to_string(), f.size(), f.compressed_size()));
            }
        }
    }
    FilePreviewContent::Archive {
        entries,
        total_files,
        total_uncompressed,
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
        sheets: vec![(title.to_string(), rows)],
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
    let lines: Vec<String> = formatted.lines().take(MAX_PREVIEW_LINES).map(ToString::to_string).collect();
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
    let lines: Vec<String> = raw.lines().take(MAX_PREVIEW_LINES).map(ToString::to_string).collect();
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
    for (row_idx, chunk) in head.iter().take(1024).collect::<Vec<_>>().chunks(16).enumerate() {
        let mut hex_part = String::with_capacity(48);
        let mut ascii_part = String::with_capacity(16);
        for (i, &&b) in chunk.iter().enumerate() {
            if i == 8 {
                hex_part.push(' ');
            }
            hex_part.push_str(&format!("{b:02X} "));
            ascii_part.push(if (0x20..=0x7E).contains(&b) { b as char } else { '.' });
        }
        hex_lines.push(format!("{:04X}: {:<49} |{ascii_part}|", row_idx * 16, hex_part));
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
