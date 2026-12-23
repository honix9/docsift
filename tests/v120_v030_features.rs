//! Integration tests for WispSeek v0.3.0 upgrades:
//! - Zero-idle-RAM Chinese word-boundary precision filtering (suppresses bigram glue like 合作 in 联合作业)
//! - Persistent SQLite local vector index (`doc_vectors`) + True Hybrid BM25+Vector recall with 0 keyword overlap
//! - True column-aligned Excel/CSV table formatter (`format_aligned_table` / `format_csv_as_aligned_table`)
//! - Persisted preview zoom font size & Quick Launcher preference

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use wispseek::index::{SearchFilter, SortOrder, Store};
use wispseek::rerank::SemanticConfig;
use wispseek::subproc::{format_aligned_table, format_csv_as_aligned_table, str_display_width};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "wispseek-v030-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn cjk_boundary_precision_filters_bigram_cross_word_false_hits() {
    let dir = temp_dir("cjk-boundary");
    let docs_dir = dir.join("docs");
    fs::create_dir_all(&docs_dir).unwrap();

    // Document A only contains "合作" glued across "联合" + "作业"
    let false_doc = docs_dir.join("联合作业规范.txt");
    fs::write(
        &false_doc,
        "港区联合作业安全操作规程：夜间联合作业须由班长统一调度指挥。",
    )
    .unwrap();

    // Document B contains genuine segmented word "合作"
    let true_doc = docs_dir.join("战略合作协议.txt");
    fs::write(
        &true_doc,
        "甲乙双方签署战略合作协议书，深化港口物流长期合作关系。",
    )
    .unwrap();

    let mut store = Store::open(dir.join("index.db")).unwrap();
    store.add_root(&docs_dir).unwrap();
    let stats = store.scan().unwrap();
    assert_eq!(stats.indexed, 2);

    // Index-time Chinese word segmentation (`nfkc-cjk-seg-v2`) eliminates cross-word bigram glue
    // ("联合作业" -> ["联合", "作业"], never emitting "合作") across the entire document & pagination!
    assert!(store.cjk_boundary_filter());
    let res = store
        .search_filtered("合作", 20, 0, &SearchFilter::default())
        .unwrap();
    assert_eq!(
        res.hits.len(),
        1,
        "Expected only genuine 合作 match, got {:?}",
        res.hits
    );
    assert!(res.hits[0].path.ends_with("战略合作协议.txt"));

    // Verify FTS5 `docs` table is genuinely contentless (`docs_content` shadow table does NOT exist!)
    let conn = rusqlite::Connection::open(dir.join("index.db")).unwrap();
    let has_content_shadow: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='docs_content'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        has_content_shadow, 0,
        "Contentless FTS5 must not create docs_content shadow table"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn persistent_local_vector_store_enables_zero_keyword_overlap_hybrid_recall() {
    let dir = temp_dir("hybrid-vec");
    let docs_dir = dir.join("docs");
    fs::create_dir_all(&docs_dir).unwrap();

    // Notice ZERO overlapping characters between query "报销流程" and this document!
    let finance_doc = docs_dir.join("费用审批办法.txt");
    fs::write(
        &finance_doc,
        "差旅费用与办公经费审批管理办法：员工提交发票单据经财务主管核销。",
    )
    .unwrap();

    let server_doc = docs_dir.join("机房巡检日志.txt");
    fs::write(
        &server_doc,
        "机房服务器温度正常，磁盘阵列状态健康，UPS 供电平稳。",
    )
    .unwrap();

    // Spin up a strictly local loopback mock Ollama /api/embed server (handles 3 requests)
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock embed");
    let port = listener.local_addr().unwrap().port();
    let srv_handle = thread::spawn(move || {
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut raw = vec![0u8; 32 * 1024];
            let n = stream.read(&mut raw).unwrap_or(0);
            let req_str = String::from_utf8_lossy(&raw[..n]);
            let body_str = req_str.split("\r\n\r\n").nth(1).unwrap_or("{}");
            let parsed: Value = serde_json::from_str(body_str).unwrap_or(json!({}));
            let inputs = parsed
                .get("input")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            let mut embs = Vec::new();
            for item in inputs {
                let s = item.as_str().unwrap_or("");
                // Map finance / reimbursement concepts to [1.0, 0.0, 0.0], IT ops to [0.0, 1.0, 0.0]
                if s.contains("报销") || s.contains("费用") || s.contains("审批") {
                    embs.push(vec![0.99f32, 0.05, 0.0]);
                } else {
                    embs.push(vec![0.02f32, 0.99, 0.0]);
                }
            }
            let resp_body = json!({ "embeddings": embs }).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let db_path = dir.join("index.db");
    let endpoint = format!("http://127.0.0.1:{port}/api/embed");
    {
        let mut store = Store::open(&db_path).unwrap();
        store.add_root(&docs_dir).unwrap();
        store.scan().unwrap();
        store.set_semantic_config(&endpoint, "mock-bge-m3").unwrap();

        let cfg = SemanticConfig {
            endpoint: endpoint.clone(),
            model: "mock-bge-m3".to_string(),
        };
        let build_stats = store.build_vectors(&cfg, 100, None, None).unwrap();
        assert_eq!(build_stats.embedded, 2);
        assert_eq!(store.vector_stats(Some("mock-bge-m3")).unwrap(), (2, 2));

        // Search "报销流程": 0 BM25 keyword overlap with "费用审批办法.txt", yet Hybrid Vector Recall finds it!
        let filter = SearchFilter {
            sort_by: SortOrder::Relevance,
            ..SearchFilter::default()
        };
        let res = store.search_filtered("报销流程", 10, 0, &filter).unwrap();
        assert!(
            !res.hits.is_empty(),
            "Persistent vector recall must find 费用审批办法.txt"
        );
        assert!(
            res.hits[0].path.ends_with("费用审批办法.txt"),
            "Expected 费用审批办法.txt at rank 0, got {}",
            res.hits[0].path
        );
    }

    // Reopen database from disk to verify persistence across restarts
    {
        let store = Store::open(&db_path).unwrap();
        assert_eq!(store.vector_stats(Some("mock-bge-m3")).unwrap(), (2, 2));
        let res = store
            .search_filtered("报销流程", 10, 0, &SearchFilter::default())
            .unwrap();
        assert!(!res.hits.is_empty());
        assert!(res.hits[0].path.ends_with("费用审批办法.txt"));
    }

    let _ = srv_handle.join();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aligned_spreadsheet_and_csv_formatter_aligns_cjk_and_ascii_columns() {
    let rows = vec![
        vec!["部门".into(), "预算(万元)".into(), "状态".into()],
        vec!["港务部".into(), "1250".into(), "已批复".into()],
        vec!["IT".into(), "88.5".into(), "审核中".into()],
    ];
    let table = format_aligned_table(&rows, 28);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 4, "Header + divider + 2 data rows");
    assert!(
        lines[1].contains("-+-"),
        "Header rule must align with | dividers"
    );

    // Verify all '|' column dividers and '+' header junction sit at the exact same display column!
    let bar_cols: Vec<usize> = [lines[0], lines[2], lines[3]]
        .iter()
        .map(|l| {
            let before = l.split('|').next().unwrap();
            str_display_width(before)
        })
        .collect();
    let plus_col = str_display_width(lines[1].split('+').next().unwrap());
    assert_eq!(bar_cols[0], bar_cols[1]);
    assert_eq!(bar_cols[1], bar_cols[2]);
    assert_eq!(bar_cols[0], plus_col);

    let csv_table =
        format_csv_as_aligned_table("名称,金额,备注\n合同A,300,\"含税,已签\"\n", ',', 100);
    assert!(csv_table.contains("合同A"));
    assert!(csv_table.contains("含税,已签"));
    assert!(csv_table.contains("-+-"));
}

#[test]
fn v030_ui_preferences_persist_across_reopen() {
    let dir = temp_dir("prefs");
    let db = dir.join("index.db");
    {
        let mut s = Store::open(&db).unwrap();
        s.set_setting("ui.preview_font_pt", "15").unwrap();
        s.set_setting("ui.quick_launcher", "1").unwrap();
        s.set_cjk_boundary_filter(true).unwrap();
    }
    {
        let s = Store::open(&db).unwrap();
        assert_eq!(
            s.get_setting("ui.preview_font_pt").unwrap().as_deref(),
            Some("15")
        );
        assert_eq!(
            s.get_setting("ui.quick_launcher").unwrap().as_deref(),
            Some("1")
        );
        assert!(s.cjk_boundary_filter());
    }
    let _ = fs::remove_dir_all(&dir);
}
