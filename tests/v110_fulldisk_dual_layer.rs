//! Integration tests for Plan B: dual-layer full-disk filename fallback + document full-text indexing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::disks::expand_safe_watch_targets;
#[cfg(windows)]
use wispseek::disks::list_local_drives;
use wispseek::index::Store;
use wispseek::scanner::ScanConfig;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-fulldisk-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn dual_layer_indexes_fulltext_docs_and_all_non_text_filenames_with_pinyin() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    // 1. Regular full-text document
    fs::write(
        root.join("年度预算报告.md"),
        "2026年港口信息化采购预算合计1200万元",
    )
    .unwrap();

    // 2. Non-text / binary files (never read content, indexed by filename + pinyin!)
    fs::write(root.join("项目汇报视频.mp4"), b"\x00\x00\x00\x18ftypmp42").unwrap();
    fs::write(root.join("港口施工图_v3.dwg"), b"AC1027\x00\x00binary").unwrap();
    fs::write(root.join("installer_setup_2026.exe"), b"MZ\x90\x00binary").unwrap();

    // 3. WeChat received file (MUST be indexed) vs WeChat MsgAttach cache & SteamLibrary (MUST be excluded)
    let wx_file_dir = root
        .join("WeChat Files")
        .join("wxid_1")
        .join("FileStorage")
        .join("File");
    let wx_cache_dir = root
        .join("WeChat Files")
        .join("wxid_1")
        .join("FileStorage")
        .join("MsgAttach");
    let steam_dir = root.join("SteamLibrary").join("steamapps");
    fs::create_dir_all(&wx_file_dir).unwrap();
    fs::create_dir_all(&wx_cache_dir).unwrap();
    fs::create_dir_all(&steam_dir).unwrap();
    fs::write(
        wx_file_dir.join("客户报价单.txt"),
        "客户最终确认报价单金额50万",
    )
    .unwrap();
    fs::write(
        wx_cache_dir.join("cached_noise_sticker.dat"),
        b"\x00\x01noise",
    )
    .unwrap();
    fs::write(steam_dir.join("game_readme_noise.txt"), "game noise readme").unwrap();

    let mut store = Store::open(db_dir.join("dual.db")).unwrap();
    store.set_setting("enable_image_ocr", "false").unwrap();
    store.add_root(&root).unwrap();
    let stats = store.scan().unwrap();

    // Full-text docs indexed: 年度预算报告.md + 客户报价单.txt = 2
    assert_eq!(stats.indexed, 2);
    // Binary/non-text files skipped for body, but filename-indexed in FTS5: 3
    assert_eq!(stats.skipped, 3);

    // Status reflects both full-text (indexed=2) and total searchable docs (2 + 3 = 5)
    let status = store.status().unwrap();
    assert_eq!(status.indexed, 2);
    assert_eq!(status.docs, 5);

    // Body search finds full-text document & WeChat received document
    assert_eq!(store.search("港口信息化", 10, 0).unwrap().total, 1);
    assert_eq!(store.search("客户最终确认", 10, 0).unwrap().total, 1);

    // Excluded noise directories were completely ignored
    assert_eq!(
        store.search("cached_noise_sticker", 10, 0).unwrap().total,
        0
    );
    assert_eq!(store.search("game_readme_noise", 10, 0).unwrap().total, 0);

    // Filename & pinyin fallback finds non-text binaries instantly!
    let r_mp4 = store.search("项目汇报视频", 10, 0).unwrap();
    assert_eq!(r_mp4.total, 1);
    assert!(r_mp4.hits[0].path.ends_with("项目汇报视频.mp4"));
    assert!(r_mp4.hits[0].snippet.is_empty());

    // Pinyin initials search on non-text files (`xmhbsp` -> 项目汇报视频, `gksgt` -> 港口施工图)
    assert_eq!(store.search("xmhbsp", 10, 0).unwrap().total, 1);
    assert_eq!(store.search("gksgt", 10, 0).unwrap().total, 1);
    assert_eq!(store.search("installer_setup", 10, 0).unwrap().total, 1);

    // Disabling `index_all_filenames` removes filename-only fallback rows while preserving full-text docs
    store.set_setting("index_all_filenames", "false").unwrap();
    store.sync_filename_fallback_rows().unwrap();
    assert_eq!(store.status().unwrap().docs, 2);
    assert_eq!(store.search("项目汇报视频", 10, 0).unwrap().total, 0);
    assert_eq!(store.search("港口信息化", 10, 0).unwrap().total, 1);

    // Re-enabling restores all filename fallback rows cleanly without re-reading disk files
    store.set_setting("index_all_filenames", "true").unwrap();
    store.sync_filename_fallback_rows().unwrap();
    assert_eq!(store.status().unwrap().docs, 5);
    assert_eq!(store.search("项目汇报视频", 10, 0).unwrap().total, 1);

    // Local drive discovery & safe watch expansion sanity check
    let cfg = ScanConfig::default();
    let non_sys = expand_safe_watch_targets(Path::new("Z:\\Archive"), &cfg);
    assert_eq!(non_sys.len(), 1);
    #[cfg(windows)]
    {
        let drives = list_local_drives();
        assert!(!drives.is_empty());
        let sys_drv = drives.iter().find(|d| d.is_system_drive).unwrap();
        let expanded = expand_safe_watch_targets(Path::new(&sys_drv.root_path), &cfg);
        assert!(!expanded.is_empty());
        // Must NEVER include C:\Windows or C:\ProgramData in recursive targets
        for (p, rec) in &expanded {
            if *rec {
                let low = p.to_string_lossy().to_ascii_lowercase();
                assert!(!low.ends_with("\\windows"), "must skip Windows: {low}");
                assert!(
                    !low.ends_with("\\programdata"),
                    "must skip ProgramData: {low}"
                );
                assert!(!low.ends_with("\\appdata"), "must skip AppData: {low}");
            }
        }
    }

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
