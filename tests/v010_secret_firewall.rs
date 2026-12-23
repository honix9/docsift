//! End-to-end tests for WispSeek Secret Firewall:
//! - Blocks credential files (`.env`, `id_ed25519`, `*.pem`, `*.key`, `credentials.json`) from indexing.
//! - Allows non-secret templates (`.env.example`, `id_ed25519.pub`).
//! - Redacts inline secrets (GitHub PATs, AWS keys, DB passwords, PEM keys) before FTS5 indexing,
//!   in search snippets, and inside the offline MCP `wispseek_read_excerpt` tool.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use wispseek::index::Store;
use wispseek::mcp::handle_jsonrpc_message;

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
fn secret_firewall_blocks_credential_files_and_redacts_inline_secrets_and_mcp() {
    let root = unique_temp_dir("wispseek-secret-fw");
    let docs = root.join("workspace");
    fs::create_dir_all(&docs).unwrap();

    // 1) Sensitive files that MUST be blocked from indexing & MCP reads.
    let env_file = docs.join(".env");
    fs::write(&env_file, "PROD_SECRET_MARKER=top_secret_env_999\n").unwrap();
    fs::write(docs.join("id_ed25519"), "PRIVATE_SSH_KEY_MARKER_777").unwrap();
    fs::write(docs.join("tls.pem"), "PEM_CERT_KEY_MARKER_888").unwrap();
    fs::write(
        docs.join("credentials.json"),
        "{\"secret\":\"CREDS_JSON_MARKER_666\"}",
    )
    .unwrap();

    // 2) Safe template files that MUST still be indexed.
    fs::write(
        docs.join(".env.example"),
        "EXAMPLE_TEMPLATE_MARKER=replace_me",
    )
    .unwrap();
    fs::write(
        docs.join("id_ed25519.pub"),
        "ssh-ed25519 PUBLIC_KEY_SAFE_MARKER",
    )
    .unwrap();

    // 3) Regular document containing an accidentally pasted GitHub token & AWS key.
    let note_file = docs.join("deploy-notes.md");
    fs::write(
        &note_file,
        "Deployment checklist deploy_guide_2026:\n\
         token=ghp_1234567890abcdefghij1234567890abcd\n\
         aws=AKIAIOSFODNN7EXAMPLE\n\
         db=postgres://ops:myVerySecretPass@127.0.0.1:5432/prod\n",
    )
    .unwrap();

    let db = root.join("index.db");
    let mut store = Store::open(&db).unwrap();
    store.add_root(&docs).unwrap();
    store.scan().unwrap();

    // Blocked credential files must NOT be searchable.
    assert_eq!(store.search("top_secret_env_999", 10, 0).unwrap().total, 0);
    assert_eq!(
        store
            .search("PRIVATE_SSH_KEY_MARKER_777", 10, 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        store
            .search("PEM_CERT_KEY_MARKER_888", 10, 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        store.search("CREDS_JSON_MARKER_666", 10, 0).unwrap().total,
        0
    );

    // Safe templates (.env.example) must still be indexed; .pub is not blocked by Secret Firewall.
    assert_eq!(
        store
            .search("EXAMPLE_TEMPLATE_MARKER", 10, 0)
            .unwrap()
            .total,
        1
    );
    assert!(wispseek::secrets::sensitive_path_reason(&docs.join("id_ed25519.pub")).is_none());

    // Inline secrets in deploy-notes.md must NOT be searchable by secret value,
    // while normal text IS searchable and its snippet is redacted.
    assert_eq!(
        store
            .search("ghp_1234567890abcdefghij1234567890abcd", 10, 0)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        store.search("AKIAIOSFODNN7EXAMPLE", 10, 0).unwrap().total,
        0
    );

    let hits = store.search("deploy_guide_2026", 10, 0).unwrap();
    assert_eq!(hits.total, 1);
    let snip = &hits.hits[0].snippet;
    assert!(!snip.contains("ghp_1234567890"));
    assert!(!snip.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!snip.contains("myVerySecretPass"));

    // MCP wispseek_read_excerpt must block .env outright.
    let mcp_env_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "wispseek_read_excerpt",
            "arguments": { "path": env_file.to_string_lossy() }
        }
    });
    let mcp_env_resp = handle_jsonrpc_message(&store, &mcp_env_req).unwrap();
    assert_eq!(mcp_env_resp["result"]["isError"], true);
    assert!(mcp_env_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Secret Firewall"));

    // MCP wispseek_read_excerpt on deploy-notes.md must return redacted text.
    let mcp_note_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "wispseek_read_excerpt",
            "arguments": { "path": note_file.to_string_lossy() }
        }
    });
    let mcp_note_resp = handle_jsonrpc_message(&store, &mcp_note_req).unwrap();
    assert_eq!(mcp_note_resp["result"]["isError"], false);
    let body_text = mcp_note_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(body_text.contains("[REDACTED:GITHUB_TOKEN]"));
    assert!(body_text.contains("[REDACTED:AWS_KEY]"));
    assert!(body_text.contains("[REDACTED:DB_CREDENTIALS]"));
    assert!(!body_text.contains("ghp_1234567890"));
    assert!(!body_text.contains("myVerySecretPass"));

    let _ = fs::remove_dir_all(&root);
}
