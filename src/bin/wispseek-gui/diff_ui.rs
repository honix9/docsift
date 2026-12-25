//! Native Win32 Apple-HIG Cross-Format Document Diff Window (`WispSeekDiffWindow`).
//!
//! Displays side-by-side or unified diffs across any WispSeek-supported formats
//! (`.docx`, `.wps`, `.pdf`, `.ofd`, `.xlsx`, `.pptx`, `.md`, `.txt`, etc.) with
//! inline character-level highlights, hunk navigation, drag-and-drop file loading,
//! Ctrl+Wheel zoom, and one-click Markdown report copy.

use std::cell::RefCell;
use std::ffi::{c_void, OsStr};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetTextExtentExPointW,
    GetTextExtentPoint32W, InvalidateRect, LineTo, MoveToEx, RedrawWindow, SelectObject, SetBkMode,
    SetTextColor, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FW_NORMAL,
    FW_SEMIBOLD, HBRUSH, HDC, HFONT, HGDIOBJ, PAINTSTRUCT, PS_SOLID, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_INVALIDATE, RDW_UPDATENOW, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Controls::{SetScrollInfo, DRAWITEMSTRUCT, ODS_DISABLED, ODS_SELECTED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F7, VK_NEXT, VK_PRIOR, VK_SHIFT,
    VK_UP,
};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetScrollInfo, GetWindowRect,
    IsWindow, KillTimer, LoadCursorW, MoveWindow, PostMessageW, RegisterClassW, SetTimer,
    SetWindowTextW, ShowWindow, BS_OWNERDRAW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, MINMAXINFO,
    SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBTRACK, SB_VERT, SCROLLINFO, SIF_ALL,
    SIF_POS, SIF_RANGE, SIF_TRACKPOS, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_DESTROY,
    WM_DRAWITEM, WM_DROPFILES, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEWHEEL, WM_PAINT, WM_SIZE, WM_TIMER, WM_VSCROLL, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use wispseek::diff::{
    diff_extracted_docs, extract_document_for_diff, suggest_counterpart_version, DiffOptions,
    DiffReport, DiffRowKind, DisplayItem, ExtractedDoc, DEFAULT_DIFF_MAX_BYTES,
};

use crate::gfx::Gdip;
use crate::theme::{file_badge, palette, rgb, Palette};

const WM_DIFF_LOAD_DONE: u32 = 0x8000 + 111;
const TIMER_COPY_FLASH: usize = 7701;

const ID_DIFF_PICK_LEFT: usize = 9401;
const ID_DIFF_PICK_RIGHT: usize = 9402;
const ID_DIFF_SWAP: usize = 9403;
const ID_DIFF_MODE_SPLIT: usize = 9404;
const ID_DIFF_MODE_UNIFIED: usize = 9405;
const ID_DIFF_ONLY_CHANGES: usize = 9406;
const ID_DIFF_IGNORE_WS: usize = 9407;
const ID_DIFF_PREV_HUNK: usize = 9408;
const ID_DIFF_NEXT_HUNK: usize = 9409;
const ID_DIFF_COPY_MD: usize = 9410;

// ---------------------------------------------------------------------------
// Dynamic comdlg32.dll GetOpenFileNameW (zero extra Cargo deps)
// ---------------------------------------------------------------------------

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: HWND,
    h_instance: *mut c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_EXPLORER: u32 = 0x0008_0000;

/// Opens a native Windows file picker filtered for WispSeek-supported documents.
pub unsafe fn pick_diff_file_dialog(owner: HWND, en: bool) -> Option<PathBuf> {
    let dll_w = to_wide("comdlg32.dll");
    let hmod = LoadLibraryW(dll_w.as_ptr());
    if hmod.is_null() {
        return None;
    }
    let sym = GetProcAddress(hmod, c"GetOpenFileNameW".as_ptr().cast())?;
    type FnGetOpenFileNameW = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;
    let get_open: FnGetOpenFileNameW = std::mem::transmute(sym);

    let filter_str = if en {
        "Supported Documents (*.docx;*.wps;*.pdf;*.ofd;*.doc;*.xlsx;*.pptx;*.md;*.txt)\0*.docx;*.wps;*.pdf;*.ofd;*.doc;*.xlsx;*.xls;*.pptx;*.ppt;*.et;*.dps;*.rtf;*.md;*.txt;*.csv;*.html;*.xml;*.json;*.rs;*.py;*.js;*.ts\0All Files (*.*)\0*.*\0\0"
    } else {
        "支持的文档 (*.docx;*.wps;*.pdf;*.ofd;*.doc;*.xlsx;*.pptx;*.md;*.txt)\0*.docx;*.wps;*.pdf;*.ofd;*.doc;*.xlsx;*.xls;*.pptx;*.ppt;*.et;*.dps;*.rtf;*.md;*.txt;*.csv;*.html;*.xml;*.json;*.rs;*.py;*.js;*.ts\0所有文件 (*.*)\0*.*\0\0"
    };
    let filter_w: Vec<u16> = filter_str.encode_utf16().collect();
    let title_w = to_wide(if en {
        "Select document to compare"
    } else {
        "选择要对比的文档"
    });
    let mut file_buf = vec![0u16; 4096];

    let mut ofn: OpenFileNameW = zeroed();
    ofn.l_struct_size = size_of::<OpenFileNameW>() as u32;
    ofn.hwnd_owner = owner;
    ofn.lpstr_filter = filter_w.as_ptr();
    ofn.n_filter_index = 1;
    ofn.lpstr_file = file_buf.as_mut_ptr();
    ofn.n_max_file = file_buf.len() as u32;
    ofn.lpstr_title = title_w.as_ptr();
    ofn.flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;

    if get_open(&mut ofn) != 0 {
        let end = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        if end > 0 {
            return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Diff semantic colors (Apple HIG Light & Dark)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct DiffColors {
    rem_bg: u32,
    rem_hl_bg: u32,
    rem_hl_fg: u32,
    rem_sign: u32,
    add_bg: u32,
    add_hl_bg: u32,
    add_hl_fg: u32,
    add_sign: u32,
    chg_pill_bg: u32,
    chg_pill_fg: u32,
    empty_cell: u32,
    fold_bg: u32,
}

fn diff_colors(dark: bool) -> DiffColors {
    if dark {
        DiffColors {
            rem_bg: rgb(52, 23, 27),
            rem_hl_bg: rgb(116, 36, 44),
            rem_hl_fg: rgb(255, 224, 226),
            rem_sign: rgb(255, 105, 97),
            add_bg: rgb(20, 46, 30),
            add_hl_bg: rgb(32, 98, 56),
            add_hl_fg: rgb(214, 250, 226),
            add_sign: rgb(48, 209, 88),
            chg_pill_bg: rgb(66, 46, 16),
            chg_pill_fg: rgb(255, 214, 102),
            empty_cell: rgb(25, 25, 28),
            fold_bg: rgb(36, 36, 40),
        }
    } else {
        DiffColors {
            rem_bg: rgb(255, 240, 241),
            rem_hl_bg: rgb(255, 198, 204),
            rem_hl_fg: rgb(138, 16, 26),
            rem_sign: rgb(215, 0, 21),
            add_bg: rgb(236, 251, 240),
            add_hl_bg: rgb(176, 238, 196),
            add_hl_fg: rgb(15, 92, 38),
            add_sign: rgb(26, 137, 55),
            chg_pill_bg: rgb(255, 243, 214),
            chg_pill_fg: rgb(156, 90, 0),
            empty_cell: rgb(249, 249, 251),
            fold_bg: rgb(242, 242, 247),
        }
    }
}

// ---------------------------------------------------------------------------
// Visual layout structures for wrapped virtualized diff painting
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct WrappedSegment {
    text: String,
    highlighted: bool,
}

#[derive(Clone)]
struct WrappedVisualLine {
    segments: Vec<WrappedSegment>,
}

enum LayoutBlockKind {
    Folded {
        hidden_lines: usize,
    },
    SplitRow {
        kind: DiffRowKind,
        hunk_id: Option<usize>,
        left_no: Option<usize>,
        right_no: Option<usize>,
        left_lines: Vec<WrappedVisualLine>,
        right_lines: Vec<WrappedVisualLine>,
    },
    UnifiedRow {
        kind: DiffRowKind,
        hunk_id: Option<usize>,
        left_no: Option<usize>,
        right_no: Option<usize>,
        is_added_side: bool,
        lines: Vec<WrappedVisualLine>,
    },
}

struct LayoutBlock {
    y_top: i32,
    height: i32,
    kind: LayoutBlockKind,
}

struct AsyncLoadResult {
    generation: u64,
    resolved_right_path: Option<PathBuf>,
    left_doc: Result<Option<ExtractedDoc>, String>,
    right_doc: Result<Option<ExtractedDoc>, String>,
    report: Option<DiffReport>,
}

struct DiffWindowState {
    hwnd: HWND,
    hwnd_canvas: HWND,
    hwnd_btn_pick_left: HWND,
    hwnd_btn_pick_right: HWND,
    hwnd_btn_swap: HWND,
    hwnd_btn_split: HWND,
    hwnd_btn_unified: HWND,
    hwnd_btn_only_changes: HWND,
    hwnd_btn_ignore_ws: HWND,
    hwnd_btn_prev_hunk: HWND,
    hwnd_btn_next_hunk: HWND,
    hwnd_btn_copy_md: HWND,

    left_path: Option<PathBuf>,
    right_path: Option<PathBuf>,
    suggest_candidates: Vec<PathBuf>,
    left_doc: Option<ExtractedDoc>,
    right_doc: Option<ExtractedDoc>,
    report: Option<DiffReport>,
    loading: bool,
    error_msg: Option<String>,
    generation: u64,
    pending_result: Arc<Mutex<Option<AsyncLoadResult>>>,

    // View state
    split_mode: bool,
    only_changes: bool,
    ignore_ws: bool,
    active_hunk: usize,
    zoom_pt: i32,
    scroll_y: i32,
    content_height: i32,
    copy_flashed: bool,

    // Layout rects
    rc_doc_left: RECT,
    rc_doc_right: RECT,
    rc_mode_track: RECT,
    rc_stats_strip: RECT,
    rc_hunk_counter: RECT,
    rc_canvas: RECT,
    blocks: Vec<LayoutBlock>,
    hunk_block_y: Vec<i32>,

    // Theme & resources
    dark_mode: bool,
    en: bool,
    dpi: i32,
    font_title: HFONT,
    font_body: HFONT,
    font_bold: HFONT,
    font_small: HFONT,
    font_mono: HFONT,
    gdip: Option<Gdip>,
}

thread_local! {
    static DIFF_STATE: RefCell<Option<DiffWindowState>> = const { RefCell::new(None) };
    static DIFF_GDIP_CACHE: RefCell<Option<Gdip>> = const { RefCell::new(None) };
}

unsafe fn take_or_init_diff_gdip() -> Option<Gdip> {
    DIFF_GDIP_CACHE
        .with(|c| c.borrow_mut().take())
        .or_else(|| Gdip::init())
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn dip(px: i32, dpi: i32) -> i32 {
    (px * dpi + 48) / 96
}

fn make_font(face: &str, pt: i32, weight: i32, dpi: i32) -> HFONT {
    let height = -((pt * dpi + 36) / 72);
    let wf = to_wide(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            0,
            wf.as_ptr(),
        )
    }
}

fn worker_exe_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let cli = dir.join("wispseek.exe");
    if cli.exists() {
        return Some(cli);
    }
    None
}

unsafe fn apply_dwm_dark(hwnd: HWND, dark: bool) {
    let dll_w = to_wide("dwmapi.dll");
    let hmod = LoadLibraryW(dll_w.as_ptr());
    if hmod.is_null() {
        return;
    }
    if let Some(sym) = GetProcAddress(hmod, c"DwmSetWindowAttribute".as_ptr().cast()) {
        type FnDwmSet = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32;
        let f: FnDwmSet = std::mem::transmute(sym);
        let val: i32 = i32::from(dark);
        let _ = f(
            hwnd,
            20,
            (&val as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
}

unsafe fn copy_string_to_clipboard(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    let bytes = wide.len() * size_of::<u16>();
    if OpenClipboard(hwnd) == 0 {
        return;
    }
    let _ = EmptyClipboard();
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if !hmem.is_null() {
        let ptr = GlobalLock(hmem) as *mut u16;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);
            let _ = SetClipboardData(13 /* CF_UNICODETEXT */, hmem);
        }
    }
    let _ = CloseClipboard();
}

// ---------------------------------------------------------------------------
// Public entrypoints
// ---------------------------------------------------------------------------

/// Opens or updates the native Cross-Format Document Diff window.
pub unsafe fn open_diff_window(
    owner: HWND,
    left_path: Option<PathBuf>,
    right_path: Option<PathBuf>,
    dark_mode: bool,
    en: bool,
    dpi: i32,
) {
    open_diff_window_with_candidates(owner, left_path, right_path, Vec::new(), dark_mode, en, dpi);
}

/// Opens or updates the Diff window immediately without blocking the UI thread,
/// optionally resolving a suggested counterpart version from `suggest_candidates`
/// in the background when `right_path` is `None`.
pub unsafe fn open_diff_window_with_candidates(
    owner: HWND,
    left_path: Option<PathBuf>,
    right_path: Option<PathBuf>,
    suggest_candidates: Vec<PathBuf>,
    dark_mode: bool,
    en: bool,
    dpi: i32,
) {
    let existing = DIFF_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|st| !st.hwnd.is_null() && IsWindow(st.hwnd) != 0)
            .map(|st| st.hwnd)
    });

    if let Some(hwnd) = existing {
        DIFF_STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark_mode = dark_mode;
                st.en = en;
                if left_path.is_some() {
                    st.left_path = left_path.clone();
                    st.left_doc = None;
                }
                if right_path.is_some() {
                    st.right_path = right_path.clone();
                    st.right_doc = None;
                    st.suggest_candidates.clear();
                } else if !suggest_candidates.is_empty() {
                    st.right_path = None;
                    st.right_doc = None;
                    st.suggest_candidates = suggest_candidates.clone();
                }
            }
        });
        apply_dwm_dark(hwnd, dark_mode);
        ShowWindow(hwnd, SW_RESTORE);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        trigger_diff_reload(hwnd);
        return;
    }

    let hinst = GetModuleHandleW(null());
    let cls_main = to_wide("WispSeekDiffWindow");
    let cls_canvas = to_wide("WispSeekDiffCanvas");

    let wc_main = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(diff_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls_main.as_ptr(),
    };
    RegisterClassW(&wc_main);

    let wc_canvas = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(diff_canvas_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls_canvas.as_ptr(),
    };
    RegisterClassW(&wc_canvas);

    let win_w = dip(1140, dpi);
    let win_h = dip(740, dpi);
    let mut x = 120;
    let mut y = 80;
    if !owner.is_null() {
        let mut orc: RECT = zeroed();
        if GetWindowRect(owner, &mut orc) != 0 {
            x = (orc.left + (orc.right - orc.left - win_w) / 2).max(24);
            y = (orc.top + (orc.bottom - orc.top - win_h) / 2).max(24);
        }
    }

    let title = to_wide(if en {
        "WispSeek — Cross-Format Document Diff"
    } else {
        "WispSeek 轻觅 · 跨格式文档对比"
    });

    let hwnd = CreateWindowExW(
        0,
        cls_main.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        x,
        y,
        win_w,
        win_h,
        owner,
        null_mut(),
        hinst,
        null(),
    );
    if hwnd.is_null() {
        return;
    }

    let make_btn = |id: usize, label: &str| -> HWND {
        let w = to_wide(label);
        CreateWindowExW(
            0,
            to_wide("BUTTON").as_ptr(),
            w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
            0,
            0,
            10,
            10,
            hwnd,
            id as _,
            hinst,
            null(),
        )
    };

    let hwnd_btn_pick_left = make_btn(ID_DIFF_PICK_LEFT, if en { "Choose..." } else { "选择..." });
    let hwnd_btn_pick_right =
        make_btn(ID_DIFF_PICK_RIGHT, if en { "Choose..." } else { "选择..." });
    let hwnd_btn_swap = make_btn(ID_DIFF_SWAP, "⇄");
    let hwnd_btn_split = make_btn(
        ID_DIFF_MODE_SPLIT,
        if en { "Side by Side" } else { "左右对照" },
    );
    let hwnd_btn_unified = make_btn(
        ID_DIFF_MODE_UNIFIED,
        if en { "Unified" } else { "上下合并" },
    );
    let hwnd_btn_only_changes = make_btn(
        ID_DIFF_ONLY_CHANGES,
        if en { "Only Changes" } else { "仅看差异" },
    );
    let hwnd_btn_ignore_ws = make_btn(
        ID_DIFF_IGNORE_WS,
        if en {
            "Ignore Whitespace"
        } else {
            "忽略空白排版"
        },
    );
    let hwnd_btn_prev_hunk = make_btn(ID_DIFF_PREV_HUNK, if en { "↑ Prev" } else { "↑ 上一处" });
    let hwnd_btn_next_hunk = make_btn(ID_DIFF_NEXT_HUNK, if en { "↓ Next" } else { "↓ 下一处" });
    let hwnd_btn_copy_md = make_btn(
        ID_DIFF_COPY_MD,
        if en {
            "Copy Report"
        } else {
            "复制差异报告"
        },
    );

    let hwnd_canvas = CreateWindowExW(
        0,
        cls_canvas.as_ptr(),
        to_wide("").as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_VSCROLL,
        0,
        0,
        10,
        10,
        hwnd,
        null_mut(),
        hinst,
        null(),
    );

    let zoom_pt = 10;
    let st = DiffWindowState {
        hwnd,
        hwnd_canvas,
        hwnd_btn_pick_left,
        hwnd_btn_pick_right,
        hwnd_btn_swap,
        hwnd_btn_split,
        hwnd_btn_unified,
        hwnd_btn_only_changes,
        hwnd_btn_ignore_ws,
        hwnd_btn_prev_hunk,
        hwnd_btn_next_hunk,
        hwnd_btn_copy_md,
        left_path,
        right_path,
        suggest_candidates,
        left_doc: None,
        right_doc: None,
        report: None,
        loading: false,
        error_msg: None,
        generation: 0,
        pending_result: Arc::new(Mutex::new(None)),
        split_mode: true,
        only_changes: true,
        ignore_ws: true,
        active_hunk: 0,
        zoom_pt,
        scroll_y: 0,
        content_height: 0,
        copy_flashed: false,
        rc_doc_left: zeroed(),
        rc_doc_right: zeroed(),
        rc_mode_track: zeroed(),
        rc_stats_strip: zeroed(),
        rc_hunk_counter: zeroed(),
        rc_canvas: zeroed(),
        blocks: Vec::new(),
        hunk_block_y: Vec::new(),
        dark_mode,
        en,
        dpi,
        font_title: make_font("Microsoft YaHei UI", 10, FW_SEMIBOLD as i32, dpi),
        font_body: make_font("Microsoft YaHei UI", zoom_pt, FW_NORMAL as i32, dpi),
        font_bold: make_font("Microsoft YaHei UI", 9, FW_SEMIBOLD as i32, dpi),
        font_small: make_font("Microsoft YaHei UI", 8, FW_NORMAL as i32, dpi),
        font_mono: make_font("Consolas", 9, FW_NORMAL as i32, dpi),
        gdip: take_or_init_diff_gdip(),
    };

    DIFF_STATE.with(|c| {
        *c.borrow_mut() = Some(st);
    });

    DragAcceptFiles(hwnd, 1);
    apply_dwm_dark(hwnd, dark_mode);
    layout_diff_window(hwnd);
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
    SetFocus(hwnd_canvas);
    trigger_diff_reload(hwnd);
}

/// Syncs dark/light theme when the user toggles appearance in the main window.
pub unsafe fn sync_diff_theme(dark_mode: bool) {
    let hwnd = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        st.dark_mode = dark_mode;
        Some(st.hwnd)
    });
    if let Some(h) = hwnd {
        if IsWindow(h) != 0 {
            apply_dwm_dark(h, dark_mode);
            RedrawWindow(
                h,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Background extraction & diff recomputation
// ---------------------------------------------------------------------------

unsafe fn trigger_diff_reload(hwnd: HWND) {
    let job = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        st.generation += 1;
        let gen = st.generation;
        st.error_msg = None;
        st.active_hunk = 0;
        st.scroll_y = 0;

        let need_async_suggest =
            st.left_path.is_some() && st.right_path.is_none() && !st.suggest_candidates.is_empty();
        if st.left_path.is_none() || (st.right_path.is_none() && !need_async_suggest) {
            st.loading = false;
            st.report = None;
            st.blocks.clear();
            st.hunk_block_y.clear();
            st.content_height = 0;
            return None;
        }

        let opts = DiffOptions {
            ignore_whitespace: st.ignore_ws,
            ignore_blank_lines: st.ignore_ws,
            context_lines: 3,
        };

        // If both docs are already cached for these exact paths, recompute cleanly.
        let left_cached = st
            .left_doc
            .as_ref()
            .zip(st.left_path.as_ref())
            .is_some_and(|(d, p)| Path::new(&d.path) == p.as_path());
        let right_cached = st
            .right_doc
            .as_ref()
            .zip(st.right_path.as_ref())
            .is_some_and(|(d, p)| Path::new(&d.path) == p.as_path());

        if left_cached && right_cached {
            st.loading = false;
            if let (Some(ld), Some(rd)) = (st.left_doc.as_ref(), st.right_doc.as_ref()) {
                st.report = Some(diff_extracted_docs(ld, rd, opts));
            }
            return None;
        }

        let candidates = if need_async_suggest {
            std::mem::take(&mut st.suggest_candidates)
        } else {
            Vec::new()
        };

        st.loading = true;
        st.report = None;
        st.blocks.clear();
        st.hunk_block_y.clear();

        Some((
            gen,
            st.left_path.clone(),
            st.right_path.clone(),
            candidates,
            opts,
            if left_cached {
                st.left_doc.clone()
            } else {
                None
            },
            if right_cached {
                st.right_doc.clone()
            } else {
                None
            },
            st.pending_result.clone(),
        ))
    });

    if let Some((gen, lp, rp, candidates, opts, cached_l, cached_r, slot)) = job {
        let hwnd_raw = hwnd as isize;
        let worker = worker_exe_path();
        thread::spawn(move || {
            // Resolve sibling version suggestion off the UI thread when needed.
            let resolved_rp = match (rp, lp.as_ref()) {
                (Some(p), _) => Some(p),
                (None, Some(lpath)) if !candidates.is_empty() => {
                    suggest_counterpart_version(lpath, &candidates)
                }
                _ => None,
            };

            if resolved_rp.is_none() {
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some(AsyncLoadResult {
                        generation: gen,
                        resolved_right_path: None,
                        left_doc: Ok(cached_l),
                        right_doc: Ok(None),
                        report: None,
                    });
                }
                PostMessageW(hwnd_raw as HWND, WM_DIFF_LOAD_DONE, 0, 0);
                return;
            }

            // Extract left and right documents in parallel (cuts two-PDF/DOCX latency in half).
            let worker_ref = worker.as_deref();
            let (left_res, right_res) = thread::scope(|s| {
                let lh = s.spawn(|| match (cached_l, lp.as_ref()) {
                    (Some(doc), _) => Ok(Some(doc)),
                    (None, Some(p)) => {
                        extract_document_for_diff(p, worker_ref, DEFAULT_DIFF_MAX_BYTES).map(Some)
                    }
                    (None, None) => Ok(None),
                });
                let rh = s.spawn(|| match (cached_r, resolved_rp.as_ref()) {
                    (Some(doc), _) => Ok(Some(doc)),
                    (None, Some(p)) => {
                        extract_document_for_diff(p, worker_ref, DEFAULT_DIFF_MAX_BYTES).map(Some)
                    }
                    (None, None) => Ok(None),
                });
                let lr = lh
                    .join()
                    .unwrap_or_else(|_| Err("左侧文档提取线程异常终止".to_string()));
                let rr = rh
                    .join()
                    .unwrap_or_else(|_| Err("右侧文档提取线程异常终止".to_string()));
                (lr, rr)
            });

            // Compute diff on the background thread so UI stays 100% responsive.
            let report = match (&left_res, &right_res) {
                (Ok(Some(ld)), Ok(Some(rd))) => Some(diff_extracted_docs(ld, rd, opts)),
                _ => None,
            };

            if let Ok(mut guard) = slot.lock() {
                *guard = Some(AsyncLoadResult {
                    generation: gen,
                    resolved_right_path: resolved_rp,
                    left_doc: left_res,
                    right_doc: right_res,
                    report,
                });
            }
            PostMessageW(hwnd_raw as HWND, WM_DIFF_LOAD_DONE, 0, 0);
        });
    } else {
        rebuild_canvas_layout();
    }

    InvalidateRect(hwnd, null(), 0);
    DIFF_STATE.with(|c| {
        if let Some(st) = c.borrow().as_ref() {
            InvalidateRect(st.hwnd_canvas, null(), 0);
        }
    });
}

unsafe fn handle_async_load_done(hwnd: HWND) {
    let mut should_relayout = false;
    DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut() else {
            return;
        };
        let res = st.pending_result.lock().ok().and_then(|mut g| g.take());
        let Some(res) = res else {
            return;
        };
        if res.generation != st.generation {
            return;
        }
        st.loading = false;
        if let Some(rp) = res.resolved_right_path {
            st.right_path = Some(rp);
        }
        match (res.left_doc, res.right_doc, res.report) {
            (Ok(Some(ld)), Ok(Some(rd)), Some(rep)) => {
                st.left_doc = Some(ld);
                st.right_doc = Some(rd);
                st.report = Some(rep);
                st.error_msg = None;
                st.active_hunk = 0;
                st.scroll_y = 0;
                should_relayout = true;
            }
            (Err(e), _, _) | (_, Err(e), _) => {
                st.report = None;
                st.error_msg = Some(e);
                st.blocks.clear();
                st.hunk_block_y.clear();
                should_relayout = true;
            }
            _ => {
                st.report = None;
                st.blocks.clear();
                should_relayout = true;
            }
        }
    });

    if should_relayout {
        rebuild_canvas_layout();
        // Auto-scroll to first diff hunk if there are changes and we are in full-doc mode.
        let has_hunks = DIFF_STATE.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|st| !st.hunk_block_y.is_empty())
        });
        if has_hunks {
            jump_to_hunk(0);
        }
    }
    RedrawWindow(
        hwnd,
        null(),
        null_mut(),
        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
    );
}

// ---------------------------------------------------------------------------
// Layout & wrapping engine
// ---------------------------------------------------------------------------

unsafe fn layout_diff_window(hwnd: HWND) {
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(400);
    let h = (rc.bottom - rc.top).max(300);

    let moves = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut() else {
            return Vec::new();
        };
        let d = st.dpi;
        let pad = dip(16, d);
        let top_bar_h = dip(58, d);
        let ctrl_bar_h = dip(44, d);

        // Row 1: Left Doc Capsule | Swap | Right Doc Capsule
        let swap_w = dip(32, d);
        let swap_h = dip(28, d);
        let card_h = dip(42, d);
        let card_y = dip(8, d);
        let gap = dip(10, d);
        let card_w = ((w - pad * 2 - swap_w - gap * 2) / 2).max(dip(180, d));

        st.rc_doc_left = RECT {
            left: pad,
            top: card_y,
            right: pad + card_w,
            bottom: card_y + card_h,
        };
        let swap_x = st.rc_doc_left.right + gap;
        let swap_y = card_y + (card_h - swap_h) / 2;
        st.rc_doc_right = RECT {
            left: swap_x + swap_w + gap,
            top: card_y,
            right: w - pad,
            bottom: card_y + card_h,
        };

        let pick_w = dip(64, d);
        let pick_h = dip(26, d);
        let pick_y = card_y + (card_h - pick_h) / 2;
        let pick_l_x = st.rc_doc_left.right - pick_w - dip(8, d);
        let pick_r_x = st.rc_doc_right.right - pick_w - dip(8, d);

        // Row 2: Apple Segmented Mode | Filter Pills | Stats | Hunk Nav | Copy Report
        let cy = top_bar_h + dip(7, d);
        let seg_h = dip(24, d);
        let seg_pad = dip(3, d);
        let track_h = seg_h + seg_pad * 2;
        let w_split = if st.en { dip(88, d) } else { dip(74, d) };
        let w_uni = if st.en { dip(68, d) } else { dip(74, d) };

        st.rc_mode_track = RECT {
            left: pad,
            top: cy,
            right: pad + seg_pad * 2 + w_split + w_uni,
            bottom: cy + track_h,
        };

        let pill_h = dip(28, d);
        let pill_y = cy + (track_h - pill_h) / 2;
        let w_only = if st.en { dip(92, d) } else { dip(72, d) };
        let w_ws = if st.en { dip(118, d) } else { dip(96, d) };
        let x_only = st.rc_mode_track.right + dip(10, d);
        let x_ws = x_only + w_only + dip(6, d);

        // Right-aligned Copy + Prev/Next + Counter
        let w_copy = if st.en { dip(94, d) } else { dip(98, d) };
        let w_nav = if st.en { dip(60, d) } else { dip(68, d) };
        let w_cnt = dip(56, d);

        let x_copy = w - pad - w_copy;
        let x_next = x_copy - dip(8, d) - w_nav;
        let x_prev = x_next - dip(4, d) - w_nav;
        let x_cnt = x_prev - dip(6, d) - w_cnt;

        st.rc_hunk_counter = RECT {
            left: x_cnt,
            top: pill_y,
            right: x_cnt + w_cnt,
            bottom: pill_y + pill_h,
        };

        st.rc_stats_strip = RECT {
            left: x_ws + w_ws + dip(10, d),
            top: pill_y,
            right: (x_cnt - dip(8, d)).max(x_ws + w_ws + dip(10, d)),
            bottom: pill_y + pill_h,
        };

        // Canvas rect
        let canvas_top = top_bar_h + ctrl_bar_h;
        st.rc_canvas = RECT {
            left: 0,
            top: canvas_top,
            right: w,
            bottom: h,
        };

        vec![
            (st.hwnd_btn_pick_left, pick_l_x, pick_y, pick_w, pick_h),
            (st.hwnd_btn_pick_right, pick_r_x, pick_y, pick_w, pick_h),
            (st.hwnd_btn_swap, swap_x, swap_y, swap_w, swap_h),
            (
                st.hwnd_btn_split,
                st.rc_mode_track.left + seg_pad,
                st.rc_mode_track.top + seg_pad,
                w_split,
                seg_h,
            ),
            (
                st.hwnd_btn_unified,
                st.rc_mode_track.left + seg_pad + w_split,
                st.rc_mode_track.top + seg_pad,
                w_uni,
                seg_h,
            ),
            (st.hwnd_btn_only_changes, x_only, pill_y, w_only, pill_h),
            (st.hwnd_btn_ignore_ws, x_ws, pill_y, w_ws, pill_h),
            (st.hwnd_btn_prev_hunk, x_prev, pill_y, w_nav, pill_h),
            (st.hwnd_btn_next_hunk, x_next, pill_y, w_nav, pill_h),
            (st.hwnd_btn_copy_md, x_copy, pill_y, w_copy, pill_h),
            (st.hwnd_canvas, 0, canvas_top, w, (h - canvas_top).max(40)),
        ]
    });

    for (hctl, x, y, cw, ch) in moves {
        if !hctl.is_null() {
            MoveWindow(hctl, x, y, cw, ch, 1);
        }
    }

    rebuild_canvas_layout();
}

unsafe fn rebuild_canvas_layout() {
    DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut() else {
            return;
        };
        st.blocks.clear();
        st.hunk_block_y.clear();
        st.content_height = 0;

        let Some(report) = st.report.as_ref() else {
            sync_scrollbar(st);
            return;
        };

        let mut crc: RECT = zeroed();
        GetClientRect(st.hwnd_canvas, &mut crc);
        let cw = (crc.right - crc.left).max(320);
        let d = st.dpi;
        let line_h = dip((st.zoom_pt * 2 + 2).max(18), d);
        let row_pad_v = dip(4, d);
        let fold_h = dip(28, d);

        let hdc = CreateCompatibleDC(null_mut());
        let old_font = SelectObject(hdc, st.font_body as HGDIOBJ);

        let items = report.visible_items(st.only_changes, 3);
        let mut y = dip(6, d);
        let mut seen_hunks: usize = 0;

        if st.split_mode {
            let half = cw / 2;
            let gutter_w = dip(46, d);
            let sign_w = dip(16, d);
            let text_max_w = (half - gutter_w - sign_w - dip(14, d)).max(dip(80, d));

            for item in items {
                match item {
                    DisplayItem::Folded { hidden_lines, .. } => {
                        st.blocks.push(LayoutBlock {
                            y_top: y,
                            height: fold_h,
                            kind: LayoutBlockKind::Folded { hidden_lines },
                        });
                        y += fold_h;
                    }
                    DisplayItem::Row(row_idx) => {
                        let row = &report.rows[row_idx];
                        if let Some(hid) = row.hunk_id {
                            while seen_hunks <= hid {
                                st.hunk_block_y.push(y);
                                seen_hunks += 1;
                            }
                        }
                        let l_lines = if row.kind == DiffRowKind::Added {
                            Vec::new()
                        } else {
                            wrap_text_with_highlights(
                                hdc,
                                &row.left_text,
                                &row.left_highlights,
                                text_max_w,
                            )
                        };
                        let r_lines = if row.kind == DiffRowKind::Removed {
                            Vec::new()
                        } else {
                            wrap_text_with_highlights(
                                hdc,
                                &row.right_text,
                                &row.right_highlights,
                                text_max_w,
                            )
                        };
                        let vis_count = l_lines.len().max(r_lines.len()).max(1) as i32;
                        let bh = vis_count * line_h + row_pad_v * 2;
                        st.blocks.push(LayoutBlock {
                            y_top: y,
                            height: bh,
                            kind: LayoutBlockKind::SplitRow {
                                kind: row.kind,
                                hunk_id: row.hunk_id,
                                left_no: row.left_no,
                                right_no: row.right_no,
                                left_lines: l_lines,
                                right_lines: r_lines,
                            },
                        });
                        y += bh;
                    }
                }
            }
        } else {
            // Unified mode
            let gutter_w = dip(84, d);
            let sign_w = dip(18, d);
            let text_max_w = (cw - gutter_w - sign_w - dip(24, d)).max(dip(120, d));

            for item in items {
                match item {
                    DisplayItem::Folded { hidden_lines, .. } => {
                        st.blocks.push(LayoutBlock {
                            y_top: y,
                            height: fold_h,
                            kind: LayoutBlockKind::Folded { hidden_lines },
                        });
                        y += fold_h;
                    }
                    DisplayItem::Row(row_idx) => {
                        let row = &report.rows[row_idx];
                        if let Some(hid) = row.hunk_id {
                            while seen_hunks <= hid {
                                st.hunk_block_y.push(y);
                                seen_hunks += 1;
                            }
                        }
                        match row.kind {
                            DiffRowKind::Equal => {
                                let lines =
                                    wrap_text_with_highlights(hdc, &row.left_text, &[], text_max_w);
                                let bh = (lines.len().max(1) as i32) * line_h + row_pad_v * 2;
                                st.blocks.push(LayoutBlock {
                                    y_top: y,
                                    height: bh,
                                    kind: LayoutBlockKind::UnifiedRow {
                                        kind: DiffRowKind::Equal,
                                        hunk_id: None,
                                        left_no: row.left_no,
                                        right_no: row.right_no,
                                        is_added_side: false,
                                        lines,
                                    },
                                });
                                y += bh;
                            }
                            DiffRowKind::Removed => {
                                let lines = wrap_text_with_highlights(
                                    hdc,
                                    &row.left_text,
                                    &row.left_highlights,
                                    text_max_w,
                                );
                                let bh = (lines.len().max(1) as i32) * line_h + row_pad_v * 2;
                                st.blocks.push(LayoutBlock {
                                    y_top: y,
                                    height: bh,
                                    kind: LayoutBlockKind::UnifiedRow {
                                        kind: DiffRowKind::Removed,
                                        hunk_id: row.hunk_id,
                                        left_no: row.left_no,
                                        right_no: None,
                                        is_added_side: false,
                                        lines,
                                    },
                                });
                                y += bh;
                            }
                            DiffRowKind::Added => {
                                let lines = wrap_text_with_highlights(
                                    hdc,
                                    &row.right_text,
                                    &row.right_highlights,
                                    text_max_w,
                                );
                                let bh = (lines.len().max(1) as i32) * line_h + row_pad_v * 2;
                                st.blocks.push(LayoutBlock {
                                    y_top: y,
                                    height: bh,
                                    kind: LayoutBlockKind::UnifiedRow {
                                        kind: DiffRowKind::Added,
                                        hunk_id: row.hunk_id,
                                        left_no: None,
                                        right_no: row.right_no,
                                        is_added_side: true,
                                        lines,
                                    },
                                });
                                y += bh;
                            }
                            DiffRowKind::Changed => {
                                let l_lines = wrap_text_with_highlights(
                                    hdc,
                                    &row.left_text,
                                    &row.left_highlights,
                                    text_max_w,
                                );
                                let l_bh = (l_lines.len().max(1) as i32) * line_h + row_pad_v * 2;
                                st.blocks.push(LayoutBlock {
                                    y_top: y,
                                    height: l_bh,
                                    kind: LayoutBlockKind::UnifiedRow {
                                        kind: DiffRowKind::Changed,
                                        hunk_id: row.hunk_id,
                                        left_no: row.left_no,
                                        right_no: None,
                                        is_added_side: false,
                                        lines: l_lines,
                                    },
                                });
                                y += l_bh;

                                let r_lines = wrap_text_with_highlights(
                                    hdc,
                                    &row.right_text,
                                    &row.right_highlights,
                                    text_max_w,
                                );
                                let r_bh = (r_lines.len().max(1) as i32) * line_h + row_pad_v * 2;
                                st.blocks.push(LayoutBlock {
                                    y_top: y,
                                    height: r_bh,
                                    kind: LayoutBlockKind::UnifiedRow {
                                        kind: DiffRowKind::Changed,
                                        hunk_id: row.hunk_id,
                                        left_no: None,
                                        right_no: row.right_no,
                                        is_added_side: true,
                                        lines: r_lines,
                                    },
                                });
                                y += r_bh;
                            }
                        }
                    }
                }
            }
        }

        SelectObject(hdc, old_font);
        DeleteDC(hdc);

        st.content_height = y + dip(24, d);
        sync_scrollbar(st);
    });
}

/// Wraps a UTF-8 string into visual lines fitting `max_px` using Win32 `GetTextExtentExPointW`,
/// splitting each visual line into highlighted and plain segments.
unsafe fn wrap_text_with_highlights(
    hdc: HDC,
    text: &str,
    highlights: &[(usize, usize)],
    max_px: i32,
) -> Vec<WrappedVisualLine> {
    if text.is_empty() {
        return vec![WrappedVisualLine {
            segments: Vec::new(),
        }];
    }

    // Build mapping from UTF-16 code-unit index -> UTF-8 byte offset.
    let mut wide: Vec<u16> = Vec::with_capacity(text.len());
    let mut u16_to_byte: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (b_idx, ch) in text.char_indices() {
        let mut buf = [0u16; 2];
        let enc = ch.encode_utf16(&mut buf);
        for u in enc.iter().copied() {
            wide.push(u);
            u16_to_byte.push(b_idx);
        }
    }
    u16_to_byte.push(text.len());

    let mut out = Vec::new();
    let mut u_pos = 0usize;
    let total_u = wide.len();

    while u_pos < total_u {
        let rem = &wide[u_pos..];
        let mut fit: i32 = 0;
        let mut sz: SIZE = zeroed();
        let ok = GetTextExtentExPointW(
            hdc,
            rem.as_ptr(),
            rem.len().min(4096) as i32,
            max_px,
            &mut fit,
            null_mut(),
            &mut sz,
        );
        let mut take = if ok != 0 && fit > 0 { fit as usize } else { 1 };
        // Never split inside a UTF-16 surrogate pair.
        if u_pos + take < total_u && (0xDC00..=0xDFFF).contains(&wide[u_pos + take]) {
            take = (take + 1).min(rem.len());
        }
        let b_start = u16_to_byte[u_pos];
        let b_end = u16_to_byte[(u_pos + take).min(total_u)];
        let segments = slice_segments(text, b_start, b_end, highlights);
        out.push(WrappedVisualLine { segments });
        u_pos += take;
    }

    out
}

fn slice_segments(
    text: &str,
    line_start: usize,
    line_end: usize,
    highlights: &[(usize, usize)],
) -> Vec<WrappedSegment> {
    if line_start >= line_end {
        return Vec::new();
    }
    if highlights.is_empty() {
        return vec![WrappedSegment {
            text: text[line_start..line_end].to_string(),
            highlighted: false,
        }];
    }
    let mut segs = Vec::new();
    let mut cur = line_start;
    for &(hs, he) in highlights {
        if he <= line_start {
            continue;
        }
        if hs >= line_end {
            break;
        }
        let os = hs.max(cur);
        let oe = he.min(line_end);
        if os > cur {
            segs.push(WrappedSegment {
                text: text[cur..os].to_string(),
                highlighted: false,
            });
        }
        if oe > os {
            segs.push(WrappedSegment {
                text: text[os..oe].to_string(),
                highlighted: true,
            });
            cur = oe;
        }
    }
    if cur < line_end {
        segs.push(WrappedSegment {
            text: text[cur..line_end].to_string(),
            highlighted: false,
        });
    }
    segs
}

unsafe fn sync_scrollbar(st: &mut DiffWindowState) {
    let mut crc: RECT = zeroed();
    GetClientRect(st.hwnd_canvas, &mut crc);
    let view_h = (crc.bottom - crc.top).max(1);
    let max_scroll = (st.content_height - view_h).max(0);
    st.scroll_y = st.scroll_y.clamp(0, max_scroll);

    let si = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_POS | 0x0002, /* SIF_PAGE */
        nMin: 0,
        nMax: st.content_height.max(view_h),
        nPage: view_h as u32,
        nPos: st.scroll_y,
        nTrackPos: 0,
    };
    SetScrollInfo(st.hwnd_canvas, SB_VERT, &si, 1);
}

unsafe fn jump_to_hunk(target_idx: usize) {
    let changed = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        if st.hunk_block_y.is_empty() {
            return None;
        }
        let idx = target_idx % st.hunk_block_y.len();
        st.active_hunk = idx;
        let y = (st.hunk_block_y[idx] - dip(28, st.dpi)).max(0);
        st.scroll_y = y;
        sync_scrollbar(st);
        Some((st.hwnd, st.hwnd_canvas))
    });
    if let Some((hmain, hcan)) = changed {
        InvalidateRect(hmain, null(), 0);
        InvalidateRect(hcan, null(), 0);
    }
}

unsafe fn step_hunk(forward: bool) {
    let next = DIFF_STATE.with(|c| {
        let b = c.borrow();
        let st = b.as_ref()?;
        let n = st.hunk_block_y.len();
        if n == 0 {
            return None;
        }
        Some(if forward {
            (st.active_hunk + 1) % n
        } else if st.active_hunk == 0 {
            n - 1
        } else {
            st.active_hunk - 1
        })
    });
    if let Some(idx) = next {
        jump_to_hunk(idx);
    }
}

// ---------------------------------------------------------------------------
// Main Diff Window WndProc
// ---------------------------------------------------------------------------

unsafe extern "system" fn diff_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut MINMAXINFO);
            let d = DIFF_STATE.with(|c| c.borrow().as_ref().map(|s| s.dpi).unwrap_or(96));
            mmi.ptMinTrackSize.x = dip(780, d);
            mmi.ptMinTrackSize.y = dip(500, d);
            0
        }
        WM_SIZE => {
            layout_diff_window(hwnd);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DIFF_LOAD_DONE => {
            handle_async_load_done(hwnd);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_COPY_FLASH {
                KillTimer(hwnd, TIMER_COPY_FLASH);
                let btn = DIFF_STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    st.copy_flashed = false;
                    Some((st.hwnd_btn_copy_md, st.en))
                });
                if let Some((hb, en)) = btn {
                    let lbl = to_wide(if en {
                        "Copy Report"
                    } else {
                        "复制差异报告"
                    });
                    SetWindowTextW(hb, lbl.as_ptr());
                    InvalidateRect(hb, null(), 0);
                }
            }
            0
        }
        WM_DROPFILES => {
            let hdrop = wparam as HDROP;
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, null_mut(), 0);
            let mut dropped = Vec::new();
            for i in 0..count.min(2) {
                let len = DragQueryFileW(hdrop, i, null_mut(), 0) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                if p.is_file() {
                    dropped.push(p);
                }
            }
            let mut drop_pt: POINT = zeroed();
            let _ = windows_sys::Win32::UI::Shell::DragQueryPoint(hdrop, &mut drop_pt);
            DragFinish(hdrop);

            if !dropped.is_empty() {
                let mut crc: RECT = zeroed();
                GetClientRect(hwnd, &mut crc);
                let mid = (crc.right - crc.left) / 2;
                DIFF_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if dropped.len() >= 2 {
                            st.left_path = Some(dropped[0].clone());
                            st.right_path = Some(dropped[1].clone());
                            st.left_doc = None;
                            st.right_doc = None;
                        } else if drop_pt.x < mid || st.left_path.is_none() {
                            st.left_path = Some(dropped[0].clone());
                            st.left_doc = None;
                        } else {
                            st.right_path = Some(dropped[0].clone());
                            st.right_doc = None;
                        }
                    }
                });
                trigger_diff_reload(hwnd);
            }
            0
        }
        WM_KEYDOWN => {
            handle_diff_keydown(hwnd, wparam);
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            handle_diff_command(hwnd, id);
            0
        }
        WM_DRAWITEM => {
            let dis = &*(lparam as *const DRAWITEMSTRUCT);
            draw_diff_button(dis);
            1
        }
        WM_PAINT => {
            paint_diff_chrome(hwnd);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            DIFF_STATE.with(|c| {
                if let Some(mut st) = c.borrow_mut().take() {
                    if let Some(gp) = st.gdip.take() {
                        DIFF_GDIP_CACHE.with(|cache| {
                            *cache.borrow_mut() = Some(gp);
                        });
                    }
                    if !st.font_title.is_null() {
                        DeleteObject(st.font_title as HGDIOBJ);
                    }
                    if !st.font_body.is_null() {
                        DeleteObject(st.font_body as HGDIOBJ);
                    }
                    if !st.font_bold.is_null() {
                        DeleteObject(st.font_bold as HGDIOBJ);
                    }
                    if !st.font_small.is_null() {
                        DeleteObject(st.font_small as HGDIOBJ);
                    }
                    if !st.font_mono.is_null() {
                        DeleteObject(st.font_mono as HGDIOBJ);
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_diff_keydown(hwnd: HWND, vk: WPARAM) {
    let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
    let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
    match vk as u16 {
        v if v == VK_ESCAPE => {
            DestroyWindow(hwnd);
        }
        v if v == VK_F7 => {
            step_hunk(!shift);
        }
        v if v == VK_UP => scroll_canvas_by(-60),
        v if v == VK_DOWN => scroll_canvas_by(60),
        v if v == VK_PRIOR => scroll_canvas_by(-420),
        v if v == VK_NEXT => scroll_canvas_by(420),
        v if v == b'C' as u16 && ctrl => handle_diff_command(hwnd, ID_DIFF_COPY_MD),
        _ => {}
    }
}

unsafe fn handle_diff_command(hwnd: HWND, id: usize) {
    let en = DIFF_STATE.with(|c| c.borrow().as_ref().map(|s| s.en).unwrap_or(false));
    match id {
        ID_DIFF_PICK_LEFT => {
            if let Some(p) = pick_diff_file_dialog(hwnd, en) {
                DIFF_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.left_path = Some(p);
                        st.left_doc = None;
                    }
                });
                trigger_diff_reload(hwnd);
            }
        }
        ID_DIFF_PICK_RIGHT => {
            if let Some(p) = pick_diff_file_dialog(hwnd, en) {
                DIFF_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.right_path = Some(p);
                        st.right_doc = None;
                    }
                });
                trigger_diff_reload(hwnd);
            }
        }
        ID_DIFF_SWAP => {
            DIFF_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    std::mem::swap(&mut st.left_path, &mut st.right_path);
                    std::mem::swap(&mut st.left_doc, &mut st.right_doc);
                }
            });
            trigger_diff_reload(hwnd);
        }
        ID_DIFF_MODE_SPLIT => {
            DIFF_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.split_mode = true;
                }
            });
            rebuild_canvas_layout();
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        ID_DIFF_MODE_UNIFIED => {
            DIFF_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.split_mode = false;
                }
            });
            rebuild_canvas_layout();
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        ID_DIFF_ONLY_CHANGES => {
            DIFF_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.only_changes = !st.only_changes;
                }
            });
            rebuild_canvas_layout();
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        ID_DIFF_IGNORE_WS => {
            DIFF_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.ignore_ws = !st.ignore_ws;
                }
            });
            trigger_diff_reload(hwnd);
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        ID_DIFF_PREV_HUNK => step_hunk(false),
        ID_DIFF_NEXT_HUNK => step_hunk(true),
        ID_DIFF_COPY_MD => {
            let md = DIFF_STATE.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let md = st.report.as_ref()?.to_markdown(st.en);
                st.copy_flashed = true;
                let lbl = to_wide(if st.en {
                    "✓ Copied"
                } else {
                    "✓ 已复制报告"
                });
                SetWindowTextW(st.hwnd_btn_copy_md, lbl.as_ptr());
                InvalidateRect(st.hwnd_btn_copy_md, null(), 0);
                Some(md)
            });
            if let Some(md) = md {
                copy_string_to_clipboard(hwnd, &md);
                SetTimer(hwnd, TIMER_COPY_FLASH, 1800, None);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Chrome & Owner-Draw Buttons Painting (Apple HIG)
// ---------------------------------------------------------------------------

unsafe fn paint_diff_chrome(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem_dc, bmp as HGDIOBJ);

    DIFF_STATE.with(|c| {
        let b = c.borrow();
        let Some(st) = b.as_ref() else {
            return;
        };
        let pal = palette(st.dark_mode);
        let d = st.dpi;
        let dc_clr = diff_colors(st.dark_mode);

        // Fill top chrome bar
        let top_rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: st.rc_canvas.top,
        };
        fill_solid(mem_dc, &top_rc, pal.chrome_bg);

        // Bottom hairline separating chrome from diff paper
        let line_rc = RECT {
            left: 0,
            top: st.rc_canvas.top - 1,
            right: w,
            bottom: st.rc_canvas.top,
        };
        fill_solid(mem_dc, &line_rc, pal.hairline);

        // Draw Left & Right Document Capsules
        draw_doc_capsule(
            mem_dc,
            st,
            pal,
            &st.rc_doc_left,
            st.left_path.as_deref(),
            st.left_doc.as_ref(),
            if st.en {
                "Base (Left)"
            } else {
                "基准文档（左）"
            },
        );
        draw_doc_capsule(
            mem_dc,
            st,
            pal,
            &st.rc_doc_right,
            st.right_path.as_deref(),
            st.right_doc.as_ref(),
            if st.en {
                "Revised (Right)"
            } else {
                "对比文档（右）"
            },
        );

        // Draw Apple recessed Segmented Control track for Split / Unified
        if let Some(ref gp) = st.gdip {
            gp.round_rect(
                mem_dc,
                &st.rc_mode_track,
                dip(8, d) as f32,
                Some(pal.segment_track),
                None,
            );
        } else {
            fill_solid(mem_dc, &st.rc_mode_track, pal.segment_track);
        }

        // Draw Stats Telemetry Strip
        if let Some(ref rep) = st.report {
            paint_stats_strip(mem_dc, st, pal, dc_clr, rep);
        }

        // Draw Hunk Counter ("1 / 6")
        if st.rc_hunk_counter.right > st.rc_hunk_counter.left {
            SetBkMode(mem_dc, TRANSPARENT as i32);
            SelectObject(mem_dc, st.font_bold as HGDIOBJ);
            SetTextColor(mem_dc, pal.ink_secondary);
            let cnt_txt = if let Some(ref rep) = st.report {
                if rep.stats.hunk_count == 0 {
                    "0 / 0".to_string()
                } else {
                    format!("{} / {}", st.active_hunk + 1, rep.stats.hunk_count)
                }
            } else {
                "—".to_string()
            };
            let wcnt = to_wide(&cnt_txt);
            let mut tr = st.rc_hunk_counter;
            DrawTextW(
                mem_dc,
                wcnt.as_ptr(),
                (wcnt.len() - 1) as i32,
                &mut tr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    });

    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(bmp as HGDIOBJ);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

unsafe fn draw_doc_capsule(
    hdc: HDC,
    st: &DiffWindowState,
    pal: &Palette,
    rc: &RECT,
    path: Option<&Path>,
    doc: Option<&ExtractedDoc>,
    placeholder: &str,
) {
    let d = st.dpi;
    if let Some(ref gp) = st.gdip {
        gp.round_rect(
            hdc,
            rc,
            dip(10, d) as f32,
            Some(pal.surface_elevated),
            Some((pal.hairline, 1.0)),
        );
    } else {
        fill_solid(hdc, rc, pal.surface_elevated);
    }

    SetBkMode(hdc, TRANSPARENT as i32);
    let btn_reserve = dip(80, d);
    let mut tx = rc.left + dip(10, d);
    let max_x = (rc.right - btn_reserve).max(tx + dip(40, d));

    if let Some(p) = path {
        let p_str = p.to_string_lossy();
        let badge = file_badge(&p_str, st.dark_mode);
        let bw = dip(38, d);
        let bh = dip(20, d);
        let by = rc.top + (rc.bottom - rc.top - bh) / 2;
        let brc = RECT {
            left: tx,
            top: by,
            right: tx + bw,
            bottom: by + bh,
        };
        if let Some(ref gp) = st.gdip {
            gp.round_rect(hdc, &brc, dip(5, d) as f32, Some(badge.bg), None);
        } else {
            fill_solid(hdc, &brc, badge.bg);
        }
        SelectObject(hdc, st.font_small as HGDIOBJ);
        SetTextColor(hdc, badge.fg);
        let wb = to_wide(badge.label);
        let mut btr = brc;
        DrawTextW(
            hdc,
            wb.as_ptr(),
            (wb.len() - 1) as i32,
            &mut btr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        tx += bw + dip(8, d);

        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or(&p_str);
        SelectObject(hdc, st.font_title as HGDIOBJ);
        SetTextColor(hdc, pal.ink_primary);
        let wf = to_wide(fname);
        let mut r1 = RECT {
            left: tx,
            top: rc.top + dip(4, d),
            right: max_x,
            bottom: rc.top + dip(22, d),
        };
        DrawTextW(
            hdc,
            wf.as_ptr(),
            (wf.len() - 1) as i32,
            &mut r1,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let sub = if let Some(ed) = doc {
            if st.en {
                format!(
                    "{} lines · {} chars · {}",
                    ed.line_count, ed.char_count, ed.engine
                )
            } else {
                format!(
                    "{} 行 · {} 字 · {} 提取",
                    ed.line_count, ed.char_count, ed.engine
                )
            }
        } else {
            p.parent()
                .map(|pp| pp.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        SelectObject(hdc, st.font_small as HGDIOBJ);
        SetTextColor(hdc, pal.ink_muted);
        let ws = to_wide(&sub);
        let mut r2 = RECT {
            left: tx,
            top: rc.top + dip(22, d),
            right: max_x,
            bottom: rc.bottom - dip(3, d),
        };
        DrawTextW(
            hdc,
            ws.as_ptr(),
            (ws.len() - 1) as i32,
            &mut r2,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    } else {
        SelectObject(hdc, st.font_body as HGDIOBJ);
        SetTextColor(hdc, pal.ink_muted);
        let wp = to_wide(placeholder);
        let mut tr = RECT {
            left: tx,
            top: rc.top,
            right: max_x,
            bottom: rc.bottom,
        };
        DrawTextW(
            hdc,
            wp.as_ptr(),
            (wp.len() - 1) as i32,
            &mut tr,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}

unsafe fn paint_stats_strip(
    hdc: HDC,
    st: &DiffWindowState,
    pal: &Palette,
    dc_clr: DiffColors,
    rep: &DiffReport,
) {
    let strip = st.rc_stats_strip;
    if strip.right - strip.left < dip(100, st.dpi) {
        return;
    }
    let d = st.dpi;
    SetBkMode(hdc, TRANSPARENT as i32);
    SelectObject(hdc, st.font_small as HGDIOBJ);

    let pills: Vec<(String, u32, u32)> = vec![
        (
            if st.en {
                format!("Sim {:.1}%", rep.stats.similarity_pct)
            } else {
                format!("相似度 {:.1}%", rep.stats.similarity_pct)
            },
            pal.pill_bg,
            pal.ink_primary,
        ),
        (
            format!("+{}", rep.stats.added_lines),
            dc_clr.add_bg,
            dc_clr.add_sign,
        ),
        (
            format!("-{}", rep.stats.removed_lines),
            dc_clr.rem_bg,
            dc_clr.rem_sign,
        ),
        (
            format!("~{}", rep.stats.changed_lines),
            dc_clr.chg_pill_bg,
            dc_clr.chg_pill_fg,
        ),
    ];

    let mut x = strip.left;
    let ph = dip(22, d);
    let py = strip.top + (strip.bottom - strip.top - ph) / 2;

    for (txt, bg, fg) in pills {
        let wt = to_wide(&txt);
        let mut sz: SIZE = zeroed();
        GetTextExtentPoint32W(hdc, wt.as_ptr(), (wt.len() - 1) as i32, &mut sz);
        let pw = sz.cx + dip(14, d);
        if x + pw > strip.right {
            break;
        }
        let prc = RECT {
            left: x,
            top: py,
            right: x + pw,
            bottom: py + ph,
        };
        if let Some(ref gp) = st.gdip {
            gp.round_rect(hdc, &prc, (ph / 2) as f32, Some(bg), None);
        } else {
            fill_solid(hdc, &prc, bg);
        }
        SetTextColor(hdc, fg);
        let mut tr = prc;
        DrawTextW(
            hdc,
            wt.as_ptr(),
            (wt.len() - 1) as i32,
            &mut tr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        x += pw + dip(6, d);
    }
}

unsafe fn draw_diff_button(dis: &DRAWITEMSTRUCT) {
    DIFF_STATE.with(|c| {
        let b = c.borrow();
        let Some(st) = b.as_ref() else {
            return;
        };
        let pal = palette(st.dark_mode);
        let d = st.dpi;
        let id = dis.CtlID as usize;
        let rc = dis.rcItem;
        let pressed = (dis.itemState & ODS_SELECTED) != 0;
        let disabled = (dis.itemState & ODS_DISABLED) != 0;

        let is_seg = matches!(id, ID_DIFF_MODE_SPLIT | ID_DIFF_MODE_UNIFIED);
        let is_primary = id == ID_DIFF_COPY_MD;
        let is_toggle_on = (id == ID_DIFF_ONLY_CHANGES && st.only_changes)
            || (id == ID_DIFF_IGNORE_WS && st.ignore_ws);
        let is_seg_active = (id == ID_DIFF_MODE_SPLIT && st.split_mode)
            || (id == ID_DIFF_MODE_UNIFIED && !st.split_mode);

        // Background behind button corners
        let parent_bg = if is_seg {
            pal.segment_track
        } else if matches!(id, ID_DIFF_PICK_LEFT | ID_DIFF_PICK_RIGHT) {
            pal.surface_elevated
        } else {
            pal.chrome_bg
        };
        fill_solid(dis.hDC, &rc, parent_bg);

        let (fill, border, fg) = if is_seg {
            if is_seg_active {
                (
                    Some(pal.segment_selected),
                    Some((pal.segment_border, 0.8)),
                    pal.ink_primary,
                )
            } else {
                (None, None, pal.ink_secondary)
            }
        } else if is_primary {
            let bg = if st.copy_flashed {
                pal.status_ok
            } else if pressed {
                pal.accent_btn_down
            } else {
                pal.accent_btn
            };
            (Some(bg), None, pal.accent_ink)
        } else if is_toggle_on {
            (
                Some(pal.accent_soft),
                Some((pal.accent, 0.8)),
                pal.accent_text,
            )
        } else {
            let bg = if pressed {
                pal.surface_active
            } else {
                pal.pill_bg
            };
            (
                Some(bg),
                None,
                if disabled {
                    pal.ink_disabled
                } else {
                    pal.ink_primary
                },
            )
        };

        let radius = if is_seg {
            dip(6, d) as f32
        } else {
            dip(7, d) as f32
        };

        if let Some(ref gp) = st.gdip {
            if is_seg && is_seg_active {
                let sh = RECT {
                    left: rc.left,
                    top: rc.top + 1,
                    right: rc.right,
                    bottom: rc.bottom + 1,
                };
                gp.round_rect_alpha(
                    dis.hDC,
                    &sh,
                    radius,
                    Some((rgb(0, 0, 0), if st.dark_mode { 45 } else { 18 })),
                    None,
                );
            }
            if fill.is_some() || border.is_some() {
                gp.round_rect(dis.hDC, &rc, radius, fill, border);
            }
        } else if let Some(clr) = fill {
            fill_solid(dis.hDC, &rc, clr);
        }

        let mut buf = [0u16; 128];
        let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(
            dis.hwndItem,
            buf.as_mut_ptr(),
            buf.len() as i32,
        ) as usize;
        if len > 0 {
            SetBkMode(dis.hDC, TRANSPARENT as i32);
            SelectObject(
                dis.hDC,
                (if is_primary || is_seg_active || is_toggle_on {
                    st.font_bold
                } else {
                    st.font_small
                }) as HGDIOBJ,
            );
            SetTextColor(dis.hDC, fg);
            let mut tr = rc;
            DrawTextW(
                dis.hDC,
                buf.as_ptr(),
                len as i32,
                &mut tr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    });
}

// ---------------------------------------------------------------------------
// Diff Canvas WndProc (Virtualized Double-Buffered Rendering + Smooth Scroll)
// ---------------------------------------------------------------------------

unsafe extern "system" fn diff_canvas_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            SetFocus(hwnd);
            0
        }
        WM_KEYDOWN => {
            let parent = DIFF_STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd));
            if let Some(p) = parent {
                handle_diff_keydown(p, wparam);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as i16) as i32;
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            if ctrl {
                adjust_diff_zoom(if delta > 0 { 1 } else { -1 });
            } else {
                let step = -(delta * 72) / 120;
                scroll_canvas_by(step);
            }
            0
        }
        WM_VSCROLL => {
            let code = (wparam & 0xFFFF) as i32;
            let mut si: SCROLLINFO = zeroed();
            si.cbSize = size_of::<SCROLLINFO>() as u32;
            si.fMask = SIF_ALL | SIF_TRACKPOS;
            GetScrollInfo(hwnd, SB_VERT, &mut si);

            let new_pos = match code {
                SB_LINEUP => si.nPos - 44,
                SB_LINEDOWN => si.nPos + 44,
                SB_PAGEUP => si.nPos - si.nPage as i32,
                SB_PAGEDOWN => si.nPos + si.nPage as i32,
                SB_THUMBTRACK => si.nTrackPos,
                _ => si.nPos,
            };
            scroll_canvas_to(new_pos);
            0
        }
        WM_PAINT => {
            paint_diff_canvas(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn adjust_diff_zoom(delta: i32) {
    let changed = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        let next = (st.zoom_pt + delta).clamp(8, 18);
        if next == st.zoom_pt {
            return None;
        }
        st.zoom_pt = next;
        if !st.font_body.is_null() {
            DeleteObject(st.font_body as HGDIOBJ);
        }
        st.font_body = make_font("Microsoft YaHei UI", next, FW_NORMAL as i32, st.dpi);
        Some(st.hwnd_canvas)
    });
    if let Some(hc) = changed {
        rebuild_canvas_layout();
        InvalidateRect(hc, null(), 0);
    }
}

unsafe fn scroll_canvas_by(delta: i32) {
    let target = DIFF_STATE.with(|c| c.borrow().as_ref().map(|s| s.scroll_y + delta));
    if let Some(y) = target {
        scroll_canvas_to(y);
    }
}

unsafe fn scroll_canvas_to(y: i32) {
    let hc = DIFF_STATE.with(|c| {
        let mut b = c.borrow_mut();
        let st = b.as_mut()?;
        st.scroll_y = y;
        sync_scrollbar(st);
        Some(st.hwnd_canvas)
    });
    if let Some(h) = hc {
        InvalidateRect(h, null(), 0);
    }
}

unsafe fn paint_diff_canvas(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem_dc, bmp as HGDIOBJ);

    DIFF_STATE.with(|c| {
        let b = c.borrow();
        let Some(st) = b.as_ref() else {
            return;
        };
        let pal = palette(st.dark_mode);
        let dc_clr = diff_colors(st.dark_mode);
        let d = st.dpi;

        fill_solid(mem_dc, &rc, pal.surface);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        if st.loading {
            paint_centered_state(
                mem_dc,
                &rc,
                st,
                pal,
                if st.en {
                    "Extracting text across formats..."
                } else {
                    "正在提取跨格式文档正文并计算差异..."
                },
                if st.en {
                    "DOCX / WPS / PDF / OFD / Excel / Markdown are parsed offline locally."
                } else {
                    "支持 DOCX / WPS / PDF / OFD / 表格 / 纯文本，全部在本地离线完成。"
                },
                pal.accent,
            );
            return;
        }

        if let Some(ref err) = st.error_msg {
            paint_centered_state(
                mem_dc,
                &rc,
                st,
                pal,
                if st.en {
                    "Unable to compare these documents"
                } else {
                    "无法对比当前选中的文档"
                },
                err,
                pal.danger,
            );
            return;
        }

        let Some(ref rep) = st.report else {
            paint_centered_state(
                mem_dc,
                &rc,
                st,
                pal,
                if st.en {
                    "Drop two documents here to compare"
                } else {
                    "拖入任意两份文档，或点击上方「选择...」开始跨格式对比"
                },
                if st.en {
                    "Compare .docx vs .pdf, .wps vs .docx, .ofd vs .pdf — 100% offline."
                } else {
                    "例如：将「方案_初稿.docx」与「方案_终稿.pdf」直接拖入窗口，红删绿增字词级高亮。"
                },
                pal.ink_muted,
            );
            return;
        };

        if rep.is_identical() && st.only_changes {
            paint_centered_state(
                mem_dc,
                &rc,
                st,
                pal,
                if st.en {
                    "No textual differences found (100% match)"
                } else {
                    "两份文档正文完全一致（相似度 100%）"
                },
                if st.en {
                    "Click 'Only Changes' to inspect full text, or toggle 'Ignore Whitespace' for strict checking."
                } else {
                    "可关闭上方「仅看差异」浏览全文，或关闭「忽略空白排版」进行严格空格核对。"
                },
                pal.status_ok,
            );
            return;
        }

        let line_h = dip((st.zoom_pt * 2 + 2).max(18), d);
        let pad_v = dip(4, d);
        let sy = st.scroll_y;
        let half = w / 2;

        // Draw Split Mode vertical center divider
        if st.split_mode {
            let div_rc = RECT {
                left: half,
                top: 0,
                right: half + 1,
                bottom: h,
            };
            fill_solid(mem_dc, &div_rc, pal.hairline);
        }

        for blk in &st.blocks {
            let top = blk.y_top - sy;
            let bot = top + blk.height;
            if bot < 0 {
                continue;
            }
            if top > h {
                break;
            }

            match &blk.kind {
                LayoutBlockKind::Folded { hidden_lines } => {
                    let frc = RECT {
                        left: 0,
                        top,
                        right: w,
                        bottom: bot,
                    };
                    fill_solid(mem_dc, &frc, dc_clr.fold_bg);
                    let sep1 = RECT {
                        left: 0,
                        top,
                        right: w,
                        bottom: top + 1,
                    };
                    let sep2 = RECT {
                        left: 0,
                        top: bot - 1,
                        right: w,
                        bottom: bot,
                    };
                    fill_solid(mem_dc, &sep1, pal.hairline);
                    fill_solid(mem_dc, &sep2, pal.hairline);

                    SelectObject(mem_dc, st.font_small as HGDIOBJ);
                    SetTextColor(mem_dc, pal.ink_muted);
                    let txt = if st.en {
                        format!("⋯  {hidden_lines} unchanged lines folded  ⋯")
                    } else {
                        format!("⋯  已折叠 {hidden_lines} 行相同内容  ⋯")
                    };
                    let wt = to_wide(&txt);
                    let mut tr = frc;
                    DrawTextW(
                        mem_dc,
                        wt.as_ptr(),
                        (wt.len() - 1) as i32,
                        &mut tr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
                LayoutBlockKind::SplitRow {
                    kind,
                    hunk_id,
                    left_no,
                    right_no,
                    left_lines,
                    right_lines,
                } => {
                    let is_active_hunk = *hunk_id == Some(st.active_hunk);
                    let (l_bg, r_bg) = match kind {
                        DiffRowKind::Equal => (pal.surface, pal.surface),
                        DiffRowKind::Removed => (dc_clr.rem_bg, dc_clr.empty_cell),
                        DiffRowKind::Added => (dc_clr.empty_cell, dc_clr.add_bg),
                        DiffRowKind::Changed => (dc_clr.rem_bg, dc_clr.add_bg),
                    };

                    let lrc = RECT {
                        left: 0,
                        top,
                        right: half,
                        bottom: bot,
                    };
                    let rrc = RECT {
                        left: half + 1,
                        top,
                        right: w,
                        bottom: bot,
                    };
                    fill_solid(mem_dc, &lrc, l_bg);
                    fill_solid(mem_dc, &rrc, r_bg);

                    // Left active-hunk Apple Blue focus rail
                    if is_active_hunk {
                        let rail = RECT {
                            left: 0,
                            top,
                            right: dip(3, d),
                            bottom: bot,
                        };
                        fill_solid(mem_dc, &rail, pal.accent);
                    }

                    let gutter_w = dip(46, d);
                    let sign_w = dip(16, d);

                    // Paint Left side
                    if *kind != DiffRowKind::Added {
                        let sign = match kind {
                            DiffRowKind::Removed | DiffRowKind::Changed => "−",
                            _ => "",
                        };
                        paint_diff_cell(
                            mem_dc,
                            st,
                            pal,
                            lrc.left,
                            top,
                            gutter_w,
                            sign_w,
                            line_h,
                            pad_v,
                            *left_no,
                            sign,
                            dc_clr.rem_sign,
                            dc_clr.rem_hl_bg,
                            dc_clr.rem_hl_fg,
                            left_lines,
                        );
                    }

                    // Paint Right side
                    if *kind != DiffRowKind::Removed {
                        let sign = match kind {
                            DiffRowKind::Added | DiffRowKind::Changed => "+",
                            _ => "",
                        };
                        paint_diff_cell(
                            mem_dc,
                            st,
                            pal,
                            rrc.left,
                            top,
                            gutter_w,
                            sign_w,
                            line_h,
                            pad_v,
                            *right_no,
                            sign,
                            dc_clr.add_sign,
                            dc_clr.add_hl_bg,
                            dc_clr.add_hl_fg,
                            right_lines,
                        );
                    }

                    // Re-draw crisp center hairline over row
                    let div_rc = RECT {
                        left: half,
                        top,
                        right: half + 1,
                        bottom: bot,
                    };
                    fill_solid(mem_dc, &div_rc, pal.hairline);
                }
                LayoutBlockKind::UnifiedRow {
                    kind,
                    hunk_id,
                    left_no,
                    right_no,
                    is_added_side,
                    lines,
                } => {
                    let is_active_hunk = *hunk_id == Some(st.active_hunk);
                    let row_bg = match kind {
                        DiffRowKind::Equal => pal.surface,
                        DiffRowKind::Removed => dc_clr.rem_bg,
                        DiffRowKind::Added => dc_clr.add_bg,
                        DiffRowKind::Changed => {
                            if *is_added_side {
                                dc_clr.add_bg
                            } else {
                                dc_clr.rem_bg
                            }
                        }
                    };
                    let rrc = RECT {
                        left: 0,
                        top,
                        right: w,
                        bottom: bot,
                    };
                    fill_solid(mem_dc, &rrc, row_bg);

                    if is_active_hunk {
                        let rail = RECT {
                            left: 0,
                            top,
                            right: dip(3, d),
                            bottom: bot,
                        };
                        fill_solid(mem_dc, &rail, pal.accent);
                    }

                    let g1 = dip(42, d);
                    let g2 = dip(42, d);
                    let sign_w = dip(18, d);

                    // Left & Right line numbers
                    SelectObject(mem_dc, st.font_mono as HGDIOBJ);
                    SetTextColor(mem_dc, pal.ink_muted);
                    if let Some(ln) = left_no {
                        let s = to_wide(&ln.to_string());
                        let mut nr = RECT {
                            left: dip(4, d),
                            top: top + pad_v,
                            right: g1 - dip(4, d),
                            bottom: top + pad_v + line_h,
                        };
                        DrawTextW(
                            mem_dc,
                            s.as_ptr(),
                            (s.len() - 1) as i32,
                            &mut nr,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                    }
                    if let Some(rn) = right_no {
                        let s = to_wide(&rn.to_string());
                        let mut nr = RECT {
                            left: g1,
                            top: top + pad_v,
                            right: g1 + g2 - dip(6, d),
                            bottom: top + pad_v + line_h,
                        };
                        DrawTextW(
                            mem_dc,
                            s.as_ptr(),
                            (s.len() - 1) as i32,
                            &mut nr,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                    }

                    let (sign, sign_clr, hl_bg, hl_fg) = match kind {
                        DiffRowKind::Equal => ("", pal.ink_muted, 0, pal.ink_primary),
                        DiffRowKind::Removed => {
                            ("−", dc_clr.rem_sign, dc_clr.rem_hl_bg, dc_clr.rem_hl_fg)
                        }
                        DiffRowKind::Added => {
                            ("+", dc_clr.add_sign, dc_clr.add_hl_bg, dc_clr.add_hl_fg)
                        }
                        DiffRowKind::Changed if *is_added_side => {
                            ("+", dc_clr.add_sign, dc_clr.add_hl_bg, dc_clr.add_hl_fg)
                        }
                        DiffRowKind::Changed => {
                            ("−", dc_clr.rem_sign, dc_clr.rem_hl_bg, dc_clr.rem_hl_fg)
                        }
                    };

                    if !sign.is_empty() {
                        SelectObject(mem_dc, st.font_bold as HGDIOBJ);
                        SetTextColor(mem_dc, sign_clr);
                        let ws = to_wide(sign);
                        let mut sr = RECT {
                            left: g1 + g2,
                            top: top + pad_v,
                            right: g1 + g2 + sign_w,
                            bottom: top + pad_v + line_h,
                        };
                        DrawTextW(
                            mem_dc,
                            ws.as_ptr(),
                            (ws.len() - 1) as i32,
                            &mut sr,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                    }

                    paint_wrapped_lines(
                        mem_dc,
                        st,
                        pal,
                        g1 + g2 + sign_w + dip(4, d),
                        top + pad_v,
                        line_h,
                        hl_bg,
                        hl_fg,
                        lines,
                    );
                }
            }
        }
    });

    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(bmp as HGDIOBJ);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_diff_cell(
    hdc: HDC,
    st: &DiffWindowState,
    pal: &Palette,
    cell_x: i32,
    top: i32,
    gutter_w: i32,
    sign_w: i32,
    line_h: i32,
    pad_v: i32,
    line_no: Option<usize>,
    sign: &str,
    sign_clr: u32,
    hl_bg: u32,
    hl_fg: u32,
    lines: &[WrappedVisualLine],
) {
    let d = st.dpi;
    if let Some(no) = line_no {
        SelectObject(hdc, st.font_mono as HGDIOBJ);
        SetTextColor(hdc, pal.ink_muted);
        let ws = to_wide(&no.to_string());
        let mut nr = RECT {
            left: cell_x + dip(4, d),
            top: top + pad_v,
            right: cell_x + gutter_w - dip(6, d),
            bottom: top + pad_v + line_h,
        };
        DrawTextW(
            hdc,
            ws.as_ptr(),
            (ws.len() - 1) as i32,
            &mut nr,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    if !sign.is_empty() {
        SelectObject(hdc, st.font_bold as HGDIOBJ);
        SetTextColor(hdc, sign_clr);
        let ws = to_wide(sign);
        let mut sr = RECT {
            left: cell_x + gutter_w,
            top: top + pad_v,
            right: cell_x + gutter_w + sign_w,
            bottom: top + pad_v + line_h,
        };
        DrawTextW(
            hdc,
            ws.as_ptr(),
            (ws.len() - 1) as i32,
            &mut sr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    paint_wrapped_lines(
        hdc,
        st,
        pal,
        cell_x + gutter_w + sign_w + dip(2, d),
        top + pad_v,
        line_h,
        hl_bg,
        hl_fg,
        lines,
    );
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_wrapped_lines(
    hdc: HDC,
    st: &DiffWindowState,
    pal: &Palette,
    start_x: i32,
    start_y: i32,
    line_h: i32,
    hl_bg: u32,
    hl_fg: u32,
    lines: &[WrappedVisualLine],
) {
    let d = st.dpi;
    SelectObject(hdc, st.font_body as HGDIOBJ);

    for (li, vline) in lines.iter().enumerate() {
        let y = start_y + (li as i32) * line_h;
        let mut x = start_x;
        for seg in &vline.segments {
            if seg.text.is_empty() {
                continue;
            }
            let ws = to_wide(&seg.text);
            let mut sz: SIZE = zeroed();
            GetTextExtentPoint32W(hdc, ws.as_ptr(), (ws.len() - 1) as i32, &mut sz);
            let seg_w = sz.cx;
            if seg.highlighted && hl_bg != 0 {
                let prc = RECT {
                    left: x - 1,
                    top: y + 1,
                    right: x + seg_w + 1,
                    bottom: y + line_h - 1,
                };
                if let Some(ref gp) = st.gdip {
                    gp.round_rect(hdc, &prc, dip(3, d) as f32, Some(hl_bg), None);
                } else {
                    fill_solid(hdc, &prc, hl_bg);
                }
                SetTextColor(hdc, hl_fg);
            } else {
                SetTextColor(hdc, pal.ink_primary);
            }
            let mut tr = RECT {
                left: x,
                top: y,
                right: x + seg_w + 4,
                bottom: y + line_h,
            };
            DrawTextW(
                hdc,
                ws.as_ptr(),
                (ws.len() - 1) as i32,
                &mut tr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            x += seg_w;
        }
    }
}

unsafe fn paint_centered_state(
    hdc: HDC,
    rc: &RECT,
    st: &DiffWindowState,
    pal: &Palette,
    title: &str,
    subtitle: &str,
    accent_clr: u32,
) {
    let d = st.dpi;
    let mid_y = (rc.top + rc.bottom) / 2 - dip(28, d);
    let mid_x = (rc.left + rc.right) / 2;

    // Small Apple status dot above title
    let dot_r = dip(5, d);
    let dot_rc = RECT {
        left: mid_x - dot_r,
        top: mid_y - dip(18, d),
        right: mid_x + dot_r,
        bottom: mid_y - dip(18, d) + dot_r * 2,
    };
    if let Some(ref gp) = st.gdip {
        gp.round_rect(hdc, &dot_rc, dot_r as f32, Some(accent_clr), None);
    }

    SelectObject(hdc, st.font_title as HGDIOBJ);
    SetTextColor(hdc, pal.ink_primary);
    let wt = to_wide(title);
    let mut r1 = RECT {
        left: rc.left + dip(32, d),
        top: mid_y,
        right: rc.right - dip(32, d),
        bottom: mid_y + dip(28, d),
    };
    DrawTextW(
        hdc,
        wt.as_ptr(),
        (wt.len() - 1) as i32,
        &mut r1,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );

    SelectObject(hdc, st.font_small as HGDIOBJ);
    SetTextColor(hdc, pal.ink_muted);
    let ws = to_wide(subtitle);
    let mut r2 = RECT {
        left: rc.left + dip(48, d),
        top: mid_y + dip(30, d),
        right: rc.right - dip(48, d),
        bottom: mid_y + dip(56, d),
    };
    DrawTextW(
        hdc,
        ws.as_ptr(),
        (ws.len() - 1) as i32,
        &mut r2,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}

unsafe fn fill_solid(hdc: HDC, rc: &RECT, clr: COLORREF) {
    let br: HBRUSH = CreateSolidBrush(clr);
    FillRect(hdc, rc, br);
    DeleteObject(br as HGDIOBJ);
}

#[allow(dead_code)]
unsafe fn draw_hairline(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32, clr: u32) {
    let pen = CreatePen(PS_SOLID, 1, clr);
    let old = SelectObject(hdc, pen as HGDIOBJ);
    MoveToEx(hdc, x1, y1, null_mut());
    LineTo(hdc, x2, y2);
    SelectObject(hdc, old);
    DeleteObject(pen as HGDIOBJ);
}
