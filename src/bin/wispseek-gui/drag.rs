//! Native Windows Shell OLE drag-and-drop (`CF_HDROP` / `IShellItemArray`) for WispSeek.
//!
//! Allows dragging one or multiple search results directly from the virtual results
//! ledger into File Explorer, WeChat, Outlook, browsers, WPS, or VS Code with native
//! Windows 11 translucent drag badges — zero external crate dependencies.

use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const BHID_DATA_OBJECT: Guid = Guid {
    data1: 0xB8C0_BD9F,
    data2: 0xED24,
    data3: 0x455C,
    data4: [0x83, 0xE6, 0xD5, 0x39, 0x0C, 0x4F, 0xE8, 0xC4],
};

const IID_IDATA_OBJECT: Guid = Guid {
    data1: 0x0000_010E,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_LINK: u32 = 4;

type FarProc = unsafe extern "system" fn() -> isize;
type FnOleInit = unsafe extern "system" fn(*mut c_void) -> i32;
type FnOleUninit = unsafe extern "system" fn();
type FnSHParseDisplayName =
    unsafe extern "system" fn(*const u16, *mut c_void, *mut *mut c_void, u32, *mut u32) -> i32;
type FnSHCreateShellItemArrayFromIDLists =
    unsafe extern "system" fn(u32, *const *mut c_void, *mut *mut c_void) -> i32;
type FnSHDoDragDrop =
    unsafe extern "system" fn(HWND, *mut c_void, *mut c_void, u32, *mut u32) -> i32;

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IShellItemArrayVtbl {
    base: IUnknownVtbl,
    bind_to_handler: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const Guid,
        *const Guid,
        *mut *mut c_void,
    ) -> i32,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// Initializes OLE on the current UI thread (required for `SHDoDragDrop`).
pub unsafe fn ole_initialize() {
    let ole = LoadLibraryW(to_wide("ole32.dll").as_ptr());
    if ole.is_null() {
        return;
    }
    if let Some(p) = GetProcAddress(ole, c"OleInitialize".as_ptr().cast()) {
        let f: FnOleInit = std::mem::transmute::<FarProc, FnOleInit>(p);
        let _ = f(null_mut());
    }
}

/// Uninitializes OLE before UI thread exit.
pub unsafe fn ole_uninitialize() {
    let ole = LoadLibraryW(to_wide("ole32.dll").as_ptr());
    if ole.is_null() {
        return;
    }
    if let Some(p) = GetProcAddress(ole, c"OleUninitialize".as_ptr().cast()) {
        let f: FnOleUninit = std::mem::transmute::<FarProc, FnOleUninit>(p);
        f();
    }
}

/// Starts a native Windows Shell drag-and-drop operation for one or more filesystem paths.
///
/// Virtual archive entries (`foo.zip!/inner.txt`) are automatically resolved to their host
/// archive file and deduplicated; non-existent paths are skipped safely.
pub unsafe fn start_file_drag(hwnd: HWND, raw_paths: &[String]) {
    let mut unique_paths: Vec<String> = Vec::new();
    for raw in raw_paths {
        let real = raw.split_once("!/").map(|(a, _)| a).unwrap_or(raw).trim();
        if real.is_empty() || !Path::new(real).exists() {
            continue;
        }
        if !unique_paths.iter().any(|p| p.eq_ignore_ascii_case(real)) {
            unique_paths.push(real.to_string());
        }
    }
    if unique_paths.is_empty() {
        return;
    }

    let shell = LoadLibraryW(to_wide("shell32.dll").as_ptr());
    if shell.is_null() {
        return;
    }
    let (Some(p_parse), Some(p_arr), Some(p_drag)) = (
        GetProcAddress(shell, c"SHParseDisplayName".as_ptr().cast()),
        GetProcAddress(shell, c"SHCreateShellItemArrayFromIDLists".as_ptr().cast()),
        GetProcAddress(shell, c"SHDoDragDrop".as_ptr().cast()),
    ) else {
        return;
    };
    let parse_name: FnSHParseDisplayName =
        std::mem::transmute::<FarProc, FnSHParseDisplayName>(p_parse);
    let create_arr: FnSHCreateShellItemArrayFromIDLists =
        std::mem::transmute::<FarProc, FnSHCreateShellItemArrayFromIDLists>(p_arr);
    let sh_drag: FnSHDoDragDrop = std::mem::transmute::<FarProc, FnSHDoDragDrop>(p_drag);

    let mut pidls: Vec<*mut c_void> = Vec::with_capacity(unique_paths.len());
    for p in &unique_paths {
        let w = to_wide(p);
        let mut pidl: *mut c_void = null_mut();
        if parse_name(w.as_ptr(), null_mut(), &mut pidl, 0, null_mut()) >= 0 && !pidl.is_null() {
            pidls.push(pidl);
        }
    }
    if pidls.is_empty() {
        return;
    }

    let mut shell_array: *mut c_void = null_mut();
    let hr = create_arr(pidls.len() as u32, pidls.as_ptr(), &mut shell_array);
    if hr >= 0 && !shell_array.is_null() {
        let vtbl = *(shell_array as *const *const IShellItemArrayVtbl);
        let mut data_obj: *mut c_void = null_mut();
        let hr_bind = ((*vtbl).bind_to_handler)(
            shell_array,
            null_mut(),
            &BHID_DATA_OBJECT,
            &IID_IDATA_OBJECT,
            &mut data_obj,
        );
        if hr_bind >= 0 && !data_obj.is_null() {
            let mut effect: u32 = 0;
            let _ = sh_drag(
                hwnd,
                data_obj,
                null_mut(),
                DROPEFFECT_COPY | DROPEFFECT_LINK,
                &mut effect,
            );
            let dobj_vtbl = *(data_obj as *const *const IUnknownVtbl);
            ((*dobj_vtbl).release)(data_obj);
        }
        ((*vtbl).base.release)(shell_array);
    }

    for pidl in pidls {
        CoTaskMemFree(pidl);
    }
    let _ = null::<u16>();
}
