//! Floor-hardening regression & performance tests:
//! 1. Persistent isolated worker (`--extract-worker-batch`) reuses a single OS process across
//!    many Office/PDF files (eliminating per-file CreateProcessW overhead) while surviving
//!    corrupt/missing files without crashing or leaking zombies.
//! 2. Parallel directory scanner respects nested `.wispseekignore` rules with zero redundant
//!    pre-stat syscalls.
//! 3. Three-lane priority indexing commits filename-only entries in fast batches, extracts
//!    full-text docs through the persistent worker pool, tolerates corrupt Office/PDF files,
//!    and maintains SQLite integrity (`PRAGMA quick_check == ok`).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wispseek::index::{SearchFilter, Store};
use wispseek::scanner::{scan_roots, ScanConfig};
use wispseek::subproc::{PersistentWorker, DEFAULT_SUBPROC_TIMEOUT};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-floor-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_minimal_docx(path: &Path, body_text: &str) {
    let f = File::create(path).expect("create docx");
    let mut z = ZipWriter::new(f);
    let opts = SimpleFileOptions::default();
    z.start_file("[Content_Types].xml", opts).expect("ct");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
    )
    .expect("ct write");
    z.start_file("word/document.xml", opts).expect("doc");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body><w:p><w:r><w:t>{body_text}</w:t></w:r></w:p></w:body>
</w:document>"#
    );
    z.write_all(xml.as_bytes()).expect("doc write");
    z.finish().expect("finish docx");
}

#[test]
fn persistent_worker_reuses_single_process_and_survives_corrupt_files() {
    let root = temp_dir("persistent-worker");
    let worker_exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));

    let mut docs = Vec::new();
    for i in 0..30 {
        let p = root.join(format!("report_{i:02}.docx"));
        write_minimal_docx(&p, &format!("丹东港口集团年度预算执行报告第{i}份"));
        docs.push(p);
    }
    let corrupt_docx = root.join("corrupt.docx");
    fs::write(&corrupt_docx, b"not a valid zip archive at all").expect("write corrupt");
    let corrupt_pdf = root.join("corrupt.pdf");
    fs::write(&corrupt_pdf, b"%PDF-1.7\nGARBAGE_TRUNCATED_STREAM").expect("write corrupt pdf");
    let missing_file = root.join("does_not_exist.docx");

    let t0 = Instant::now();
    let mut pw = PersistentWorker::new(worker_exe);

    let first_resp = pw
        .extract(&docs[0], 512 * 1024, DEFAULT_SUBPROC_TIMEOUT)
        .expect("extract first docx");
    assert!(first_resp.ok);
    assert!(first_resp
        .text
        .contains("丹东港口集团年度预算执行报告第0份"));
    let pid_first = pw.current_pid().expect("worker pid should be active");

    // Feed corrupt & missing files into the same persistent worker: must return structured
    // error responses without killing or destabilizing the worker process.
    let bad1 = pw
        .extract(&corrupt_docx, 512 * 1024, Duration::from_secs(10))
        .expect("corrupt docx returns structured Err payload");
    assert!(!bad1.ok, "corrupt docx should report ok=false");

    let bad2 = pw
        .extract(&corrupt_pdf, 512 * 1024, Duration::from_secs(10))
        .expect("corrupt pdf returns structured response");
    assert!(!bad2.ok, "corrupt pdf should report ok=false");

    let bad3 = pw
        .extract(&missing_file, 512 * 1024, Duration::from_secs(10))
        .expect("missing file returns structured io error");
    assert!(!bad3.ok);

    // Remaining 29 valid docx files must all succeed on the exact same reused worker PID.
    for (idx, p) in docs.iter().enumerate().skip(1) {
        let resp = pw
            .extract(p, 512 * 1024, DEFAULT_SUBPROC_TIMEOUT)
            .expect("extract subsequent docx");
        assert!(resp.ok, "docx {idx} failed: {:?}", resp.error);
        assert!(resp.text.contains(&format!("第{idx}份")));
    }

    let pid_last = pw.current_pid().expect("worker pid still active");
    assert_eq!(
        pid_first, pid_last,
        "persistent worker should reuse the exact same OS process across 30+ files"
    );

    let elapsed_ms = t0.elapsed().as_millis();
    assert!(
        elapsed_ms < 10_000,
        "30 docx extractions via persistent worker should finish rapidly, took {elapsed_ms}ms"
    );

    drop(pw);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parallel_scanner_respects_nested_wispseekignore_rules() {
    let root = temp_dir("parallel-ignore");
    for b in 0..8 {
        let sub = root.join(format!("branch_{b:02}"));
        let secret_dir = sub.join("secret_tmp");
        fs::create_dir_all(&secret_dir).expect("mkdir");
        fs::write(sub.join(".wispseekignore"), "secret_tmp/\n*.bak\n").expect("write ignore");
        fs::write(sub.join("keep.txt"), "visible content").expect("keep");
        fs::write(sub.join("skip.bak"), "ignored suffix").expect("skip bak");
        fs::write(secret_dir.join("hidden.txt"), "ignored dir").expect("hidden");
    }

    let out = scan_roots(std::slice::from_ref(&root), &ScanConfig::default());
    assert_eq!(
        out.files.len(),
        8,
        "expected exactly 8 kept files across 8 parallel branches, got {}",
        out.files.len()
    );
    for f in &out.files {
        assert!(
            f.path.file_name().and_then(|n| n.to_str()) == Some("keep.txt"),
            "unexpected file leaked past .wispseekignore: {}",
            f.path.display()
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn three_lane_indexing_commits_filenames_docs_and_corrupt_files_cleanly() {
    let root = temp_dir("three-lane");
    let db_path = root.join("index.db");
    let corpus = root.join("corpus");
    fs::create_dir_all(&corpus).expect("mkdir corpus");

    // 1) 300 non-document binary files (Lane 0: filename-only fallback)
    let bin_dir = corpus.join("assets");
    fs::create_dir_all(&bin_dir).expect("mkdir assets");
    for i in 0..300 {
        fs::write(
            bin_dir.join(format!("港务设备图纸_{i:03}.bin")),
            b"\x00\x01\x02\x03BINARY",
        )
        .expect("write bin");
    }

    // 2) 20 real DOCX + 15 TXT + 4 corrupt docs (Lane 1: persistent worker pool + text)
    let doc_dir = corpus.join("docs");
    fs::create_dir_all(&doc_dir).expect("mkdir docs");
    for i in 0..20 {
        write_minimal_docx(
            &doc_dir.join(format!("会议纪要_{i:02}.docx")),
            &format!("关于开展安全生产专项整治行动的通知编号{i:02}"),
        );
    }
    for i in 0..15 {
        fs::write(
            doc_dir.join(format!("工作笔记_{i:02}.txt")),
            format!("季度财务审计核查清单第{i:02}项"),
        )
        .expect("write txt");
    }
    fs::write(doc_dir.join("bad1.docx"), b"corrupt docx").expect("bad1");
    fs::write(doc_dir.join("bad2.pdf"), b"%PDF-1.4\nBROKEN").expect("bad2");
    fs::write(doc_dir.join("bad3.xlsx"), b"not excel").expect("bad3");
    fs::write(doc_dir.join("bad4.zip"), b"not zip").expect("bad4");

    let mut store = Store::open(&db_path).expect("open store");
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store
        .set_setting("index.all_filenames", "1")
        .expect("enable all fn");
    store.add_root(&corpus).expect("add root");

    let stats = store
        .scan_with_control(false, None, None)
        .expect("three-lane scan");
    assert_eq!(stats.seen, 339);
    assert!(
        stats.indexed >= 35,
        "expected >= 35 full-text docs indexed, got {}",
        stats.indexed
    );

    // Filename fallback search must find the 300 binary assets immediately.
    let bin_hits = store
        .search_filtered("港务设备图纸", 50, 0, &SearchFilter::default())
        .expect("search filename fallback");
    assert_eq!(bin_hits.total, 300);

    // Full-text DOCX search must find all 20 docs extracted by persistent worker pool.
    let docx_hits = store
        .search_filtered("安全生产专项整治", 50, 0, &SearchFilter::default())
        .expect("search docx body");
    assert_eq!(docx_hits.total, 20);

    // Full-text TXT search must find all 15 text notes.
    let txt_hits = store
        .search_filtered("季度财务审计核查", 50, 0, &SearchFilter::default())
        .expect("search txt body");
    assert_eq!(txt_hits.total, 15);

    // Database must pass SQLite integrity check cleanly.
    assert_eq!(
        store.quick_integrity_check().expect("integrity check"),
        "ok"
    );

    drop(store);
    let _ = fs::remove_dir_all(&root);
}
