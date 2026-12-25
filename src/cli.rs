//! Command-line dispatcher for `wispseek`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::api::ApiServer;
use crate::extractor::{extract_text_file, is_text_like, DEFAULT_MAX_BYTES};
use crate::index::{SearchError, SearchFilter, SortOrder, Store};
use crate::scanner::{scan_roots, ScanConfig};
use crate::tokenizer::{highlight_regex_span, highlight_span};
use crate::watcher::{WatchConfig, WatchHandle};

/// Returns the top-level CLI usage text listing available subcommands.
pub const fn usage_text() -> &'static str {
    concat!(
        "wispseek - lightweight, low-memory local full-text search engine\n\n",
        "Usage:\n",
        "  wispseek <command> [flags]\n\n",
        "Commands:\n",
        "  scan     Walk roots and report discovered files (supports --dry-run)\n",
        "  index    Scan configured roots and update the local search index\n",
        "  search   Execute boolean and phrase queries against the index\n",
        "  status   Show index database counts and configured roots\n",
        "  config   Export or import readable JSON configuration (roots/exclusions/settings)\n",
        "  reset    One-click clear of all indexed entries while keeping settings\n",
        "  optimize Compact FTS5 inverted index segments and VACUUM SQLite database\n",
        "  embed    Build or refresh persistent local document vectors (loopback server)\n",
        "  diff     Cross-format document diff (e.g. .docx vs .pdf, .wps vs .md)\n",
        "  update   Check domestic mirror / GitHub Releases for updates (HTTPS + Ed25519)\n",
        "  sign     Sign or inspect Ed25519 release signature for SHA256SUMS.txt\n",
        "  doctor   Run self-diagnostics on runtime capabilities and SQLite index health\n",
        "  direct   Zero-write streaming text search over a directory (no index DB)\n",
        "  bench    Generate synthetic corpus and benchmark write/query latency\n",
        "  serve    Start the loopback-only HTTP API service (127.0.0.1)\n",
        "  mcp      Start the offline MCP (Model Context Protocol) JSON-RPC server over stdio\n\n",
        "Flags:\n",
        "  -h, --help      Show this help message\n",
        "  -V, --version   Show WispSeek version\n",
    )
}

/// Dispatches CLI arguments and returns a POSIX-style process exit code.
pub fn run<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let Some(first) = args.first() else {
        let _ = stdout.write_all(usage_text().as_bytes());
        return 0;
    };

    match first.as_ref() {
        "-h" | "--help" | "help" => {
            let _ = stdout.write_all(usage_text().as_bytes());
            0
        }
        "-V" | "--version" | "version" => {
            let _ = writeln!(stdout, "WispSeek {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "--extract-worker" => crate::subproc::run_worker_stdio(),
        "--extract-worker-batch" => crate::subproc::run_worker_batch_stdio(),
        "scan" => run_scan(&args[1..], stdout, stderr),
        "index" => run_index(&args[1..], stdout, stderr),
        "search" => run_search(&args[1..], stdout, stderr),
        "status" => run_status(&args[1..], stdout, stderr),
        "config" => run_config(&args[1..], stdout, stderr),
        "reset" => run_reset(&args[1..], stdout, stderr),
        "optimize" => run_optimize(&args[1..], stdout, stderr),
        "embed" => run_embed(&args[1..], stdout, stderr),
        "diff" => run_diff(&args[1..], stdout, stderr),
        "update" => run_update(&args[1..], stdout, stderr),
        "sign" => run_sign(&args[1..], stdout, stderr),
        "doctor" => run_doctor(&args[1..], stdout, stderr),
        "direct" => run_direct(&args[1..], stdout, stderr),
        "bench" => run_bench(&args[1..], stdout, stderr),
        "serve" => run_serve(&args[1..], stdout, stderr),
        "mcp" => run_mcp(&args[1..], stderr),
        unknown => {
            let _ = writeln!(stderr, "unknown command \"{unknown}\"\n");
            let _ = stderr.write_all(usage_text().as_bytes());
            2
        }
    }
}

fn run_diff<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut as_json = false;
    let mut as_markdown = false;
    let mut exact_ws = false;
    let mut en = false;

    for a in args {
        match a.as_ref() {
            "-h" | "--help" => {
                let _ = writeln!(
                    stdout,
                    "Usage: wispseek diff <left_file> <right_file> [--json] [--markdown] [--exact-ws] [--en]\n\
                     Compares two documents across any supported formats (.docx/.wps/.pdf/.ofd/.xlsx/.md/.txt...)."
                );
                return 0;
            }
            "--json" => as_json = true,
            "--markdown" | "--md" => as_markdown = true,
            "--exact-ws" => exact_ws = true,
            "--en" => en = true,
            other if !other.starts_with('-') => paths.push(PathBuf::from(other)),
            other => {
                let _ = writeln!(stderr, "unknown flag for diff: {other}");
                return 2;
            }
        }
    }

    if paths.len() != 2 {
        let _ = writeln!(
            stderr,
            "diff requires exactly two file paths: wispseek diff <left_file> <right_file>"
        );
        return 2;
    }

    let opts = crate::diff::DiffOptions {
        ignore_whitespace: !exact_ws,
        ignore_blank_lines: !exact_ws,
        context_lines: 3,
    };

    match crate::diff::diff_files(&paths[0], &paths[1], None, opts) {
        Ok(report) => {
            if as_json {
                let _ = writeln!(
                    stdout,
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
            } else if as_markdown {
                let _ = stdout.write_all(report.to_markdown(en).as_bytes());
            } else {
                let _ = writeln!(
                    stdout,
                    "WispSeek Diff: {} [{}] <-> {} [{}]",
                    report.left.file_name,
                    report.left.format_label,
                    report.right.file_name,
                    report.right.format_label
                );
                let _ = writeln!(
                    stdout,
                    "Similarity: {:.1}% | {} hunks | +{} added | -{} removed | ~{} modified | {} unchanged",
                    report.stats.similarity_pct,
                    report.stats.hunk_count,
                    report.stats.added_lines,
                    report.stats.removed_lines,
                    report.stats.changed_lines,
                    report.stats.unchanged_lines
                );
                if report.is_identical() {
                    let _ = writeln!(stdout, "(No differences found)");
                } else {
                    for item in report.visible_items(true, opts.context_lines) {
                        match item {
                            crate::diff::DisplayItem::Folded { hidden_lines, .. } => {
                                let _ = writeln!(
                                    stdout,
                                    "... ({hidden_lines} unchanged lines folded) ..."
                                );
                            }
                            crate::diff::DisplayItem::Row(idx) => {
                                let row = &report.rows[idx];
                                match row.kind {
                                    crate::diff::DiffRowKind::Equal => {
                                        let _ = writeln!(stdout, "  {}", row.left_text);
                                    }
                                    crate::diff::DiffRowKind::Removed => {
                                        let _ = writeln!(stdout, "- {}", row.left_text);
                                    }
                                    crate::diff::DiffRowKind::Added => {
                                        let _ = writeln!(stdout, "+ {}", row.right_text);
                                    }
                                    crate::diff::DiffRowKind::Changed => {
                                        let _ = writeln!(stdout, "- {}", row.left_text);
                                        let _ = writeln!(stdout, "+ {}", row.right_text);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "diff failed: {err}");
            1
        }
    }
}

fn run_sign<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut key_file: Option<PathBuf> = None;
    let mut pubkey_only = false;
    let mut verify_mode = false;
    let mut out_file: Option<PathBuf> = None;
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "-h" | "--help" => {
                let _ = writeln!(
                    stdout,
                    "Usage:\n  wispseek sign --pubkey <key_file>\n  wispseek sign --key <key_file> <input_file> [--out <sig_file>]\n  wispseek sign --verify <input_file> <sig_file>"
                );
                return 0;
            }
            "--pubkey" if i + 1 < args.len() => {
                pubkey_only = true;
                key_file = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--key" if i + 1 < args.len() => {
                key_file = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_file = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--verify" => {
                verify_mode = true;
                i += 1;
            }
            other if !other.starts_with('-') => {
                positional.push(PathBuf::from(other));
                i += 1;
            }
            other => {
                let _ = writeln!(stderr, "unknown flag for sign: {other}");
                return 2;
            }
        }
    }

    if pubkey_only {
        let Some(kf) = key_file else {
            let _ = writeln!(stderr, "--pubkey requires <key_file>");
            return 2;
        };
        return match crate::updater::read_pubkey_from_key_file(&kf) {
            Ok((bytes, hex)) => {
                let arr: Vec<String> = bytes.iter().map(|b| format!("0x{b:02x}")).collect();
                let _ = writeln!(stdout, "PUBKEY_HEX={hex}");
                let _ = writeln!(stdout, "PUBKEY_RUST=[{}]", arr.join(", "));
                0
            }
            Err(e) => {
                let _ = writeln!(stderr, "{e}");
                1
            }
        };
    }

    if verify_mode {
        if positional.len() != 2 {
            let _ = writeln!(
                stderr,
                "Usage: wispseek sign --verify <input_file> <sig_file>"
            );
            return 2;
        }
        return match crate::updater::verify_file_signature(
            &positional[0],
            &positional[1],
            &crate::updater::RELEASE_VERIFY_PUBKEY,
        ) {
            Ok(()) => {
                let _ = writeln!(stdout, "Ed25519 signature OK");
                0
            }
            Err(e) => {
                let _ = writeln!(stderr, "signature verification failed: {e}");
                1
            }
        };
    }

    let Some(kf) = key_file else {
        let _ = writeln!(stderr, "sign requires --key <key_file> <input_file>");
        return 2;
    };
    let Some(input) = positional.first() else {
        let _ = writeln!(stderr, "sign requires <input_file>");
        return 2;
    };
    let sig_out = out_file.unwrap_or_else(|| PathBuf::from(format!("{}.sig", input.display())));
    match crate::updater::sign_file_with_key_file(&kf, input, &sig_out) {
        Ok(sig_hex) => {
            let _ = writeln!(
                stdout,
                "Signed {} -> {}",
                input.display(),
                sig_out.display()
            );
            let _ = writeln!(stdout, "SIG={sig_hex}");
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "sign failed: {e}");
            1
        }
    }
}

fn run_update<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut as_json = false;
    let mut source_pref = crate::updater::UpdateSourcePref::Auto;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "-h" | "--help" => {
                let _ = writeln!(
                    stdout,
                    "Usage: wispseek update [--check] [--source auto|gitcode|github] [--json]\nChecks GitCode CN mirror (Ed25519 signed) with GitHub fallback for updates matching this edition."
                );
                return 0;
            }
            "--check" => i += 1,
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--source" if i + 1 < args.len() => {
                source_pref = crate::updater::UpdateSourcePref::parse(Some(args[i + 1].as_ref()));
                i += 2;
            }
            other => {
                let _ = writeln!(stderr, "unknown flag for update: {other}");
                return 2;
            }
        }
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let current = env!("CARGO_PKG_VERSION");
    match crate::updater::check_for_update_with_source(current, &exe_dir, source_pref) {
        Ok(crate::updater::UpdateCheckOutcome::UpToDate { current, latest }) => {
            if as_json {
                let _ = writeln!(
                    stdout,
                    "{{\"status\":\"up_to_date\",\"current\":\"{current}\",\"latest\":\"{latest}\",\"source\":\"{}\"}}",
                    source_pref.as_setting()
                );
            } else {
                let _ = writeln!(
                    stdout,
                    "WispSeek v{current} is already up to date (latest: v{latest})."
                );
            }
            0
        }
        Ok(crate::updater::UpdateCheckOutcome::UpdateAvailable(info)) => {
            if as_json {
                let val = serde_json::json!({
                    "status": "update_available",
                    "current": current,
                    "latest": info.version,
                    "asset": info.asset_name,
                    "size": info.asset_size,
                    "source": format!("{:?}", info.source),
                    "signed": info.sha256sums_sig_url.is_some(),
                    "url": info.html_url,
                });
                let _ = writeln!(stdout, "{val}");
            } else {
                let _ = writeln!(
                    stdout,
                    "Update available ({:?}): v{current} -> v{} ({}, {} bytes)\n{}",
                    info.source, info.version, info.asset_name, info.asset_size, info.html_url
                );
            }
            0
        }
        Err(e) => {
            let _ = writeln!(stderr, "update check failed: {e}");
            1
        }
    }
}

fn run_embed<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db = if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("WispSeek").join("index.db")
    } else {
        PathBuf::from("wispseek.db")
    };
    let mut endpoint_opt: Option<String> = None;
    let mut model_opt: Option<String> = None;
    let mut max_docs: usize = 2000;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db = PathBuf::from(args[i + 1].as_ref());
                i += 2;
            }
            "--endpoint" if i + 1 < args.len() => {
                endpoint_opt = Some(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--model" if i + 1 < args.len() => {
                model_opt = Some(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--limit" if i + 1 < args.len() => {
                max_docs = args[i + 1].as_ref().parse::<usize>().unwrap_or(2000);
                i += 2;
            }
            _ => i += 1,
        }
    }

    let mut store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "open db failed: {err}");
            return 1;
        }
    };
    if let Some(ref ep) = endpoint_opt {
        let mdl = model_opt.as_deref().unwrap_or("bge-m3");
        if let Err(err) = store.set_semantic_config(ep, mdl) {
            let _ = writeln!(stderr, "invalid loopback semantic config: {err}");
            return 2;
        }
    }
    let Some(cfg) = store.semantic_config() else {
        let _ = writeln!(
            stderr,
            "no local semantic endpoint configured; pass --endpoint http://127.0.0.1:11434 --model bge-m3"
        );
        return 2;
    };

    match store.build_vectors(&cfg, max_docs, None, None) {
        Ok(stats) => {
            let _ = writeln!(
                stdout,
                "{}",
                serde_json::to_string_pretty(&stats).unwrap_or_default()
            );
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "build vectors failed: {err}");
            1
        }
    }
}

fn run_scan<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut cfg = ScanConfig::default();
    let mut dry_run = false;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--dry-run" => {
                dry_run = true;
                i += 1;
            }
            "--roots" => {
                i += 1;
                while i < args.len() && !args[i].as_ref().starts_with("--") {
                    roots.push(PathBuf::from(args[i].as_ref()));
                    i += 1;
                }
            }
            "--exclude-dir" if i + 1 < args.len() => {
                cfg.exclude_dir(args[i + 1].as_ref());
                i += 2;
            }
            "--exclude-ext" if i + 1 < args.len() => {
                cfg.exclude_ext(args[i + 1].as_ref());
                i += 2;
            }
            other if !other.starts_with('-') => {
                roots.push(PathBuf::from(other));
                i += 1;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for scan: {unknown}");
                return 2;
            }
        }
    }

    if roots.is_empty() {
        let _ = writeln!(stderr, "scan requires at least one root path");
        return 2;
    }

    let out = scan_roots(&roots, &cfg);
    let _ = writeln!(
        stdout,
        "dry_run={} files={} excluded={} symlinks_skipped={} issues={}",
        dry_run,
        out.files.len(),
        out.excluded,
        out.symlinks_skipped,
        out.issues.len()
    );
    0
}

fn run_index<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut exclude_dirs: Vec<String> = Vec::new();
    let mut exclude_exts: Vec<String> = Vec::new();
    let mut fast_hash = false;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--roots" => {
                i += 1;
                while i < args.len() && !args[i].as_ref().starts_with("--") {
                    roots.push(PathBuf::from(args[i].as_ref()));
                    i += 1;
                }
            }
            "--exclude-dir" if i + 1 < args.len() => {
                exclude_dirs.push(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--exclude-ext" if i + 1 < args.len() => {
                exclude_exts.push(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--fast-hash" => {
                fast_hash = true;
                i += 1;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown or incomplete flag for index: {unknown}");
                return 2;
            }
        }
    }

    let Some(db) = db_path else {
        let _ = writeln!(stderr, "index requires --db <path>");
        return 2;
    };

    let mut store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };

    if fast_hash {
        store.set_fast_hash(true);
    }
    for dir in exclude_dirs {
        let _ = store.add_exclusion("dir", &dir);
    }
    for ext in exclude_exts {
        let _ = store.add_exclusion("ext", &ext);
    }
    for root in &roots {
        if let Err(err) = store.add_root(root) {
            let _ = writeln!(stderr, "failed to add root {}: {err}", root.display());
            return 1;
        }
    }

    let started = Instant::now();
    let stats = match store.scan() {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "scan failed: {err}");
            return 1;
        }
    };
    let elapsed_secs = started.elapsed().as_secs_f64();
    let status = match store.status() {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "status failed: {err}");
            return 1;
        }
    };

    #[derive(Serialize)]
    struct IndexReport<S, T> {
        seconds: f64,
        stats: S,
        status: T,
    }

    let report = IndexReport {
        seconds: (elapsed_secs * 100.0).round() / 100.0,
        stats,
        status,
    };
    if let Ok(json) = serde_json::to_string_pretty(&report) {
        let _ = writeln!(stdout, "{json}");
    }
    0
}

fn run_search<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut limit: usize = 20;
    let mut offset: usize = 0;
    let mut min_width: Option<u32> = None;
    let mut min_height: Option<u32> = None;
    let mut ext_group: Option<String> = None;
    let mut ext: Option<String> = None;
    let mut path_contains: Option<String> = None;
    let mut min_mtime: Option<f64> = None;
    let mut name_only = false;
    let mut regex_mode = false;
    let mut semantic_rerank = false;
    let mut sort_by = SortOrder::Relevance;
    let mut json_mode = false;
    let mut query_parts: Vec<String> = Vec::new();
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--limit" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<usize>() else {
                    let _ = writeln!(stderr, "invalid --limit value");
                    return 2;
                };
                limit = v;
                i += 2;
            }
            "--offset" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<usize>() else {
                    let _ = writeln!(stderr, "invalid --offset value");
                    return 2;
                };
                offset = v;
                i += 2;
            }
            "--min-width" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<u32>() else {
                    let _ = writeln!(stderr, "invalid --min-width value");
                    return 2;
                };
                min_width = Some(v);
                i += 2;
            }
            "--min-height" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<u32>() else {
                    let _ = writeln!(stderr, "invalid --min-height value");
                    return 2;
                };
                min_height = Some(v);
                i += 2;
            }
            "--ext-group" if i + 1 < args.len() => {
                ext_group = Some(args[i + 1].as_ref().to_lowercase());
                i += 2;
            }
            "--ext" if i + 1 < args.len() => {
                ext = Some(args[i + 1].as_ref().to_lowercase());
                i += 2;
            }
            "--path" if i + 1 < args.len() => {
                path_contains = Some(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--days" if i + 1 < args.len() => {
                if let Ok(days) = args[i + 1].as_ref().parse::<f64>() {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs_f64())
                        .unwrap_or(0.0);
                    min_mtime = Some((now - days * 86_400.0).max(0.0));
                }
                i += 2;
            }
            "--name-only" => {
                name_only = true;
                i += 1;
            }
            "--regex" => {
                regex_mode = true;
                i += 1;
            }
            "--semantic" => {
                semantic_rerank = true;
                i += 1;
            }
            "--sort" if i + 1 < args.len() => {
                sort_by = SortOrder::from_label(args[i + 1].as_ref());
                i += 2;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            other if !other.starts_with("--") => {
                query_parts.push(other.to_string());
                i += 1;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown or incomplete flag for search: {unknown}");
                return 2;
            }
        }
    }

    let Some(db) = db_path else {
        let _ = writeln!(stderr, "search requires --db <path>");
        return 2;
    };
    let query = query_parts.join(" ");

    let store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };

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
    let result = match store.search_filtered(&query, limit, offset, &filter) {
        Ok(r) => r,
        Err(SearchError::BadQuery(err)) => {
            let _ = writeln!(stderr, "query syntax error: {err}");
            return 2;
        }
        Err(SearchError::Storage(err)) => {
            let _ = writeln!(stderr, "search failed: {err}");
            return 1;
        }
    };

    if json_mode {
        if let Ok(json) = serde_json::to_string_pretty(&result) {
            let _ = writeln!(stdout, "{json}");
        }
        return 0;
    }

    let _ = writeln!(
        stdout,
        "hits: {} (showing {}, offset {})",
        result.total,
        result.hits.len(),
        result.offset
    );
    for hit in &result.hits {
        let one_line = hit.snippet.replace(['\r', '\n'], " ");
        let _ = writeln!(stdout, "\n[{:.3}] {}", hit.score, hit.path);
        if !one_line.is_empty() {
            let _ = writeln!(stdout, "  {one_line}");
        }
    }
    0
}

fn run_status<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown or incomplete flag for status: {unknown}");
                return 2;
            }
        }
    }

    let Some(db) = db_path else {
        let _ = writeln!(stderr, "status requires --db <path>");
        return 2;
    };

    let store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };

    match store.status() {
        Ok(st) => {
            if let Ok(json) = serde_json::to_string_pretty(&st) {
                let _ = writeln!(stdout, "{json}");
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "status failed: {err}");
            1
        }
    }
}

fn run_config<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    if args.is_empty() {
        let _ = writeln!(
            stderr,
            "usage: wispseek config <export|import> --db <path> [--file <json>]"
        );
        return 2;
    }
    let action = args[0].as_ref();
    let mut db_path: Option<PathBuf> = None;
    let mut file_path: Option<PathBuf> = None;
    let mut endpoint: Option<String> = None;
    let mut model: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--file" if i + 1 < args.len() => {
                file_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--endpoint" if i + 1 < args.len() => {
                endpoint = Some(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--model" if i + 1 < args.len() => {
                model = Some(args[i + 1].as_ref().to_string());
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for config: {unknown}");
                return 2;
            }
        }
    }

    let Some(db) = db_path else {
        let _ = writeln!(stderr, "config requires --db <path>");
        return 2;
    };
    let mut store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };

    match action {
        "export" => match store.export_config_json() {
            Ok(json) => {
                if let Some(fp) = file_path {
                    if let Err(err) = fs::write(&fp, &json) {
                        let _ = writeln!(stderr, "write config failed: {err}");
                        return 1;
                    }
                    let _ = writeln!(stdout, "exported config to {}", fp.display());
                } else {
                    let _ = writeln!(stdout, "{json}");
                }
                0
            }
            Err(err) => {
                let _ = writeln!(stderr, "export failed: {err}");
                1
            }
        },
        "import" => {
            let Some(fp) = file_path else {
                let _ = writeln!(stderr, "config import requires --file <json>");
                return 2;
            };
            let raw = match fs::read_to_string(&fp) {
                Ok(s) => s,
                Err(err) => {
                    let _ = writeln!(stderr, "read config failed: {err}");
                    return 1;
                }
            };
            if let Err(err) = store.import_config_json(&raw) {
                let _ = writeln!(stderr, "import failed: {err}");
                return 1;
            }
            let _ = writeln!(stdout, "imported config from {}", fp.display());
            0
        }
        "set-semantic" => {
            let ep = endpoint.as_deref().unwrap_or("");
            let mdl = model.as_deref().unwrap_or("bge-m3");
            if let Err(err) = store.set_semantic_config(ep, mdl) {
                let _ = writeln!(stderr, "set-semantic failed: {err}");
                return 2;
            }
            if ep.is_empty() {
                let _ = writeln!(stdout, "semantic rerank disabled");
            } else {
                let _ = writeln!(stdout, "semantic rerank configured: {ep} (model={mdl})");
            }
            0
        }
        other => {
            let _ = writeln!(stderr, "unknown config action: {other}");
            2
        }
    }
}

fn run_reset<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for reset: {unknown}");
                return 2;
            }
        }
    }
    let Some(db) = db_path else {
        let _ = writeln!(stderr, "reset requires --db <path>");
        return 2;
    };
    let mut store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };
    if let Err(err) = store.reset_index() {
        let _ = writeln!(stderr, "reset failed: {err}");
        return 1;
    }
    let _ = writeln!(stdout, "index reset completed");
    0
}

fn run_optimize<S: AsRef<str>>(
    args: &[S],
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for optimize: {unknown}");
                return 2;
            }
        }
    }
    let Some(db) = db_path else {
        let _ = writeln!(stderr, "optimize requires --db <path>");
        return 2;
    };
    let mut store = match Store::open(&db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };
    match store.optimize() {
        Ok(rep) => {
            if let Ok(json) = serde_json::to_string_pretty(&rep) {
                let _ = writeln!(stdout, "{json}");
            }
            0
        }
        Err(err) => {
            let _ = writeln!(stderr, "optimize failed: {err}");
            1
        }
    }
}

fn run_doctor<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for doctor: {unknown}");
                return 2;
            }
        }
    }

    #[derive(Serialize)]
    struct DbHealth {
        path: String,
        size_bytes: u64,
        integrity: String,
        indexed: usize,
        skipped: usize,
        errors: usize,
        roots_total: usize,
        missing_roots: Vec<String>,
    }

    #[derive(Serialize)]
    struct DoctorReport {
        version: &'static str,
        os: &'static str,
        arch: &'static str,
        pdfium_dll: Option<String>,
        winrt_ocr_available: bool,
        on_battery: bool,
        db: Option<DbHealth>,
    }

    let db_health = if let Some(db) = db_path {
        match Store::open(&db) {
            Ok(store) => {
                let integrity = store
                    .quick_integrity_check()
                    .unwrap_or_else(|e| format!("error: {e}"));
                let st = store.status().ok();
                let missing_roots: Vec<String> = st
                    .as_ref()
                    .map(|s| {
                        s.roots
                            .iter()
                            .filter(|r| !Path::new(r).exists())
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let main_sz = fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
                let wal_sz = fs::metadata(format!("{}-wal", db.display()))
                    .map(|m| m.len())
                    .unwrap_or(0);
                Some(DbHealth {
                    path: db.to_string_lossy().into_owned(),
                    size_bytes: main_sz.saturating_add(wal_sz),
                    integrity,
                    indexed: st.as_ref().map(|s| s.indexed).unwrap_or(0),
                    skipped: st.as_ref().map(|s| s.skipped).unwrap_or(0),
                    errors: st.as_ref().map(|s| s.errors).unwrap_or(0),
                    roots_total: st.as_ref().map(|s| s.roots.len()).unwrap_or(0),
                    missing_roots,
                })
            }
            Err(err) => {
                let _ = writeln!(stderr, "doctor failed to open db: {err}");
                return 1;
            }
        }
    } else {
        None
    };

    let pwr = crate::power::query_power_state();
    let report = DoctorReport {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        pdfium_dll: crate::subproc::detect_pdfium_path().map(|p| p.to_string_lossy().into_owned()),
        winrt_ocr_available: cfg!(windows),
        on_battery: pwr.on_battery,
        db: db_health,
    };
    if let Ok(json) = serde_json::to_string_pretty(&report) {
        let _ = writeln!(stdout, "{json}");
    }
    0
}

fn run_direct<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut limit: usize = 50;
    let mut regex_mode = false;
    let mut needle_parts: Vec<String> = Vec::new();
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--root" if i + 1 < args.len() => {
                roots.push(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--roots" => {
                i += 1;
                while i < args.len() && !args[i].as_ref().starts_with("--") {
                    let candidate = args[i].as_ref();
                    if !roots.is_empty() && !Path::new(candidate).exists() {
                        break;
                    }
                    roots.push(PathBuf::from(candidate));
                    i += 1;
                }
            }
            "--query" if i + 1 < args.len() => {
                needle_parts.push(args[i + 1].as_ref().to_string());
                i += 2;
            }
            "--regex" => {
                regex_mode = true;
                i += 1;
            }
            "--limit" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<usize>() else {
                    let _ = writeln!(stderr, "invalid --limit value");
                    return 2;
                };
                limit = v.max(1);
                i += 2;
            }
            "--" => {
                i += 1;
                while i < args.len() {
                    needle_parts.push(args[i].as_ref().to_string());
                    i += 1;
                }
            }
            other if !other.starts_with("--") => {
                needle_parts.push(other.to_string());
                i += 1;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for direct: {unknown}");
                return 2;
            }
        }
    }

    let needle = needle_parts.join(" ");
    if roots.is_empty() || needle.trim().is_empty() {
        let _ = writeln!(stderr, "direct requires --roots <dir...> and a search term");
        return 2;
    }

    let compiled_re = if regex_mode {
        match regex::RegexBuilder::new(&needle)
            .case_insensitive(true)
            .size_limit(4 * 1024 * 1024)
            .build()
        {
            Ok(re) => Some(re),
            Err(err) => {
                let _ = writeln!(stderr, "invalid regex: {err}");
                return 2;
            }
        }
    } else {
        None
    };

    let scan = scan_roots(&roots, &ScanConfig::default());
    let needle_low = needle.to_lowercase();
    let hl = vec![needle.clone()];
    let mut hits = 0usize;

    for file in &scan.files {
        if !is_text_like(&file.path) {
            continue;
        }
        let Ok(extracted) = extract_text_file(&file.path, DEFAULT_MAX_BYTES) else {
            continue;
        };
        let (safe_text, _) = crate::secrets::redact_secrets(&extracted.text);
        if let Some(ref re) = compiled_re {
            if let Some(span) = highlight_regex_span(&safe_text, re, 80) {
                hits += 1;
                if hits <= limit {
                    let snippet = span.replace(['\r', '\n'], " ");
                    let _ = writeln!(stdout, "{}\n  {}", file.path.display(), snippet);
                }
            }
        } else if safe_text.to_lowercase().contains(&needle_low) {
            hits += 1;
            if hits <= limit {
                let snippet = highlight_span(&safe_text, &hl, 80).replace(['\r', '\n'], " ");
                let _ = writeln!(stdout, "{}\n  {}", file.path.display(), snippet);
            }
        }
    }
    let _ = writeln!(stdout, "\ndirect hits: {hits} (zero index writes)");
    0
}

fn run_mcp<S: AsRef<str>>(args: &[S], stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for mcp: {unknown}");
                return 2;
            }
        }
    }
    let resolved_db = db_path.unwrap_or_else(|| {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            PathBuf::from(local).join("WispSeek").join("index.db")
        } else {
            PathBuf::from("wispseek.db")
        }
    });
    crate::mcp::run_mcp_process(&resolved_db)
}

fn run_bench<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut files_count: usize = 5_000;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--files" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<usize>() else {
                    let _ = writeln!(stderr, "invalid --files value");
                    return 2;
                };
                files_count = v.max(1);
                i += 2;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown flag for bench: {unknown}");
                return 2;
            }
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_root =
        std::env::temp_dir().join(format!("wispseek-bench-{}-{nanos}", std::process::id()));
    let corpus_dir = tmp_root.join("corpus");
    if let Err(err) = fs::create_dir_all(&corpus_dir) {
        let _ = writeln!(stderr, "failed to create bench dir: {err}");
        return 1;
    }

    // Spread files across 32 subdirectories to avoid single-folder NTFS bottlenecks.
    let buckets = 32usize;
    for b in 0..buckets {
        let _ = fs::create_dir_all(corpus_dir.join(format!("b{b:02}")));
    }

    let vocab = [
        "alpha", "beta", "gamma", "delta", "epsilon", "机器", "学习", "检索", "索引", "文本",
    ];
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    for idx in 0..files_count {
        let mut content = String::with_capacity(640);
        // Include a selective topic tag (~0.2% selectivity) plus common words for realistic P95 testing.
        content.push_str(&format!("topic_{:03} 项目_{:03}", idx % 500, idx % 200));
        for _ in 0..78 {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let word = vocab[((rng >> 33) as usize) % vocab.len()];
            content.push(' ');
            content.push_str(word);
        }
        let path = corpus_dir
            .join(format!("b{:02}", idx % buckets))
            .join(format!("f{idx:06}.txt"));
        if let Err(err) = fs::write(&path, content) {
            let _ = writeln!(stderr, "failed to write bench file: {err}");
            let _ = fs::remove_dir_all(&tmp_root);
            return 1;
        }
    }

    let effective_db = db_path.unwrap_or_else(|| tmp_root.join("bench.db"));
    let _ = fs::remove_file(&effective_db);
    let _ = fs::remove_file(Path::new(&format!("{}-wal", effective_db.display())));
    let _ = fs::remove_file(Path::new(&format!("{}-shm", effective_db.display())));

    let mut store = match Store::open(&effective_db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to open bench db: {err}");
            let _ = fs::remove_dir_all(&tmp_root);
            return 1;
        }
    };
    if let Err(err) = store.add_root(&corpus_dir) {
        let _ = writeln!(stderr, "failed to add bench root: {err}");
        let _ = fs::remove_dir_all(&tmp_root);
        return 1;
    }

    let t_write = Instant::now();
    let stats = match store.scan() {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "bench scan failed: {err}");
            let _ = fs::remove_dir_all(&tmp_root);
            return 1;
        }
    };
    let write_s = t_write.elapsed().as_secs_f64();

    let t_rescan = Instant::now();
    let rescan_stats = store.scan().unwrap_or_default();
    let rescan_s = t_rescan.elapsed().as_secs_f64();

    // Measure cold restart -> first query latency (ACCEPTANCE D: <= 3000 ms).
    drop(store);
    let t_cold = Instant::now();
    let store = match Store::open(&effective_db) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to reopen bench db: {err}");
            let _ = fs::remove_dir_all(&tmp_root);
            return 1;
        }
    };
    let first_res = store.search("topic_042 & alpha", 20, 0).ok();
    let cold_start_ms = t_cold.elapsed().as_secs_f64() * 1000.0;
    let sample_hits = first_res.map(|r| r.total).unwrap_or(0);

    // Measure 1,000 realistic selective queries (ACCEPTANCE D: P95 <= 100 ms).
    let mut latencies_ms = Vec::with_capacity(1_000);
    for i in 0..1_000usize {
        let q = match i % 5 {
            0 => format!("topic_{:03} & alpha", i % 500),
            1 => format!("topic_{:03} | topic_{:03}", i % 500, (i + 7) % 500),
            2 => format!("topic_{:03} & !epsilon", i % 500),
            3 => format!("项目_{:03} & 学习", i % 200),
            _ => format!("f{:06}", (i * 37) % files_count),
        };
        let t_q = Instant::now();
        let _ = store.search(&q, 20, 0);
        latencies_ms.push(t_q.elapsed().as_secs_f64() * 1000.0);
    }
    latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = latencies_ms[latencies_ms.len() / 2];
    let p95_idx = ((latencies_ms.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(latencies_ms.len() - 1);
    let p95_ms = latencies_ms[p95_idx];

    let db_bytes = fs::metadata(&effective_db).map(|m| m.len()).unwrap_or(0);

    #[derive(Serialize)]
    struct BenchReport<S> {
        files: usize,
        write_seconds: f64,
        files_per_second: f64,
        rescan_seconds: f64,
        rescan_updated: usize,
        cold_start_ms: f64,
        query_1000_p50_ms: f64,
        query_1000_p95_ms: f64,
        sample_hits: usize,
        db_size_mb: f64,
        stats: S,
    }

    let fps = if write_s > 0.0 {
        files_count as f64 / write_s
    } else {
        0.0
    };
    let report = BenchReport {
        files: files_count,
        write_seconds: (write_s * 100.0).round() / 100.0,
        files_per_second: (fps * 10.0).round() / 10.0,
        rescan_seconds: (rescan_s * 100.0).round() / 100.0,
        rescan_updated: rescan_stats.updated,
        cold_start_ms: (cold_start_ms * 100.0).round() / 100.0,
        query_1000_p50_ms: (p50_ms * 100.0).round() / 100.0,
        query_1000_p95_ms: (p95_ms * 100.0).round() / 100.0,
        sample_hits,
        db_size_mb: ((db_bytes as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0,
        stats,
    };

    if let Ok(json) = serde_json::to_string_pretty(&report) {
        let _ = writeln!(stdout, "{json}");
    }

    drop(store);
    let _ = fs::remove_dir_all(&tmp_root);
    0
}

fn run_serve<S: AsRef<str>>(args: &[S], stdout: &mut impl Write, stderr: &mut impl Write) -> i32 {
    let mut db_path: Option<PathBuf> = None;
    let mut port: u16 = 0;
    let mut watch_enabled = false;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_ref() {
            "--db" if i + 1 < args.len() => {
                db_path = Some(PathBuf::from(args[i + 1].as_ref()));
                i += 2;
            }
            "--port" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].as_ref().parse::<u16>() else {
                    let _ = writeln!(stderr, "invalid --port value");
                    return 2;
                };
                port = v;
                i += 2;
            }
            "--watch" => {
                watch_enabled = true;
                i += 1;
            }
            unknown => {
                let _ = writeln!(stderr, "unknown or incomplete flag for serve: {unknown}");
                return 2;
            }
        }
    }

    let Some(db) = db_path else {
        let _ = writeln!(stderr, "serve requires --db <path>");
        return 2;
    };

    let store = match Store::open(&db) {
        Ok(s) => Arc::new(Mutex::new(s)),
        Err(err) => {
            let _ = writeln!(stderr, "failed to open db: {err}");
            return 1;
        }
    };

    let _watch_guard = if watch_enabled {
        match WatchHandle::start(Arc::clone(&store), WatchConfig::default()) {
            Ok(h) => Some(h),
            Err(err) => {
                let _ = writeln!(stderr, "failed to start watcher: {err}");
                return 1;
            }
        }
    } else {
        None
    };

    let server = match ApiServer::start(store, port) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "failed to start HTTP API: {err}");
            return 1;
        }
    };

    let _ = writeln!(
        stdout,
        "listening http://{} token_file={}",
        server.addr(),
        server
            .token_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<memory>".to_string())
    );
    let _ = stdout.flush();

    loop {
        std::thread::sleep(Duration::from_secs(1));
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
            "wispseek-cli-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn help_lists_core_subcommands() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(&["--help"], &mut out, &mut err);
        assert_eq!(code, 0);

        let text = String::from_utf8(out).expect("utf-8 stdout");
        for sub in ["index", "search", "serve", "status", "bench"] {
            assert!(
                text.contains(sub),
                "expected --help to contain {sub:?}, got:\n{text}"
            );
        }
    }

    #[test]
    fn unknown_subcommand_returns_error() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(&["nonexistent"], &mut out, &mut err);
        assert_ne!(code, 0);

        let text = String::from_utf8(err).expect("utf-8 stderr");
        assert!(text.contains("unknown command"));
    }

    #[test]
    fn cli_end_to_end_index_search_status_and_direct() {
        let root = make_temp_dir("e2e");
        let db_dir = make_temp_dir("e2e-db");
        let db = db_dir.join("test.db");
        fs::write(root.join("doc1.txt"), "rust alpha beta 机器学习引擎").expect("doc1");
        fs::write(root.join("doc2.txt"), "only gamma delta").expect("doc2");

        let db_str = db.to_string_lossy().into_owned();
        let root_str = root.to_string_lossy().into_owned();

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(
            run(
                &["index", "--db", &db_str, "--roots", &root_str],
                &mut out,
                &mut err
            ),
            0
        );

        out.clear();
        assert_eq!(
            run(
                &["search", "--db", &db_str, "alpha & 学习"],
                &mut out,
                &mut err
            ),
            0
        );
        let search_out = String::from_utf8(out).expect("utf8");
        assert!(search_out.contains("doc1.txt"));
        assert!(search_out.contains("学习"));

        let mut st_out = Vec::new();
        assert_eq!(run(&["status", "--db", &db_str], &mut st_out, &mut err), 0);
        let st_text = String::from_utf8(st_out).expect("utf8");
        assert!(st_text.contains("\"indexed\": 2"));

        let mut dir_out = Vec::new();
        assert_eq!(
            run(
                &["direct", "--roots", &root_str, "学习"],
                &mut dir_out,
                &mut err
            ),
            0
        );
        assert!(String::from_utf8(dir_out)
            .expect("utf8")
            .contains("doc1.txt"));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }
}
