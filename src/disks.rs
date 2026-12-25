//! Local disk discovery and smart system-drive watch-target expansion (Windows native).

use std::fs;
use std::path::{Path, PathBuf};

use crate::scanner::ScanConfig;

/// Metadata for a detected local fixed storage volume (e.g. `C:\`, `D:\`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDrive {
    /// Uppercase drive letter (`'C'`, `'D'`, ...).
    pub letter: char,
    /// Root path string (e.g. `"C:\\"`).
    pub root_path: String,
    /// Optional volume label (e.g. `"工作资料"`).
    pub label: String,
    /// Total volume capacity in bytes (0 if unavailable).
    pub total_bytes: u64,
    /// Whether this volume is the Windows `%SystemDrive%` (usually `C:`).
    pub is_system_drive: bool,
}

impl LocalDrive {
    /// Formats a concise bilingual UI pill label for the Settings disk selector.
    pub fn display_label(&self, en: bool) -> String {
        let gb = self.total_bytes / (1024 * 1024 * 1024);
        if self.is_system_drive {
            if en {
                format!("{}: (System · Smart)", self.letter)
            } else {
                format!("{}: 系统盘(智能)", self.letter)
            }
        } else if !self.label.is_empty() {
            let short: String = self.label.chars().take(8).collect();
            format!("{}: {}", self.letter, short)
        } else if gb > 0 {
            format!("{}: ({gb} GB)", self.letter)
        } else if en {
            format!("{}: Data", self.letter)
        } else {
            format!("{}: 数据盘", self.letter)
        }
    }
}

/// Returns the Windows system drive uppercase letter (defaults to `'C'`).
pub fn system_drive_letter() -> char {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.chars().next())
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('C')
}

/// Reports whether `path` is the root of the Windows system drive (e.g. `C:\` or `C:`).
pub fn is_system_drive_root(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim().trim_start_matches(r"\\?\");
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[1] == b':' {
        return (bytes[0] as char).to_ascii_uppercase() == system_drive_letter();
    }
    if bytes.len() == 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
        return (bytes[0] as char).to_ascii_uppercase() == system_drive_letter();
    }
    false
}

/// Lists all ready local fixed drives on Windows (e.g. `C:\`, `D:\`, `E:\`).
#[cfg(windows)]
pub fn list_local_drives() -> Vec<LocalDrive> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    const DRIVE_FIXED: u32 = 3;

    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
        fn GetVolumeInformationW(
            lp_root_path_name: *const u16,
            lp_volume_name_buffer: *mut u16,
            n_volume_name_size: u32,
            lp_volume_serial_number: *mut u32,
            lp_maximum_component_length: *mut u32,
            lp_file_system_flags: *mut u32,
            lp_file_system_name_buffer: *mut u16,
            n_file_system_name_size: u32,
        ) -> i32;
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let mask = unsafe { GetLogicalDrives() };
    let sys_letter = system_drive_letter();
    let mut out = Vec::new();

    for bit in 0..26u32 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root_path = format!("{letter}:\\");
        let wide: Vec<u16> = OsStr::new(&root_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if dtype != DRIVE_FIXED {
            continue;
        }

        let mut vol_buf = [0u16; 128];
        let ok_vol = unsafe {
            GetVolumeInformationW(
                wide.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            )
        };
        let label = if ok_vol != 0 {
            let len = vol_buf.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&vol_buf[..len]).trim().to_string()
        } else {
            String::new()
        };

        let mut total_bytes: u64 = 0;
        let _ =
            unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), null_mut(), &mut total_bytes, null_mut()) };

        out.push(LocalDrive {
            letter,
            root_path,
            label,
            total_bytes,
            is_system_drive: letter == sys_letter,
        });
    }
    out
}

/// Returns the recommended 10-second onboarding folders (`Desktop`, `Documents`, `Downloads`)
/// that currently exist on disk under the user's profile (handling Windows 11 OneDrive
/// redirected Desktop/Documents folders transparently).
pub fn quick_start_user_folders() -> Vec<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let Some(base) = profile else {
        return Vec::new();
    };
    quick_start_folders_from_profile(&base)
}

/// Testable helper that resolves `Desktop`, `Documents`, and `Downloads` from `profile_root`.
pub fn quick_start_folders_from_profile(profile_root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut push_if_dir = |p: PathBuf| {
        if p.is_dir() {
            let key = p.to_string_lossy().to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(p);
            }
        }
    };

    for sub in ["Desktop", "Documents", "Downloads"] {
        let direct = profile_root.join(sub);
        if direct.is_dir() {
            push_if_dir(direct);
        } else {
            let onedrive = profile_root.join("OneDrive").join(sub);
            if onedrive.is_dir() {
                push_if_dir(onedrive);
            }
        }
    }
    out
}

/// Non-Windows fallback returning an empty drive list.
#[cfg(not(windows))]
pub fn list_local_drives() -> Vec<LocalDrive> {
    Vec::new()
}

/// Expands a root directory into `(watch_path, recursive)` pairs for filesystem monitoring.
///
/// For the Windows system drive root (e.g. `C:\`), watching the root recursively would trigger
/// relentless OS event storms under `C:\Windows`, `C:\ProgramData`, and `AppData`. Instead, this
/// expands `C:\` into non-excluded top-level folders plus non-`AppData` user profile folders
/// (`Desktop`, `Documents`, `Downloads`, etc.). All other roots watch recursively as-is.
pub fn expand_safe_watch_targets(root: &Path, cfg: &ScanConfig) -> Vec<(PathBuf, bool)> {
    if !is_system_drive_root(root) {
        return vec![(root.to_path_buf(), true)];
    }

    let mut targets: Vec<(PathBuf, bool)> = Vec::new();
    // Non-recursive watch on C:\ itself to catch root-level files or newly created top-level folders.
    targets.push((root.to_path_buf(), false));

    let Ok(entries) = fs::read_dir(root) else {
        return targets;
    };

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if crate::scanner::is_windows_special_dir(&meta) {
                continue;
            }
        }
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if cfg.is_dir_excluded(name_str) {
            continue;
        }
        let path = entry.path();
        if name_str.eq_ignore_ascii_case("Users") {
            // Descend into user profiles and watch each non-excluded subfolder (skipping AppData & junctions).
            if let Ok(users) = fs::read_dir(&path) {
                for u_ent in users.flatten() {
                    let Ok(uft) = u_ent.file_type() else {
                        continue;
                    };
                    if !uft.is_dir() || uft.is_symlink() {
                        continue;
                    }
                    if let Ok(um) = u_ent.metadata() {
                        if crate::scanner::is_windows_special_dir(&um) {
                            continue;
                        }
                    }
                    let u_name = u_ent.file_name();
                    let u_low = u_name.to_string_lossy().to_ascii_lowercase();
                    if matches!(u_low.as_str(), "default" | "default user" | "all users") {
                        continue;
                    }
                    let u_path = u_ent.path();
                    targets.push((u_path.clone(), false));
                    if let Ok(subs) = fs::read_dir(&u_path) {
                        for sub in subs.flatten() {
                            let Ok(sft) = sub.file_type() else {
                                continue;
                            };
                            if !sft.is_dir() || sft.is_symlink() {
                                continue;
                            }
                            if let Ok(sm) = sub.metadata() {
                                if crate::scanner::is_windows_special_dir(&sm) {
                                    continue;
                                }
                            }
                            let s_name = sub.file_name();
                            if let Some(sn) = s_name.to_str() {
                                if !cfg.is_dir_excluded(sn) {
                                    targets.push((sub.path(), true));
                                }
                            }
                        }
                    }
                }
            }
        } else {
            targets.push((path, true));
        }
    }

    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_system_drive_roots_accurately() {
        let sys = system_drive_letter();
        assert!(is_system_drive_root(Path::new(&format!("{sys}:\\"))));
        assert!(is_system_drive_root(Path::new(&format!(
            "{}:\\",
            sys.to_ascii_lowercase()
        ))));
        assert!(!is_system_drive_root(Path::new(&format!("{sys}:\\work"))));
        assert!(!is_system_drive_root(Path::new("Z:\\")));
    }

    #[test]
    fn non_system_root_expands_to_single_recursive_target() {
        let cfg = ScanConfig::default();
        let t = expand_safe_watch_targets(Path::new("Z:\\Data"), &cfg);
        assert_eq!(t, vec![(PathBuf::from("Z:\\Data"), true)]);
    }

    #[test]
    fn quick_start_discovers_direct_and_onedrive_user_folders() {
        let tmp = std::env::temp_dir().join(format!("wispseek_qs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("Desktop")).unwrap();
        fs::create_dir_all(tmp.join("OneDrive").join("Documents")).unwrap();
        fs::create_dir_all(tmp.join("Downloads")).unwrap();

        let folders = quick_start_folders_from_profile(&tmp);
        assert_eq!(folders.len(), 3);
        assert!(folders.contains(&tmp.join("Desktop")));
        assert!(folders.contains(&tmp.join("OneDrive").join("Documents")));
        assert!(folders.contains(&tmp.join("Downloads")));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn lists_at_least_one_local_fixed_drive_on_windows() {
        let drives = list_local_drives();
        assert!(
            !drives.is_empty(),
            "expected at least one local fixed drive"
        );
        assert!(
            drives.iter().any(|d| d.is_system_drive),
            "expected system drive in local drives list"
        );
    }
}
