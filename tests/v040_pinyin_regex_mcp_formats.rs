//! End-to-end integration tests for WispSeek v0.4.0 capabilities absorbed from leading OSS search tools:
//! - Chinese Pinyin full-spelling & initials filename recall (`dowse`)
//! - Inline search modifiers (`ext:`, `path:`, `name:`, `size:`, `mtime:`, `/regex/`) (`Everything`/`dnGrep`)
//! - Regex search across indexed documents & zero-write `direct --regex` (`dnGrep`/`ripgrep-all`)
//! - Jupyter Notebook (`.ipynb`) and SQLite (`.sqlite`) extraction (`dowse`/`ripgrep-all`)
//! - Offline stdio MCP server (`wispseek mcp`) (`dowse`/`search-everything`)

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use wispseek::index::{SearchFilter, Store};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v040-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn v040_pinyin_inline_operators_regex_ipynb_sqlite_and_mcp_end_to_end() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");
    let finance_dir = root.join("finance");
    fs::create_dir_all(&finance_dir).expect("mkdir finance");

    // 1. Chinese filename for Pinyin full/initials + regex target
    let cn_doc = finance_dir.join("2026财务报表.txt");
    fs::write(
        &cn_doc,
        "年度财务审计报告 合同编号 HT-2026-889 联系人电话 138-0013-8000",
    )
    .expect("write cn_doc");

    // 2. Jupyter Notebook (.ipynb)
    let nb_path = root.join("analysis.ipynb");
    let nb_json = json!({
        "cells": [
            {
                "cell_type": "markdown",
                "source": ["# 实验记录\n", "模型评估编号 NB-2026-777\n"]
            },
            {
                "cell_type": "code",
                "source": ["def compute_alpha():\n", "    return 'jupyter_secret_token'\n"]
            }
        ],
        "metadata": {},
        "nbformat": 4,
        "nbformat_minor": 5
    });
    fs::write(&nb_path, nb_json.to_string()).expect("write ipynb");

    // 3. Real SQLite database (.sqlite)
    let sqlite_path = root.join("customers.sqlite");
    {
        let conn = rusqlite::Connection::open(&sqlite_path).expect("create sqlite");
        conn.execute_batch(
            "CREATE TABLE orders(id INTEGER PRIMARY KEY, code TEXT, note TEXT);
             INSERT INTO orders(code, note) VALUES ('ORD-2026-555', '大客户年度框架协议');",
        )
        .expect("seed sqlite");
    }

    let db_path = db_dir.join("v040.db");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));
    let mut store = Store::open(&db_path).expect("open store");
    store.set_worker_exe(exe.clone());
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan");
    assert_eq!(stats.indexed, 3, "expected 3 indexed docs, got {stats:?}");

    // A. Chinese Pinyin initials (cwbb) and full spelling (caiwubaobiao)
    let py_init = store.search("cwbb", 10, 0).expect("pinyin initials");
    assert_eq!(py_init.total, 1);
    assert!(py_init.hits[0].path.ends_with("2026财务报表.txt"));

    let py_full = store
        .search("name:caiwubaobiao", 10, 0)
        .expect("pinyin full");
    assert_eq!(py_full.total, 1);
    assert!(py_full.hits[0].path.ends_with("2026财务报表.txt"));

    // B. Jupyter Notebook (.ipynb) & SQLite (.sqlite) indexing
    assert_eq!(
        store
            .search("jupyter_secret_token", 10, 0)
            .expect("ipynb")
            .total,
        1
    );
    assert_eq!(
        store
            .search("大客户年度框架协议", 10, 0)
            .expect("sqlite")
            .total,
        1
    );

    // C. Inline modifiers (ext:ipynb,sqlite / path:finance / filter-only browsing)
    let multi_ext = store
        .search("ext:ipynb,sqlite", 10, 0)
        .expect("filter-only multi-ext");
    assert_eq!(multi_ext.total, 2);

    let scoped = store
        .search("审计 path:finance size:>20b mtime:7d", 10, 0)
        .expect("inline modifiers");
    assert_eq!(scoped.total, 1);

    // D. Regex search via /pattern/ inline literal AND via SearchFilter { regex_mode: true }
    let slash_re = store
        .search(r"/HT-\d{4}-\d{3}/", 10, 0)
        .expect("slash regex");
    assert_eq!(slash_re.total, 1);
    assert!(slash_re.hits[0].snippet.contains("HT-2026-889"));

    let across_formats_re = store
        .search_filtered(
            r"(HT|NB|ORD)-2026-\d{3}",
            10,
            0,
            &SearchFilter {
                regex_mode: true,
                ..SearchFilter::default()
            },
        )
        .expect("regex across formats");
    assert_eq!(
        across_formats_re.total, 3,
        "expected regex to match txt + ipynb + sqlite"
    );

    drop(store);

    // E. Zero-write streaming `wispseek direct --regex`
    let direct_out = Command::new(&exe)
        .args([
            "direct",
            "--roots",
            root.to_str().unwrap(),
            "--regex",
            r"138-\d{4}-\d{4}",
        ])
        .output()
        .expect("run direct --regex");
    assert!(direct_out.status.success());
    let direct_stdout = String::from_utf8_lossy(&direct_out.stdout);
    assert!(
        direct_stdout.contains("138-0013-8000"),
        "expected phone match in direct --regex output: {direct_stdout}"
    );

    // F. Real subprocess `wispseek mcp --db <path>` stdio JSON-RPC 2.0 session
    let mut child = Command::new(&exe)
        .args(["mcp", "--db", db_path.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wispseek mcp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        let msgs = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"wispseek_search","arguments":{"query":"ORD-2026-555"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"wispseek_read_excerpt","arguments":{"path":cn_doc.to_string_lossy(),"max_chars":200}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"wispseek_index_status","arguments":{}}}),
        ];
        for m in msgs {
            writeln!(stdin, "{m}").expect("write mcp msg");
        }
    }
    let mcp_out = child.wait_with_output().expect("wait mcp");
    assert!(
        mcp_out.status.success(),
        "mcp stderr: {}",
        String::from_utf8_lossy(&mcp_out.stderr)
    );
    let mcp_lines: Vec<Value> = String::from_utf8_lossy(&mcp_out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid mcp json"))
        .collect();
    assert_eq!(mcp_lines.len(), 5);
    assert_eq!(mcp_lines[0]["result"]["serverInfo"]["name"], "wispseek");
    assert!(mcp_lines[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("customers.sqlite"));
    assert!(mcp_lines[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("HT-2026-889"));
    assert!(mcp_lines[4]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("\"indexed\": 3"));

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
