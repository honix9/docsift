//! Spotlight / Listary-style Global Quick Launcher & Windows File Dialog Sync (`Alt+Q`).
//!
//! Pure Win32 + GDI/GDI+ frameless floating bar (~0 B extra idle RAM) with:
//! - Instant full-text + filename search as you type
//! - One-key open (`Enter`), folder reveal (`Ctrl+Enter`), expand to workbench (`Tab`), dismiss (`Esc`)
//! - Automatic Windows Open/Save file dialog (`#32770`) detection & path fill on `Enter`

use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use windows_sys::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW, InvalidateRect,
    MonitorFromPoint, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_PATH_ELLIPSIS,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetClassNameW,
    GetClientRect, GetCursorPos, GetDlgItem, GetForegroundWindow, GetWindowTextLengthW,
    GetWindowTextW, IsWindow, IsWindowVisible, LoadCursorW, MoveWindow, PostMessageW,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, ES_AUTOHSCROLL, GWLP_WNDPROC, IDC_ARROW,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_ACTIVATE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT,
    WM_SETFONT, WM_SETTEXT, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use wispseek::index::{SearchFilter, SearchHit, SortOrder, Store};
use wispseek::query::compile_query;

use crate::gfx::Gdip;
use crate::theme::{file_badge, palette, Palette};

const ID_QL_EDIT: usize = 9001;
const WM_QL_SEARCH_READY: u32 = 0x8000 + 112;
const EM_SETCUEBANNER_VAL: u32 = 0x1501;
const EM_SETSEL_VAL: u32 = 0x00B1;
const WA_INACTIVE: usize = 0;
const MAX_QL_HITS: usize = 7;

/// Message posted to the main WispSeek window when the user presses `Tab` to expand
/// the Quick Launcher into the full workbench, or opens a hit via main window helpers.
pub const WM_QL_EXPAND_WORKBENCH: u32 = 0x8000 + 81;
pub const WM_QL_OPEN_PATH: u32 = 0x8000 + 82;

/// Represents an active Windows Open/Save file dialog (`#32770`) captured when `Alt+Q` was pressed.
#[derive(Clone)]
pub struct FileDialogTarget {
    pub dlg_hwnd: HWND,
    pub edit_hwnd: HWND,
    pub title: String,
    /// True for Save/Export dialogs: navigates to parent folder only to avoid accidental overwrite!
    pub is_save_dialog: bool,
}

/// Payload handed back to the main window when expanding or opening a file from Quick Launcher.
#[derive(Clone, Default)]
pub struct LauncherAction {
    pub query: String,
    pub path: String,
    pub reveal_in_explorer: bool,
}

struct QlSearchResult {
    generation: u64,
    query: String,
    hits: Vec<SearchHit>,
    total: usize,
    highlight_terms: Vec<String>,
    elapsed_ms: f64,
}

struct QuickLauncherState {
    hwnd: HWND,
    hwnd_main: HWND,
    hwnd_edit: HWND,
    store: Arc<Mutex<Store>>,
    db_path: String,
    dark_mode: bool,
    en: bool,
    dpi: i32,
    hits: Vec<SearchHit>,
    highlight_terms: Vec<String>,
    selected: usize,
    hovered: i32,
    total_hits: usize,
    last_ms: f64,
    last_searched_query: String,
    has_searched: bool,
    searching: bool,
    search_gen: u64,
    pending_search: Arc<Mutex<Option<QlSearchResult>>>,
    dialog_target: Option<FileDialogTarget>,
    bg_brush: HBRUSH,
    font_search: HFONT,
    font_body: HFONT,
    font_bold: HFONT,
    font_small: HFONT,
    font_badge: HFONT,
    gdip: Option<Gdip>,
    suppress_deactivate: bool,
    rc_expand_btn: RECT,
}

static ORIG_QL_EDIT_PROC: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static QL_STATE: RefCell<Option<QuickLauncherState>> = const { RefCell::new(None) };
    static PENDING_ACTION: RefCell<Option<LauncherAction>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn dip(px: i32, dpi: i32) -> i32 {
    (px * dpi + 48) / 96
}

unsafe fn read_window_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn make_font(pt_px: i32, weight: i32, face: &str) -> HFONT {
    let mut name = [0u16; 32];
    for (dst, ch) in name.iter_mut().zip(face.encode_utf16()) {
        *dst = ch;
    }
    CreateFontW(
        -pt_px,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        0,
        name.as_ptr(),
    )
}

unsafe fn apply_win11_rounded(hwnd: HWND, dark: bool) {
    let dwm = LoadLibraryW(to_wide("dwmapi.dll").as_ptr());
    if dwm.is_null() {
        return;
    }
    if let Some(p) = GetProcAddress(dwm, c"DwmSetWindowAttribute".as_ptr().cast()) {
        type FnSetAttr = unsafe extern "system" fn(HWND, u32, *const core::ffi::c_void, u32) -> i32;
        let f: FnSetAttr = std::mem::transmute(p);
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = f(hwnd, 20, &dark_val as *const _ as *const _, 4);
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2
        let round: u32 = 2;
        let _ = f(hwnd, 33, &round as *const _ as *const _, 4);
    }
}

/// Takes any pending Quick Launcher action posted to the main window.
pub fn take_pending_action() -> Option<LauncherAction> {
    PENDING_ACTION.with(|c| c.borrow_mut().take())
}

/// Detects whether the current Windows foreground window is a standard Open/Save File Dialog
/// (`#32770` with filename Edit box `1148` or `1152`).
pub unsafe fn detect_foreground_file_dialog(
    self_main: HWND,
    self_ql: HWND,
) -> Option<FileDialogTarget> {
    let fg = GetForegroundWindow();
    if fg.is_null() || fg == self_main || fg == self_ql {
        return None;
    }
    let mut cls_buf = [0u16; 64];
    let n = GetClassNameW(fg, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
    if n <= 0 {
        return None;
    }
    let cls = String::from_utf16_lossy(&cls_buf[..n as usize]);
    if cls != "#32770" {
        return None;
    }
    let edit_hwnd = find_dialog_filename_edit(fg)?;
    let title = read_window_text(fg);
    let ok_btn = GetDlgItem(fg, 1);
    let ok_text = if !ok_btn.is_null() {
        read_window_text(ok_btn)
    } else {
        String::new()
    };
    let is_save_dialog = is_save_dialog_title_or_button(&title, &ok_text);
    Some(FileDialogTarget {
        dlg_hwnd: fg,
        edit_hwnd,
        title,
        is_save_dialog,
    })
}

fn is_save_dialog_title_or_button(title: &str, ok_btn_text: &str) -> bool {
    let combined = format!("{} {}", title.to_lowercase(), ok_btn_text.to_lowercase());
    let clean = combined.replace('&', "");
    clean.contains("save")
        || clean.contains("export")
        || clean.contains("保存")
        || clean.contains("另存")
        || clean.contains("导出")
}

unsafe fn find_dialog_filename_edit(dlg: HWND) -> Option<HWND> {
    // Modern Common Item Dialog / OpenFileDialog: ComboBoxEx32 (id=1148) -> ComboBox -> Edit
    let cmb_ex = GetDlgItem(dlg, 1148);
    if !cmb_ex.is_null() {
        let cmb = FindWindowExW(cmb_ex, null_mut(), to_wide("ComboBox").as_ptr(), null());
        let parent = if !cmb.is_null() { cmb } else { cmb_ex };
        let ed = FindWindowExW(parent, null_mut(), to_wide("Edit").as_ptr(), null());
        if !ed.is_null() {
            return Some(ed);
        }
    }
    // Legacy Open/Save dialog Edit control (id=1152)
    let legacy = GetDlgItem(dlg, 1152);
    if !legacy.is_null() {
        return Some(legacy);
    }
    None
}

/// Fills a captured Windows Open/Save file dialog with `raw_path` and confirms navigation.
///
/// Safety rule: for Save/Export dialogs (`is_save_dialog == true`), ONLY the parent folder
/// path is filled so Windows navigates to that folder without ever overwriting an existing file!
pub unsafe fn fill_file_dialog(target: &FileDialogTarget, raw_path: &str) -> bool {
    if IsWindow(target.dlg_hwnd) == 0 || IsWindow(target.edit_hwnd) == 0 {
        return false;
    }
    let real_path = raw_path
        .split_once("!/")
        .map(|(a, _)| a)
        .unwrap_or(raw_path)
        .trim();
    if real_path.is_empty() {
        return false;
    }
    let path_to_fill = if target.is_save_dialog {
        let p = Path::new(real_path);
        if p.is_dir() {
            real_path.to_string()
        } else {
            p.parent()
                .map(|par| par.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    } else {
        real_path.to_string()
    };
    if path_to_fill.is_empty() {
        return false;
    }
    SetForegroundWindow(target.dlg_hwnd);
    let wide = to_wide(&path_to_fill);
    SendMessageW(target.edit_hwnd, WM_SETTEXT, 0, wide.as_ptr() as isize);
    SetFocus(target.edit_hwnd);
    // Open dialog: opens/selects file; Save dialog with folder path: safely navigates into folder!
    PostMessageW(target.dlg_hwnd, WM_COMMAND, 1, 0);
    true
}

/// Returns true if the Quick Launcher popup is currently visible.
#[allow(dead_code)]
pub unsafe fn is_visible() -> bool {
    QL_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|st| !st.hwnd.is_null() && IsWindowVisible(st.hwnd) != 0)
            .unwrap_or(false)
    })
}

/// Hides the Quick Launcher if open.
pub unsafe fn hide() {
    let hwnd = QL_STATE.with(|c| c.borrow().as_ref().map(|st| st.hwnd));
    if let Some(h) = hwnd {
        if !h.is_null() && IsWindowVisible(h) != 0 {
            ShowWindow(h, SW_HIDE);
        }
    }
}

/// Destroys the Quick Launcher window & GDI resources on app shutdown.
pub unsafe fn destroy() {
    QL_STATE.with(|c| {
        if let Some(mut st) = c.borrow_mut().take() {
            if !st.hwnd.is_null() {
                DestroyWindow(st.hwnd);
            }
            if !st.bg_brush.is_null() {
                DeleteObject(st.bg_brush as HGDIOBJ);
            }
            for f in [
                st.font_search,
                st.font_body,
                st.font_bold,
                st.font_small,
                st.font_badge,
            ] {
                if !f.is_null() {
                    DeleteObject(f as HGDIOBJ);
                }
            }
            st.gdip = None;
        }
    });
}

/// Updates Quick Launcher theme & language when main settings change.
pub unsafe fn sync_appearance(dark_mode: bool, en: bool) {
    QL_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut() else {
            return;
        };
        st.dark_mode = dark_mode;
        st.en = en;
        let pal = palette(dark_mode);
        if !st.bg_brush.is_null() {
            DeleteObject(st.bg_brush as HGDIOBJ);
        }
        st.bg_brush = CreateSolidBrush(pal.surface_elevated);
        apply_win11_rounded(st.hwnd, dark_mode);
        let cue = to_wide(if en {
            "Type & press Enter to search · Enter again to open · Tab workbench · Esc hide"
        } else {
            "输入关键词按 Enter 搜索 · 再按 Enter 直开 · Tab 展开工作台 · Esc 隐藏"
        });
        SendMessageW(st.hwnd_edit, EM_SETCUEBANNER_VAL, 1, cue.as_ptr() as isize);
        InvalidateRect(st.hwnd, null(), 1);
    });
}

/// Toggles the Spotlight-style Quick Launcher bar on `Alt+Q`.
/// Captures any active Windows Open/Save file dialog before stealing foreground focus!
pub unsafe fn toggle(
    hwnd_main: HWND,
    store: Arc<Mutex<Store>>,
    dark_mode: bool,
    en: bool,
    dpi: i32,
) {
    let existing_hwnd = QL_STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd));
    if let Some(h) = existing_hwnd {
        if !h.is_null() && IsWindowVisible(h) != 0 {
            ShowWindow(h, SW_HIDE);
            return;
        }
    }

    // Capture foreground Open/Save dialog BEFORE showing our popup
    let dialog_target =
        detect_foreground_file_dialog(hwnd_main, existing_hwnd.unwrap_or(null_mut()));

    ensure_created(hwnd_main, store, dark_mode, en, dpi);

    let show_info = QL_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        st.dark_mode = dark_mode;
        st.en = en;
        st.dpi = dpi;
        st.dialog_target = dialog_target;
        st.selected = 0;
        st.hovered = -1;
        st.suppress_deactivate = true;
        Some((st.hwnd, st.hwnd_edit, st.dpi, st.hits.len()))
    });

    if let Some((hwnd, hwnd_edit, d, hit_cnt)) = show_info {
        sync_appearance(dark_mode, en);
        reposition_and_resize(hwnd, d, hit_cnt);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd_edit);
        let len = GetWindowTextLengthW(hwnd_edit) as usize;
        SendMessageW(hwnd_edit, EM_SETSEL_VAL, 0, len as isize);
        QL_STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.suppress_deactivate = false;
            }
        });
        InvalidateRect(hwnd, null(), 1);
    }
}

unsafe fn ensure_created(
    hwnd_main: HWND,
    store: Arc<Mutex<Store>>,
    dark_mode: bool,
    en: bool,
    dpi: i32,
) {
    let already = QL_STATE.with(|c| c.borrow().is_some());
    if already {
        return;
    }

    let hinst: HINSTANCE = GetModuleHandleW(null());
    let cls_name = to_wide("WispSeekQuickLauncher");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
        lpfnWndProc: Some(ql_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls_name.as_ptr(),
    };
    RegisterClassW(&wc);

    let pal = palette(dark_mode);
    let w = dip(680, dpi);
    let h = dip(64, dpi);
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        cls_name.as_ptr(),
        to_wide("WispSeek Quick Launcher").as_ptr(),
        WS_POPUP | WS_CLIPCHILDREN,
        200,
        160,
        w,
        h,
        null_mut(),
        null_mut(),
        hinst,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    apply_win11_rounded(hwnd, dark_mode);

    let font_search = make_font(dip(18, dpi), FW_NORMAL as i32, "Microsoft YaHei UI");
    let font_body = make_font(dip(13, dpi), FW_NORMAL as i32, "Microsoft YaHei UI");
    let font_bold = make_font(dip(14, dpi), FW_SEMIBOLD as i32, "Microsoft YaHei UI");
    let font_small = make_font(dip(12, dpi), FW_NORMAL as i32, "Microsoft YaHei UI");
    let font_badge = make_font(dip(10, dpi), FW_BOLD as i32, "Segoe UI");

    let hwnd_edit = CreateWindowExW(
        0,
        to_wide("EDIT").as_ptr(),
        to_wide("").as_ptr(),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
        dip(48, dpi),
        dip(18, dpi),
        dip(470, dpi),
        dip(28, dpi),
        hwnd,
        ID_QL_EDIT as _,
        hinst,
        null(),
    );
    SendMessageW(hwnd_edit, WM_SETFONT, font_search as usize, 1);
    let cue = to_wide(if en {
        "Type & press Enter to search · Enter again to open · Tab workbench · Esc hide"
    } else {
        "输入关键词按 Enter 搜索 · 再按 Enter 直开 · Tab 展开工作台 · Esc 隐藏"
    });
    SendMessageW(hwnd_edit, EM_SETCUEBANNER_VAL, 1, cue.as_ptr() as isize);

    let prev = SetWindowLongPtrW(
        hwnd_edit,
        GWLP_WNDPROC,
        ql_edit_subclass_proc as *const () as usize as isize,
    );
    ORIG_QL_EDIT_PROC.store(prev as usize, Ordering::Relaxed);

    let db_path = store
        .lock()
        .ok()
        .map(|g| g.db_path().to_string())
        .unwrap_or_default();

    QL_STATE.with(|c| {
        *c.borrow_mut() = Some(QuickLauncherState {
            hwnd,
            hwnd_main,
            hwnd_edit,
            store,
            db_path,
            dark_mode,
            en,
            dpi,
            hits: Vec::new(),
            highlight_terms: Vec::new(),
            selected: 0,
            hovered: -1,
            total_hits: 0,
            last_ms: 0.0,
            last_searched_query: String::new(),
            has_searched: false,
            searching: false,
            search_gen: 0,
            pending_search: Arc::new(Mutex::new(None)),
            dialog_target: None,
            bg_brush: CreateSolidBrush(pal.surface_elevated),
            font_search,
            font_body,
            font_bold,
            font_small,
            font_badge,
            gdip: Gdip::init(),
            suppress_deactivate: false,
            rc_expand_btn: zeroed(),
        });
    });
}

fn calc_window_height(
    dpi: i32,
    hit_count: usize,
    has_dialog_banner: bool,
    show_status_row: bool,
) -> i32 {
    let header = dip(64, dpi);
    let banner = if has_dialog_banner { dip(30, dpi) } else { 0 };
    if hit_count > 0 {
        let rows = (hit_count.min(MAX_QL_HITS) as i32) * dip(54, dpi);
        let footer = dip(34, dpi);
        header + banner + rows + footer + dip(8, dpi)
    } else if show_status_row {
        header + banner + dip(44, dpi)
    } else {
        header + banner
    }
}

unsafe fn reposition_and_resize(hwnd: HWND, dpi: i32, hit_count: usize) {
    let (has_dialog, show_status_row) = QL_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|s| {
                (
                    s.dialog_target.is_some(),
                    s.hits.is_empty() && (s.searching || s.has_searched),
                )
            })
            .unwrap_or((false, false))
    });
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let work = if !hmon.is_null() && GetMonitorInfoW(hmon, &mut mi) != 0 {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    };
    let w = dip(680, dpi).min((work.right - work.left) - dip(40, dpi));
    let h = calc_window_height(dpi, hit_count, has_dialog, show_status_row);
    let x = work.left + ((work.right - work.left) - w) / 2;
    let y = work.top + ((work.bottom - work.top) * 20 / 100).max(dip(48, dpi));
    SetWindowPos(
        hwnd,
        null_mut(),
        x,
        y,
        w,
        h,
        SWP_SHOWWINDOW | SWP_NOACTIVATE,
    );
    QL_STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            let btn_w = dip(124, dpi);
            st.rc_expand_btn = RECT {
                left: w - btn_w - dip(14, dpi),
                top: dip(16, dpi),
                right: w - dip(14, dpi),
                bottom: dip(48, dpi),
            };
            let edit_w = (st.rc_expand_btn.left - dip(60, dpi)).max(dip(200, dpi));
            MoveWindow(
                st.hwnd_edit,
                dip(48, dpi),
                dip(18, dpi),
                edit_w,
                dip(28, dpi),
                1,
            );
        }
    });
}

unsafe fn run_quick_search_async() {
    let job = QL_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        let query = read_window_text(st.hwnd_edit);
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            st.search_gen = st.search_gen.wrapping_add(1);
            st.searching = false;
            st.has_searched = false;
            st.last_searched_query.clear();
            st.hits.clear();
            st.highlight_terms.clear();
            st.selected = 0;
            st.total_hits = 0;
            st.last_ms = 0.0;
            return Some((st.hwnd, st.dpi, None));
        }

        st.search_gen = st.search_gen.wrapping_add(1);
        let gen = st.search_gen;
        st.searching = true;
        st.has_searched = true;
        st.last_searched_query = trimmed.clone();
        let cur_hit_cnt = st.hits.len();
        Some((
            st.hwnd,
            st.dpi,
            Some((
                gen,
                trimmed,
                st.db_path.clone(),
                Arc::clone(&st.store),
                Arc::clone(&st.pending_search),
                cur_hit_cnt,
            )),
        ))
    });

    let Some((hwnd, dpi, payload)) = job else {
        return;
    };

    let Some((gen, trimmed, db_path, store_fallback, pending_slot, cur_hit_cnt)) = payload else {
        reposition_and_resize(hwnd, dpi, 0);
        InvalidateRect(hwnd, null(), 0);
        return;
    };

    reposition_and_resize(hwnd, dpi, cur_hit_cnt);
    InvalidateRect(hwnd, null(), 0);

    let hwnd_raw = hwnd as isize;
    thread::spawn(move || {
        let t0 = std::time::Instant::now();
        let filter = SearchFilter {
            sort_by: SortOrder::Relevance,
            skip_vector_recall: true,
            skip_heavy_snippets: true,
            ..SearchFilter::default()
        };
        let hl_terms = compile_query(&trimmed)
            .map(|c| c.highlight_terms)
            .unwrap_or_default();
        // Use a dedicated SQLite WAL reader connection so Quick Launcher never blocks on index writes.
        let res = if !db_path.is_empty() && db_path != ":memory:" {
            Store::open(&db_path)
                .ok()
                .and_then(|s| s.search_filtered(&trimmed, MAX_QL_HITS, 0, &filter).ok())
                .or_else(|| {
                    store_fallback
                        .lock()
                        .ok()
                        .and_then(|g| g.search_filtered(&trimmed, MAX_QL_HITS, 0, &filter).ok())
                })
        } else {
            store_fallback
                .lock()
                .ok()
                .and_then(|g| g.search_filtered(&trimmed, MAX_QL_HITS, 0, &filter).ok())
        };
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let (hits, total) = match res {
            Some(r) => (r.hits, r.total),
            None => (Vec::new(), 0),
        };
        if let Ok(mut g) = pending_slot.lock() {
            *g = Some(QlSearchResult {
                generation: gen,
                query: trimmed,
                hits,
                total,
                highlight_terms: hl_terms,
                elapsed_ms,
            });
        }
        PostMessageW(hwnd_raw as HWND, WM_QL_SEARCH_READY, 0, 0);
    });
}

unsafe fn handle_quick_search_ready(hwnd: HWND) {
    let updated = QL_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        let res = st.pending_search.lock().ok().and_then(|mut g| g.take())?;
        if res.generation != st.search_gen {
            return None;
        }
        st.searching = false;
        st.last_searched_query = res.query;
        st.hits = res.hits;
        st.total_hits = res.total;
        st.highlight_terms = res.highlight_terms;
        st.selected = 0;
        st.hovered = -1;
        st.last_ms = res.elapsed_ms;
        Some((st.dpi, st.hits.len()))
    });
    if let Some((dpi, hit_cnt)) = updated {
        reposition_and_resize(hwnd, dpi, hit_cnt);
        InvalidateRect(hwnd, null(), 0);
    }
}

unsafe fn execute_selected(reveal_in_explorer: bool) {
    let info = QL_STATE.with(|c| {
        let b = c.borrow();
        let st = b.as_ref()?;
        let hit = st.hits.get(st.selected)?;
        Some((
            st.hwnd,
            st.hwnd_main,
            hit.path.clone(),
            st.dialog_target.clone(),
        ))
    });
    let Some((hwnd, hwnd_main, path, dlg_target)) = info else {
        return;
    };

    ShowWindow(hwnd, SW_HIDE);
    if !reveal_in_explorer {
        if let Some(target) = dlg_target {
            if fill_file_dialog(&target, &path) {
                return;
            }
        }
    }
    PENDING_ACTION.with(|c| {
        *c.borrow_mut() = Some(LauncherAction {
            query: String::new(),
            path,
            reveal_in_explorer,
        });
    });
    PostMessageW(hwnd_main, WM_QL_OPEN_PATH, 0, 0);
}

unsafe fn expand_to_full_workbench() {
    let info = QL_STATE.with(|c| {
        let b = c.borrow();
        let st = b.as_ref()?;
        let q = read_window_text(st.hwnd_edit);
        let sel_path = st
            .hits
            .get(st.selected)
            .map(|h| h.path.clone())
            .unwrap_or_default();
        Some((st.hwnd, st.hwnd_main, q, sel_path))
    });
    let Some((hwnd, hwnd_main, query, path)) = info else {
        return;
    };
    ShowWindow(hwnd, SW_HIDE);
    PENDING_ACTION.with(|c| {
        *c.borrow_mut() = Some(LauncherAction {
            query,
            path,
            reveal_in_explorer: false,
        });
    });
    PostMessageW(hwnd_main, WM_QL_EXPAND_WORKBENCH, 0, 0);
}

unsafe extern "system" fn ql_edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_KEYDOWN {
        match wparam as u16 {
            VK_ESCAPE => {
                hide();
                return 0;
            }
            VK_TAB => {
                expand_to_full_workbench();
                return 0;
            }
            VK_UP => {
                let changed = QL_STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    if st.hits.is_empty() {
                        return None;
                    }
                    st.selected = if st.selected == 0 {
                        st.hits.len() - 1
                    } else {
                        st.selected - 1
                    };
                    Some(st.hwnd)
                });
                if let Some(h) = changed {
                    InvalidateRect(h, null(), 0);
                }
                return 0;
            }
            VK_DOWN => {
                let changed = QL_STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    if st.hits.is_empty() {
                        return None;
                    }
                    st.selected = (st.selected + 1) % st.hits.len();
                    Some(st.hwnd)
                });
                if let Some(h) = changed {
                    InvalidateRect(h, null(), 0);
                }
                return 0;
            }
            VK_RETURN => {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let action = QL_STATE.with(|c| {
                    let b = c.borrow();
                    let st = b.as_ref()?;
                    let cur = read_window_text(st.hwnd_edit);
                    let trimmed = cur.trim();
                    if trimmed.is_empty() {
                        return Some(0u8);
                    }
                    // First Enter confirms search; pressing Enter again on matching results opens the file!
                    if !st.has_searched || trimmed != st.last_searched_query {
                        Some(1u8)
                    } else if !st.searching && !st.hits.is_empty() {
                        Some(2u8)
                    } else if !st.searching {
                        Some(1u8)
                    } else {
                        Some(0u8)
                    }
                });
                match action {
                    Some(1) => run_quick_search_async(),
                    Some(2) => execute_selected(ctrl),
                    _ => {}
                }
                return 0;
            }
            _ => {}
        }
    }
    let orig = ORIG_QL_EDIT_PROC.load(Ordering::Relaxed);
    if orig != 0 {
        let f: WNDPROC = Some(std::mem::transmute::<
            usize,
            unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
        >(orig));
        CallWindowProcW(f, hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn hit_row_index_at(y: i32, dpi: i32, has_dialog: bool, hit_cnt: usize) -> Option<usize> {
    if hit_cnt == 0 {
        return None;
    }
    let top = dip(64, dpi) + if has_dialog { dip(30, dpi) } else { 0 } + dip(4, dpi);
    let row_h = dip(54, dpi);
    if y < top {
        return None;
    }
    let idx = ((y - top) / row_h) as usize;
    if idx < hit_cnt.min(MAX_QL_HITS) {
        Some(idx)
    } else {
        None
    }
}

unsafe fn paint_quick_launcher(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut cr: RECT = zeroed();
    GetClientRect(hwnd, &mut cr);
    let cw = (cr.right - cr.left).max(1);
    let ch = (cr.bottom - cr.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc);
    let mem_bmp = CreateCompatibleBitmap(hdc, cw, ch);
    let old_bmp = SelectObject(mem_dc, mem_bmp as HGDIOBJ);

    QL_STATE.with(|c| {
        let b = c.borrow();
        let Some(st) = b.as_ref() else {
            return;
        };
        let pal: &Palette = palette(st.dark_mode);
        let d = st.dpi;

        // Window background + crisp 1px outer frame
        let br_bg = CreateSolidBrush(pal.surface_elevated);
        FillRect(mem_dc, &cr, br_bg);
        DeleteObject(br_bg as HGDIOBJ);

        let br_border = CreateSolidBrush(pal.border);
        let top_line = RECT {
            left: 0,
            top: 0,
            right: cw,
            bottom: 1,
        };
        let bot_line = RECT {
            left: 0,
            top: ch - 1,
            right: cw,
            bottom: ch,
        };
        let l_line = RECT {
            left: 0,
            top: 0,
            right: 1,
            bottom: ch,
        };
        let r_line = RECT {
            left: cw - 1,
            top: 0,
            right: cw,
            bottom: ch,
        };
        FillRect(mem_dc, &top_line, br_border);
        FillRect(mem_dc, &bot_line, br_border);
        FillRect(mem_dc, &l_line, br_border);
        FillRect(mem_dc, &r_line, br_border);
        DeleteObject(br_border as HGDIOBJ);

        SetBkMode(mem_dc, TRANSPARENT as i32);

        // Magnifier vector icon on the left of search box
        if let Some(ref gp) = st.gdip {
            gp.draw_search_icon(
                mem_dc,
                dip(26, d) as f32,
                dip(31, d) as f32,
                dip(17, d) as f32,
                pal.accent,
            );
        }

        // Right-side "展开工作台 (Tab)" pill button
        if let Some(ref gp) = st.gdip {
            gp.round_rect(
                mem_dc,
                &st.rc_expand_btn,
                dip(6, d) as f32,
                Some(pal.chrome_bg),
                Some((pal.border, 1.0)),
            );
        }
        SelectObject(mem_dc, st.font_small as HGDIOBJ);
        SetTextColor(mem_dc, pal.ink_secondary);
        let mut exp_rc = st.rc_expand_btn;
        let exp_txt = to_wide(if st.en {
            "Workbench (Tab)"
        } else {
            "完整工作台 (Tab)"
        });
        DrawTextW(
            mem_dc,
            exp_txt.as_ptr(),
            (exp_txt.len() - 1) as i32,
            &mut exp_rc,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 0x0000_0001, // DT_CENTER
        );

        let mut y_cur = dip(64, d);

        // Optional File Dialog Linkage banner
        if let Some(ref dlg) = st.dialog_target {
            let banner_rc = RECT {
                left: dip(1, d),
                top: y_cur,
                right: cw - dip(1, d),
                bottom: y_cur + dip(30, d),
            };
            let br_soft = CreateSolidBrush(pal.accent_soft);
            FillRect(mem_dc, &banner_rc, br_soft);
            DeleteObject(br_soft as HGDIOBJ);

            SelectObject(mem_dc, st.font_small as HGDIOBJ);
            SetTextColor(mem_dc, pal.accent);
            let mut btxt_rc = RECT {
                left: dip(18, d),
                top: banner_rc.top,
                right: cw - dip(18, d),
                bottom: banner_rc.bottom,
            };
            let b_label = if dlg.is_save_dialog {
                if st.en {
                    format!(
                        "↗ Linked to Save Dialog ({}) · Enter jumps to folder (overwrite-safe)",
                        dlg.title
                    )
                } else {
                    format!(
                        "↗ 已联动保存对话框（{}）· Enter 跳转到所在目录（防误覆盖）",
                        dlg.title
                    )
                }
            } else if st.en {
                format!(
                    "↗ Linked to File Dialog ({}) · Press Enter to fill path",
                    dlg.title
                )
            } else {
                format!(
                    "↗ 已联动文件对话框（{}）· 按 Enter 直接填入选中路径",
                    dlg.title
                )
            };
            let wb = to_wide(&b_label);
            DrawTextW(
                mem_dc,
                wb.as_ptr(),
                (wb.len() - 1) as i32,
                &mut btxt_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            y_cur += dip(30, d);
        }

        // Hairline below header
        let show_status_row = st.hits.is_empty() && (st.searching || st.has_searched);
        if !st.hits.is_empty() || show_status_row {
            let div_rc = RECT {
                left: dip(12, d),
                top: y_cur,
                right: cw - dip(12, d),
                bottom: y_cur + 1,
            };
            let br_div = CreateSolidBrush(pal.hairline);
            FillRect(mem_dc, &div_rc, br_div);
            DeleteObject(br_div as HGDIOBJ);
            y_cur += dip(4, d);
        }

        // Compact status row while searching or when search returned 0 hits
        if show_status_row {
            let status_rc = RECT {
                left: dip(18, d),
                top: y_cur,
                right: cw - dip(18, d),
                bottom: y_cur + dip(36, d),
            };
            SelectObject(mem_dc, st.font_body as HGDIOBJ);
            SetTextColor(
                mem_dc,
                if st.searching {
                    pal.accent
                } else {
                    pal.ink_muted
                },
            );
            let msg = if st.searching {
                if st.en {
                    format!("Searching \"{}\"...", st.last_searched_query)
                } else {
                    format!("正在检索「{}」...", st.last_searched_query)
                }
            } else if st.en {
                format!("No documents matched \"{}\"", st.last_searched_query)
            } else {
                format!("未找到与「{}」匹配的文档", st.last_searched_query)
            };
            let wm = to_wide(&msg);
            let mut tr = status_rc;
            DrawTextW(
                mem_dc,
                wm.as_ptr(),
                (wm.len() - 1) as i32,
                &mut tr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }

        // Result rows
        let row_h = dip(54, d);
        for (idx, hit) in st.hits.iter().take(MAX_QL_HITS).enumerate() {
            let row_rc = RECT {
                left: dip(8, d),
                top: y_cur,
                right: cw - dip(8, d),
                bottom: y_cur + row_h - dip(2, d),
            };
            let is_sel = idx == st.selected;
            let is_hov = idx as i32 == st.hovered;
            if is_sel || is_hov {
                let fill = if is_sel {
                    pal.surface_active
                } else {
                    pal.surface_hover
                };
                if let Some(ref gp) = st.gdip {
                    gp.round_rect(mem_dc, &row_rc, dip(6, d) as f32, Some(fill), None);
                } else {
                    let br = CreateSolidBrush(fill);
                    FillRect(mem_dc, &row_rc, br);
                    DeleteObject(br as HGDIOBJ);
                }
            }
            if is_sel {
                let bar = RECT {
                    left: row_rc.left + dip(2, d),
                    top: row_rc.top + dip(8, d),
                    right: row_rc.left + dip(5, d),
                    bottom: row_rc.bottom - dip(8, d),
                };
                let br = CreateSolidBrush(pal.accent);
                FillRect(mem_dc, &bar, br);
                DeleteObject(br as HGDIOBJ);
            }

            // Badge
            let badge = file_badge(&hit.path, st.dark_mode);
            let badge_rc = RECT {
                left: row_rc.left + dip(14, d),
                top: row_rc.top + dip(9, d),
                right: row_rc.left + dip(50, d),
                bottom: row_rc.top + dip(26, d),
            };
            if let Some(ref gp) = st.gdip {
                gp.round_rect(mem_dc, &badge_rc, dip(4, d) as f32, Some(badge.bg), None);
            } else {
                let br = CreateSolidBrush(badge.bg);
                FillRect(mem_dc, &badge_rc, br);
                DeleteObject(br as HGDIOBJ);
            }
            SelectObject(mem_dc, st.font_badge as HGDIOBJ);
            SetTextColor(mem_dc, badge.fg);
            let mut brc = badge_rc;
            let wbadge = to_wide(badge.label);
            DrawTextW(
                mem_dc,
                wbadge.as_ptr(),
                (wbadge.len() - 1) as i32,
                &mut brc,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 0x0000_0001,
            );

            // Filename (line 1)
            let fname = Path::new(&hit.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&hit.path);
            let sz_str = format_compact_size(hit.size);
            let sz_w = dip(68, d);
            let mut fn_rc = RECT {
                left: badge_rc.right + dip(10, d),
                top: row_rc.top + dip(6, d),
                right: row_rc.right - sz_w - dip(12, d),
                bottom: row_rc.top + dip(28, d),
            };
            SelectObject(mem_dc, st.font_bold as HGDIOBJ);
            SetTextColor(mem_dc, pal.ink_primary);
            let wfn = to_wide(fname);
            DrawTextW(
                mem_dc,
                wfn.as_ptr(),
                (wfn.len() - 1) as i32,
                &mut fn_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let mut sz_rc = RECT {
                left: row_rc.right - sz_w - dip(10, d),
                top: row_rc.top + dip(6, d),
                right: row_rc.right - dip(10, d),
                bottom: row_rc.top + dip(28, d),
            };
            SelectObject(mem_dc, st.font_small as HGDIOBJ);
            SetTextColor(mem_dc, pal.ink_muted);
            let wsz = to_wide(&sz_str);
            DrawTextW(
                mem_dc,
                wsz.as_ptr(),
                (wsz.len() - 1) as i32,
                &mut sz_rc,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Line 2: snippet or parent path
            let sub_text = if !hit.snippet.trim().is_empty() {
                hit.snippet.replace(['\r', '\n'], " ")
            } else {
                Path::new(&hit.path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| hit.path.clone())
            };
            let mut sub_rc = RECT {
                left: badge_rc.right + dip(10, d),
                top: row_rc.top + dip(28, d),
                right: row_rc.right - dip(12, d),
                bottom: row_rc.bottom - dip(3, d),
            };
            SelectObject(mem_dc, st.font_small as HGDIOBJ);
            SetTextColor(mem_dc, pal.ink_secondary);
            let wsub = to_wide(&sub_text);
            let flags = if hit.snippet.trim().is_empty() {
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX
            } else {
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX
            };
            DrawTextW(
                mem_dc,
                wsub.as_ptr(),
                (wsub.len() - 1) as i32,
                &mut sub_rc,
                flags,
            );

            y_cur += row_h;
        }

        // Footer bar when hits exist
        if !st.hits.is_empty() {
            let foot_rc = RECT {
                left: 1,
                top: ch - dip(34, d),
                right: cw - 1,
                bottom: ch - 1,
            };
            let br_f = CreateSolidBrush(pal.footer_bg);
            FillRect(mem_dc, &foot_rc, br_f);
            DeleteObject(br_f as HGDIOBJ);

            SelectObject(mem_dc, st.font_small as HGDIOBJ);
            SetTextColor(
                mem_dc,
                if st.searching {
                    pal.accent
                } else {
                    pal.ink_muted
                },
            );
            let cur_q = read_window_text(st.hwnd_edit);
            let query_dirty = cur_q.trim() != st.last_searched_query;
            let left_msg = if st.searching {
                if st.en {
                    "Searching...".to_string()
                } else {
                    "正在检索...".to_string()
                }
            } else if st.en {
                format!("{} hits · {:.0} ms", st.total_hits, st.last_ms)
            } else {
                format!("命中 {} 项 · {:.0} ms", st.total_hits, st.last_ms)
            };
            let right_msg = if query_dirty {
                if st.en {
                    "Press Enter to Search · Tab Workbench · Esc Hide"
                } else {
                    "按 Enter 搜索新词 · Tab 展开工作台 · Esc 隐藏"
                }
            } else if st.dialog_target.is_some() {
                if st.en {
                    "Enter Fill Dialog · Ctrl+Enter Folder · Tab Workbench · Esc Hide"
                } else {
                    "Enter 填入对话框 · Ctrl+Enter 目录 · Tab 展开 · Esc 隐藏"
                }
            } else if st.en {
                "Enter Open · Ctrl+Enter Folder · Tab Workbench · Esc Hide"
            } else {
                "Enter 打开 · Ctrl+Enter 目录 · Tab 展开工作台 · Esc 隐藏"
            };
            let mut lrc = RECT {
                left: dip(16, d),
                top: foot_rc.top,
                right: dip(220, d),
                bottom: foot_rc.bottom,
            };
            let wl = to_wide(&left_msg);
            DrawTextW(
                mem_dc,
                wl.as_ptr(),
                (wl.len() - 1) as i32,
                &mut lrc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let mut rrc = RECT {
                left: dip(210, d),
                top: foot_rc.top,
                right: cw - dip(16, d),
                bottom: foot_rc.bottom,
            };
            let wr = to_wide(right_msg);
            DrawTextW(
                mem_dc,
                wr.as_ptr(),
                (wr.len() - 1) as i32,
                &mut rrc,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    });

    BitBlt(hdc, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp as HGDIOBJ);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

fn format_compact_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

unsafe extern "system" fn ql_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_quick_launcher(hwnd);
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            QL_STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let pal = palette(st.dark_mode);
                    SetTextColor(hdc, pal.ink_primary as COLORREF);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return st.bg_brush as LRESULT;
                }
                0
            })
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if id == ID_QL_EDIT && code == EN_CHANGE {
                // Never run synchronous search on keystroke (eliminates Chinese IME stutter).
                // Collapse immediately when cleared; otherwise wait for explicit Enter to search.
                let cleared = QL_STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    let txt = read_window_text(st.hwnd_edit);
                    if txt.trim().is_empty() {
                        st.search_gen = st.search_gen.wrapping_add(1);
                        st.searching = false;
                        st.has_searched = false;
                        st.last_searched_query.clear();
                        st.hits.clear();
                        st.highlight_terms.clear();
                        st.selected = 0;
                        st.total_hits = 0;
                        st.last_ms = 0.0;
                        Some((true, st.dpi))
                    } else {
                        Some((false, st.dpi))
                    }
                });
                if let Some((is_empty, dpi)) = cleared {
                    if is_empty {
                        reposition_and_resize(hwnd, dpi, 0);
                    }
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_QL_SEARCH_READY => {
            handle_quick_search_ready(hwnd);
            0
        }
        WM_ACTIVATE => {
            let active = wparam & 0xFFFF;
            if active == WA_INACTIVE {
                let suppress = QL_STATE.with(|c| {
                    c.borrow()
                        .as_ref()
                        .map(|s| s.suppress_deactivate)
                        .unwrap_or(false)
                });
                if !suppress {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let changed = QL_STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else {
                    return false;
                };
                let next = hit_row_index_at(y, st.dpi, st.dialog_target.is_some(), st.hits.len())
                    .map(|i| i as i32)
                    .unwrap_or(-1);
                if next != st.hovered {
                    st.hovered = next;
                    true
                } else {
                    false
                }
            });
            if changed {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let clicked_expand = QL_STATE.with(|c| {
                let b = c.borrow();
                let Some(st) = b.as_ref() else {
                    return false;
                };
                x >= st.rc_expand_btn.left
                    && x <= st.rc_expand_btn.right
                    && y >= st.rc_expand_btn.top
                    && y <= st.rc_expand_btn.bottom
            });
            if clicked_expand {
                expand_to_full_workbench();
                return 0;
            }
            let row = QL_STATE.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let idx = hit_row_index_at(y, st.dpi, st.dialog_target.is_some(), st.hits.len())?;
                st.selected = idx;
                Some(idx)
            });
            if row.is_some() {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let row = QL_STATE.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let idx = hit_row_index_at(y, st.dpi, st.dialog_target.is_some(), st.hits.len())?;
                st.selected = idx;
                Some(idx)
            });
            if row.is_some() {
                execute_selected(false);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
