//! End-to-end integration tests for WispSeek v0.8.0:
//! - Two-lane fast/slow indexing ordering (`FastLane` text/docs finish before `SlowLane` >=4 MiB / OCR)
//! - Responsive mid-scan cancellation preserving committed batches & DB integrity
//! - FTS5 segment merge + WAL truncate + SQLite VACUUM (`Store::optimize` & `wispseek optimize`)

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::index::{ScanPhase, Store};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v080-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn v080_fast_slow_lanes_mid_scan_cancel_and_optimize_reclaim() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    // 1. Seed 600 small text files (fast lane, > 1 batch of 512) + 1 large 4.2 MiB file (slow lane)
    for i in 0..600 {
        fs::write(
            root.join(format!("fast_{i:04}.txt")),
            format!("fast_lane_doc_{i} alpha_keyword 2026"),
        )
        .expect("write fast");
    }
    let heavy_payload = format!(
        "slow_lane_heavy_marker_2026 {}",
        "heavy_padding_content ".repeat(200_000)
    );
    assert!(heavy_payload.len() > 4 * 1024 * 1024);
    fs::write(root.join("heavy_big.txt"), heavy_payload).expect("write heavy");

    let db_path = db_dir.join("v080.db");
    let mut store = Store::open(&db_path).expect("open");
    store.add_root(&root).expect("add root");

    // A. Cancel immediately after the first committed FastLane batch (512 files)
    let cancel = AtomicBool::new(false);
    let phases_seen: Mutex<Vec<ScanPhase>> = Mutex::new(Vec::new());
    let cancel_cb = |p: wispseek::index::ScanProgress| {
        phases_seen.lock().unwrap().push(p.phase);
        if p.done >= 512 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let s1 = store
        .scan_with_control(false, Some(&cancel), Some(&cancel_cb))
        .expect("cancelled scan");
    assert!(s1.cancelled, "expected scan to report cancelled=true");
    assert_eq!(
        s1.indexed, 512,
        "expected first batch of 512 committed cleanly"
    );
    assert!(store.integrity_check().expect("integrity"));
    assert_eq!(
        *phases_seen.lock().unwrap(),
        vec![ScanPhase::FastLane],
        "cancel after fast batch should stop before slow lane"
    );

    // B. Resume cleanly without cancel: remaining fast files finish BEFORE slow lane!
    let resume_phases: Mutex<Vec<ScanPhase>> = Mutex::new(Vec::new());
    let resume_cb = |p: wispseek::index::ScanProgress| {
        resume_phases.lock().unwrap().push(p.phase);
    };
    let s2 = store
        .scan_with_control(false, None, Some(&resume_cb))
        .expect("resume scan");
    assert!(!s2.cancelled);
    assert_eq!(
        s2.indexed, 89,
        "expected remaining 88 fast + 1 heavy indexed"
    );
    assert_eq!(
        *resume_phases.lock().unwrap(),
        vec![ScanPhase::FastLane, ScanPhase::SlowLane],
        "expected FastLane to complete before SlowLane"
    );
    assert_eq!(
        store
            .search("slow_lane_heavy_marker_2026", 5, 0)
            .expect("heavy hit")
            .total,
        1
    );

    // C. Delete 550 files and run optimize() to reclaim space cleanly
    for i in 0..550 {
        let _ = fs::remove_file(root.join(format!("fast_{i:04}.txt")));
    }
    let s3 = store.scan().expect("rescan after delete");
    assert_eq!(s3.removed, 550);

    let rep = store.optimize().expect("optimize");
    assert!(rep.after_bytes > 0);
    assert!(rep.after_bytes <= rep.before_bytes);
    assert!(store.integrity_check().expect("integrity after optimize"));
    drop(store);

    // D. CLI `wispseek optimize --db ...` returns valid JSON report
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_wispseek"));
    let out = Command::new(&exe)
        .args(["optimize", "--db", db_path.to_str().unwrap()])
        .output()
        .expect("run cli optimize");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"after_bytes\""), "got: {stdout}");

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
