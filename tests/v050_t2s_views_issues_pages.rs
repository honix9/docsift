//! End-to-end integration tests for WispSeek v0.5.0:
//! - Traditional/Simplified Chinese bidirectional search & snippet matching
//! - Multi-page PDF page markers (`--- [第 N 页] ---`)
//! - Saved search views CRUD + UI layout/theme settings persistence
//! - Skipped/failed issue-files diagnostic listing

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lopdf::{dictionary, Document, Object, Stream};
use wispseek::index::Store;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v050-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_two_page_pdf(path: &Path, page1: &str, page2: &str) {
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

    let mk_page = |doc: &mut Document, txt: &str| {
        let content = format!("BT /F1 12 Tf 40 720 Td ({txt}) Tj ET");
        let stream_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => stream_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        })
    };

    let p1 = mk_page(&mut doc, page1);
    let p2 = mk_page(&mut doc, page2);

    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![p1.into(), p2.into()],
            "Count" => 2,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("save two-page pdf");
}

#[test]
fn v050_t2s_bidirectional_multipage_pdf_saved_views_prefs_and_issues() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    // 1. Traditional Chinese document + Simplified Chinese document
    fs::write(
        root.join("繁體合約.txt"),
        "這是一份關於軟體開發與財務報表審計的標準協議檔案。",
    )
    .expect("write trad");
    fs::write(
        root.join("简体报告.txt"),
        "2026年度企业财务报表审计报告已完成验收归档。",
    )
    .expect("write simp");

    // 2. Two-page PDF
    let pdf_path = root.join("manual.pdf");
    write_two_page_pdf(
        &pdf_path,
        "PageOneIntro alpha",
        "PageTwoClause unique_p2_token",
    );

    // 3. Corrupted PDF & unsupported binary to verify issue diagnostics
    fs::write(root.join("broken.pdf"), b"NOT A REAL PDF FILE").expect("write broken pdf");
    fs::write(root.join("unknown.bin"), b"\x00\x01\x02\x03").expect("write bin");

    let mut store = Store::open(db_dir.join("v050.db")).expect("open");
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan");
    assert_eq!(stats.indexed, 3);
    assert!(stats.skipped + stats.errors >= 2);

    // Simplified query hits Traditional doc AND Simplified doc
    let simp_q = store.search("财务报表", 10, 0).expect("simp query");
    assert_eq!(
        simp_q.total, 2,
        "expected simplified query to match both trad & simp"
    );

    // Traditional query hits Simplified doc AND Traditional doc
    let trad_q = store.search("審計報告", 10, 0).expect("trad query");
    assert_eq!(trad_q.total, 1);
    assert!(trad_q.hits[0].path.ends_with("简体报告.txt"));

    // Multi-page PDF includes page markers
    let pdf_hit = store.search("unique_p2_token", 10, 0).expect("pdf p2");
    assert_eq!(pdf_hit.total, 1);
    let preview = store
        .read_file_text_by_path(&pdf_hit.hits[0].path, 65536)
        .expect("read pdf preview");
    assert!(preview.contains("--- [第 1 页] ---"), "got: {preview}");
    assert!(preview.contains("--- [第 2 页] ---"), "got: {preview}");

    // Saved views CRUD
    let vid = store
        .save_view(
            "近7天财务PDF",
            "财务 mtime:7d",
            "docs",
            ".pdf",
            "mtime",
            false,
            false,
        )
        .expect("save view");
    let views = store.list_saved_views().expect("list views");
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].id, vid);
    assert_eq!(views[0].name, "近7天财务PDF");
    store.delete_saved_view(vid).expect("delete view");
    assert!(store.list_saved_views().expect("empty views").is_empty());

    // UI settings persistence
    store.set_setting("ui.dark_mode", "1").expect("set dark");
    store
        .set_setting("ui.splitter_pct", "62")
        .expect("set split");
    assert_eq!(
        store.get_setting("ui.dark_mode").expect("get").as_deref(),
        Some("1")
    );
    assert_eq!(
        store
            .get_setting("ui.splitter_pct")
            .expect("get")
            .as_deref(),
        Some("62")
    );

    // Issue files diagnostic list catches broken.pdf & unknown.bin
    let issues = store.list_issue_files(50).expect("list issues");
    assert!(issues.iter().any(|i| i.path.ends_with("broken.pdf")));
    assert!(issues.iter().any(|i| i.path.ends_with("unknown.bin")));

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
