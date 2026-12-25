use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use wispseek::updater::{
    apply_portable_zip_swap, cleanup_old_binaries, detect_edition, ed25519_pubkey_from_seed,
    ed25519_sign_bytes, ed25519_verify_bytes, evaluate_gitcode_releases_json,
    evaluate_release_json, parse_sha256sums, parse_sig_hex, sha256_file, validate_update_url,
    InstallEdition, ReleaseSource, SemVer, UpdateCheckOutcome,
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
    assert!(
        validate_update_url("https://api.gitcode.com/api/v5/repos/honix/wispseek/releases").is_ok()
    );
    assert!(validate_update_url("https://gitcode.com/honix/wispseek/releases").is_ok());
    assert!(validate_update_url("http://gitcode.com/honix/wispseek/releases").is_err());
    assert!(SemVer::parse("0.3.1")
        .unwrap()
        .is_newer_than(&SemVer::parse("0.3.0").unwrap()));
}

#[test]
fn ed25519_signing_verification_and_gitcode_mirror_security() {
    // 1. Ed25519 sign & strict verify roundtrip + tamper rejection
    let seed = [0x42u8; 32];
    let pubkey = ed25519_pubkey_from_seed(&seed);
    let sums = b"8473f3723d4d1d29f757d53b58a58dfd030c2ad7c5bdd6376bbcb4bb03310df7  WispSeek-Setup-0.3.5-x64-Full.exe\n";
    let sig = ed25519_sign_bytes(&seed, sums);
    assert!(ed25519_verify_bytes(&pubkey, sums, &sig).is_ok());

    // Tampering a single byte in SHA256SUMS.txt MUST fail strict Ed25519 verification!
    let mut tampered = sums.to_vec();
    tampered[0] ^= 0x01;
    assert!(ed25519_verify_bytes(&pubkey, &tampered, &sig).is_err());

    // Zero public key MUST be rejected
    assert!(ed25519_verify_bytes(&[0u8; 32], sums, &sig).is_err());

    // Hex signature parser roundtrip
    let hex: String = sig.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(parse_sig_hex(&format!("  {hex}\r\n")).unwrap(), sig);
    assert!(parse_sig_hex("deadbeef").is_err());

    // 2. GitCode mirror JSON MUST reject releases missing SHA256SUMS.txt.sig
    let unsigned_gc = br#"[{
        "tag_name": "v0.3.5",
        "prerelease": false,
        "name": "WispSeek v0.3.5",
        "body": "Domestic mirror release",
        "assets": [
            {"name": "WispSeek-Setup-0.3.5-x64-Full.exe", "browser_download_url": "https://gitcode.com/honix/wispseek/releases/download/v0.3.5/WispSeek-Setup-0.3.5-x64-Full.exe", "size": 7800000},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://gitcode.com/honix/wispseek/releases/download/v0.3.5/SHA256SUMS.txt", "size": 415}
        ]
    }]"#;
    assert!(
        evaluate_gitcode_releases_json(unsigned_gc, "0.3.4", InstallEdition::InstalledFull)
            .is_err(),
        "unsigned GitCode mirror release must be rejected so Auto mode falls back safely"
    );

    // 3. Signed GitCode mirror JSON succeeds and tags ReleaseSource::GitCode
    let signed_gc = br#"[{
        "tag_name": "v0.3.5",
        "prerelease": false,
        "name": "WispSeek v0.3.5",
        "body": "Domestic mirror release",
        "assets": [
            {"name": "WispSeek-Setup-0.3.5-x64-Full.exe", "browser_download_url": "https://gitcode.com/honix/wispseek/releases/download/v0.3.5/WispSeek-Setup-0.3.5-x64-Full.exe", "size": 7800000},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://gitcode.com/honix/wispseek/releases/download/v0.3.5/SHA256SUMS.txt", "size": 415},
            {"name": "SHA256SUMS.txt.sig", "browser_download_url": "https://gitcode.com/honix/wispseek/releases/download/v0.3.5/SHA256SUMS.txt.sig", "size": 129}
        ]
    }]"#;
    match evaluate_gitcode_releases_json(signed_gc, "0.3.4", InstallEdition::InstalledFull).unwrap()
    {
        UpdateCheckOutcome::UpdateAvailable(info) => {
            assert_eq!(info.source, ReleaseSource::GitCode);
            assert_eq!(info.version, "0.3.5");
            assert!(info.sha256sums_sig_url.is_some());
        }
        other => panic!("expected UpdateAvailable from signed GitCode mirror, got {other:?}"),
    }
}
