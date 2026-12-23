//! Minimal, zero-extra-dependency MCP (Model Context Protocol) JSON-RPC 2.0 server over stdio.
//!
//! Allows AI coding/document assistants (Claude Desktop, Cursor, Antigravity, etc.) to search
//! the local WispSeek index, read document excerpts, and inspect recent files 100% offline.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

use serde_json::{json, Value};

use crate::index::{SearchFilter, SortOrder, Store};

const PROTOCOL_VERSION: &str = "2024-11-05";

/// Runs the MCP JSON-RPC 2.0 server loop reading newline-delimited requests from `reader`
/// and writing responses to `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(
    store: &Store,
    mut reader: R,
    mut writer: W,
) -> io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") }
                });
                writeln!(writer, "{resp}")?;
                writer.flush()?;
                continue;
            }
        };

        if let Some(resp) = handle_jsonrpc_message(store, &req) {
            writeln!(writer, "{resp}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// Runs the MCP server connected to the current process's stdin/stdout.
pub fn run_mcp_process(db_path: &Path) -> i32 {
    let store = match Store::open(db_path) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(io::stderr(), "wispseek mcp: failed to open db: {err}");
            return 1;
        }
    };
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = stdout.lock();
    if let Err(err) = serve_stdio(&store, reader, writer) {
        let _ = writeln!(io::stderr(), "wispseek mcp: io error: {err}");
        return 1;
    }
    0
}

/// Processes a single JSON-RPC 2.0 MCP message and returns an optional response payload
/// (`None` for notifications that carry no `id`).
pub fn handle_jsonrpc_message(store: &Store, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // Notifications without `id` expect no response.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id_val = id.unwrap_or(Value::Null);

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "wispseek",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "tools": tool_definitions()
            }
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = dispatch_tool(store, name, &args);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "result": result
            }))
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": {
                "code": -32601,
                "message": format!("method not found: {other}")
            }
        })),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "wispseek_search",
            "description": "Full-text local document search across PDF, Office/WPS, OFD, XMind, archives, images (OCR), notebooks, and code. Supports boolean (& | !), phrases, prefix wildcards (*), Chinese Pinyin filenames, inline modifiers (ext:pdf path:work size:>10kb mtime:7d), and regex mode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query (keywords, boolean, inline modifiers, or regex)." },
                    "ext": { "type": "string", "description": "Optional exact extension filter, e.g. '.pdf' or 'docx'." },
                    "path_contains": { "type": "string", "description": "Optional case-insensitive path substring filter." },
                    "name_only": { "type": "boolean", "description": "Search filenames (including Chinese Pinyin) only." },
                    "regex": { "type": "boolean", "description": "Treat query as a regular expression." },
                    "semantic": { "type": "boolean", "description": "Optional local loopback Ollama/llama.cpp RRF semantic reranking (if configured)." },
                    "sort": { "type": "string", "enum": ["relevance", "mtime", "size", "name"], "description": "Sort order." },
                    "limit": { "type": "integer", "description": "Maximum hits to return (1..200, default 20)." }
                },
                "required": ["query"]
            }
        },
        {
            "name": "wispseek_read_excerpt",
            "description": "Reads extracted plain text from a local file (including Office, PDF, OFD, archives, notebooks, and text files) with character offset/limit slicing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Absolute file path (or archive virtual path like foo.zip!/bar.txt)." },
                    "offset_chars": { "type": "integer", "description": "Character offset to start reading from (default 0)." },
                    "max_chars": { "type": "integer", "description": "Maximum characters to return (default 4000, max 32000)." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "wispseek_recent_files",
            "description": "Lists recently modified indexed documents as a local work timeline.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "description": "Maximum files to return (1..200, default 20)." },
                    "ext": { "type": "string", "description": "Optional extension filter (e.g. '.pdf')." }
                }
            }
        },
        {
            "name": "wispseek_index_status",
            "description": "Returns WispSeek index statistics, configured roots, power state, and tokenizer version.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "wispseek_issue_files",
            "description": "Lists skipped or failed files (e.g. encrypted PDFs, unreadable binaries) with diagnostic reasons.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "description": "Maximum issue entries to return (1..500, default 50)." }
                }
            }
        }
    ])
}

fn tool_ok(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_err(msg: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg.into() }],
        "isError": true
    })
}

fn dispatch_tool(store: &Store, name: &str, args: &Value) -> Value {
    match name {
        "wispseek_search" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(20);
            let filter = SearchFilter {
                ext: args.get("ext").and_then(Value::as_str).map(str::to_string),
                path_contains: args
                    .get("path_contains")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                name_only: args
                    .get("name_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                regex_mode: args.get("regex").and_then(Value::as_bool).unwrap_or(false),
                semantic_rerank: args
                    .get("semantic")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                sort_by: args
                    .get("sort")
                    .and_then(Value::as_str)
                    .map(SortOrder::from_label)
                    .unwrap_or_default(),
                ..SearchFilter::default()
            };
            match store.search_filtered(query, limit, 0, &filter) {
                Ok(res) => tool_ok(json!(res)),
                Err(err) => tool_err(format!("search failed: {err}")),
            }
        }
        "wispseek_read_excerpt" => {
            let Some(path) = args.get("path").and_then(Value::as_str) else {
                return tool_err("missing required argument 'path'");
            };
            if let Some(reason) = crate::secrets::sensitive_path_reason(Path::new(path)) {
                return tool_err(format!(
                    "blocked by Secret Firewall ({reason}): refusing to expose credential file to MCP client"
                ));
            }
            let offset_chars = args
                .get("offset_chars")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .unwrap_or(4000)
                .clamp(100, 32_000) as usize;
            match store.read_file_text_by_path(path, 512 * 1024) {
                Ok(text) => {
                    let (sanitized, redacted_count) = crate::secrets::redact_secrets(&text);
                    let total_chars = sanitized.chars().count();
                    let slice: String = sanitized
                        .chars()
                        .skip(offset_chars)
                        .take(max_chars)
                        .collect();
                    tool_ok(json!({
                        "path": path,
                        "total_chars": total_chars,
                        "offset_chars": offset_chars,
                        "returned_chars": slice.chars().count(),
                        "redacted_secrets": redacted_count,
                        "text": slice
                    }))
                }
                Err(err) => tool_err(format!("read excerpt failed: {err}")),
            }
        }
        "wispseek_recent_files" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(20);
            let ext = args.get("ext").and_then(Value::as_str);
            match store.recent_files(limit, ext) {
                Ok(files) => tool_ok(json!({ "count": files.len(), "files": files })),
                Err(err) => tool_err(format!("recent files failed: {err}")),
            }
        }
        "wispseek_index_status" => match store.status() {
            Ok(st) => tool_ok(json!(st)),
            Err(err) => tool_err(format!("status failed: {err}")),
        },
        "wispseek_issue_files" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(50);
            match store.list_issue_files(limit) {
                Ok(items) => tool_ok(json!({ "count": items.len(), "items": items })),
                Err(err) => tool_err(format!("issue files failed: {err}")),
            }
        }
        other => tool_err(format!("unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn mcp_stdio_handles_initialize_list_and_tool_calls() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("wispseek-mcp-{}-{nanos}", std::process::id()));
        let root = dir.join("docs");
        fs::create_dir_all(&root).expect("mkdir");
        let file = root.join("2026财务报表.txt");
        fs::write(&file, "合同编号 HT-2026-009 审核通过").expect("write");

        let mut store = Store::open(dir.join("idx.db")).expect("open");
        store.add_root(&root).expect("add root");
        store.scan().expect("scan");

        let input = format!(
            "{}\n{}\n{}\n{}\n{}\n",
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"wispseek_search","arguments":{"query":"cwbb"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"wispseek_recent_files","arguments":{"limit":5}}}),
        );
        let mut out = Vec::new();
        serve_stdio(&store, io::Cursor::new(input.as_bytes()), &mut out).expect("serve");
        let out_str = String::from_utf8(out).expect("utf8");
        let lines: Vec<Value> = out_str
            .lines()
            .map(|l| serde_json::from_str(l).expect("valid json line"))
            .collect();
        // 4 responses (notification produces no response)
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "wispseek");
        assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 5);
        let search_txt = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(search_txt.contains("2026财务报表.txt"), "got: {search_txt}");
        let recent_txt = lines[3]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(recent_txt.contains("2026财务报表.txt"), "got: {recent_txt}");

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }
}
