//! Integration tests for M4 isolated subprocess extraction (Office, PDF, Zip, corruption, zip-bomb).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wispseek::errkind::ErrorKind;
use wispseek::extractor::DEFAULT_MAX_BYTES;
use wispseek::index::Store;
use wispseek::subproc::run_subprocess_extract;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-m4-{label}-{}-{nanos}",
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
        zw.start_file(*name, opts).expect("start zip entry");
        zw.write_all(data).expect("write zip entry");
    }
    zw.finish().expect("finish zip");
}

fn write_minimal_pdf(path: &Path, text: Option<&str>) {
    use lopdf::content::{Content, Operation};
    use lopdf::{dictionary, Document, Object, Stream};

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });

    let ops = match text {
        Some(t) => vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 12.into()]),
            Operation::new("Td", vec![50.into(), 700.into()]),
            Operation::new("Tj", vec![Object::string_literal(t)]),
            Operation::new("ET", vec![]),
        ],
        None => vec![],
    };
    let content = Content { operations: ops };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("save pdf");
}

#[test]
fn subprocess_extracts_office_pdf_and_archive_safely() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));
    let root = make_temp_dir("formats");
    let db_dir = make_temp_dir("db");

    // 1. DOCX
    let docx = root.join("contract.docx");
    write_zip_entries(
        &docx,
        &[(
            "word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>docx_contract 合同编号2026</w:t></w:r></w:p></w:body></w:document>"#.as_bytes(),
        )],
    );

    // 2. XLSX
    let xlsx = root.join("budget.xlsx");
    write_zip_entries(
        &xlsx,
        &[(
            "xl/sharedStrings.xml",
            r#"<sst><si><t>xlsx_budget_2026 财务预算表</t></si></sst>"#.as_bytes(),
        )],
    );

    // 3. PPTX
    let pptx = root.join("deck.pptx");
    write_zip_entries(
        &pptx,
        &[(
            "ppt/slides/slide1.xml",
            r#"<p:sld xmlns:p="a" xmlns:a="b"><a:t>pptx_roadmap 架构路线图</a:t></p:sld>"#
                .as_bytes(),
        )],
    );

    // 4. Corrupted DOCX (must not crash parent, must record parse error)
    let bad_docx = root.join("corrupt.docx");
    fs::write(&bad_docx, b"not a valid zip file at all").expect("write bad docx");

    // 5. Text PDF & Blank/Scanned PDF
    let text_pdf = root.join("manual.pdf");
    write_minimal_pdf(&text_pdf, Some("pdf_search_engine_2026"));

    let scan_pdf = root.join("scanned.pdf");
    write_minimal_pdf(&scan_pdf, None);

    // 6. Regular ZIP archive with inner text file
    let bundle_zip = root.join("bundle.zip");
    write_zip_entries(
        &bundle_zip,
        &[(
            "notes/inner.txt",
            "zip_inner_secret 压缩包内文本".as_bytes(),
        )],
    );

    // 7. Zip bomb (highly compressible 2 MiB of zeroes -> ratio > 100)
    let bomb_zip = root.join("bomb.zip");
    let zeroes = vec![b'A'; 2 * 1024 * 1024];
    write_zip_entries(&bomb_zip, &[("boom.txt", &zeroes)]);

    // 8. OpenDocument (.odt), EPUB (.epub), and RTF (.rtf)
    let odt = root.join("plan.odt");
    write_zip_entries(
        &odt,
        &[(
            "content.xml",
            r#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text><text:p>odf_document 开放文档测试</text:p></office:text></office:body></office:document-content>"#.as_bytes(),
        )],
    );
    let epub = root.join("book.epub");
    write_zip_entries(
        &epub,
        &[(
            "OEBPS/ch1.xhtml",
            r#"<html><head><style>body{color:red}</style></head><body><h1>epub_chapter 电子书章节检索</h1></body></html>"#.as_bytes(),
        )],
    );
    let rtf = root.join("memo.rtf");
    // \u26085? \u24535? = 日志
    fs::write(
        &rtf,
        br#"{\rtf1\ansi{\fonttbl\f0 Arial;}rtf_memo_2026 \u26085?\u24535?\par second_line}"#,
    )
    .expect("write rtf");

    // Direct worker verification for scanned PDF -> ok=false, kind=no_text
    let scan_resp =
        run_subprocess_extract(&exe, &scan_pdf, DEFAULT_MAX_BYTES, Duration::from_secs(10))
            .expect("worker ran cleanly");
    assert!(!scan_resp.ok);
    assert_eq!(scan_resp.error.unwrap().kind, "no_text");

    // Direct worker verification for zip bomb -> ok=false, kind=unsupported
    let bomb_resp =
        run_subprocess_extract(&exe, &bomb_zip, DEFAULT_MAX_BYTES, Duration::from_secs(10))
            .expect("worker ran cleanly on bomb");
    assert!(!bomb_resp.ok);
    assert_eq!(bomb_resp.error.unwrap().kind, "unsupported");

    // Full end-to-end indexing via Store using the isolated subprocess worker
    let mut store = Store::open(db_dir.join("m4.db")).expect("open db");
    store.set_worker_exe(exe);
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan m4 corpus");
    assert!(stats.indexed >= 5);
    assert!(stats.errors >= 1); // corrupt.docx
    assert!(stats.skipped >= 2); // scanned.pdf + bomb.zip

    assert_eq!(store.search("合同编号2026", 10, 0).expect("docx").total, 1);
    assert_eq!(store.search("财务预算表", 10, 0).expect("xlsx").total, 1);
    assert_eq!(store.search("架构路线图", 10, 0).expect("pptx").total, 1);
    assert_eq!(store.search("开放文档测试", 10, 0).expect("odt").total, 1);
    assert_eq!(
        store.search("电子书章节检索", 10, 0).expect("epub").total,
        1
    );
    assert_eq!(
        store
            .search("rtf_memo_2026 & 日志", 10, 0)
            .expect("rtf")
            .total,
        1
    );
    assert_eq!(
        store
            .search("pdf_search_engine_2026", 10, 0)
            .expect("pdf")
            .total,
        1
    );

    let zip_hit = store.search("zip_inner_secret", 10, 0).expect("zip");
    assert_eq!(zip_hit.total, 1);
    assert!(
        zip_hit.hits[0]
            .path
            .ends_with("bundle.zip!/notes/inner.txt"),
        "expected archive virtual path, got {}",
        zip_hit.hits[0].path
    );
    assert!(zip_hit.hits[0].snippet.contains("zip_inner_secret"));

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn subprocess_isolates_timeout_and_worker_crash() {
    let root = make_temp_dir("isolation");
    let sample = root.join("a.docx");
    fs::write(&sample, b"dummy").expect("write");

    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));
    let timeout_err =
        run_subprocess_extract(&exe, &sample, DEFAULT_MAX_BYTES, Duration::from_nanos(1))
            .expect_err("1ns timeout must trigger timeout or clean error");
    assert!(
        matches!(timeout_err.kind, ErrorKind::Timeout | ErrorKind::Internal),
        "expected Timeout/Internal error, got {:?}",
        timeout_err.kind
    );

    let bad_worker = root.join("nonexistent-worker.exe");
    let crash_err = run_subprocess_extract(
        &bad_worker,
        &sample,
        DEFAULT_MAX_BYTES,
        Duration::from_secs(2),
    )
    .expect_err("missing worker must return classified internal error");
    assert_eq!(crash_err.kind, ErrorKind::Internal);

    let _ = fs::remove_dir_all(&root);
}
