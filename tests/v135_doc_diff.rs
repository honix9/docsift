//! Integration tests for cross-format multi-version Document Diff (`src/diff.rs` & `wispseek diff`).

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::cli;
use wispseek::diff::{diff_files, suggest_counterpart_version, DiffOptions, DiffRowKind};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-diff-test-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_minimal_docx(path: &std::path::Path, paragraphs: &[&str]) {
    let file = File::create(path).expect("create docx");
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();

    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    for p in paragraphs {
        xml.push_str("<w:p><w:r><w:t>");
        xml.push_str(p);
        xml.push_str("</w:t></w:r></w:p>");
    }
    xml.push_str("</w:body></w:document>");

    zip.start_file("word/document.xml", opts)
        .expect("start document.xml");
    zip.write_all(xml.as_bytes()).expect("write document.xml");
    zip.finish().expect("finish docx");
}

#[test]
fn cross_format_docx_vs_markdown_diff_and_cli() {
    let dir = temp_dir("docx-vs-md");
    let docx_path = dir.join("2026预算方案_初稿.docx");
    let md_path = dir.join("2026预算方案_终稿.md");

    write_minimal_docx(
        &docx_path,
        &[
            "关于2026年度预算安排的通知",
            "第一条 本年度信息化专项预算总额为 120 万元。",
            "第二条 采购流程按旧版办法执行。",
            "第三条 本通知自印发之日起施行。",
        ],
    );

    fs::write(
        &md_path,
        "关于2026年度预算安排的通知\n\n\
         第一条 本年度信息化专项预算总额为 158 万元。\n\
         第二条 采购流程按2026年新版招投标管理办法执行。\n\
         第三条 新增廉洁风险防控与季度复核机制。\n\
         第三条 本通知自印发之日起施行。\n",
    )
    .expect("write md");

    // 1. Direct library cross-format diff
    let report = diff_files(&docx_path, &md_path, None, DiffOptions::default())
        .expect("cross-format diff should succeed");

    assert_eq!(report.left.format_label, "DOCX");
    assert_eq!(report.right.format_label, "MD");
    assert!(!report.is_identical());
    assert!(report.stats.changed_lines >= 1);
    assert!(report.stats.added_lines >= 1);
    assert!(report
        .rows
        .iter()
        .any(|r| r.kind == DiffRowKind::Changed && r.right_text.contains("158")));

    // 2. Sibling version suggestion finds the counterpart automatically
    let suggested = suggest_counterpart_version(&docx_path, &[]);
    assert_eq!(suggested.as_deref(), Some(md_path.as_path()));

    // 3. CLI `wispseek diff --json` and `--markdown`
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(
        &[
            "diff",
            docx_path.to_str().unwrap(),
            md_path.to_str().unwrap(),
            "--json",
        ],
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let json_val: serde_json::Value = serde_json::from_slice(&out).expect("valid diff json");
    assert_eq!(json_val["left"]["format_label"], "DOCX");
    assert_eq!(json_val["right"]["format_label"], "MD");

    out.clear();
    let code_md = cli::run(
        &[
            "diff",
            docx_path.to_str().unwrap(),
            md_path.to_str().unwrap(),
            "--markdown",
        ],
        &mut out,
        &mut err,
    );
    assert_eq!(code_md, 0);
    let md_out = String::from_utf8_lossy(&out);
    assert!(md_out.contains("跨格式文档差异对比报告"));
    assert!(md_out.contains("158"));

    let _ = fs::remove_dir_all(&dir);
}
