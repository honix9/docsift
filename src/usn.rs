//! Optional NTFS USN Journal fast-change probe for elevated Windows sessions.
//!
//! When running with volume-query privileges, WispSeek compares the drive's current
//! `(journal_id, next_usn)` against the last persisted checkpoint to skip redundant directory walks
//! on completely unmodified volumes in sub-millisecond time. Standard non-admin users seamlessly
//! fall back to regular incremental scanning with zero errors.

use std::path::Path;

use serde::Serialize;

/// Metadata snapshot of an NTFS volume's USN Change Journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UsnJournalInfo {
    /// Uppercase Windows drive letter (e.g. `'C'`).
    pub drive: char,
    /// Unique identifier for the current USN journal instance on this volume.
    pub journal_id: u64,
    /// Monotonically increasing next USN value; unchanged means zero filesystem mutations occurred.
    pub next_usn: i64,
}

/// Extracts the Windows drive letter from `path` if it begins with `<letter>:`.
pub fn extract_drive_letter(path: &Path) -> Option<char> {
    let s = path.to_string_lossy();
    let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let mut chars = trimmed.chars();
    let drive = chars.next()?;
    if drive.is_ascii_alphabetic() && chars.next() == Some(':') {
        Some(drive.to_ascii_uppercase())
    } else {
        None
    }
}

/// Queries the NTFS USN Journal state for `drive` (e.g. `'C'`), returning `None` if unsupported
/// or if the current process does not hold volume-query privileges.
#[cfg(windows)]
pub fn query_drive_usn_journal(drive: char) -> Option<UsnJournalInfo> {
    use core::ffi::c_void;
    use std::ffi::OsStr;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};

    #[repr(C)]
    struct UsnJournalDataV0 {
        usn_journal_id: u64,
        first_usn: i64,
        next_usn: i64,
        lowest_valid_usn: i64,
        max_usn: i64,
        maximum_size: u64,
        allocation_delta: u64,
    }

    const FILE_SHARE_READ_WRITE: u32 = 0x0000_0001 | 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
    const GENERIC_READ: u32 = 0x8000_0000;

    let vol = format!(r"\\.\{}:", drive.to_ascii_uppercase());
    let wide: Vec<u16> = OsStr::new(&vol).encode_wide().chain(Some(0)).collect();

    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }

    let mut data: UsnJournalDataV0 = unsafe { zeroed() };
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null(),
            0,
            (&mut data as *mut UsnJournalDataV0).cast::<c_void>(),
            size_of::<UsnJournalDataV0>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    unsafe { CloseHandle(handle) };

    if ok == 0 {
        return None;
    }
    Some(UsnJournalInfo {
        drive: drive.to_ascii_uppercase(),
        journal_id: data.usn_journal_id,
        next_usn: data.next_usn,
    })
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *const core::ffi::c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: windows_sys::Win32::Foundation::HANDLE,
    ) -> windows_sys::Win32::Foundation::HANDLE;

    fn DeviceIoControl(
        h_device: windows_sys::Win32::Foundation::HANDLE,
        dw_io_control_code: u32,
        lp_in_buffer: *const core::ffi::c_void,
        n_in_buffer_size: u32,
        lp_out_buffer: *mut core::ffi::c_void,
        n_out_buffer_size: u32,
        lp_bytes_returned: *mut u32,
        lp_overlapped: *mut core::ffi::c_void,
    ) -> i32;
}

/// Non-Windows stub returning `None`.
#[cfg(not(windows))]
pub fn query_drive_usn_journal(_drive: char) -> Option<UsnJournalInfo> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_drive_letters_safely() {
        assert_eq!(extract_drive_letter(Path::new(r"C:\Users\me")), Some('C'));
        assert_eq!(
            extract_drive_letter(Path::new(r"\\?\d:\docs\a.pdf")),
            Some('D')
        );
        assert_eq!(extract_drive_letter(Path::new("/usr/local/bin")), None);
    }

    #[test]
    fn usn_probe_never_panics_regardless_of_privileges() {
        let _ = query_drive_usn_journal('C');
    }
}
