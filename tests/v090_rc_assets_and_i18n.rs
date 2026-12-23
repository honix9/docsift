//! Integration tests for WispSeek v0.9.0 RC: brand assets, i18n persistence, installers, and packaging manifests.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::index::Store;

fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn brand_icon_and_png_assets_are_valid_multi_res() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("assets").join("wispseek.ico");
    let png_path = manifest_dir.join("assets").join("wispseek-logo-256.png");
    let rc_path = manifest_dir.join("assets").join("wispseek.rc");

    let ico = fs::read(&ico_path).expect("assets/wispseek.ico must exist");
    assert!(ico.len() > 2000, "ICO should contain multi-res images");
    // ICO header: reserved=0x0000, type=0x0001 (icon), count>=5
    assert_eq!(&ico[0..4], &[0x00, 0x00, 0x01, 0x00]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    assert!(count >= 5, "Expected >=5 resolutions in ICO, got {count}");

    let png = fs::read(&png_path).expect("assets/wispseek-logo-256.png must exist");
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let rc = fs::read_to_string(&rc_path).expect("assets/wispseek.rc must exist");
    assert!(rc.contains("wispseek.ico"));
}

#[test]
fn ui_language_setting_persists_across_reopen() {
    let dir = unique_temp_dir("wispseek-v090-lang");
    let db = dir.join("index.db");
    {
        let mut s = Store::open(&db).unwrap();
        s.set_setting("ui.lang", "en").unwrap();
    }
    {
        let mut s = Store::open(&db).unwrap();
        assert_eq!(s.get_setting("ui.lang").unwrap().as_deref(), Some("en"));
        s.set_setting("ui.lang", "zh").unwrap();
        assert_eq!(s.get_setting("ui.lang").unwrap().as_deref(), Some("zh"));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn release_packaging_and_open_source_docs_are_present_and_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let scoop_raw = fs::read_to_string(root.join("packaging/scoop/wispseek.json")).unwrap();
    let scoop: serde_json::Value = serde_json::from_str(&scoop_raw).expect("valid Scoop JSON");
    assert_eq!(scoop["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(scoop["license"], "MIT OR Apache-2.0");

    let winget = fs::read_to_string(root.join("packaging/winget/WispSeek.yaml")).unwrap();
    assert!(winget.contains(&format!("PackageVersion: {}", env!("CARGO_PKG_VERSION"))));
    assert!(winget.contains(&format!(
        "WispSeek-Setup-{}-x64-Full.exe",
        env!("CARGO_PKG_VERSION")
    )));

    let iss_lite = fs::read_to_string(root.join("installer/wispseek.iss")).unwrap();
    let iss_full = fs::read_to_string(root.join("installer/wispseek-full.iss")).unwrap();
    assert!(iss_lite.contains("SetupIconFile=..\\assets\\wispseek.ico"));
    assert!(iss_full.contains("pdfium.dll"));
    assert!(iss_full.contains("PDFIUM-LICENSE.txt"));

    for doc in [
        "README.md",
        "README_ZH.md",
        "CONTRIBUTING.md",
        "SECURITY.md",
        "LICENSE-MIT",
        "LICENSE-APACHE",
    ] {
        let p = root.join(doc);
        assert!(p.is_file(), "Missing release doc: {doc}");
        assert!(fs::metadata(&p).unwrap().len() > 200);
    }
}
