//! Event-driven filesystem watcher with debounced batching and reconciliation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{
    Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
};

use crate::errkind::{AppError, ErrorKind};
use crate::index::{ScanStats, Store};

/// Configuration for debounced file watching and periodic reconciliation.
#[derive(Debug, Clone)]
pub struct WatchConfig {
    /// Quiet window used to coalesce bursts of edits before flushing to SQLite.
    pub debounce: Duration,
    /// Interval between full background reconciliations (`None` disables timer).
    pub reconcile_interval: Option<Duration>,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(350),
            reconcile_interval: Some(Duration::from_secs(600)),
        }
    }
}

/// Active background watcher that applies debounced incremental updates to a shared [`Store`].
pub struct WatchHandle {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    _watcher: RecommendedWatcher,
    worker: Option<JoinHandle<()>>,
}

impl WatchHandle {
    /// Starts watching all configured roots in `store` and spawns the debounced flush worker.
    pub fn start(store: Arc<Mutex<Store>>, config: WatchConfig) -> Result<Self, AppError> {
        let (roots, scan_cfg) = {
            let mut guard = store.lock().map_err(|_| {
                AppError::new(ErrorKind::Internal, "store mutex poisoned before watch")
            })?;
            let roots = guard.roots()?;
            let cfg = guard.scan_config_mut().clone();
            (roots, cfg)
        };

        let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher = RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            NotifyConfig::default(),
        )
        .map_err(|err| AppError::with_source(ErrorKind::Io, "create filesystem watcher", err))?;

        for root in &roots {
            let targets = crate::disks::expand_safe_watch_targets(root, &scan_cfg);
            let is_expanded = targets.len() > 1;
            for (target_path, recursive) in targets {
                let mode = if recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                };
                if let Err(err) = watcher.watch(&target_path, mode) {
                    // When watching expanded system-drive folders, skip inaccessible OS folders gracefully.
                    if !is_expanded {
                        return Err(AppError::with_source(
                            ErrorKind::Io,
                            format!("watch root {}", target_path.display()),
                            err,
                        ));
                    }
                }
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let paused_bg = Arc::clone(&paused);

        let worker = thread::Builder::new()
            .name("wispseek-watch-flusher".to_string())
            .spawn(move || {
                watch_loop(store, rx, stop_bg, paused_bg, config);
            })
            .map_err(|err| {
                AppError::with_source(ErrorKind::Internal, "spawn watcher worker thread", err)
            })?;

        Ok(Self {
            stop,
            paused,
            _watcher: watcher,
            worker: Some(worker),
        })
    }

    /// Pauses incremental index writes while continuing to buffer changed paths.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    /// Resumes incremental index writes.
    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    /// Reports whether incremental indexing is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Stops the background watcher thread cleanly (blocking until it exits).
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    /// Signals the background watcher thread to exit without blocking the caller (ideal for UI threads).
    pub fn stop_async(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = thread::spawn(move || {
                let _ = handle.join();
            });
        }
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn worker_exe_for_watcher() -> Option<PathBuf> {
    let exe = crate::subproc::current_worker_executable()?;
    let sibling = exe.with_file_name("wispseek.exe");
    if sibling.exists() {
        Some(sibling)
    } else {
        Some(exe)
    }
}

/// Returns `true` for read-only access events that can never alter indexable content.
fn is_ignorable_event(event: &Event) -> bool {
    matches!(event.kind, EventKind::Access(_))
}

/// Returns `true` for transient Office/WPS lock files and browser partial-download files
/// created during atomic saves that would otherwise churn SQLite needlessly.
fn is_transient_temp_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("~$") || lower.starts_with("~wrl") || lower.starts_with(".~lock.") {
        return true;
    }
    matches!(
        Path::new(&lower).extension().and_then(|e| e.to_str()),
        Some("tmp" | "crdownload" | "part" | "partial" | "download")
    )
}

fn watch_loop(
    store: Arc<Mutex<Store>>,
    rx: mpsc::Receiver<notify::Result<Event>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    config: WatchConfig,
) {
    let mut pending: HashSet<PathBuf> = HashSet::new();
    let mut first_event_at: Option<Instant> = None;
    let mut last_event_at: Option<Instant> = None;
    let mut last_reconcile = Instant::now();
    let poll_slice = Duration::from_millis(50);
    // Cap coalescing latency so continuous writes (e.g. an active log file) cannot starve flushing.
    let max_coalesce = config
        .debounce
        .saturating_mul(6)
        .max(Duration::from_secs(2));

    // Open a dedicated SQLite WAL writer connection for on-disk databases so watcher writes
    // and periodic reconciles NEVER block the GUI/API reader store mutex!
    let db_path = store
        .lock()
        .ok()
        .map(|g| g.db_path().to_string())
        .unwrap_or_default();
    let mut bg_store = if !db_path.is_empty() && db_path != ":memory:" {
        Store::open(&db_path).ok().map(|mut s| {
            if let Some(w) = worker_exe_for_watcher() {
                s.set_worker_exe(w);
            }
            s
        })
    } else {
        None
    };

    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(poll_slice) {
            Ok(Ok(event)) => {
                if !is_ignorable_event(&event) {
                    let mut accepted = false;
                    for path in event.paths {
                        if !is_transient_temp_path(&path) {
                            pending.insert(path);
                            accepted = true;
                        }
                    }
                    if accepted {
                        let now = Instant::now();
                        if first_event_at.is_none() {
                            first_event_at = Some(now);
                        }
                        last_event_at = Some(now);
                    }
                }
            }
            Ok(Err(_)) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if paused.load(Ordering::Relaxed) {
            continue;
        }

        let debounce_elapsed = last_event_at
            .map(|t| t.elapsed() >= config.debounce)
            .unwrap_or(false);
        let max_wait_elapsed = first_event_at
            .map(|t| t.elapsed() >= max_coalesce)
            .unwrap_or(false);

        if !pending.is_empty() && (debounce_elapsed || max_wait_elapsed) {
            let batch: Vec<PathBuf> = pending.drain().collect();
            first_event_at = None;
            last_event_at = None;
            if let Some(ref mut s) = bg_store {
                let _ = apply_changed_paths(s, &batch);
            } else if let Ok(mut guard) = store.lock() {
                let _ = apply_changed_paths(&mut guard, &batch);
            }
        }

        if let Some(interval) = config.reconcile_interval {
            if last_reconcile.elapsed() >= interval {
                last_reconcile = Instant::now();
                if let Some(ref mut s) = bg_store {
                    let _ = s.scan_with_control(true, Some(&stop), None);
                } else if let Ok(mut guard) = store.lock() {
                    let _ = guard.scan_with_control(true, Some(&stop), None);
                }
            }
        }
    }
}

fn is_drive_root(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let t = raw.trim().trim_start_matches(r"\\?\");
    let b = t.as_bytes();
    (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || (b.len() == 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/'))
}

/// Applies a deduplicated batch of changed/deleted filesystem paths to `store`.
pub fn apply_changed_paths(store: &mut Store, paths: &[PathBuf]) -> Result<ScanStats, AppError> {
    let mut total = ScanStats::default();
    let mut need_full_reconcile = false;
    let has_drive_root = store
        .roots()
        .unwrap_or_default()
        .iter()
        .any(|r| is_drive_root(r));

    for path in paths {
        if is_transient_temp_path(path) || is_under_excluded_dir(path, store) {
            continue;
        }
        // Directory renames/deletes can affect many children; trigger a targeted reconcile
        // for small folder roots, but NEVER trigger a full-drive scan from a single dir tick!
        if path.is_dir() {
            if !has_drive_root {
                need_full_reconcile = true;
            }
            continue;
        }
        let s = store.upsert_or_remove_path(path)?;
        total.seen += s.seen;
        total.indexed += s.indexed;
        total.updated += s.updated;
        total.skipped += s.skipped;
        total.removed += s.removed;
        total.errors += s.errors;
    }

    if need_full_reconcile {
        let s = store.scan()?;
        total.seen += s.seen;
        total.indexed += s.indexed;
        total.updated += s.updated;
        total.skipped += s.skipped;
        total.removed += s.removed;
        total.errors += s.errors;
    }

    Ok(total)
}

fn is_under_excluded_dir(path: &Path, store: &mut Store) -> bool {
    let roots = store.roots().unwrap_or_default();
    let rel = roots
        .iter()
        .find_map(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    let parent = rel.parent().unwrap_or(Path::new(""));
    let cfg = store.scan_config_mut();
    parent.components().any(|comp| {
        comp.as_os_str()
            .to_str()
            .map(|name| cfg.is_dir_excluded(name))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "wispseek-watch-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn wait_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        cond()
    }

    #[test]
    fn coalescing_prunes_unchanged_files_filters_temps_and_cleans_deleted_dirs() {
        let root = make_temp_dir("coalesce-prune");
        let db_dir = make_temp_dir("coalesce-prune-db");
        let sub = root.join("sub_folder");
        fs::create_dir_all(&sub).expect("mkdir sub");

        let f_keep = root.join("report.txt");
        let f_nested = sub.join("nested_alpha.txt");
        fs::write(&f_keep, "unchanged_stable_token_2026").expect("write keep");
        fs::write(&f_nested, "nested_ghost_cleanup_token").expect("write nested");

        let mut store = Store::open(db_dir.join("watch.db")).expect("open");
        store.add_root(&root).expect("add root");
        store.scan().expect("initial scan");

        // 1) Duplicate events for an unchanged file must be pruned via (size, mtime, inode).
        let s_prune =
            apply_changed_paths(&mut store, std::slice::from_ref(&f_keep)).expect("prune");
        assert_eq!(s_prune.skipped, 1, "unchanged file should be skipped");
        assert_eq!(s_prune.updated, 0, "unchanged file must not rewrite DB");

        // 2) Transient Office/WPS lock & temp files must be ignored completely.
        assert!(is_transient_temp_path(Path::new("C:\\docs\\~$report.docx")));
        assert!(is_transient_temp_path(Path::new("C:\\docs\\~WRL0001.tmp")));
        assert!(is_transient_temp_path(Path::new("C:\\docs\\dl.crdownload")));
        assert!(!is_transient_temp_path(Path::new("C:\\docs\\report.docx")));

        // 3) Deleting a directory removes nested indexed children immediately without full rescan.
        fs::remove_dir_all(&sub).expect("remove sub dir");
        let s_dir =
            apply_changed_paths(&mut store, std::slice::from_ref(&sub)).expect("remove dir prefix");
        assert_eq!(s_dir.removed, 1, "nested file should be removed");
        assert_eq!(
            store
                .search("nested_ghost_cleanup_token", 5, 0)
                .expect("q")
                .total,
            0
        );
        assert_eq!(
            store
                .search("unchanged_stable_token_2026", 5, 0)
                .expect("q")
                .total,
            1
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }

    #[test]
    fn watcher_reflects_create_modify_rename_delete_within_two_seconds() {
        let root = make_temp_dir("m2-1");
        let db_dir = make_temp_dir("m2-1-db");

        let mut store = Store::open(db_dir.join("watch.db")).expect("open db");
        store.add_root(&root).expect("add root");
        store.scan().expect("initial scan");
        let shared = Arc::new(Mutex::new(store));

        let handle = WatchHandle::start(
            Arc::clone(&shared),
            WatchConfig {
                debounce: Duration::from_millis(120),
                reconcile_interval: None,
            },
        )
        .expect("start watcher");

        // 1. Create
        let f1 = root.join("live.txt");
        fs::write(&f1, "initial_token_alpha").expect("create");
        assert!(
            wait_until(Duration::from_secs(2), || {
                shared
                    .lock()
                    .unwrap()
                    .search("initial_token_alpha", 5, 0)
                    .map(|r| r.total == 1)
                    .unwrap_or(false)
            }),
            "create event not indexed within 2s"
        );

        // 2. Modify
        fs::write(&f1, "modified_token_beta_longer").expect("modify");
        assert!(
            wait_until(Duration::from_secs(2), || {
                shared
                    .lock()
                    .unwrap()
                    .search("modified_token_beta_longer", 5, 0)
                    .map(|r| r.total == 1)
                    .unwrap_or(false)
            }),
            "modify event not indexed within 2s"
        );

        // 3. Rename
        let f2 = root.join("renamed.txt");
        fs::rename(&f1, &f2).expect("rename");
        assert!(
            wait_until(Duration::from_secs(2), || {
                shared
                    .lock()
                    .unwrap()
                    .search("modified_token_beta_longer", 5, 0)
                    .map(|r| r.total == 1 && r.hits[0].path.ends_with("renamed.txt"))
                    .unwrap_or(false)
            }),
            "rename event not reflected within 2s"
        );

        // 4. Delete
        fs::remove_file(&f2).expect("delete");
        assert!(
            wait_until(Duration::from_secs(2), || {
                shared
                    .lock()
                    .unwrap()
                    .search("modified_token_beta_longer", 5, 0)
                    .map(|r| r.total == 0)
                    .unwrap_or(false)
            }),
            "delete event not reflected within 2s"
        );

        handle.stop();
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }

    #[test]
    fn reconcile_converges_after_offline_hundred_file_mutations() {
        let root = make_temp_dir("m2-2");
        let db_dir = make_temp_dir("m2-2-db");

        for i in 0..100 {
            fs::write(root.join(format!("base_{i:03}.txt")), format!("orig {i}")).expect("write");
        }

        let mut store = Store::open(db_dir.join("reconcile.db")).expect("open");
        store.add_root(&root).expect("add root");
        store.scan().expect("scan 1");

        // Offline mutations while watcher is NOT running:
        // 30 deleted, 30 modified, 20 renamed, 20 newly created.
        for i in 0..30 {
            fs::remove_file(root.join(format!("base_{i:03}.txt"))).expect("del");
        }
        for i in 30..60 {
            fs::write(
                root.join(format!("base_{i:03}.txt")),
                format!("offline_updated_{i} extra"),
            )
            .expect("mod");
        }
        for i in 60..80 {
            fs::rename(
                root.join(format!("base_{i:03}.txt")),
                root.join(format!("moved_{i:03}.txt")),
            )
            .expect("ren");
        }
        for i in 0..20 {
            fs::write(
                root.join(format!("new_{i:03}.txt")),
                format!("brand_new_{i}"),
            )
            .expect("new");
        }

        store.scan().expect("reconcile scan");

        let disk: HashSet<String> = fs::read_dir(&root)
            .expect("rd")
            .filter_map(|e| e.ok())
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect();
        let indexed: HashSet<String> = store
            .list_tracked_files()
            .expect("tracked")
            .into_iter()
            .filter(|(_, status)| *status == 0)
            .map(|(p, _)| p)
            .collect();

        assert_eq!(disk, indexed);
        assert_eq!(disk.len(), 90);
        assert_eq!(
            store.search("offline_updated_45", 5, 0).expect("q").total,
            1
        );
        assert_eq!(store.search("brand_new_12", 5, 0).expect("q").total, 1);

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }

    #[test]
    fn randomized_thousand_ops_consistency_converges_with_zero_mismatch() {
        let root = make_temp_dir("m2-4");
        let db_dir = make_temp_dir("m2-4-db");
        let mut names: Vec<String> = Vec::new();
        for i in 0..500 {
            let name = format!("f{i:04}.txt");
            fs::write(root.join(&name), format!("alpha beta doc_{i}")).expect("seed");
            names.push(name);
        }

        let mut store = Store::open(db_dir.join("stress.db")).expect("open");
        store.add_root(&root).expect("add root");
        store.scan().expect("initial scan");

        let mut rng: u64 = 42;
        for step in 0..1_000usize {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let op = (rng >> 33) % 4;
            match op {
                0 => {
                    let name = format!("c{step}.txt");
                    fs::write(root.join(&name), format!("created gamma {step}")).expect("create");
                    names.push(name);
                }
                1 if !names.is_empty() => {
                    let idx = ((rng >> 17) as usize) % names.len();
                    let name = names.swap_remove(idx);
                    let _ = fs::remove_file(root.join(name));
                }
                2 if !names.is_empty() => {
                    let idx = ((rng >> 17) as usize) % names.len();
                    let old = names[idx].clone();
                    let new_name = format!("r{step}.txt");
                    if fs::rename(root.join(&old), root.join(&new_name)).is_ok() {
                        names[idx] = new_name;
                    }
                }
                _ if !names.is_empty() => {
                    let idx = ((rng >> 17) as usize) % names.len();
                    let _ = fs::write(root.join(&names[idx]), format!("delta_trunc_{step}"));
                }
                _ => {}
            }
        }

        store.scan().expect("rescan after 1000 ops");

        let disk: HashSet<String> = fs::read_dir(&root)
            .expect("rd")
            .filter_map(|e| e.ok())
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect();
        let indexed: HashSet<String> = store
            .list_tracked_files()
            .expect("tracked")
            .into_iter()
            .filter(|(_, s)| *s == 0)
            .map(|(p, _)| p)
            .collect();

        let missing: Vec<_> = disk.difference(&indexed).collect();
        let extra: Vec<_> = indexed.difference(&disk).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "consistency mismatch: missing={} extra={}",
            missing.len(),
            extra.len()
        );
        assert!(store.integrity_check().expect("integrity"));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&db_dir);
    }
}
