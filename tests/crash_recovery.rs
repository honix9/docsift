//! Integration test verifying M2-3 crash recovery after hard process termination.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wispseek::index::Store;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-crash-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn recovers_cleanly_after_mid_index_kill() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");
    let db_path = db_dir.join("crash.db");

    for b in 0..10 {
        let sub = root.join(format!("b{b:02}"));
        fs::create_dir_all(&sub).expect("subdir");
        for i in 0..250 {
            let p = sub.join(format!("f{i:03}.txt"));
            fs::write(&p, format!("crash recovery test alpha beta doc {b}_{i}")).expect("write");
        }
    }

    let exe = env!("CARGO_BIN_EXE_wispseek");
    let mut child = Command::new(exe)
        .arg("index")
        .arg("--db")
        .arg(&db_path)
        .arg("--roots")
        .arg(&root)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn indexer");

    // Terminate mid-flight to simulate sudden crash/power loss.
    thread::sleep(Duration::from_millis(80));
    let _ = child.kill();
    let _ = child.wait();

    // Reopen database, verify SQLite WAL integrity, and finish scanning without duplicates.
    let mut store = Store::open(&db_path).expect("reopen after crash");
    assert!(
        store.integrity_check().expect("integrity check"),
        "PRAGMA integrity_check must return ok after crash"
    );
    store.add_root(&root).expect("ensure root");
    let _stats = store.scan().expect("resume scan");
    let status = store.status().expect("status");
    assert_eq!(status.files, 2_500);
    assert_eq!(status.docs, 2_500);

    // Subsequent scan must be idempotent.
    let again = store.scan().expect("idempotent scan");
    assert_eq!(again.indexed, 0);
    assert_eq!(again.updated, 0);
    assert_eq!(again.removed, 0);

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
