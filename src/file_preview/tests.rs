use super::*;
use base64::Engine;
use std::io::Write;
use zip::write::SimpleFileOptions;

fn preview(name: &str, bytes: &[u8]) -> FilePreviewState {
    let mut temp = tempfile::NamedTempFile::new().unwrap();
    temp.write_all(bytes).unwrap();
    FilePreviewState::open(temp.path(), name)
}
fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, bytes) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn pixel() -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 2, image::Rgba([30, 90, 180, 255]))
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}
#[test]
fn archive_paths_are_not_destinations() {
    let zip = package(&[
        ("../../outside", b"bad"),
        ("/absolute", b"bad"),
        ("C:\\windows", b"bad"),
        ("ok/f.txt", b"preview"),
    ]);
    let tree = archive::Tree::open(zip).unwrap();
    assert_eq!(tree.entries.len(), 2);
    assert_eq!(tree.entries[0].path, "ok");
    let file = &tree.entries[1];
    let dest = tempfile::NamedTempFile::new().unwrap();
    assert!(file.extract(&tree.input(), dest.path()).is_err());
    assert_eq!(dest.as_file().metadata().unwrap().len(), 0);
}
#[test]
fn select_one_member_in_each_archive_format() {
    // Minimal stored archives, each with the same dir/test.txt payload.
    let b64 = base64::engine::general_purpose::STANDARD;
    for (name,bytes) in [
        ("test.zip",package(&[("dir/test.txt",b"preview"),("unselected.txt",b"other")])),
        ("test.rar",b64.decode("UmFyIRoHAM+QcwAADQAAAAAAAABMFnQAgCwABwAAAAcAAAADMC+FuQAAAAAUMAwApIEAAGRpci90ZXN0LnR4dHByZXZpZXcEsHsAAAcA").unwrap()),
        ("test.7z",b64.decode("N3q8ryccAARbP9nFBwAAAAAAAAA2AAAAAAAAAMsr4cNwcmV2aWV3AQQGAAEJBwAHCwEAAQEADAcACAAABQERGwBkAGkAcgAvAHQAZQBzAHQALgB0AHgAdAAAAAAA").unwrap())
    ] {
        let fp=preview(name,&bytes);
        let FilePreviewContent::Archive(tree)=fp.content else {panic!("{name}: {:?}",fp.copyable_text())};
        assert!(tree.entries[0].is_folder());
        assert_eq!(tree.entries[1].path,"dir/test.txt");
        let dir=tempfile::tempdir().unwrap();
        let out=dir.path().join("chosen.txt");
        tree.entries[1].extract(&tree.input(),&out).unwrap();
        assert_eq!(std::fs::read(out).unwrap(),b"preview");
        assert_eq!(dir.path().read_dir().unwrap().count(),1);
    }
}
#[test]
fn contact_photo_and_folded_properties() {
    let photo = base64::engine::general_purpose::STANDARD.encode(pixel());
    let input = format!(
        "BEGIN:VCARD\r\nFN:Example\r\n Person\r\nitem1.TEL;TYPE=cell:tel:+123\r\nPHOTO;ENCODING=b:{photo}\r\nEND:VCARD"
    );
    let FilePreviewContent::Cards(cards) = preview("card.vcf", input.as_bytes()).content else {
        panic!()
    };
    assert_eq!(cards[0].title, "ExamplePerson");
    assert_eq!(cards[0].fields[0].1, "+123");
    assert!(cards[0].photo.is_some());
}
#[test]
fn calendar_preserves_timezone_and_location() {
    let cards = reading::cards(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Discuss\nDTSTART;TZID=Asia/Jakarta:20250316T131500\nDTEND:20250316T070000Z\nLOCATION:Room 1\\, West\nEND:VEVENT\nEND:VCALENDAR",
        true,
    );
    assert_eq!(cards[0].fields[0].1, "2025-03-16  13:15 Asia/Jakarta");
    assert_eq!(cards[0].fields[1].1, "2025-03-16  07:00 UTC");
    assert_eq!(cards[0].fields[2].1, "Room 1, West");
}
#[test]
fn github_tables_links_and_code() {
    let blocks = reading::markdown(
        "# Title\n\nA | B\n---|---\n1|2\n\n```rust\nfn demo() {}\n```\n\nÉ [site](https://example.org) [unsafe](file:///tmp/data)",
    );
    assert_eq!(blocks[0].heading, 1);
    assert!(blocks[1].header);
    assert_eq!(blocks[2].cells[1].text, "2");
    assert!(blocks[3].code);
    let inline = &blocks[4].cells[0];
    assert_eq!(inline.links.len(), 1);
    assert_eq!(&inline.text[inline.links[0].0.clone()], "site");
    let line = "let 名 = \"// URL\"; // 注";
    let tokens = reading::syntax(line, "RS");
    assert_eq!(tokens.len(), 3);
    assert_eq!(&line[tokens[2].0.clone()], "// 注");
}
#[test]
fn epub_uses_spine_not_filename_order() {
    let bytes=package(&[("META-INF/container.xml",br#"<container><rootfile full-path="Text/book.opf"/></container>"#),
        ("Text/book.opf",br#"<package><manifest><item id="x" href="z.xhtml"/><item id="y" href="a.xhtml"/></manifest><spine><itemref idref="x"/><itemref idref="y"/></spine></package>"#),
        ("Text/a.xhtml",b"<body><p>second</p></body>"),("Text/z.xhtml",b"<body><h1>First</h1><p>A <b>word</b></p></body>")]);
    let FilePreviewContent::Book { chapters, .. } = preview("read.epub", &bytes).content else {
        panic!()
    };
    assert_eq!(chapters[0].title, "First");
    assert_eq!(chapters[0].paragraphs[0], "A word");
    assert_eq!(chapters[1].paragraphs[0], "second");
}
#[test]
fn vector_preview_and_invalid_svg() {
    let valid=br#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20"><rect width="80" height="20" fill="red"/></svg>"#;
    assert!(matches!(
        preview("test.svg", valid).content,
        FilePreviewContent::Vector(_)
    ));
    assert!(!matches!(
        preview("test.svg", b"invalid").content,
        FilePreviewContent::Vector(_)
    ));
}
#[test]
fn sparse_sheet_preserves_addresses_merges_styles_and_freeze() {
    let bytes=package(&[("xl/styles.xml",br#"<styleSheet><fills><fill><patternFill><fgColor rgb="FF82DD50"/></patternFill></fill></fills><cellXfs><xf fillId="0"/></cellXfs></styleSheet>"#),
        ("xl/worksheets/sheet1.xml",br#"<worksheet><sheetViews><pane state="frozen" xSplit="1" ySplit="2"/></sheetViews><cols><col min="3" max="3" width="20"/></cols><sheetData><row r="3"><c r="C3"><v>7</v></c><c r="AA3"><v>8</v></c></row></sheetData><mergeCells><mergeCell ref="C3:E4"/></mergeCells></worksheet>"#)]);
    let FilePreviewContent::Spreadsheet { sheets, .. } = preview("cells.xlsx", &bytes).content
    else {
        panic!()
    };
    let s = &sheets[0];
    assert_eq!(s.value(2, 0), "");
    assert_eq!(s.value(2, 2), "7");
    assert_eq!(s.value(2, 26), "8");
    assert_eq!(sheet::column(26), "AA");
    assert_eq!(s.styles[&(2, 2)].fill, Some(0x82dd50));
    assert_eq!(s.frozen, (2, 1));
    assert_eq!(s.spans[&(2, 2)], (2, 3));
    assert_eq!(s.spans[&(3, 4)], (0, 0));
    assert_eq!(s.widths[2], 145.);
}
#[test]
fn slide_geometry_background_and_embedded_picture() {
    let bytes=package(&[("ppt/slides/slide1.xml",br#"<sld><bg><bgPr><solidFill><srgbClr val="012345"/></solidFill></bgPr></bg><sp><spPr><xfrm><off x="6096000" y="0"/><ext cx="3048000" cy="6858000"/></xfrm><prstGeom prst="ellipse"/><solidFill><srgbClr val="F01100"/></solidFill></spPr><p><r><t>Title</t></r></p></sp><pic><blip embed="pic1"/></pic></sld>"#),
        ("ppt/slides/_rels/slide1.xml.rels",br#"<Relationships><Relationship Id="pic1" Target="../media/test.png"/></Relationships>"#),("ppt/media/test.png",&pixel())]);
    let FilePreviewContent::Slides { slides, .. } = preview("slide.pptx", &bytes).content else {
        panic!()
    };
    let s = &slides[0];
    assert_eq!(s.background, 0x012345);
    assert_eq!(s.shapes[0].bounds, [0.5, 0., 0.25, 1.]);
    assert_eq!(s.shapes[0].fill, Some(0xf01100));
    assert_eq!(s.shapes[0].text, "Title");
    assert!(s.shapes[1].picture.is_some());
}
#[test]
fn docx_pictures_fields_fonts_and_spanning_cells() {
    let bytes=package(&[("word/document.xml",br#"<document><body><p><r><rPr><rFonts ascii="Georgia"/></rPr><t>Test</t></r><drawing><extent cx="952500" cy="476250"/><blip embed="img"/></drawing></p><tbl><tr><tc><tcPr><gridSpan val="2"/><shd fill="ABCDEF"/></tcPr><p><r><t>Row</t></r></p></tc></tr></tbl><sectPr><footerReference id="foot"/></sectPr></body></document>"#),
    ("word/_rels/document.xml.rels",br#"<Relationships><Relationship Id="img" Target="media/test.png"/><Relationship Id="foot" Target="footer1.xml"/></Relationships>"#),
    ("word/footer1.xml",br#"<ftr><p><r><t>Page </t><instrText> PAGE </instrText><t>1</t><fldChar fldCharType="end"/><t> of </t></r><fldSimple instr="NUMPAGES"><r><t>9</t></r></fldSimple></p></ftr>"#),("word/media/test.png",&pixel())]);
    let FilePreviewContent::RichDoc { blocks, .. } = preview("document.docx", &bytes).content
    else {
        panic!()
    };
    let [
        DocBlock::Paragraph(p),
        DocBlock::Image(img),
        DocBlock::Table { rows, .. },
        DocBlock::SectionEnd(section),
    ] = blocks.as_slice()
    else {
        panic!()
    };
    assert_eq!(p.family.as_deref(), Some("Georgia"));
    assert_eq!(img.width, 100.);
    assert_eq!(rows[0][0].span, 2);
    assert_eq!(rows[0][0].fill, Some(0xabcdef));
    assert_eq!(paper::page_label(&section.footer, 2, 3), "Page 2 of 3");
}
#[test]
fn odt_preserves_paper_and_does_not_duplicate_text() {
    let bytes=package(&[("content.xml",b"<body><p>One <span>word</span></p></body>"),("styles.xml",br#"<styles><page-layout-properties page-width="8in" page-height="10in" margin="1in" margin-left="36pt"/></styles>"#)]);
    let FilePreviewContent::RichDoc {
        blocks,
        raw_copy_text,
        ..
    } = preview("paper.odt", &bytes).content
    else {
        panic!()
    };
    assert_eq!(raw_copy_text, "One word");
    let DocBlock::SectionEnd(s) = blocks.last().unwrap() else {
        panic!()
    };
    assert_eq!(
        (s.paper.width, s.paper.height, s.paper.left, s.paper.top),
        (768., 960., 48., 96.)
    );
    assert_eq!(package::resolve("word/document.xml", "../../outside"), None);
    assert_eq!(
        package::resolve("word/document.xml", "https://example.org"),
        None
    );
}

#[test]
fn pdf_search_filters_pages_and_renders_thumbnail_and_page() {
    use std::fmt::Write;
    let stream = |word: &str| {
        let data = format!("BT /F1 12 Tf 20 100 Td ({word}) Tj ET\n");
        format!("<< /Length {} >>\nstream\n{data}endstream", data.len())
    };
    let page = |id| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << /Font << /F1 3 0 R >> >> /Contents {id} 0 R >>"
        )
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
        page(5),
        stream("First"),
        page(7),
        stream("Second Page"),
    ];
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut refs = "xref\n0 8\n0000000000 65535 f \n".to_owned();
    for (i, obj) in objects.iter().enumerate() {
        writeln!(&mut refs, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(&mut pdf, "{} 0 obj\n{obj}\nendobj", i + 1).unwrap();
    }
    let offset = pdf.len();
    writeln!(
        &mut pdf,
        "{refs}trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF"
    )
    .unwrap();
    let fp = preview("pages.pdf", pdf.as_bytes());
    assert!(fp.can_search());
    let FilePreviewContent::Pdf(mut doc) = fp.content else {
        panic!()
    };
    doc.index = Some(pdf::text_index(doc.bytes.clone()));
    assert_eq!(doc.visible_pages(""), [0, 1]);
    assert_eq!(doc.visible_pages("SECOND page"), [1]);
    assert!(doc.visible_pages("missing").is_empty());
    for thumbnail in [true, false] {
        pdf::render(
            doc.bytes.clone(),
            pdf::Tile {
                index: 1,
                thumbnail,
            },
        )
        .unwrap();
    }
}
