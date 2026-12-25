//! Regression tests for v0.3.4 search performance, two-phase snippet hydration,
//! heavy DOCX + concurrent WAL stress, legacy-DB compatibility, CJK punctuation-barrier
//! exact matching, and whole-term highlight purity.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use wispseek::index::{
    hydrate_hit_snippet, hydrate_snippet_from_text, SearchFilter, SnippetHydration, Store,
};
use wispseek::query::compile_query;
use wispseek::tokenizer::fts_tokens;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v140-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_minimal_docx(path: &Path, paragraphs: &[&str]) {
    let file = File::create(path).expect("create docx");
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();

    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    for p in paragraphs {
        xml.push_str("<w:p><w:r><w:t>");
        xml.push_str(p);
        xml.push_str("</w:t></w:r></w:p>");
    }
    xml.push_str("</w:body></w:document>");

    zip.start_file("word/document.xml", opts)
        .expect("start document.xml");
    zip.write_all(xml.as_bytes()).expect("write document.xml");
    zip.finish().expect("finish docx");
}

#[test]
fn cjk_highlight_terms_preserve_whole_phrases_without_single_char_pollution() {
    let q1 = compile_query("年会").expect("compile 年会");
    assert_eq!(q1.highlight_terms, vec!["年会".to_string()]);

    let q2 = compile_query("丹东港").expect("compile 丹东港");
    assert_eq!(q2.highlight_terms, vec!["丹东港".to_string()]);

    let q3 = compile_query("丹东港 预算").expect("compile multi-term");
    assert_eq!(
        q3.highlight_terms,
        vec!["丹东港".to_string(), "预算".to_string()]
    );
}

#[test]
fn cjk_clause_barrier_eliminates_cross_punctuation_false_hits_and_recalls_proper_nouns() {
    let dir = temp_dir("cjk-barrier");
    let db = dir.join("index.db");

    // Verify FTS token barrier separates punctuated CJK clauses while keeping continuous phrases intact.
    assert!(fts_tokens("2025年，会上强调工作纪律").contains("xbk"));
    assert!(!fts_tokens("公司年会方案").contains("xbk"));

    fs::write(
        dir.join("annual_party.txt"),
        "2026年公司年会筹备方案与预算明细。",
    )
    .expect("write");
    fs::write(
        dir.join("comma_noise.txt"),
        "2025年，会上强调进一步落实安全生产责任。",
    )
    .expect("write");
    fs::write(
        dir.join("newline_noise.txt"),
        "报告截止2025年\n会场纪律与签到要求如下。",
    )
    .expect("write");
    fs::write(
        dir.join("meeting_noise.txt"),
        "2025年会议纪要与党委会决议。",
    )
    .expect("write");
    fs::write(
        dir.join("dandong_port.txt"),
        "丹东港口有限公司2026年度安全生产工作要点。",
    )
    .expect("write");
    fs::write(
        dir.join("liaogang_only.txt"),
        "辽宁港口集团党委第17次办公会审议通过。",
    )
    .expect("write");

    let mut store = Store::open(&db).expect("open store");
    store.add_root(&dir).expect("add root");
    store.scan().expect("scan");

    // 1. Search "年会" -> ONLY annual_party.txt matches!
    let res_nh = store
        .search_filtered(
            "年会",
            20,
            0,
            &SearchFilter {
                skip_heavy_snippets: true,
                ..SearchFilter::default()
            },
        )
        .expect("search 年会");
    assert_eq!(res_nh.total, 1, "hits: {:?}", res_nh.hits);
    assert!(res_nh.hits[0].path.ends_with("annual_party.txt"));
    assert!(res_nh.hits[0].snippet.is_empty());

    // 2. Search "丹东港" -> recalls dandong_port.txt ("丹东港口有限公司"), excludes liaogang_only.txt
    let res_ddg = store
        .search_filtered("丹东港", 20, 0, &SearchFilter::default())
        .expect("search 丹东港");
    assert_eq!(res_ddg.total, 1, "hits: {:?}", res_ddg.hits);
    assert!(res_ddg.hits[0].path.ends_with("dandong_port.txt"));
    assert!(res_ddg.hits[0].snippet.contains("丹东港"));

    // 3. Verify legacy-index FalsePositive filtering via hydrate_snippet_from_text
    let terms = vec!["年会".to_string()];
    assert_eq!(
        hydrate_snippet_from_text(
            &dir.join("comma_noise.txt"),
            "2025年，会上强调进一步落实安全生产责任。",
            false,
            &terms,
            None,
        ),
        SnippetHydration::FalsePositive
    );
    assert!(matches!(
        hydrate_snippet_from_text(
            &dir.join("annual_party.txt"),
            "2026年公司年会筹备方案与预算明细。",
            false,
            &terms,
            None,
        ),
        SnippetHydration::Matched(s) if s.contains("年会")
    ));
    assert!(matches!(
        hydrate_snippet_from_text(
            &dir.join("2026公司年会通知.pdf"),
            "正文扫描件无文字提取内容。",
            false,
            &terms,
            None,
        ),
        SnippetHydration::FilenameOnly(s) if s.contains("2026公司年会通知.pdf")
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn heavy_docx_batch_two_phase_search_stays_sub_500ms_under_concurrent_wal_writes() {
    let dir = temp_dir("heavy-docx-wal");
    let docs_dir = dir.join("docs");
    let writer_dir = dir.join("writer_churn");
    fs::create_dir_all(&docs_dir).expect("mkdir docs");
    fs::create_dir_all(&writer_dir).expect("mkdir churn");

    let db = dir.join("index.db");
    let worker_exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));

    // Create 60 real .docx files containing "丹东港" (would take >15s synchronously with snippets!)
    for i in 0..60 {
        let p = docs_dir.join(format!("丹东港集团_安全生产报告_{i:03}.docx"));
        write_minimal_docx(
            &p,
            &[
                &format!("第 {i} 号安全生产专项汇报"),
                "丹东港集团深入推进智慧港口与廉洁合规建设。",
                "2025年，会上强调严格落实隐患排查治理。",
            ],
        );
    }

    let mut store = Store::open(&db).expect("open store");
    store.set_worker_exe(worker_exe.clone());
    store.add_root(&docs_dir).expect("add docs root");
    store.add_root(&writer_dir).expect("add churn root");
    let stats = store.scan().expect("initial docx scan");
    assert_eq!(stats.indexed, 60);

    // Spawn concurrent WAL writer thread mutating files and calling scan() continuously
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let db_writer = db.clone();
    let wdir_c = writer_dir.clone();
    let worker_c = worker_exe.clone();
    let writer_handle = thread::spawn(move || {
        let mut bg = Store::open(&db_writer).expect("bg writer open");
        bg.set_worker_exe(worker_c);
        let mut iter = 0usize;
        while !stop_c.load(Ordering::Relaxed) && iter < 8 {
            let fp = wdir_c.join(format!("live_{iter}.txt"));
            let _ = fs::write(&fp, format!("后台实时写入批次 {iter} 丹东港监控测试"));
            let _ = bg.scan();
            iter += 1;
            thread::sleep(Duration::from_millis(15));
        }
    });

    // Dedicated WAL reader runs 5 consecutive Stage-A searches while writer is active
    let reader = Store::open(&db).expect("reader open");
    for round in 0..5 {
        let t0 = Instant::now();
        let res = reader
            .search_filtered(
                "丹东港",
                200,
                0,
                &SearchFilter {
                    skip_heavy_snippets: true,
                    skip_vector_recall: true,
                    ..SearchFilter::default()
                },
            )
            .expect("concurrent WAL Stage-A search must not lock or fail");
        let ms = t0.elapsed().as_millis();
        assert!(
            res.total >= 60,
            "round {round} expected >=60 hits, got {}",
            res.total
        );
        assert!(
            ms < 500,
            "round {round} Stage-A search over 60 real .docx took {ms}ms (expected <500ms)"
        );
    }

    // Verify Stage-B on-demand hydration of a real .docx returns exact snippet
    let sample_docx = docs_dir.join("丹东港集团_安全生产报告_000.docx");
    let hydrated = hydrate_hit_snippet(
        &sample_docx,
        &["丹东港".to_string()],
        None,
        Some(&worker_exe),
        Duration::from_secs(10),
    );
    assert!(
        matches!(hydrated, SnippetHydration::Matched(ref s) if s.contains("丹东港")),
        "expected Matched snippet for real .docx, got {hydrated:?}"
    );

    stop.store(true, Ordering::Relaxed);
    let _ = writer_handle.join();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_v033_index_without_clause_barrier_filters_false_positives_without_rebuild() {
    let dir = temp_dir("legacy-v033");
    let db = dir.join("index.db");

    let real_path = dir.join("real_nianhui.txt");
    let noise_path = dir.join("legacy_noise.txt");
    fs::write(&real_path, "2026年公司年会策划方案及预算。").expect("write real");
    fs::write(&noise_path, "2025年，会上重点部署了财务审计工作。").expect("write noise");

    // Initialize schema normally, then inject legacy pre-v0.3.4 FTS5 rows (NO `xbk` barrier)
    {
        let _store = Store::open(&db).expect("init schema");
    }
    {
        let conn = Connection::open(&db).expect("raw sqlite");
        conn.execute(
            "INSERT INTO files(id, path, size, mtime, inode, ext_group, status, indexed_at)
             VALUES(1, ?1, 40, 1700000000.0, 0, 'text', 0, 1700000000)",
            [real_path.to_string_lossy().as_ref()],
        )
        .expect("insert file 1");
        conn.execute(
            "INSERT INTO docs(rowid, path, name_tokens, tokens)
             VALUES(1, ?1, 'real nianhui txt', '2026 年 公司 年 会 策划 方案 及 预算')",
            [real_path.to_string_lossy().as_ref()],
        )
        .expect("insert legacy doc 1");

        conn.execute(
            "INSERT INTO files(id, path, size, mtime, inode, ext_group, status, indexed_at)
             VALUES(2, ?1, 50, 1700000000.0, 0, 'text', 0, 1700000000)",
            [noise_path.to_string_lossy().as_ref()],
        )
        .expect("insert file 2");
        // Legacy bug: "2025年，会上..." had no `xbk`, so "年" and "会" were directly adjacent!
        conn.execute(
            "INSERT INTO docs(rowid, path, name_tokens, tokens)
             VALUES(2, ?1, 'legacy noise txt', '2025 年 会 上 重点 部署 了 财务 审计 工作')",
            [noise_path.to_string_lossy().as_ref()],
        )
        .expect("insert legacy doc 2");
    }

    let store = Store::open(&db).expect("reopen without rebuild");
    // Stage-A sees both rows from legacy DB (no forced rebuild!)
    let res = store
        .search_filtered(
            "年会",
            20,
            0,
            &SearchFilter {
                skip_heavy_snippets: true,
                ..SearchFilter::default()
            },
        )
        .expect("search legacy db");
    assert_eq!(res.total, 2, "legacy DB initially surfaces both rows");

    // Stage-B hydration automatically drops the legacy noise row and keeps the real hit!
    let terms = vec!["年会".to_string()];
    let mut kept = Vec::new();
    for hit in res.hits {
        match hydrate_hit_snippet(
            Path::new(&hit.path),
            &terms,
            None,
            None,
            Duration::from_secs(5),
        ) {
            SnippetHydration::FalsePositive => {}
            SnippetHydration::Matched(s) | SnippetHydration::FilenameOnly(s) => {
                kept.push((hit.path, s));
            }
            SnippetHydration::Empty => kept.push((hit.path, String::new())),
        }
    }
    assert_eq!(kept.len(), 1, "legacy false positive must be filtered out");
    assert!(kept[0].0.ends_with("real_nianhui.txt"));
    assert!(kept[0].1.contains("年会"));

    let _ = fs::remove_dir_all(&dir);
}
