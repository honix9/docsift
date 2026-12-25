//! Cross-format multi-version document diff engine for WispSeek.
//!
//! Extracts plain text from any supported document format (`.docx`, `.doc`, `.wps`,
//! `.pdf`, `.ofd`, `.xlsx`, `.pptx`, `.md`, `.txt`, `.rtf`, OCR images, etc.),
//! runs a fast Myers line-level diff with optional cross-format whitespace/blank-line
//! normalization, pairs modified lines, and computes character-level inline highlight spans.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::extractor::{extract_text_file, route_extractor, ExtractorKind};
use crate::subproc::{dispatch_extraction, run_subprocess_extract, DEFAULT_SUBPROC_TIMEOUT};

/// Maximum bytes extracted per document for diffing (4 MiB).
pub const DEFAULT_DIFF_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Maximum Myers edit distance before falling back to fast anchor-hashed diff.
const MAX_MYERS_D: usize = 1200;

/// Maximum character count per line for fine-grained inline char diff.
const MAX_INLINE_CHARS: usize = 1500;

/// Options controlling how two documents are normalized and compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffOptions {
    /// Collapse runs of whitespace (spaces, tabs, full-width spaces) and trim line edges.
    /// Recommended ON when comparing across formats (e.g. DOCX vs PDF).
    pub ignore_whitespace: bool,
    /// Skip empty or whitespace-only lines when comparing.
    /// Recommended ON when comparing across formats (PDF page breaks often insert blank lines).
    pub ignore_blank_lines: bool,
    /// Number of unchanged context lines kept around each diff hunk in changes-only view.
    pub context_lines: usize,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            ignore_whitespace: true,
            ignore_blank_lines: true,
            context_lines: 3,
        }
    }
}

/// Extracted document text and metadata ready for diffing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedDoc {
    pub path: String,
    pub file_name: String,
    pub format_label: String,
    pub engine: String,
    pub line_count: usize,
    pub char_count: usize,
    pub truncated: bool,
    pub text: String,
}

/// Lightweight document metadata embedded inside a [`DiffReport`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocSummary {
    pub path: String,
    pub file_name: String,
    pub format_label: String,
    pub engine: String,
    pub line_count: usize,
    pub char_count: usize,
    pub truncated: bool,
}

impl From<&ExtractedDoc> for DocSummary {
    fn from(doc: &ExtractedDoc) -> Self {
        Self {
            path: doc.path.clone(),
            file_name: doc.file_name.clone(),
            format_label: doc.format_label.clone(),
            engine: doc.engine.clone(),
            line_count: doc.line_count,
            char_count: doc.char_count,
            truncated: doc.truncated,
        }
    }
}

/// Classification of a single aligned row in the diff report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffRowKind {
    Equal,
    Removed,
    Added,
    Changed,
}

/// One aligned comparison row (suitable for both Side-by-Side and Unified views).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffRow {
    pub kind: DiffRowKind,
    /// 1-based line number in the left (base) document, if present.
    pub left_no: Option<usize>,
    /// 1-based line number in the right (revised) document, if present.
    pub right_no: Option<usize>,
    /// Text from the left document (empty for `Added`).
    pub left_text: String,
    /// Text from the right document (empty for `Removed`).
    pub right_text: String,
    /// Byte ranges `(start, end)` within `left_text` that were removed/modified.
    pub left_highlights: Vec<(usize, usize)>,
    /// Byte ranges `(start, end)` within `right_text` that were added/modified.
    pub right_highlights: Vec<(usize, usize)>,
    /// 0-based hunk index for non-Equal rows; `None` for Equal rows.
    pub hunk_id: Option<usize>,
}

/// Aggregate telemetry for a completed comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DiffStats {
    pub unchanged_lines: usize,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub changed_lines: usize,
    pub hunk_count: usize,
    /// Estimated document similarity in `0.0..=100.0`.
    pub similarity_pct: f64,
}

/// Display item yielded when projecting a [`DiffReport`] into changes-only or full view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayItem {
    Row(usize),
    Folded {
        hidden_lines: usize,
        start_row: usize,
    },
}

/// Complete cross-format comparison result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffReport {
    pub left: DocSummary,
    pub right: DocSummary,
    pub options: DiffOptions,
    pub rows: Vec<DiffRow>,
    /// Indices into `rows` marking the first changed row of each hunk.
    pub hunk_starts: Vec<usize>,
    pub stats: DiffStats,
}

/// Derives a short uppercase format badge label from a file path.
pub fn format_label_for_path(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .filter(|s| !s.is_empty() && s.len() <= 8)
        .unwrap_or_else(|| "FILE".to_string())
}

/// Extracts plain text from `path` for comparison, supporting all WispSeek document formats.
///
/// When `worker_exe` is `Some`, Office/PDF/Image formats are extracted in an isolated worker
/// subprocess (memory-capped and timeout-guarded). When `None`, in-process extraction is used.
pub fn extract_document_for_diff(
    path: &Path,
    worker_exe: Option<&Path>,
    max_bytes: usize,
) -> Result<ExtractedDoc, String> {
    let path_str = path.to_string_lossy().into_owned();
    if path_str.contains("!/") {
        return Err(
            "压缩包内虚拟路径暂不支持直接对比，请先解压后再对比 (Archive inner paths must be extracted first)"
                .to_string(),
        );
    }
    if !path.exists() {
        return Err(format!("文件不存在: {}", path.display()));
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&path_str)
        .to_string();
    let format_label = format_label_for_path(path);

    let (text, engine, truncated) = match route_extractor(path) {
        Some(ExtractorKind::Text) => {
            let res = extract_text_file(path, max_bytes)
                .map_err(|e| format!("读取文本文件失败 ({file_name}): {e}"))?;
            (res.text, res.encoding.to_string(), res.truncated)
        }
        Some(ExtractorKind::Office | ExtractorKind::Pdf | ExtractorKind::Image) => {
            let resp = if let Some(exe) = worker_exe {
                run_subprocess_extract(exe, path, max_bytes, DEFAULT_SUBPROC_TIMEOUT)
                    .map_err(|e| format!("提取文档失败 ({file_name}): {e}"))?
            } else {
                dispatch_extraction(path, max_bytes)
            };
            if !resp.ok {
                let msg = resp
                    .error
                    .map(|e| e.message)
                    .unwrap_or_else(|| "unknown extraction error".to_string());
                return Err(format!("无法提取 {file_name} 的正文: {msg}"));
            }
            let engine = if resp.meta.engine.is_empty() {
                "extractor".to_string()
            } else {
                resp.meta.engine
            };
            let trunc = resp.text.ends_with("[truncated]");
            (resp.text, engine, trunc)
        }
        Some(ExtractorKind::Archive) => {
            return Err(format!("{file_name} 是压缩包容器，请选择具体文档进行对比"));
        }
        None => {
            // Fallback: try decoding as plain text for custom/extensionless text files.
            let res = extract_text_file(path, max_bytes)
                .map_err(|_| format!("暂不支持对比此二进制文件格式: {file_name}"))?;
            (res.text, res.encoding.to_string(), res.truncated)
        }
    };

    let line_count = if text.is_empty() {
        0
    } else {
        text.lines().count()
    };
    let char_count = text.chars().count();

    Ok(ExtractedDoc {
        path: path_str,
        file_name,
        format_label,
        engine,
        line_count,
        char_count,
        truncated,
        text,
    })
}

/// Extracts and compares two files on disk in one call.
pub fn diff_files(
    left_path: &Path,
    right_path: &Path,
    worker_exe: Option<&Path>,
    options: DiffOptions,
) -> Result<DiffReport, String> {
    let left_doc = extract_document_for_diff(left_path, worker_exe, DEFAULT_DIFF_MAX_BYTES)?;
    let right_doc = extract_document_for_diff(right_path, worker_exe, DEFAULT_DIFF_MAX_BYTES)?;
    Ok(diff_extracted_docs(&left_doc, &right_doc, options))
}

/// Computes a structured [`DiffReport`] from two already-extracted documents.
pub fn diff_extracted_docs(
    left: &ExtractedDoc,
    right: &ExtractedDoc,
    options: DiffOptions,
) -> DiffReport {
    let left_lines = prepare_lines(&left.text, options);
    let right_lines = prepare_lines(&right.text, options);

    let left_keys: Vec<&str> = left_lines.iter().map(|l| l.key.as_str()).collect();
    let right_keys: Vec<&str> = right_lines.iter().map(|l| l.key.as_str()).collect();

    let ops = compute_line_diff_ops(&left_keys, &right_keys);
    let mut rows = build_rows_from_ops(&left_lines, &right_lines, &ops);

    // Assign hunk IDs and collect hunk start indices & stats.
    let mut hunk_starts = Vec::new();
    let mut in_hunk = false;
    let mut cur_hunk: usize = 0;
    let mut stats = DiffStats::default();

    for (idx, row) in rows.iter_mut().enumerate() {
        match row.kind {
            DiffRowKind::Equal => {
                in_hunk = false;
                row.hunk_id = None;
                stats.unchanged_lines += 1;
            }
            DiffRowKind::Removed => {
                if !in_hunk {
                    cur_hunk = hunk_starts.len();
                    hunk_starts.push(idx);
                    in_hunk = true;
                }
                row.hunk_id = Some(cur_hunk);
                stats.removed_lines += 1;
            }
            DiffRowKind::Added => {
                if !in_hunk {
                    cur_hunk = hunk_starts.len();
                    hunk_starts.push(idx);
                    in_hunk = true;
                }
                row.hunk_id = Some(cur_hunk);
                stats.added_lines += 1;
            }
            DiffRowKind::Changed => {
                if !in_hunk {
                    cur_hunk = hunk_starts.len();
                    hunk_starts.push(idx);
                    in_hunk = true;
                }
                row.hunk_id = Some(cur_hunk);
                stats.changed_lines += 1;
            }
        }
    }

    stats.hunk_count = hunk_starts.len();
    stats.similarity_pct = compute_similarity_pct(&rows, &stats);

    DiffReport {
        left: DocSummary::from(left),
        right: DocSummary::from(right),
        options,
        rows,
        hunk_starts,
        stats,
    }
}

/// Convenience helper for comparing two raw strings directly (useful in tests & previews).
pub fn diff_texts(
    left_name: &str,
    left_text: &str,
    right_name: &str,
    right_text: &str,
    options: DiffOptions,
) -> DiffReport {
    let left = ExtractedDoc {
        path: left_name.to_string(),
        file_name: left_name.to_string(),
        format_label: format_label_for_path(Path::new(left_name)),
        engine: "text".to_string(),
        line_count: left_text.lines().count(),
        char_count: left_text.chars().count(),
        truncated: false,
        text: left_text.to_string(),
    };
    let right = ExtractedDoc {
        path: right_name.to_string(),
        file_name: right_name.to_string(),
        format_label: format_label_for_path(Path::new(right_name)),
        engine: "text".to_string(),
        line_count: right_text.lines().count(),
        char_count: right_text.chars().count(),
        truncated: false,
        text: right_text.to_string(),
    };
    diff_extracted_docs(&left, &right, options)
}

impl DiffReport {
    /// Returns true if the two documents have zero differences under the active options.
    pub fn is_identical(&self) -> bool {
        self.stats.hunk_count == 0
    }

    /// Projects `self.rows` into either all rows (`only_changes == false`) or only changed
    /// hunks plus `context` surrounding unchanged lines, collapsing long equal runs into
    /// [`DisplayItem::Folded`] separators.
    pub fn visible_items(&self, only_changes: bool, context: usize) -> Vec<DisplayItem> {
        if !only_changes || self.rows.is_empty() {
            return (0..self.rows.len()).map(DisplayItem::Row).collect();
        }
        if self.hunk_starts.is_empty() {
            return Vec::new();
        }

        let n = self.rows.len();
        let mut keep = vec![false; n];
        for (i, row) in self.rows.iter().enumerate() {
            if row.kind != DiffRowKind::Equal {
                let lo = i.saturating_sub(context);
                let hi = (i + context + 1).min(n);
                for slot in &mut keep[lo..hi] {
                    *slot = true;
                }
            }
        }

        let mut out = Vec::with_capacity(n.min(512));
        let mut i = 0;
        while i < n {
            if keep[i] {
                out.push(DisplayItem::Row(i));
                i += 1;
            } else {
                let start = i;
                while i < n && !keep[i] {
                    i += 1;
                }
                let hidden = i - start;
                // Don't bother folding a single line — showing it is cleaner than a fold banner.
                if hidden <= 1 {
                    out.push(DisplayItem::Row(start));
                } else {
                    out.push(DisplayItem::Folded {
                        hidden_lines: hidden,
                        start_row: start,
                    });
                }
            }
        }
        out
    }

    /// Formats the diff report as a clean Markdown document suitable for pasting into
    /// WeChat, DingTalk, WPS, email, or meeting notes.
    pub fn to_markdown(&self, en: bool) -> String {
        let mut md = String::with_capacity(2048);
        if en {
            md.push_str("# Document Diff Report (WispSeek)\n\n");
            md.push_str(&format!(
                "- **Base (Left)**: `{}` [{}]\n",
                self.left.file_name, self.left.format_label
            ));
            md.push_str(&format!("  - Path: `{}`\n", self.left.path));
            md.push_str(&format!(
                "- **Revised (Right)**: `{}` [{}]\n",
                self.right.file_name, self.right.format_label
            ));
            md.push_str(&format!("  - Path: `{}`\n", self.right.path));
            md.push_str(&format!(
                "- **Summary**: Similarity **{:.1}%** | {} hunks | +{} added | -{} removed | ~{} modified | {} unchanged\n\n",
                self.stats.similarity_pct,
                self.stats.hunk_count,
                self.stats.added_lines,
                self.stats.removed_lines,
                self.stats.changed_lines,
                self.stats.unchanged_lines
            ));
        } else {
            md.push_str("# 跨格式文档差异对比报告（WispSeek 轻觅）\n\n");
            md.push_str(&format!(
                "- **基准版本（左）**：`{}` [{}]\n",
                self.left.file_name, self.left.format_label
            ));
            md.push_str(&format!("  - 路径：`{}`\n", self.left.path));
            md.push_str(&format!(
                "- **对比版本（右）**：`{}` [{}]\n",
                self.right.file_name, self.right.format_label
            ));
            md.push_str(&format!("  - 路径：`{}`\n", self.right.path));
            md.push_str(&format!(
                "- **差异概览**：相似度 **{:.1}%** ｜ 共 **{}** 处差异 ｜ `+{} 新增` ｜ `-{} 删除` ｜ `~{} 修改` ｜ {} 行相同\n\n",
                self.stats.similarity_pct,
                self.stats.hunk_count,
                self.stats.added_lines,
                self.stats.removed_lines,
                self.stats.changed_lines,
                self.stats.unchanged_lines
            ));
        }

        if self.is_identical() {
            md.push_str(if en {
                "> No textual differences detected under current comparison rules.\n"
            } else {
                "> 在当前对比规则下，两份文档正文内容完全一致，未发现差异。\n"
            });
            return md;
        }

        let items = self.visible_items(true, self.options.context_lines.min(2));
        let mut hunk_num = 0usize;
        let mut in_fence = false;

        for item in items {
            match item {
                DisplayItem::Folded { hidden_lines, .. } => {
                    if in_fence {
                        md.push_str("```\n\n");
                        in_fence = false;
                    }
                    if en {
                        md.push_str(&format!(
                            "*... {hidden_lines} unchanged lines folded ...*\n\n"
                        ));
                    } else {
                        md.push_str(&format!("*…… 折叠 {hidden_lines} 行相同内容 ……*\n\n"));
                    }
                }
                DisplayItem::Row(idx) => {
                    let row = &self.rows[idx];
                    if !in_fence {
                        hunk_num += 1;
                        let lno = row
                            .left_no
                            .map(|n| format!("L{n}"))
                            .unwrap_or_else(|| "-".to_string());
                        let rno = row
                            .right_no
                            .map(|n| format!("R{n}"))
                            .unwrap_or_else(|| "-".to_string());
                        if en {
                            md.push_str(&format!(
                                "## Diff Hunk #{hunk_num} ({lno} / {rno})\n\n```diff\n"
                            ));
                        } else {
                            md.push_str(&format!(
                                "## 差异片段 #{hunk_num}（{lno} / {rno}）\n\n```diff\n"
                            ));
                        }
                        in_fence = true;
                    }
                    match row.kind {
                        DiffRowKind::Equal => {
                            md.push_str("  ");
                            md.push_str(&row.left_text);
                            md.push('\n');
                        }
                        DiffRowKind::Removed => {
                            md.push_str("- ");
                            md.push_str(&row.left_text);
                            md.push('\n');
                        }
                        DiffRowKind::Added => {
                            md.push_str("+ ");
                            md.push_str(&row.right_text);
                            md.push('\n');
                        }
                        DiffRowKind::Changed => {
                            md.push_str("- ");
                            md.push_str(&row.left_text);
                            md.push('\n');
                            md.push_str("+ ");
                            md.push_str(&row.right_text);
                            md.push('\n');
                        }
                    }
                }
            }
        }
        if in_fence {
            md.push_str("```\n");
        }
        md
    }
}

// ---------------------------------------------------------------------------
// Line normalization & preparation
// ---------------------------------------------------------------------------

struct PreparedLine {
    orig_no: usize,
    display: String,
    key: String,
}

fn prepare_lines(text: &str, opts: DiffOptions) -> Vec<PreparedLine> {
    let mut out = Vec::new();
    for (idx, raw) in text.split('\n').enumerate() {
        let display = raw.strip_suffix('\r').unwrap_or(raw).to_string();
        let key = normalize_line_key(&display, opts.ignore_whitespace);
        if opts.ignore_blank_lines && key.trim().is_empty() {
            continue;
        }
        out.push(PreparedLine {
            orig_no: idx + 1,
            display,
            key,
        });
    }
    out
}

fn normalize_line_key(line: &str, ignore_whitespace: bool) -> String {
    if !ignore_whitespace {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut pending_space = false;
    for ch in line.chars() {
        if ch.is_whitespace() || ch == '\u{3000}' || ch == '\u{00A0}' {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Fast Myers O((N+M)D) line diff with safe fallback
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Remove(usize),
    Add(usize),
}

fn compute_line_diff_ops(a: &[&str], b: &[&str]) -> Vec<EditOp> {
    let mut prefix = 0usize;
    let min_len = a.len().min(b.len());
    while prefix < min_len && a[prefix] == b[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    let rem_a = a.len() - prefix;
    let rem_b = b.len() - prefix;
    let max_suffix = rem_a.min(rem_b);
    while suffix < max_suffix && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(a.len().max(b.len()) + 16);
    for i in 0..prefix {
        ops.push(EditOp::Equal(i, i));
    }

    let mid_a = &a[prefix..(a.len() - suffix)];
    let mid_b = &b[prefix..(b.len() - suffix)];

    if !mid_a.is_empty() || !mid_b.is_empty() {
        if let Some(mid_ops) = myers_diff_slice(mid_a, mid_b, MAX_MYERS_D) {
            for op in mid_ops {
                match op {
                    EditOp::Equal(i, j) => ops.push(EditOp::Equal(prefix + i, prefix + j)),
                    EditOp::Remove(i) => ops.push(EditOp::Remove(prefix + i)),
                    EditOp::Add(j) => ops.push(EditOp::Add(prefix + j)),
                }
            }
        } else {
            // Bounded greedy anchor fallback when edit distance exceeds MAX_MYERS_D.
            let mid_ops = fallback_anchor_diff(mid_a, mid_b);
            for op in mid_ops {
                match op {
                    EditOp::Equal(i, j) => ops.push(EditOp::Equal(prefix + i, prefix + j)),
                    EditOp::Remove(i) => ops.push(EditOp::Remove(prefix + i)),
                    EditOp::Add(j) => ops.push(EditOp::Add(prefix + j)),
                }
            }
        }
    }

    let a_suf_start = a.len() - suffix;
    let b_suf_start = b.len() - suffix;
    for k in 0..suffix {
        ops.push(EditOp::Equal(a_suf_start + k, b_suf_start + k));
    }

    ops
}

fn myers_diff_slice<T: PartialEq>(a: &[T], b: &[T], max_d: usize) -> Option<Vec<EditOp>> {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return Some((0..m).map(EditOp::Add).collect());
    }
    if m == 0 {
        return Some((0..n).map(EditOp::Remove).collect());
    }

    let limit = max_d.min(n + m);
    let offset = limit as isize;
    let v_len = 2 * limit + 1;
    let mut v = vec![0usize; v_len];
    let mut trace: Vec<Vec<usize>> = Vec::with_capacity(limit.min(64) + 1);

    let mut found_d: Option<usize> = None;
    'outer: for d in 0..=limit {
        // Store snapshot before processing step d for backtracking.
        trace.push(v.clone());
        let d_isize = d as isize;
        let mut k = -d_isize;
        while k <= d_isize {
            let idx = (k + offset) as usize;
            let mut x = if k == -d_isize
                || (k != d_isize && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize])
            {
                v[(k + 1 + offset) as usize]
            } else {
                v[(k - 1 + offset) as usize] + 1
            };
            let mut y = (x as isize - k) as usize;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                found_d = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }

    let final_d = found_d?;

    // Backtrack from (n, m) down to (0, 0).
    let mut ops_rev = Vec::with_capacity(n.max(m) + final_d);
    let mut x = n;
    let mut y = m;

    for d in (1..=final_d).rev() {
        let prev_v = &trace[d];
        let k = x as isize - y as isize;
        let d_isize = d as isize;

        let prev_k = if k == -d_isize
            || (k != d_isize
                && prev_v[(k - 1 + offset) as usize] < prev_v[(k + 1 + offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };

        let prev_x = prev_v[(prev_k + offset) as usize];
        let prev_y = (prev_x as isize - prev_k) as usize;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops_rev.push(EditOp::Equal(x, y));
        }

        if x == prev_x {
            y -= 1;
            ops_rev.push(EditOp::Add(y));
        } else {
            x -= 1;
            ops_rev.push(EditOp::Remove(x));
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        ops_rev.push(EditOp::Equal(x, y));
    }

    ops_rev.reverse();
    Some(ops_rev)
}

fn fallback_anchor_diff(a: &[&str], b: &[&str]) -> Vec<EditOp> {
    let mut b_positions: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, &line) in b.iter().enumerate() {
        b_positions.entry(line).or_default().push(j);
    }

    let mut ops = Vec::with_capacity(a.len() + b.len());
    let mut i = 0usize;
    let mut j = 0usize;

    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            ops.push(EditOp::Equal(i, j));
            i += 1;
            j += 1;
            continue;
        }
        // Look ahead slightly in b for a[i]
        let next_b = b_positions.get(a[i]).and_then(|pos| {
            let idx = pos.partition_point(|&p| p < j);
            pos.get(idx).copied().filter(|&p| p <= j + 64)
        });
        if let Some(target_j) = next_b {
            while j < target_j {
                ops.push(EditOp::Add(j));
                j += 1;
            }
            ops.push(EditOp::Equal(i, j));
            i += 1;
            j += 1;
        } else {
            ops.push(EditOp::Remove(i));
            i += 1;
        }
    }
    while i < a.len() {
        ops.push(EditOp::Remove(i));
        i += 1;
    }
    while j < b.len() {
        ops.push(EditOp::Add(j));
        j += 1;
    }
    ops
}

// ---------------------------------------------------------------------------
// Pairing adjacent Remove + Add blocks into Changed rows with inline char diff
// ---------------------------------------------------------------------------

fn build_rows_from_ops(
    left: &[PreparedLine],
    right: &[PreparedLine],
    ops: &[EditOp],
) -> Vec<DiffRow> {
    let mut rows = Vec::with_capacity(ops.len());
    let mut idx = 0usize;

    while idx < ops.len() {
        match ops[idx] {
            EditOp::Equal(li, ri) => {
                rows.push(DiffRow {
                    kind: DiffRowKind::Equal,
                    left_no: Some(left[li].orig_no),
                    right_no: Some(right[ri].orig_no),
                    left_text: left[li].display.clone(),
                    right_text: right[ri].display.clone(),
                    left_highlights: Vec::new(),
                    right_highlights: Vec::new(),
                    hunk_id: None,
                });
                idx += 1;
            }
            EditOp::Remove(_) | EditOp::Add(_) => {
                let mut removed = Vec::new();
                let mut added = Vec::new();
                while idx < ops.len() {
                    match ops[idx] {
                        EditOp::Remove(li) => {
                            removed.push(li);
                            idx += 1;
                        }
                        EditOp::Add(ri) => {
                            added.push(ri);
                            idx += 1;
                        }
                        EditOp::Equal(_, _) => break,
                    }
                }
                emit_paired_change_block(&mut rows, left, right, &removed, &added);
            }
        }
    }
    rows
}

fn emit_paired_change_block(
    rows: &mut Vec<DiffRow>,
    left: &[PreparedLine],
    right: &[PreparedLine],
    removed: &[usize],
    added: &[usize],
) {
    if removed.is_empty() {
        for &ri in added {
            rows.push(DiffRow {
                kind: DiffRowKind::Added,
                left_no: None,
                right_no: Some(right[ri].orig_no),
                left_text: String::new(),
                right_text: right[ri].display.clone(),
                left_highlights: Vec::new(),
                right_highlights: Vec::new(),
                hunk_id: None,
            });
        }
        return;
    }
    if added.is_empty() {
        for &li in removed {
            rows.push(DiffRow {
                kind: DiffRowKind::Removed,
                left_no: Some(left[li].orig_no),
                right_no: None,
                left_text: left[li].display.clone(),
                right_text: String::new(),
                left_highlights: Vec::new(),
                right_highlights: Vec::new(),
                hunk_id: None,
            });
        }
        return;
    }

    // Walk removed & added sequentially, pairing lines whose text is reasonably similar
    // (preserves document reading order and catches 1-to-1 modifications cleanly).
    let mut r_idx = 0usize;
    let mut a_idx = 0usize;

    while r_idx < removed.len() && a_idx < added.len() {
        let li = removed[r_idx];
        let ri = added[a_idx];
        let sim = line_similarity(&left[li].key, &right[ri].key);
        let threshold = if removed.len() == 1 && added.len() == 1 {
            0.18
        } else {
            0.32
        };

        if sim >= threshold {
            let (l_hl, r_hl) =
                compute_inline_char_highlights(&left[li].display, &right[ri].display);
            rows.push(DiffRow {
                kind: DiffRowKind::Changed,
                left_no: Some(left[li].orig_no),
                right_no: Some(right[ri].orig_no),
                left_text: left[li].display.clone(),
                right_text: right[ri].display.clone(),
                left_highlights: l_hl,
                right_highlights: r_hl,
                hunk_id: None,
            });
            r_idx += 1;
            a_idx += 1;
            continue;
        }

        // Look ahead slightly (window of 4) to see if skipping one side aligns a strong match.
        let look_a = (a_idx + 1..(a_idx + 5).min(added.len()))
            .find(|&k| line_similarity(&left[li].key, &right[added[k]].key) >= 0.50);
        let look_r = (r_idx + 1..(r_idx + 5).min(removed.len()))
            .find(|&k| line_similarity(&left[removed[k]].key, &right[ri].key) >= 0.50);

        match (look_r, look_a) {
            (Some(kr), None) => {
                while r_idx < kr {
                    let l_cur = removed[r_idx];
                    rows.push(DiffRow {
                        kind: DiffRowKind::Removed,
                        left_no: Some(left[l_cur].orig_no),
                        right_no: None,
                        left_text: left[l_cur].display.clone(),
                        right_text: String::new(),
                        left_highlights: Vec::new(),
                        right_highlights: Vec::new(),
                        hunk_id: None,
                    });
                    r_idx += 1;
                }
            }
            (None, Some(ka)) => {
                while a_idx < ka {
                    let r_cur = added[a_idx];
                    rows.push(DiffRow {
                        kind: DiffRowKind::Added,
                        left_no: None,
                        right_no: Some(right[r_cur].orig_no),
                        left_text: String::new(),
                        right_text: right[r_cur].display.clone(),
                        left_highlights: Vec::new(),
                        right_highlights: Vec::new(),
                        hunk_id: None,
                    });
                    a_idx += 1;
                }
            }
            (Some(kr), Some(ka)) if (kr - r_idx) <= (ka - a_idx) => {
                let l_cur = removed[r_idx];
                rows.push(DiffRow {
                    kind: DiffRowKind::Removed,
                    left_no: Some(left[l_cur].orig_no),
                    right_no: None,
                    left_text: left[l_cur].display.clone(),
                    right_text: String::new(),
                    left_highlights: Vec::new(),
                    right_highlights: Vec::new(),
                    hunk_id: None,
                });
                r_idx += 1;
            }
            (Some(_), Some(_)) => {
                let r_cur = added[a_idx];
                rows.push(DiffRow {
                    kind: DiffRowKind::Added,
                    left_no: None,
                    right_no: Some(right[r_cur].orig_no),
                    left_text: String::new(),
                    right_text: right[r_cur].display.clone(),
                    left_highlights: Vec::new(),
                    right_highlights: Vec::new(),
                    hunk_id: None,
                });
                a_idx += 1;
            }
            (None, None) => {
                rows.push(DiffRow {
                    kind: DiffRowKind::Removed,
                    left_no: Some(left[li].orig_no),
                    right_no: None,
                    left_text: left[li].display.clone(),
                    right_text: String::new(),
                    left_highlights: Vec::new(),
                    right_highlights: Vec::new(),
                    hunk_id: None,
                });
                r_idx += 1;
            }
        }
    }

    while r_idx < removed.len() {
        let li = removed[r_idx];
        rows.push(DiffRow {
            kind: DiffRowKind::Removed,
            left_no: Some(left[li].orig_no),
            right_no: None,
            left_text: left[li].display.clone(),
            right_text: String::new(),
            left_highlights: Vec::new(),
            right_highlights: Vec::new(),
            hunk_id: None,
        });
        r_idx += 1;
    }

    while a_idx < added.len() {
        let ri = added[a_idx];
        rows.push(DiffRow {
            kind: DiffRowKind::Added,
            left_no: None,
            right_no: Some(right[ri].orig_no),
            left_text: String::new(),
            right_text: right[ri].display.clone(),
            left_highlights: Vec::new(),
            right_highlights: Vec::new(),
            hunk_id: None,
        });
        a_idx += 1;
    }
}

/// Computes Dice similarity over character bigrams (handles Chinese and English smoothly).
fn line_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    if ca.is_empty() || cb.is_empty() {
        return 0.0;
    }
    if ca.len() < 2 || cb.len() < 2 {
        let sa: HashSet<char> = ca.into_iter().collect();
        let sb: HashSet<char> = cb.into_iter().collect();
        let inter = sa.intersection(&sb).count();
        return (2.0 * inter as f64) / (sa.len() + sb.len()) as f64;
    }

    let mut counts: HashMap<(char, char), i32> = HashMap::with_capacity(ca.len());
    for w in ca.windows(2) {
        *counts.entry((w[0], w[1])).or_insert(0) += 1;
    }
    let mut inter = 0usize;
    for w in cb.windows(2) {
        if let Some(c) = counts.get_mut(&(w[0], w[1])) {
            if *c > 0 {
                *c -= 1;
                inter += 1;
            }
        }
    }
    let total = (ca.len() - 1) + (cb.len() - 1);
    (2.0 * inter as f64) / total as f64
}

/// Byte-offset highlight ranges `(start, end)` within a diff line.
pub type HighlightSpans = Vec<(usize, usize)>;

/// Computes byte-offset highlight spans `(start, end)` for a modified line pair.
fn compute_inline_char_highlights(left: &str, right: &str) -> (HighlightSpans, HighlightSpans) {
    let lc: Vec<(usize, char)> = left.char_indices().collect();
    let rc: Vec<(usize, char)> = right.char_indices().collect();

    if lc.is_empty() || rc.is_empty() {
        let lh = if left.is_empty() {
            Vec::new()
        } else {
            vec![(0, left.len())]
        };
        let rh = if right.is_empty() {
            Vec::new()
        } else {
            vec![(0, right.len())]
        };
        return (lh, rh);
    }

    // Trim shared char prefix & suffix first for speed and clean highlights.
    let mut pre = 0usize;
    let min_c = lc.len().min(rc.len());
    while pre < min_c && lc[pre].1 == rc[pre].1 {
        pre += 1;
    }
    let mut suf = 0usize;
    let max_s = (lc.len() - pre).min(rc.len() - pre);
    while suf < max_s && lc[lc.len() - 1 - suf].1 == rc[rc.len() - 1 - suf].1 {
        suf += 1;
    }

    let l_mid_end = lc.len() - suf;
    let r_mid_end = rc.len() - suf;
    let l_mid_chars: Vec<char> = lc[pre..l_mid_end].iter().map(|&(_, c)| c).collect();
    let r_mid_chars: Vec<char> = rc[pre..r_mid_end].iter().map(|&(_, c)| c).collect();

    if l_mid_chars.is_empty() && r_mid_chars.is_empty() {
        return (Vec::new(), Vec::new());
    }

    if l_mid_chars.len() > MAX_INLINE_CHARS || r_mid_chars.len() > MAX_INLINE_CHARS {
        let lh = char_slice_to_bytes(&lc, pre, l_mid_end, left.len());
        let rh = char_slice_to_bytes(&rc, pre, r_mid_end, right.len());
        return (lh.into_iter().collect(), rh.into_iter().collect());
    }

    let Some(ops) = myers_diff_slice(&l_mid_chars, &r_mid_chars, 400) else {
        let lh = char_slice_to_bytes(&lc, pre, l_mid_end, left.len());
        let rh = char_slice_to_bytes(&rc, pre, r_mid_end, right.len());
        return (lh.into_iter().collect(), rh.into_iter().collect());
    };

    let mut l_spans = Vec::new();
    let mut r_spans = Vec::new();
    for op in ops {
        match op {
            EditOp::Remove(i) => {
                if let Some(span) = char_slice_to_bytes(&lc, pre + i, pre + i + 1, left.len()) {
                    push_or_merge_span(&mut l_spans, span);
                }
            }
            EditOp::Add(j) => {
                if let Some(span) = char_slice_to_bytes(&rc, pre + j, pre + j + 1, right.len()) {
                    push_or_merge_span(&mut r_spans, span);
                }
            }
            EditOp::Equal(_, _) => {}
        }
    }

    (
        expand_spans_to_number_boundaries(left, l_spans),
        expand_spans_to_number_boundaries(right, r_spans),
    )
}

/// Expands any inline highlight span that partially intersects a numeric token
/// (e.g. `1[20]` -> `[120]`, `8[5]` -> `[85]`) so budget figures and dates always
/// highlight as complete numbers rather than confusing digit fragments.
fn expand_spans_to_number_boundaries(text: &str, spans: HighlightSpans) -> HighlightSpans {
    if spans.is_empty() {
        return spans;
    }
    let bytes = text.as_bytes();
    let is_num_byte = |b: u8| b.is_ascii_digit();
    let mut out: HighlightSpans = Vec::with_capacity(spans.len());
    for (mut s, mut e) in spans {
        if s < bytes.len() && is_num_byte(bytes[s]) {
            while s > 0 && is_num_byte(bytes[s - 1]) {
                s -= 1;
            }
        }
        if e > 0 && e <= bytes.len() && is_num_byte(bytes[e - 1]) {
            while e < bytes.len() && is_num_byte(bytes[e]) {
                e += 1;
            }
        }
        push_or_merge_span(&mut out, (s, e));
    }
    out
}

fn char_slice_to_bytes(
    chars: &[(usize, char)],
    start_ci: usize,
    end_ci: usize,
    total_bytes: usize,
) -> Option<(usize, usize)> {
    if start_ci >= end_ci || start_ci >= chars.len() {
        return None;
    }
    let start_b = chars[start_ci].0;
    let end_b = if end_ci < chars.len() {
        chars[end_ci].0
    } else {
        total_bytes
    };
    (start_b < end_b).then_some((start_b, end_b))
}

fn push_or_merge_span(spans: &mut Vec<(usize, usize)>, span: (usize, usize)) {
    if let Some(last) = spans.last_mut() {
        if last.1 >= span.0 {
            last.1 = last.1.max(span.1);
            return;
        }
    }
    spans.push(span);
}

fn compute_similarity_pct(rows: &[DiffRow], stats: &DiffStats) -> f64 {
    if rows.is_empty() {
        return 100.0;
    }
    let mut matched = stats.unchanged_lines as f64 * 2.0;
    let mut total = (stats.unchanged_lines * 2 + stats.removed_lines + stats.added_lines) as f64;
    for row in rows {
        if row.kind == DiffRowKind::Changed {
            let sim = line_similarity(&row.left_text, &row.right_text);
            matched += sim * 2.0;
            total += 2.0;
        }
    }
    if total <= 0.0 {
        100.0
    } else {
        ((matched / total) * 100.0).clamp(0.0, 100.0)
    }
}

// ---------------------------------------------------------------------------
// Smart sibling version discovery ("疑似同文档另一版本")
// ---------------------------------------------------------------------------

/// Strips common Chinese/English version suffixes & timestamps to reveal a document's base stem.
pub fn normalize_version_stem(file_name: &str) -> String {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .to_lowercase();

    // Strip common bracketed version tags & Chinese office draft/final markers.
    let tokens = [
        "最终版",
        "终稿",
        "定稿",
        "审定版",
        "审定稿",
        "正式版",
        "发布版",
        "打印版",
        "签发版",
        "初稿",
        "草稿",
        "讨论稿",
        "征求意见稿",
        "修改版",
        "修订版",
        "修改稿",
        "修订稿",
        "送审稿",
        "报批稿",
        "盖章版",
        "扫描版",
        "红头版",
        "备份",
        "副本",
        "final",
        "draft",
        "revised",
        "approved",
        "copy",
        "backup",
        "new",
        "old",
    ];

    let mut s = stem;
    for tok in tokens {
        s = s.replace(tok, " ");
    }

    // Remove version numbers like v1, v2.3, r2 and standalone 6-8 digit dates (20261225).
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        // Skip bracketed short version tags like (1), （2）, [3]
        if matches!(ch, '(' | '（' | '[' | '【') {
            if let Some(close) = chars[i + 1..]
                .iter()
                .position(|&c| matches!(c, ')' | '）' | ']' | '】'))
            {
                let inner: String = chars[i + 1..i + 1 + close].iter().collect();
                if inner.chars().count() <= 8
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
                {
                    i += close + 2;
                    continue;
                }
            }
        }
        // Skip v1 / v2.1 version markers
        if (ch == 'v' || ch == 'r')
            && i + 1 < chars.len()
            && chars[i + 1].is_ascii_digit()
            && (i == 0 || !chars[i - 1].is_ascii_alphanumeric())
        {
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            continue;
        }
        // Skip 6..=8 consecutive digits (YYYYMMDD / YYMMDD)
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let run_len = i - start;
            if run_len >= 6 {
                continue;
            }
            for &d in &chars[start..i] {
                out.push(d);
            }
            continue;
        }
        if matches!(ch, '_' | '-' | '.' | ' ' | '—' | '–') {
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Suggests the most likely sibling version of `target` from `candidates` (e.g. current
/// search results) plus files in the same folder on disk.
///
/// Prefers documents sharing the same normalized base stem (for instance
/// `2026预算方案_终稿.pdf` ↔ `2026预算方案_初稿.docx`).
pub fn suggest_counterpart_version(target: &Path, candidates: &[PathBuf]) -> Option<PathBuf> {
    let target_name = target.file_name()?.to_str()?;
    let target_norm = normalize_version_stem(target_name);
    if target_norm.chars().count() < 2 {
        return None;
    }
    let target_canon = target.to_string_lossy().to_ascii_lowercase();

    let mut pool: Vec<PathBuf> = Vec::with_capacity(candidates.len() + 32);
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(target_canon);

    for p in candidates {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if !key.contains("!/") && seen.insert(key) {
            pool.push(p.clone());
        }
    }

    if let Some(parent) = target.parent() {
        if let Ok(rd) = std::fs::read_dir(parent) {
            for entry in rd.flatten().take(200) {
                if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                    continue;
                }
                let p = entry.path();
                let key = p.to_string_lossy().to_ascii_lowercase();
                if seen.insert(key) {
                    pool.push(p);
                }
            }
        }
    }

    let mut best: Option<(f64, PathBuf)> = None;
    for cand in pool {
        if !matches!(
            route_extractor(&cand),
            Some(ExtractorKind::Text | ExtractorKind::Office | ExtractorKind::Pdf)
        ) {
            continue;
        }
        let Some(cname) = cand.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let cnorm = normalize_version_stem(cname);
        if cnorm.chars().count() < 2 {
            continue;
        }
        let mut score = line_similarity(&target_norm, &cnorm);
        if target_norm == cnorm {
            score = 1.0;
        }
        // Slight bonus for living in the same directory as the target document.
        if cand.parent() == target.parent() {
            score += 0.05;
        }
        if score >= 0.60 && best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, cand));
        }
    }

    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_add_remove_and_inline_modified_spans() {
        let a = "第一条 项目概况\n预算总额为 120 万元。\n旧条款已废止。\n第三条 附则";
        let b = "第一条 项目概况\n预算总额为 158 万元。\n新增验收标准条款。\n第三条 附则";
        let rep = diff_texts(
            "合同_初稿.docx",
            a,
            "合同_终稿.pdf",
            b,
            DiffOptions::default(),
        );

        assert_eq!(rep.stats.unchanged_lines, 2);
        assert_eq!(rep.stats.changed_lines, 1);
        assert_eq!(rep.stats.removed_lines, 1);
        assert_eq!(rep.stats.added_lines, 1);
        assert_eq!(rep.stats.hunk_count, 1);
        assert!(rep.stats.similarity_pct > 40.0 && rep.stats.similarity_pct < 95.0);

        let changed = rep
            .rows
            .iter()
            .find(|r| r.kind == DiffRowKind::Changed)
            .expect("changed row");
        assert!(!changed.left_highlights.is_empty());
        assert!(!changed.right_highlights.is_empty());
        let l_seg: String = changed
            .left_highlights
            .iter()
            .map(|&(s, e)| &changed.left_text[s..e])
            .collect();
        let r_seg: String = changed
            .right_highlights
            .iter()
            .map(|&(s, e)| &changed.right_text[s..e])
            .collect();
        assert_eq!(l_seg, "120");
        assert_eq!(r_seg, "158");
    }

    #[test]
    fn cross_format_whitespace_and_blank_lines_ignored_by_default() {
        let docx_text = "关于开展专项检查的通知\n\n第一项　工作要求\n各部门   抓紧落实。";
        let pdf_text = "关于开展专项检查的通知\r\n第一项 工作要求\r\n\r\n\r\n各部门 抓紧落实。";

        let rep_norm = diff_texts(
            "a.docx",
            docx_text,
            "b.pdf",
            pdf_text,
            DiffOptions::default(),
        );
        assert!(
            rep_norm.is_identical(),
            "expected identical under cross-format defaults"
        );
        assert_eq!(rep_norm.stats.similarity_pct, 100.0);

        let rep_strict = diff_texts(
            "a.docx",
            docx_text,
            "b.pdf",
            pdf_text,
            DiffOptions {
                ignore_whitespace: false,
                ignore_blank_lines: false,
                context_lines: 3,
            },
        );
        assert!(!rep_strict.is_identical());
    }

    #[test]
    fn visible_items_folds_long_unchanged_sections() {
        let mut a_lines = Vec::new();
        let mut b_lines = Vec::new();
        for i in 1..=30 {
            a_lines.push(format!("Paragraph line {i}"));
            if i == 15 {
                b_lines.push("Paragraph line 15 REVISED".to_string());
            } else {
                b_lines.push(format!("Paragraph line {i}"));
            }
        }
        let rep = diff_texts(
            "v1.txt",
            &a_lines.join("\n"),
            "v2.txt",
            &b_lines.join("\n"),
            DiffOptions::default(),
        );
        let items = rep.visible_items(true, 2);
        assert!(items
            .iter()
            .any(|it| matches!(it, DisplayItem::Folded { hidden_lines, .. } if *hidden_lines > 5)));
        let md = rep.to_markdown(false);
        assert!(md.contains("差异片段 #1"));
        assert!(md.contains("Paragraph line 15 REVISED"));
    }

    #[test]
    fn normalizes_chinese_and_english_version_stems() {
        assert_eq!(
            normalize_version_stem("2026年度预算方案_终稿.pdf"),
            normalize_version_stem("2026年度预算方案_初稿_v1.docx")
        );
        assert_eq!(
            normalize_version_stem("采购合同_20261224_审定版(2).wps"),
            normalize_version_stem("采购合同_讨论稿.docx")
        );
    }

    #[test]
    fn suggests_counterpart_version_across_formats() {
        let target = PathBuf::from(r"C:\docs\2026预算方案_终稿.pdf");
        let candidates = vec![
            PathBuf::from(r"C:\docs\员工考勤表.xlsx"),
            PathBuf::from(r"C:\docs\2026预算方案_初稿_v2.docx"),
            PathBuf::from(r"C:\docs\会议纪要.txt"),
        ];
        let hit = suggest_counterpart_version(&target, &candidates);
        assert_eq!(
            hit,
            Some(PathBuf::from(r"C:\docs\2026预算方案_初稿_v2.docx"))
        );
    }
}
