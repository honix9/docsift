//! WispSeek v1.0.0 GA milestone verification:
//! 1) Adversarial & malformed document fuzzing across extractors (zero panics, zero index corruption).
//! 2) Adversarial query & ReDoS regex fuzzing (linear time, zero panics, clean QueryError).
//! 3) Legacy SQLite schema migration (pre-v0.5 DB -> v1.0.0 zero-data-loss upgrade + integrity check).
//! 4) CLI `--version` and `doctor` diagnostics verification.

use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use wispseek::cli::run as run_cli;
use wispseek::index::{SearchFilter, Store};
use wispseek::query::{compile_query, extract_inline_modifiers};

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn adversarial_malformed_documents_never_panic_or_corrupt_index() {
    let root = unique_temp_dir("wispseek-v100-fuzz-docs");
    let corpus = root.join("corpus");
    fs::create_dir_all(&corpus).unwrap();

    // 18 intentionally corrupted, empty, truncated, or adversarial files across all format families.
    let malformed: &[(&str, &[u8])] = &[
        ("empty.txt", b""),
        ("nul_binary.txt", b"hello\x00world\x00\xff\xfe"),
        ("broken_utf16.txt", b"\xFF\xFE\x00"),
        ("empty.docx", b""),
        ("truncated_zip.docx", b"PK\x03\x04\x14\x00\x00\x00broken"),
        ("bad_ole.doc", b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1truncated"),
        ("bad_xls.xls", b"\xD0\xCF\x11\xE0badxls"),
        ("empty.pdf", b""),
        (
            "corrupt.pdf",
            b"%PDF-1.7\n1 0 obj << /Length 99999999 >> stream\n\x00\xffendobj",
        ),
        ("corrupt.ofd", b"PK\x03\x04not_an_ofd"),
        ("corrupt.zip", b"PK\x03\x04\xFF\xFF\xFF\xFF"),
        ("corrupt.7z", b"7z\xBC\xAF\x27\x1Ctruncated"),
        ("corrupt.tar.gz", b"\x1F\x8B\x08\x00badgzip"),
        ("corrupt.mobi", b"BOOKMOBI\x00\x00\xFF\xFFshort"),
        ("corrupt.chm", b"ITSF\x03\x00\x00\x00short"),
        ("corrupt.ipynb", b"{\"cells\": [{\"source\": broken_json"),
        (
            "corrupt.sqlite",
            b"SQLite format 3\x00corrupted_header_bytes",
        ),
        (
            "corrupt.png",
            b"\x89PNG\r\n\x1A\n\x00\x00\x00\rIHDR\xFF\xFF",
        ),
    ];
    for (name, bytes) in malformed {
        fs::write(corpus.join(name), bytes).unwrap();
    }

    // Add 2 healthy files to ensure malformed neighbors never poison normal indexing.
    fs::write(
        corpus.join("healthy_ga.txt"),
        "WispSeek v1.0.0 GA milestone reliability verification healthy_marker_2026",
    )
    .unwrap();
    fs::write(
        corpus.join("中文正常文档.md"),
        "# 里程碑验收\n这是完全正常的中文文档内容，必须能稳定检索命中。",
    )
    .unwrap();

    let db = root.join("index.db");
    let mut store = Store::open(&db).unwrap();
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store.add_root(&corpus).unwrap();

    let stats = store.scan().unwrap();
    assert!(
        stats.indexed >= 2,
        "Expected healthy documents indexed despite 18 malformed neighbors: {stats:?}"
    );

    let r1 = store.search("healthy_marker_2026", 10, 0).unwrap();
    assert_eq!(r1.total, 1);
    let r2 = store.search("里程碑验收", 10, 0).unwrap();
    assert_eq!(r2.total, 1);

    // Corrupted files should be cleanly classified into issue tracking without DB corruption.
    let issues = store.list_issue_files(100).unwrap();
    assert!(
        !issues.is_empty(),
        "Expected malformed files to be safely logged in issue list"
    );
    assert_eq!(store.quick_integrity_check().unwrap(), "ok");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adversarial_query_and_regex_fuzz_is_linear_and_panic_free() {
    let root = unique_temp_dir("wispseek-v100-fuzz-query");
    let corpus = root.join("docs");
    fs::create_dir_all(&corpus).unwrap();
    fs::write(
        corpus.join("sample.txt"),
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab WispSeek GA regex test 2026",
    )
    .unwrap();

    let db = root.join("index.db");
    let mut store = Store::open(&db).unwrap();
    store.add_root(&corpus).unwrap();
    store.scan().unwrap();

    let nasty_queries: &[&str] = &[
        "",
        "   ",
        "\"",
        "\"\"\"",
        "\"unterminated phrase",
        "(",
        ")",
        "((((((((((((((((((a))))))))))))))))))",
        "(((((",
        ")))))",
        "&",
        "|",
        "!",
        "&& || !!",
        "a & | b",
        "! ! ! !",
        "*",
        "***",
        "a***b",
        "ext:",
        "ext:,,,",
        "path:",
        "path:\"unclosed",
        "name:",
        "size:abc",
        "size:>999999999999999999999999gb",
        "mtime:-5d",
        "mtime:invalid",
        "foo\0bar",
        "/[unclosed/",
        "/(a+)+$/",
        "/(a|aa)+b/",
        "a{1000000}",
        "🔍🚀🎉中文\u{200B}零宽字符",
        "ext:pdf path:a/b/c size:>1kb mtime:7d",
        "NEAR/5 foo bar",
        "NOT OR AND",
        "'; DROP TABLE files; --",
        "\"' OR 1=1 --\"",
        "a:b:c:d:e:f",
    ];

    let started = Instant::now();
    for q in nasty_queries {
        let _ = extract_inline_modifiers(q);
        let _ = compile_query(q);
        let _ = store.search(q, 10, 0);
        let re_filter = SearchFilter {
            regex_mode: true,
            ..SearchFilter::default()
        };
        let _ = store.search_filtered(q, 10, 0, &re_filter);
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed.as_secs() < 5,
        "Adversarial query + ReDoS regex suite took too long ({elapsed:?})"
    );

    // Ensure SQL injection & fuzz queries left the database completely intact.
    let ok_res = store.search("WispSeek & 2026", 10, 0).unwrap();
    assert_eq!(ok_res.total, 1);
    assert_eq!(store.quick_integrity_check().unwrap(), "ok");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn legacy_pre_v05_schema_upgrades_cleanly_to_v100_without_data_loss() {
    let root = unique_temp_dir("wispseek-v100-upgrade");
    let docs_dir = root.join("docs");
    fs::create_dir_all(&docs_dir).unwrap();
    let doc_path = docs_dir.join("legacy_contract.txt");
    fs::write(&doc_path, "legacy contract alpha_beta_2025").unwrap();

    let db = root.join("legacy.db");
    // Construct a minimal legacy v0.2/v0.3 SQLite schema (before saved_views, error_kind, media_meta, etc.).
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta(key, value) VALUES('tokenizer_version', '1');
             CREATE TABLE roots (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 path TEXT NOT NULL UNIQUE,
                 added_at REAL NOT NULL
             );
             CREATE TABLE files (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 path TEXT NOT NULL UNIQUE,
                 size INTEGER NOT NULL,
                 mtime REAL NOT NULL,
                 inode INTEGER NOT NULL DEFAULT 0,
                 status INTEGER NOT NULL DEFAULT 0,
                 error_msg TEXT
             );
             CREATE VIRTUAL TABLE docs USING fts5(path UNINDEXED, name_tokens, tokens, tokenize='unicode61');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO roots(path, added_at) VALUES(?1, 1700000000.0)",
            [docs_dir.to_string_lossy().as_ref()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files(id, path, size, mtime, inode, status) VALUES(1, ?1, 31, 1700000000.0, 0, 0)",
            [doc_path.to_string_lossy().as_ref()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO docs(rowid, path, name_tokens, tokens) VALUES(1, ?1, 'legacy contract txt', 'legacy contract alpha_beta_2025')",
            [doc_path.to_string_lossy().as_ref()],
        )
        .unwrap();
    }

    // Open with WispSeek v1.0.0 -> automatic schema migration should succeed without losing data.
    let mut store = Store::open(&db).unwrap();
    assert_eq!(store.quick_integrity_check().unwrap(), "ok");

    // Re-scan updates upgraded index and retains full searchability.
    let _ = store.scan().unwrap();
    let hits = store.search("alpha_beta_2025", 10, 0).unwrap();
    assert_eq!(hits.total, 1);

    // New v0.5–v1.0 features (saved views, settings, optimize) work on the migrated DB.
    store
        .save_view(
            "Legacy View",
            "alpha_beta_2025",
            "",
            "",
            "relevance",
            false,
            false,
        )
        .unwrap();
    assert_eq!(store.list_saved_views().unwrap().len(), 1);
    store.set_setting("ui.lang", "en").unwrap();
    assert_eq!(store.get_setting("ui.lang").unwrap().as_deref(), Some("en"));
    let opt = store.optimize().unwrap();
    assert!(opt.after_bytes > 0);
    assert_eq!(store.quick_integrity_check().unwrap(), "ok");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_version_and_doctor_report_v100_health_and_missing_roots() {
    let root = unique_temp_dir("wispseek-v100-doctor");
    let active_dir = root.join("active");
    let vanished_dir = root.join("vanished");
    fs::create_dir_all(&active_dir).unwrap();
    fs::create_dir_all(&vanished_dir).unwrap();
    fs::write(active_dir.join("note.txt"), "doctor health check 1.0").unwrap();

    let db = root.join("index.db");
    {
        let mut s = Store::open(&db).unwrap();
        s.add_root(&active_dir).unwrap();
        s.add_root(&vanished_dir).unwrap();
        s.scan().unwrap();
    }
    // Remove one root to verify `doctor` flags it cleanly in `missing_roots`.
    fs::remove_dir_all(&vanished_dir).unwrap();

    // 1) --version
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_cli(&["--version"], &mut out, &mut err);
    assert_eq!(code, 0);
    let ver_str = String::from_utf8(out).unwrap();
    assert_eq!(
        ver_str.trim(),
        format!("WispSeek {}", env!("CARGO_PKG_VERSION")),
        "Unexpected version: {ver_str}"
    );

    // 2) doctor --db <db>
    let mut out = Vec::new();
    let mut err = Vec::new();
    let db_str = db.to_string_lossy().into_owned();
    let code = run_cli(&["doctor", "--db", &db_str], &mut out, &mut err);
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let report: serde_json::Value =
        serde_json::from_slice(&out).expect("doctor must output valid JSON");
    assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(report["db"]["integrity"], "ok");
    assert!(report["db"]["indexed"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(report["db"]["missing_roots"].as_array().unwrap().len(), 1);

    let _ = fs::remove_dir_all(&root);
}
