//! Lightweight, low-memory native desktop GUI for DocSift (Win32 on Windows).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("docsift-gui native Win32 frontend is currently implemented for Windows; use `docsift serve` + HTTP API on other platforms.");
}

#[cfg(windows)]
fn main() {
    if let Err(msg) = win_gui::run_app() {
        eprintln!("docsift-gui error: {msg}");
    }
}

#[cfg(windows)]
mod win_gui {
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use docsift::api::ApiServer;
    use docsift::extractor::{extract_text_file, route_extractor, ExtractorKind};
    use docsift::index::{SavedView, ScanPhase, SearchFilter, SearchHit, SortOrder, Store};
    use docsift::power::query_power_state;
    use docsift::query::{compile_query, extract_inline_modifiers};
    use docsift::subproc::{
        current_worker_executable, run_subprocess_extract, DEFAULT_SUBPROC_TIMEOUT,
    };
    use docsift::watcher::{WatchConfig, WatchHandle};
    use regex::RegexBuilder;
    use windows_sys::Win32::Foundation::{
        CloseHandle, FreeLibrary, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HMODULE, HWND,
        LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject,
        DrawTextW, EndPaint, FillRect, GetStockObject, InvalidateRect, LineTo, MoveToEx, RoundRect,
        SelectObject, SetBkColor, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, HDC, HFONT,
        PAINTSTRUCT, PS_SOLID, TRANSPARENT, WHITE_BRUSH,
    };
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData, COPYDATASTRUCT,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    use windows_sys::Win32::UI::Controls::{
        InitCommonControlsEx, DRAWITEMSTRUCT, EM_SCROLLCARET, EM_SETSEL, ICC_LISTVIEW_CLASSES,
        INITCOMMONCONTROLSEX, LVCFMT_LEFT, LVCF_FMT, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT,
        LVITEMW, LVM_INSERTCOLUMNW, LVM_SETBKCOLOR, LVM_SETCOLUMNW, LVM_SETCOLUMNWIDTH,
        LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMCOUNT, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
        LVN_COLUMNCLICK, LVN_GETDISPINFOW, LVN_ITEMCHANGED, LVS_EX_DOUBLEBUFFER,
        LVS_EX_FULLROWSELECT, LVS_OWNERDATA, LVS_REPORT, LVS_SHOWSELALWAYS, NMHDR, NMITEMACTIVATE,
        NMLISTVIEW, NMLVDISPINFOW, NM_DBLCLK, NM_RCLICK, ODS_SELECTED, WC_LISTVIEWW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey,
        MOD_ALT, VK_CONTROL, VK_ESCAPE, VK_F3, VK_RETURN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, ShellExecuteW, Shell_NotifyIconW,
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, NIF_ICON, NIF_MESSAGE, NIF_TIP,
        NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, KillTimer, LoadCursorW, LoadIconW,
        MessageBoxW, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
        SetCursor, SetForegroundWindow, SetProcessDPIAware, SetTimer, SetWindowTextW, ShowWindow,
        TrackPopupMenu, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_OWNERDRAW,
        BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST, CB_ADDSTRING, CB_GETCURSEL,
        CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL,
        ES_MULTILINE, ES_READONLY, HICON, IDC_ARROW, IDC_SIZENS, IDI_APPLICATION, IDYES,
        LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, MB_ICONINFORMATION,
        MB_ICONWARNING, MB_OK, MB_YESNO, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE, SW_RESTORE,
        SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE, WM_COMMAND, WM_COPYDATA,
        WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM,
        WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_NOTIFY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SIZE,
        WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_HSCROLL,
        WS_OVERLAPPEDWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    const EM_SETBKGNDCOLOR: u32 = 0x0443;
    const EM_SETCHARFORMAT: u32 = 0x0444;
    const SCF_SELECTION: usize = 0x0001;
    const SCF_ALL: usize = 0x0004;
    const CFM_BOLD: u32 = 0x0000_0001;
    const CFM_BACKCOLOR: u32 = 0x0400_0000;
    const CFM_COLOR: u32 = 0x4000_0000;
    const CFE_BOLD: u32 = 0x0000_0001;
    const CF_UNICODETEXT_VAL: u32 = 13;
    const COPYDATA_PATH_MAGIC: usize = 0x4453_5054;
    const WM_WAKE_INSTANCE: u32 = WM_APP + 3;
    const WM_SCAN_PROGRESS: u32 = WM_APP + 4;
    const SS_BITMAP_VAL: u32 = 0x000E;
    const SS_REALSIZECONTROL_VAL: u32 = 0x0040;
    const SS_CENTERIMAGE_VAL: u32 = 0x0200;
    const STM_SETIMAGE_VAL: u32 = 0x0172;
    const IMAGE_BITMAP_VAL: usize = 0;
    const EM_SETCUEBANNER_VAL: u32 = 0x1501;
    const EM_SETMARGINS_VAL: u32 = 0x00D3;
    const EC_LR_MARGINS: usize = 0x0003;
    const LVM_SETIMAGELIST_VAL: u32 = 0x1003;
    const LVM_GETHEADER_VAL: u32 = 0x101F;
    const LVSIL_SMALL_VAL: usize = 1;
    const CLR_TEAL_TINT_LIGHT: u32 = 0x00F1_F6E6; // #E6F6F1 soft teal pill bg (light)
    const CLR_TEAL_TINT_DARK: u32 = 0x0033_3914; // #143933 soft teal pill bg (dark)
    const CLR_TEAL_TEXT_DARK: u32 = 0x00D4_EA5E; // #5EEAD4 bright mint-teal ink (dark)

    // Fluent Light / Dark color palette (Win32 COLORREF = 0x00BB_GGRR)
    const CLR_LIGHT_BG: u32 = 0x00F8_F5F3; // #F3F5F8 Nordic slate canvas
    const CLR_LIGHT_CARD: u32 = 0x00FF_FFFF; // #FFFFFF crisp card surface
    const CLR_LIGHT_STATUS: u32 = 0x00F3_ECE6; // #E6ECF3 tinted footer bar
    const CLR_LIGHT_BORDER: u32 = 0x00E4_DBD2; // #D2DBE4 refined hairline
    const CLR_LIGHT_TEXT: u32 = 0x0027_1811; // #111827 deep ink
    const CLR_LIGHT_MUTED: u32 = 0x0078_665B; // #5B6678 muted slate
    const CLR_LIGHT_PILL: u32 = 0x00F5_F0EB; // #EBF0F5 subtle chip fill
    const CLR_LIGHT_PILL_DOWN: u32 = 0x00EB_E1D8;

    const CLR_DARK_BG: u32 = 0x001C_1512; // #12151C obsidian canvas
    const CLR_DARK_CARD: u32 = 0x0029_1F1B; // #1B1F29 elevated card
    const CLR_DARK_STATUS: u32 = 0x0017_110E; // #0E1117 deep footer
    const CLR_DARK_BORDER: u32 = 0x0046_352D; // #2D3546 subtle hairline
    const CLR_DARK_TEXT: u32 = 0x00F7_F2EE; // #EEF2F7 crisp snow ink
    const CLR_DARK_MUTED: u32 = 0x00B8_A394; // #94A3B8 muted slate
    const CLR_DARK_PILL: u32 = 0x0033_2721; // #212733 soft pill
    const CLR_DARK_PILL_DOWN: u32 = 0x0043_332B;

    const CLR_BRAND_TEAL: u32 = 0x006E_760F; // #0F766E brand sapphire-teal
    const CLR_BRAND_TEAL_DOWN: u32 = 0x0056_5D0D; // #0D5D56 pressed
    const CLR_BRAND_DANGER: u32 = 0x003B_3BD9; // #D93B3B active stop-sync accent

    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum UiLang {
        Zh,
        En,
    }

    impl UiLang {
        fn detect_os() -> Self {
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            if (lang_id & 0x00FF) == 0x0004 {
                Self::Zh
            } else {
                Self::En
            }
        }

        fn parse_or_os(raw: Option<&str>) -> Self {
            match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                Some("zh") | Some("zh-cn") => Self::Zh,
                Some("en") | Some("en-us") => Self::En,
                _ => Self::detect_os(),
            }
        }

        fn as_code(self) -> &'static str {
            match self {
                Self::Zh => "zh",
                Self::En => "en",
            }
        }

        fn is_en(self) -> bool {
            matches!(self, Self::En)
        }
    }

    #[repr(C)]
    struct GdiplusStartupInput {
        gdiplus_version: u32,
        debug_event_callback: *const core::ffi::c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[repr(C)]
    struct CharFormat2W {
        cb_size: u32,
        dw_mask: u32,
        dw_effects: u32,
        y_height: i32,
        y_offset: i32,
        cr_text_color: u32,
        b_char_set: u8,
        b_pitch_and_family: u8,
        sz_face_name: [u16; 32],
        w_weight: u16,
        s_spacing: i16,
        cr_back_color: u32,
        lcid: u32,
        dw_reserved: u32,
        s_style: i16,
        w_kerning: u16,
        b_underline_type: u8,
        b_animation: u8,
        b_rev_author: u8,
        b_underline_color: u8,
    }

    // Row 1 & main control IDs
    const ID_SEARCH_EDIT: usize = 101;
    const ID_BTN_HISTORY: usize = 102;
    const ID_BTN_RESCAN: usize = 103;
    const ID_BTN_PAUSE: usize = 104;
    const ID_BTN_SETTINGS: usize = 105;
    const ID_BTN_OPEN_DIR: usize = 106;
    const ID_LISTVIEW: usize = 107;
    const ID_PREVIEW: usize = 108;
    const ID_STATUS: usize = 109;

    // Row 2 filter bar IDs
    const ID_FILTER_COMBO: usize = 110;
    const ID_DATE_COMBO: usize = 111;
    const ID_EXT_EDIT: usize = 112;
    const ID_CHK_NAME_ONLY: usize = 113;
    const ID_SORT_COMBO: usize = 114;
    const ID_BTN_EXPORT_CSV: usize = 115;

    // Preview navigation bar IDs
    const ID_BTN_PREV_MATCH: usize = 116;
    const ID_BTN_NEXT_MATCH: usize = 117;
    const ID_MATCH_COUNTER: usize = 118;
    const ID_CHK_REGEX: usize = 119;
    const ID_BTN_VIEWS: usize = 120;
    const ID_BTN_THEME: usize = 121;
    const ID_BTN_ISSUES: usize = 122;
    const ID_CHK_SEMANTIC: usize = 123;
    const ID_BTN_SYNTAX: usize = 124;
    const ID_BTN_COPY_ALL: usize = 125;
    const ID_BTN_LANG: usize = 126;
    const ID_THUMB_PANE: usize = 127;
    const ID_BTN_MORE: usize = 128;
    const ID_TAB_ALL: usize = 130;
    const ID_TAB_ARCHIVE: usize = 134;
    const MF_CHECKED_VAL: u32 = 0x0008;

    // Tray & context menu IDs
    const ID_TRAY_SHOW: usize = 201;
    const ID_TRAY_PAUSE: usize = 202;
    const ID_TRAY_RESCAN: usize = 203;
    const ID_TRAY_SETTINGS: usize = 204;
    const ID_TRAY_EXIT: usize = 205;
    const ID_CTX_OPEN_FILE: usize = 221;
    const ID_CTX_OPEN_DIR: usize = 222;
    const ID_CTX_COPY_PATH: usize = 223;
    const ID_CTX_COPY_SNIPPET: usize = 224;
    const ID_CTX_OPEN_VSCODE: usize = 225;
    const ID_CTX_BATCH_ARCHIVE: usize = 226;
    const ID_HISTORY_BASE: usize = 250;
    const ID_SYNTAX_BASE: usize = 275;
    const ID_VIEW_ADD: usize = 285;
    const ID_VIEW_DEL_LAST: usize = 286;
    const ID_VIEW_BASE: usize = 290;

    // Settings dialog control IDs
    const ID_SET_ROOTS_LIST: usize = 301;
    const ID_SET_BTN_ADD_ROOT: usize = 302;
    const ID_SET_BTN_DEL_ROOT: usize = 303;
    const ID_SET_CHK_TEXT: usize = 304;
    const ID_SET_CHK_OFFICE: usize = 305;
    const ID_SET_CHK_PDF: usize = 306;
    const ID_SET_CHK_ARCHIVE: usize = 307;
    const ID_SET_CHK_OCR: usize = 308;
    const ID_SET_EXCL_DIRS: usize = 309;
    const ID_SET_EXCL_EXTS: usize = 310;
    const ID_SET_BTN_SAVE: usize = 311;
    const ID_SET_BTN_EXPORT: usize = 312;
    const ID_SET_BTN_RESET: usize = 313;
    const ID_SET_CHK_BATT_DEFER: usize = 314;
    const ID_SET_SEM_ENDPOINT: usize = 315;
    const ID_SET_SEM_MODEL: usize = 316;
    const ID_SET_BTN_TEST_SEM: usize = 317;
    const ID_SET_BTN_OPTIMIZE: usize = 318;

    const HOTKEY_ALT_Q: i32 = 1;
    const TIMER_DEBOUNCE: usize = 1;
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const WM_SCAN_DONE: u32 = WM_APP + 2;

    const PREVIEW_MAX_BYTES: usize = 2 * 1024 * 1024;
    const MAX_GUI_HITS: usize = 10_000;
    const BST_CHECKED_VAL: usize = 1;

    struct SettingsCtrls {
        hwnd: HWND,
        roots_list: HWND,
        chk_text: HWND,
        chk_office: HWND,
        chk_pdf: HWND,
        chk_archive: HWND,
        chk_ocr: HWND,
        chk_batt_defer: HWND,
        edit_excl_dirs: HWND,
        edit_excl_exts: HWND,
        edit_sem_endpoint: HWND,
        edit_sem_model: HWND,
        root_paths: Vec<String>,
    }

    struct AppState {
        store: Arc<Mutex<Store>>,
        watcher: Option<WatchHandle>,
        _api: Option<ApiServer>,
        api_addr: String,
        hits: Vec<SearchHit>,
        highlight_terms: Vec<String>,
        active_regex: Option<String>,
        match_ranges: Vec<(isize, isize)>,
        current_match_idx: usize,
        history_items: Vec<String>,
        saved_views: Vec<SavedView>,
        total_hits: usize,
        last_query_ms: f64,
        paused: bool,
        scanning: bool,
        opt_name_only: bool,
        opt_regex: bool,
        opt_semantic: bool,
        active_tab: usize,
        rich_edit_loaded: bool,
        dark_mode: bool,
        lang: UiLang,
        thumb_visible: bool,
        thumb_hbitmap: HBITMAP,
        gdip_mod: HMODULE,
        gdip_token: usize,
        pdfium_mod: HMODULE,
        pdfium_inited: bool,
        splitter_pct: i32,
        splitter_y: i32,
        footer_y: i32,
        dragging_splitter: bool,
        light_bg_brush: HBRUSH,
        light_card_brush: HBRUSH,
        light_status_brush: HBRUSH,
        dark_bg_brush: HBRUSH,
        dark_edit_brush: HBRUSH,
        dark_status_brush: HBRUSH,
        splitter_brush: HBRUSH,
        card_search_rc: RECT,
        card_ext_rc: RECT,
        card_list_rc: RECT,
        card_preview_rc: RECT,
        card_thumb_rc: RECT,
        hwnd_main: HWND,
        hwnd_search: HWND,
        hwnd_btn_history: HWND,
        hwnd_btn_syntax: HWND,
        hwnd_btn_views: HWND,
        hwnd_btn_rescan: HWND,
        hwnd_btn_pause: HWND,
        hwnd_btn_settings: HWND,
        hwnd_btn_open_dir: HWND,
        hwnd_btn_theme: HWND,
        hwnd_btn_lang: HWND,
        hwnd_btn_more: HWND,
        hwnd_tabs: [HWND; 5],
        hwnd_filter: HWND,
        hwnd_date: HWND,
        hwnd_ext_label: HWND,
        hwnd_ext_edit: HWND,
        hwnd_chk_name_only: HWND,
        hwnd_chk_regex: HWND,
        hwnd_chk_semantic: HWND,
        hwnd_sort: HWND,
        hwnd_btn_csv: HWND,
        hwnd_btn_issues: HWND,
        hwnd_list: HWND,
        hwnd_btn_prev: HWND,
        hwnd_btn_next: HWND,
        hwnd_btn_copy_all: HWND,
        hwnd_match_counter: HWND,
        hwnd_preview: HWND,
        hwnd_thumb: HWND,
        hwnd_status: HWND,
        font: HFONT,
        font_search: HFONT,
        font_bold: HFONT,
        font_small: HFONT,
        last_scan_msg: Arc<Mutex<String>>,
        scan_progress_msg: Arc<Mutex<String>>,
        cancel_scan: Arc<AtomicBool>,
        settings_dlg: Option<SettingsCtrls>,
    }

    thread_local! {
        static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn default_db_path() -> PathBuf {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("DocSift").join("index.db");
        }
        PathBuf::from("docsift-index.db")
    }

    fn worker_exe_for_gui() -> Option<PathBuf> {
        let gui_exe = current_worker_executable()?;
        let sibling = gui_exe.with_file_name("docsift.exe");
        if sibling.exists() {
            Some(sibling)
        } else {
            Some(gui_exe)
        }
    }

    fn format_size(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = 1024.0 * 1024.0;
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let b = bytes as f64;
        if b >= GB {
            format!("{:.2} GB", b / GB)
        } else if b >= MB {
            format!("{:.1} MB", b / MB)
        } else if b >= KB {
            format!("{:.1} KB", b / KB)
        } else {
            format!("{bytes} B")
        }
    }

    fn format_unix_mtime(mtime: f64) -> String {
        if mtime <= 0.0 {
            return String::new();
        }
        let secs = mtime as i64;
        // Convert UNIX seconds to UTC+8 readable YYYY-MM-DD HH:MM without external deps.
        let local_secs = secs + 8 * 3600;
        let days = local_secs.div_euclid(86_400);
        let tod = local_secs.rem_euclid(86_400);
        let hh = tod / 3600;
        let mm = (tod % 3600) / 60;
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
    }

    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (y + i64::from(m <= 2), m as u32, d as u32)
    }

    pub fn run_app() -> Result<(), String> {
        let cli_args: Vec<String> = std::env::args().skip(1).collect();
        let custom_db = cli_args
            .windows(2)
            .find(|w| w[0] == "--db")
            .map(|w| PathBuf::from(&w[1]));
        let initial_path = cli_args
            .windows(2)
            .find(|w| w[0] == "--path")
            .map(|w| w[1].clone());

        // Single-instance guard (active for standard desktop launches; bypassed for isolated --db tests).
        let mut instance_mutex: HANDLE = null_mut();
        if custom_db.is_none() {
            unsafe {
                let mtx_name = to_wide("Local\\DocSiftGuiSingleInstance");
                instance_mutex = CreateMutexW(null(), 0, mtx_name.as_ptr());
                if !instance_mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                    let cls = to_wide("DocSiftMainWindow");
                    let existing = FindWindowW(cls.as_ptr(), null());
                    if !existing.is_null() {
                        if let Some(ref dir_path) = initial_path {
                            let bytes = dir_path.as_bytes();
                            let cds = COPYDATASTRUCT {
                                dwData: COPYDATA_PATH_MAGIC,
                                cbData: bytes.len() as u32,
                                lpData: bytes.as_ptr() as *mut _,
                            };
                            SendMessageW(existing, WM_COPYDATA, 0, &cds as *const _ as isize);
                        } else {
                            PostMessageW(existing, WM_WAKE_INSTANCE, 0, 0);
                        }
                    }
                    CloseHandle(instance_mutex);
                    return Ok(());
                }
            }
        }

        let db_path = custom_db.unwrap_or_else(default_db_path);

        let mut store = Store::open(&db_path).map_err(|e| e.to_string())?;
        if let Some(worker) = worker_exe_for_gui() {
            store.set_worker_exe(worker);
        }
        let init_win_w = store
            .get_setting("ui.win_w")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(820, 2400))
            .unwrap_or(1160);
        let init_win_h = store
            .get_setting("ui.win_h")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(520, 1600))
            .unwrap_or(760);
        let init_splitter_pct = store
            .get_setting("ui.splitter_pct")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(20, 80))
            .unwrap_or(54);
        let init_dark_mode = store
            .get_setting("ui.dark_mode")
            .ok()
            .flatten()
            .map(|s| s == "1" || s == "true")
            .unwrap_or(false);
        let init_lang = UiLang::parse_or_os(store.get_setting("ui.lang").ok().flatten().as_deref());
        let shared = Arc::new(Mutex::new(store));

        let api = ApiServer::start(Arc::clone(&shared), 0).ok();
        let api_addr = api
            .as_ref()
            .map(|s| s.addr().to_string())
            .unwrap_or_else(|| "offline".to_string());

        let watcher = WatchHandle::start(Arc::clone(&shared), WatchConfig::default()).ok();

        unsafe {
            SetProcessDPIAware();
            let _ = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let icc = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES,
            };
            InitCommonControlsEx(&icc);

            let rich_mod = LoadLibraryW(to_wide("Msftedit.dll").as_ptr());
            let rich_edit_loaded = !rich_mod.is_null();

            let hinstance = GetModuleHandleW(null());
            let app_icon = load_app_icon(hinstance);
            let class_name = to_wide("DocSiftMainWindow");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: app_icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(WHITE_BRUSH),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let set_class_name = to_wide("DocSiftSettingsWindow");
            let wc_set = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(settings_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: app_icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(WHITE_BRUSH),
                lpszMenuName: null(),
                lpszClassName: set_class_name.as_ptr(),
            };
            RegisterClassW(&wc_set);

            let title = to_wide("DocSift v0.1 — 轻巧本地全文检索 (Alt+Q)");
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                init_win_w,
                init_win_h,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                return Err("CreateWindowExW failed".to_string());
            }

            let font_name = to_wide("Microsoft YaHei UI");
            let font = CreateFontW(
                -15,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                5, // CLEARTYPE_QUALITY
                font_name.as_ptr(),
            );
            let font_search = CreateFontW(
                -18,
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                5,
                font_name.as_ptr(),
            );
            let font_bold = CreateFontW(
                -14,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                5,
                font_name.as_ptr(),
            );
            let font_small = CreateFontW(
                -13,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                5,
                font_name.as_ptr(),
            );

            let edit_cls = to_wide("EDIT");
            let btn_cls = to_wide("BUTTON");
            let combo_cls = to_wide("COMBOBOX");
            let static_cls = to_wide("STATIC");

            // Row 1: Hero Search bar + Refined Owner-Drawn Pill Actions (zero sunken Win95 borders)
            let hwnd_search = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                24,
                20,
                560,
                28,
                hwnd,
                ID_SEARCH_EDIT as _,
                hinstance,
                null(),
            );
            let hwnd_btn_history = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("历史▾").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                578,
                14,
                58,
                36,
                hwnd,
                ID_BTN_HISTORY as _,
                hinstance,
                null(),
            );
            let hwnd_btn_syntax = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("语法▾").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                638,
                14,
                58,
                36,
                hwnd,
                ID_BTN_SYNTAX as _,
                hinstance,
                null(),
            );
            let hwnd_btn_views = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("收藏▾").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                644,
                14,
                58,
                36,
                hwnd,
                ID_BTN_VIEWS as _,
                hinstance,
                null(),
            );
            let hwnd_btn_rescan = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("增量同步").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                710,
                14,
                84,
                36,
                hwnd,
                ID_BTN_RESCAN as _,
                hinstance,
                null(),
            );
            let hwnd_btn_pause = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("暂停监控").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                792,
                58,
                74,
                28,
                hwnd,
                ID_BTN_PAUSE as _,
                hinstance,
                null(),
            );
            let hwnd_btn_settings = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("目录与设置").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                874,
                14,
                92,
                36,
                hwnd,
                ID_BTN_SETTINGS as _,
                hinstance,
                null(),
            );
            let hwnd_btn_open_dir = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("定位文件").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                966,
                396,
                78,
                28,
                hwnd,
                ID_BTN_OPEN_DIR as _,
                hinstance,
                null(),
            );
            let hwnd_btn_theme = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(if init_dark_mode { "浅色" } else { "深色" }).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                1048,
                14,
                52,
                36,
                hwnd,
                ID_BTN_THEME as _,
                hinstance,
                null(),
            );
            let hwnd_btn_lang = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(if init_lang.is_en() { "中" } else { "EN" }).as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                1104,
                14,
                40,
                36,
                hwnd,
                ID_BTN_LANG as _,
                hinstance,
                null(),
            );
            let hwnd_btn_more = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("⋯").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                1100,
                14,
                40,
                36,
                hwnd,
                ID_BTN_MORE as _,
                hinstance,
                null(),
            );
            let tab_labels = ["全部", "办公文档", "纯文本", "图片", "压缩包"];
            let mut hwnd_tabs: [HWND; 5] = [null_mut(); 5];
            for (idx, lbl) in tab_labels.iter().enumerate() {
                hwnd_tabs[idx] = CreateWindowExW(
                    0,
                    btn_cls.as_ptr(),
                    to_wide(lbl).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                    16 + (idx as i32) * 76,
                    62,
                    72,
                    28,
                    hwnd,
                    (ID_TAB_ALL + idx) as _,
                    hinstance,
                    null(),
                );
            }

            // Row 2: Precision filter bar (Format / Date / Ext / NameOnly / Sort / Export CSV)
            let hwnd_filter = CreateWindowExW(
                0,
                combo_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                12,
                46,
                168,
                220,
                hwnd,
                ID_FILTER_COMBO as _,
                hinstance,
                null(),
            );
            for label in [
                "全部格式",
                "办公文档 (Office/WPS/OFD/PDF)",
                "纯文本 / 代码",
                "图片 OCR",
                "压缩包 (.zip/.7z/.tar)",
            ] {
                let w = to_wide(label);
                SendMessageW(hwnd_filter, CB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            SendMessageW(hwnd_filter, CB_SETCURSEL, 0, 0);

            let hwnd_date = CreateWindowExW(
                0,
                combo_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                186,
                46,
                112,
                220,
                hwnd,
                ID_DATE_COMBO as _,
                hinstance,
                null(),
            );
            for label in ["全部时间", "今天", "近 7 天", "近 30 天", "近 1 年"] {
                let w = to_wide(label);
                SendMessageW(hwnd_date, CB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            SendMessageW(hwnd_date, CB_SETCURSEL, 0, 0);

            let hwnd_ext_label = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("后缀:").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                308,
                50,
                42,
                22,
                hwnd,
                null_mut(),
                hinstance,
                null(),
            );
            let hwnd_ext_edit = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                352,
                62,
                76,
                22,
                hwnd,
                ID_EXT_EDIT as _,
                hinstance,
                null(),
            );
            let hwnd_chk_name_only = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("仅搜文件名").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                438,
                60,
                90,
                28,
                hwnd,
                ID_CHK_NAME_ONLY as _,
                hinstance,
                null(),
            );
            let hwnd_chk_regex = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("正则").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                538,
                60,
                56,
                28,
                hwnd,
                ID_CHK_REGEX as _,
                hinstance,
                null(),
            );
            let hwnd_chk_semantic = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("语义").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                596,
                60,
                56,
                28,
                hwnd,
                ID_CHK_SEMANTIC as _,
                hinstance,
                null(),
            );
            let hwnd_sort = CreateWindowExW(
                0,
                combo_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                550,
                46,
                130,
                220,
                hwnd,
                ID_SORT_COMBO as _,
                hinstance,
                null(),
            );
            for label in [
                "按相关性排序",
                "按修改时间排序",
                "按文件大小排序",
                "按文件名排序",
            ] {
                let w = to_wide(label);
                SendMessageW(hwnd_sort, CB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            SendMessageW(hwnd_sort, CB_SETCURSEL, 0, 0);

            let hwnd_btn_csv = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("导出 CSV").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                690,
                60,
                76,
                28,
                hwnd,
                ID_BTN_EXPORT_CSV as _,
                hinstance,
                null(),
            );
            let hwnd_btn_issues = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("异常明细").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                774,
                60,
                72,
                28,
                hwnd,
                ID_BTN_ISSUES as _,
                hinstance,
                null(),
            );

            // Virtual ListView (5 columns, airy 30px rows, zero clunky 1995 gridlines/3D borders)
            let hwnd_list = CreateWindowExW(
                0,
                WC_LISTVIEWW,
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS,
                16,
                100,
                1080,
                310,
                hwnd,
                ID_LISTVIEW as _,
                hinstance,
                null(),
            );
            SendMessageW(
                hwnd_list,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                0,
                (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize,
            );
            set_listview_row_height(hwnd_list, 30);
            insert_column(hwnd_list, 0, "文件名", 210);
            insert_column(hwnd_list, 1, "命中片段", 360);
            insert_column(hwnd_list, 2, "大小", 82);
            insert_column(hwnd_list, 3, "修改时间", 132);
            insert_column(hwnd_list, 4, "所在路径", 280);

            // Preview match navigation bar (owner-drawn modern pills)
            let hwnd_btn_prev = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("◀ 上一处 (Shift+F3)").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                16,
                396,
                148,
                28,
                hwnd,
                ID_BTN_PREV_MATCH as _,
                hinstance,
                null(),
            );
            let hwnd_btn_next = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("下一处 ▶ (F3)").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                170,
                396,
                118,
                28,
                hwnd,
                ID_BTN_NEXT_MATCH as _,
                hinstance,
                null(),
            );
            let hwnd_btn_copy_all = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("复制全文").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                294,
                396,
                78,
                28,
                hwnd,
                ID_BTN_COPY_ALL as _,
                hinstance,
                null(),
            );
            let hwnd_match_counter = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("选中结果查看高亮预览（支持 F3 / Shift+F3 逐处跳转）").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                298,
                400,
                520,
                22,
                hwnd,
                ID_MATCH_COUNTER as _,
                hinstance,
                null(),
            );

            // RichEdit Preview Pane
            let preview_cls = if rich_edit_loaded {
                to_wide("RICHEDIT50W")
            } else {
                edit_cls.clone()
            };
            let hwnd_preview = CreateWindowExW(
                0,
                preview_cls.as_ptr(),
                to_wide(
                    "输入关键词即可秒搜文档内容和文件名，支持中文拼音首字母（如输入 cwbb 查找财务报表）。\r\n点击上方「索引目录」添加常用资料文件夹，文档变更会自动增量更新，低内存不伤硬盘。\r\n选中图片或 PDF 自动展示右侧缩略图；双击或按 Enter 打开文件，按 Esc 隐藏到托盘。",
                )
                .as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                16,
                428,
                1080,
                230,
                hwnd,
                ID_PREVIEW as _,
                hinstance,
                null(),
            );
            SendMessageW(
                hwnd_preview,
                EM_SETMARGINS_VAL,
                EC_LR_MARGINS,
                ((12usize) << 16 | 12usize) as isize,
            );

            let hwnd_thumb = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | SS_BITMAP_VAL | SS_CENTERIMAGE_VAL | SS_REALSIZECONTROL_VAL,
                860,
                428,
                228,
                230,
                hwnd,
                ID_THUMB_PANE as _,
                hinstance,
                null(),
            );

            let hwnd_status = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("就绪").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                12,
                666,
                1080,
                24,
                hwnd,
                ID_STATUS as _,
                hinstance,
                null(),
            );

            for ctrl in [
                hwnd_btn_history,
                hwnd_btn_syntax,
                hwnd_btn_views,
                hwnd_btn_pause,
                hwnd_btn_settings,
                hwnd_btn_open_dir,
                hwnd_btn_theme,
                hwnd_btn_lang,
                hwnd_btn_more,
                hwnd_tabs[0],
                hwnd_tabs[1],
                hwnd_tabs[2],
                hwnd_tabs[3],
                hwnd_tabs[4],
                hwnd_filter,
                hwnd_date,
                hwnd_ext_label,
                hwnd_ext_edit,
                hwnd_chk_name_only,
                hwnd_chk_regex,
                hwnd_chk_semantic,
                hwnd_sort,
                hwnd_btn_csv,
                hwnd_btn_issues,
                hwnd_list,
                hwnd_btn_prev,
                hwnd_btn_next,
                hwnd_btn_copy_all,
                hwnd_preview,
            ] {
                SendMessageW(ctrl, WM_SETFONT, font as usize, 1);
            }
            SendMessageW(hwnd_search, WM_SETFONT, font_search as usize, 1);
            SendMessageW(hwnd_btn_rescan, WM_SETFONT, font_bold as usize, 1);
            SendMessageW(hwnd_match_counter, WM_SETFONT, font_small as usize, 1);
            SendMessageW(hwnd_status, WM_SETFONT, font_small as usize, 1);

            // Hide power-user / secondary controls from main canvas (all accessible via ⋯ menu)
            for hidden_ctrl in [
                hwnd_btn_history,
                hwnd_btn_syntax,
                hwnd_btn_views,
                hwnd_btn_pause,
                hwnd_btn_theme,
                hwnd_btn_lang,
                hwnd_filter,
                hwnd_ext_label,
                hwnd_ext_edit,
                hwnd_chk_regex,
                hwnd_chk_semantic,
                hwnd_btn_csv,
                hwnd_btn_issues,
            ] {
                ShowWindow(hidden_ctrl, SW_HIDE);
            }

            // Plain, friendly placeholder cue banner (no scary regex/syntax jargon)
            let search_cue = to_wide("搜文档内容或文件名… 比如：合同、财务报表、cwbb");
            SendMessageW(
                hwnd_search,
                EM_SETCUEBANNER_VAL,
                1,
                search_cue.as_ptr() as isize,
            );

            add_tray_icon(hwnd);
            let _ = RegisterHotKey(hwnd, HOTKEY_ALT_Q, MOD_ALT, b'Q' as u32);
            let light_bg_brush = CreateSolidBrush(CLR_LIGHT_BG);
            let light_card_brush = CreateSolidBrush(CLR_LIGHT_CARD);
            let light_status_brush = CreateSolidBrush(CLR_LIGHT_STATUS);
            let dark_bg_brush = CreateSolidBrush(CLR_DARK_BG);
            let dark_edit_brush = CreateSolidBrush(CLR_DARK_CARD);
            let dark_status_brush = CreateSolidBrush(CLR_DARK_STATUS);
            let splitter_brush = CreateSolidBrush(CLR_LIGHT_BORDER);

            STATE.with(|cell| {
                *cell.borrow_mut() = Some(AppState {
                    store: shared,
                    watcher,
                    _api: api,
                    api_addr,
                    hits: Vec::new(),
                    highlight_terms: Vec::new(),
                    active_regex: None,
                    match_ranges: Vec::new(),
                    current_match_idx: 0,
                    history_items: Vec::new(),
                    saved_views: Vec::new(),
                    total_hits: 0,
                    last_query_ms: 0.0,
                    paused: false,
                    scanning: false,
                    opt_name_only: false,
                    opt_regex: false,
                    opt_semantic: false,
                    active_tab: 0,
                    rich_edit_loaded,
                    dark_mode: init_dark_mode,
                    lang: init_lang,
                    thumb_visible: false,
                    thumb_hbitmap: null_mut(),
                    gdip_mod: null_mut(),
                    gdip_token: 0,
                    pdfium_mod: null_mut(),
                    pdfium_inited: false,
                    splitter_pct: init_splitter_pct,
                    splitter_y: 390,
                    footer_y: 720,
                    dragging_splitter: false,
                    light_bg_brush,
                    light_card_brush,
                    light_status_brush,
                    dark_bg_brush,
                    dark_edit_brush,
                    dark_status_brush,
                    splitter_brush,
                    card_search_rc: zeroed(),
                    card_ext_rc: zeroed(),
                    card_list_rc: zeroed(),
                    card_preview_rc: zeroed(),
                    card_thumb_rc: zeroed(),
                    hwnd_main: hwnd,
                    hwnd_search,
                    hwnd_btn_history,
                    hwnd_btn_syntax,
                    hwnd_btn_views,
                    hwnd_btn_rescan,
                    hwnd_btn_pause,
                    hwnd_btn_settings,
                    hwnd_btn_open_dir,
                    hwnd_btn_theme,
                    hwnd_btn_lang,
                    hwnd_btn_more,
                    hwnd_tabs,
                    hwnd_filter,
                    hwnd_date,
                    hwnd_ext_label,
                    hwnd_ext_edit,
                    hwnd_chk_name_only,
                    hwnd_chk_regex,
                    hwnd_chk_semantic,
                    hwnd_sort,
                    hwnd_btn_csv,
                    hwnd_btn_issues,
                    hwnd_list,
                    hwnd_btn_prev,
                    hwnd_btn_next,
                    hwnd_btn_copy_all,
                    hwnd_match_counter,
                    hwnd_preview,
                    hwnd_thumb,
                    hwnd_status,
                    font,
                    font_search,
                    font_bold,
                    font_small,
                    last_scan_msg: Arc::new(Mutex::new(String::new())),
                    scan_progress_msg: Arc::new(Mutex::new(String::new())),
                    cancel_scan: Arc::new(AtomicBool::new(false)),
                    settings_dlg: None,
                });
            });

            apply_theme(hwnd, init_dark_mode);
            apply_language(hwnd, init_lang, false);
            layout_controls(hwnd);
            if let Some(ref dir_path) = initial_path {
                apply_initial_path_filter(dir_path);
            }
            update_status_bar();
            SetFocus(hwnd_search);

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if handle_global_shortcuts(&msg) {
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            UnregisterHotKey(hwnd, HOTKEY_ALT_Q);
            remove_tray_icon(hwnd);
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().take() {
                    if !st.thumb_hbitmap.is_null() {
                        DeleteObject(st.thumb_hbitmap as _);
                    }
                    if st.gdip_token != 0 && !st.gdip_mod.is_null() {
                        if let Some(f) =
                            GetProcAddress(st.gdip_mod, c"GdiplusShutdown".as_ptr().cast())
                        {
                            let shutdown: unsafe extern "system" fn(usize) = std::mem::transmute(f);
                            shutdown(st.gdip_token);
                        }
                        FreeLibrary(st.gdip_mod);
                    }
                    if st.pdfium_inited && !st.pdfium_mod.is_null() {
                        if let Some(f) =
                            GetProcAddress(st.pdfium_mod, c"FPDF_DestroyLibrary".as_ptr().cast())
                        {
                            let destroy: unsafe extern "C" fn() = std::mem::transmute(f);
                            destroy();
                        }
                        FreeLibrary(st.pdfium_mod);
                    }
                    for gdi_obj in [
                        st.font,
                        st.font_search,
                        st.font_bold,
                        st.font_small,
                        st.light_bg_brush,
                        st.light_card_brush,
                        st.light_status_brush,
                        st.dark_bg_brush,
                        st.dark_edit_brush,
                        st.dark_status_brush,
                        st.splitter_brush,
                    ] {
                        if !gdi_obj.is_null() {
                            DeleteObject(gdi_obj);
                        }
                    }
                }
            });
            if !instance_mutex.is_null() {
                CloseHandle(instance_mutex);
            }
        }

        Ok(())
    }

    unsafe fn handle_global_shortcuts(msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let vk = msg.wParam as u16;
        if vk == VK_ESCAPE {
            let main_hwnd = STATE.with(|c| {
                let b = c.borrow();
                let st = b.as_ref()?;
                if st.settings_dlg.is_some() {
                    None
                } else {
                    Some(st.hwnd_main)
                }
            });
            if let Some(hwnd) = main_hwnd {
                ShowWindow(hwnd, SW_HIDE);
                return true;
            }
        }
        if vk == b'F' as u16 && (GetKeyState(VK_CONTROL as i32) & (0x8000u16 as i16)) != 0 {
            STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    SetFocus(st.hwnd_search);
                    SendMessageW(st.hwnd_search, EM_SETSEL, 0, -1);
                }
            });
            return true;
        }
        if vk == VK_F3 {
            let shift = (GetKeyState(VK_SHIFT as i32) & (0x8000u16 as i16)) != 0;
            jump_preview_match(!shift);
            return true;
        }
        if vk == b'A' as u16 && (GetKeyState(VK_CONTROL as i32) & (0x8000u16 as i16)) != 0 {
            let list_opt = STATE.with(|c| {
                let b = c.borrow();
                let st = b.as_ref()?;
                if msg.hwnd == st.hwnd_list {
                    Some(st.hwnd_list)
                } else {
                    None
                }
            });
            if let Some(hl) = list_opt {
                let mut lv: LVITEMW = zeroed();
                lv.stateMask = 0x0002; // LVIS_SELECTED
                lv.state = 0x0002;
                SendMessageW(hl, 0x102B, usize::MAX, &lv as *const _ as isize); // LVM_SETITEMSTATE
                return true;
            }
        }
        if vk == VK_RETURN {
            let is_list = STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| msg.hwnd == st.hwnd_list)
                    .unwrap_or(false)
            });
            if is_list {
                open_selected_hit(false);
                return true;
            }
        }
        false
    }

    unsafe fn insert_column(hwnd_list: HWND, idx: i32, title: &str, width: i32) {
        let mut wide = to_wide(title);
        let col = LVCOLUMNW {
            mask: LVCF_FMT | LVCF_WIDTH | LVCF_TEXT,
            fmt: LVCFMT_LEFT,
            cx: width,
            pszText: wide.as_mut_ptr(),
            cchTextMax: wide.len() as i32,
            iSubItem: idx,
            iImage: 0,
            iOrder: idx,
            cxMin: 56,
            cxDefault: width,
            cxIdeal: width,
        };
        SendMessageW(
            hwnd_list,
            LVM_INSERTCOLUMNW,
            idx as usize,
            &col as *const _ as isize,
        );
    }

    unsafe fn load_app_icon(hinstance: HMODULE) -> HICON {
        // MAKEINTRESOURCEW(1) points to icon resource ID 1 embedded by build.rs.
        let embedded = LoadIconW(hinstance, std::ptr::without_provenance::<u16>(1));
        if !embedded.is_null() {
            embedded
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        }
    }

    unsafe fn add_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = load_app_icon(GetModuleHandleW(null()));
        let tip = to_wide("DocSift — Local Search (Alt+Q)");
        for (dst, &src) in nid.szTip.iter_mut().zip(tip.iter()) {
            *dst = src;
        }
        Shell_NotifyIconW(NIM_ADD, &nid);
    }

    unsafe fn remove_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }

    unsafe fn set_listview_row_height(hwnd_list: HWND, height_px: i32) {
        let cc = LoadLibraryW(to_wide("comctl32.dll").as_ptr());
        if cc.is_null() {
            return;
        }
        if let Some(func) = GetProcAddress(cc, c"ImageList_Create".as_ptr().cast()) {
            type ImgCreate = unsafe extern "system" fn(i32, i32, u32, i32, i32) -> isize;
            let create: ImgCreate = std::mem::transmute(func);
            let himl = create(1, height_px, 0x20, 1, 1); // ILC_COLOR32
            if himl != 0 {
                SendMessageW(hwnd_list, LVM_SETIMAGELIST_VAL, LVSIL_SMALL_VAL, himl);
            }
        }
    }

    unsafe fn apply_uxtheme(hwnd_ctrl: HWND, theme: &str) {
        let ux = LoadLibraryW(to_wide("uxtheme.dll").as_ptr());
        if ux.is_null() {
            return;
        }
        if let Some(func) = GetProcAddress(ux, c"SetWindowTheme".as_ptr().cast()) {
            type SetThemeFn = unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32;
            let f: SetThemeFn = std::mem::transmute(func);
            let wtheme = to_wide(theme);
            let _ = f(hwnd_ctrl, wtheme.as_ptr(), null());
        }
    }

    unsafe fn allow_dark_window(hwnd: HWND, dark: bool) {
        let ux = LoadLibraryW(to_wide("uxtheme.dll").as_ptr());
        if ux.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(ux, std::ptr::without_provenance::<u8>(133)) {
            type AllowDark = unsafe extern "system" fn(HWND, i32) -> i32;
            let allow: AllowDark = std::mem::transmute(f);
            let _ = allow(hwnd, i32::from(dark));
        }
    }

    unsafe fn enable_uxtheme_dark_app(hwnd: HWND, dark: bool) {
        let ux = LoadLibraryW(to_wide("uxtheme.dll").as_ptr());
        if ux.is_null() {
            return;
        }
        // Windows 10 1903+ / Windows 11 SetPreferredAppMode (ordinal 135): 1=AllowDark, 2=ForceDark, 3=ForceLight
        if let Some(f) = GetProcAddress(ux, std::ptr::without_provenance::<u8>(135)) {
            type SetPrefMode = unsafe extern "system" fn(i32) -> i32;
            let set_mode: SetPrefMode = std::mem::transmute(f);
            let _ = set_mode(if dark { 2 } else { 3 });
        }
        allow_dark_window(hwnd, dark);
        // FlushMenuThemes (ordinal 136)
        if let Some(f) = GetProcAddress(ux, std::ptr::without_provenance::<u8>(136)) {
            type FlushFn = unsafe extern "system" fn();
            let flush: FlushFn = std::mem::transmute(f);
            flush();
        }
    }

    unsafe fn draw_modern_button(dis: &DRAWITEMSTRUCT) {
        let (dark, scanning, opt_name, active_tab) = STATE.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|b| {
                    b.as_ref()
                        .map(|st| (st.dark_mode, st.scanning, st.opt_name_only, st.active_tab))
                })
                .unwrap_or((false, false, false, 0))
        });
        let id = dis.CtlID as usize;
        let pressed = (dis.itemState & ODS_SELECTED) != 0;
        let is_tab = (ID_TAB_ALL..=ID_TAB_ARCHIVE).contains(&id);
        let tab_active = is_tab && (id - ID_TAB_ALL) == active_tab;
        let is_toggle = id == ID_CHK_NAME_ONLY;
        let toggle_active = is_toggle && opt_name;

        let (fill, border, text_clr) = if is_tab {
            if tab_active {
                if dark {
                    (CLR_TEAL_TINT_DARK, CLR_BRAND_TEAL, CLR_TEAL_TEXT_DARK)
                } else {
                    (CLR_TEAL_TINT_LIGHT, CLR_BRAND_TEAL, CLR_BRAND_TEAL)
                }
            } else if dark {
                (
                    if pressed {
                        CLR_DARK_PILL_DOWN
                    } else {
                        CLR_DARK_BG
                    },
                    CLR_DARK_BG,
                    CLR_DARK_MUTED,
                )
            } else {
                (
                    if pressed {
                        CLR_LIGHT_PILL_DOWN
                    } else {
                        CLR_LIGHT_BG
                    },
                    CLR_LIGHT_BG,
                    CLR_LIGHT_MUTED,
                )
            }
        } else if is_toggle {
            if toggle_active {
                if dark {
                    (CLR_TEAL_TINT_DARK, CLR_BRAND_TEAL, CLR_TEAL_TEXT_DARK)
                } else {
                    (CLR_TEAL_TINT_LIGHT, CLR_BRAND_TEAL, CLR_BRAND_TEAL)
                }
            } else if dark {
                (
                    if pressed {
                        CLR_DARK_PILL_DOWN
                    } else {
                        CLR_DARK_CARD
                    },
                    CLR_DARK_BORDER,
                    CLR_DARK_MUTED,
                )
            } else {
                (
                    if pressed {
                        CLR_LIGHT_PILL_DOWN
                    } else {
                        CLR_LIGHT_CARD
                    },
                    CLR_LIGHT_BORDER,
                    CLR_LIGHT_MUTED,
                )
            }
        } else if id == ID_BTN_RESCAN {
            if scanning {
                (CLR_BRAND_DANGER, CLR_BRAND_DANGER, 0x00FF_FFFF)
            } else if pressed {
                (CLR_BRAND_TEAL_DOWN, CLR_BRAND_TEAL_DOWN, 0x00FF_FFFF)
            } else {
                (CLR_BRAND_TEAL, CLR_BRAND_TEAL, 0x00FF_FFFF)
            }
        } else if id == ID_BTN_SETTINGS || id == ID_BTN_MORE || id == ID_BTN_OPEN_DIR {
            if dark {
                (
                    if pressed {
                        CLR_DARK_PILL_DOWN
                    } else {
                        CLR_DARK_CARD
                    },
                    CLR_DARK_BORDER,
                    CLR_DARK_TEXT,
                )
            } else {
                (
                    if pressed {
                        CLR_LIGHT_PILL_DOWN
                    } else {
                        CLR_LIGHT_CARD
                    },
                    CLR_LIGHT_BORDER,
                    CLR_LIGHT_TEXT,
                )
            }
        } else if dark {
            (
                if pressed {
                    CLR_DARK_PILL_DOWN
                } else {
                    CLR_DARK_PILL
                },
                CLR_DARK_BORDER,
                CLR_DARK_TEXT,
            )
        } else {
            (
                if pressed {
                    CLR_LIGHT_PILL_DOWN
                } else {
                    CLR_LIGHT_PILL
                },
                CLR_LIGHT_BORDER,
                CLR_LIGHT_TEXT,
            )
        };

        let hdc = dis.hDC;
        let rc = dis.rcItem;
        let canvas_brush = CreateSolidBrush(if dark { CLR_DARK_BG } else { CLR_LIGHT_BG });
        FillRect(hdc, &rc, canvas_brush);
        DeleteObject(canvas_brush as _);

        let radius = if is_tab || is_toggle { 14 } else { 8 };
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, brush as _);
        let old_p = SelectObject(hdc, pen as _);
        RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush as _);
        DeleteObject(pen as _);

        let raw_label = get_window_text(dis.hwndItem);
        let label = if toggle_active {
            format!("✓ {raw_label}")
        } else {
            raw_label
        };
        let mut wide = to_wide(&label);
        let mut text_rc = rc;
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, text_clr);
        DrawTextW(
            hdc,
            wide.as_mut_ptr(),
            (wide.len().saturating_sub(1)) as i32,
            &mut text_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }

    unsafe fn layout_controls(hwnd: HWND) {
        let mut rc: RECT = zeroed();
        GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(860);
        let h = (rc.bottom - rc.top).max(500);
        let m = 18;
        let gap = 8;
        let row1_y = 14;
        let row1_h = 40;
        let row2_y = row1_y + row1_h + 10;
        let row2_h = 28;
        let nav_h = 28;
        let footer_h = 30;

        // Radical Subtraction Row 1: Giant Hero Search Box + ONLY 3 crisp actions (Sync / Folders / More)
        let b_sync = 90;
        let b_set = 90;
        let b_more = 40;
        let right_total = b_sync + b_set + b_more + gap * 3;
        let search_card_w = (w - m * 2 - right_total).max(280);

        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            // Row 1: Hero Search Card + 3 Clean Actions
            let mut x = m;
            st.card_search_rc = RECT {
                left: x,
                top: row1_y,
                right: x + search_card_w,
                bottom: row1_y + row1_h,
            };
            MoveWindow(
                st.hwnd_search,
                x + 14,
                row1_y + 9,
                (search_card_w - 28).max(160),
                row1_h - 16,
                1,
            );
            x += search_card_w + gap;
            MoveWindow(st.hwnd_btn_rescan, x, row1_y + 1, b_sync, row1_h - 2, 1);
            x += b_sync + gap;
            MoveWindow(st.hwnd_btn_settings, x, row1_y + 1, b_set, row1_h - 2, 1);
            x += b_set + gap;
            MoveWindow(st.hwnd_btn_more, x, row1_y + 1, b_more, row1_h - 2, 1);

            // Row 2: Left = 5 one-click category tabs; Right = Name Only + Time + Sort (generous breathing room)
            st.card_ext_rc = zeroed();
            let tab_widths = [54, 78, 66, 54, 66];
            let mut tx = m;
            for (idx, tw) in tab_widths.iter().enumerate() {
                MoveWindow(st.hwnd_tabs[idx], tx, row2_y, *tw, row2_h, 1);
                tx += *tw + 6;
            }
            let w_sort = 108;
            let w_date = 96;
            let w_name = 92;
            let rx_sort = w - m - w_sort;
            let rx_date = rx_sort - gap - w_date;
            let rx_name = rx_date - gap - w_name;
            MoveWindow(st.hwnd_chk_name_only, rx_name, row2_y, w_name, row2_h, 1);
            MoveWindow(st.hwnd_date, rx_date, row2_y + 1, w_date, 220, 1);
            MoveWindow(st.hwnd_sort, rx_sort, row2_y + 1, w_sort, 220, 1);

            // Results & Preview Cards with airy spacing
            let list_top = row2_y + row2_h + 12;
            st.footer_y = h - footer_h;
            let body_h = (st.footer_y - list_top - nav_h - 26).max(180);
            let list_h = ((body_h * st.splitter_pct.clamp(20, 80)) / 100).max(90);
            st.splitter_y = list_top + list_h + 2;
            let nav_top = st.splitter_y + 12;
            let preview_top = nav_top + nav_h + 8;
            let preview_h = (st.footer_y - preview_top - 10).max(80);
            let full_w = w - m * 2;

            st.card_list_rc = RECT {
                left: m,
                top: list_top,
                right: m + full_w,
                bottom: list_top + list_h,
            };
            MoveWindow(st.hwnd_list, m + 1, list_top + 1, full_w - 2, list_h - 2, 1);
            let col_sz = 84;
            let col_dt = 136;
            let rem = (full_w - col_sz - col_dt - 32).max(320);
            let col0 = (rem * 27) / 100;
            let col1 = (rem * 42) / 100;
            let col4 = (rem - col0 - col1).max(140);
            SendMessageW(st.hwnd_list, LVM_SETCOLUMNWIDTH, 0, col0 as isize);
            SendMessageW(st.hwnd_list, LVM_SETCOLUMNWIDTH, 1, col1 as isize);
            SendMessageW(st.hwnd_list, LVM_SETCOLUMNWIDTH, 2, col_sz as isize);
            SendMessageW(st.hwnd_list, LVM_SETCOLUMNWIDTH, 3, col_dt as isize);
            SendMessageW(st.hwnd_list, LVM_SETCOLUMNWIDTH, 4, col4 as isize);

            // Preview Navigation Bar (crisp & concise)
            MoveWindow(st.hwnd_btn_prev, m, nav_top, 92, nav_h, 1);
            MoveWindow(st.hwnd_btn_next, m + 98, nav_top, 92, nav_h, 1);
            MoveWindow(st.hwnd_btn_open_dir, m + 198, nav_top, 84, nav_h, 1);
            MoveWindow(st.hwnd_btn_copy_all, m + 288, nav_top, 84, nav_h, 1);
            MoveWindow(
                st.hwnd_match_counter,
                m + 384,
                nav_top + 6,
                (full_w - 384).max(140),
                20,
                1,
            );

            if st.thumb_visible && full_w >= 540 {
                let thumb_w = 232;
                let prev_w = full_w - thumb_w - 10;
                st.card_preview_rc = RECT {
                    left: m,
                    top: preview_top,
                    right: m + prev_w,
                    bottom: preview_top + preview_h,
                };
                st.card_thumb_rc = RECT {
                    left: m + prev_w + 10,
                    top: preview_top,
                    right: m + full_w,
                    bottom: preview_top + preview_h,
                };
                MoveWindow(
                    st.hwnd_preview,
                    m + 1,
                    preview_top + 1,
                    prev_w - 2,
                    preview_h - 2,
                    1,
                );
                MoveWindow(
                    st.hwnd_thumb,
                    m + prev_w + 11,
                    preview_top + 1,
                    thumb_w - 2,
                    preview_h - 2,
                    1,
                );
                ShowWindow(st.hwnd_thumb, SW_SHOW);
            } else {
                st.card_preview_rc = RECT {
                    left: m,
                    top: preview_top,
                    right: m + full_w,
                    bottom: preview_top + preview_h,
                };
                st.card_thumb_rc = zeroed();
                ShowWindow(st.hwnd_thumb, SW_HIDE);
                MoveWindow(
                    st.hwnd_preview,
                    m + 1,
                    preview_top + 1,
                    full_w - 2,
                    preview_h - 2,
                    1,
                );
            }
            MoveWindow(st.hwnd_status, m, st.footer_y + 7, full_w, 18, 1);
        });
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn apply_theme(hwnd: HWND, dark: bool) {
        // Dynamically blend Windows 11 DWM title bar, rounded corners & border with Fluent canvas.
        let dwm = LoadLibraryW(to_wide("dwmapi.dll").as_ptr());
        if !dwm.is_null() {
            if let Some(func) = GetProcAddress(dwm, c"DwmSetWindowAttribute".as_ptr().cast()) {
                type DwmSetAttr =
                    unsafe extern "system" fn(HWND, u32, *const core::ffi::c_void, u32) -> i32;
                let f: DwmSetAttr = std::mem::transmute(func);
                let val: i32 = i32::from(dark);
                let _ = f(hwnd, 20, &val as *const _ as *const _, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
                let round_pref: i32 = 2;
                let _ = f(hwnd, 33, &round_pref as *const _ as *const _, 4); // DWMWCP_ROUND
                let border_clr: u32 = if dark {
                    CLR_DARK_BORDER
                } else {
                    CLR_LIGHT_BORDER
                };
                let _ = f(hwnd, 34, &border_clr as *const _ as *const _, 4); // DWMWA_BORDER_COLOR
                let cap_clr: u32 = if dark { CLR_DARK_BG } else { CLR_LIGHT_BG };
                let _ = f(hwnd, 35, &cap_clr as *const _ as *const _, 4); // DWMWA_CAPTION_COLOR
            }
        }

        let (card_bg, fg) = if dark {
            (CLR_DARK_CARD as usize, CLR_DARK_TEXT as usize)
        } else {
            (CLR_LIGHT_CARD as usize, CLR_LIGHT_TEXT as usize)
        };

        let handles = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            st.dark_mode = dark;
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("ui.dark_mode", if dark { "1" } else { "0" });
            }
            Some((
                st.lang,
                st.rich_edit_loaded,
                st.hwnd_btn_theme,
                st.hwnd_list,
                st.hwnd_preview,
                st.hwnd_filter,
                st.hwnd_date,
                st.hwnd_sort,
            ))
        });

        let Some((lang, rich_edit_loaded, h_theme, h_list, h_preview, h_flt, h_dt, h_sort)) =
            handles
        else {
            return;
        };

        set_window_text(
            h_theme,
            match (lang, dark) {
                (UiLang::En, true) => "☀ Light",
                (UiLang::En, false) => "☾ Dark",
                (UiLang::Zh, true) => "☀ 浅色",
                (UiLang::Zh, false) => "☾ 深色",
            },
        );
        enable_uxtheme_dark_app(hwnd, dark);
        let explorer_theme = if dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        };
        let items_theme = if dark {
            "DarkMode_ItemsView"
        } else {
            "ItemsView"
        };
        let cfd_theme = if dark { "DarkMode_CFD" } else { "CFD" };
        allow_dark_window(h_list, dark);
        apply_uxtheme(h_list, items_theme);
        let h_header = SendMessageW(h_list, LVM_GETHEADER_VAL, 0, 0) as HWND;
        if !h_header.is_null() {
            allow_dark_window(h_header, dark);
            apply_uxtheme(h_header, items_theme);
            InvalidateRect(h_header, null(), 1);
        }
        allow_dark_window(h_preview, dark);
        apply_uxtheme(h_preview, explorer_theme);
        for cb in [h_flt, h_dt, h_sort] {
            allow_dark_window(cb, dark);
            apply_uxtheme(cb, cfd_theme);
        }

        SendMessageW(h_list, LVM_SETBKCOLOR, 0, card_bg as isize);
        SendMessageW(h_list, LVM_SETTEXTBKCOLOR, 0, card_bg as isize);
        SendMessageW(h_list, LVM_SETTEXTCOLOR, 0, fg as isize);
        if rich_edit_loaded {
            SendMessageW(h_preview, EM_SETBKGNDCOLOR, 0, card_bg as isize);
            let mut cf: CharFormat2W = zeroed();
            cf.cb_size = size_of::<CharFormat2W>() as u32;
            cf.dw_mask = CFM_COLOR;
            cf.cr_text_color = fg as u32;
            SendMessageW(
                h_preview,
                EM_SETCHARFORMAT,
                SCF_ALL,
                &cf as *const _ as isize,
            );
        }
        InvalidateRect(h_list, null(), 1);
        InvalidateRect(h_preview, null(), 1);
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn set_column_title(hwnd_list: HWND, idx: i32, title: &str) {
        let mut wide = to_wide(title);
        let col = LVCOLUMNW {
            mask: LVCF_TEXT,
            fmt: 0,
            cx: 0,
            pszText: wide.as_mut_ptr(),
            cchTextMax: wide.len() as i32,
            iSubItem: idx,
            iImage: 0,
            iOrder: idx,
            cxMin: 0,
            cxDefault: 0,
            cxIdeal: 0,
        };
        SendMessageW(
            hwnd_list,
            LVM_SETCOLUMNW,
            idx as usize,
            &col as *const _ as isize,
        );
    }

    unsafe fn refill_combo_preserving_sel(hwnd_combo: HWND, labels: &[&str]) {
        let cur = SendMessageW(hwnd_combo, CB_GETCURSEL, 0, 0).max(0) as usize;
        SendMessageW(hwnd_combo, CB_RESETCONTENT, 0, 0);
        for label in labels {
            let w = to_wide(label);
            SendMessageW(hwnd_combo, CB_ADDSTRING, 0, w.as_ptr() as isize);
        }
        let clamped = cur.min(labels.len().saturating_sub(1));
        SendMessageW(hwnd_combo, CB_SETCURSEL, clamped, 0);
    }

    unsafe fn apply_language(hwnd: HWND, lang: UiLang, persist: bool) {
        let en = lang.is_en();
        let snap = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            st.lang = lang;
            if persist {
                if let Ok(mut g) = st.store.lock() {
                    let _ = g.set_setting("ui.lang", lang.as_code());
                }
            }
            Some((
                st.scanning,
                st.paused,
                st.dark_mode,
                st.hits.is_empty(),
                st.hwnd_btn_history,
                st.hwnd_btn_syntax,
                st.hwnd_btn_views,
                st.hwnd_btn_rescan,
                st.hwnd_btn_pause,
                st.hwnd_btn_settings,
                st.hwnd_btn_open_dir,
                st.hwnd_btn_theme,
                st.hwnd_btn_lang,
                st.hwnd_filter,
                st.hwnd_date,
                st.hwnd_sort,
                st.hwnd_ext_label,
                st.hwnd_chk_name_only,
                st.hwnd_chk_regex,
                st.hwnd_chk_semantic,
                st.hwnd_btn_csv,
                st.hwnd_btn_issues,
                st.hwnd_btn_prev,
                st.hwnd_btn_next,
                st.hwnd_btn_copy_all,
                st.hwnd_list,
                st.hwnd_match_counter,
            ))
        });
        let Some((
            scanning,
            paused,
            dark_mode,
            hits_empty,
            hwnd_btn_history,
            hwnd_btn_syntax,
            hwnd_btn_views,
            hwnd_btn_rescan,
            hwnd_btn_pause,
            hwnd_btn_settings,
            hwnd_btn_open_dir,
            hwnd_btn_theme,
            hwnd_btn_lang,
            hwnd_filter,
            hwnd_date,
            hwnd_sort,
            hwnd_ext_label,
            hwnd_chk_name_only,
            hwnd_chk_regex,
            hwnd_chk_semantic,
            hwnd_btn_csv,
            hwnd_btn_issues,
            hwnd_btn_prev,
            hwnd_btn_next,
            hwnd_btn_copy_all,
            hwnd_list,
            hwnd_match_counter,
        )) = snap
        else {
            return;
        };

        // Perform all Win32 SendMessageW / SetWindowTextW calls AFTER releasing STATE borrow
        // so synchronous WM_CTLCOLOR* / WM_PAINT callbacks can never re-entrantly conflict.
        set_window_text(
            hwnd,
            if en {
                "DocSift v0.1 — Lightweight Local Full-Text Search (Alt+Q)"
            } else {
                "DocSift v0.1 — 轻巧本地全文检索 (Alt+Q)"
            },
        );
        set_window_text(hwnd_btn_history, if en { "Hist▾" } else { "历史▾" });
        set_window_text(hwnd_btn_syntax, if en { "Help▾" } else { "语法▾" });
        set_window_text(hwnd_btn_views, if en { "Views▾" } else { "收藏▾" });
        set_window_text(
            hwnd_btn_rescan,
            match (en, scanning) {
                (true, true) => "Stop",
                (true, false) => "Refresh",
                (false, true) => "停止更新",
                (false, false) => "更新索引",
            },
        );
        set_window_text(
            hwnd_btn_pause,
            match (en, paused) {
                (true, true) => "Resume",
                (true, false) => "Pause",
                (false, true) => "恢复监控",
                (false, false) => "暂停监控",
            },
        );
        set_window_text(hwnd_btn_settings, if en { "Folders" } else { "索引目录" });
        set_window_text(hwnd_btn_open_dir, if en { "Reveal" } else { "打开目录" });
        set_window_text(
            hwnd_btn_theme,
            match (en, dark_mode) {
                (true, true) => "☀ Light",
                (true, false) => "☾ Dark",
                (false, true) => "☀ 浅色",
                (false, false) => "☾ 深色",
            },
        );
        set_window_text(hwnd_btn_lang, if en { "中" } else { "EN" });

        let (tabs_hwnd, search_hwnd) = STATE.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|st| (st.hwnd_tabs, st.hwnd_search)))
                .unwrap_or(([null_mut(); 5], null_mut()))
        });
        let tab_texts = if en {
            ["All", "Docs", "Text", "Images", "Archives"]
        } else {
            ["全部", "办公文档", "纯文本", "图片", "压缩包"]
        };
        for (i, t) in tab_texts.iter().enumerate() {
            if !tabs_hwnd[i].is_null() {
                set_window_text(tabs_hwnd[i], t);
                InvalidateRect(tabs_hwnd[i], null(), 1);
            }
        }
        if !search_hwnd.is_null() {
            let cue = to_wide(if en {
                "Search document content or file names..."
            } else {
                "搜文档内容或文件名… 比如：合同、财务报表、cwbb"
            });
            SendMessageW(search_hwnd, EM_SETCUEBANNER_VAL, 1, cue.as_ptr() as isize);
        }

        if en {
            refill_combo_preserving_sel(
                hwnd_filter,
                &["All", "Docs", "Text", "Images", "Archives"],
            );
            refill_combo_preserving_sel(
                hwnd_date,
                &["Any Time", "Today", "Past 7d", "Past 30d", "Past 1y"],
            );
            refill_combo_preserving_sel(hwnd_sort, &["Relevance", "Newest", "Largest", "Name"]);
        } else {
            refill_combo_preserving_sel(
                hwnd_filter,
                &["全部", "办公文档", "纯文本", "图片", "压缩包"],
            );
            refill_combo_preserving_sel(
                hwnd_date,
                &["全部时间", "今天", "近 7 天", "近 30 天", "近 1 年"],
            );
            refill_combo_preserving_sel(
                hwnd_sort,
                &["按相关度", "最新修改", "文件最大", "按文件名"],
            );
        }

        set_window_text(hwnd_ext_label, if en { "Ext:" } else { "后缀:" });
        set_window_text(
            hwnd_chk_name_only,
            if en { "Name Only" } else { "只搜文件名" },
        );
        set_window_text(hwnd_chk_regex, if en { "Regex" } else { "正则" });
        set_window_text(hwnd_chk_semantic, if en { "Hybrid" } else { "语义" });
        set_window_text(hwnd_btn_csv, if en { "Export CSV" } else { "导出 CSV" });
        set_window_text(hwnd_btn_issues, if en { "Issues" } else { "异常明细" });
        set_window_text(hwnd_btn_prev, if en { "◀ Prev" } else { "◀ 上一处" });
        set_window_text(hwnd_btn_next, if en { "Next ▶" } else { "下一处 ▶" });
        set_window_text(hwnd_btn_copy_all, if en { "Copy" } else { "复制内容" });

        let col_titles = if en {
            ["Filename", "Matched Snippet", "Size", "Modified", "Path"]
        } else {
            ["文件名", "命中片段", "大小", "修改时间", "所在路径"]
        };
        for (i, t) in col_titles.iter().enumerate() {
            set_column_title(hwnd_list, i as i32, t);
        }
        if hits_empty {
            set_window_text(
                hwnd_match_counter,
                if en {
                    "Click any result to preview (F3 / Shift+F3 to jump)"
                } else {
                    "点击任意结果预览内容（按 F3 / Shift+F3 可跳转匹配处）"
                },
            );
        }
        update_status_bar();
    }

    unsafe fn ensure_gdiplus_loaded(st: &mut AppState) -> bool {
        if st.gdip_token != 0 && !st.gdip_mod.is_null() {
            return true;
        }
        let m = LoadLibraryW(to_wide("gdiplus.dll").as_ptr());
        if m.is_null() {
            return false;
        }
        let Some(f_start) = GetProcAddress(m, c"GdiplusStartup".as_ptr().cast()) else {
            FreeLibrary(m);
            return false;
        };
        type StartupFn = unsafe extern "system" fn(
            *mut usize,
            *const GdiplusStartupInput,
            *mut core::ffi::c_void,
        ) -> i32;
        let start_fn: StartupFn = std::mem::transmute(f_start);
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token: usize = 0;
        if start_fn(&mut token, &input, null_mut()) != 0 || token == 0 {
            FreeLibrary(m);
            return false;
        }
        st.gdip_mod = m;
        st.gdip_token = token;
        true
    }

    unsafe fn load_image_thumbnail_hbitmap(st: &mut AppState, path: &Path) -> HBITMAP {
        if !ensure_gdiplus_loaded(st) {
            return null_mut();
        }
        let m = st.gdip_mod;
        let (Some(f_load), Some(f_w), Some(f_h), Some(f_thumb), Some(f_hbm), Some(f_disp)) = (
            GetProcAddress(m, c"GdipCreateBitmapFromFile".as_ptr().cast()),
            GetProcAddress(m, c"GdipGetImageWidth".as_ptr().cast()),
            GetProcAddress(m, c"GdipGetImageHeight".as_ptr().cast()),
            GetProcAddress(m, c"GdipGetImageThumbnail".as_ptr().cast()),
            GetProcAddress(m, c"GdipCreateHBITMAPFromBitmap".as_ptr().cast()),
            GetProcAddress(m, c"GdipDisposeImage".as_ptr().cast()),
        ) else {
            return null_mut();
        };
        type LoadFn = unsafe extern "system" fn(*const u16, *mut *mut core::ffi::c_void) -> i32;
        type DimFn = unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32;
        type ThumbFn = unsafe extern "system" fn(
            *mut core::ffi::c_void,
            u32,
            u32,
            *mut *mut core::ffi::c_void,
            *const core::ffi::c_void,
            *mut core::ffi::c_void,
        ) -> i32;
        type ToHbmFn = unsafe extern "system" fn(*mut core::ffi::c_void, *mut HBITMAP, u32) -> i32;
        type DispFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> i32;

        let load_fn: LoadFn = std::mem::transmute(f_load);
        let w_fn: DimFn = std::mem::transmute(f_w);
        let h_fn: DimFn = std::mem::transmute(f_h);
        let thumb_fn: ThumbFn = std::mem::transmute(f_thumb);
        let hbm_fn: ToHbmFn = std::mem::transmute(f_hbm);
        let disp_fn: DispFn = std::mem::transmute(f_disp);

        let wpath = to_wide(&path.to_string_lossy());
        let mut img: *mut core::ffi::c_void = null_mut();
        if load_fn(wpath.as_ptr(), &mut img) != 0 || img.is_null() {
            return null_mut();
        }
        let (mut iw, mut ih) = (0u32, 0u32);
        let _ = w_fn(img, &mut iw);
        let _ = h_fn(img, &mut ih);
        let (tw, th) = if iw > 0 && ih > 0 {
            let scale = (220.0 / iw as f64).min(240.0 / ih as f64).min(1.0);
            (
                ((iw as f64 * scale).round() as u32).max(16),
                ((ih as f64 * scale).round() as u32).max(16),
            )
        } else {
            (220, 220)
        };
        let mut thumb: *mut core::ffi::c_void = null_mut();
        let bg = if st.dark_mode {
            0xFF20_2020
        } else {
            0xFFF8_F8F8
        };
        let mut hbm: HBITMAP = null_mut();
        if thumb_fn(img, tw, th, &mut thumb, null(), null_mut()) == 0 && !thumb.is_null() {
            let _ = hbm_fn(thumb, &mut hbm, bg);
            let _ = disp_fn(thumb);
        }
        let _ = disp_fn(img);
        hbm
    }

    unsafe fn ensure_pdfium_loaded(st: &mut AppState) -> bool {
        if st.pdfium_inited && !st.pdfium_mod.is_null() {
            return true;
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_p) = std::env::var("DOCSIFT_PDFIUM_PATH") {
            if !env_p.trim().is_empty() {
                candidates.push(PathBuf::from(env_p));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("pdfium.dll"));
            }
        }
        let mut loaded: HMODULE = null_mut();
        for c in candidates {
            if c.is_file() {
                let h = LoadLibraryW(to_wide(&c.to_string_lossy()).as_ptr());
                if !h.is_null() {
                    loaded = h;
                    break;
                }
            }
        }
        if loaded.is_null() {
            return false;
        }
        let Some(f_init) = GetProcAddress(loaded, c"FPDF_InitLibrary".as_ptr().cast()) else {
            FreeLibrary(loaded);
            return false;
        };
        let init_fn: unsafe extern "C" fn() = std::mem::transmute(f_init);
        init_fn();
        st.pdfium_mod = loaded;
        st.pdfium_inited = true;
        true
    }

    unsafe fn render_pdf_thumbnail_hbitmap(st: &mut AppState, path: &Path) -> HBITMAP {
        let meta = match fs::metadata(path) {
            Ok(m) if m.len() <= 32 * 1024 * 1024 => m,
            _ => return null_mut(),
        };
        let _ = meta;
        if !ensure_pdfium_loaded(st) {
            return null_mut();
        }
        let Ok(bytes) = fs::read(path) else {
            return null_mut();
        };
        let m = st.pdfium_mod;
        let (
            Some(f_load_mem),
            Some(f_close_doc),
            Some(f_load_page),
            Some(f_close_page),
            Some(f_page_w),
            Some(f_page_h),
            Some(f_bmp_create),
            Some(f_bmp_fill),
            Some(f_render),
            Some(f_bmp_buf),
            Some(f_bmp_stride),
            Some(f_bmp_destroy),
        ) = (
            GetProcAddress(m, c"FPDF_LoadMemDocument".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_CloseDocument".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_LoadPage".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_ClosePage".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_GetPageWidth".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_GetPageHeight".as_ptr().cast()),
            GetProcAddress(m, c"FPDFBitmap_Create".as_ptr().cast()),
            GetProcAddress(m, c"FPDFBitmap_FillRect".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_RenderPageBitmap".as_ptr().cast()),
            GetProcAddress(m, c"FPDFBitmap_GetBuffer".as_ptr().cast()),
            GetProcAddress(m, c"FPDFBitmap_GetStride".as_ptr().cast()),
            GetProcAddress(m, c"FPDFBitmap_Destroy".as_ptr().cast()),
        )
        else {
            return null_mut();
        };

        type LoadMemFn = unsafe extern "C" fn(
            *const core::ffi::c_void,
            i32,
            *const i8,
        ) -> *mut core::ffi::c_void;
        type CloseFn = unsafe extern "C" fn(*mut core::ffi::c_void);
        type LoadPageFn =
            unsafe extern "C" fn(*mut core::ffi::c_void, i32) -> *mut core::ffi::c_void;
        type PageDimFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> f64;
        type BmpCreateFn = unsafe extern "C" fn(i32, i32, i32) -> *mut core::ffi::c_void;
        type BmpFillFn = unsafe extern "C" fn(*mut core::ffi::c_void, i32, i32, i32, i32, u32);
        type RenderFn = unsafe extern "C" fn(
            *mut core::ffi::c_void,
            *mut core::ffi::c_void,
            i32,
            i32,
            i32,
            i32,
            i32,
            i32,
        );
        type BmpBufFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> *const u8;
        type BmpStrideFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;

        let load_mem: LoadMemFn = std::mem::transmute(f_load_mem);
        let close_doc: CloseFn = std::mem::transmute(f_close_doc);
        let load_page: LoadPageFn = std::mem::transmute(f_load_page);
        let close_page: CloseFn = std::mem::transmute(f_close_page);
        let page_w_fn: PageDimFn = std::mem::transmute(f_page_w);
        let page_h_fn: PageDimFn = std::mem::transmute(f_page_h);
        let bmp_create: BmpCreateFn = std::mem::transmute(f_bmp_create);
        let bmp_fill: BmpFillFn = std::mem::transmute(f_bmp_fill);
        let render_fn: RenderFn = std::mem::transmute(f_render);
        let bmp_buf: BmpBufFn = std::mem::transmute(f_bmp_buf);
        let bmp_stride: BmpStrideFn = std::mem::transmute(f_bmp_stride);
        let bmp_destroy: CloseFn = std::mem::transmute(f_bmp_destroy);

        let doc = load_mem(bytes.as_ptr().cast(), bytes.len() as i32, null());
        if doc.is_null() {
            return null_mut();
        }
        let page = load_page(doc, 0);
        if page.is_null() {
            close_doc(doc);
            return null_mut();
        }
        let pw = page_w_fn(page).max(1.0);
        let ph = page_h_fn(page).max(1.0);
        let scale = (216.0 / pw).min(240.0 / ph);
        let tw = ((pw * scale).round() as i32).clamp(32, 224);
        let th = ((ph * scale).round() as i32).clamp(32, 248);

        let mut hbm: HBITMAP = null_mut();
        let bmp = bmp_create(tw, th, 0);
        if !bmp.is_null() {
            bmp_fill(bmp, 0, 0, tw, th, 0xFFFF_FFFF);
            render_fn(bmp, page, 0, 0, tw, th, 0, 0);
            let src_ptr = bmp_buf(bmp);
            let stride = bmp_stride(bmp) as usize;
            if !src_ptr.is_null() && stride >= (tw as usize * 4) {
                let mut bi: BITMAPINFO = zeroed();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: tw,
                    biHeight: -th, // top-down DIB matching PDFium BGRA layout
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                };
                let mut bits: *mut core::ffi::c_void = null_mut();
                let dib =
                    CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if !dib.is_null() && !bits.is_null() {
                    let row_bytes = tw as usize * 4;
                    for y in 0..(th as usize) {
                        std::ptr::copy_nonoverlapping(
                            src_ptr.add(y * stride),
                            (bits as *mut u8).add(y * row_bytes),
                            row_bytes,
                        );
                    }
                    hbm = dib;
                }
            }
            bmp_destroy(bmp);
        }
        close_page(page);
        close_doc(doc);
        hbm
    }

    unsafe fn update_visual_thumbnail(raw_path: &str) {
        let real = raw_path
            .split_once("!/")
            .map(|(a, _)| a)
            .unwrap_or(raw_path);
        let p = Path::new(real);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let kind = match ext.as_str() {
            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" => 1u8,
            "pdf" => 2u8,
            _ => 0u8,
        };
        let main_hwnd = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            let new_hbm: HBITMAP = if kind == 1 {
                load_image_thumbnail_hbitmap(st, p)
            } else if kind == 2 {
                render_pdf_thumbnail_hbitmap(st, p)
            } else {
                null_mut()
            };
            SendMessageW(
                st.hwnd_thumb,
                STM_SETIMAGE_VAL,
                IMAGE_BITMAP_VAL,
                new_hbm as isize,
            );
            if !st.thumb_hbitmap.is_null() {
                DeleteObject(st.thumb_hbitmap as _);
            }
            st.thumb_hbitmap = new_hbm;
            let show = !new_hbm.is_null();
            let changed = st.thumb_visible != show;
            st.thumb_visible = show;
            if changed {
                Some(st.hwnd_main)
            } else {
                None
            }
        });
        if let Some(hwnd) = main_hwnd {
            layout_controls(hwnd);
        }
    }

    unsafe fn apply_initial_path_filter(dir_path: &str) {
        let trimmed = dir_path.trim().trim_end_matches(['\\', '/']);
        if trimmed.is_empty() {
            return;
        }
        let formatted = if trimmed.contains(' ') {
            format!("path:\"{trimmed}\" ")
        } else {
            format!("path:{trimmed} ")
        };
        STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                set_window_text(st.hwnd_search, &formatted);
                let u16_len = formatted.encode_utf16().count();
                SendMessageW(st.hwnd_search, EM_SETSEL, u16_len, u16_len as isize);
                ShowWindow(st.hwnd_main, SW_RESTORE);
                SetForegroundWindow(st.hwnd_main);
                SetFocus(st.hwnd_search);
            }
        });
        perform_search();
    }

    unsafe fn save_window_layout(hwnd: HWND) {
        let mut wr: RECT = zeroed();
        if GetWindowRect(hwnd, &mut wr) == 0 {
            return;
        }
        let w = (wr.right - wr.left).clamp(820, 2400);
        let h = (wr.bottom - wr.top).clamp(520, 1600);
        STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                if let Ok(mut g) = st.store.lock() {
                    let _ = g.set_setting("ui.win_w", &w.to_string());
                    let _ = g.set_setting("ui.win_h", &h.to_string());
                    let _ = g.set_setting("ui.splitter_pct", &st.splitter_pct.to_string());
                }
            }
        });
    }

    unsafe fn show_views_menu(hwnd: HWND) {
        let views = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return Vec::new();
            };
            let list = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.list_saved_views().ok())
                .unwrap_or_default();
            st.saved_views = list.clone();
            list
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_VIEW_ADD,
            to_wide("＋ 收藏当前搜索条件").as_ptr(),
        );
        if !views.is_empty() {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            for (i, v) in views.iter().take(20).enumerate() {
                let label = if v.ext.is_empty() {
                    format!("★ {}", v.name)
                } else {
                    format!("★ {} [{}]", v.name, v.ext)
                };
                AppendMenuW(menu, MF_STRING, ID_VIEW_BASE + i, to_wide(&label).as_ptr());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(
                menu,
                MF_STRING,
                ID_VIEW_DEL_LAST,
                to_wide("删除最新一条收藏").as_ptr(),
            );
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn save_current_view(hwnd: HWND) {
        let msg = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let q = get_window_text(st.hwnd_search).trim().to_string();
            let ext = get_window_text(st.hwnd_ext_edit).trim().to_string();
            if q.is_empty() && ext.is_empty() {
                return Some("请先输入搜索词或后缀筛选条件后再收藏。".to_string());
            }
            let grp = match SendMessageW(st.hwnd_filter, CB_GETCURSEL, 0, 0) {
                1 => "docs",
                2 => "text",
                3 => "image",
                4 => "archive",
                _ => "",
            };
            let sort = match SendMessageW(st.hwnd_sort, CB_GETCURSEL, 0, 0) {
                1 => "mtime",
                2 => "size",
                3 => "name",
                _ => "relevance",
            };
            let name_only = st.opt_name_only;
            let regex_mode = st.opt_regex;
            let label = if !q.is_empty() {
                q.chars().take(24).collect::<String>()
            } else {
                format!("后缀 {ext}")
            };
            if let Ok(g) = st.store.lock() {
                if g.save_view(&label, &q, grp, &ext, sort, name_only, regex_mode)
                    .is_ok()
                {
                    return Some(format!("已收藏视图：{label}"));
                }
            }
            Some("保存收藏失败。".to_string())
        });
        if let Some(m) = msg {
            set_window_text(
                STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd_status).unwrap_or(hwnd)),
                &m,
            );
        }
    }

    unsafe fn apply_saved_view(idx: usize) {
        let view_opt = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            Some((
                st.saved_views.get(idx)?.clone(),
                st.hwnd_search,
                st.hwnd_filter,
                st.hwnd_ext_edit,
                st.hwnd_chk_name_only,
                st.hwnd_chk_regex,
                st.hwnd_sort,
            ))
        });
        let Some((v, h_search, h_flt, h_ext, h_name, h_re, h_sort)) = view_opt else {
            return;
        };
        set_window_text(h_search, &v.query);
        set_window_text(h_ext, &v.ext);
        let grp_idx = match v.ext_group.as_str() {
            "docs" => 1,
            "text" => 2,
            "image" => 3,
            "archive" => 4,
            _ => 0,
        };
        SendMessageW(h_flt, CB_SETCURSEL, grp_idx, 0);
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.opt_name_only = v.name_only;
                st.opt_regex = v.regex_mode;
            }
        });
        InvalidateRect(h_name, null(), 1);
        InvalidateRect(h_re, null(), 1);
        let sort_idx = match v.sort_by.as_str() {
            "mtime" => 1,
            "size" => 2,
            "name" => 3,
            _ => 0,
        };
        SendMessageW(h_sort, CB_SETCURSEL, sort_idx, 0);
        perform_search();
    }

    unsafe fn show_issue_files_report() {
        let report = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let items = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.list_issue_files(100).ok())
                .unwrap_or_default();
            if items.is_empty() {
                return Some((
                    st.hwnd_preview,
                    st.hwnd_match_counter,
                    "当前索引库无跳过或异常文件，全部已跟踪文档均正常可检索。".to_string(),
                ));
            }
            let mut out = format!(
                "=== 跳过 / 异常文件诊断清单（最近 {} 条）===\r\n\r\n",
                items.len()
            );
            for item in &items {
                let tag = if item.status == 2 { "错误" } else { "跳过" };
                out.push_str(&format!(
                    "[{tag} / {}] {}\r\n  原因：{}\r\n",
                    item.error_kind, item.path, item.error_msg
                ));
            }
            Some((st.hwnd_preview, st.hwnd_match_counter, out))
        });
        if let Some((hp, hc, txt)) = report {
            set_window_text(hp, &txt);
            set_window_text(hc, "当前显示：跳过 / 异常文件诊断明细");
        }
    }

    unsafe fn get_window_text(hwnd: HWND) -> String {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }

    unsafe fn set_window_text(hwnd: HWND, text: &str) {
        let wide = to_wide(text);
        SetWindowTextW(hwnd, wide.as_ptr());
    }

    unsafe fn build_current_filter(st: &AppState) -> SearchFilter {
        let ext_group = match SendMessageW(st.hwnd_filter, CB_GETCURSEL, 0, 0) {
            1 => Some("docs".to_string()),
            2 => Some("text".to_string()),
            3 => Some("image".to_string()),
            4 => Some("archive".to_string()),
            _ => None,
        };
        let min_mtime = {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            match SendMessageW(st.hwnd_date, CB_GETCURSEL, 0, 0) {
                1 => Some((now - 86_400.0).max(0.0)),
                2 => Some((now - 7.0 * 86_400.0).max(0.0)),
                3 => Some((now - 30.0 * 86_400.0).max(0.0)),
                4 => Some((now - 365.0 * 86_400.0).max(0.0)),
                _ => None,
            }
        };
        let ext_raw = get_window_text(st.hwnd_ext_edit);
        let ext = if ext_raw.trim().is_empty() {
            None
        } else {
            Some(ext_raw.trim().to_string())
        };
        let name_only = st.opt_name_only;
        let regex_mode = st.opt_regex;
        let semantic_rerank = st.opt_semantic;
        let sort_by = match SendMessageW(st.hwnd_sort, CB_GETCURSEL, 0, 0) {
            1 => SortOrder::MtimeDesc,
            2 => SortOrder::SizeDesc,
            3 => SortOrder::NameAsc,
            _ => SortOrder::Relevance,
        };
        SearchFilter {
            ext_group,
            ext,
            min_mtime,
            name_only,
            regex_mode,
            semantic_rerank,
            sort_by,
            ..SearchFilter::default()
        }
    }

    unsafe fn update_status_bar() {
        STATE.with(|cell| {
            let borrow = cell.borrow();
            let Some(st) = borrow.as_ref() else {
                return;
            };
            let (indexed, roots_cnt) = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.status().ok())
                .map(|s| (s.indexed, s.roots.len()))
                .unwrap_or((0, 0));
            let en = st.lang.is_en();
            let watch_state = match (en, st.paused) {
                (true, true) => "Paused",
                (true, false) => "Watching",
                (false, true) => "监控已暂停",
                (false, false) => "实时监控中",
            };
            let scan_flag = match (en, st.scanning) {
                (true, true) => " · Updating...",
                (false, true) => " · 更新中...",
                _ => "",
            };
            let pwr = query_power_state();
            let pwr_flag = match (en, pwr.on_battery) {
                (true, true) => " · Battery Saver",
                (false, true) => " · 省电模式",
                _ => "",
            };
            let mut adv_tag = String::new();
            if st.opt_regex {
                adv_tag.push_str(if en { " · [Regex]" } else { " · [正则]" });
            }
            if st.opt_semantic {
                adv_tag.push_str(if en { " · [Semantic]" } else { " · [语义]" });
            }
            let _ = (&st.api_addr, roots_cnt);
            let msg = if en {
                format!(
                    "{} docs indexed · {} matches ({:.1} ms) · {}{}{}{}",
                    indexed,
                    st.total_hits,
                    st.last_query_ms,
                    watch_state,
                    scan_flag,
                    pwr_flag,
                    adv_tag
                )
            } else {
                format!(
                    "已收录 {} 份文档 · 找到 {} 条结果（{:.1} ms）· {}{}{}{}",
                    indexed,
                    st.total_hits,
                    st.last_query_ms,
                    watch_state,
                    scan_flag,
                    pwr_flag,
                    adv_tag
                )
            };
            set_window_text(st.hwnd_status, &msg);
        });
    }

    unsafe fn perform_search() {
        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            let q = get_window_text(st.hwnd_search);
            if q.trim().is_empty() {
                st.hits.clear();
                st.highlight_terms.clear();
                st.match_ranges.clear();
                st.current_match_idx = 0;
                st.total_hits = 0;
                st.last_query_ms = 0.0;
                SendMessageW(st.hwnd_list, LVM_SETITEMCOUNT, 0, 0);
                set_window_text(
                    st.hwnd_match_counter,
                    "选中结果查看高亮预览（支持 F3 / Shift+F3 逐处跳转）",
                );
                return;
            }

            let filter = build_current_filter(st);
            if filter.regex_mode {
                st.active_regex = Some(q.trim().to_string());
                st.highlight_terms.clear();
            } else {
                let mods = extract_inline_modifiers(&q);
                st.active_regex = mods.regex_pattern;
                st.highlight_terms = compile_query(&mods.residual_query)
                    .map(|c| c.highlight_terms)
                    .unwrap_or_default();
            }

            let t0 = Instant::now();
            let res = st.store.lock().ok().map(|mut g| {
                let r = g.search_filtered(&q, 200.min(MAX_GUI_HITS), 0, &filter);
                if r.is_ok() {
                    let _ = g.record_query_history(&q);
                }
                r
            });
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;

            match res {
                Some(Ok(sr)) => {
                    st.total_hits = sr.total;
                    st.hits = sr.hits;
                    SendMessageW(st.hwnd_list, LVM_SETITEMCOUNT, st.hits.len(), 0);
                }
                Some(Err(err)) => {
                    st.hits.clear();
                    st.total_hits = 0;
                    SendMessageW(st.hwnd_list, LVM_SETITEMCOUNT, 0, 0);
                    set_window_text(st.hwnd_preview, &format!("查询提示: {err}"));
                }
                None => {}
            }
        });
        update_status_bar();
    }

    unsafe fn show_preview_for_index(idx: usize) {
        let info = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let hit = st.hits.get(idx)?.clone();
            Some((
                hit,
                st.highlight_terms.clone(),
                st.active_regex.clone(),
                st.hwnd_preview,
                st.hwnd_match_counter,
                st.rich_edit_loaded,
            ))
        });
        let Some((hit, terms, active_regex, hwnd_preview, hwnd_counter, rich_edit_loaded)) = info
        else {
            return;
        };

        let preview_text = load_preview_text(&hit.path, &hit.snippet);
        let char_cnt = preview_text.chars().count();
        let line_cnt = preview_text.lines().count().max(1);
        let normalized = preview_text.replace("\r\n", "\n").replace('\n', "\r\n");
        let meta_line = match (hit.width, hit.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                let exif_part = hit
                    .taken_at
                    .as_deref()
                    .map(|t| format!(" | 拍摄: {t}"))
                    .unwrap_or_default();
                format!(
                    "文件：{}  [图片 {}x{}{} | {} | {} | OCR {} 字]\r\n\r\n",
                    hit.path,
                    w,
                    h,
                    exif_part,
                    format_size(hit.size),
                    format_unix_mtime(hit.mtime),
                    char_cnt
                )
            }
            _ => format!(
                "文件：{}  [{} | {} | {} 行 · {} 字]\r\n\r\n",
                hit.path,
                format_size(hit.size),
                format_unix_mtime(hit.mtime),
                line_cnt,
                char_cnt
            ),
        };
        let full = format!("{meta_line}{normalized}");
        set_window_text(hwnd_preview, &full);
        update_visual_thumbnail(&hit.path);

        let ranges = if rich_edit_loaded && (!terms.is_empty() || active_regex.is_some()) {
            highlight_terms_in_richedit(hwnd_preview, &full, &terms, active_regex.as_deref())
        } else {
            Vec::new()
        };

        let total = ranges.len();
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.match_ranges = ranges;
                st.current_match_idx = 0;
            }
        });

        if total > 0 {
            set_window_text(hwnd_counter, &format!("当前文档命中：第 1 / {total} 处"));
        } else {
            set_window_text(
                hwnd_counter,
                "当前文档未定位到明文高亮片段（可能仅文件名命中）",
            );
        }
    }

    unsafe fn highlight_terms_in_richedit(
        hwnd_preview: HWND,
        full_text: &str,
        terms: &[String],
        regex_pattern: Option<&str>,
    ) -> Vec<(isize, isize)> {
        let clean = full_text.replace("\r\n", "\n");
        let low_clean = clean.to_lowercase();

        let dark_mode = STATE.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|st| st.dark_mode))
                .unwrap_or(false)
        });
        let mut cf: CharFormat2W = zeroed();
        cf.cb_size = size_of::<CharFormat2W>() as u32;
        cf.dw_mask = CFM_BACKCOLOR | CFM_BOLD | CFM_COLOR;
        cf.dw_effects = CFE_BOLD;
        if dark_mode {
            cf.cr_back_color = 0x000E_4D85; // Rich warm amber glow in dark mode
            cf.cr_text_color = 0x00FF_FFFF;
        } else {
            cf.cr_back_color = 0x008A_F0FE; // Refined warm highlight (#FEF08A)
            cf.cr_text_color = CLR_LIGHT_TEXT;
        }

        let mut ranges: Vec<(isize, isize)> = Vec::new();
        if let Some(pat) = regex_pattern {
            if let Ok(re) = RegexBuilder::new(pat)
                .case_insensitive(true)
                .size_limit(4 * 1024 * 1024)
                .build()
            {
                for m in re.find_iter(&clean).take(120) {
                    if m.start() < m.end() {
                        let u16_start = clean[..m.start()].encode_utf16().count() as isize;
                        let u16_end = clean[..m.end()].encode_utf16().count() as isize;
                        ranges.push((u16_start, u16_end));
                    }
                }
            }
        }
        for term in terms {
            let needle = term.trim_end_matches('*').to_lowercase();
            if needle.is_empty() {
                continue;
            }
            let mut search_from = 0usize;
            while let Some(rel) = low_clean[search_from..].find(&needle) {
                let byte_start = search_from + rel;
                let byte_end = byte_start + needle.len();
                let u16_start = low_clean[..byte_start].encode_utf16().count() as isize;
                let u16_end = low_clean[..byte_end].encode_utf16().count() as isize;
                ranges.push((u16_start, u16_end));
                if ranges.len() >= 120 {
                    break;
                }
                search_from = byte_end;
            }
            if ranges.len() >= 120 {
                break;
            }
        }
        ranges.sort_unstable();
        ranges.dedup();

        for &(s, e) in &ranges {
            SendMessageW(hwnd_preview, EM_SETSEL, s as usize, e);
            SendMessageW(
                hwnd_preview,
                EM_SETCHARFORMAT,
                SCF_SELECTION,
                &cf as *const _ as isize,
            );
        }
        if let Some(&(s, e)) = ranges.first() {
            SendMessageW(hwnd_preview, EM_SETSEL, s as usize, e);
            SendMessageW(hwnd_preview, EM_SCROLLCARET, 0, 0);
        }
        ranges
    }

    unsafe fn jump_preview_match(forward: bool) {
        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            let total = st.match_ranges.len();
            if total == 0 {
                return;
            }
            if forward {
                st.current_match_idx = (st.current_match_idx + 1) % total;
            } else {
                st.current_match_idx = (st.current_match_idx + total - 1) % total;
            }
            let (s, e) = st.match_ranges[st.current_match_idx];
            SendMessageW(st.hwnd_preview, EM_SETSEL, s as usize, e);
            SendMessageW(st.hwnd_preview, EM_SCROLLCARET, 0, 0);
            set_window_text(
                st.hwnd_match_counter,
                &format!(
                    "当前文档命中：第 {} / {} 处",
                    st.current_match_idx + 1,
                    total
                ),
            );
        });
    }

    const SYNTAX_TEMPLATES: &[(&str, &str)] = &[
        ("按后缀过滤 (ext:pdf,ofd)", "ext:pdf,ofd "),
        ("按目录路径过滤 (path:)", "path:"),
        ("近 7 天修改 (mtime:7d)", "mtime:7d "),
        ("按文件大小过滤 (size:>1mb)", "size:>1mb "),
        ("仅搜文件名/拼音 (name:)", "name:"),
        ("正则匹配模板 (/HT-\\d{4}/)", "/HT-\\d{4}/ "),
    ];

    unsafe fn show_more_menu(hwnd: HWND) {
        let state_flags = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|st| {
                    (
                        st.lang.is_en(),
                        st.dark_mode,
                        st.paused,
                        st.opt_regex,
                        st.opt_semantic,
                        st.hwnd_btn_more,
                    )
                })
                .unwrap_or((false, false, false, false, false, null_mut()))
        });
        let (en, dark, paused, regex_on, sem_on, h_btn) = state_flags;
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_HISTORY,
            to_wide(if en {
                "Search History..."
            } else {
                "搜索历史..."
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_VIEWS,
            to_wide(if en {
                "Saved Views..."
            } else {
                "常用收藏..."
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_THEME,
            to_wide(match (en, dark) {
                (true, true) => "Switch to Light Theme",
                (true, false) => "Switch to Dark Theme",
                (false, true) => "切换为浅色主题",
                (false, false) => "切换为深色主题",
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_LANG,
            to_wide(if en {
                "切换为中文 (Chinese)"
            } else {
                "Switch to English"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_PAUSE,
            to_wide(match (en, paused) {
                (true, true) => "Resume Auto-Watch",
                (true, false) => "Pause Auto-Watch",
                (false, true) => "恢复后台自动监控",
                (false, false) => "暂停后台自动监控",
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_EXPORT_CSV,
            to_wide(if en {
                "Export Results to CSV"
            } else {
                "导出当前结果为 CSV"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_ISSUES,
            to_wide(if en {
                "View Skipped / Issue Files"
            } else {
                "查看跳过 / 异常文件"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING | if regex_on { MF_CHECKED_VAL } else { 0 },
            ID_CHK_REGEX,
            to_wide(if en {
                "Advanced: Regex Mode"
            } else {
                "高级：正则表达式搜索"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | if sem_on { MF_CHECKED_VAL } else { 0 },
            ID_CHK_SEMANTIC,
            to_wide(if en {
                "Advanced: Local Semantic Rerank"
            } else {
                "高级：本地语义重排"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_SYNTAX,
            to_wide(if en {
                "Advanced: Insert Query Syntax..."
            } else {
                "高级：插入筛选语法模板..."
            })
            .as_ptr(),
        );

        let mut rc: RECT = zeroed();
        let (px, py) = if !h_btn.is_null() && GetWindowRect(h_btn, &mut rc) != 0 {
            (rc.left, rc.bottom + 2)
        } else {
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            (pt.x, pt.y)
        };
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, px, py, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn select_category_tab(idx: usize) {
        let handles = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.active_tab = idx.min(4);
            Some((st.hwnd_filter, st.hwnd_tabs))
        });
        if let Some((h_flt, tabs)) = handles {
            SendMessageW(h_flt, CB_SETCURSEL, idx.min(4), 0);
            for t in tabs {
                if !t.is_null() {
                    InvalidateRect(t, null(), 1);
                }
            }
            perform_search();
        }
    }

    unsafe fn show_syntax_menu(hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, (label, _)) in SYNTAX_TEMPLATES.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, ID_SYNTAX_BASE + i, to_wide(label).as_ptr());
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn insert_syntax_template(idx: usize) {
        let Some(&(_, snippet)) = SYNTAX_TEMPLATES.get(idx) else {
            return;
        };
        STATE.with(|c| {
            if let Some(st) = c.borrow().as_ref() {
                let mut cur = get_window_text(st.hwnd_search);
                if !cur.is_empty() && !cur.ends_with(' ') {
                    cur.push(' ');
                }
                cur.push_str(snippet);
                set_window_text(st.hwnd_search, &cur);
                let len = cur.encode_utf16().count();
                SetFocus(st.hwnd_search);
                SendMessageW(st.hwnd_search, EM_SETSEL, len, len as isize);
            }
        });
    }

    unsafe fn copy_preview_all_to_clipboard(hwnd: HWND) {
        let txt_opt = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|st| get_window_text(st.hwnd_preview))
        });
        if let Some(txt) = txt_opt {
            if !txt.trim().is_empty() {
                copy_text_to_clipboard(hwnd, &txt);
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        set_window_text(st.hwnd_status, "已复制当前预览全文到剪贴板");
                    }
                });
            }
        }
    }

    unsafe fn show_history_menu(hwnd: HWND) {
        let items = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return Vec::new();
            };
            let list = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.recent_queries(15).ok())
                .unwrap_or_default();
            st.history_items = list.clone();
            list
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if items.is_empty() {
            AppendMenuW(menu, MF_STRING, 0, to_wide("（暂无搜索历史）").as_ptr());
        } else {
            for (i, q) in items.iter().enumerate() {
                AppendMenuW(menu, MF_STRING, ID_HISTORY_BASE + i, to_wide(q).as_ptr());
            }
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn export_hits_to_csv(hwnd: HWND) {
        let out_info = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            if st.hits.is_empty() {
                return Some(Err("当前没有可导出的检索结果。".to_string()));
            }
            let db_dir = st
                .store
                .lock()
                .ok()
                .map(|g| {
                    Path::new(g.db_path())
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from("."))
                })
                .unwrap_or_else(|| PathBuf::from("."));
            let out_path = db_dir.join("docsift-results.csv");
            let mut csv = String::from("\u{FEFF}path,size_bytes,modified,score,snippet\r\n");
            for h in &st.hits {
                let esc =
                    |s: &str| format!("\"{}\"", s.replace('"', "\"\"").replace(['\r', '\n'], " "));
                csv.push_str(&format!(
                    "{},{},{},{:.4},{}\r\n",
                    esc(&h.path),
                    h.size,
                    esc(&format_unix_mtime(h.mtime)),
                    h.score,
                    esc(&h.snippet)
                ));
            }
            match fs::write(&out_path, csv) {
                Ok(()) => Some(Ok(format!(
                    "已导出 {} 条结果至：\n{}",
                    st.hits.len(),
                    out_path.display()
                ))),
                Err(e) => Some(Err(format!("导出 CSV 失败：{e}"))),
            }
        });

        match out_info {
            Some(Ok(msg)) => {
                MessageBoxW(
                    hwnd,
                    to_wide(&msg).as_ptr(),
                    to_wide("导出成功").as_ptr(),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            Some(Err(msg)) => {
                MessageBoxW(
                    hwnd,
                    to_wide(&msg).as_ptr(),
                    to_wide("导出提示").as_ptr(),
                    MB_OK | MB_ICONWARNING,
                );
            }
            None => {}
        }
    }

    fn format_with_line_numbers(text: &str) -> String {
        let mut out = String::with_capacity(text.len() + text.len() / 16);
        for (idx, line) in text.lines().enumerate() {
            out.push_str(&format!("{:>4} | {line}\n", idx + 1));
        }
        out
    }

    fn load_preview_text(path: &str, fallback_snippet: &str) -> String {
        if let Some((archive, _)) = path.split_once("!/") {
            return format!("[压缩包内文件: {archive}]\n\n命中片段：\n{fallback_snippet}");
        }
        let p = Path::new(path);
        match route_extractor(p) {
            Some(ExtractorKind::Text) => extract_text_file(p, PREVIEW_MAX_BYTES)
                .map(|r| format_with_line_numbers(&r.text))
                .unwrap_or_else(|_| fallback_snippet.to_string()),
            Some(ExtractorKind::Office | ExtractorKind::Pdf | ExtractorKind::Image) => {
                if let Some(exe) = worker_exe_for_gui() {
                    if let Ok(resp) =
                        run_subprocess_extract(&exe, p, PREVIEW_MAX_BYTES, DEFAULT_SUBPROC_TIMEOUT)
                    {
                        if resp.ok {
                            return resp.text;
                        }
                    }
                }
                fallback_snippet.to_string()
            }
            _ => fallback_snippet.to_string(),
        }
    }

    unsafe fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
        let wide = to_wide(text);
        let bytes = wide.len() * size_of::<u16>();
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_UNICODETEXT_VAL, hmem);
            }
        }
        CloseClipboard();
    }

    unsafe fn selected_hit_indices(hwnd_list: HWND) -> Vec<usize> {
        let mut indices = Vec::new();
        let mut cur: isize = -1;
        loop {
            let next = SendMessageW(hwnd_list, 0x100C, cur as usize, 2); // LVM_GETNEXTITEM, LVNI_SELECTED
            if next < 0 {
                break;
            }
            indices.push(next as usize);
            cur = next;
            if indices.len() >= 5000 {
                break;
            }
        }
        indices
    }

    unsafe fn copy_selected_path_to_clipboard(hwnd: HWND) {
        let joined_opt = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let idxs = selected_hit_indices(st.hwnd_list);
            let paths: Vec<String> = idxs
                .into_iter()
                .filter_map(|i| st.hits.get(i).map(|h| h.path.clone()))
                .collect();
            if paths.is_empty() {
                None
            } else {
                Some(paths.join("\r\n"))
            }
        });
        if let Some(joined) = joined_opt {
            copy_text_to_clipboard(hwnd, &joined);
        }
    }

    unsafe fn batch_archive_selected_files(hwnd: HWND) {
        let paths: Vec<String> = STATE.with(|cell| {
            let borrow = cell.borrow();
            let Some(st) = borrow.as_ref() else {
                return Vec::new();
            };
            selected_hit_indices(st.hwnd_list)
                .into_iter()
                .filter_map(|i| st.hits.get(i).map(|h| h.path.clone()))
                .collect()
        });
        if paths.is_empty() {
            return;
        }
        let Some(dest_str) = browse_folder(hwnd) else {
            return;
        };
        let dest_dir = PathBuf::from(&dest_str);
        let mut copied = 0usize;
        let mut skipped = 0usize;
        for raw in &paths {
            let real = raw.split_once("!/").map(|(a, _)| a).unwrap_or(raw);
            let src = Path::new(real);
            let Some(fname) = src.file_name().and_then(|n| n.to_str()) else {
                skipped += 1;
                continue;
            };
            let mut target = dest_dir.join(fname);
            if target.exists() {
                let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
                let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("");
                for n in 2..1000 {
                    let cand_name = if ext.is_empty() {
                        format!("{stem} ({n})")
                    } else {
                        format!("{stem} ({n}).{ext}")
                    };
                    let cand = dest_dir.join(cand_name);
                    if !cand.exists() {
                        target = cand;
                        break;
                    }
                }
            }
            if fs::copy(src, &target).is_ok() {
                copied += 1;
            } else {
                skipped += 1;
            }
        }
        let msg = format!(
            "已批量归档拷贝 {copied} 个文件到：\n{dest_str}{}",
            if skipped > 0 {
                format!("\n（跳过 {skipped} 个不可读或虚拟路径项）")
            } else {
                String::new()
            }
        );
        MessageBoxW(
            hwnd,
            to_wide(&msg).as_ptr(),
            to_wide("批量归档完成").as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }

    unsafe fn copy_selected_snippet_to_clipboard(hwnd: HWND) {
        let snip_opt = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let idx = SendMessageW(st.hwnd_list, 0x100C, usize::MAX, 2);
            if idx < 0 {
                return None;
            }
            st.hits.get(idx as usize).map(|h| h.snippet.clone())
        });
        if let Some(snip) = snip_opt {
            copy_text_to_clipboard(hwnd, &snip);
        }
    }

    unsafe fn open_selected_in_vscode() {
        let path_opt = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let idx = SendMessageW(st.hwnd_list, 0x100C, usize::MAX, 2);
            if idx < 0 {
                return None;
            }
            st.hits.get(idx as usize).map(|h| h.path.clone())
        });
        let Some(raw) = path_opt else {
            return;
        };
        let real = raw.split_once("!/").map(|(a, _)| a).unwrap_or(&raw);
        let _ = std::process::Command::new("cmd")
            .args(["/C", "code", real])
            .spawn();
    }

    unsafe fn show_list_context_menu(hwnd: HWND) {
        let sel_count = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|st| selected_hit_indices(st.hwnd_list).len())
                .unwrap_or(0)
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_FILE,
            to_wide("打开文件 (Enter)").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_DIR,
            to_wide("在资源管理器中定位").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_VSCODE,
            to_wide("用 VS Code 打开").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let copy_path_lbl = if sel_count > 1 {
            format!("批量复制选中路径 ({sel_count} 项)")
        } else {
            "复制完整路径".to_string()
        };
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_COPY_PATH,
            to_wide(&copy_path_lbl).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_COPY_SNIPPET,
            to_wide("复制命中片段").as_ptr(),
        );
        let archive_lbl = if sel_count > 1 {
            format!("批量归档拷贝到目录... ({sel_count} 项)")
        } else {
            "归档拷贝到目录...".to_string()
        };
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_BATCH_ARCHIVE,
            to_wide(&archive_lbl).as_ptr(),
        );
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn open_selected_hit(reveal_in_explorer: bool) {
        let path_opt = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let idx = SendMessageW(st.hwnd_list, 0x100C, usize::MAX, 2);
            if idx < 0 {
                return None;
            }
            st.hits.get(idx as usize).map(|h| h.path.clone())
        });
        let Some(raw_path) = path_opt else {
            return;
        };
        let target = raw_path
            .split_once("!/")
            .map(|(arc, _)| arc)
            .unwrap_or(&raw_path);

        if reveal_in_explorer {
            let verb = to_wide("open");
            let exe = to_wide("explorer.exe");
            let args = to_wide(&format!("/select,\"{target}\""));
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                exe.as_ptr(),
                args.as_ptr(),
                null(),
                SW_SHOW,
            );
        } else {
            let verb = to_wide("open");
            let file = to_wide(target);
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOW,
            );
        }
    }

    unsafe fn browse_folder(owner: HWND) -> Option<String> {
        let title = to_wide("选择要建立本地索引的资料目录（推荐仅选择文档/工作目录以护盘）");
        let mut bi: BROWSEINFOW = zeroed();
        bi.hwndOwner = owner;
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl as _);
        if ok == 0 {
            return None;
        }
        let len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let folder = String::from_utf16_lossy(&path_buf[..len]);
        if folder.is_empty() {
            None
        } else {
            Some(folder)
        }
    }

    unsafe fn open_settings_window(owner: HWND) {
        let existing = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .and_then(|s| s.settings_dlg.as_ref().map(|d| d.hwnd))
        });
        if let Some(h) = existing {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
            return;
        }

        let hinstance = GetModuleHandleW(null());
        let cls = to_wide("DocSiftSettingsWindow");
        let title = to_wide("DocSift 目录与排除规则设置");
        let dlg = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            610,
            595,
            owner,
            null_mut(),
            hinstance,
            null(),
        );
        if dlg.is_null() {
            return;
        }

        let font = STATE.with(|c| c.borrow().as_ref().map(|s| s.font).unwrap_or(null_mut()));
        let static_cls = to_wide("STATIC");
        let list_cls = to_wide("LISTBOX");
        let btn_cls = to_wide("BUTTON");
        let edit_cls = to_wide("EDIT");

        let mk_label = |text: &str, x: i32, y: i32, w: i32, h: i32| -> HWND {
            let hw = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE,
                x,
                y,
                w,
                h,
                dlg,
                null_mut(),
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font as usize, 1);
            hw
        };

        mk_label("已配置索引目录（默认白名单护盘模式）：", 16, 14, 420, 22);
        let roots_list = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            list_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_TABSTOP | LBS_NOTIFY as u32,
            16,
            38,
            440,
            110,
            dlg,
            ID_SET_ROOTS_LIST as _,
            hinstance,
            null(),
        );
        let btn_add = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("添加目录").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            468,
            38,
            110,
            30,
            dlg,
            ID_SET_BTN_ADD_ROOT as _,
            hinstance,
            null(),
        );
        let btn_del = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("移除选中").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            468,
            76,
            110,
            30,
            dlg,
            ID_SET_BTN_DEL_ROOT as _,
            hinstance,
            null(),
        );

        mk_label("格式索引开关（落盘至 SQLite）：", 16, 160, 420, 22);
        let mk_chk = |text: &str, id: usize, x: i32, y: i32, w: i32| -> HWND {
            let hw = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                x,
                y,
                w,
                24,
                dlg,
                id as _,
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font as usize, 1);
            hw
        };

        let chk_text = mk_chk("纯文本/代码", ID_SET_CHK_TEXT, 16, 186, 118);
        let chk_office = mk_chk("Office/WPS/OFD/XMind", ID_SET_CHK_OFFICE, 138, 186, 195);
        let chk_pdf = mk_chk("PDF(含扫描OCR)", ID_SET_CHK_PDF, 338, 186, 140);
        let chk_archive = mk_chk("压缩包", ID_SET_CHK_ARCHIVE, 484, 186, 94);
        let chk_ocr = mk_chk("图片离线 OCR (WinRT)", ID_SET_CHK_OCR, 16, 214, 195);
        let chk_batt_defer = mk_chk(
            "笔记本电池省电（后台延后 OCR 与 >4MB 大文件）",
            ID_SET_CHK_BATT_DEFER,
            218,
            214,
            360,
        );

        mk_label(
            "自定义排除目录名（逗号分隔，也支持目录内 .docsiftignore）：",
            16,
            248,
            550,
            22,
        );
        let edit_excl_dirs = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            16,
            272,
            562,
            26,
            dlg,
            ID_SET_EXCL_DIRS as _,
            hinstance,
            null(),
        );

        mk_label(
            "自定义排除扩展名（逗号分隔，例如 .tmp,.bak,.log）：",
            16,
            306,
            550,
            22,
        );
        let edit_excl_exts = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            16,
            330,
            562,
            26,
            dlg,
            ID_SET_EXCL_EXTS as _,
            hinstance,
            null(),
        );

        mk_label(
            "可选本地语义重排地址（仅限 127.0.0.1，如 http://127.0.0.1:11434，留空关闭）：",
            16,
            368,
            560,
            22,
        );
        let edit_sem_endpoint = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            16,
            392,
            310,
            26,
            dlg,
            ID_SET_SEM_ENDPOINT as _,
            hinstance,
            null(),
        );
        mk_label("模型：", 334, 396, 44, 22);
        let edit_sem_model = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            378,
            392,
            110,
            26,
            dlg,
            ID_SET_SEM_MODEL as _,
            hinstance,
            null(),
        );
        let btn_test_sem = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("测试连接").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            494,
            392,
            84,
            26,
            dlg,
            ID_SET_BTN_TEST_SEM as _,
            hinstance,
            null(),
        );

        let btn_save = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("保存并生效").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            16,
            496,
            120,
            34,
            dlg,
            ID_SET_BTN_SAVE as _,
            hinstance,
            null(),
        );
        let btn_export = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("导出 JSON 配置").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            148,
            496,
            130,
            34,
            dlg,
            ID_SET_BTN_EXPORT as _,
            hinstance,
            null(),
        );
        let btn_optimize = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("优化索引库").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            290,
            496,
            116,
            34,
            dlg,
            ID_SET_BTN_OPTIMIZE as _,
            hinstance,
            null(),
        );
        let btn_reset = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("一键清库").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            468,
            496,
            110,
            34,
            dlg,
            ID_SET_BTN_RESET as _,
            hinstance,
            null(),
        );

        for c in [
            roots_list,
            btn_add,
            btn_del,
            edit_excl_dirs,
            edit_excl_exts,
            edit_sem_endpoint,
            edit_sem_model,
            btn_test_sem,
            btn_save,
            btn_export,
            btn_optimize,
            btn_reset,
        ] {
            SendMessageW(c, WM_SETFONT, font as usize, 1);
        }

        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.settings_dlg = Some(SettingsCtrls {
                    hwnd: dlg,
                    roots_list,
                    chk_text,
                    chk_office,
                    chk_pdf,
                    chk_archive,
                    chk_ocr,
                    chk_batt_defer,
                    edit_excl_dirs,
                    edit_excl_exts,
                    edit_sem_endpoint,
                    edit_sem_model,
                    root_paths: Vec::new(),
                });
            }
        });
        refresh_settings_dialog();
    }

    unsafe fn refresh_settings_dialog() {
        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            let Some(ref mut dlg) = st.settings_dlg else {
                return;
            };
            let Ok(g) = st.store.lock() else {
                return;
            };
            SendMessageW(dlg.roots_list, LB_RESETCONTENT, 0, 0);
            dlg.root_paths = g
                .roots()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            for p in &dlg.root_paths {
                let w = to_wide(p);
                SendMessageW(dlg.roots_list, LB_ADDSTRING, 0, w.as_ptr() as isize);
            }

            let fmts = g.enabled_formats();
            SendMessageW(dlg.chk_text, BM_SETCHECK, usize::from(fmts.text), 0);
            SendMessageW(dlg.chk_office, BM_SETCHECK, usize::from(fmts.office), 0);
            SendMessageW(dlg.chk_pdf, BM_SETCHECK, usize::from(fmts.pdf), 0);
            SendMessageW(dlg.chk_archive, BM_SETCHECK, usize::from(fmts.archive), 0);
            SendMessageW(dlg.chk_ocr, BM_SETCHECK, usize::from(fmts.image_ocr), 0);
            SendMessageW(
                dlg.chk_batt_defer,
                BM_SETCHECK,
                usize::from(g.defer_heavy_on_battery()),
                0,
            );

            if let Ok((dirs, exts)) = g.list_exclusions() {
                set_window_text(dlg.edit_excl_dirs, &dirs.join(", "));
                set_window_text(dlg.edit_excl_exts, &exts.join(", "));
            }
            if let Some(sem) = g.semantic_config() {
                set_window_text(dlg.edit_sem_endpoint, &sem.endpoint);
                set_window_text(dlg.edit_sem_model, &sem.model);
            } else {
                set_window_text(dlg.edit_sem_endpoint, "");
                set_window_text(dlg.edit_sem_model, "bge-m3");
            }
        });
    }

    unsafe fn save_settings_from_dialog() {
        let saved = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return false;
            };
            let Some(ref dlg) = st.settings_dlg else {
                return false;
            };
            let chk = |hw: HWND| -> &'static str {
                if SendMessageW(hw, BM_GETCHECK, 0, 0) as usize == BST_CHECKED_VAL {
                    "true"
                } else {
                    "false"
                }
            };
            let dirs_raw = get_window_text(dlg.edit_excl_dirs);
            let exts_raw = get_window_text(dlg.edit_excl_exts);
            let sem_ep = get_window_text(dlg.edit_sem_endpoint);
            let sem_mdl = get_window_text(dlg.edit_sem_model);
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("enable_text", chk(dlg.chk_text));
                let _ = g.set_setting("enable_office", chk(dlg.chk_office));
                let _ = g.set_setting("enable_pdf", chk(dlg.chk_pdf));
                let _ = g.set_setting("enable_archive", chk(dlg.chk_archive));
                let _ = g.set_setting("enable_image_ocr", chk(dlg.chk_ocr));
                let _ = g.set_setting("power.defer_heavy_on_battery", chk(dlg.chk_batt_defer));
                let _ = g.set_semantic_config(&sem_ep, &sem_mdl);

                if let Ok((old_dirs, old_exts)) = g.list_exclusions() {
                    for d in old_dirs {
                        let _ = g.remove_exclusion("dir", &d);
                    }
                    for e in old_exts {
                        let _ = g.remove_exclusion("ext", &e);
                    }
                }
                for d in dirs_raw
                    .split([',', ';', '，'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let _ = g.add_exclusion("dir", d);
                }
                for e in exts_raw
                    .split([',', ';', '，'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let _ = g.add_exclusion("ext", e);
                }
            }
            true
        });

        if saved {
            trigger_background_scan();
        }
    }

    unsafe extern "system" fn settings_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                match id {
                    ID_SET_BTN_ADD_ROOT => {
                        if let Some(folder) = browse_folder(hwnd) {
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow_mut().as_mut() {
                                    if let Ok(mut g) = st.store.lock() {
                                        let _ = g.add_root(&folder);
                                    }
                                    st.watcher = WatchHandle::start(
                                        Arc::clone(&st.store),
                                        WatchConfig::default(),
                                    )
                                    .ok();
                                }
                            });
                            refresh_settings_dialog();
                            trigger_background_scan();
                        }
                    }
                    ID_SET_BTN_DEL_ROOT => {
                        let removed_any = STATE.with(|cell| {
                            let mut borrow = cell.borrow_mut();
                            let Some(st) = borrow.as_mut() else {
                                return false;
                            };
                            let Some(ref dlg) = st.settings_dlg else {
                                return false;
                            };
                            let idx = SendMessageW(dlg.roots_list, LB_GETCURSEL, 0, 0);
                            if idx < 0 {
                                return false;
                            }
                            let Some(path) = dlg.root_paths.get(idx as usize).cloned() else {
                                return false;
                            };
                            if let Ok(mut g) = st.store.lock() {
                                let _ = g.remove_root(&path);
                            }
                            st.watcher =
                                WatchHandle::start(Arc::clone(&st.store), WatchConfig::default())
                                    .ok();
                            true
                        });
                        if removed_any {
                            refresh_settings_dialog();
                            perform_search();
                        }
                    }
                    ID_SET_BTN_TEST_SEM => {
                        let ep = STATE.with(|c| {
                            c.borrow()
                                .as_ref()
                                .and_then(|s| s.settings_dlg.as_ref())
                                .map(|d| get_window_text(d.edit_sem_endpoint))
                                .unwrap_or_default()
                        });
                        let (title, body, icon) =
                            match docsift::rerank::parse_loopback_endpoint(&ep) {
                                Ok((_, addr, _)) => {
                                    match std::net::TcpStream::connect_timeout(
                                        &addr,
                                        std::time::Duration::from_secs(2),
                                    ) {
                                        Ok(_) => (
                                            "连接成功",
                                            format!("已成功连接到本机回环语义服务：{addr}"),
                                            MB_OK | MB_ICONINFORMATION,
                                        ),
                                        Err(e) => (
                                            "连接失败",
                                            format!("地址合法但本机服务未启动（{addr}）：\n{e}"),
                                            MB_OK | MB_ICONWARNING,
                                        ),
                                    }
                                }
                                Err(msg) => (
                                    "地址校验未通过",
                                    format!("{msg}\n\n示例：http://127.0.0.1:11434"),
                                    MB_OK | MB_ICONWARNING,
                                ),
                            };
                        MessageBoxW(hwnd, to_wide(&body).as_ptr(), to_wide(title).as_ptr(), icon);
                    }
                    ID_SET_BTN_SAVE => {
                        save_settings_from_dialog();
                        MessageBoxW(
                            hwnd,
                            to_wide("设置已写入本地 SQLite 配置并在后台生效。").as_ptr(),
                            to_wide("DocSift 设置").as_ptr(),
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                    ID_SET_BTN_EXPORT => {
                        let out_msg = STATE.with(|cell| {
                            let b = cell.borrow();
                            let st = b.as_ref()?;
                            let g = st.store.lock().ok()?;
                            let json = g.export_config_json().ok()?;
                            let out_path = Path::new(g.db_path()).with_extension("config.json");
                            fs::write(&out_path, json).ok()?;
                            Some(format!("配置已导出到：\n{}", out_path.display()))
                        });
                        if let Some(m) = out_msg {
                            MessageBoxW(
                                hwnd,
                                to_wide(&m).as_ptr(),
                                to_wide("导出成功").as_ptr(),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                    ID_SET_BTN_OPTIMIZE => {
                        let rep_msg = STATE.with(|cell| {
                            let b = cell.borrow();
                            let st = b.as_ref()?;
                            let mut g = st.store.lock().ok()?;
                            match g.optimize() {
                                Ok(r) => Some(format!(
                                    "索引库整理完成（耗时 {:.1} ms）：\n优化前：{}\n优化后：{}\n净释放：{}",
                                    r.elapsed_ms,
                                    format_size(r.before_bytes),
                                    format_size(r.after_bytes),
                                    format_size(r.saved_bytes)
                                )),
                                Err(e) => Some(format!("优化失败：{e}")),
                            }
                        });
                        if let Some(m) = rep_msg {
                            MessageBoxW(
                                hwnd,
                                to_wide(&m).as_ptr(),
                                to_wide("优化索引库").as_ptr(),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                    ID_SET_BTN_RESET => {
                        let ans = MessageBoxW(
                            hwnd,
                            to_wide("确定清空所有已索引数据吗？（将保留目录与排除设置）").as_ptr(),
                            to_wide("一键清库确认").as_ptr(),
                            MB_YESNO | MB_ICONWARNING,
                        );
                        if ans == IDYES {
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow_mut().as_mut() {
                                    if let Ok(mut g) = st.store.lock() {
                                        let _ = g.reset_index();
                                    }
                                }
                            });
                            perform_search();
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.settings_dlg = None;
                    }
                });
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn trigger_background_scan() {
        let params = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            if st.scanning {
                st.cancel_scan.store(true, Ordering::Relaxed);
                set_window_text(
                    st.hwnd_status,
                    "正在安全中止同步（已落盘进度将完整保留）...",
                );
                return None;
            }
            st.scanning = true;
            st.cancel_scan.store(false, Ordering::Relaxed);
            set_window_text(st.hwnd_btn_rescan, "停止同步");
            Some((
                Arc::clone(&st.store),
                st.hwnd_main as usize,
                Arc::clone(&st.last_scan_msg),
                Arc::clone(&st.scan_progress_msg),
                Arc::clone(&st.cancel_scan),
            ))
        });

        let Some((store, hwnd_raw, msg_slot, prog_slot, cancel_flag)) = params else {
            return;
        };
        update_status_bar();

        thread::spawn(move || {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            let prog_cb = |p: docsift::index::ScanProgress| {
                let lane = match p.phase {
                    ScanPhase::FastLane => "快通道",
                    ScanPhase::SlowLane => "慢通道 OCR/大文件",
                };
                if let Ok(mut slot) = prog_slot.lock() {
                    *slot = format!(
                        "同步中 [{lane}]：{} / {}（{:.0} 文件/秒）| 新增 {} 更新 {}",
                        p.done, p.total, p.rate_fps, p.indexed, p.updated
                    );
                }
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_SCAN_PROGRESS, 0, 0);
                }
            };
            let result = store
                .lock()
                .ok()
                .map(|mut g| g.scan_with_control(false, Some(&cancel_flag), Some(&prog_cb)));
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);

            let text = match result {
                Some(Ok(s)) if s.cancelled => format!(
                    "同步已中止（已保留进度）：新增 {}，更新 {}，跳过 {}",
                    s.indexed, s.updated, s.skipped
                ),
                Some(Ok(s)) => format!(
                    "同步完成：新增 {}，更新 {}，跳过 {}，移除 {}",
                    s.indexed, s.updated, s.skipped, s.removed
                ),
                Some(Err(err)) => format!("同步失败：{err}"),
                None => "同步取消".to_string(),
            };
            if let Ok(mut slot) = msg_slot.lock() {
                *slot = text;
            }
            PostMessageW(hwnd_raw as HWND, WM_SCAN_DONE, 0, 0);
        });
    }

    unsafe fn toggle_pause() {
        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            st.paused = !st.paused;
            if let Some(ref w) = st.watcher {
                if st.paused {
                    w.pause();
                } else {
                    w.resume();
                }
            }
            let label = if st.paused {
                "恢复监控"
            } else {
                "暂停监控"
            };
            set_window_text(st.hwnd_btn_pause, label);
        });
        update_status_bar();
    }

    unsafe fn toggle_main_window(hwnd: HWND) {
        if IsWindowVisible(hwnd) != 0 {
            ShowWindow(hwnd, SW_HIDE);
        } else {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
            STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    SetFocus(st.hwnd_search);
                }
            });
        }
    }

    unsafe fn show_tray_menu(hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let paused = STATE.with(|c| c.borrow().as_ref().map(|s| s.paused).unwrap_or(false));
        let pause_label = if paused {
            "恢复实时监控"
        } else {
            "暂停实时监控"
        };
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_SHOW,
            to_wide("显示搜索窗口 (Alt+Q)").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_SETTINGS,
            to_wide("目录与设置...").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_PAUSE,
            to_wide(pause_label).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_RESCAN,
            to_wide("立即增量同步").as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_EXIT,
            to_wide("退出 DocSift").as_ptr(),
        );

        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CREATE => 0,
            WM_WAKE_INSTANCE => {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        SetFocus(st.hwnd_search);
                    }
                });
                0
            }
            WM_COPYDATA => {
                let cds = &*(lparam as *const COPYDATASTRUCT);
                if cds.dwData == COPYDATA_PATH_MAGIC && !cds.lpData.is_null() && cds.cbData > 0 {
                    let bytes =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    if let Ok(path_str) = std::str::from_utf8(bytes) {
                        apply_initial_path_filter(path_str);
                    }
                }
                1
            }
            WM_DRAWITEM => {
                if lparam != 0 {
                    let dis = &*(lparam as *const DRAWITEMSTRUCT);
                    draw_modern_button(dis);
                }
                1
            }
            WM_ERASEBKGND => {
                let bg_brush = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        b.as_ref().map(|st| {
                            if st.dark_mode {
                                st.dark_bg_brush
                            } else {
                                st.light_bg_brush
                            }
                        })
                    })
                });
                if let Some(brush) = bg_brush {
                    let mut rc: RECT = zeroed();
                    GetClientRect(hwnd, &mut rc);
                    FillRect(wparam as HDC, &rc, brush);
                    1
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CTLCOLORSTATIC => {
                let ctrl = lparam as HWND;
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        b.as_ref().map(|st| {
                            let is_status = ctrl == st.hwnd_status;
                            let is_muted = is_status
                                || ctrl == st.hwnd_match_counter
                                || ctrl == st.hwnd_ext_label;
                            (
                                st.dark_mode,
                                is_status,
                                is_muted,
                                if st.dark_mode {
                                    if is_status {
                                        st.dark_status_brush
                                    } else {
                                        st.dark_bg_brush
                                    }
                                } else if is_status {
                                    st.light_status_brush
                                } else {
                                    st.light_bg_brush
                                },
                            )
                        })
                    })
                });
                if let Some((dark, is_status, is_muted, brush)) = info {
                    let hdc = wparam as HDC;
                    SetTextColor(
                        hdc,
                        match (dark, is_muted) {
                            (true, true) => CLR_DARK_MUTED,
                            (true, false) => CLR_DARK_TEXT,
                            (false, true) => CLR_LIGHT_MUTED,
                            (false, false) => CLR_LIGHT_TEXT,
                        },
                    );
                    SetBkColor(
                        hdc,
                        match (dark, is_status) {
                            (true, true) => CLR_DARK_STATUS,
                            (true, false) => CLR_DARK_BG,
                            (false, true) => CLR_LIGHT_STATUS,
                            (false, false) => CLR_LIGHT_BG,
                        },
                    );
                    brush as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let edit_info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        b.as_ref().map(|st| {
                            (
                                st.dark_mode,
                                if st.dark_mode {
                                    st.dark_edit_brush
                                } else {
                                    st.light_card_brush
                                },
                            )
                        })
                    })
                });
                if let Some((dark, brush)) = edit_info {
                    let hdc = wparam as HDC;
                    SetTextColor(hdc, if dark { CLR_DARK_TEXT } else { CLR_LIGHT_TEXT });
                    SetBkColor(hdc, if dark { CLR_DARK_CARD } else { CLR_LIGHT_CARD });
                    brush as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let paint_data = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        b.as_ref().map(|st| {
                            (
                                st.dark_mode,
                                st.splitter_y,
                                st.footer_y,
                                st.thumb_visible,
                                st.card_search_rc,
                                st.card_ext_rc,
                                st.card_list_rc,
                                st.card_preview_rc,
                                st.card_thumb_rc,
                            )
                        })
                    })
                });
                if let Some((
                    dark,
                    sy,
                    fy,
                    thumb_vis,
                    rc_search,
                    rc_ext,
                    rc_list,
                    rc_prev,
                    rc_thumb,
                )) = paint_data
                {
                    let mut rc: RECT = zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let border_clr = if dark {
                        CLR_DARK_BORDER
                    } else {
                        CLR_LIGHT_BORDER
                    };
                    let card_clr = if dark { CLR_DARK_CARD } else { CLR_LIGHT_CARD };
                    let status_clr = if dark {
                        CLR_DARK_STATUS
                    } else {
                        CLR_LIGHT_STATUS
                    };

                    // Draw tinted footer status bar strip + top hairline divider
                    let foot_rc = RECT {
                        left: 0,
                        top: fy,
                        right: rc.right,
                        bottom: rc.bottom,
                    };
                    let foot_brush = CreateSolidBrush(status_clr);
                    FillRect(hdc, &foot_rc, foot_brush);
                    DeleteObject(foot_brush as _);

                    let pen = CreatePen(PS_SOLID, 1, border_clr);
                    let card_brush = CreateSolidBrush(card_clr);
                    let old_p = SelectObject(hdc, pen as _);
                    let old_b = SelectObject(hdc, card_brush as _);

                    MoveToEx(hdc, 0, fy, null_mut());
                    LineTo(hdc, rc.right, fy);

                    // Paint sleek rounded card containers for Hero Search, Ext, List, Preview, Thumb
                    if rc_search.right > rc_search.left {
                        RoundRect(
                            hdc,
                            rc_search.left,
                            rc_search.top,
                            rc_search.right,
                            rc_search.bottom,
                            10,
                            10,
                        );
                    }
                    if rc_ext.right > rc_ext.left {
                        RoundRect(
                            hdc,
                            rc_ext.left,
                            rc_ext.top,
                            rc_ext.right,
                            rc_ext.bottom,
                            8,
                            8,
                        );
                    }
                    if rc_list.right > rc_list.left {
                        RoundRect(
                            hdc,
                            rc_list.left,
                            rc_list.top,
                            rc_list.right,
                            rc_list.bottom,
                            6,
                            6,
                        );
                    }
                    if rc_prev.right > rc_prev.left {
                        RoundRect(
                            hdc,
                            rc_prev.left,
                            rc_prev.top,
                            rc_prev.right,
                            rc_prev.bottom,
                            6,
                            6,
                        );
                    }
                    if thumb_vis && rc_thumb.right > rc_thumb.left {
                        RoundRect(
                            hdc,
                            rc_thumb.left,
                            rc_thumb.top,
                            rc_thumb.right,
                            rc_thumb.bottom,
                            6,
                            6,
                        );
                    }

                    // Sleek centered splitter drag pill
                    let cx = (rc.right - rc.left) / 2;
                    let pill_brush = CreateSolidBrush(border_clr);
                    SelectObject(hdc, pill_brush as _);
                    RoundRect(hdc, cx - 32, sy + 2, cx + 32, sy + 6, 4, 4);

                    SelectObject(hdc, old_b);
                    SelectObject(hdc, old_p);
                    DeleteObject(pill_brush as _);
                    DeleteObject(card_brush as _);
                    DeleteObject(pen as _);
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_SETCURSOR => {
                let on_split = STATE.with(|c| {
                    let Ok(b) = c.try_borrow() else {
                        return false;
                    };
                    let Some(st) = b.as_ref() else {
                        return false;
                    };
                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    let mut wr: RECT = zeroed();
                    GetWindowRect(hwnd, &mut wr);
                    let mut cr: RECT = zeroed();
                    GetClientRect(hwnd, &mut cr);
                    let border_top = (wr.bottom - wr.top) - (cr.bottom - cr.top) - 8;
                    let cy = pt.y - wr.top - border_top;
                    (st.splitter_y - 4..=st.splitter_y + 10).contains(&cy)
                });
                if on_split {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZENS));
                    1
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_LBUTTONDOWN => {
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let hit_split = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if (st.splitter_y - 4..=st.splitter_y + 10).contains(&y) {
                        st.dragging_splitter = true;
                        true
                    } else {
                        false
                    }
                });
                if hit_split {
                    SetCapture(hwnd);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_MOUSEMOVE => {
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let updated = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if !st.dragging_splitter {
                        return false;
                    }
                    let mut rc: RECT = zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let list_top = 82;
                    let body_h = (rc.bottom - rc.top - list_top - 78).max(180);
                    let pct = (((y - list_top) * 100) / body_h).clamp(20, 80);
                    st.splitter_pct = pct;
                    true
                });
                if updated {
                    layout_controls(hwnd);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_LBUTTONUP => {
                let was_drag = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if st.dragging_splitter {
                        st.dragging_splitter = false;
                        true
                    } else {
                        false
                    }
                });
                if was_drag {
                    ReleaseCapture();
                    save_window_layout(hwnd);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_SIZE => {
                layout_controls(hwnd);
                0
            }
            WM_HOTKEY => {
                if wparam as i32 == HOTKEY_ALT_Q {
                    toggle_main_window(hwnd);
                }
                0
            }
            WM_TRAY_ICON => {
                let evt = lparam as u32;
                if evt == WM_LBUTTONDBLCLK {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                } else if evt == WM_RBUTTONUP {
                    show_tray_menu(hwnd);
                }
                0
            }
            WM_TIMER => {
                if wparam == TIMER_DEBOUNCE {
                    KillTimer(hwnd, TIMER_DEBOUNCE);
                    perform_search();
                }
                0
            }
            WM_SCAN_PROGRESS => {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        if let Ok(msg) = st.scan_progress_msg.lock() {
                            if !msg.is_empty() {
                                set_window_text(st.hwnd_status, &msg);
                            }
                        }
                    }
                });
                0
            }
            WM_SCAN_DONE => {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.scanning = false;
                        set_window_text(
                            st.hwnd_btn_rescan,
                            if st.lang.is_en() {
                                "Sync"
                            } else {
                                "增量同步"
                            },
                        );
                        if let Ok(msg) = st.last_scan_msg.lock() {
                            if !msg.is_empty() {
                                set_window_text(st.hwnd_status, &msg);
                            }
                        }
                    }
                });
                perform_search();
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;
                if (ID_HISTORY_BASE..ID_HISTORY_BASE + 30).contains(&id) {
                    let idx = id - ID_HISTORY_BASE;
                    let picked = STATE.with(|c| {
                        let b = c.borrow();
                        let st = b.as_ref()?;
                        Some((st.hwnd_search, st.history_items.get(idx)?.clone()))
                    });
                    if let Some((hw, q)) = picked {
                        set_window_text(hw, &q);
                        perform_search();
                    }
                    return 0;
                }
                if (ID_SYNTAX_BASE..ID_SYNTAX_BASE + SYNTAX_TEMPLATES.len()).contains(&id) {
                    insert_syntax_template(id - ID_SYNTAX_BASE);
                    return 0;
                }
                if (ID_VIEW_BASE..ID_VIEW_BASE + 25).contains(&id) {
                    apply_saved_view(id - ID_VIEW_BASE);
                    return 0;
                }
                match id {
                    ID_SEARCH_EDIT | ID_EXT_EDIT if code == EN_CHANGE as usize => {
                        SetTimer(hwnd, TIMER_DEBOUNCE, 150, None);
                    }
                    ID_FILTER_COMBO | ID_DATE_COMBO | ID_SORT_COMBO
                        if code == CBN_SELCHANGE as usize =>
                    {
                        perform_search();
                    }
                    ID_CHK_NAME_ONLY => {
                        let hw = STATE.with(|c| {
                            let mut b = c.borrow_mut();
                            let st = b.as_mut()?;
                            st.opt_name_only = !st.opt_name_only;
                            Some(st.hwnd_chk_name_only)
                        });
                        if let Some(h) = hw {
                            InvalidateRect(h, null(), 1);
                        }
                        perform_search();
                    }
                    ID_CHK_REGEX => {
                        let hw = STATE.with(|c| {
                            let mut b = c.borrow_mut();
                            let st = b.as_mut()?;
                            st.opt_regex = !st.opt_regex;
                            Some(st.hwnd_chk_regex)
                        });
                        if let Some(h) = hw {
                            InvalidateRect(h, null(), 1);
                        }
                        perform_search();
                    }
                    ID_CHK_SEMANTIC => {
                        let hw = STATE.with(|c| {
                            let mut b = c.borrow_mut();
                            let st = b.as_mut()?;
                            st.opt_semantic = !st.opt_semantic;
                            Some(st.hwnd_chk_semantic)
                        });
                        if let Some(h) = hw {
                            InvalidateRect(h, null(), 1);
                        }
                        perform_search();
                    }
                    ID_BTN_MORE => show_more_menu(hwnd),
                    ID_TAB_ALL..=ID_TAB_ARCHIVE => select_category_tab(id - ID_TAB_ALL),
                    ID_BTN_HISTORY => show_history_menu(hwnd),
                    ID_BTN_SYNTAX => show_syntax_menu(hwnd),
                    ID_BTN_COPY_ALL => copy_preview_all_to_clipboard(hwnd),
                    ID_BTN_VIEWS => show_views_menu(hwnd),
                    ID_VIEW_ADD => save_current_view(hwnd),
                    ID_VIEW_DEL_LAST => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow().as_ref() {
                                if let Some(first) = st.saved_views.first() {
                                    if let Ok(g) = st.store.lock() {
                                        let _ = g.delete_saved_view(first.id);
                                    }
                                }
                            }
                        });
                    }
                    ID_BTN_THEME => {
                        let next_dark = STATE
                            .with(|c| c.borrow().as_ref().map(|s| !s.dark_mode).unwrap_or(true));
                        apply_theme(hwnd, next_dark);
                    }
                    ID_BTN_LANG => {
                        let next_lang = STATE.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| {
                                    if s.lang.is_en() {
                                        UiLang::Zh
                                    } else {
                                        UiLang::En
                                    }
                                })
                                .unwrap_or(UiLang::En)
                        });
                        apply_language(hwnd, next_lang, true);
                    }
                    ID_BTN_ISSUES => show_issue_files_report(),
                    ID_BTN_EXPORT_CSV => export_hits_to_csv(hwnd),
                    ID_BTN_PREV_MATCH => jump_preview_match(false),
                    ID_BTN_NEXT_MATCH => jump_preview_match(true),
                    ID_BTN_SETTINGS | ID_TRAY_SETTINGS => {
                        ShowWindow(hwnd, SW_RESTORE);
                        open_settings_window(hwnd);
                    }
                    ID_BTN_RESCAN | ID_TRAY_RESCAN => trigger_background_scan(),
                    ID_BTN_PAUSE | ID_TRAY_PAUSE => toggle_pause(),
                    ID_BTN_OPEN_DIR | ID_CTX_OPEN_DIR => open_selected_hit(true),
                    ID_CTX_OPEN_FILE => open_selected_hit(false),
                    ID_CTX_OPEN_VSCODE => open_selected_in_vscode(),
                    ID_CTX_COPY_PATH => copy_selected_path_to_clipboard(hwnd),
                    ID_CTX_COPY_SNIPPET => copy_selected_snippet_to_clipboard(hwnd),
                    ID_CTX_BATCH_ARCHIVE => batch_archive_selected_files(hwnd),
                    ID_TRAY_SHOW => {
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    }
                    ID_TRAY_EXIT => {
                        save_window_layout(hwnd);
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_NOTIFY => {
                let hdr = &*(lparam as *const NMHDR);
                if hdr.idFrom == ID_LISTVIEW {
                    if hdr.code == LVN_GETDISPINFOW {
                        let disp = &mut *(lparam as *mut NMLVDISPINFOW);
                        fill_virtual_list_cell(&mut disp.item);
                        return 0;
                    } else if hdr.code == LVN_ITEMCHANGED {
                        let lv = &*(lparam as *const NMLISTVIEW);
                        if (lv.uNewState & 2) != 0 && lv.iItem >= 0 {
                            show_preview_for_index(lv.iItem as usize);
                        }
                        return 0;
                    } else if hdr.code == LVN_COLUMNCLICK {
                        let lv = &*(lparam as *const NMLISTVIEW);
                        let sort_idx = match lv.iSubItem {
                            0 | 4 => 3usize, // Name
                            2 => 2usize,     // Size
                            3 => 1usize,     // Modified time
                            _ => 0usize,     // Relevance
                        };
                        STATE.with(|c| {
                            if let Some(st) = c.borrow().as_ref() {
                                SendMessageW(st.hwnd_sort, CB_SETCURSEL, sort_idx, 0);
                            }
                        });
                        perform_search();
                        return 0;
                    } else if hdr.code == NM_DBLCLK {
                        let act = &*(lparam as *const NMITEMACTIVATE);
                        if act.iItem >= 0 {
                            open_selected_hit(false);
                        }
                        return 0;
                    } else if hdr.code == NM_RCLICK {
                        let act = &*(lparam as *const NMITEMACTIVATE);
                        if act.iItem >= 0 {
                            show_list_context_menu(hwnd);
                        }
                        return 0;
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                save_window_layout(hwnd);
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            WM_DESTROY => {
                save_window_layout(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn fill_virtual_list_cell(item: &mut LVITEMW) {
        if (item.mask & LVIF_TEXT) == 0 || item.pszText.is_null() || item.cchTextMax <= 1 {
            return;
        }
        let row = item.iItem;
        if row < 0 {
            return;
        }
        let text = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let hit = st.hits.get(row as usize)?;
            let val = match item.iSubItem {
                0 => Path::new(&hit.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&hit.path)
                    .to_string(),
                1 => hit.snippet.replace(['\r', '\n'], " "),
                2 => format_size(hit.size),
                3 => format_unix_mtime(hit.mtime),
                4 => hit.path.clone(),
                _ => String::new(),
            };
            Some(val)
        });

        if let Some(s) = text {
            let wide = to_wide(&s);
            let max_copy = (item.cchTextMax as usize - 1).min(wide.len().saturating_sub(1));
            std::ptr::copy_nonoverlapping(wide.as_ptr(), item.pszText, max_copy);
            *item.pszText.add(max_copy) = 0;
        }
    }
}
