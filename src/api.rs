//! Loopback-only (`127.0.0.1`) HTTP JSON API with token authentication.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::errkind::{AppError, ErrorKind};
use crate::index::{SearchError, SearchFilter, SortOrder, Store};

/// Maximum HTTP request body size accepted by the local control API (1 MiB).
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// Default preview slice limit returned by `/api/file?id=` (2 MiB per M3-2).
const DEFAULT_PREVIEW_BYTES: usize = 2 * 1024 * 1024;

/// Running loopback HTTP server handle bound exclusively to `127.0.0.1`.
pub struct ApiServer {
    addr: SocketAddr,
    token: String,
    token_path: Option<PathBuf>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl ApiServer {
    /// Starts the HTTP JSON API bound strictly to `127.0.0.1:<port>` (use `0` for a random port).
    pub fn start(store: Arc<Mutex<Store>>, port: u16) -> Result<Self, AppError> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|err| {
            AppError::with_source(ErrorKind::Io, "bind loopback HTTP listener failed", err)
        })?;
        listener.set_nonblocking(true).map_err(|err| {
            AppError::with_source(ErrorKind::Io, "configure listener nonblocking failed", err)
        })?;
        let addr = listener.local_addr().map_err(|err| {
            AppError::with_source(ErrorKind::Io, "read listener local address failed", err)
        })?;

        let token = generate_token();
        let db_label = {
            let guard = store
                .lock()
                .map_err(|_| AppError::new(ErrorKind::Internal, "store mutex poisoned"))?;
            guard.db_path().to_string()
        };

        let token_path = if db_label != ":memory:" {
            let p = PathBuf::from(format!("{db_label}.token"));
            write_token_file(&p, &token)?;
            Some(p)
        } else {
            None
        };

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let token_bg = token.clone();

        let worker = thread::Builder::new()
            .name("wispseek-http-api".to_string())
            .spawn(move || {
                accept_loop(listener, store, token_bg, stop_bg);
            })
            .map_err(|err| {
                AppError::with_source(ErrorKind::Internal, "spawn HTTP server thread failed", err)
            })?;

        Ok(Self {
            addr,
            token,
            token_path,
            stop,
            worker: Some(worker),
        })
    }

    /// Returns the bound loopback socket address (`127.0.0.1:<port>`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns the generated authentication token required for `POST` requests.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Returns the path of the `<db>.token` file if backed by an on-disk database.
    pub fn token_path(&self) -> Option<&PathBuf> {
        self.token_path.as_ref()
    }

    /// Stops the HTTP server and waits for its accept thread to exit.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn generate_token() -> String {
    let mut parts = [0u64; 4];
    for slot in &mut parts {
        let mut hasher = RandomState::new().build_hasher();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        hasher.write_u128(nanos);
        hasher.write_u32(std::process::id());
        *slot = hasher.finish();
    }
    format!(
        "{:016x}{:016x}{:016x}{:016x}",
        parts[0], parts[1], parts[2], parts[3]
    )
}

fn write_token_file(path: &PathBuf, token: &str) -> Result<(), AppError> {
    fs::write(path, token)
        .map_err(|err| AppError::with_source(ErrorKind::Io, "write token file failed", err))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(user) = std::env::var("USERNAME") {
            let grant = format!("{user}:(R,W)");
            let _ = std::process::Command::new("icacls")
                .arg(path)
                .args(["/inheritance:r", "/grant:r", &grant])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }
    Ok(())
}

fn accept_loop(
    listener: TcpListener,
    store: Arc<Mutex<Store>>,
    token: String,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if !peer.ip().is_loopback() {
                    continue;
                }
                let store_c = Arc::clone(&store);
                let token_c = token.clone();
                let _ = thread::spawn(move || {
                    let _ = handle_connection(stream, store_c, &token_c);
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn handle_connection(
    mut stream: TcpStream,
    store: Arc<Mutex<Store>>,
    token: &str,
) -> std::io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let req = match read_request(&stream) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(msg) => {
            return write_json(&mut stream, 400, &error_body("bad_query", &msg));
        }
    };

    let (status, payload) = route_request(&req, &store, token);
    write_json(&mut stream, status, &payload)
}

fn read_request(stream: &TcpStream) -> Result<Option<HttpRequest>, String> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .map_err(|e| format!("read request line failed: {e}"))?;
    if n == 0 {
        return Ok(None);
    }

    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| "missing HTTP method".to_string())?
        .to_string();
    let target = parts
        .next()
        .ok_or_else(|| "missing HTTP target".to_string())?;

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let path = percent_decode(raw_path);
    let query = raw_query.map(parse_query_string).unwrap_or_default();

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read header failed: {e}"))?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err("request body exceeds 1 MiB limit".to_string());
    }

    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("read request body failed: {e}"))?;
    }

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn route_request(req: &HttpRequest, store: &Arc<Mutex<Store>>, token: &str) -> (u16, Value) {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/status") => {
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.status() {
                Ok(st) => (200, json!(st)),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/issues") => {
            let limit = req
                .query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.list_issue_files(limit) {
                Ok(items) => (200, json!({ "count": items.len(), "items": items })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/views") => {
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.list_saved_views() {
                Ok(views) => (200, json!({ "count": views.len(), "views": views })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/search") => {
            let q = req.query.get("q").map(String::as_str).unwrap_or("");
            if q.trim().is_empty() {
                return (400, error_body("bad_query", "missing query parameter q"));
            }
            let limit: usize = match req.query.get("limit") {
                Some(raw) => match raw.parse::<usize>() {
                    Ok(v) => v.clamp(1, 200),
                    Err(_) => return (400, error_body("bad_query", "limit must be an integer")),
                },
                None => 20,
            };
            let offset: usize = match req.query.get("offset") {
                Some(raw) => match raw.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => return (400, error_body("bad_query", "offset must be an integer")),
                },
                None => 0,
            };
            let min_width = req
                .query
                .get("min_width")
                .and_then(|s| s.parse::<u32>().ok());
            let min_height = req
                .query
                .get("min_height")
                .and_then(|s| s.parse::<u32>().ok());
            let ext_group = req.query.get("ext_group").cloned();
            let ext = req.query.get("ext").cloned();
            let path_contains = req.query.get("path_contains").cloned();
            let min_mtime = req
                .query
                .get("min_mtime")
                .and_then(|s| s.parse::<f64>().ok());
            let name_only = req
                .query
                .get("name_only")
                .map(|v| matches!(v.as_str(), "1" | "true"))
                .unwrap_or(false);
            let regex_mode = req
                .query
                .get("regex")
                .map(|v| matches!(v.as_str(), "1" | "true"))
                .unwrap_or(false);
            let semantic_rerank = req
                .query
                .get("semantic")
                .map(|v| matches!(v.as_str(), "1" | "true"))
                .unwrap_or(false);
            let sort_by = req
                .query
                .get("sort")
                .map(|s| SortOrder::from_label(s))
                .unwrap_or_default();
            let filter = SearchFilter {
                ext_group,
                ext,
                path_contains,
                min_mtime,
                min_width,
                min_height,
                name_only,
                regex_mode,
                semantic_rerank,
                sort_by,
                ..SearchFilter::default()
            };

            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.search_filtered(q, limit, offset, &filter) {
                Ok(res) => {
                    let _ = guard.record_query_history(q);
                    (200, json!(res))
                }
                Err(SearchError::BadQuery(err)) => (400, error_body("bad_query", &err.to_string())),
                Err(SearchError::Storage(err)) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/file") => {
            let Some(id_raw) = req.query.get("id") else {
                return (400, error_body("bad_query", "missing query parameter id"));
            };
            let Ok(id) = id_raw.parse::<i64>() else {
                return (400, error_body("bad_query", "id must be an integer"));
            };
            let max_bytes: usize = req
                .query
                .get("max_bytes")
                .and_then(|s| s.parse::<usize>().ok())
                .map(|v| v.clamp(1024, DEFAULT_PREVIEW_BYTES))
                .unwrap_or(DEFAULT_PREVIEW_BYTES);

            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.read_file_preview(id, max_bytes) {
                Ok(Some((path, text))) => (
                    200,
                    json!({
                        "id": id,
                        "path": path,
                        "text": text
                    }),
                ),
                Ok(None) => (404, error_body("not_found", "file id not found")),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/history") => {
            let limit = req
                .query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(20);
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.recent_queries(limit) {
                Ok(list) => (200, json!({ "history": list })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("GET", "/api/config") => {
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.export_config_json().and_then(|raw| {
                serde_json::from_str::<Value>(&raw).map_err(|e| {
                    AppError::with_source(ErrorKind::Internal, "reparse config json", e)
                })
            }) {
                Ok(v) => (200, v),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("POST", "/api/optimize") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.optimize() {
                Ok(rep) => (200, json!(rep)),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("POST", "/api/config") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            let raw = String::from_utf8_lossy(&req.body);
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.import_config_json(&raw) {
                Ok(()) => (200, json!({ "ok": true })),
                Err(err) => (400, error_body("bad_query", &err.to_string())),
            }
        }
        ("POST", "/api/roots/remove") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            #[derive(Deserialize)]
            struct RootPayload {
                path: String,
            }
            let payload: RootPayload = match serde_json::from_slice::<RootPayload>(&req.body) {
                Ok(p) if !p.path.trim().is_empty() => p,
                _ => return (400, error_body("bad_query", "invalid JSON or missing path")),
            };
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.remove_root(&payload.path) {
                Ok(removed) => (200, json!({ "ok": true, "removed_files": removed })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("POST", "/api/reset") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            match guard.reset_index() {
                Ok(()) => (200, json!({ "ok": true })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("POST", "/mcp") => handle_mcp_jsonrpc(&req.body, store),
        ("GET", "/mcp") => (
            200,
            json!({
                "name": "wispseek",
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": "jsonrpc-2.0",
                "transport": "loopback-http",
                "tools": ["search", "status", "read_file"]
            }),
        ),
        ("POST", "/api/roots") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            #[derive(Deserialize)]
            struct RootPayload {
                path: String,
            }
            let payload: RootPayload = match serde_json::from_slice::<RootPayload>(&req.body) {
                Ok(p) if !p.path.trim().is_empty() => p,
                _ => return (400, error_body("bad_query", "invalid JSON or missing path")),
            };
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            if let Err(err) = guard.add_root(&payload.path) {
                return (500, error_body("internal", &err.to_string()));
            }
            match guard.roots() {
                Ok(roots) => {
                    let list: Vec<String> = roots
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    (200, json!({ "ok": true, "roots": list }))
                }
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        ("POST", "/api/index") => {
            if !is_authorized(req, token) {
                return (
                    403,
                    error_body("bad_token", "missing or invalid X-WispSeek-Token"),
                );
            }
            #[derive(Deserialize, Default)]
            struct IndexPayload {
                roots: Option<Vec<String>>,
            }
            let payload: IndexPayload = if req.body.is_empty() {
                IndexPayload::default()
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(p) => p,
                    Err(_) => return (400, error_body("bad_query", "invalid JSON body")),
                }
            };
            let mut guard = match store.lock() {
                Ok(g) => g,
                Err(_) => return (500, error_body("internal", "store lock poisoned")),
            };
            if let Some(roots) = payload.roots {
                for r in roots {
                    if let Err(err) = guard.add_root(&r) {
                        return (500, error_body("internal", &err.to_string()));
                    }
                }
            }
            match guard.scan() {
                Ok(stats) => (200, json!({ "ok": true, "stats": stats })),
                Err(err) => (500, error_body("internal", &err.to_string())),
            }
        }
        _ => (404, error_body("not_found", "endpoint not found")),
    }
}

fn handle_mcp_jsonrpc(body: &[u8], store: &Arc<Mutex<Store>>) -> (u16, Value) {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return (
                400,
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "Parse error" }
                }),
            )
        }
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => (
            200,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "serverInfo": { "name": "wispseek", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "tools": {} }
                }
            }),
        ),
        "tools/list" => (
            200,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        {
                            "name": "search",
                            "description": "Search local indexed documents using boolean, phrase, and Chinese queries.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "query": { "type": "string" },
                                    "limit": { "type": "integer" },
                                    "ext_group": { "type": "string" }
                                },
                                "required": ["query"]
                            }
                        },
                        {
                            "name": "status",
                            "description": "Inspect local WispSeek index statistics and configured roots.",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "read_file",
                            "description": "Read a preview slice of an indexed file by ID.",
                            "inputSchema": {
                                "type": "object",
                                "properties": { "id": { "type": "integer" } },
                                "required": ["id"]
                            }
                        }
                    ]
                }
            }),
        ),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let guard = match store.lock() {
                Ok(g) => g,
                Err(_) => {
                    return (
                        500,
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32603, "message": "store lock poisoned" }
                        }),
                    )
                }
            };
            let result_val = match tool_name {
                "status" => match guard.status() {
                    Ok(st) => json!(st),
                    Err(e) => json!({ "error": e.to_string() }),
                },
                "search" => {
                    let q = args.get("query").and_then(Value::as_str).unwrap_or("");
                    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
                    let ext_group = args
                        .get("ext_group")
                        .and_then(Value::as_str)
                        .map(String::from);
                    match guard.search_filtered(
                        q,
                        limit,
                        0,
                        &SearchFilter {
                            ext_group,
                            ..SearchFilter::default()
                        },
                    ) {
                        Ok(res) => json!(res),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                "read_file" => {
                    let fid = args.get("id").and_then(Value::as_i64).unwrap_or(0);
                    match guard.read_file_preview(fid, 64 * 1024) {
                        Ok(Some((path, text))) => json!({ "id": fid, "path": path, "text": text }),
                        Ok(None) => json!({ "error": "not_found" }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                _ => {
                    return (
                        200,
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32601, "message": format!("unknown tool {tool_name}") }
                        }),
                    )
                }
            };
            let text = serde_json::to_string_pretty(&result_val).unwrap_or_default();
            (
                200,
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }]
                    }
                }),
            )
        }
        _ => (
            200,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            }),
        ),
    }
}

fn is_authorized(req: &HttpRequest, expected_token: &str) -> bool {
    req.headers
        .get("x-wispseek-token")
        .map(|actual| constant_time_eq(actual.as_bytes(), expected_token.as_bytes()))
        .unwrap_or(false)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn error_body(code: &str, message: &str) -> Value {
    json!({
        "error": {
            "code": code,
            "message": message
        }
    })
}

fn write_json(stream: &mut TcpStream, status: u16, payload: &Value) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

fn parse_query_string(qs: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        };
        map.insert(k, v);
    }
    map
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "wispseek-api-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn send_http(addr: SocketAddr, raw_req: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(addr).expect("connect loopback");
        stream.write_all(raw_req.as_bytes()).expect("write req");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read resp");
        let (head, body) = resp.split_once("\r\n\r\n").expect("split http");
        let status: u16 = head
            .lines()
            .next()
            .expect("status line")
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("parse code");
        let json_val: Value = serde_json::from_str(body).expect("parse json");
        (status, json_val)
    }

    #[test]
    fn api_enforces_loopback_token_auth_and_serves_search_and_file() {
        let root = make_temp_dir("root");
        let db_dir = make_temp_dir("db");
        fs::write(root.join("note.txt"), "rust alpha 机器学习引擎").expect("write");

        let db_path = db_dir.join("api.db");
        let store = Arc::new(Mutex::new(Store::open(&db_path).expect("open")));
        let srv = ApiServer::start(Arc::clone(&store), 0).expect("start server");

        assert!(srv.addr().ip().is_loopback());
        let token_file = srv.token_path().expect("token path");
        assert_eq!(
            fs::read_to_string(token_file).expect("read token"),
            srv.token()
        );

        // 1. POST without token -> 403 bad_token
        let body = format!(r#"{{"path":{}}}"#, serde_json::to_string(&root).unwrap());
        let req_unauth = format!(
            "POST /api/roots HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let (code, val) = send_http(srv.addr(), &req_unauth);
        assert_eq!(code, 403);
        assert_eq!(val["error"]["code"], "bad_token");

        // 2. POST /api/index with valid token -> 200
        let idx_body = format!(r#"{{"roots":[{}]}}"#, serde_json::to_string(&root).unwrap());
        let req_index = format!(
            "POST /api/index HTTP/1.1\r\nHost: 127.0.0.1\r\nX-WispSeek-Token: {}\r\nContent-Length: {}\r\n\r\n{}",
            srv.token(),
            idx_body.len(),
            idx_body
        );
        let (code, val) = send_http(srv.addr(), &req_index);
        assert_eq!(code, 200);
        assert_eq!(val["stats"]["indexed"], 1);

        // 3. GET /api/search with percent-encoded Chinese query "学习"
        let (code, val) = send_http(
            srv.addr(),
            "GET /api/search?q=%E5%AD%A6%E4%B9%A0&limit=10 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert_eq!(code, 200);
        assert_eq!(val["total"], 1);
        let hit_id = val["hits"][0]["id"].as_i64().expect("hit id");

        // 4. GET /api/file?id= -> returns preview text
        let (code, val) = send_http(
            srv.addr(),
            &format!("GET /api/file?id={hit_id} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert_eq!(code, 200);
        assert!(val["text"].as_str().unwrap().contains("机器学习"));

        // 5. Bad query -> 400 bad_query
        let (code, val) = send_http(
            srv.addr(),
            "GET /api/search?q=%22unclosed HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert_eq!(code, 400);
        assert_eq!(val["error"]["code"], "bad_query");

        // 6. MCP JSON-RPC 2.0 tools/list + tools/call search
        let mcp_body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search","arguments":{"query":"学习"}}}"#;
        let mcp_req = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
            mcp_body.len(),
            mcp_body
        );
        let (code, val) = send_http(srv.addr(), &mcp_req);
        assert_eq!(code, 200);
        assert!(val["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("note.txt"));

        // 7. GET /api/history records previous search
        let (code, val) = send_http(
            srv.addr(),
            "GET /api/history HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert_eq!(code, 200);
        assert!(!val["history"].as_array().unwrap().is_empty());

        srv.stop();
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }
}
