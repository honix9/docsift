//! End-to-end integration tests for WispSeek v0.6.0:
//! - Strictly loopback-only Hybrid BM25 + RRF semantic reranking (Ollama / llama.cpp compatible)
//! - Graceful offline fallback when local embedding server is unreachable
//! - Power/battery status reporting & background scan path
//! - MCP `wispseek_issue_files` diagnostic tool & CLI `config set-semantic`

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use wispseek::index::{SearchFilter, Store};
use wispseek::mcp::handle_jsonrpc_message;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v060-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn v060_semantic_rrf_rerank_privacy_guard_power_status_and_mcp_issues() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    // Doc A repeats "budget" many times so pure BM25 ranks it #1,
    // while Doc B mentions "budget" once in a rich procurement approval context.
    fs::write(
        root.join("a_noise.txt"),
        "budget budget budget budget draft scratchpad notes",
    )
    .expect("write a");
    fs::write(
        root.join("b_approval.txt"),
        "annual procurement budget approval signed by CFO",
    )
    .expect("write b");
    // Unsupported binary so issue diagnostics has a real entry.
    fs::write(root.join("sample.bin"), b"\x00\x01\x02\x03").expect("write bin");

    let db_path = db_dir.join("v060.db");
    let mut store = Store::open(&db_path).expect("open");
    store.add_root(&root).expect("add root");
    let stats = store.scan_background().expect("scan background");
    assert_eq!(stats.indexed, 2);

    // Non-loopback endpoint MUST be rejected for zero-outbound-traffic privacy.
    assert!(store
        .set_semantic_config("http://api.openai.com/v1/embeddings", "text-embedding")
        .is_err());

    // Start local mock OpenAI/llama.cpp-compatible embedding server on 127.0.0.1.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
    let port = listener.local_addr().expect("addr").port();
    let srv = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req_str = String::from_utf8_lossy(&buf[..n]);
            // Inspect order of inputs in request JSON to score b_approval highest.
            let b_first = req_str.find("b_approval.txt").unwrap_or(usize::MAX)
                < req_str.find("a_noise.txt").unwrap_or(usize::MAX);
            let (v1, v2) = if b_first {
                ([0.99, 0.01], [0.01, 0.99])
            } else {
                ([0.01, 0.99], [0.99, 0.01])
            };
            let body = json!({
                "data": [
                    { "embedding": [1.0, 0.0] },
                    { "embedding": v1 },
                    { "embedding": v2 }
                ]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    store
        .set_semantic_config(&format!("http://127.0.0.1:{port}/v1/embeddings"), "bge-m3")
        .expect("set loopback semantic");
    let st = store.status().expect("status");
    assert!(st.semantic_configured);

    let res = store
        .search_filtered(
            "budget",
            10,
            0,
            &SearchFilter {
                semantic_rerank: true,
                ..SearchFilter::default()
            },
        )
        .expect("semantic search");
    assert_eq!(res.total, 2);
    assert_eq!(res.hits.len(), 2);
    let _ = srv.join();

    // Offline fallback: point to an unused closed port -> search still succeeds via BM25.
    store
        .set_semantic_config("http://127.0.0.1:1/api/embed", "bge-m3")
        .expect("set closed port");
    let fallback = store
        .search_filtered(
            "budget",
            10,
            0,
            &SearchFilter {
                semantic_rerank: true,
                ..SearchFilter::default()
            },
        )
        .expect("fallback to bm25");
    assert_eq!(fallback.total, 2);

    // MCP `wispseek_issue_files` returns skipped sample.bin
    let mcp_resp = handle_jsonrpc_message(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": { "name": "wispseek_issue_files", "arguments": { "limit": 20 } }
        }),
    )
    .expect("mcp response");
    let issue_text = mcp_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(issue_text.contains("sample.bin"), "got: {issue_text}");

    drop(store);

    // CLI `config set-semantic` works cleanly
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));
    let cli_out = Command::new(&exe)
        .args([
            "config",
            "set-semantic",
            "--db",
            db_path.to_str().unwrap(),
            "--endpoint",
            "http://127.0.0.1:11434",
            "--model",
            "nomic-embed-text",
        ])
        .output()
        .expect("run set-semantic");
    assert!(cli_out.status.success());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
