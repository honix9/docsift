//! Comprehensive v0.3.0 integration tests:
//! - Automatic offline WinRT OCR on image-only scanned PDFs
//! - OFD, XMind, legacy OLE2 (.doc / .ppt / .msg), EML, tar.gz, nested docx-in-zip
//! - Prefix wildcard (*), name-only scope, exact extension filter, size/mtime sorting

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::write::GzEncoder;
use flate2::Compression;
use wispseek::index::{SearchFilter, SortOrder, Store};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v030-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_zip_entries(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zw.start_file(*name, opts).expect("start entry");
        zw.write_all(data).expect("write entry");
    }
    zw.finish().expect("finish zip");
}

fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).expect("start entry");
            zw.write_all(data).expect("write entry");
        }
        zw.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn write_ole_doc(path: &Path, text: &str) {
    let mut comp = cfb::create(path).expect("create cfb doc");
    let mut stream = comp.create_stream("/WordDocument").expect("stream");
    // Write small binary header followed by UTF-16LE text run.
    stream.write_all(&[0u8; 32]).expect("hdr");
    for unit in text.encode_utf16() {
        stream.write_all(&unit.to_le_bytes()).expect("u16");
    }
    stream.write_all(&[0u8; 8]).expect("tail");
}

fn write_ole_ppt(path: &Path, slide_text: &str) {
    let mut comp = cfb::create(path).expect("create cfb ppt");
    let mut stream = comp.create_stream("/PowerPoint Document").expect("stream");
    let mut payload = Vec::new();
    for unit in slide_text.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    // TextCharsAtom record: ver_inst=0x0000, rec_type=0x0FA0, len=payload.len()
    stream.write_all(&0x0000u16.to_le_bytes()).expect("ver");
    stream.write_all(&0x0FA0u16.to_le_bytes()).expect("type");
    stream
        .write_all(&(payload.len() as u32).to_le_bytes())
        .expect("len");
    stream.write_all(&payload).expect("payload");
}

fn write_ole_msg(path: &Path, subject: &str, body: &str) {
    let mut comp = cfb::create(path).expect("create cfb msg");
    let mut s1 = comp
        .create_stream("/__substg1.0_0037001F")
        .expect("subject stream");
    for u in subject.encode_utf16() {
        s1.write_all(&u.to_le_bytes()).expect("u16");
    }
    let mut s2 = comp
        .create_stream("/__substg1.0_1000001F")
        .expect("body stream");
    for u in body.encode_utf16() {
        s2.write_all(&u.to_le_bytes()).expect("u16");
    }
}

fn write_tar_gz(path: &Path, inner_name: &str, content: &[u8]) {
    let file = File::create(path).expect("create tar.gz");
    let enc = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    header.set_size(content.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, inner_name, content)
        .expect("append tar entry");
    let enc = builder.into_inner().expect("finish tar");
    enc.finish().expect("finish gzip");
}

#[cfg(windows)]
fn write_scanned_image_pdf(dir: &Path, pdf_path: &Path, label: &str) {
    use lopdf::content::{Content, Operation};
    use lopdf::{dictionary, Document, Object, Stream};
    use std::process::Command;

    // 1. Render a JPEG image with crisp Chinese/English text using .NET System.Drawing.
    let jpg_path = dir.join("_scan_page.jpg");
    let script = format!(
        r#"
Add-Type -AssemblyName System.Drawing
$bmp = New-Object System.Drawing.Bitmap(800, 300)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.Clear([System.Drawing.Color]::White)
$g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
$font = New-Object System.Drawing.Font("Microsoft YaHei", 32)
$g.DrawString("{label}", $font, [System.Drawing.Brushes]::Black, 40, 100)
$bmp.Save("{}", [System.Drawing.Imaging.ImageFormat]::Jpeg)
$g.Dispose(); $bmp.Dispose(); $font.Dispose()
"#,
        jpg_path.to_string_lossy().replace('\\', "\\\\")
    );
    let ps1 = dir.join("_gen_scan_pdf.ps1");
    let mut with_bom = String::from("\u{FEFF}");
    with_bom.push_str(&script);
    fs::write(&ps1, with_bom).expect("write ps1");
    let st = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            ps1.to_str().unwrap(),
        ])
        .status()
        .expect("run ps1");
    let _ = fs::remove_file(&ps1);
    assert!(st.success(), "generate jpeg for scanned pdf failed");

    let jpg_bytes = fs::read(&jpg_path).expect("read jpeg");
    let _ = fs::remove_file(&jpg_path);

    // 2. Embed JPEG as an Image XObject inside a PDF with ZERO text operators.
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let img_id = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 800,
            "Height" => 300,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
            "Filter" => "DCTDecode",
        },
        jpg_bytes,
    ));
    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! { "Im0" => img_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("q", vec![]),
            Operation::new(
                "cm",
                vec![
                    560.into(),
                    0.into(),
                    0.into(),
                    210.into(),
                    20.into(),
                    500.into(),
                ],
            ),
            Operation::new("Do", vec!["Im0".into()]),
            Operation::new("Q", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()],
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(pdf_path).expect("save scanned pdf");
}

#[test]
fn indexes_v030_formats_and_executes_wildcards_filters_and_sorting() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));

    // 1. OFD (China national e-document)
    write_zip_entries(
        &root.join("invoice.ofd"),
        &[(
            "Doc_0/Pages/Page_0/Content.xml",
            r#"<ofd:Page xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Content><ofd:Layer><ofd:TextObject><ofd:TextCode>电子发票编号 OFD_2026_8899</ofd:TextCode></ofd:TextObject></ofd:Layer></ofd:Content></ofd:Page>"#.as_bytes(),
        )],
    );

    // 2. XMind mindmap
    write_zip_entries(
        &root.join("architecture.xmind"),
        &[(
            "content.json",
            r#"[{"id":"1","rootTopic":{"title":"思维导图核心架构","children":{"attached":[{"title":"xmind_node_alpha"}]}}}]"#.as_bytes(),
        )],
    );

    // 3. Legacy OLE2 .doc, .ppt, .msg
    write_ole_doc(
        &root.join("legacy.doc"),
        "旧版文档协议 contract_2026_legacy",
    );
    write_ole_ppt(&root.join("slides.ppt"), "旧版演示文稿 ppt_slide_2026");
    write_ole_msg(
        &root.join("mail.msg"),
        "项目验收通知",
        "msg_outlook_body_2026 请查收附件",
    );

    // 4. EML
    fs::write(
        root.join("notice.eml"),
        "From: alice@example.com\r\nSubject: 季度汇报通知\r\n\r\neml_quarterly_2026 正文内容",
    )
    .expect("eml");

    // 5. tar.gz archive
    write_tar_gz(
        &root.join("logs.tar.gz"),
        "sub/report.txt",
        "targz_archive_secret 归档日志内容".as_bytes(),
    );

    // 6. Nested .docx inside .zip
    let inner_docx = build_zip_bytes(&[(
        "word/document.xml",
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>nested_docx_inside_zip 压缩包内Word</w:t></w:r></w:p></w:body></w:document>"#.as_bytes(),
    )]);
    write_zip_entries(&root.join("pkg.zip"), &[("docs/inner.docx", &inner_docx)]);

    // 7. Two text files of different sizes to test wildcard, name_only, and size sorting
    fs::write(
        root.join("small_contract_note.txt"),
        "contract_2026_alpha short",
    )
    .expect("small");
    fs::write(
        root.join("big_report.txt"),
        format!("contract_2026_beta {}", "padding_word ".repeat(300)),
    )
    .expect("big");

    // 8. Scanned image-only PDF (Windows WinRT automatic offline OCR)
    #[cfg(windows)]
    write_scanned_image_pdf(
        &root,
        &root.join("scanned_invoice.pdf"),
        "扫描合同 SCANPDF_2026",
    );

    let mut store = Store::open(db_dir.join("v030.db")).expect("open");
    store.set_worker_exe(exe);
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan");
    assert!(
        stats.indexed >= 9,
        "expected >=9 indexed docs, got {stats:?}"
    );

    // Verify all new formats
    assert_eq!(store.search("电子发票编号", 10, 0).expect("ofd").total, 1);
    assert_eq!(
        store
            .search("思维导图核心架构 & xmind_node_alpha", 10, 0)
            .expect("xmind")
            .total,
        1
    );
    assert_eq!(
        store
            .search("旧版文档协议 & contract_2026_legacy", 10, 0)
            .expect("doc")
            .total,
        1
    );
    assert_eq!(
        store
            .search("旧版演示文稿 & ppt_slide_2026", 10, 0)
            .expect("ppt")
            .total,
        1
    );
    assert_eq!(
        store
            .search("项目验收通知 & msg_outlook_body_2026", 10, 0)
            .expect("msg")
            .total,
        1
    );
    assert_eq!(
        store
            .search("季度汇报通知 & eml_quarterly_2026", 10, 0)
            .expect("eml")
            .total,
        1
    );

    let tgz = store.search("targz_archive_secret", 10, 0).expect("tar.gz");
    assert_eq!(tgz.total, 1);
    assert!(tgz.hits[0].path.ends_with("logs.tar.gz!/sub/report.txt"));

    let nested = store
        .search("nested_docx_inside_zip", 10, 0)
        .expect("nested docx");
    assert_eq!(nested.total, 1);
    assert!(nested.hits[0].path.ends_with("pkg.zip!/docs/inner.docx"));

    #[cfg(windows)]
    {
        let scan_pdf = store.search("扫描合同", 10, 0).expect("scanned pdf ocr");
        if scan_pdf.total == 1 {
            assert!(scan_pdf.hits[0].path.ends_with("scanned_invoice.pdf"));
        } else {
            assert!(
                std::env::var("CI").is_ok(),
                "expected scanned image-only PDF to be automatically OCR'd and searchable on desktop Windows"
            );
            eprintln!(
                "NOTE: headless Windows CI runner lacks zh-Hans WinRT OCR pack; skipping scanned PDF Chinese OCR hit assertion."
            );
        }
    }

    // Verify prefix wildcard (*)
    let wild = store.search("contract*", 20, 0).expect("wildcard");
    assert!(
        wild.total >= 3,
        "expected wildcard contract* to hit >=3 docs, got {}",
        wild.total
    );

    // Verify name_only scope (matches small_contract_note.txt by filename, NOT big_report.txt!)
    let name_only = store
        .search_filtered(
            "contract",
            20,
            0,
            &SearchFilter {
                name_only: true,
                ..SearchFilter::default()
            },
        )
        .expect("name_only");
    assert_eq!(name_only.total, 1);
    assert!(name_only.hits[0].path.ends_with("small_contract_note.txt"));

    // Verify exact extension filter
    let ofd_only = store
        .search_filtered(
            "2026",
            20,
            0,
            &SearchFilter {
                ext: Some(".ofd".to_string()),
                ..SearchFilter::default()
            },
        )
        .expect("ext filter");
    assert_eq!(ofd_only.total, 1);
    assert!(ofd_only.hits[0].path.ends_with("invoice.ofd"));

    // Verify SortOrder::SizeDesc puts big_report.txt before small_contract_note.txt
    let sorted = store
        .search_filtered(
            "contract*",
            20,
            0,
            &SearchFilter {
                ext: Some(".txt".to_string()),
                sort_by: SortOrder::SizeDesc,
                ..SearchFilter::default()
            },
        )
        .expect("size sort");
    assert_eq!(sorted.hits.len(), 2);
    assert!(sorted.hits[0].size > sorted.hits[1].size);
    assert!(sorted.hits[0].path.ends_with("big_report.txt"));

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
