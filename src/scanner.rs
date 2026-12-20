//! Filesystem directory scanner producing file metadata entries without reading file contents.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use crate::errkind::{AppError, ErrorKind};

/// Per-directory ignore filename supporting `.gitignore`-style exclusion patterns.
pub const IGNORE_FILE_NAME: &str = ".docsiftignore";

/// Default directory names excluded from scanning to protect SSD/HDD health and privacy.
pub const DEFAULT_EXCLUDE_DIRS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windows",
    "winsxs",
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
    "dist",
    "build",
    "target",
    ".idea",
    ".vscode",
    ".ssh",
    ".gnupg",
    ".aws",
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
    pub fn is_dir_excluded(&self, name: &str) -> bool {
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

/// Walks all provided root directories without following symlinks and collects file metadata.
/// Automatically respects per-directory `.docsiftignore` files when present.
pub fn scan_roots(roots: &[PathBuf], config: &ScanConfig) -> ScanOutput {
    let mut output = ScanOutput::default();
    let empty_rules = Rc::new(LocalIgnoreRules::default());
    let mut stack: Vec<(PathBuf, Rc<LocalIgnoreRules>)> = Vec::new();

    for root in roots {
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
            stack.push((root.clone(), Rc::clone(&empty_rules)));
        }
    }

    while let Some((dir, parent_rules)) = stack.pop() {
        let ignore_file = dir.join(IGNORE_FILE_NAME);
        let rules = if ignore_file.is_file() {
            let mut next = (*parent_rules).clone();
            next.extend_from_file(&ignore_file);
            Rc::new(next)
        } else {
            parent_rules
        };

        let entries = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(err) => {
                output.issues.push(ScanIssue {
                    path: dir,
                    error: AppError::with_source(ErrorKind::Io, "read directory failed", err),
                });
                continue;
            }
        };

        for entry_res in entries {
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    output.issues.push(ScanIssue {
                        path: dir.clone(),
                        error: AppError::with_source(
                            ErrorKind::Io,
                            "read directory entry failed",
                            err,
                        ),
                    });
                    continue;
                }
            };

            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(ft) => ft,
                Err(err) => {
                    output.issues.push(ScanIssue {
                        path,
                        error: AppError::with_source(
                            ErrorKind::Io,
                            "inspect file type failed",
                            err,
                        ),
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
                stack.push((path, Rc::clone(&rules)));
                continue;
            }

            if file_type.is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    if name.eq_ignore_ascii_case(IGNORE_FILE_NAME)
                        || rules.matches_file(name, &path)
                    {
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
                match fs::symlink_metadata(&path) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            output.symlinks_skipped += 1;
                            continue;
                        }
                        output.files.push(build_scanned_file(path, &meta));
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
            "docsift-scanner-{label}-{}-{nanos}",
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
