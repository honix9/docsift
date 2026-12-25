//! Filesystem directory scanner producing file metadata entries without reading file contents.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::UNIX_EPOCH;

use crate::errkind::{AppError, ErrorKind};

/// Per-directory ignore filename supporting `.gitignore`-style exclusion patterns.
pub const IGNORE_FILE_NAME: &str = ".wispseekignore";
/// Legacy ignore filenames recognized for backward compatibility with earlier releases.
const LEGACY_IGNORE_FILE_NAMES: &[&str] = &[".suowenignore", ".docsiftignore"];

/// Default directory names excluded from scanning to protect SSD/HDD health and privacy.
pub const DEFAULT_EXCLUDE_DIRS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windows",
    "winsxs",
    "recovery",
    "perflogs",
    "msocache",
    "config.msi",
    "windowsapps",
    "wpsystem",
    "wudownloadcache",
    "$windows.~bt",
    "$windows.~ws",
    "$360section",
    "360sandbox",
    "360recyclebin",
    "boot",
    "wsl",
    "mydrivers",
    "inetpub",
    "node_modules",
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    ".venv",
    "venv",
    "appdata",
    "programdata",
    "program files",
    "program files (x86)",
    ".cache",
    ".cargo",
    ".rustup",
    ".gradle",
    ".m2",
    ".npm",
    ".pnpm-store",
    ".nuget",
    "dist",
    "build",
    "target",
    ".idea",
    ".vscode",
    ".ssh",
    ".gnupg",
    ".aws",
    "steamlibrary",
    "steamapps",
    "epic games",
    "riot games",
    "xboxgames",
    "wegameapps",
    "crashdumps",
    "code cache",
    "gpucache",
    "shadercache",
    "msgattach",
];

/// Metadata snapshot of a single discovered regular file.
#[derive(Debug, Clone, PartialEq)]
pub struct ScannedFile {
    /// Absolute or normalized path to the file.
    pub path: PathBuf,
    /// File length in bytes.
    pub size: u64,
    /// Last modification timestamp in seconds since UNIX epoch.
    pub mtime: f64,
    /// Platform file identifier (inode on Unix, creation timestamp fingerprint on Windows).
    pub inode: u64,
    /// True when Windows marks this entry as an offline / cloud-only placeholder (e.g. OneDrive).
    pub is_cloud: bool,
}

/// Non-fatal error encountered while traversing a directory or inspecting an entry.
#[derive(Debug)]
pub struct ScanIssue {
    /// Path where the error occurred.
    pub path: PathBuf,
    /// Classified error details.
    pub error: AppError,
}

/// Summary and results of a scan pass over one or more root directories.
#[derive(Debug, Default)]
pub struct ScanOutput {
    /// Discovered regular files passing exclusion rules.
    pub files: Vec<ScannedFile>,
    /// Count of skipped symlinks (files or directories).
    pub symlinks_skipped: usize,
    /// Count of excluded files or directories.
    pub excluded: usize,
    /// Non-fatal traversal or metadata issues.
    pub issues: Vec<ScanIssue>,
}

/// Configuration controlling directory traversal and exclusion rules.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    /// Lowercased directory names to skip during traversal.
    pub exclude_dirs: HashSet<String>,
    /// Lowercased file extensions (with leading dot, e.g. `.tmp`) to skip.
    pub exclude_exts: HashSet<String>,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            exclude_dirs: DEFAULT_EXCLUDE_DIRS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            exclude_exts: HashSet::new(),
        }
    }
}

impl ScanConfig {
    /// Adds a directory name (case-insensitive) to the exclusion set.
    pub fn exclude_dir(&mut self, name: impl AsRef<str>) {
        self.exclude_dirs.insert(name.as_ref().to_lowercase());
    }

    /// Adds a file extension (case-insensitive, normalized with leading `.`) to the exclusion set.
    pub fn exclude_ext(&mut self, ext: impl AsRef<str>) {
        let raw = ext.as_ref().trim().to_lowercase();
        if raw.is_empty() {
            return;
        }
        let normalized = if raw.starts_with('.') {
            raw
        } else {
            format!(".{raw}")
        };
        self.exclude_exts.insert(normalized);
    }

    /// Reports whether the directory name should be skipped.
    /// Dot-prefixed directories (e.g. `.git`, `.cache`, `.cargo`, `.gemini`, `.venv`) are skipped
    /// by default to avoid developer/AI toolchain caches during full-disk indexing.
    pub fn is_dir_excluded(&self, name: &str) -> bool {
        if name.starts_with('.') && name.len() > 1 {
            return true;
        }
        self.exclude_dirs.contains(&name.to_lowercase())
    }

    /// Reports whether the file path's extension should be skipped.
    pub fn is_ext_excluded(&self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let dot_ext = format!(".{}", ext.to_lowercase());
        self.exclude_exts.contains(&dot_ext)
    }
}

#[derive(Debug, Default, Clone)]
struct LocalIgnoreRules {
    dir_names: Vec<String>,
    file_suffixes: Vec<String>,
    exact_names: Vec<String>,
    substrings: Vec<String>,
}

impl LocalIgnoreRules {
    fn extend_from_file(&mut self, ignore_path: &Path) {
        let Ok(raw) = fs::read_to_string(ignore_path) else {
            return;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let low = trimmed.to_ascii_lowercase();
            if let Some(dir) = low.strip_suffix('/') {
                if !dir.is_empty() {
                    self.dir_names.push(dir.to_string());
                }
            } else if let Some(suf) = low.strip_prefix('*') {
                if !suf.is_empty() {
                    self.file_suffixes.push(suf.to_string());
                }
            } else if low.contains('/') || low.contains('\\') {
                self.substrings.push(low.replace('\\', "/"));
            } else {
                self.exact_names.push(low);
            }
        }
    }

    fn matches_dir(&self, name: &str, full_path: &Path) -> bool {
        if self.dir_names.is_empty() && self.exact_names.is_empty() && self.substrings.is_empty() {
            return false;
        }
        let low = name.to_ascii_lowercase();
        if self.dir_names.iter().any(|d| d == &low) || self.exact_names.iter().any(|e| e == &low) {
            return true;
        }
        if !self.substrings.is_empty() {
            let norm = full_path
                .to_string_lossy()
                .to_lowercase()
                .replace('\\', "/");
            if self.substrings.iter().any(|s| norm.contains(s)) {
                return true;
            }
        }
        false
    }

    fn matches_file(&self, name: &str, full_path: &Path) -> bool {
        if self.file_suffixes.is_empty()
            && self.exact_names.is_empty()
            && self.substrings.is_empty()
        {
            return false;
        }
        let low = name.to_ascii_lowercase();
        if self.exact_names.iter().any(|e| e == &low)
            || self.file_suffixes.iter().any(|s| low.ends_with(s))
        {
            return true;
        }
        if !self.substrings.is_empty() {
            let norm = full_path
                .to_string_lossy()
                .to_lowercase()
                .replace('\\', "/");
            if self.substrings.iter().any(|s| norm.contains(s)) {
                return true;
            }
        }
        false
    }
}

/// Reports whether `meta` represents a Windows NTFS reparse point (junction/symlink/mount point)
/// or a hidden+system OS directory (e.g. `$Recycle.Bin`, `Boot`, `360SANDBOX`).
#[cfg(windows)]
pub fn is_windows_special_dir(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0002;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0004;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let attrs = meta.file_attributes();
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM))
            == (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)
}

#[cfg(not(windows))]
pub fn is_windows_special_dir(_meta: &fs::Metadata) -> bool {
    false
}

/// Reports whether `meta` marks a Windows cloud-only placeholder (e.g. OneDrive Files On-Demand)
/// without issuing an additional filesystem metadata syscall.
#[cfg(windows)]
pub fn is_cloud_placeholder_meta(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    let a = meta.file_attributes();
    (a & (FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS))
        != 0
}

/// Non-Windows stub for metadata cloud placeholder detection.
#[cfg(not(windows))]
pub fn is_cloud_placeholder_meta(_meta: &fs::Metadata) -> bool {
    false
}

/// Reports whether `path` is a Windows cloud-only placeholder (e.g. OneDrive Files On-Demand)
/// whose body read would stall indexing by triggering an internet download.
#[cfg(windows)]
pub fn is_cloud_placeholder(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| is_cloud_placeholder_meta(&m))
        .unwrap_or(false)
}

/// Non-Windows stub for cloud placeholder detection.
#[cfg(not(windows))]
pub fn is_cloud_placeholder(_path: &Path) -> bool {
    false
}

/// Deduplicates overlapping root paths so a child folder (e.g. `C:\Users\Me\Desktop`) is not
/// scanned twice when its ancestor drive (`C:\`) is also configured.
fn deduplicate_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut sorted: Vec<PathBuf> = roots.to_vec();
    sorted.sort_by_key(|p| p.as_os_str().len());
    let mut out: Vec<PathBuf> = Vec::with_capacity(sorted.len());
    for candidate in sorted {
        let cand_low = candidate.to_string_lossy().to_ascii_lowercase();
        let covered = out.iter().any(|anc| {
            let anc_low = anc.to_string_lossy().to_ascii_lowercase();
            if cand_low == anc_low {
                return true;
            }
            let prefix = if anc_low.ends_with('\\') || anc_low.ends_with('/') {
                anc_low
            } else {
                format!("{anc_low}\\")
            };
            cand_low.starts_with(&prefix)
        });
        if !covered {
            out.push(candidate);
        }
    }
    out
}

/// Walks all provided root directories without following symlinks and collects file metadata.
/// Automatically respects per-directory `.wispseekignore` files when present.
pub fn scan_roots(roots: &[PathBuf], config: &ScanConfig) -> ScanOutput {
    scan_roots_with_control(roots, config, None, None)
}

/// Visits one directory in a single `read_dir` pass (zero extra pre-stat syscalls for ignore files),
/// appending discovered regular files to `output` and child directories to `child_dirs`.
fn scan_single_directory(
    dir: PathBuf,
    parent_rules: &Arc<LocalIgnoreRules>,
    config: &ScanConfig,
    cancel: Option<&AtomicBool>,
    output: &mut ScanOutput,
    child_dirs: &mut Vec<(PathBuf, Arc<LocalIgnoreRules>)>,
) -> usize {
    let entries_iter = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(err) => {
            output.issues.push(ScanIssue {
                path: dir,
                error: AppError::with_source(ErrorKind::Io, "read directory failed", err),
            });
            return 0;
        }
    };

    let mut raw_entries: Vec<fs::DirEntry> = Vec::new();
    let mut ignore_paths: Vec<PathBuf> = Vec::new();
    for entry_res in entries_iter {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return 0;
        }
        match entry_res {
            Ok(e) => {
                if let Some(name) = e.file_name().to_str() {
                    if name.eq_ignore_ascii_case(IGNORE_FILE_NAME)
                        || LEGACY_IGNORE_FILE_NAMES
                            .iter()
                            .any(|legacy| name.eq_ignore_ascii_case(legacy))
                    {
                        ignore_paths.push(e.path());
                        output.excluded += 1;
                        continue;
                    }
                }
                raw_entries.push(e);
            }
            Err(err) => {
                output.issues.push(ScanIssue {
                    path: dir.clone(),
                    error: AppError::with_source(ErrorKind::Io, "read directory entry failed", err),
                });
            }
        }
    }

    let rules = if ignore_paths.is_empty() {
        Arc::clone(parent_rules)
    } else {
        // Load legacy ignore files first, then `.wispseekignore` so current syntax takes precedence.
        ignore_paths.sort_by_key(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(IGNORE_FILE_NAME))
        });
        let mut next = (**parent_rules).clone();
        for p in &ignore_paths {
            next.extend_from_file(p);
        }
        Arc::new(next)
    };

    let mut added = 0usize;
    for entry in raw_entries {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            break;
        }
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(err) => {
                output.issues.push(ScanIssue {
                    path,
                    error: AppError::with_source(ErrorKind::Io, "inspect file type failed", err),
                });
                continue;
            }
        };

        if file_type.is_symlink() {
            output.symlinks_skipped += 1;
            continue;
        }

        if file_type.is_dir() {
            if let Some(name) = entry.file_name().to_str() {
                if config.is_dir_excluded(name) || rules.matches_dir(name, &path) {
                    output.excluded += 1;
                    continue;
                }
            }
            if let Ok(meta) = entry.metadata() {
                if is_windows_special_dir(&meta) {
                    output.symlinks_skipped += 1;
                    continue;
                }
            }
            child_dirs.push((path, Arc::clone(&rules)));
            continue;
        }

        if file_type.is_file() {
            if let Some(name) = entry.file_name().to_str() {
                if rules.matches_file(name, &path) {
                    output.excluded += 1;
                    continue;
                }
            }
            if config.is_ext_excluded(&path)
                || crate::secrets::sensitive_path_reason(&path).is_some()
            {
                output.excluded += 1;
                continue;
            }
            match entry.metadata() {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        output.symlinks_skipped += 1;
                        continue;
                    }
                    output.files.push(build_scanned_file(path, &meta));
                    added += 1;
                }
                Err(err) => {
                    output.issues.push(ScanIssue {
                        path,
                        error: AppError::with_source(
                            ErrorKind::Io,
                            "stat file metadata failed",
                            err,
                        ),
                    });
                }
            }
        }
    }
    added
}

/// Walks all provided root directories with optional cancellation, parallel subtree traversal,
/// and streaming discovery progress callbacks.
pub fn scan_roots_with_control(
    roots: &[PathBuf],
    config: &ScanConfig,
    cancel: Option<&AtomicBool>,
    on_progress: Option<&dyn Fn(usize)>,
) -> ScanOutput {
    let mut output = ScanOutput::default();
    let empty_rules = Arc::new(LocalIgnoreRules::default());
    let mut seed_queue: std::collections::VecDeque<(PathBuf, Arc<LocalIgnoreRules>)> =
        std::collections::VecDeque::new();
    let deduped = deduplicate_roots(roots);

    for root in &deduped {
        let meta = match fs::symlink_metadata(root) {
            Ok(m) => m,
            Err(err) => {
                output.issues.push(ScanIssue {
                    path: root.clone(),
                    error: AppError::with_source(ErrorKind::Io, "stat scan root failed", err),
                });
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            output.symlinks_skipped += 1;
            continue;
        }
        if meta.is_file() {
            if config.is_ext_excluded(root) || crate::secrets::sensitive_path_reason(root).is_some()
            {
                output.excluded += 1;
            } else {
                output.files.push(build_scanned_file(root.clone(), &meta));
            }
            continue;
        }
        if meta.is_dir() {
            seed_queue.push_back((root.clone(), Arc::clone(&empty_rules)));
        }
    }

    // Broaden top levels (BFS up to 64 subdirs) so parallel workers balance cleanly across large drives.
    const PARALLEL_SEED_TARGET: usize = 64;
    let mut next_report = 1_000usize;
    while !seed_queue.is_empty() && seed_queue.len() < PARALLEL_SEED_TARGET {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return output;
        }
        let Some((dir, rules)) = seed_queue.pop_front() else {
            break;
        };
        let mut children = Vec::new();
        scan_single_directory(dir, &rules, config, cancel, &mut output, &mut children);
        for child in children {
            seed_queue.push_back(child);
        }
        if let Some(cb) = on_progress {
            if output.files.len() >= next_report {
                cb(output.files.len());
                next_report = output.files.len() + 1_000;
            }
        }
    }

    if seed_queue.is_empty() {
        return output;
    }

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2)
        .min(seed_queue.len());

    if worker_count <= 1 {
        let mut stack: Vec<(PathBuf, Arc<LocalIgnoreRules>)> = seed_queue.into_iter().collect();
        while let Some((dir, rules)) = stack.pop() {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                break;
            }
            scan_single_directory(dir, &rules, config, cancel, &mut output, &mut stack);
            if let Some(cb) = on_progress {
                if output.files.len() >= next_report {
                    cb(output.files.len());
                    next_report = output.files.len() + 1_000;
                }
            }
        }
        return output;
    }

    let shared_seeds = Mutex::new(Vec::from(seed_queue));
    let (prog_tx, prog_rx) = mpsc::channel::<usize>();
    let base_found = output.files.len();

    let worker_outputs: Vec<ScanOutput> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let tx = prog_tx.clone();
            let seeds_ref = &shared_seeds;
            handles.push(scope.spawn(move || {
                let mut local = ScanOutput::default();
                let mut local_stack: Vec<(PathBuf, Arc<LocalIgnoreRules>)> = Vec::new();
                let mut unreported = 0usize;
                loop {
                    if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                        break;
                    }
                    let next_seed = seeds_ref.lock().ok().and_then(|mut g| g.pop());
                    let Some(seed) = next_seed else {
                        break;
                    };
                    local_stack.push(seed);
                    while let Some((dir, rules)) = local_stack.pop() {
                        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                            local_stack.clear();
                            break;
                        }
                        let added = scan_single_directory(
                            dir,
                            &rules,
                            config,
                            cancel,
                            &mut local,
                            &mut local_stack,
                        );
                        unreported += added;
                        if unreported >= 500 {
                            let _ = tx.send(unreported);
                            unreported = 0;
                        }
                    }
                }
                if unreported > 0 {
                    let _ = tx.send(unreported);
                }
                local
            }));
        }
        drop(prog_tx);

        // Drain live progress on the caller thread so non-Sync `on_progress` closures work safely.
        let mut total_found = base_found;
        for delta in prog_rx {
            total_found += delta;
            if let Some(cb) = on_progress {
                if total_found >= next_report {
                    cb(total_found);
                    next_report = total_found + 1_000;
                }
            }
        }

        let mut parts = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(part) = h.join() {
                parts.push(part);
            }
        }
        parts
    });

    for mut part in worker_outputs {
        output.files.append(&mut part.files);
        output.symlinks_skipped += part.symlinks_skipped;
        output.excluded += part.excluded;
        output.issues.append(&mut part.issues);
    }

    output
}

fn build_scanned_file(path: PathBuf, meta: &fs::Metadata) -> ScannedFile {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    ScannedFile {
        path,
        size: meta.len(),
        mtime,
        inode: file_inode_fingerprint(meta),
        is_cloud: is_cloud_placeholder_meta(meta),
    }
}

#[cfg(unix)]
fn file_inode_fingerprint(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.ino()
}

#[cfg(windows)]
fn file_inode_fingerprint(meta: &fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    meta.creation_time()
}

#[cfg(not(any(unix, windows)))]
fn file_inode_fingerprint(_meta: &fs::Metadata) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "wispseek-scanner-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn scans_ten_thousand_files_accurately() {
        let root = make_temp_dir("10k");
        for bucket in 0..20 {
            let sub = root.join(format!("d{bucket:02}"));
            fs::create_dir_all(&sub).expect("create subdir");
            for i in 0..500 {
                let p = sub.join(format!("f{i:03}.txt"));
                fs::write(&p, "a").expect("write file");
            }
        }

        let out = scan_roots(std::slice::from_ref(&root), &ScanConfig::default());
        assert_eq!(out.files.len(), 10_000);
        assert!(out.issues.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn excludes_configured_dirs_and_extensions() {
        let root = make_temp_dir("exclude");
        let keep_dir = root.join("docs");
        let ignored_default = root.join("node_modules");
        let ignored_custom = root.join("secret_dir");
        fs::create_dir_all(&keep_dir).expect("create docs");
        fs::create_dir_all(&ignored_default).expect("create node_modules");
        fs::create_dir_all(&ignored_custom).expect("create secret_dir");

        fs::write(keep_dir.join("note.txt"), "hello").expect("write note");
        fs::write(keep_dir.join("junk.tmp"), "temp").expect("write tmp");
        fs::write(ignored_default.join("pkg.txt"), "pkg").expect("write pkg");
        fs::write(ignored_custom.join("hidden.txt"), "hidden").expect("write hidden");

        let mut cfg = ScanConfig::default();
        cfg.exclude_dir("secret_dir");
        cfg.exclude_ext(".tmp");

        let out = scan_roots(std::slice::from_ref(&root), &cfg);
        assert_eq!(out.files.len(), 1);
        assert!(out.files[0].path.ends_with("note.txt"));
        assert!(out.excluded >= 3);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn does_not_follow_symlinks() {
        let root = make_temp_dir("symlink");
        let outside = make_temp_dir("symlink-outside");
        let real_file = root.join("real.txt");
        let outside_file = outside.join("outside.txt");
        fs::write(&real_file, "real").expect("write real");
        fs::write(&outside_file, "outside").expect("write outside");

        let file_link = root.join("link.txt");
        let dir_link = root.join("linked_dir");

        #[cfg(windows)]
        let link_created = std::os::windows::fs::symlink_file(&outside_file, &file_link).is_ok()
            && std::os::windows::fs::symlink_dir(&outside, &dir_link).is_ok();

        #[cfg(unix)]
        let link_created = std::os::unix::fs::symlink(&outside_file, &file_link).is_ok()
            && std::os::unix::fs::symlink(&outside, &dir_link).is_ok();

        assert!(
            link_created,
            "expected symlink creation to succeed in test environment"
        );

        let out = scan_roots(std::slice::from_ref(&root), &ScanConfig::default());
        assert_eq!(out.files.len(), 1);
        assert!(out.files[0].path.ends_with("real.txt"));
        assert_eq!(out.symlinks_skipped, 2);

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }
}
