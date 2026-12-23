use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use wispseek::updater::{
    apply_portable_zip_swap, cleanup_old_binaries, detect_edition, evaluate_release_json,
    parse_sha256sums, sha256_file, validate_update_url, InstallEdition, SemVer, UpdateCheckOutcome,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wispseek_upd_it_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn updater_rejects_zip_slip_path_traversal() {
    let base = temp_dir("zipslip");
    let app_dir = base.join("app");
    fs::create_dir_all(&app_dir).unwrap();
    let zip_path = base.join("malicious.zip");
    {
        let f = File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("../escape.exe", opts).unwrap();
        zw.write_all(b"evil").unwrap();
        zw.finish().unwrap();
    }
    let err = apply_portable_zip_swap(&zip_path, &app_dir).unwrap_err();
    assert!(
        err.contains("非法路径"),
        "expected path traversal rejection, got: {err}"
    );
    assert!(!base.join("escape.exe").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn updater_handles_nested_folder_portable_zip_and_sha256_file() {
    let base = temp_dir("nested");
    let app_dir = base.join("app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("wispseek-gui.exe"), b"old-bin").unwrap();
    fs::write(app_dir.join("pdfium.dll"), b"old-pdfium").unwrap();

    assert_eq!(detect_edition(&app_dir), InstallEdition::PortableFull);

    let zip_path = base.join("WispSeek-0.3.1-windows-x64-full-pdfium.zip");
    {
        let f = File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("WispSeek-0.3.1/wispseek-gui.exe", opts)
            .unwrap();
        zw.write_all(b"new-gui-031").unwrap();
        zw.start_file("WispSeek-0.3.1/pdfium.dll", opts).unwrap();
        zw.write_all(b"new-pdfium-031").unwrap();
        zw.finish().unwrap();
    }

    let digest = sha256_file(&zip_path).unwrap();
    assert_eq!(digest.len(), 64);
    let sums = parse_sha256sums(&format!(
        "{digest}  WispSeek-0.3.1-windows-x64-full-pdfium.zip\n"
    ));
    assert_eq!(
        sums.get("WispSeek-0.3.1-windows-x64-full-pdfium.zip")
            .map(String::as_str),
        Some(digest.as_str())
    );

    apply_portable_zip_swap(&zip_path, &app_dir).unwrap();
    assert_eq!(
        fs::read(app_dir.join("wispseek-gui.exe")).unwrap(),
        b"new-gui-031"
    );
    assert_eq!(
        fs::read(app_dir.join("pdfium.dll")).unwrap(),
        b"new-pdfium-031"
    );
    assert!(app_dir.join("wispseek-gui.exe.old").exists());

    cleanup_old_binaries(&app_dir);
    assert!(!app_dir.join("wispseek-gui.exe.old").exists());
    assert!(!app_dir.join("pdfium.dll.old").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn updater_security_and_edition_matching_rules() {
    // Prerelease / draft releases are ignored automatically
    let draft_json = br#"{"tag_name":"v0.9.0","draft":true,"prerelease":false,"assets":[]}"#;
    assert!(matches!(
        evaluate_release_json(draft_json, "0.3.0", InstallEdition::InstalledFull).unwrap(),
        UpdateCheckOutcome::UpToDate { .. }
    ));

    // Malicious download URL inside release JSON is rejected
    let evil_json = br#"{
        "tag_name": "v0.3.1",
        "draft": false,
        "prerelease": false,
        "assets": [{
            "name": "WispSeek-Setup-0.3.1-x64-Lite.exe",
            "browser_download_url": "https://evil-cdn.example.com/WispSeek-Setup-0.3.1-x64-Lite.exe",
            "size": 1234
        }]
    }"#;
    assert!(evaluate_release_json(evil_json, "0.3.0", InstallEdition::InstalledLite).is_err());

    assert!(validate_update_url("https://release-assets.githubusercontent.com/pkg").is_ok());
    assert!(validate_update_url("https://github.com/honix9/wispseek/releases").is_ok());
    assert!(SemVer::parse("0.3.1")
        .unwrap()
        .is_newer_than(&SemVer::parse("0.3.0").unwrap()));
}
