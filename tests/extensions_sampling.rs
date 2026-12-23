//! Integration test: 30-extension sampling from data/extensions.json.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use wispseek::extractor::{route_extractor, ExtractorKind};
use wispseek::index::Store;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

#[derive(Deserialize)]
struct ExtManifest {
    enabled: Vec<String>,
}

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-ext30-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_zip_entries(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zw.start_file(*name, opts).expect("start entry");
        zw.write_all(data).expect("write entry");
    }
    zw.finish().expect("finish zip");
}

#[test]
fn thirty_sampled_extensions_are_either_searchable_or_tracked_unsupported() {
    let manifest_raw = fs::read_to_string("data/extensions.json").expect("read extensions.json");
    let manifest: ExtManifest = serde_json::from_str(&manifest_raw).expect("parse manifest");

    // Deterministically pick 30 distinct valid extensions across the manifest.
    let valid: Vec<String> = manifest
        .enabled
        .into_iter()
        .filter(|e| e.starts_with('.') && e.len() > 1 && !e.contains("README"))
        .collect();
    let step = (valid.len() / 30).max(1);
    let sampled: Vec<String> = valid.into_iter().step_by(step).take(30).collect();
    assert_eq!(sampled.len(), 30);

    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    let mut expected_searchable: Vec<String> = Vec::new();
    let mut expected_unsupported: Vec<String> = Vec::new();

    for (idx, ext) in sampled.iter().enumerate() {
        for copy in 0..2 {
            let token = format!("extsample_{idx:02}_{copy}");
            let fname = format!("sample_{idx:02}_{copy}{ext}");
            let path = root.join(&fname);
            match route_extractor(&path) {
                Some(ExtractorKind::Text) => {
                    fs::write(&path, format!("content for {token} 中文测试")).expect("write text");
                    expected_searchable.push(token);
                }
                Some(ExtractorKind::Office) => {
                    let ext_low = ext.to_ascii_lowercase();
                    if ext_low == ".docx" || ext_low == ".docm" {
                        let xml = format!(
                            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{token}</w:t></w:r></w:p></w:body></w:document>"#
                        );
                        write_zip_entries(&path, &[("word/document.xml", xml.as_bytes())]);
                        expected_searchable.push(token);
                    } else if ext_low == ".xlsx" || ext_low == ".xlsm" {
                        let xml = format!("<sst><si><t>{token}</t></si></sst>");
                        write_zip_entries(&path, &[("xl/sharedStrings.xml", xml.as_bytes())]);
                        expected_searchable.push(token);
                    } else if ext_low == ".pptx" || ext_low == ".pptm" {
                        let xml =
                            format!(r#"<p:sld xmlns:p="a" xmlns:a="b"><a:t>{token}</a:t></p:sld>"#);
                        write_zip_entries(&path, &[("ppt/slides/slide1.xml", xml.as_bytes())]);
                        expected_searchable.push(token);
                    }
                }
                Some(ExtractorKind::Archive) if ext.eq_ignore_ascii_case(".zip") => {
                    write_zip_entries(&path, &[("inner.txt", token.as_bytes())]);
                    expected_searchable.push(token);
                }
                Some(ExtractorKind::Archive) => {
                    fs::write(&path, b"dummy archive bytes").expect("write unsupported archive");
                    expected_unsupported.push(path.to_string_lossy().into_owned());
                }
                Some(ExtractorKind::Pdf | ExtractorKind::Image) | None => {
                    fs::write(&path, b"\x00\x01\x02unsupported_sample").expect("write unsupported");
                    expected_unsupported.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }

    let mut store = Store::open(db_dir.join("ext30.db")).expect("open db");
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan");
    assert_eq!(stats.seen, 60);

    for token in &expected_searchable {
        let res = store.search(token, 5, 0).expect("search supported");
        assert_eq!(res.total, 1, "expected supported token {token} to match");
    }

    let details: HashMap<String, (i64, Option<String>)> = store
        .list_tracked_details()
        .expect("details")
        .into_iter()
        .map(|(p, st, ek)| (p, (st, ek)))
        .collect();

    for path in &expected_unsupported {
        let Some((st, ek)) = details.get(path) else {
            panic!("unsupported file disappeared from index: {path}");
        };
        assert_eq!(*st, 1, "expected status=skipped (1) for {path}");
        assert_eq!(
            ek.as_deref(),
            Some("unsupported"),
            "expected error_kind=unsupported for {path}"
        );
    }

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
