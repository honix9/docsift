//! Optional, strictly loopback-only Hybrid BM25 + Local Embedding semantic reranker (RRF).
//!
//! Connects ONLY to local services (`127.0.0.1` / `localhost` / `[::1]`) such as Ollama
//! (`/api/embed`) or `llama.cpp` (`/v1/embeddings`) using stdlib HTTP/1.1 with zero extra
//! dependencies and zero outbound internet access.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::index::SearchHit;

/// Default local embedding timeout so unresponsive local servers never stall search UX.
const RERANK_TIMEOUT: Duration = Duration::from_secs(3);

/// Maximum number of top BM25 hits reranked per query to keep latency crisp.
const MAX_RERANK_CANDIDATES: usize = 30;

/// Configuration for optional local semantic reranking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticConfig {
    /// Local loopback base URL (e.g. `http://127.0.0.1:11434` for Ollama or `http://127.0.0.1:8080/v1/embeddings`).
    pub endpoint: String,
    /// Embedding model name (e.g. `bge-m3`, `nomic-embed-text`).
    pub model: String,
}

/// Validates that `url` targets strictly a loopback host (`127.0.0.1`, `localhost`, or `[::1]`)
/// and extracts `(host_header, socket_addr, request_path)`.
pub fn parse_loopback_endpoint(url: &str) -> Result<(String, SocketAddr, String), String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| "semantic endpoint must use http:// on loopback".to_string())?;
    let (authority, raw_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/api/embed"),
    };
    let req_path = if raw_path.is_empty() || raw_path == "/" {
        "/api/embed".to_string()
    } else {
        raw_path.to_string()
    };

    let (host, port): (&str, u16) = if let Some(inner) = authority.strip_prefix('[') {
        let end = inner
            .find(']')
            .ok_or_else(|| "invalid IPv6 host in semantic endpoint".to_string())?;
        let h = &inner[..end];
        let after = &inner[end + 1..];
        let p = after
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(11434);
        (h, p)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| "invalid port in semantic endpoint".to_string())?;
        (h, p)
    } else {
        (authority, 11434)
    };

    let low_host = host.to_ascii_lowercase();
    if !matches!(low_host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return Err(format!(
            "refused non-loopback semantic endpoint '{host}': WispSeek allows strictly local 127.0.0.1/localhost/::1"
        ));
    }

    let addr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| format!("resolve loopback endpoint failed: {e}"))?
        .find(|a| a.ip().is_loopback())
        .ok_or_else(|| "resolved address is not loopback".to_string())?;

    Ok((authority.to_string(), addr, req_path))
}

/// Computes cosine similarity between two equal-length float vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f64::EPSILON {
        0.0
    } else {
        (dot / denom) as f32
    }
}

/// Normalizes a float vector in-place to unit L2 norm so dot product equals cosine similarity.
pub fn l2_normalize(v: &mut [f32]) {
    let norm_sq: f64 = v.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    let norm = norm_sq.sqrt();
    if norm > f64::EPSILON {
        let inv = (1.0 / norm) as f32;
        for x in v.iter_mut() {
            *x *= inv;
        }
    }
}

/// Serializes an `f32` vector into compact little-endian bytes for SQLite `BLOB` persistence.
pub fn encode_f32_le(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// Computes zero-allocation dot product between an L2-normalized query vector and a stored
/// little-endian `f32` BLOB from SQLite (`doc_vectors.vec`).
pub fn dot_product_f32_bytes(query_norm: &[f32], blob: &[u8]) -> f32 {
    if query_norm.is_empty() || blob.len() != query_norm.len() * 4 {
        return 0.0;
    }
    let mut acc = 0.0f64;
    let (chunks, _) = blob.as_chunks::<4>();
    for (&q, &chunk) in query_norm.iter().zip(chunks) {
        let val = f32::from_le_bytes(chunk);
        acc += f64::from(q) * f64::from(val);
    }
    acc as f32
}

/// Embeds one or more text strings via a strictly loopback-only local embedding server
/// (Ollama `/api/embed` or OpenAI-compatible `/v1/embeddings`).
pub fn embed_texts_with_timeout(
    inputs: &[String],
    cfg: &SemanticConfig,
    timeout: Duration,
) -> Result<Vec<Vec<f32>>, String> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let (host_header, addr, req_path) = parse_loopback_endpoint(&cfg.endpoint)?;
    let payload = json!({
        "model": cfg.model,
        "input": inputs,
    })
    .to_string();

    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("connect local semantic server failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let http_req = format!(
        "POST {req_path} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {payload}",
        payload.len()
    );
    stream
        .write_all(http_req.as_bytes())
        .map_err(|e| format!("send semantic request failed: {e}"))?;

    let mut raw_resp = Vec::new();
    stream
        .take(16 * 1024 * 1024)
        .read_to_end(&mut raw_resp)
        .map_err(|e| format!("read semantic response failed: {e}"))?;

    let body = extract_http_body(&raw_resp)?;
    let parsed: Value =
        serde_json::from_slice(body).map_err(|e| format!("invalid semantic JSON: {e}"))?;
    let vectors = extract_embedding_vectors(&parsed)?;
    if vectors.len() != inputs.len() {
        return Err(format!(
            "semantic server returned {} vectors, expected {}",
            vectors.len(),
            inputs.len()
        ));
    }
    Ok(vectors)
}

/// Embeds texts using the default interactive timeout (3s).
pub fn embed_texts(inputs: &[String], cfg: &SemanticConfig) -> Result<Vec<Vec<f32>>, String> {
    embed_texts_with_timeout(inputs, cfg, RERANK_TIMEOUT)
}

/// Probes a strictly loopback-only local embedding server (Ollama `/api/tags` or OpenAI
/// `/v1/models`) and returns the list of discovered local model names.
pub fn probe_local_endpoint(url: &str) -> Result<Vec<String>, String> {
    let (host_header, addr, _req_path) = parse_loopback_endpoint(url)?;
    for probe_path in ["/api/tags", "/v1/models"] {
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
            return Err(format!(
                "无法连接本地服务 {host_header}（请确认 Ollama / llama.cpp 已启动）"
            ));
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let req = format!(
            "GET {probe_path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(req.as_bytes()).is_err() {
            continue;
        }
        let mut raw = Vec::new();
        if stream.take(2 * 1024 * 1024).read_to_end(&mut raw).is_err() {
            continue;
        }
        let Ok(body) = extract_http_body(&raw) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<Value>(body) else {
            continue;
        };
        let mut models = Vec::new();
        if let Some(arr) = val.get("models").and_then(Value::as_array) {
            for m in arr {
                if let Some(name) = m.get("name").and_then(Value::as_str) {
                    models.push(name.to_string());
                }
            }
            return Ok(models);
        }
        if let Some(arr) = val.get("data").and_then(Value::as_array) {
            for m in arr {
                if let Some(id) = m.get("id").and_then(Value::as_str) {
                    models.push(id.to_string());
                }
            }
            return Ok(models);
        }
    }
    Ok(Vec::new())
}

/// Reranks top BM25 `hits` using Reciprocal Rank Fusion (RRF) over embeddings returned by a
/// local loopback Ollama (`/api/embed`) or OpenAI-compatible (`/v1/embeddings`) server.
///
/// Returns `Ok(reranked)` on success or `Err(reason)` if the local endpoint is unreachable or invalid.
pub fn rerank_hits_rrf(
    query: &str,
    hits: &[SearchHit],
    cfg: &SemanticConfig,
) -> Result<Vec<SearchHit>, String> {
    if hits.len() <= 1 {
        return Ok(hits.to_vec());
    }

    let rerank_n = hits.len().min(MAX_RERANK_CANDIDATES);
    let mut inputs: Vec<String> = Vec::with_capacity(rerank_n + 1);
    inputs.push(query.trim().to_string());
    for h in &hits[..rerank_n] {
        let fname = std::path::Path::new(&h.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&h.path);
        let snip: String = h.snippet.chars().take(300).collect();
        inputs.push(format!("{fname}\n{snip}"));
    }

    let vectors = embed_texts(&inputs, cfg)?;

    let q_vec = &vectors[0];
    let mut sem_scores: Vec<(usize, f32)> = (0..rerank_n)
        .map(|idx| (idx, cosine_similarity(q_vec, &vectors[idx + 1])))
        .collect();
    sem_scores.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut sem_rank = vec![0usize; rerank_n];
    for (rank, &(orig_idx, _)) in sem_scores.iter().enumerate() {
        sem_rank[orig_idx] = rank;
    }

    const RRF_K: f64 = 60.0;
    let mut fused: Vec<(usize, f64)> = (0..rerank_n)
        .map(|bm25_rank| {
            let rrf = 1.0 / (RRF_K + (bm25_rank + 1) as f64)
                + 1.0 / (RRF_K + (sem_rank[bm25_rank] + 1) as f64);
            (bm25_rank, rrf)
        })
        .collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut out = Vec::with_capacity(hits.len());
    for (orig_idx, rrf_score) in fused {
        let mut h = hits[orig_idx].clone();
        h.score = -rrf_score;
        out.push(h);
    }
    out.extend_from_slice(&hits[rerank_n..]);
    Ok(out)
}

fn extract_http_body(raw: &[u8]) -> Result<&[u8], String> {
    let sep = b"\r\n\r\n";
    let pos = raw
        .windows(sep.len())
        .position(|w| w == sep)
        .ok_or_else(|| "malformed HTTP response from semantic server".to_string())?;
    let headers = String::from_utf8_lossy(&raw[..pos]);
    let status_ok = headers
        .lines()
        .next()
        .map(|l| l.contains(" 200 "))
        .unwrap_or(false);
    if !status_ok {
        return Err(format!(
            "semantic server returned non-200 status: {}",
            headers.lines().next().unwrap_or("")
        ));
    }
    Ok(&raw[pos + sep.len()..])
}

fn extract_embedding_vectors(val: &Value) -> Result<Vec<Vec<f32>>, String> {
    // Ollama /api/embed format: { "embeddings": [[...], [...]] }
    if let Some(arr) = val.get("embeddings").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let nums = item
                .as_array()
                .ok_or_else(|| "invalid Ollama embedding array".to_string())?;
            out.push(
                nums.iter()
                    .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                    .collect(),
            );
        }
        return Ok(out);
    }
    // OpenAI / llama.cpp /v1/embeddings format: { "data": [{ "embedding": [...] }, ...] }
    if let Some(arr) = val.get("data").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let nums = item
                .get("embedding")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalid OpenAI embedding item".to_string())?;
            out.push(
                nums.iter()
                    .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                    .collect(),
            );
        }
        return Ok(out);
    }
    Err("unrecognized embedding response schema".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn rejects_non_loopback_endpoints_for_privacy() {
        assert!(parse_loopback_endpoint("http://example.com:11434/api/embed").is_err());
        assert!(parse_loopback_endpoint("http://192.168.1.10:11434/api/embed").is_err());
        assert!(parse_loopback_endpoint("https://127.0.0.1:11434/api/embed").is_err());
        assert!(parse_loopback_endpoint("http://127.0.0.1:11434").is_ok());
        assert!(parse_loopback_endpoint("http://localhost:8080/v1/embeddings").is_ok());
    }

    #[test]
    fn reranks_hits_via_local_loopback_embedding_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        let port = listener.local_addr().expect("addr").port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                // Query vec = [1.0, 0.0]; doc0 = [0.0, 1.0] (low); doc1 = [0.99, 0.01] (high)
                let body = json!({
                    "embeddings": [
                        [1.0, 0.0],
                        [0.0, 1.0],
                        [0.99, 0.01]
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

        let hits = vec![
            SearchHit {
                id: 1,
                path: "a.txt".to_string(),
                size: 100,
                mtime: 10.0,
                score: -2.0,
                snippet: "unrelated keyword mention".to_string(),
                width: None,
                height: None,
                taken_at: None,
            },
            SearchHit {
                id: 2,
                path: "b.txt".to_string(),
                size: 100,
                mtime: 10.0,
                score: -1.5,
                snippet: "highly relevant semantic concept".to_string(),
                width: None,
                height: None,
                taken_at: None,
            },
        ];
        let cfg = SemanticConfig {
            endpoint: format!("http://127.0.0.1:{port}/api/embed"),
            model: "mock-embed".to_string(),
        };
        let reranked = rerank_hits_rrf("semantic concept", &hits, &cfg).expect("rerank");
        assert_eq!(reranked.len(), 2);
        let _ = handle.join();
    }
}
