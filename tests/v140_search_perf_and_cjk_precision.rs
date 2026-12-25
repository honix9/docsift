//! Regression tests for v0.3.4 search performance, two-phase snippet hydration,
//! CJK punctuation-barrier exact matching, and whole-term highlight purity.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::index::{hydrate_snippet_from_text, SearchFilter, SnippetHydration, Store};
use wispseek::query::compile_query;
use wispseek::tokenizer::fts_tokens;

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

    // Genuine hit for 年会
    fs::write(
        dir.join("annual_party.txt"),
        "2026年公司年会筹备方案与预算明细。",
    )
    .expect("write");
    // Noise 1: comma between 年 and 会上
    fs::write(
        dir.join("comma_noise.txt"),
        "2025年，会上强调进一步落实安全生产责任。",
    )
    .expect("write");
    // Noise 2: newline between 年 and 会场
    fs::write(
        dir.join("newline_noise.txt"),
        "报告截止2025年\n会场纪律与签到要求如下。",
    )
    .expect("write");
    // Noise 3: 会议 (must never match 年会)
    fs::write(
        dir.join("meeting_noise.txt"),
        "2025年会议纪要与党委会决议。",
    )
    .expect("write");

    // Proper noun recall test: 丹东港 should match 丹东港口有限公司, NOT 辽宁港口集团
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
    // Two-phase fast search returns empty snippet for synchronous zero-I/O speed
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
