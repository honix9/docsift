//! Lightweight, low-memory native desktop GUI for WispSeek (Win32 on Windows).
//!
//! Aesthetic architecture: "Archival Vellum & Prussian Ink" (Light) /
//! "Darkroom Loupe & Cobalt Blueprint" (Dark) — seamless split-pane workbench
//! with anti-aliased GDI+ vector chrome, custom-drawn virtual results ledger,
//! and pure optical document reader.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod diff_ui;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod facets;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
mod preview_find;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod update_ui;

#[cfg(not(windows))]
fn main() {
    eprintln!("wispseek-gui native Win32 frontend is currently implemented for Windows; use `wispseek serve` + HTTP API on other platforms.");
}

#[cfg(windows)]
fn main() {
    if let Err(msg) = win_gui::run_app() {
        eprintln!("wispseek-gui error: {msg}");
    }
}

#[cfg(windows)]
mod win_gui {
    use std::cell::{Cell, RefCell};
    use std::ffi::OsStr;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use regex::RegexBuilder;
    use windows_sys::Win32::Foundation::{
        CloseHandle, FreeLibrary, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HMODULE, HWND,
        LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW,
        EndPaint, FillRect, GetDeviceCaps, GetStockObject, GetTextExtentPoint32W, InvalidateRect,
        RedrawWindow, ScreenToClient, SelectObject, SetBkColor, SetBkMode, SetTextColor,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
        DT_NOPREFIX, DT_PATH_ELLIPSIS, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, HDC,
        HFONT, HGDIOBJ, LOGPIXELSX, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
        RDW_UPDATENOW, TRANSPARENT, WHITE_BRUSH,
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
        InitCommonControlsEx, CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT,
        CDRF_NOTIFYITEMDRAW, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, EM_SCROLLCARET, EM_SETSEL,
        ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, LVCFMT_LEFT, LVCFMT_RIGHT, LVCF_FMT, LVCF_TEXT,
        LVCF_WIDTH, LVCOLUMNW, LVHITTESTINFO, LVIF_TEXT, LVIR_BOUNDS, LVIS_SELECTED, LVITEMW,
        LVM_GETITEMRECT, LVM_GETITEMSTATE, LVM_HITTEST, LVM_INSERTCOLUMNW, LVM_SETBKCOLOR,
        LVM_SETCOLUMNW, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMCOUNT,
        LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR, LVN_COLUMNCLICK, LVN_GETDISPINFOW, LVN_ITEMCHANGED,
        LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_NOCOLUMNHEADER, LVS_OWNERDATA, LVS_REPORT,
        LVS_SHOWSELALWAYS, NMCUSTOMDRAW, NMHDR, NMITEMACTIVATE, NMLISTVIEW, NMLVCUSTOMDRAW,
        NMLVDISPINFOW, NM_CUSTOMDRAW, NM_DBLCLK, NM_RCLICK, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
        WC_LISTVIEWW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        EnableWindow, GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus,
        TrackMouseEvent, UnregisterHotKey, MOD_ALT, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL,
        VK_DOWN, VK_ESCAPE, VK_F3, VK_RETURN, VK_SHIFT, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, ShellExecuteW, Shell_NotifyIconW,
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, NIF_ICON, NIF_MESSAGE, NIF_TIP,
        NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos,
        GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        IsWindowVisible, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, MoveWindow, PostMessageW,
        PostQuitMessage, RegisterClassW, SendMessageW, SetCursor, SetForegroundWindow,
        SetProcessDPIAware, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
        TrackPopupMenu, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_OWNERDRAW,
        CW_USEDEFAULT, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
        GWLP_WNDPROC, GWL_STYLE, HICON, IDC_ARROW, IDC_HAND, IDC_SIZENS, IDC_SIZEWE,
        IDI_APPLICATION, IDYES, LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT,
        MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE,
        SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE, WM_COMMAND,
        WM_COPYDATA, WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
        WM_DRAWITEM, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NOTIFY, WM_PAINT, WM_RBUTTONUP,
        WM_SETCURSOR, WM_SETFOCUS, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSW, WNDPROC, WS_CAPTION,
        WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
        WS_VSCROLL,
    };
    use wispseek::api::ApiServer;
    use wispseek::disks::{list_local_drives, LocalDrive};
    use wispseek::extractor::{extract_text_file, route_extractor, ExtractorKind};
    use wispseek::index::{
        extract_snippet_source_text, hydrate_snippet_from_text, SavedView, ScanPhase, SearchFilter,
        SearchHit, SearchResult, SnippetHydration, SortOrder, Store,
    };
    use wispseek::power::query_power_state;
    use wispseek::query::{compile_query, extract_inline_modifiers};
    use wispseek::subproc::{
        current_worker_executable, format_csv_as_aligned_table, run_subprocess_extract,
        DEFAULT_SUBPROC_TIMEOUT,
    };
    use wispseek::watcher::{WatchConfig, WatchHandle};

    use crate::drag::{ole_initialize, ole_uninitialize, start_file_drag};
    use crate::gfx::{
        draw_hairline, draw_rect_outline, fill_solid, gdi_round_rect, Gdip, OffscreenCanvas,
    };
    use crate::theme::{dip, file_badge, palette, rgb, Palette};

    // RichEdit & Win32 extended message constants
    const EM_EXLINEFROMCHAR_MSG: u32 = 0x0436;
    const EM_SETBKGNDCOLOR: u32 = 0x0443;
    const EM_SETCHARFORMAT: u32 = 0x0444;
    const EM_SETPARAFORMAT: u32 = 0x0447;
    const EM_SETTARGETDEVICE_MSG: u32 = 0x0448;
    const EM_LINESCROLL_MSG: u32 = 0x00B6;
    const EM_GETFIRSTVISIBLELINE_MSG: u32 = 0x00CE;
    const WM_SETREDRAW_MSG: u32 = 0x000B;
    const SCF_SELECTION: usize = 0x0001;
    const SCF_ALL: usize = 0x0004;
    const CFM_BOLD: u32 = 0x0000_0001;
    const CFM_FACE: u32 = 0x2000_0000;
    const CFM_SIZE: u32 = 0x8000_0000;
    const CFM_BACKCOLOR: u32 = 0x0400_0000;
    const CFM_COLOR: u32 = 0x4000_0000;
    const CFE_BOLD: u32 = 0x0000_0001;
    const PFM_LINESPACING: u32 = 0x0000_0100;
    const CF_UNICODETEXT_VAL: u32 = 13;
    const COPYDATA_PATH_MAGIC: usize = 0x4453_5054;
    const WM_WAKE_INSTANCE: u32 = WM_APP + 3;
    const WM_SCAN_PROGRESS: u32 = WM_APP + 4;
    const WM_PREVIEW_READY: u32 = WM_APP + 5;
    const WM_LOAD_MORE_HITS: u32 = WM_APP + 6;
    const WM_SEARCH_READY: u32 = WM_APP + 11;
    const WM_SNIPPET_READY: u32 = WM_APP + 12;
    const WM_LOAD_MORE_READY: u32 = WM_APP + 13;
    const WM_HYDRATE_VISIBLE: u32 = WM_APP + 14;
    const LVM_REDRAWITEMS_MSG: u32 = 0x1015;
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
    const LVM_ENSUREVISIBLE_MSG: u32 = 0x1013;
    const LVSICF_NOINVALIDATEALL_NOSCROLL: isize = 0x0003;
    const LVN_BEGINDRAG_CODE: u32 = (-109i32) as u32;
    const PAGE_SIZE: usize = 200;
    const PREVIEW_CACHE_MAX_ITEMS: usize = 16;
    const PREVIEW_CACHE_MAX_BYTES: usize = 3 * 1024 * 1024;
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
    const MF_CHECKED_VAL: u32 = 0x0008;
    const BST_CHECKED_VAL: usize = 1;
    const HDM_GETITEMW: u32 = 0x120B;
    const HDI_TEXT: u32 = 0x0002;
    const LVM_GETCOLUMNWIDTH_MSG: u32 = 0x101D;
    const CDDS_POSTPAINT_VAL: u32 = 0x0000_0002;
    const CDRF_NOTIFYPOSTPAINT_VAL: u32 = 0x0000_0010;

    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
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

    #[repr(C)]
    struct ParaFormat2 {
        cb_size: u32,
        dw_mask: u32,
        w_numbering: u16,
        w_effects: u16,
        dx_start_indent: i32,
        dx_right_indent: i32,
        dx_offset: i32,
        w_alignment: u16,
        c_tab_count: i16,
        rgx_tabs: [i32; 32],
        dy_space_before: i32,
        dy_space_after: i32,
        dy_line_spacing: i32,
        s_style: i16,
        b_line_spacing_rule: u8,
        b_outline_level: u8,
        w_shading_weight: u16,
        w_shading_style: u16,
        w_numbering_start: u16,
        w_numbering_style: u16,
        w_numbering_tab: u16,
        w_border_space: u16,
        w_border_width: u16,
        w_borders: u16,
    }

    #[repr(C)]
    struct HdItemW {
        mask: u32,
        cxy: i32,
        psz_text: *mut u16,
        hbm: HBITMAP,
        cch_text_max: i32,
        fmt: i32,
        lparam: isize,
        i_image: i32,
        i_order: i32,
        r#type: u32,
        pv_filter: *mut core::ffi::c_void,
        state: u32,
    }

    // Main control IDs
    const ID_SEARCH_EDIT: usize = 101;
    const ID_BTN_HISTORY: usize = 102;
    const ID_BTN_RESCAN: usize = 103;
    const ID_BTN_PAUSE: usize = 104;
    const ID_BTN_SETTINGS: usize = 105;
    const ID_BTN_OPEN_DIR: usize = 106;
    const ID_LISTVIEW: usize = 107;
    const ID_PREVIEW: usize = 108;
    const ID_BTN_CLEAR: usize = 109;

    // Filter rail IDs
    const ID_BTN_DATE_MENU: usize = 111;
    const ID_BTN_LAYOUT: usize = 112;
    const ID_CHK_NAME_ONLY: usize = 113;
    const ID_BTN_SORT_MENU: usize = 114;
    const ID_BTN_EXPORT_CSV: usize = 115;

    // Preview toolbar & secondary action IDs
    const ID_BTN_PREV_MATCH: usize = 116;
    const ID_BTN_NEXT_MATCH: usize = 117;
    const ID_BTN_MATCH_LIST: usize = 118;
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
    const ID_BTN_EMPTY_ADD_ROOT: usize = 129;

    const ID_TAB_ALL: usize = 130;
    const ID_TAB_ARCHIVE: usize = 134;
    const ID_BTN_OPEN_FILE: usize = 135;
    const ID_BTN_MODE_FULL: usize = 136;
    const ID_BTN_MODE_MATCHES: usize = 137;
    const ID_BTN_MODE_VISUAL: usize = 138;
    const ID_BTN_PAGE_PREV: usize = 139;
    const ID_BTN_PAGE_NEXT: usize = 140;
    const ID_BTN_CHECK_UPDATE: usize = 141;
    const ID_BTN_EMPTY_QUICK_START: usize = 142;
    const ID_BTN_PREVIEW_FIND_TOGGLE: usize = 143;
    const ID_PREVIEW_FIND_EDIT: usize = 144;
    const ID_BTN_PFIND_PREV: usize = 145;
    const ID_BTN_PFIND_NEXT: usize = 146;
    const ID_BTN_PFIND_CLOSE: usize = 147;
    const ID_BTN_DOC_DIFF: usize = 148;
    const ID_BTN_DOC_DIFF_TOOL: usize = 149;
    const ID_BTN_SEARCH: usize = 150;

    // Popup menu command IDs
    const ID_DATE_MENU_BASE: usize = 160;
    const ID_SORT_MENU_BASE: usize = 170;
    const ID_MATCH_MENU_BASE: usize = 400;

    // Tray & context menu IDs
    const ID_TRAY_SHOW: usize = 201;
    const ID_TRAY_PAUSE: usize = 202;
    const ID_TRAY_RESCAN: usize = 203;
    const ID_TRAY_SETTINGS: usize = 204;
    const ID_TRAY_EXIT: usize = 205;
    const ID_TRAY_CHECK_UPDATE: usize = 206;
    const ID_CTX_OPEN_FILE: usize = 221;
    const ID_CTX_OPEN_DIR: usize = 222;
    const ID_CTX_COPY_PATH: usize = 223;
    const ID_CTX_COPY_SNIPPET: usize = 224;
    const ID_CTX_OPEN_VSCODE: usize = 225;
    const ID_CTX_BATCH_ARCHIVE: usize = 226;
    const ID_CTX_COPY_FILE: usize = 227;
    const ID_CTX_COPY_MD_CITE: usize = 228;
    const ID_CTX_COPY_FOR_AI: usize = 229;
    const ID_CTX_DIFF_SELECTED: usize = 230;
    const ID_CTX_DIFF_SUGGESTED: usize = 231;
    const ID_CTX_DIFF_PICK: usize = 232;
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
    const ID_SET_BTN_ALL_DRIVES: usize = 319;
    const ID_SET_CHK_ALL_NAMES: usize = 320;
    const ID_SET_CHK_QUICK_LAUNCHER: usize = 321;
    const ID_SET_CHK_CJK_SEG: usize = 322;
    const ID_SET_BTN_BUILD_VEC: usize = 323;
    const ID_SET_CHK_AUTO_UPDATE: usize = 324;
    const ID_SET_BTN_CHECK_UPDATE: usize = 325;
    const ID_SET_BTN_UPDATE_SOURCE: usize = 326;
    const ID_SET_DRIVE_BASE: usize = 330;

    const HOTKEY_ALT_Q: i32 = 1;
    const TIMER_DEBOUNCE: usize = 1;
    const TIMER_WAKE_RECONCILE: usize = 2;
    const WM_POWERBROADCAST_VAL: u32 = 0x0218;
    const PBT_APMRESUMESUSPEND_VAL: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC_VAL: usize = 0x0012;
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const WM_SCAN_DONE: u32 = WM_APP + 2;
    const WM_VEC_BUILD_DONE: u32 = WM_APP + 8;
    const WM_SEMANTIC_READY: u32 = WM_APP + 9;
    const WM_UPDATE_CHECK_DONE: u32 = WM_APP + 10;
    const CF_HDROP_VAL: u32 = 15;

    type SemanticPendingSlot = Arc<Mutex<Option<(u64, Vec<SearchHit>, usize)>>>;
    type UpdateCheckSlot =
        Arc<Mutex<Option<(bool, Result<wispseek::updater::UpdateCheckOutcome, String>)>>>;

    const PREVIEW_MAX_BYTES: usize = 2 * 1024 * 1024;
    const MAX_GUI_HITS: usize = 10_000;

    struct SettingsCtrls {
        hwnd: HWND,
        roots_list: HWND,
        drive_items: Vec<(HWND, LocalDrive)>,
        chk_text: HWND,
        chk_office: HWND,
        chk_pdf: HWND,
        chk_archive: HWND,
        chk_ocr: HWND,
        chk_batt_defer: HWND,
        chk_all_names: HWND,
        chk_quick_launcher: HWND,
        chk_cjk_seg: HWND,
        chk_auto_update: HWND,
        btn_update_source: HWND,
        update_source_pref: wispseek::updater::UpdateSourcePref,
        edit_excl_dirs: HWND,
        edit_excl_exts: HWND,
        edit_sem_endpoint: HWND,
        edit_sem_model: HWND,
        root_paths: Vec<String>,
        rc_roots: RECT,
        rc_excl_dirs: RECT,
        rc_excl_exts: RECT,
        rc_sem_ep: RECT,
        rc_sem_mdl: RECT,
        footer_y: i32,
        hovered_btn: HWND,
    }

    struct ThemeBrushes {
        chrome: HBRUSH,
        surface: HBRUSH,
        surface_elevated: HBRUSH,
        search_rest: HBRUSH,
        footer: HBRUSH,
    }

    impl ThemeBrushes {
        unsafe fn create(pal: &Palette) -> Self {
            Self {
                chrome: CreateSolidBrush(pal.chrome_bg),
                surface: CreateSolidBrush(pal.surface),
                surface_elevated: CreateSolidBrush(pal.surface_elevated),
                search_rest: CreateSolidBrush(pal.search_bg),
                footer: CreateSolidBrush(pal.footer_bg),
            }
        }

        unsafe fn destroy(&mut self) {
            for b in [
                self.chrome,
                self.surface,
                self.surface_elevated,
                self.search_rest,
                self.footer,
            ] {
                if !b.is_null() {
                    DeleteObject(b as HGDIOBJ);
                }
            }
            self.chrome = null_mut();
            self.surface = null_mut();
            self.surface_elevated = null_mut();
            self.search_rest = null_mut();
            self.footer = null_mut();
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PreviewMode {
        FullText,
        MatchesSummary,
        VisualPage,
    }

    #[derive(Clone)]
    struct MatchEntry {
        start: isize,
        end: isize,
        page_num: Option<i32>,
        location: String,
        excerpt: String,
    }

    struct PreviewCacheEntry {
        path: String,
        mtime_bits: u64,
        text: String,
        is_code_like: bool,
    }

    struct SearchPendingPayload {
        gen: u64,
        query: String,
        filter: SearchFilter,
        elapsed_ms: f64,
        should_async_vec: bool,
        result: Result<SearchResult, String>,
    }

    struct SnippetUpdate {
        gen: u64,
        file_id: i64,
        path: String,
        outcome: SnippetHydration,
    }

    struct LoadMorePayload {
        gen: u64,
        offset: usize,
        hits: Vec<SearchHit>,
    }

    type SnippetTextCache = Arc<Mutex<Vec<(String, u64, String, bool)>>>;

    struct PreviewPayload {
        req_id: u64,
        hit: SearchHit,
        text: String,
        is_code_like: bool,
        terms: Vec<String>,
        active_regex: Option<String>,
    }

    struct AppState {
        store: Arc<Mutex<Store>>,
        watcher: Arc<Mutex<Option<WatchHandle>>>,
        _api: Option<ApiServer>,
        hits: Vec<SearchHit>,
        active_query: String,
        active_filter: SearchFilter,
        highlight_terms: Vec<String>,
        active_regex: Option<String>,
        match_entries: Vec<MatchEntry>,
        current_match_idx: usize,
        selected_hit_idx: Option<usize>,
        preview_req_id: u64,
        preview_pending: Arc<Mutex<Option<PreviewPayload>>>,
        preview_cache: Vec<PreviewCacheEntry>,
        preview_mode: PreviewMode,
        current_hit: Option<SearchHit>,
        current_full_text: String,
        current_is_code: bool,
        current_is_table: bool,
        preview_font_pt: i32,
        current_pdf_page: i32,
        current_pdf_page_count: i32,
        current_has_visual: bool,
        history_items: Vec<String>,
        saved_views: Vec<SavedView>,
        total_hits: usize,
        indexed_count: usize,
        docs_count: usize,
        roots_count: usize,
        last_query_ms: f64,
        paused: bool,
        scanning: bool,
        opt_name_only: bool,
        opt_regex: bool,
        opt_semantic: bool,
        active_tab: usize,
        date_idx: usize,
        sort_idx: usize,
        ext_filter: String,
        rich_edit_loaded: bool,
        dark_mode: bool,
        lang: UiLang,
        dpi: i32,
        thumb_visible: bool,
        thumb_hbitmap: HBITMAP,
        gdip: Option<Gdip>,
        pdfium_mod: HMODULE,
        pdfium_inited: bool,
        // Interactive UI states & split layout
        side_by_side: bool,
        split_x_pct: i32,
        splitter_x: i32,
        quick_launcher_mode: bool,
        vec_build_msg: Arc<Mutex<String>>,
        search_gen: u64,
        search_gen_atomic: Arc<AtomicU64>,
        searching: bool,
        searching_query: String,
        hydrating_gen: u64,
        search_pending: Arc<Mutex<Option<SearchPendingPayload>>>,
        snippet_updates: Arc<Mutex<Vec<SnippetUpdate>>>,
        snippet_text_cache: SnippetTextCache,
        hydrated_ids: std::collections::HashSet<i64>,
        hydrate_anchor_row: usize,
        load_more_pending: Arc<Mutex<Option<LoadMorePayload>>>,
        pending_focus_path: Option<String>,
        db_path_str: String,
        semantic_pending: SemanticPendingSlot,
        available_update: Option<wispseek::updater::ReleaseInfo>,
        update_check_slot: UpdateCheckSlot,
        update_checking: bool,
        rc_update_pill: Cell<RECT>,
        // Smart Result Facets & Preview In-Document Find Bar
        facet_ext: Option<String>,
        facet_dir: Option<String>,
        facet_chips: RefCell<Vec<crate::facets::FacetChip>>,
        hovered_facet_idx: Option<usize>,
        rc_facet_bar: RECT,
        preview_find_open: bool,
        preview_find_query: String,
        preview_find_layout: crate::preview_find::PreviewFindLayout,
        search_focused: bool,
        hovered_ctrl: HWND,
        hovered_row: i32,
        splitter_hovered: bool,
        splitter_pct: i32,
        dragging_splitter: bool,
        // Layout regions (painted seamlessly in double-buffered WM_PAINT)
        rc_command_band: RECT,
        rc_search_box: RECT,
        rc_filter_rail: RECT,
        rc_cat_track: RECT,
        rc_mode_track: RECT,
        rc_list_area: RECT,
        splitter_y: i32,
        rc_dossier_header: RECT,
        rc_inspector_bar: RECT,
        rc_preview_area: RECT,
        rc_thumb_area: RECT,
        footer_y: i32,
        // Painted status & inspector copy
        inspector_title: String,
        inspector_path: String,
        inspector_badge_path: String,
        inspector_meta: String,
        status_override: Option<String>,
        // Cached GDI brushes
        brushes: ThemeBrushes,
        // Window handles
        hwnd_main: HWND,
        hwnd_search: HWND,
        hwnd_btn_clear: HWND,
        hwnd_btn_search: HWND,
        hwnd_btn_rescan: HWND,
        hwnd_btn_settings: HWND,
        hwnd_btn_more: HWND,
        hwnd_tabs: [HWND; 5],
        hwnd_chk_name_only: HWND,
        hwnd_btn_date: HWND,
        hwnd_btn_sort: HWND,
        hwnd_btn_layout: HWND,
        hwnd_list: HWND,
        hwnd_header: HWND,
        hwnd_btn_empty_quick: HWND,
        hwnd_btn_empty_add: HWND,
        hwnd_btn_open_file: HWND,
        hwnd_btn_mode_full: HWND,
        hwnd_btn_mode_matches: HWND,
        hwnd_btn_mode_visual: HWND,
        hwnd_btn_pfind_toggle: HWND,
        hwnd_pfind_edit: HWND,
        hwnd_btn_pfind_prev: HWND,
        hwnd_btn_pfind_next: HWND,
        hwnd_btn_pfind_close: HWND,
        hwnd_btn_page_prev: HWND,
        hwnd_btn_page_next: HWND,
        hwnd_btn_matches: HWND,
        hwnd_btn_prev: HWND,
        hwnd_btn_next: HWND,
        hwnd_btn_open_dir: HWND,
        hwnd_btn_copy_all: HWND,
        hwnd_btn_doc_diff: HWND,
        ctx_diff_suggested_path: Option<PathBuf>,
        hwnd_preview: HWND,
        hwnd_thumb: HWND,
        // Typography scale
        font_body: HFONT,
        font_bold: HFONT,
        font_search: HFONT,
        font_small: HFONT,
        font_small_bold: HFONT,
        font_badge: HFONT,
        font_heading: HFONT,
        font_mono: HFONT,
        // Background sync channels
        last_scan_msg: Arc<Mutex<String>>,
        scan_progress_msg: Arc<Mutex<String>>,
        cancel_scan: Arc<AtomicBool>,
        settings_dlg: Option<SettingsCtrls>,
    }

    static ORIG_SEARCH_PROC: AtomicUsize = AtomicUsize::new(0);
    static ORIG_LIST_PROC: AtomicUsize = AtomicUsize::new(0);
    static ORIG_BTN_PROC: AtomicUsize = AtomicUsize::new(0);
    static ORIG_PREVIEW_PROC: AtomicUsize = AtomicUsize::new(0);
    static LOADING_MORE_HITS: AtomicBool = AtomicBool::new(false);
    static HYDRATE_VISIBLE_POSTED: AtomicBool = AtomicBool::new(false);

    const WM_MOUSEWHEEL_MSG: u32 = 0x020A;
    const MK_CONTROL_FLAG: usize = 0x0008;
    const WS_HSCROLL_FLAG: u32 = 0x0010_0000;
    const SWP_FRAMECHANGED_FLAG: u32 = 0x0020;
    const SWP_NOMOVE_FLAG: u32 = 0x0002;
    const SWP_NOSIZE_FLAG: u32 = 0x0001;
    const SWP_NOZORDER_FLAG: u32 = 0x0004;

    fn is_tabular_path(raw_path: &str) -> bool {
        let real = raw_path
            .split_once("!/")
            .map(|(_, inner)| inner)
            .unwrap_or(raw_path);
        let ext = Path::new(real)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        matches!(
            ext.as_str(),
            "xlsx" | "xls" | "xlsb" | "xlsm" | "ods" | "et" | "csv" | "tsv"
        )
    }

    thread_local! {
        static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn default_db_path() -> PathBuf {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let new_dir = PathBuf::from(&local).join("WispSeek");
            let new_db = new_dir.join("index.db");
            if !new_db.exists() {
                // Seamless one-time migration from legacy SuoWen or DocSift index directory
                for legacy_name in ["SuoWen", "DocSift"] {
                    let old_dir = PathBuf::from(&local).join(legacy_name);
                    let old_db = old_dir.join("index.db");
                    if old_db.is_file() && fs::create_dir_all(&new_dir).is_ok() {
                        let _ = fs::copy(&old_db, &new_db);
                        for suffix in ["index.db-wal", "index.db-shm"] {
                            let old_aux = old_dir.join(suffix);
                            if old_aux.is_file() {
                                let _ = fs::copy(&old_aux, new_dir.join(suffix));
                            }
                        }
                        break;
                    }
                }
            }
            return new_db;
        }
        PathBuf::from("wispseek-index.db")
    }

    fn worker_exe_for_gui() -> Option<PathBuf> {
        let gui_exe = current_worker_executable()?;
        let sibling = gui_exe.with_file_name("wispseek.exe");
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

    fn format_count(n: usize) -> String {
        let s = n.to_string();
        let bytes = s.as_bytes();
        let mut out = String::with_capacity(s.len() + s.len() / 3);
        for (i, &b) in bytes.iter().enumerate() {
            if i > 0 && (bytes.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(b as char);
        }
        out
    }

    fn format_unix_mtime(mtime: f64) -> String {
        if mtime <= 0.0 {
            return String::new();
        }
        let secs = mtime as i64;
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

    unsafe fn detect_window_dpi(hwnd: HWND) -> i32 {
        let u32_mod = LoadLibraryW(to_wide("user32.dll").as_ptr());
        if !u32_mod.is_null() {
            if let Some(f) = GetProcAddress(u32_mod, c"GetDpiForWindow".as_ptr().cast()) {
                type GetDpiFn = unsafe extern "system" fn(HWND) -> u32;
                let get_dpi: GetDpiFn = std::mem::transmute(f);
                let d = get_dpi(hwnd) as i32;
                if (72..=384).contains(&d) {
                    return d;
                }
            }
        }
        let hdc = GetDC(hwnd);
        let d = if !hdc.is_null() {
            let v = GetDeviceCaps(hdc, LOGPIXELSX as i32);
            ReleaseDC(hwnd, hdc);
            v
        } else {
            96
        };
        if (72..=384).contains(&d) {
            d
        } else {
            96
        }
    }

    unsafe fn make_font(face: &str, px_96: i32, weight: i32, dpi: i32) -> HFONT {
        let wface = to_wide(face);
        CreateFontW(
            -dip(px_96, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            wface.as_ptr(),
        )
    }

    fn date_labels(en: bool) -> [&'static str; 5] {
        if en {
            [
                "Any time",
                "Today",
                "Past 7 days",
                "Past 30 days",
                "Past year",
            ]
        } else {
            ["全部时间", "今天", "近 7 天", "近 30 天", "近 1 年"]
        }
    }

    fn sort_labels(en: bool) -> [&'static str; 4] {
        if en {
            ["Relevance", "Newest", "Largest", "Filename"]
        } else {
            ["按相关度", "最新修改", "文件大小", "按文件名"]
        }
    }

    fn tab_labels(en: bool) -> [&'static str; 5] {
        if en {
            ["All", "Documents", "Text & Code", "Images", "Archives"]
        } else {
            ["全部", "办公文档", "纯文本", "图片", "压缩包"]
        }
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
        let initial_diff = cli_args
            .windows(3)
            .find(|w| w[0] == "--diff")
            .map(|w| (PathBuf::from(&w[1]), PathBuf::from(&w[2])));
        let cleanup_old_arg = cli_args.iter().any(|a| a == "--cleanup-old");

        // Clean up any leftover `.old` portable-update binaries in background (zero startup stall).
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(dir) = exe_path.parent().map(Path::to_path_buf) {
                thread::spawn(move || {
                    if cleanup_old_arg {
                        thread::sleep(std::time::Duration::from_millis(350));
                    }
                    wispseek::updater::cleanup_old_binaries(&dir);
                });
            }
        }

        let mut instance_mutex: HANDLE = null_mut();
        if custom_db.is_none() {
            unsafe {
                let mtx_name = to_wide("Local\\WispSeekGuiSingleInstance");
                // When relaunched right after an auto-update swap, briefly wait for the exiting
                // old process to release the single-instance mutex so we never exit spuriously.
                let max_attempts = if cleanup_old_arg { 15 } else { 1 };
                for attempt in 0..max_attempts {
                    instance_mutex = CreateMutexW(null(), 0, mtx_name.as_ptr());
                    if !instance_mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                        if attempt + 1 < max_attempts {
                            CloseHandle(instance_mutex);
                            instance_mutex = null_mut();
                            thread::sleep(std::time::Duration::from_millis(200));
                            continue;
                        }
                        let cls = to_wide("WispSeekMainWindow");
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
                    break;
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
            .map(|v| v.clamp(840, 2400))
            .unwrap_or(1180);
        let init_win_h = store
            .get_setting("ui.win_h")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(540, 1600))
            .unwrap_or(780);
        let init_splitter_pct = store
            .get_setting("ui.splitter_pct")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(22, 78))
            .unwrap_or(52);
        let init_side_by_side = store
            .get_setting("ui.split_layout")
            .ok()
            .flatten()
            .map(|s| s != "stack")
            .unwrap_or(true);
        let init_split_x_pct = store
            .get_setting("ui.split_x_pct")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(26, 64))
            .unwrap_or(38);
        let init_dark_mode = store
            .get_setting("ui.dark_mode")
            .ok()
            .flatten()
            .map(|s| s == "1" || s == "true")
            .unwrap_or(false);
        let init_lang = UiLang::parse_or_os(store.get_setting("ui.lang").ok().flatten().as_deref());
        let init_preview_font_pt = store
            .get_setting("ui.preview_font_pt")
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .map(|v| v.clamp(8, 28))
            .unwrap_or(11);
        let init_quick_launcher = store
            .get_setting("ui.quick_launcher")
            .ok()
            .flatten()
            .map(|s| s != "0" && s != "false")
            .unwrap_or(true);
        let needs_migration_rebuild = store.migrated_needs_rebuild();
        let (init_indexed, init_docs, init_roots) = store
            .status()
            .map(|s| (s.indexed, s.docs, s.roots.len()))
            .unwrap_or((0, 0, 0));

        let shared = Arc::new(Mutex::new(store));
        let api = ApiServer::start(Arc::clone(&shared), 0).ok();
        let watcher_slot: Arc<Mutex<Option<WatchHandle>>> = Arc::new(Mutex::new(None));
        {
            let s_bg = Arc::clone(&shared);
            let w_bg = Arc::clone(&watcher_slot);
            thread::spawn(move || {
                if let Ok(handle) = WatchHandle::start(s_bg, WatchConfig::default()) {
                    if let Ok(mut slot) = w_bg.lock() {
                        *slot = Some(handle);
                    }
                }
            });
        }

        unsafe {
            SetProcessDPIAware();
            ole_initialize();
            let _ = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let icc = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES,
            };
            InitCommonControlsEx(&icc);

            let rich_mod = LoadLibraryW(to_wide("Msftedit.dll").as_ptr());
            let rich_edit_loaded = !rich_mod.is_null();
            let gdip = Gdip::init();

            let hinstance = GetModuleHandleW(null());
            let app_icon = load_app_icon(hinstance);
            let class_name = to_wide("WispSeekMainWindow");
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

            let set_class_name = to_wide("WispSeekSettingsWindow");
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

            let title = to_wide(if init_lang.is_en() {
                "WispSeek"
            } else {
                "WispSeek 轻觅"
            });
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

            let dpi = detect_window_dpi(hwnd);
            let font_body = make_font("Microsoft YaHei UI", 14, 400, dpi);
            let font_bold = make_font("Microsoft YaHei UI", 14, 600, dpi);
            let font_search = make_font("Microsoft YaHei UI", 17, 400, dpi);
            let font_small = make_font("Microsoft YaHei UI", 13, 400, dpi);
            let font_small_bold = make_font("Microsoft YaHei UI", 13, 600, dpi);
            let font_badge = make_font("Segoe UI", 11, 700, dpi);
            let font_heading = make_font("Microsoft YaHei UI", 17, 600, dpi);
            let font_mono = make_font("Consolas", 14, 400, dpi);

            let edit_cls = to_wide("EDIT");
            let btn_cls = to_wide("BUTTON");
            let static_cls = to_wide("STATIC");

            // Command Band: Hero Search input + Clear (x) + 3 restrained actions
            let hwnd_search = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                0,
                0,
                400,
                28,
                hwnd,
                ID_SEARCH_EDIT as _,
                hinstance,
                null(),
            );
            let hwnd_btn_clear = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | BS_OWNERDRAW as u32,
                0,
                0,
                24,
                24,
                hwnd,
                ID_BTN_CLEAR as _,
                hinstance,
                null(),
            );
            let hwnd_btn_search = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("搜索").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                68,
                34,
                hwnd,
                ID_BTN_SEARCH as _,
                hinstance,
                null(),
            );
            let hwnd_btn_rescan = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("更新索引").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                92,
                38,
                hwnd,
                ID_BTN_RESCAN as _,
                hinstance,
                null(),
            );
            let hwnd_btn_settings = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("索引目录").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                88,
                38,
                hwnd,
                ID_BTN_SETTINGS as _,
                hinstance,
                null(),
            );
            let hwnd_btn_more = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                38,
                38,
                hwnd,
                ID_BTN_MORE as _,
                hinstance,
                null(),
            );

            // Filter Rail: 5 Architectural Underline Category Tabs + Right Precision Controls
            let mut hwnd_tabs: [HWND; 5] = [null_mut(); 5];
            for (idx, lbl) in tab_labels(init_lang.is_en()).iter().enumerate() {
                hwnd_tabs[idx] = CreateWindowExW(
                    0,
                    btn_cls.as_ptr(),
                    to_wide(lbl).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                    0,
                    0,
                    72,
                    34,
                    hwnd,
                    (ID_TAB_ALL + idx) as _,
                    hinstance,
                    null(),
                );
            }
            let hwnd_chk_name_only = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("仅文件名").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                84,
                28,
                hwnd,
                ID_CHK_NAME_ONLY as _,
                hinstance,
                null(),
            );
            let hwnd_btn_date = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("全部时间").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                96,
                28,
                hwnd,
                ID_BTN_DATE_MENU as _,
                hinstance,
                null(),
            );
            let hwnd_btn_sort = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("按相关度").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                104,
                28,
                hwnd,
                ID_BTN_SORT_MENU as _,
                hinstance,
                null(),
            );
            let hwnd_btn_layout = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(if init_side_by_side {
                    "上下分栏"
                } else {
                    "左右分栏"
                })
                .as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                76,
                28,
                hwnd,
                ID_BTN_LAYOUT as _,
                hinstance,
                null(),
            );

            // Virtual Results Ledger / Multi-line Card Feed
            let list_style = WS_CHILD
                | WS_TABSTOP
                | LVS_REPORT
                | LVS_OWNERDATA
                | LVS_SHOWSELALWAYS
                | if init_side_by_side {
                    LVS_NOCOLUMNHEADER
                } else {
                    0
                };
            let hwnd_list = CreateWindowExW(
                0,
                WC_LISTVIEWW,
                to_wide("").as_ptr(),
                list_style,
                0,
                0,
                1000,
                300,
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
            set_listview_row_height(hwnd_list, dip(if init_side_by_side { 92 } else { 34 }, dpi));
            insert_column(hwnd_list, 0, "文件名", dip(230, dpi), LVCFMT_LEFT);
            insert_column(hwnd_list, 1, "命中片段", dip(360, dpi), LVCFMT_LEFT);
            insert_column(hwnd_list, 2, "大小", dip(84, dpi), LVCFMT_RIGHT);
            insert_column(hwnd_list, 3, "修改时间", dip(136, dpi), LVCFMT_RIGHT);
            insert_column(hwnd_list, 4, "所在路径", dip(260, dpi), LVCFMT_LEFT);
            let hwnd_header = SendMessageW(hwnd_list, LVM_GETHEADER_VAL, 0, 0) as HWND;

            // Empty-state onboarding CTAs (only visible when 0 folders are configured)
            let hwnd_btn_empty_quick = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("极速开始（桌面 + 文档 + 下载）").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                228,
                36,
                hwnd,
                ID_BTN_EMPTY_QUICK_START as _,
                hinstance,
                null(),
            );
            let hwnd_btn_empty_add = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("自选目录 / 全盘...").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                146,
                36,
                hwnd,
                ID_BTN_EMPTY_ADD_ROOT as _,
                hinstance,
                null(),
            );

            // Preview In-Document Find Bar controls (toggled via Ctrl+F in preview / Ctrl+Shift+F / Find button)
            let hwnd_btn_pfind_toggle = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("页内查找").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                66,
                26,
                hwnd,
                ID_BTN_PREVIEW_FIND_TOGGLE as _,
                hinstance,
                null(),
            );
            let hwnd_pfind_edit = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                0,
                0,
                220,
                20,
                hwnd,
                ID_PREVIEW_FIND_EDIT as _,
                hinstance,
                null(),
            );
            let pfind_cue = to_wide("在当前文档内查找... (Enter 下一处 · Esc 关闭)");
            SendMessageW(
                hwnd_pfind_edit,
                EM_SETCUEBANNER_VAL,
                1,
                pfind_cue.as_ptr() as isize,
            );
            let hwnd_btn_pfind_prev = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                24,
                24,
                hwnd,
                ID_BTN_PFIND_PREV as _,
                hinstance,
                null(),
            );
            let hwnd_btn_pfind_next = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                24,
                24,
                hwnd,
                ID_BTN_PFIND_NEXT as _,
                hinstance,
                null(),
            );
            let hwnd_btn_pfind_close = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                24,
                24,
                hwnd,
                ID_BTN_PFIND_CLOSE as _,
                hinstance,
                null(),
            );

            // Document Dossier Header + Reading Mode Tabs + Match/Page Navigation
            let hwnd_btn_open_file = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("打开文件").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                76,
                28,
                hwnd,
                ID_BTN_OPEN_FILE as _,
                hinstance,
                null(),
            );
            let hwnd_btn_mode_full = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("全文预览").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                76,
                32,
                hwnd,
                ID_BTN_MODE_FULL as _,
                hinstance,
                null(),
            );
            let hwnd_btn_mode_matches = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("命中汇总").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                96,
                32,
                hwnd,
                ID_BTN_MODE_MATCHES as _,
                hinstance,
                null(),
            );
            let hwnd_btn_mode_visual = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("原页预览").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                76,
                32,
                hwnd,
                ID_BTN_MODE_VISUAL as _,
                hinstance,
                null(),
            );
            let hwnd_btn_page_prev = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("上一页").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                72,
                26,
                hwnd,
                ID_BTN_PAGE_PREV as _,
                hinstance,
                null(),
            );
            let hwnd_btn_page_next = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("下一页").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                72,
                26,
                hwnd,
                ID_BTN_PAGE_NEXT as _,
                hinstance,
                null(),
            );

            // Inspector Bar ghost actions
            let hwnd_btn_matches = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                76,
                28,
                hwnd,
                ID_BTN_MATCH_LIST as _,
                hinstance,
                null(),
            );
            let hwnd_btn_prev = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("上一处").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                74,
                28,
                hwnd,
                ID_BTN_PREV_MATCH as _,
                hinstance,
                null(),
            );
            let hwnd_btn_next = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("下一处").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                74,
                28,
                hwnd,
                ID_BTN_NEXT_MATCH as _,
                hinstance,
                null(),
            );
            let hwnd_btn_open_dir = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("打开目录").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                78,
                28,
                hwnd,
                ID_BTN_OPEN_DIR as _,
                hinstance,
                null(),
            );
            let hwnd_btn_copy_all = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("复制全文").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                78,
                28,
                hwnd,
                ID_BTN_COPY_ALL as _,
                hinstance,
                null(),
            );
            let hwnd_btn_doc_diff = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("对比").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                60,
                28,
                hwnd,
                ID_BTN_DOC_DIFF as _,
                hinstance,
                null(),
            );

            // Document Reader Pane (RichEdit with automatic word wrap so highlights never hide off right edge)
            let preview_cls = if rich_edit_loaded {
                to_wide("RICHEDIT50W")
            } else {
                edit_cls.clone()
            };
            let hwnd_preview = CreateWindowExW(
                0,
                preview_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                0,
                0,
                1000,
                240,
                hwnd,
                ID_PREVIEW as _,
                hinstance,
                null(),
            );
            if rich_edit_loaded {
                // Target device (0, 0) enables true viewport word wrapping in RichEdit 5.0
                SendMessageW(hwnd_preview, EM_SETTARGETDEVICE_MSG, 0, 0);
            }
            let pm = dip(20, dpi) as usize;
            SendMessageW(
                hwnd_preview,
                EM_SETMARGINS_VAL,
                EC_LR_MARGINS,
                ((pm << 16) | pm) as isize,
            );
            let prev_preview = SetWindowLongPtrW(
                hwnd_preview,
                GWLP_WNDPROC,
                preview_subclass_proc as *const () as usize as isize,
            );
            ORIG_PREVIEW_PROC.store(prev_preview as usize, Ordering::Relaxed);

            // Optional PDF / Image proof thumbnail
            let hwnd_thumb = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("").as_ptr(),
                WS_CHILD | SS_BITMAP_VAL | SS_CENTERIMAGE_VAL | SS_REALSIZECONTROL_VAL,
                0,
                0,
                232,
                240,
                hwnd,
                ID_THUMB_PANE as _,
                hinstance,
                null(),
            );

            // Apply fonts cleanly
            SendMessageW(hwnd_search, WM_SETFONT, font_search as usize, 1);
            SendMessageW(hwnd_btn_search, WM_SETFONT, font_bold as usize, 1);
            SendMessageW(hwnd_btn_rescan, WM_SETFONT, font_body as usize, 1);
            SendMessageW(hwnd_btn_empty_add, WM_SETFONT, font_bold as usize, 1);
            for ctrl in [
                hwnd_btn_settings,
                hwnd_tabs[0],
                hwnd_tabs[1],
                hwnd_tabs[2],
                hwnd_tabs[3],
                hwnd_tabs[4],
                hwnd_list,
                hwnd_preview,
            ] {
                SendMessageW(ctrl, WM_SETFONT, font_body as usize, 1);
            }
            for ctrl in [
                hwnd_chk_name_only,
                hwnd_btn_date,
                hwnd_btn_sort,
                hwnd_btn_layout,
                hwnd_btn_open_file,
                hwnd_btn_mode_full,
                hwnd_btn_mode_matches,
                hwnd_btn_mode_visual,
                hwnd_btn_pfind_toggle,
                hwnd_pfind_edit,
                hwnd_btn_page_prev,
                hwnd_btn_page_next,
                hwnd_btn_matches,
                hwnd_btn_prev,
                hwnd_btn_next,
                hwnd_btn_open_dir,
                hwnd_btn_copy_all,
                hwnd_btn_doc_diff,
            ] {
                SendMessageW(ctrl, WM_SETFONT, font_small as usize, 1);
            }
            if !hwnd_header.is_null() {
                SendMessageW(hwnd_header, WM_SETFONT, font_small_bold as usize, 1);
            }

            // Subclass search box, virtual ListView, and all owner-drawn buttons for hover/focus craft
            let orig_search_raw = SetWindowLongPtrW(
                hwnd_search,
                GWLP_WNDPROC,
                search_subclass_proc as *const () as isize,
            );
            ORIG_SEARCH_PROC.store(orig_search_raw as usize, Ordering::Relaxed);
            let orig_list_raw = SetWindowLongPtrW(
                hwnd_list,
                GWLP_WNDPROC,
                list_subclass_proc as *const () as isize,
            );
            ORIG_LIST_PROC.store(orig_list_raw as usize, Ordering::Relaxed);
            for b in [
                hwnd_btn_clear,
                hwnd_btn_search,
                hwnd_btn_rescan,
                hwnd_btn_settings,
                hwnd_btn_more,
                hwnd_tabs[0],
                hwnd_tabs[1],
                hwnd_tabs[2],
                hwnd_tabs[3],
                hwnd_tabs[4],
                hwnd_chk_name_only,
                hwnd_btn_date,
                hwnd_btn_sort,
                hwnd_btn_layout,
                hwnd_btn_empty_quick,
                hwnd_btn_empty_add,
                hwnd_btn_open_file,
                hwnd_btn_mode_full,
                hwnd_btn_mode_matches,
                hwnd_btn_mode_visual,
                hwnd_btn_pfind_toggle,
                hwnd_btn_pfind_prev,
                hwnd_btn_pfind_next,
                hwnd_btn_pfind_close,
                hwnd_btn_page_prev,
                hwnd_btn_page_next,
                hwnd_btn_matches,
                hwnd_btn_prev,
                hwnd_btn_next,
                hwnd_btn_open_dir,
                hwnd_btn_copy_all,
                hwnd_btn_doc_diff,
            ] {
                let prev =
                    SetWindowLongPtrW(b, GWLP_WNDPROC, btn_subclass_proc as *const () as isize);
                if ORIG_BTN_PROC.load(Ordering::Relaxed) == 0 && prev != 0 {
                    ORIG_BTN_PROC.store(prev as usize, Ordering::Relaxed);
                }
            }

            add_tray_icon(hwnd);
            let _ = RegisterHotKey(hwnd, HOTKEY_ALT_Q, MOD_ALT, b'Q' as u32);
            let init_brushes = ThemeBrushes::create(palette(init_dark_mode));

            STATE.with(|cell| {
                *cell.borrow_mut() = Some(AppState {
                    store: shared,
                    watcher: watcher_slot,
                    _api: api,
                    hits: Vec::new(),
                    active_query: String::new(),
                    active_filter: SearchFilter::default(),
                    highlight_terms: Vec::new(),
                    active_regex: None,
                    match_entries: Vec::new(),
                    current_match_idx: 0,
                    selected_hit_idx: None,
                    preview_req_id: 0,
                    preview_pending: Arc::new(Mutex::new(None)),
                    preview_cache: Vec::new(),
                    preview_mode: PreviewMode::FullText,
                    current_hit: None,
                    current_full_text: String::new(),
                    current_is_code: false,
                    current_is_table: false,
                    preview_font_pt: init_preview_font_pt,
                    current_pdf_page: 0,
                    current_pdf_page_count: 0,
                    current_has_visual: false,
                    history_items: Vec::new(),
                    saved_views: Vec::new(),
                    total_hits: 0,
                    indexed_count: init_indexed,
                    docs_count: init_docs,
                    roots_count: init_roots,
                    last_query_ms: 0.0,
                    paused: false,
                    scanning: false,
                    opt_name_only: false,
                    opt_regex: false,
                    opt_semantic: false,
                    active_tab: 0,
                    date_idx: 0,
                    sort_idx: 0,
                    ext_filter: String::new(),
                    rich_edit_loaded,
                    dark_mode: init_dark_mode,
                    lang: init_lang,
                    dpi,
                    thumb_visible: false,
                    thumb_hbitmap: null_mut(),
                    gdip,
                    pdfium_mod: null_mut(),
                    pdfium_inited: false,
                    side_by_side: init_side_by_side,
                    split_x_pct: init_split_x_pct,
                    splitter_x: 420,
                    quick_launcher_mode: init_quick_launcher,
                    vec_build_msg: Arc::new(Mutex::new(String::new())),
                    search_gen: 0,
                    search_gen_atomic: Arc::new(AtomicU64::new(0)),
                    searching: false,
                    searching_query: String::new(),
                    hydrating_gen: 0,
                    search_pending: Arc::new(Mutex::new(None)),
                    snippet_updates: Arc::new(Mutex::new(Vec::new())),
                    snippet_text_cache: Arc::new(Mutex::new(Vec::new())),
                    hydrated_ids: std::collections::HashSet::new(),
                    hydrate_anchor_row: 0,
                    load_more_pending: Arc::new(Mutex::new(None)),
                    pending_focus_path: None,
                    db_path_str: db_path.to_string_lossy().into_owned(),
                    semantic_pending: Arc::new(Mutex::new(None)),
                    available_update: None,
                    update_check_slot: Arc::new(Mutex::new(None)),
                    update_checking: false,
                    rc_update_pill: Cell::new(zeroed()),
                    facet_ext: None,
                    facet_dir: None,
                    facet_chips: RefCell::new(Vec::new()),
                    hovered_facet_idx: None,
                    rc_facet_bar: zeroed(),
                    preview_find_open: false,
                    preview_find_query: String::new(),
                    preview_find_layout: crate::preview_find::PreviewFindLayout::default(),
                    search_focused: true,
                    hovered_ctrl: null_mut(),
                    hovered_row: -1,
                    splitter_hovered: false,
                    splitter_pct: init_splitter_pct,
                    dragging_splitter: false,
                    rc_command_band: zeroed(),
                    rc_search_box: zeroed(),
                    rc_filter_rail: zeroed(),
                    rc_cat_track: zeroed(),
                    rc_mode_track: zeroed(),
                    rc_list_area: zeroed(),
                    splitter_y: 380,
                    rc_dossier_header: zeroed(),
                    rc_inspector_bar: zeroed(),
                    rc_preview_area: zeroed(),
                    rc_thumb_area: zeroed(),
                    footer_y: 740,
                    inspector_title: String::new(),
                    inspector_path: String::new(),
                    inspector_badge_path: String::new(),
                    inspector_meta: String::new(),
                    status_override: None,
                    brushes: init_brushes,
                    hwnd_main: hwnd,
                    hwnd_search,
                    hwnd_btn_clear,
                    hwnd_btn_search,
                    hwnd_btn_rescan,
                    hwnd_btn_settings,
                    hwnd_btn_more,
                    hwnd_tabs,
                    hwnd_chk_name_only,
                    hwnd_btn_date,
                    hwnd_btn_sort,
                    hwnd_btn_layout,
                    hwnd_list,
                    hwnd_header,
                    hwnd_btn_empty_quick,
                    hwnd_btn_empty_add,
                    hwnd_btn_open_file,
                    hwnd_btn_mode_full,
                    hwnd_btn_mode_matches,
                    hwnd_btn_mode_visual,
                    hwnd_btn_pfind_toggle,
                    hwnd_pfind_edit,
                    hwnd_btn_pfind_prev,
                    hwnd_btn_pfind_next,
                    hwnd_btn_pfind_close,
                    hwnd_btn_page_prev,
                    hwnd_btn_page_next,
                    hwnd_btn_matches,
                    hwnd_btn_prev,
                    hwnd_btn_next,
                    hwnd_btn_open_dir,
                    hwnd_btn_copy_all,
                    hwnd_btn_doc_diff,
                    ctx_diff_suggested_path: None,
                    hwnd_preview,
                    hwnd_thumb,
                    font_body,
                    font_bold,
                    font_search,
                    font_small,
                    font_small_bold,
                    font_badge,
                    font_heading,
                    font_mono,
                    last_scan_msg: Arc::new(Mutex::new(String::new())),
                    scan_progress_msg: Arc::new(Mutex::new(String::new())),
                    cancel_scan: Arc::new(AtomicBool::new(false)),
                    settings_dlg: None,
                });
            });

            apply_theme(hwnd, init_dark_mode);
            apply_language(hwnd, init_lang, false);
            reset_preview_welcome();
            update_action_enabled_states();
            layout_controls(hwnd);
            if let Some(ref dir_path) = initial_path {
                apply_initial_path_filter(dir_path);
            }
            if needs_migration_rebuild && init_roots > 0 {
                set_status_override(Some(if init_lang.is_en() {
                    "Upgraded to compact contentless FTS5 + segmented CJK index; rebuilding in background...".to_string()
                } else {
                    "索引引擎已升级为精简无冗余存储 + 精准中文分词，正在后台自动重建索引..."
                        .to_string()
                }));
                trigger_background_scan();
            }
            refresh_index_counts();
            schedule_opt_in_auto_update_check();
            if let Some((ref dl, ref dr)) = initial_diff {
                crate::diff_ui::open_diff_window(
                    hwnd,
                    Some(dl.clone()),
                    Some(dr.clone()),
                    init_dark_mode,
                    init_lang.is_en(),
                    dpi,
                );
            } else {
                SetFocus(hwnd_search);
            }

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
                if let Some(mut st) = cell.borrow_mut().take() {
                    if let Ok(mut w) = st.watcher.lock() {
                        if let Some(old) = w.take() {
                            old.stop_async();
                        }
                    }
                    if !st.thumb_hbitmap.is_null() {
                        DeleteObject(st.thumb_hbitmap as HGDIOBJ);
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
                    st.brushes.destroy();
                    for f in [
                        st.font_body,
                        st.font_bold,
                        st.font_search,
                        st.font_small,
                        st.font_small_bold,
                        st.font_badge,
                        st.font_heading,
                        st.font_mono,
                    ] {
                        if !f.is_null() {
                            DeleteObject(f as HGDIOBJ);
                        }
                    }
                }
            });
            if !instance_mutex.is_null() {
                CloseHandle(instance_mutex);
            }
            ole_uninitialize();
        }

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Subclass procedures for silky hover, focus ring, and custom-drawn header
    // -------------------------------------------------------------------------

    unsafe extern "system" fn search_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let orig_ptr = ORIG_SEARCH_PROC.load(Ordering::Relaxed);
        match msg {
            WM_SETFOCUS | WM_KILLFOCUS => {
                let focused = msg == WM_SETFOCUS;
                let main_rc = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return None;
                    };
                    let st = b.as_mut()?;
                    st.search_focused = focused;
                    Some((st.hwnd_main, st.rc_search_box, st.hwnd_btn_clear))
                });
                if let Some((hm, rc, h_clear)) = main_rc {
                    InvalidateRect(hm, &rc, 0);
                    InvalidateRect(hwnd, null(), 1);
                    if !h_clear.is_null() {
                        InvalidateRect(h_clear, null(), 0);
                    }
                }
            }
            WM_KEYDOWN => {
                let vk = wparam as u16;
                if vk == VK_DOWN || vk == VK_UP {
                    let step_info = STATE.with(|c| {
                        let Ok(b) = c.try_borrow() else {
                            return None;
                        };
                        let st = b.as_ref()?;
                        if st.hits.is_empty() {
                            return None;
                        }
                        let next_idx = match st.selected_hit_idx {
                            None => 0,
                            Some(cur) if vk == VK_DOWN => (cur + 1).min(st.hits.len() - 1),
                            Some(cur) => cur.saturating_sub(1),
                        };
                        Some((st.hwnd_list, st.selected_hit_idx, next_idx))
                    });
                    if let Some((hl, prev_idx, next_idx)) = step_info {
                        // Move selection & scroll into view without stealing focus from search input!
                        if let Some(prev) = prev_idx {
                            if prev != next_idx {
                                let mut clr: LVITEMW = zeroed();
                                clr.stateMask = LVIS_SELECTED | 0x0001;
                                clr.state = 0;
                                SendMessageW(hl, 0x102B, prev, &clr as *const _ as isize);
                            }
                        }
                        let mut lv: LVITEMW = zeroed();
                        lv.stateMask = LVIS_SELECTED | 0x0001;
                        lv.state = LVIS_SELECTED | 0x0001;
                        SendMessageW(hl, 0x102B, next_idx, &lv as *const _ as isize);
                        SendMessageW(hl, LVM_ENSUREVISIBLE_MSG, next_idx, 0);
                        show_preview_for_index(next_idx);
                        return 0;
                    }
                } else if vk == VK_RETURN {
                    let typed = get_window_text(hwnd);
                    let action = STATE.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|b| {
                                b.as_ref().map(|s| {
                                    let needs_search = !typed.trim().is_empty()
                                        && (typed.trim() != s.active_query.trim()
                                            || s.hits.is_empty()
                                            || s.searching);
                                    (needs_search, !s.hits.is_empty())
                                })
                            })
                            .unwrap_or((true, false))
                    });
                    if action.0 {
                        perform_search();
                        return 0;
                    } else if action.1 {
                        let shift = (GetKeyState(VK_SHIFT as i32) & (0x8000u16 as i16)) != 0;
                        open_selected_hit(shift);
                        return 0;
                    }
                    return 0;
                }
            }
            _ => {}
        }
        if orig_ptr != 0 {
            let f: WNDPROC = std::mem::transmute::<usize, WNDPROC>(orig_ptr);
            CallWindowProcW(f, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    unsafe extern "system" fn btn_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let orig_ptr = ORIG_BTN_PROC.load(Ordering::Relaxed);
        match msg {
            WM_MOUSEMOVE => {
                let changed = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return false;
                    };
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if let Some(ref mut dlg) = st.settings_dlg {
                        if dlg.hovered_btn != hwnd && hwnd != st.hwnd_main {
                            let id = windows_sys::Win32::UI::WindowsAndMessaging::GetDlgCtrlID(hwnd)
                                as usize;
                            if (ID_SET_ROOTS_LIST..=ID_SET_BTN_UPDATE_SOURCE).contains(&id) {
                                dlg.hovered_btn = hwnd;
                                return true;
                            }
                        }
                    }
                    if st.hovered_ctrl != hwnd {
                        st.hovered_ctrl = hwnd;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_MOUSELEAVE_MSG => {
                let was = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return false;
                    };
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if let Some(ref mut dlg) = st.settings_dlg {
                        if dlg.hovered_btn == hwnd {
                            dlg.hovered_btn = null_mut();
                            return true;
                        }
                    }
                    if st.hovered_ctrl == hwnd {
                        st.hovered_ctrl = null_mut();
                        true
                    } else {
                        false
                    }
                });
                if was {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            _ => {}
        }
        if orig_ptr != 0 {
            let f: WNDPROC = std::mem::transmute::<usize, WNDPROC>(orig_ptr);
            CallWindowProcW(f, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    unsafe extern "system" fn list_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let orig_ptr = ORIG_LIST_PROC.load(Ordering::Relaxed);
        match msg {
            WM_NOTIFY if lparam != 0 => {
                let hdr = &*(lparam as *const NMHDR);
                let is_header = STATE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| {
                            b.as_ref()
                                .map(|s| !s.hwnd_header.is_null() && hdr.hwndFrom == s.hwnd_header)
                        })
                        .unwrap_or(false)
                });
                if is_header && hdr.code == NM_CUSTOMDRAW {
                    let cd = &*(lparam as *const NMCUSTOMDRAW);
                    return draw_listview_header_item(cd);
                }
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut hti: LVHITTESTINFO = zeroed();
                hti.pt = POINT { x, y };
                let row = SendMessageW(hwnd, LVM_HITTEST, 0, &mut hti as *mut _ as isize) as i32;
                let prev = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return None;
                    };
                    let st = b.as_mut()?;
                    if st.hovered_row != row {
                        let old = st.hovered_row;
                        st.hovered_row = row;
                        Some(old)
                    } else {
                        None
                    }
                });
                if let Some(old_row) = prev {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    invalidate_list_row(hwnd, old_row);
                    invalidate_list_row(hwnd, row);
                }
            }
            WM_MOUSELEAVE_MSG => {
                let old = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return -1;
                    };
                    let Some(st) = b.as_mut() else {
                        return -1;
                    };
                    let prev = st.hovered_row;
                    st.hovered_row = -1;
                    prev
                });
                invalidate_list_row(hwnd, old);
            }
            _ => {}
        }
        if orig_ptr != 0 {
            let f: WNDPROC = std::mem::transmute::<usize, WNDPROC>(orig_ptr);
            CallWindowProcW(f, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    unsafe fn invalidate_list_row(hwnd_list: HWND, row: i32) {
        if row < 0 {
            return;
        }
        let mut rc: RECT = zeroed();
        rc.left = LVIR_BOUNDS as i32;
        if SendMessageW(
            hwnd_list,
            LVM_GETITEMRECT,
            row as usize,
            &mut rc as *mut _ as isize,
        ) != 0
        {
            InvalidateRect(hwnd_list, &rc, 0);
        }
    }

    /// Custom-draws every column of the `SysHeader32` control so Light & Dark headers
    /// are razor-sharp, perfectly legible, aligned with column content, and show sort state.
    unsafe fn draw_listview_header_item(cd: &NMCUSTOMDRAW) -> LRESULT {
        match cd.dwDrawStage {
            CDDS_PREPAINT => {
                // Fill full header background (including trailing blank area after last column)
                let pal = STATE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| palette(s.dark_mode)))
                        .unwrap_or(palette(false))
                });
                let mut hrc: RECT = zeroed();
                GetClientRect(cd.hdr.hwndFrom, &mut hrc);
                fill_solid(cd.hdc, &hrc, pal.chrome_bg);
                draw_hairline(
                    cd.hdc,
                    hrc.left,
                    hrc.bottom - 1,
                    hrc.right,
                    hrc.bottom - 1,
                    pal.hairline,
                );
                (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT_VAL) as LRESULT
            }
            CDDS_POSTPAINT_VAL => {
                let info = STATE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| (palette(s.dark_mode), s.hwnd_list)))
                });
                if let Some((pal, hl)) = info {
                    let mut total_w = 0i32;
                    for col in 0..5usize {
                        total_w += SendMessageW(hl, LVM_GETCOLUMNWIDTH_MSG, col, 0) as i32;
                    }
                    let mut hrc: RECT = zeroed();
                    GetClientRect(cd.hdr.hwndFrom, &mut hrc);
                    if total_w < hrc.right {
                        let tail = RECT {
                            left: total_w,
                            top: hrc.top,
                            right: hrc.right,
                            bottom: hrc.bottom,
                        };
                        fill_solid(cd.hdc, &tail, pal.chrome_bg);
                        draw_hairline(
                            cd.hdc,
                            tail.left,
                            tail.bottom - 1,
                            tail.right,
                            tail.bottom - 1,
                            pal.hairline,
                        );
                    }
                }
                CDRF_DODEFAULT as LRESULT
            }
            CDDS_ITEMPREPAINT => {
                let col_idx = cd.dwItemSpec;
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        let st = b.as_ref()?;
                        Some((
                            palette(st.dark_mode),
                            st.font_small_bold,
                            st.sort_idx,
                            st.dpi,
                            st.gdip.as_ref().map(|g| g as *const Gdip),
                        ))
                    })
                });
                let Some((pal, font, sort_idx, dpi, gdip_ptr)) = info else {
                    return CDRF_DODEFAULT as LRESULT;
                };
                let hdc = cd.hdc;
                let rc = cd.rc;
                let pressed = (cd.uItemState & ODS_SELECTED) != 0;
                fill_solid(
                    hdc,
                    &rc,
                    if pressed {
                        pal.surface_hover
                    } else {
                        pal.chrome_bg
                    },
                );
                // Bottom structural hairline & subtle vertical divider
                draw_hairline(
                    hdc,
                    rc.left,
                    rc.bottom - 1,
                    rc.right,
                    rc.bottom - 1,
                    pal.hairline,
                );
                if col_idx < 4 {
                    draw_hairline(
                        hdc,
                        rc.right - 1,
                        rc.top + dip(7, dpi),
                        rc.right - 1,
                        rc.bottom - dip(7, dpi),
                        pal.hairline,
                    );
                }

                // Read header text
                let mut text_buf = [0u16; 64];
                let mut hdi: HdItemW = zeroed();
                hdi.mask = HDI_TEXT;
                hdi.psz_text = text_buf.as_mut_ptr();
                hdi.cch_text_max = text_buf.len() as i32;
                SendMessageW(
                    cd.hdr.hwndFrom,
                    HDM_GETITEMW,
                    col_idx,
                    &mut hdi as *mut _ as isize,
                );
                let len = text_buf.iter().position(|&c| c == 0).unwrap_or(0);

                // Highlight the active sort column
                let is_sorted_col = matches!((sort_idx, col_idx), (1, 3) | (2, 2) | (3, 0));
                let right_align = col_idx == 2 || col_idx == 3;
                let pad_x = dip(12, dpi);
                let mut trc = RECT {
                    left: rc.left + if col_idx == 0 { dip(14, dpi) } else { pad_x },
                    top: rc.top,
                    right: rc.right
                        - pad_x
                        - if is_sorted_col && right_align {
                            dip(14, dpi)
                        } else {
                            0
                        },
                    bottom: rc.bottom - 1,
                };
                let old_f = SelectObject(hdc, font as HGDIOBJ);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(
                    hdc,
                    if is_sorted_col {
                        pal.accent
                    } else {
                        pal.ink_secondary
                    },
                );
                let align = if right_align { DT_RIGHT } else { DT_LEFT };
                DrawTextW(
                    hdc,
                    text_buf.as_ptr(),
                    len as i32,
                    &mut trc,
                    align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(hdc, old_f);

                if is_sorted_col {
                    if let Some(gp) = gdip_ptr {
                        let cx = if right_align {
                            (rc.right - dip(10, dpi)) as f32
                        } else {
                            (rc.right - dip(14, dpi)) as f32
                        };
                        let cy = ((rc.top + rc.bottom) as f32) * 0.5;
                        (*gp).draw_chevron(hdc, cx, cy, dip(7, dpi) as f32, 2, pal.accent);
                    }
                }
                CDRF_SKIPDEFAULT as LRESULT
            }
            _ => CDRF_DODEFAULT as LRESULT,
        }
    }

    /// Custom-draws a complete ListView row: 3px accent rail, micro file-type badge,
    /// highlighted matched snippet, right-aligned tabular size/date, and smart ellipsis path.
    unsafe fn draw_listview_row(lvcd: &NMLVCUSTOMDRAW) -> LRESULT {
        let nmcd = &lvcd.nmcd;
        match nmcd.dwDrawStage {
            CDDS_PREPAINT => (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT_VAL) as LRESULT,
            CDDS_POSTPAINT_VAL => {
                // Cleanly paint empty space below the last row so theme vertical grid artifacts never appear.
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        let st = b.as_ref()?;
                        Some((
                            palette(st.dark_mode),
                            st.side_by_side,
                            st.hwnd_list,
                            st.hits.len(),
                        ))
                    })
                });
                if let Some((pal, side_by_side, hl, cnt)) = info {
                    let mut list_rc: RECT = zeroed();
                    GetClientRect(hl, &mut list_rc);
                    if cnt > 0 {
                        let mut last_rc = RECT {
                            left: LVIR_BOUNDS as i32,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        };
                        if SendMessageW(
                            hl,
                            LVM_GETITEMRECT,
                            cnt - 1,
                            &mut last_rc as *mut _ as isize,
                        ) != 0
                            && last_rc.bottom < list_rc.bottom
                        {
                            let blank = RECT {
                                left: 0,
                                top: last_rc.bottom,
                                right: list_rc.right,
                                bottom: list_rc.bottom,
                            };
                            fill_solid(
                                nmcd.hdc,
                                &blank,
                                if side_by_side {
                                    pal.sidebar_bg
                                } else {
                                    pal.surface
                                },
                            );
                        }
                    }
                }
                CDRF_DODEFAULT as LRESULT
            }
            CDDS_ITEMPREPAINT => {
                let row = nmcd.dwItemSpec;
                let row_data = STATE.with(|c| {
                    let Ok(mut b) = c.try_borrow_mut() else {
                        return None;
                    };
                    let st = b.as_mut()?;
                    let hit = st.hits.get(row)?.clone();
                    let need_more = row + 40 >= st.hits.len()
                        && st.hits.len() < st.total_hits.min(MAX_GUI_HITS);
                    let need_hydrate_row = !st.active_filter.name_only
                        && hit.snippet.is_empty()
                        && !st.hydrated_ids.contains(&hit.id)
                        && matches!(
                            route_extractor(Path::new(&hit.path)),
                            Some(
                                ExtractorKind::Text
                                    | ExtractorKind::Office
                                    | ExtractorKind::Pdf
                                    | ExtractorKind::Archive
                            )
                        );
                    if need_hydrate_row {
                        st.hydrate_anchor_row = row;
                    }
                    let is_hydrating = (st.hydrating_gen == st.search_gen && st.hydrating_gen > 0)
                        || need_hydrate_row;
                    Some((
                        hit,
                        st.highlight_terms.clone(),
                        palette(st.dark_mode),
                        st.side_by_side,
                        st.hovered_row == row as i32,
                        st.hwnd_list,
                        st.hwnd_main,
                        need_more,
                        need_hydrate_row,
                        is_hydrating,
                        st.lang.is_en(),
                        st.dpi,
                        st.font_body,
                        st.font_bold,
                        st.font_small,
                        st.font_badge,
                        st.gdip.as_ref().map(|g| g as *const Gdip),
                    ))
                });
                let Some((
                    hit,
                    terms,
                    pal,
                    side_by_side,
                    hovered,
                    hwnd_list,
                    hwnd_main,
                    need_more,
                    need_hydrate_row,
                    is_hydrating,
                    en,
                    dpi,
                    font_body,
                    font_bold,
                    font_small,
                    font_badge,
                    gdip_ptr,
                )) = row_data
                else {
                    return CDRF_DODEFAULT as LRESULT;
                };
                if need_hydrate_row
                    && HYDRATE_VISIBLE_POSTED
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
                        .is_ok()
                {
                    PostMessageW(hwnd_main, WM_HYDRATE_VISIBLE, 0, 0);
                }
                if need_more
                    && LOADING_MORE_HITS
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
                        .is_ok()
                {
                    PostMessageW(hwnd_main, WM_LOAD_MORE_HITS, 0, 0);
                }

                let hdc = nmcd.hdc;
                let mut row_rc = nmcd.rc;
                if row_rc.right <= row_rc.left || row_rc.bottom <= row_rc.top {
                    row_rc = RECT {
                        left: LVIR_BOUNDS as i32,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    SendMessageW(
                        hwnd_list,
                        LVM_GETITEMRECT,
                        row,
                        &mut row_rc as *mut _ as isize,
                    );
                }
                if row_rc.bottom <= row_rc.top {
                    return CDRF_DODEFAULT as LRESULT;
                }
                let mut list_rc: RECT = zeroed();
                GetClientRect(hwnd_list, &mut list_rc);
                let full_row_rc = RECT {
                    left: row_rc.left.min(0),
                    top: row_rc.top,
                    right: row_rc.right.max(list_rc.right),
                    bottom: row_rc.bottom,
                };

                let selected =
                    SendMessageW(hwnd_list, LVM_GETITEMSTATE, row, LVIS_SELECTED as isize) as u32
                        & LVIS_SELECTED
                        != 0;

                // Side-by-Side Mode: macOS Finder / Notes Sidebar with Inset Rounded Selection Pills
                if side_by_side {
                    fill_solid(hdc, &full_row_rc, pal.sidebar_bg);
                    let inset_x = dip(8, dpi);
                    let inset_y = dip(3, dpi);
                    let pill_rc = RECT {
                        left: full_row_rc.left.max(0) + inset_x,
                        top: full_row_rc.top + inset_y,
                        right: (full_row_rc.right - inset_x).max(full_row_rc.left + dip(40, dpi)),
                        bottom: (full_row_rc.bottom - inset_y).max(full_row_rc.top + dip(20, dpi)),
                    };
                    if selected {
                        if let Some(gp) = gdip_ptr {
                            let rim = if pal.is_dark {
                                Some((pal.accent, 90, 1.0))
                            } else {
                                Some((pal.accent, 36, 1.0))
                            };
                            (*gp).round_rect_alpha(
                                hdc,
                                &pill_rc,
                                dip(10, dpi) as f32,
                                Some((pal.row_selected_bg, 255)),
                                rim,
                            );
                        } else {
                            fill_solid(hdc, &pill_rc, pal.row_selected_bg);
                        }
                    } else if hovered {
                        if let Some(gp) = gdip_ptr {
                            (*gp).round_rect(
                                hdc,
                                &pill_rc,
                                dip(10, dpi) as f32,
                                Some(pal.row_hover_bg),
                                None,
                            );
                        } else {
                            fill_solid(hdc, &pill_rc, pal.row_hover_bg);
                        }
                    } else {
                        // Delicate inset Apple separator (never touches sidebar edges)
                        draw_hairline(
                            hdc,
                            full_row_rc.left.max(0) + dip(18, dpi),
                            full_row_rc.bottom - 1,
                            (full_row_rc.right - dip(18, dpi)).max(dip(24, dpi)),
                            full_row_rc.bottom - 1,
                            pal.row_divider,
                        );
                    }

                    SetBkMode(hdc, TRANSPARENT as i32);
                    let pad_x = dip(18, dpi);
                    let card_l = full_row_rc.left.max(0) + pad_x;
                    let card_r = (full_row_rc.right - pad_x).max(card_l + dip(80, dpi));

                    // Line 1: [BADGE] Filename (semibold) + right-aligned Size
                    let line1_top = full_row_rc.top + dip(9, dpi);
                    let line1_bot = line1_top + dip(20, dpi);
                    let badge = file_badge(&hit.path, pal.is_dark);
                    let bw = dip(32, dpi);
                    let bh = dip(17, dpi);
                    let badge_rc = RECT {
                        left: card_l,
                        top: line1_top + dip(1, dpi),
                        right: card_l + bw,
                        bottom: line1_top + dip(1, dpi) + bh,
                    };
                    if let Some(gp) = gdip_ptr {
                        (*gp).round_rect(hdc, &badge_rc, dip(4, dpi) as f32, Some(badge.bg), None);
                    } else {
                        fill_solid(hdc, &badge_rc, badge.bg);
                    }
                    let old_f = SelectObject(hdc, font_badge as HGDIOBJ);
                    SetTextColor(hdc, badge.fg);
                    let mut bw_txt = to_wide(badge.label);
                    let mut btr = badge_rc;
                    DrawTextW(
                        hdc,
                        bw_txt.as_mut_ptr(),
                        (bw_txt.len() - 1) as i32,
                        &mut btr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );

                    let sz_w = dip(64, dpi);
                    let mut sz_rc = RECT {
                        left: (card_r - sz_w).max(badge_rc.right + dip(10, dpi)),
                        top: line1_top,
                        right: card_r,
                        bottom: line1_bot,
                    };
                    SelectObject(hdc, font_small as HGDIOBJ);
                    SetTextColor(hdc, pal.ink_muted);
                    let sz_wstr = to_wide(&format_size(hit.size));
                    DrawTextW(
                        hdc,
                        sz_wstr.as_ptr(),
                        (sz_wstr.len() - 1) as i32,
                        &mut sz_rc,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );

                    let fname = Path::new(&hit.path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&hit.path);
                    let mut name_rc = RECT {
                        left: badge_rc.right + dip(8, dpi),
                        top: line1_top,
                        right: (sz_rc.left - dip(6, dpi)).max(badge_rc.right + dip(20, dpi)),
                        bottom: line1_bot,
                    };
                    SelectObject(hdc, font_bold as HGDIOBJ);
                    SetTextColor(hdc, pal.ink_primary);
                    let wn = to_wide(fname);
                    DrawTextW(
                        hdc,
                        wn.as_ptr(),
                        (wn.len() - 1) as i32,
                        &mut name_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    // Line 2 & 3: Rich 2-line matched snippet (first line highlighted, second line continuation)
                    let clean_snip = hit
                        .snippet
                        .replace(['\r', '\n', '\t'], " ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let snip_top = line1_bot + dip(4, dpi);
                    let snip_mid = snip_top + dip(18, dpi);
                    let snip_bot = snip_mid + dip(18, dpi);
                    if clean_snip.is_empty() {
                        let is_doc_kind = matches!(
                            route_extractor(Path::new(&hit.path)),
                            Some(
                                ExtractorKind::Text
                                    | ExtractorKind::Office
                                    | ExtractorKind::Pdf
                                    | ExtractorKind::Archive
                            )
                        );
                        let fallback_hint = if let (Some(w), Some(h)) = (hit.width, hit.height) {
                            if en {
                                format!("Image · {w}×{h} (click Page View to inspect)")
                            } else {
                                format!("图片文件 · {w}×{h}（点击右侧「原页预览」查看原图）")
                            }
                        } else if path_visual_kind(&hit.path) == 1 {
                            if en {
                                "Image · Filename match (click Page View)".to_string()
                            } else {
                                "图片文件 · 文件名索引命中（点击右侧查看原图）".to_string()
                            }
                        } else if is_hydrating && is_doc_kind {
                            if en {
                                "Loading matched excerpt...".to_string()
                            } else {
                                "正在提取命中片段...".to_string()
                            }
                        } else if is_doc_kind {
                            if en {
                                "Document matched — click to open full preview".to_string()
                            } else {
                                "正文或路径命中 · 点击查看右侧全文预览".to_string()
                            }
                        } else if en {
                            "Filename index match (press Enter to open)".to_string()
                        } else {
                            "全盘文件名索引命中（非正文格式 · 回车或点击右侧打开）".to_string()
                        };
                        let mut hrc = RECT {
                            left: card_l,
                            top: snip_top,
                            right: card_r,
                            bottom: snip_mid,
                        };
                        SelectObject(hdc, font_small as HGDIOBJ);
                        SetTextColor(hdc, pal.ink_muted);
                        let wf = to_wide(&fallback_hint);
                        DrawTextW(
                            hdc,
                            wf.as_ptr(),
                            (wf.len() - 1) as i32,
                            &mut hrc,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );
                    } else {
                        let approx_chars_per_line =
                            (((card_r - card_l) / dip(13, dpi).max(1)) as usize).clamp(18, 64);
                        let chars: Vec<char> = clean_snip.chars().collect();
                        let split_at = chars.len().min(approx_chars_per_line);
                        let line2_str: String = chars[..split_at].iter().collect();
                        let line3_str: String = if split_at < chars.len() {
                            chars[split_at..].iter().collect()
                        } else {
                            String::new()
                        };
                        let l2_rc = RECT {
                            left: card_l,
                            top: snip_top,
                            right: card_r,
                            bottom: snip_mid,
                        };
                        draw_highlighted_snippet(
                            hdc, &l2_rc, &line2_str, &terms, font_small, font_bold, pal, dpi,
                            gdip_ptr,
                        );
                        if !line3_str.is_empty() {
                            let l3_rc = RECT {
                                left: card_l,
                                top: snip_mid,
                                right: card_r,
                                bottom: snip_bot,
                            };
                            draw_highlighted_snippet(
                                hdc, &l3_rc, &line3_str, &terms, font_small, font_bold, pal, dpi,
                                gdip_ptr,
                            );
                        }
                    }

                    // Line 4: Quiet parent folder path + Modified timestamp
                    let meta_top = full_row_rc.bottom - dip(23, dpi);
                    let meta_bot = full_row_rc.bottom - dip(7, dpi);
                    let dt_w = dip(112, dpi);
                    let mut dt_rc = RECT {
                        left: (card_r - dt_w).max(card_l + dip(60, dpi)),
                        top: meta_top,
                        right: card_r,
                        bottom: meta_bot,
                    };
                    SelectObject(hdc, font_small as HGDIOBJ);
                    SetTextColor(hdc, pal.ink_muted);
                    let dt_str = format_unix_mtime(hit.mtime);
                    let wdt = to_wide(&dt_str);
                    DrawTextW(
                        hdc,
                        wdt.as_ptr(),
                        (wdt.len() - 1) as i32,
                        &mut dt_rc,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );

                    let parent_display = Path::new(&hit.path)
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| hit.path.clone());
                    let mut prc = RECT {
                        left: card_l,
                        top: meta_top,
                        right: (dt_rc.left - dip(8, dpi)).max(card_l + dip(40, dpi)),
                        bottom: meta_bot,
                    };
                    let wp = to_wide(&parent_display);
                    DrawTextW(
                        hdc,
                        wp.as_ptr(),
                        (wp.len() - 1) as i32,
                        &mut prc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX,
                    );

                    SelectObject(hdc, old_f);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }

                // Stack Mode (Finder List View): alternating clean rows + Apple blue selection wash
                let stack_bg = if selected {
                    pal.row_selected_bg
                } else if hovered {
                    pal.surface_hover
                } else if row % 2 == 1 {
                    pal.surface_alt
                } else {
                    pal.surface
                };
                fill_solid(hdc, &full_row_rc, stack_bg);
                draw_hairline(
                    hdc,
                    full_row_rc.left,
                    full_row_rc.bottom - 1,
                    full_row_rc.right,
                    full_row_rc.bottom - 1,
                    pal.row_divider,
                );

                // Compute exact column rectangles from column widths (immune to LVM_GETSUBITEMRECT quirks)
                let mut col_rects = [RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                }; 5];
                let mut cx = row_rc.left;
                for (i, slot) in col_rects.iter_mut().enumerate() {
                    let cw = SendMessageW(hwnd_list, LVM_GETCOLUMNWIDTH_MSG, i, 0) as i32;
                    *slot = RECT {
                        left: cx,
                        top: row_rc.top,
                        right: cx + cw,
                        bottom: row_rc.bottom,
                    };
                    cx += cw;
                }
                let get_sub_rc = |col: usize| -> RECT { col_rects[col] };

                SetBkMode(hdc, TRANSPARENT as i32);
                let pad = dip(12, dpi);

                // Column 0: Micro file-type badge + Semibold Filename
                let c0 = get_sub_rc(0);
                let badge = file_badge(&hit.path, pal.is_dark);
                let bw = dip(32, dpi);
                let bh = dip(18, dpi);
                let bx = c0.left + dip(14, dpi);
                let by = c0.top + ((c0.bottom - c0.top) - bh) / 2;
                let badge_rc = RECT {
                    left: bx,
                    top: by,
                    right: bx + bw,
                    bottom: by + bh,
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &badge_rc, dip(4, dpi) as f32, Some(badge.bg), None);
                } else {
                    fill_solid(hdc, &badge_rc, badge.bg);
                }
                let old_f = SelectObject(hdc, font_badge as HGDIOBJ);
                SetTextColor(hdc, badge.fg);
                let mut bw_txt = to_wide(badge.label);
                let mut btr = badge_rc;
                DrawTextW(
                    hdc,
                    bw_txt.as_mut_ptr(),
                    (bw_txt.len() - 1) as i32,
                    &mut btr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                let fname = Path::new(&hit.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&hit.path);
                let mut name_rc = RECT {
                    left: badge_rc.right + dip(9, dpi),
                    top: c0.top,
                    right: c0.right - dip(8, dpi),
                    bottom: c0.bottom - 1,
                };
                if name_rc.right > name_rc.left {
                    SelectObject(hdc, font_bold as HGDIOBJ);
                    SetTextColor(hdc, pal.ink_primary);
                    let mut wn = to_wide(fname);
                    DrawTextW(
                        hdc,
                        wn.as_mut_ptr(),
                        (wn.len() - 1) as i32,
                        &mut name_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }

                // Column 1: Matched Snippet (with inline highlighter tint on first matched term)
                let c1 = get_sub_rc(1);
                let snip_rc = RECT {
                    left: c1.left + pad,
                    top: c1.top,
                    right: c1.right - pad,
                    bottom: c1.bottom - 1,
                };
                if snip_rc.right > snip_rc.left {
                    let clean_snip = hit
                        .snippet
                        .replace(['\r', '\n', '\t'], " ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if clean_snip.is_empty() {
                        let is_doc_kind = matches!(
                            route_extractor(Path::new(&hit.path)),
                            Some(
                                ExtractorKind::Text
                                    | ExtractorKind::Office
                                    | ExtractorKind::Pdf
                                    | ExtractorKind::Archive
                            )
                        );
                        let mut r = snip_rc;
                        SelectObject(hdc, font_small as HGDIOBJ);
                        SetTextColor(hdc, pal.ink_muted);
                        let lbl = if is_hydrating && is_doc_kind {
                            if en {
                                "Loading excerpt..."
                            } else {
                                "正在提取命中片段..."
                            }
                        } else if is_doc_kind {
                            if en {
                                "Click to preview full text"
                            } else {
                                "点击查看右侧全文预览"
                            }
                        } else if en {
                            "Filename index match"
                        } else {
                            "文件名索引命中（非正文格式）"
                        };
                        let wf = to_wide(lbl);
                        DrawTextW(
                            hdc,
                            wf.as_ptr(),
                            (wf.len() - 1) as i32,
                            &mut r,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );
                    } else {
                        draw_highlighted_snippet(
                            hdc,
                            &snip_rc,
                            &clean_snip,
                            &terms,
                            font_body,
                            font_bold,
                            pal,
                            dpi,
                            gdip_ptr,
                        );
                    }
                }

                // Column 2: File Size (Right-aligned tabular figures)
                let c2 = get_sub_rc(2);
                let mut sz_rc = RECT {
                    left: c2.left + dip(6, dpi),
                    top: c2.top,
                    right: c2.right - pad,
                    bottom: c2.bottom - 1,
                };
                SelectObject(hdc, font_small as HGDIOBJ);
                SetTextColor(hdc, pal.ink_secondary);
                let sz = to_wide(&format_size(hit.size));
                DrawTextW(
                    hdc,
                    sz.as_ptr(),
                    (sz.len() - 1) as i32,
                    &mut sz_rc,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                // Column 3: Modified Timestamp (Right-aligned quiet tabular ink)
                let c3 = get_sub_rc(3);
                let mut dt_rc = RECT {
                    left: c3.left + dip(6, dpi),
                    top: c3.top,
                    right: c3.right - pad,
                    bottom: c3.bottom - 1,
                };
                SetTextColor(hdc, pal.ink_muted);
                let dt = to_wide(&format_unix_mtime(hit.mtime));
                DrawTextW(
                    hdc,
                    dt.as_ptr(),
                    (dt.len() - 1) as i32,
                    &mut dt_rc,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                // Column 4: Parent Path (Smart path ellipsis)
                let c4 = get_sub_rc(4);
                let mut path_rc = RECT {
                    left: c4.left + pad,
                    top: c4.top,
                    right: c4.right - pad,
                    bottom: c4.bottom - 1,
                };
                if path_rc.right > path_rc.left {
                    let parent_display = Path::new(&hit.path)
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| hit.path.clone());
                    let wp = to_wide(&parent_display);
                    DrawTextW(
                        hdc,
                        wp.as_ptr(),
                        (wp.len() - 1) as i32,
                        &mut path_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX,
                    );
                }

                SelectObject(hdc, old_f);
                CDRF_SKIPDEFAULT as LRESULT
            }
            _ => CDRF_DODEFAULT as LRESULT,
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_highlighted_snippet(
        hdc: HDC,
        rc: &RECT,
        snippet: &str,
        terms: &[String],
        font_body: HFONT,
        font_bold: HFONT,
        pal: &Palette,
        dpi: i32,
        gdip_ptr: Option<*const Gdip>,
    ) {
        if snippet.is_empty() || rc.right <= rc.left {
            return;
        }
        // Collect non-overlapping multi-keyword spans with each term's color slot (0..5)
        let low = snippet.to_lowercase();
        let mut raw_spans: Vec<(usize, usize, usize)> = Vec::new();
        for (t_idx, t) in terms.iter().enumerate() {
            let needle = t.trim_end_matches('*').to_lowercase();
            if needle.is_empty() {
                continue;
            }
            let mut from = 0usize;
            while let Some(rel) = low[from..].find(&needle) {
                let pos = from + rel;
                let end = pos + needle.len();
                if end <= snippet.len()
                    && snippet.is_char_boundary(pos)
                    && snippet.is_char_boundary(end)
                {
                    raw_spans.push((pos, end, t_idx));
                }
                from = end;
                if raw_spans.len() >= 12 {
                    break;
                }
            }
        }
        raw_spans.sort_by_key(|&(s, e, _)| (s, std::cmp::Reverse(e)));
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        let mut last_end = 0usize;
        for (s, e, c) in raw_spans {
            if s >= last_end {
                spans.push((s, e, c));
                last_end = e;
            }
        }

        if spans.is_empty() {
            let mut r = *rc;
            SelectObject(hdc, font_body as HGDIOBJ);
            SetTextColor(hdc, pal.ink_secondary);
            let w = to_wide(snippet);
            DrawTextW(
                hdc,
                w.as_ptr(),
                (w.len() - 1) as i32,
                &mut r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            return;
        }

        let mut cur_x = rc.left;
        let max_x = rc.right;
        let mut text_pos = 0usize;

        for (ms, me, color_idx) in spans {
            if cur_x >= max_x {
                break;
            }
            if ms > text_pos {
                let seg = &snippet[text_pos..ms];
                SelectObject(hdc, font_body as HGDIOBJ);
                SetTextColor(hdc, pal.ink_secondary);
                let wp = to_wide(seg);
                let mut calc = RECT {
                    left: cur_x,
                    top: rc.top,
                    right: max_x,
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wp.as_ptr(),
                    (wp.len() - 1) as i32,
                    &mut calc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | 0x0000_0400,
                );
                let avail_w = (max_x - cur_x).max(0);
                let draw_w = (calc.right - calc.left).min(avail_w);
                let mut prc = RECT {
                    left: cur_x,
                    top: rc.top,
                    right: cur_x + draw_w,
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wp.as_ptr(),
                    (wp.len() - 1) as i32,
                    &mut prc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                cur_x += draw_w;
            }

            if cur_x + dip(8, dpi) < max_x {
                let matched = &snippet[ms..me];
                let (hl_bg, hl_fg) = pal.highlight_slot(color_idx);
                SelectObject(hdc, font_bold as HGDIOBJ);
                let wm = to_wide(matched);
                let mut calc = RECT {
                    left: 0,
                    top: rc.top,
                    right: max_x - cur_x,
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wm.as_ptr(),
                    (wm.len() - 1) as i32,
                    &mut calc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | 0x0000_0400,
                );
                let mw = (calc.right - calc.left).min(max_x - cur_x - dip(4, dpi));
                let pad_h = dip(3, dpi);
                let pill_h = (rc.bottom - rc.top - dip(1, dpi)).clamp(dip(14, dpi), dip(20, dpi));
                let pill_y = rc.top + ((rc.bottom - rc.top) - pill_h) / 2;
                let pill_rc = RECT {
                    left: cur_x,
                    top: pill_y,
                    right: (cur_x + mw + pad_h * 2).min(max_x),
                    bottom: pill_y + pill_h,
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &pill_rc, dip(3, dpi) as f32, Some(hl_bg), None);
                } else {
                    fill_solid(hdc, &pill_rc, hl_bg);
                }
                SetTextColor(hdc, hl_fg);
                let mut mrc = RECT {
                    left: pill_rc.left + pad_h,
                    top: rc.top,
                    right: pill_rc.right - pad_h,
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wm.as_ptr(),
                    (wm.len() - 1) as i32,
                    &mut mrc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                cur_x = pill_rc.right + dip(1, dpi);
            }
            text_pos = me;
        }

        if text_pos < snippet.len() && cur_x < max_x {
            let suffix = &snippet[text_pos..];
            SelectObject(hdc, font_body as HGDIOBJ);
            SetTextColor(hdc, pal.ink_secondary);
            let ws = to_wide(suffix);
            let mut src = RECT {
                left: cur_x,
                top: rc.top,
                right: max_x,
                bottom: rc.bottom,
            };
            DrawTextW(
                hdc,
                ws.as_ptr(),
                (ws.len() - 1) as i32,
                &mut src,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
    }

    // -------------------------------------------------------------------------
    // Owner-drawn buttons: Primary CTA, Secondary Surface, Underline Tabs,
    // Compact Dropdowns, Ghost Inspector Actions, Inline Clear (x), More (...)
    // -------------------------------------------------------------------------

    unsafe fn draw_modern_button(dis: &DRAWITEMSTRUCT, in_settings: bool) {
        let info = STATE.with(|c| {
            c.try_borrow().ok().and_then(|b| {
                let st = b.as_ref()?;
                let hovered = if in_settings {
                    st.settings_dlg
                        .as_ref()
                        .map(|d| d.hovered_btn == dis.hwndItem)
                        .unwrap_or(false)
                } else {
                    st.hovered_ctrl == dis.hwndItem
                };
                Some((
                    palette(st.dark_mode),
                    st.scanning,
                    st.opt_name_only,
                    st.active_tab,
                    st.date_idx,
                    st.sort_idx,
                    st.preview_mode,
                    st.current_has_visual,
                    st.preview_find_open,
                    st.search_focused,
                    st.dpi,
                    hovered,
                    st.font_body,
                    st.font_bold,
                    st.font_small,
                    st.font_small_bold,
                    st.gdip.as_ref().map(|g| g as *const Gdip),
                ))
            })
        });
        let Some((
            pal,
            scanning,
            opt_name,
            active_tab,
            date_idx,
            sort_idx,
            preview_mode,
            has_visual,
            pfind_open,
            search_focused,
            dpi,
            hovered,
            font_body,
            font_bold,
            font_small,
            font_small_bold,
            gdip_ptr,
        )) = info
        else {
            return;
        };

        let id = dis.CtlID as usize;
        let pressed = (dis.itemState & ODS_SELECTED) != 0;
        let focused = (dis.itemState & ODS_FOCUS) != 0;
        let disabled = (dis.itemState & ODS_DISABLED) != 0;
        let hdc = dis.hDC;
        let rc = dis.rcItem;

        // 1. Apple Recessed Segmented Controls (NSSegmentedControl: Category Scope Bar & Preview Mode Bar)
        let is_cat_tab = (ID_TAB_ALL..=ID_TAB_ARCHIVE).contains(&id);
        let is_mode_tab = matches!(
            id,
            ID_BTN_MODE_FULL | ID_BTN_MODE_MATCHES | ID_BTN_MODE_VISUAL
        );
        if is_cat_tab || is_mode_tab {
            let (seg_idx, active_idx, seg_count) = if is_cat_tab {
                (id - ID_TAB_ALL, active_tab, 5usize)
            } else {
                let s_idx = match id {
                    ID_BTN_MODE_FULL => 0usize,
                    ID_BTN_MODE_MATCHES => 1usize,
                    _ => 2usize,
                };
                let a_idx = match preview_mode {
                    PreviewMode::FullText => 0usize,
                    PreviewMode::MatchesSummary => 1usize,
                    PreviewMode::VisualPage => 2usize,
                };
                (s_idx, a_idx, if has_visual { 3usize } else { 2usize })
            };
            let active = seg_idx == active_idx;

            // Fill interior of the recessed Apple segmented track
            fill_solid(hdc, &rc, pal.segment_track);

            if active {
                let cap_rc = RECT {
                    left: rc.left + 1,
                    top: rc.top + 1,
                    right: rc.right - 1,
                    bottom: rc.bottom - 1,
                };
                if let Some(gp) = gdip_ptr {
                    // Subtle 1px elevation shadow beneath the floating white/dark capsule
                    let sh_rc = RECT {
                        left: cap_rc.left,
                        top: cap_rc.top + 1,
                        right: cap_rc.right,
                        bottom: cap_rc.bottom + 1,
                    };
                    let sh_alpha = if pal.is_dark { 58 } else { 20 };
                    (*gp).round_rect_alpha(
                        hdc,
                        &sh_rc,
                        dip(6, dpi) as f32,
                        Some((rgb(0, 0, 0), sh_alpha)),
                        None,
                    );
                    (*gp).round_rect(
                        hdc,
                        &cap_rc,
                        dip(6, dpi) as f32,
                        Some(pal.segment_selected),
                        Some((pal.segment_border, 1.0)),
                    );
                } else {
                    fill_solid(hdc, &cap_rc, pal.segment_selected);
                }
            } else {
                if hovered {
                    let hrc = RECT {
                        left: rc.left + dip(2, dpi),
                        top: rc.top + dip(1, dpi),
                        right: rc.right - dip(2, dpi),
                        bottom: rc.bottom - dip(1, dpi),
                    };
                    if let Some(gp) = gdip_ptr {
                        let tint = if pal.is_dark {
                            (rgb(255, 255, 255), 14)
                        } else {
                            (rgb(0, 0, 0), 10)
                        };
                        (*gp).round_rect_alpha(hdc, &hrc, dip(5, dpi) as f32, Some(tint), None);
                    }
                }
                // Classic macOS NSSegmentedControl vertical micro-divider between inactive neighbors
                let show_div = seg_idx + 1 < seg_count && (seg_idx + 1) != active_idx;
                if show_div {
                    let dy = dip(6, dpi);
                    draw_hairline(
                        hdc,
                        rc.right - 1,
                        rc.top + dy,
                        rc.right - 1,
                        rc.bottom - dy,
                        pal.border,
                    );
                }
            }

            let label = get_window_text(dis.hwndItem);
            let mut wide = to_wide(&label);
            let mut trc = rc;
            let use_font = match (is_mode_tab, active) {
                (true, true) => font_small_bold,
                (true, false) => font_small,
                (false, true) => font_small_bold,
                (false, false) => font_small,
            };
            let old_f = SelectObject(hdc, use_font as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(
                hdc,
                if active || hovered {
                    pal.ink_primary
                } else {
                    pal.ink_secondary
                },
            );
            DrawTextW(
                hdc,
                wide.as_mut_ptr(),
                (wide.len().saturating_sub(1)) as i32,
                &mut trc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(hdc, old_f);
            return;
        }

        // 2. Inline Search Clear Button (x) inside Apple Capsule Search Field
        if id == ID_BTN_CLEAR {
            let cap_bg = if search_focused {
                pal.surface_elevated
            } else {
                pal.search_bg
            };
            fill_solid(hdc, &rc, cap_bg);
            let crc = RECT {
                left: rc.left + dip(3, dpi),
                top: rc.top + dip(3, dpi),
                right: rc.right - dip(3, dpi),
                bottom: rc.bottom - dip(3, dpi),
            };
            if let Some(gp) = gdip_ptr {
                let circle_clr = if pressed {
                    pal.ink_secondary
                } else if hovered {
                    pal.ink_muted
                } else {
                    pal.border_hover
                };
                (*gp).round_rect(
                    hdc,
                    &crc,
                    ((crc.bottom - crc.top) as f32) * 0.5,
                    Some(circle_clr),
                    None,
                );
            }
            let cx = ((rc.left + rc.right) as f32) * 0.5;
            let cy = ((rc.top + rc.bottom) as f32) * 0.5;
            if let Some(gp) = gdip_ptr {
                (*gp).draw_close_icon(hdc, cx, cy, dip(3, dpi) as f32 + 0.5, cap_bg);
            }
            return;
        }

        // 3. Unified Pure-Paper Reader Actions (Open File / Reveal / Copy / Match Nav / Page Nav / In-Doc Find)
        let is_pfind_icon = matches!(
            id,
            ID_BTN_PFIND_PREV | ID_BTN_PFIND_NEXT | ID_BTN_PFIND_CLOSE
        );
        if is_pfind_icon {
            fill_solid(hdc, &rc, pal.surface);
            if !disabled && (hovered || pressed) {
                let fill = if pressed {
                    pal.surface_active
                } else {
                    pal.pill_bg
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &rc, dip(6, dpi) as f32, Some(fill), None);
                } else {
                    fill_solid(hdc, &rc, fill);
                }
            }
            let cx = ((rc.left + rc.right) as f32) * 0.5;
            let cy = ((rc.top + rc.bottom) as f32) * 0.5;
            let ink = if disabled {
                pal.ink_disabled
            } else if hovered {
                pal.ink_primary
            } else {
                pal.ink_secondary
            };
            if let Some(gp) = gdip_ptr {
                match id {
                    ID_BTN_PFIND_PREV => {
                        (*gp).draw_chevron(hdc, cx, cy, dip(7, dpi) as f32, 3, ink)
                    }
                    ID_BTN_PFIND_NEXT => {
                        (*gp).draw_chevron(hdc, cx, cy, dip(7, dpi) as f32, 2, ink)
                    }
                    _ => (*gp).draw_close_icon(hdc, cx, cy, dip(4, dpi) as f32, ink),
                }
            }
            return;
        }

        let is_dossier_action = matches!(
            id,
            ID_BTN_OPEN_FILE | ID_BTN_DOC_DIFF | ID_BTN_OPEN_DIR | ID_BTN_COPY_ALL
        );
        let is_ghost = is_dossier_action
            || matches!(
                id,
                ID_BTN_MATCH_LIST
                    | ID_BTN_PREV_MATCH
                    | ID_BTN_NEXT_MATCH
                    | ID_BTN_PAGE_PREV
                    | ID_BTN_PAGE_NEXT
                    | ID_BTN_PREVIEW_FIND_TOGGLE
            );
        if is_ghost {
            fill_solid(hdc, &rc, pal.surface);
            if (id == ID_BTN_OPEN_FILE
                || id == ID_BTN_MATCH_LIST
                || (id == ID_BTN_PREVIEW_FIND_TOGGLE && pfind_open))
                && !disabled
            {
                let fill = if pressed || hovered {
                    pal.row_selected_bg
                } else {
                    pal.accent_soft
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &rc, dip(7, dpi) as f32, Some(fill), None);
                } else {
                    fill_solid(hdc, &rc, fill);
                }
            } else if (is_dossier_action || id == ID_BTN_PREVIEW_FIND_TOGGLE) && !disabled {
                let fill = if pressed {
                    pal.surface_active
                } else if hovered {
                    pal.pill_hover
                } else {
                    pal.pill_bg
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &rc, dip(7, dpi) as f32, Some(fill), None);
                } else {
                    fill_solid(hdc, &rc, fill);
                }
            } else if !disabled && (hovered || pressed) {
                let fill = if pressed {
                    pal.surface_active
                } else {
                    pal.pill_bg
                };
                if let Some(gp) = gdip_ptr {
                    (*gp).round_rect(hdc, &rc, dip(6, dpi) as f32, Some(fill), None);
                } else {
                    fill_solid(hdc, &rc, fill);
                }
            }
            let ink = if disabled {
                pal.ink_disabled
            } else if id == ID_BTN_MATCH_LIST
                || id == ID_BTN_OPEN_FILE
                || (id == ID_BTN_PREVIEW_FIND_TOGGLE && pfind_open)
            {
                pal.accent_text
            } else if hovered {
                pal.ink_primary
            } else {
                pal.ink_secondary
            };
            let label = get_window_text(dis.hwndItem);
            let mut wide = to_wide(&label);
            let old_f = SelectObject(
                hdc,
                (if id == ID_BTN_MATCH_LIST || id == ID_BTN_OPEN_FILE {
                    font_small_bold
                } else {
                    font_small
                }) as HGDIOBJ,
            );
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, ink);
            let cy = ((rc.top + rc.bottom) as f32) * 0.5;

            if id == ID_BTN_MATCH_LIST {
                let mut trc = RECT {
                    left: rc.left + dip(8, dpi),
                    top: rc.top,
                    right: rc.right - dip(18, dpi),
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                if let Some(gp) = gdip_ptr {
                    (*gp).draw_chevron(
                        hdc,
                        (rc.right - dip(10, dpi)) as f32,
                        cy + 0.5,
                        dip(6, dpi) as f32,
                        2,
                        ink,
                    );
                }
            } else if id == ID_BTN_PREV_MATCH || id == ID_BTN_PAGE_PREV {
                if let Some(gp) = gdip_ptr {
                    (*gp).draw_chevron(
                        hdc,
                        (rc.left + dip(10, dpi)) as f32,
                        cy,
                        dip(7, dpi) as f32,
                        0,
                        ink,
                    );
                }
                let mut trc = RECT {
                    left: rc.left + dip(15, dpi),
                    top: rc.top,
                    right: rc.right - dip(5, dpi),
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else if id == ID_BTN_NEXT_MATCH || id == ID_BTN_PAGE_NEXT {
                if let Some(gp) = gdip_ptr {
                    (*gp).draw_chevron(
                        hdc,
                        (rc.right - dip(10, dpi)) as f32,
                        cy,
                        dip(7, dpi) as f32,
                        1,
                        ink,
                    );
                }
                let mut trc = RECT {
                    left: rc.left + dip(5, dpi),
                    top: rc.top,
                    right: rc.right - dip(15, dpi),
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else {
                let mut trc = rc;
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            SelectObject(hdc, old_f);
            return;
        }

        // 4. Filter Rail Compact Apple Borderless Pills (Name-only toggle + Date/Sort pop-ups + Layout)
        let is_filter_ctrl = matches!(
            id,
            ID_CHK_NAME_ONLY | ID_BTN_DATE_MENU | ID_BTN_SORT_MENU | ID_BTN_LAYOUT
        );
        if is_filter_ctrl {
            fill_solid(hdc, &rc, pal.chrome_bg);
            let is_active = (id == ID_CHK_NAME_ONLY && opt_name)
                || (id == ID_BTN_DATE_MENU && date_idx > 0)
                || (id == ID_BTN_SORT_MENU && sort_idx > 0);

            let (fill, stroke, ink) = if is_active {
                (pal.accent_soft, None, pal.accent_text)
            } else if pressed {
                (pal.surface_active, None, pal.ink_primary)
            } else if hovered {
                (pal.pill_hover, None, pal.ink_primary)
            } else {
                (pal.pill_bg, None, pal.ink_secondary)
            };

            if let Some(gp) = gdip_ptr {
                (*gp).round_rect(hdc, &rc, dip(7, dpi) as f32, Some(fill), stroke);
            } else {
                gdi_round_rect(
                    hdc,
                    &rc,
                    dip(7, dpi),
                    fill,
                    stroke.map(|s| s.0).unwrap_or(fill),
                );
            }

            let label = get_window_text(dis.hwndItem);
            let mut wide = to_wide(&label);
            let old_f = SelectObject(
                hdc,
                (if is_active {
                    font_small_bold
                } else {
                    font_small
                }) as HGDIOBJ,
            );
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, ink);

            if id == ID_BTN_DATE_MENU || id == ID_BTN_SORT_MENU {
                let mut trc = RECT {
                    left: rc.left + dip(10, dpi),
                    top: rc.top,
                    right: rc.right - dip(20, dpi),
                    bottom: rc.bottom,
                };
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                if let Some(gp) = gdip_ptr {
                    let cx = (rc.right - dip(11, dpi)) as f32;
                    let cy = ((rc.top + rc.bottom) as f32) * 0.5 + 0.5;
                    (*gp).draw_chevron(hdc, cx, cy, dip(7, dpi) as f32, 2, ink);
                }
            } else {
                let mut trc = rc;
                DrawTextW(
                    hdc,
                    wide.as_mut_ptr(),
                    (wide.len().saturating_sub(1)) as i32,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            SelectObject(hdc, old_f);
            return;
        }

        // 5. Primary / Secondary / Danger / Overflow Buttons (Main Command Band, Empty State, Settings)
        let parent_bg = if matches!(id, ID_BTN_EMPTY_ADD_ROOT | ID_BTN_EMPTY_QUICK_START) {
            pal.surface
        } else {
            pal.chrome_bg
        };
        fill_solid(hdc, &rc, parent_bg);

        let is_primary = matches!(
            id,
            ID_BTN_SEARCH | ID_BTN_EMPTY_QUICK_START | ID_SET_BTN_SAVE | ID_SET_BTN_ALL_DRIVES
        );
        let is_danger_outline = id == ID_SET_BTN_RESET;
        let is_more = id == ID_BTN_MORE;
        let is_toolbar_quiet = matches!(
            id,
            ID_BTN_RESCAN | ID_BTN_SETTINGS | ID_BTN_MORE | ID_BTN_EMPTY_ADD_ROOT
        );

        let (fill, stroke, ink) = if id == ID_BTN_RESCAN && scanning {
            let f = if pressed || hovered {
                pal.danger_hover
            } else {
                pal.danger
            };
            (f, None, pal.accent_ink)
        } else if is_primary {
            let f = if pressed {
                pal.accent_btn_down
            } else if hovered {
                pal.accent_btn_hover
            } else {
                pal.accent_btn
            };
            (f, None, pal.accent_ink)
        } else if is_danger_outline {
            let f = if pressed || hovered {
                pal.danger_soft
            } else {
                pal.surface_elevated
            };
            (f, Some((pal.danger, 1.0)), pal.danger)
        } else if is_toolbar_quiet {
            // macOS borderless toolbar action pills (clean soft fill, elevated on hover)
            let f = if pressed {
                pal.surface_active
            } else if hovered {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            let st_ring = if focused {
                Some((pal.accent, 1.5))
            } else {
                None
            };
            (f, st_ring, pal.ink_primary)
        } else {
            let f = if pressed {
                pal.surface_active
            } else if hovered {
                pal.surface_hover
            } else {
                pal.surface_elevated
            };
            let bc = if focused {
                pal.accent
            } else if hovered {
                pal.border_hover
            } else {
                pal.border
            };
            (
                f,
                Some((bc, if focused { 1.5 } else { 1.0 })),
                pal.ink_primary,
            )
        };

        let radius = if is_toolbar_quiet || id == ID_BTN_RESCAN {
            dip(8, dpi) as f32
        } else {
            dip(7, dpi) as f32
        };
        if let Some(gp) = gdip_ptr {
            (*gp).round_rect(hdc, &rc, radius, Some(fill), stroke);
        } else {
            gdi_round_rect(
                hdc,
                &rc,
                dip(7, dpi),
                fill,
                stroke.map(|s| s.0).unwrap_or(fill),
            );
        }

        if is_more {
            if let Some(gp) = gdip_ptr {
                let cx = ((rc.left + rc.right) as f32) * 0.5;
                let cy = ((rc.top + rc.bottom) as f32) * 0.5;
                (*gp).draw_more_dots(hdc, cx, cy, dip(2, dpi) as f32, dip(6, dpi) as f32, ink);
            }
            return;
        }

        let label = get_window_text(dis.hwndItem);
        let mut wide = to_wide(&label);
        let mut trc = rc;
        let use_font = if is_primary {
            font_bold
        } else if in_settings {
            font_small
        } else {
            font_body
        };
        let old_f = SelectObject(hdc, use_font as HGDIOBJ);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, ink);
        DrawTextW(
            hdc,
            wide.as_mut_ptr(),
            (wide.len().saturating_sub(1)) as i32,
            &mut trc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old_f);
    }

    // -------------------------------------------------------------------------
    // Seamless Architectural Split-Pane Layout
    // -------------------------------------------------------------------------

    unsafe fn layout_controls(hwnd: HWND) {
        let mut rc: RECT = zeroed();
        GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(760);
        let h = (rc.bottom - rc.top).max(480);

        struct LayoutPlan {
            moves: Vec<(HWND, i32, i32, i32, i32)>,
            shows: Vec<(HWND, i32)>,
            list_cols: Option<(HWND, [i32; 5])>,
        }

        let plan = STATE.with(|cell| {
            let Ok(mut borrow) = cell.try_borrow_mut() else {
                return None;
            };
            let st = borrow.as_mut()?;
            let d = st.dpi;
            let m = dip(20, d);
            let gap = dip(8, d);
            let mut moves = Vec::with_capacity(20);
            let mut shows = Vec::with_capacity(6);

            // 1. Top Command Band (macOS Finder / Spotlight Capsule Toolbar)
            let cmd_top = dip(12, d);
            let search_h = dip(38, d);
            let cmd_bottom = cmd_top + search_h + dip(10, d);
            st.rc_command_band = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: cmd_bottom,
            };

            let b_search = if st.lang.is_en() {
                dip(72, d)
            } else {
                dip(64, d)
            };
            let b_sync = dip(88, d);
            let b_set = dip(84, d);
            let b_more = dip(38, d);
            let right_total = b_search + b_sync + b_set + b_more + gap * 4;
            let search_w = (w - m * 2 - right_total).max(240);

            st.rc_search_box = RECT {
                left: m,
                top: cmd_top,
                right: m + search_w,
                bottom: cmd_top + search_h,
            };

            let q_cur = get_window_text(st.hwnd_search);
            let has_query = !q_cur.is_empty();
            let clear_sz = dip(22, d);
            let clear_x = st.rc_search_box.right - clear_sz - dip(10, d);
            let clear_y = cmd_top + (search_h - clear_sz) / 2;
            moves.push((st.hwnd_btn_clear, clear_x, clear_y, clear_sz, clear_sz));
            shows.push((st.hwnd_btn_clear, if has_query { SW_SHOW } else { SW_HIDE }));

            let show_telemetry = st.searching
                || (!q_cur.trim().is_empty() && q_cur.trim() == st.active_query.trim());
            let telemetry_reserve = if show_telemetry {
                let badge = format_query_telemetry(
                    st.searching,
                    st.total_hits,
                    st.last_query_ms,
                    st.lang.is_en(),
                );
                let tw = measure_text_width_px(st.font_small, &badge);
                (tw + dip(16, d)).min((search_w * 46 / 100).max(dip(120, d)))
            } else {
                0
            };

            let edit_left = st.rc_search_box.left + dip(38, d);
            let edit_right_pad = if has_query {
                clear_sz + dip(18, d) + telemetry_reserve
            } else {
                dip(18, d)
            };
            let edit_w = (st.rc_search_box.right - edit_left - edit_right_pad).max(110);
            let edit_h = dip(22, d);
            let edit_y = cmd_top + (search_h - edit_h) / 2 + dip(1, d);
            moves.push((st.hwnd_search, edit_left, edit_y, edit_w, edit_h));

            let mut bx = st.rc_search_box.right + gap;
            let tb_h = dip(34, d);
            let tb_y = cmd_top + (search_h - tb_h) / 2;
            moves.push((st.hwnd_btn_search, bx, tb_y, b_search, tb_h));
            bx += b_search + gap;
            moves.push((st.hwnd_btn_rescan, bx, tb_y, b_sync, tb_h));
            bx += b_sync + gap;
            moves.push((st.hwnd_btn_settings, bx, tb_y, b_set, tb_h));
            bx += b_set + gap;
            moves.push((st.hwnd_btn_more, bx, tb_y, b_more, tb_h));

            // 2. macOS Recessed Scope Bar (NSSegmentedControl + Borderless Filter Pills)
            let rail_h = dip(42, d);
            let rail_top = cmd_bottom;
            let rail_bottom = rail_top + rail_h;
            st.rc_filter_rail = RECT {
                left: 0,
                top: rail_top,
                right: w,
                bottom: rail_bottom,
            };

            let tab_w = if st.lang.is_en() {
                [dip(48, d), dip(84, d), dip(88, d), dip(64, d), dip(72, d)]
            } else {
                [dip(52, d), dip(72, d), dip(62, d), dip(52, d), dip(62, d)]
            };
            let track_pad = dip(3, d);
            let seg_h = dip(26, d);
            let track_h = seg_h + track_pad * 2;
            let track_y = rail_top + (rail_h - track_h) / 2 - dip(1, d);
            let seg_y = track_y + track_pad;
            let mut tx = m + track_pad;
            for (idx, tw) in tab_w.iter().enumerate() {
                moves.push((st.hwnd_tabs[idx], tx, seg_y, *tw, seg_h));
                tx += *tw;
            }
            st.rc_cat_track = RECT {
                left: m,
                top: track_y,
                right: tx + track_pad,
                bottom: track_y + track_h,
            };

            let ctrl_h = dip(28, d);
            let ctrl_y = rail_top + (rail_h - ctrl_h) / 2 - dip(1, d);
            let w_layout = dip(76, d);
            let w_sort = dip(96, d);
            let w_date = dip(92, d);
            let w_name = dip(78, d);
            let rx_layout = w - m - w_layout;
            let rx_sort = rx_layout - gap - w_sort;
            let rx_date = rx_sort - gap - w_date;
            let rx_name = rx_date - gap - w_name;
            moves.push((st.hwnd_chk_name_only, rx_name, ctrl_y, w_name, ctrl_h));
            moves.push((st.hwnd_btn_date, rx_date, ctrl_y, w_date, ctrl_h));
            moves.push((st.hwnd_btn_sort, rx_sort, ctrl_y, w_sort, ctrl_h));
            moves.push((st.hwnd_btn_layout, rx_layout, ctrl_y, w_layout, ctrl_h));

            // 3. Master-Detail Workspace (Left-Right Split with 1px macOS thin divider, or Stack)
            let footer_h = dip(28, d);
            let dossier_h = dip(60, d);
            let mode_bar_h = dip(42, d);
            let side_mode = st.side_by_side && w >= dip(760, d);
            let split_band = if side_mode {
                dip(1, d).max(1)
            } else {
                dip(6, d)
            };
            st.footer_y = h - footer_h;

            let workspace_top = rail_bottom;
            let workspace_h = (st.footer_y - workspace_top).max(180);
            let has_hits = !st.hits.is_empty();

            let (list_cols, preview_left, preview_right, preview_stage_top) = if !has_hits {
                // Full-bleed clean Empty State Canvas when hits is empty
                st.rc_list_area = RECT {
                    left: 0,
                    top: workspace_top,
                    right: w,
                    bottom: st.footer_y,
                };
                st.rc_dossier_header = zeroed();
                st.rc_inspector_bar = zeroed();
                st.rc_mode_track = zeroed();
                st.rc_facet_bar = zeroed();
                st.preview_find_layout = crate::preview_find::PreviewFindLayout::default();
                st.rc_preview_area = zeroed();
                st.rc_thumb_area = zeroed();
                st.splitter_x = -100;
                st.splitter_y = -100;

                shows.push((st.hwnd_list, SW_HIDE));
                shows.push((st.hwnd_preview, SW_HIDE));
                shows.push((st.hwnd_thumb, SW_HIDE));
                for h_ctrl in [
                    st.hwnd_btn_open_file,
                    st.hwnd_btn_doc_diff,
                    st.hwnd_btn_open_dir,
                    st.hwnd_btn_copy_all,
                    st.hwnd_btn_mode_full,
                    st.hwnd_btn_mode_matches,
                    st.hwnd_btn_mode_visual,
                    st.hwnd_btn_pfind_toggle,
                    st.hwnd_pfind_edit,
                    st.hwnd_btn_pfind_prev,
                    st.hwnd_btn_pfind_next,
                    st.hwnd_btn_pfind_close,
                    st.hwnd_btn_matches,
                    st.hwnd_btn_prev,
                    st.hwnd_btn_next,
                    st.hwnd_btn_page_prev,
                    st.hwnd_btn_page_next,
                ] {
                    shows.push((h_ctrl, SW_HIDE));
                }

                let show_add =
                    st.roots_count == 0 && get_window_text(st.hwnd_search).trim().is_empty();
                if show_add {
                    let bw_q = dip(if st.lang.is_en() { 284 } else { 264 }, d);
                    let bw_c = dip(if st.lang.is_en() { 168 } else { 154 }, d);
                    let bgap = dip(10, d);
                    let bh = dip(36, d);
                    let bx = (w - (bw_q + bgap + bw_c)) / 2;
                    let by = workspace_top + workspace_h / 2 + dip(44, d);
                    moves.push((st.hwnd_btn_empty_quick, bx, by, bw_q, bh));
                    moves.push((st.hwnd_btn_empty_add, bx + bw_q + bgap, by, bw_c, bh));
                    shows.push((st.hwnd_btn_empty_quick, SW_SHOW));
                    shows.push((st.hwnd_btn_empty_add, SW_SHOW));
                } else {
                    shows.push((st.hwnd_btn_empty_quick, SW_HIDE));
                    shows.push((st.hwnd_btn_empty_add, SW_HIDE));
                }
                (None, 0, 0, workspace_top)
            } else if side_mode {
                // Left-Right Side-by-Side Master-Detail Workbench (full-height Reading Stage!)
                let left_w = ((w * st.split_x_pct.clamp(26, 64)) / 100)
                    .clamp(dip(280, d), (w - dip(420, d)).max(dip(280, d)));
                st.splitter_x = left_w;
                st.splitter_y = -100;
                st.rc_list_area = RECT {
                    left: 0,
                    top: workspace_top,
                    right: left_w,
                    bottom: st.footer_y,
                };
                shows.push((st.hwnd_btn_empty_quick, SW_HIDE));
                shows.push((st.hwnd_btn_empty_add, SW_HIDE));

                let has_facets = !st.facet_chips.borrow().is_empty();
                let facet_h = if has_facets { dip(32, d) } else { 0 };
                if has_facets {
                    st.rc_facet_bar = RECT {
                        left: 0,
                        top: workspace_top,
                        right: left_w,
                        bottom: workspace_top + facet_h,
                    };
                } else {
                    st.rc_facet_bar = zeroed();
                }
                moves.push((
                    st.hwnd_list,
                    0,
                    workspace_top + facet_h,
                    left_w,
                    (workspace_h - facet_h).max(80),
                ));
                shows.push((st.hwnd_list, SW_SHOW));

                let col0 = (left_w - dip(18, d)).max(dip(220, d));
                (
                    Some((st.hwnd_list, [col0, 0, 0, 0, 0])),
                    left_w + split_band,
                    w,
                    workspace_top,
                )
            } else {
                // Top-Bottom Stack Mode (Classic 5-Column Ledger + Bottom Full-Width Stage)
                let body_h = (workspace_h - split_band - dossier_h - mode_bar_h).max(160);
                let list_h = ((body_h * st.splitter_pct.clamp(22, 74)) / 100).max(96);
                st.splitter_x = -100;
                st.splitter_y = workspace_top + list_h;
                st.rc_facet_bar = zeroed();
                st.rc_list_area = RECT {
                    left: 0,
                    top: workspace_top,
                    right: w,
                    bottom: st.splitter_y,
                };
                shows.push((st.hwnd_btn_empty_quick, SW_HIDE));
                shows.push((st.hwnd_btn_empty_add, SW_HIDE));
                moves.push((st.hwnd_list, 0, workspace_top, w, list_h));
                shows.push((st.hwnd_list, SW_SHOW));

                let col_sz = dip(84, d);
                let col_dt = dip(136, d);
                let rem = (w - col_sz - col_dt - dip(20, d)).max(320);
                let col0 = (rem * 28) / 100;
                let col1 = (rem * 42) / 100;
                let col4 = (rem - col0 - col1).max(dip(120, d));
                (
                    Some((st.hwnd_list, [col0, col1, col_sz, col_dt, col4])),
                    0,
                    w,
                    st.splitter_y + split_band,
                )
            };

            if has_hits {
                // Document Dossier Header (2-line metadata + Open / Reveal / Copy actions)
                let dos_top = preview_stage_top;
                let dos_bot = dos_top + dossier_h;
                st.rc_dossier_header = RECT {
                    left: preview_left,
                    top: dos_top,
                    right: preview_right,
                    bottom: dos_bot,
                };

                let d_act_h = dip(26, d);
                let d_act_y = dos_top + dip(10, d);
                let w_copy = dip(56, d);
                let w_dir = dip(56, d);
                let w_diff = dip(56, d);
                let w_open = dip(72, d);
                let agap = dip(6, d);
                let rpad = dip(16, d);
                let ax_copy = preview_right - rpad - w_copy;
                let ax_dir = ax_copy - agap - w_dir;
                let ax_diff = ax_dir - agap - w_diff;
                let ax_open = ax_diff - agap - w_open;
                moves.push((st.hwnd_btn_open_file, ax_open, d_act_y, w_open, d_act_h));
                moves.push((st.hwnd_btn_doc_diff, ax_diff, d_act_y, w_diff, d_act_h));
                moves.push((st.hwnd_btn_open_dir, ax_dir, d_act_y, w_dir, d_act_h));
                moves.push((st.hwnd_btn_copy_all, ax_copy, d_act_y, w_copy, d_act_h));
                shows.push((st.hwnd_btn_open_file, SW_SHOW));
                shows.push((st.hwnd_btn_doc_diff, SW_SHOW));
                shows.push((st.hwnd_btn_open_dir, SW_SHOW));
                shows.push((st.hwnd_btn_copy_all, SW_SHOW));

                // Reading Mode & Navigation Strip (Full Text / Matches Summary / Page View + Nav)
                let mode_top = dos_bot;
                let mode_bot = mode_top + mode_bar_h;
                st.rc_inspector_bar = RECT {
                    left: preview_left,
                    top: mode_top,
                    right: preview_right,
                    bottom: mode_bot,
                };

                let mpad = dip(16, d);
                let wm_full = dip(72, d);
                let wm_matches = if st.lang.is_en() {
                    dip(100, d)
                } else {
                    dip(94, d)
                };
                let wm_visual = if st.lang.is_en() {
                    dip(80, d)
                } else {
                    dip(72, d)
                };
                let m_pad = dip(3, d);
                let m_seg_h = dip(24, d);
                let m_track_h = m_seg_h + m_pad * 2;
                let m_track_y = mode_top + (mode_bar_h - m_track_h) / 2;
                let m_seg_y = m_track_y + m_pad;
                let mut mx = preview_left + mpad + m_pad;
                moves.push((st.hwnd_btn_mode_full, mx, m_seg_y, wm_full, m_seg_h));
                shows.push((st.hwnd_btn_mode_full, SW_SHOW));
                mx += wm_full;
                moves.push((st.hwnd_btn_mode_matches, mx, m_seg_y, wm_matches, m_seg_h));
                shows.push((st.hwnd_btn_mode_matches, SW_SHOW));
                mx += wm_matches;
                if st.current_has_visual {
                    moves.push((st.hwnd_btn_mode_visual, mx, m_seg_y, wm_visual, m_seg_h));
                    shows.push((st.hwnd_btn_mode_visual, SW_SHOW));
                    mx += wm_visual;
                } else {
                    moves.push((st.hwnd_btn_mode_visual, mx, m_seg_y, wm_visual, m_seg_h));
                    shows.push((st.hwnd_btn_mode_visual, SW_HIDE));
                }
                st.rc_mode_track = RECT {
                    left: preview_left + mpad,
                    top: m_track_y,
                    right: mx + m_pad,
                    bottom: m_track_y + m_track_h,
                };

                // Right side of Mode Bar: Match nav (in text modes) OR Page nav (in visual PDF mode)
                let nav_h = dip(26, d);
                let nav_y = mode_top + (mode_bar_h - nav_h) / 2;
                let is_visual = st.preview_mode == PreviewMode::VisualPage && st.current_has_visual;
                let w_nav = dip(68, d);
                let w_ml = dip(68, d);
                let w_pfind_btn = dip(if st.lang.is_en() { 52 } else { 64 }, d);
                let nx_next = preview_right - rpad - w_nav;
                let nx_prev = nx_next - dip(4, d) - w_nav;
                let nx_ml = nx_prev - dip(6, d) - w_ml;
                let show_match_nav = !is_visual && !st.match_entries.is_empty();
                let nx_pfind = if show_match_nav {
                    nx_ml - dip(6, d) - w_pfind_btn
                } else {
                    nx_prev - dip(6, d) - w_pfind_btn
                };

                moves.push((
                    st.hwnd_btn_pfind_toggle,
                    nx_pfind,
                    nav_y,
                    w_pfind_btn,
                    nav_h,
                ));
                moves.push((st.hwnd_btn_matches, nx_ml, nav_y, w_ml, nav_h));
                moves.push((st.hwnd_btn_prev, nx_prev, nav_y, w_nav, nav_h));
                moves.push((st.hwnd_btn_next, nx_next, nav_y, w_nav, nav_h));
                let show_pfind_toggle = !is_visual && nx_pfind > st.rc_mode_track.right + dip(8, d);
                shows.push((
                    st.hwnd_btn_pfind_toggle,
                    if show_pfind_toggle { SW_SHOW } else { SW_HIDE },
                ));
                shows.push((
                    st.hwnd_btn_matches,
                    if show_match_nav { SW_SHOW } else { SW_HIDE },
                ));
                shows.push((st.hwnd_btn_prev, if !is_visual { SW_SHOW } else { SW_HIDE }));
                shows.push((st.hwnd_btn_next, if !is_visual { SW_SHOW } else { SW_HIDE }));

                let show_page_nav = is_visual && st.current_pdf_page_count > 1;
                let pg_next_x = preview_right - rpad - w_nav;
                let pg_prev_x = pg_next_x - dip(78, d) - w_nav;
                moves.push((st.hwnd_btn_page_prev, pg_prev_x, nav_y, w_nav, nav_h));
                moves.push((st.hwnd_btn_page_next, pg_next_x, nav_y, w_nav, nav_h));
                shows.push((
                    st.hwnd_btn_page_prev,
                    if show_page_nav { SW_SHOW } else { SW_HIDE },
                ));
                shows.push((
                    st.hwnd_btn_page_next,
                    if show_page_nav { SW_SHOW } else { SW_HIDE },
                ));

                // Optional Preview In-Document Find Bar directly below Reading Mode Bar
                let pfind_h = if st.preview_find_open && !is_visual {
                    dip(36, d)
                } else {
                    0
                };
                if pfind_h > 0 {
                    let fl = crate::preview_find::compute_find_bar_layout(
                        preview_left,
                        mode_bot,
                        preview_right,
                        pfind_h,
                        d,
                    );
                    st.preview_find_layout = fl;
                    moves.push((
                        st.hwnd_pfind_edit,
                        fl.edit_rc.left,
                        fl.edit_rc.top,
                        fl.edit_rc.right - fl.edit_rc.left,
                        fl.edit_rc.bottom - fl.edit_rc.top,
                    ));
                    moves.push((
                        st.hwnd_btn_pfind_prev,
                        fl.prev_rc.left,
                        fl.prev_rc.top,
                        fl.prev_rc.right - fl.prev_rc.left,
                        fl.prev_rc.bottom - fl.prev_rc.top,
                    ));
                    moves.push((
                        st.hwnd_btn_pfind_next,
                        fl.next_rc.left,
                        fl.next_rc.top,
                        fl.next_rc.right - fl.next_rc.left,
                        fl.next_rc.bottom - fl.next_rc.top,
                    ));
                    moves.push((
                        st.hwnd_btn_pfind_close,
                        fl.close_rc.left,
                        fl.close_rc.top,
                        fl.close_rc.right - fl.close_rc.left,
                        fl.close_rc.bottom - fl.close_rc.top,
                    ));
                    for hc in [
                        st.hwnd_pfind_edit,
                        st.hwnd_btn_pfind_prev,
                        st.hwnd_btn_pfind_next,
                        st.hwnd_btn_pfind_close,
                    ] {
                        shows.push((hc, SW_SHOW));
                    }
                } else {
                    st.preview_find_layout = crate::preview_find::PreviewFindLayout::default();
                    for hc in [
                        st.hwnd_pfind_edit,
                        st.hwnd_btn_pfind_prev,
                        st.hwnd_btn_pfind_next,
                        st.hwnd_btn_pfind_close,
                    ] {
                        shows.push((hc, SW_HIDE));
                    }
                }

                // Full-height Reading Sheet OR Full-Pane Visual Page Preview
                let prev_top = mode_bot + pfind_h;
                let prev_w = (preview_right - preview_left).max(120);
                let prev_h = (st.footer_y - prev_top).max(60);
                st.rc_preview_area = RECT {
                    left: preview_left,
                    top: prev_top,
                    right: preview_right,
                    bottom: st.footer_y,
                };
                if is_visual {
                    st.rc_thumb_area = st.rc_preview_area;
                    shows.push((st.hwnd_preview, SW_HIDE));
                    let tpad = dip(16, d);
                    moves.push((
                        st.hwnd_thumb,
                        preview_left + tpad,
                        prev_top + tpad,
                        (prev_w - tpad * 2).max(40),
                        (prev_h - tpad * 2).max(40),
                    ));
                    shows.push((st.hwnd_thumb, SW_SHOW));
                } else {
                    st.rc_thumb_area = zeroed();
                    shows.push((st.hwnd_thumb, SW_HIDE));
                    moves.push((
                        st.hwnd_preview,
                        preview_left,
                        prev_top + dip(8, d),
                        prev_w,
                        (prev_h - dip(8, d)).max(40),
                    ));
                    shows.push((st.hwnd_preview, SW_SHOW));
                }
            }

            Some(LayoutPlan {
                moves,
                shows,
                list_cols,
            })
        });

        // Apply all Win32 layout operations AFTER STATE borrow is released
        if let Some(p) = plan {
            for (hw, x, y, cw, ch) in p.moves {
                MoveWindow(hw, x, y, cw, ch, 1);
            }
            for (hw, cmd) in p.shows {
                ShowWindow(hw, cmd);
            }
            if let Some((hl, cols)) = p.list_cols {
                for (idx, cw) in cols.iter().enumerate() {
                    SendMessageW(hl, LVM_SETCOLUMNWIDTH, idx, *cw as isize);
                }
            }
        }
        InvalidateRect(hwnd, null(), 0);
    }

    // -------------------------------------------------------------------------
    // Double-buffered Main Window Painting
    // -------------------------------------------------------------------------

    unsafe fn paint_main_window(hwnd: HWND, hdc_screen: HDC) {
        let mut client_rc: RECT = zeroed();
        GetClientRect(hwnd, &mut client_rc);
        let canvas = OffscreenCanvas::new(hdc_screen, &client_rc);
        let hdc = canvas.as_ref().map(|c| c.mem_dc).unwrap_or(hdc_screen);

        STATE.with(|cell| {
            let Ok(b) = cell.try_borrow() else {
                return;
            };
            let Some(st) = b.as_ref() else {
                return;
            };
            let pal = palette(st.dark_mode);
            let d = st.dpi;
            let m = dip(20, d);
            let gdip = st.gdip.as_ref();

            // 1. Base chrome fill
            fill_solid(hdc, &client_rc, pal.chrome_bg);

            // 2. Apple Spotlight / Finder Capsule Search Field
            let search_radius = ((st.rc_search_box.bottom - st.rc_search_box.top) as f32) * 0.5;
            let search_fill = if st.search_focused {
                pal.surface_elevated
            } else {
                pal.search_bg
            };
            if let Some(gp) = gdip {
                if st.search_focused {
                    // Subtle elevation drop shadow + crisp 2px Apple Blue focus ring
                    let sh_rc = RECT {
                        left: st.rc_search_box.left,
                        top: st.rc_search_box.top + 1,
                        right: st.rc_search_box.right,
                        bottom: st.rc_search_box.bottom + 2,
                    };
                    gp.round_rect_alpha(
                        hdc,
                        &sh_rc,
                        search_radius,
                        Some((rgb(0, 0, 0), if pal.is_dark { 50 } else { 14 })),
                        None,
                    );
                    gp.round_rect(
                        hdc,
                        &st.rc_search_box,
                        search_radius,
                        Some(search_fill),
                        Some((pal.accent, 2.0)),
                    );
                } else {
                    gp.round_rect(
                        hdc,
                        &st.rc_search_box,
                        search_radius,
                        Some(search_fill),
                        Some((pal.hairline, 1.0)),
                    );
                }
                let lx = (st.rc_search_box.left + dip(19, d)) as f32;
                let ly = ((st.rc_search_box.top + st.rc_search_box.bottom) as f32) * 0.5;
                gp.draw_search_icon(
                    hdc,
                    lx,
                    ly,
                    dip(14, d) as f32,
                    if st.search_focused {
                        pal.accent
                    } else {
                        pal.ink_muted
                    },
                );
            } else {
                gdi_round_rect(
                    hdc,
                    &st.rc_search_box,
                    dip(18, d),
                    search_fill,
                    if st.search_focused {
                        pal.accent
                    } else {
                        pal.hairline
                    },
                );
            }

            // Live query telemetry tucked quietly inside right end of search bar (dynamically measured)
            let query_text = get_window_text(st.hwnd_search);
            let show_telemetry = st.searching
                || (!query_text.trim().is_empty() && query_text.trim() == st.active_query.trim());
            if show_telemetry {
                let badge_txt = format_query_telemetry(
                    st.searching,
                    st.total_hits,
                    st.last_query_ms,
                    st.lang.is_en(),
                );
                let use_font = if st.searching {
                    st.font_small_bold
                } else {
                    st.font_small
                };
                let old_f = SelectObject(hdc, use_font as HGDIOBJ);
                let wb = to_wide(&badge_txt);
                let mut sz: SIZE = zeroed();
                GetTextExtentPoint32W(hdc, wb.as_ptr(), (wb.len() - 1) as i32, &mut sz);
                let b_right = st.rc_search_box.right - dip(38, d);
                let max_bw = ((st.rc_search_box.right - st.rc_search_box.left) * 48 / 100)
                    .max(dip(120, d));
                let draw_w = (sz.cx + dip(8, d)).min(max_bw);
                let mut brc = RECT {
                    left: (b_right - draw_w).max(st.rc_search_box.left + dip(120, d)),
                    top: st.rc_search_box.top,
                    right: b_right,
                    bottom: st.rc_search_box.bottom,
                };
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(
                    hdc,
                    if st.searching {
                        pal.accent_text
                    } else {
                        pal.ink_muted
                    },
                );
                DrawTextW(
                    hdc,
                    wb.as_ptr(),
                    (wb.len() - 1) as i32,
                    &mut brc,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(hdc, old_f);
            }

            // 3. Recessed Apple Segmented Scope Track + Filter Rail bottom hairline
            if st.rc_cat_track.right > st.rc_cat_track.left {
                if let Some(gp) = gdip {
                    gp.round_rect(
                        hdc,
                        &st.rc_cat_track,
                        dip(8, d) as f32,
                        Some(pal.segment_track),
                        None,
                    );
                } else {
                    fill_solid(hdc, &st.rc_cat_track, pal.segment_track);
                }
            }
            draw_hairline(
                hdc,
                0,
                st.rc_filter_rail.bottom - 1,
                client_rc.right,
                st.rc_filter_rail.bottom - 1,
                pal.hairline,
            );

            // 4. Empty / Zero-Hit Canvas in Results Area when hits is empty
            if st.hits.is_empty() {
                fill_solid(hdc, &st.rc_list_area, pal.surface);
                let cx = ((st.rc_list_area.left + st.rc_list_area.right) as f32) * 0.5;
                let mid_y = ((st.rc_list_area.top + st.rc_list_area.bottom) as f32) * 0.5;
                let has_q = !query_text.trim().is_empty();
                let emblem_y = mid_y - dip(if !has_q && st.roots_count == 0 { 44 } else { 26 }, d) as f32;

                if let Some(gp) = gdip {
                    gp.fill_dot(hdc, cx, emblem_y, dip(36, d) as f32, pal.chrome_bg);
                    gp.draw_empty_emblem(
                        hdc,
                        cx,
                        emblem_y,
                        (d as f32) / 96.0,
                        pal.border_hover,
                        pal.accent,
                        pal.surface,
                    );
                }

                let (headline, subline) = if st.searching {
                    let sq = if st.searching_query.trim().is_empty() {
                        query_text.trim()
                    } else {
                        st.searching_query.trim()
                    };
                    if st.lang.is_en() {
                        (
                            format!("Searching for \"{sq}\"..."),
                            "Running fast background index lookup — you can type or switch filters anytime."
                                .to_string(),
                        )
                    } else {
                        (
                            format!("正在检索「{sq}」..."),
                            "后台高速检索中，界面保持流畅响应，可随时修改关键词或切换筛选条件。"
                                .to_string(),
                        )
                    }
                } else if has_q && !st.active_query.trim().is_empty()
                    && query_text.trim() == st.active_query.trim()
                {
                    if st.lang.is_en() {
                        (
                            format!("No matches for \"{}\"", query_text.trim()),
                            "Try shorter keywords, switch to All, or refresh the index.".to_string(),
                        )
                    } else {
                        (
                            format!("未找到与「{}」匹配的文档", query_text.trim()),
                            "尝试缩短关键词、切换到「全部」分类，或点击右上角「更新索引」。".to_string(),
                        )
                    }
                } else if has_q {
                    if st.lang.is_en() {
                        (
                            format!("Press Enter or click Search for \"{}\"", query_text.trim()),
                            "Type the full phrase at your own pace, then press Enter or click the blue Search button."
                                .to_string(),
                        )
                    } else {
                        (
                            format!("按 Enter 或点击右侧「搜索」检索「{}」", query_text.trim()),
                            "打字时不会频繁打断或卡顿，输完完整词组后按回车或点蓝色「搜索」按钮即可。"
                                .to_string(),
                        )
                    }
                } else if st.roots_count == 0 {
                    if st.lang.is_en() {
                        (
                            "Add a folder to begin local full-text search".to_string(),
                            "Only folders you choose are indexed. Runs locally with ~3 MB idle RAM.".to_string(),
                        )
                    } else {
                        (
                            "添加资料目录，开始本地全文检索".to_string(),
                            "只扫描你选定的白名单目录，纯本地运行，文档变更自动增量同步。".to_string(),
                        )
                    }
                } else if st.lang.is_en() {
                    let name_only_cnt = st.docs_count.saturating_sub(st.indexed_count);
                    let headline = if name_only_cnt > 0 {
                        format!(
                            "Ready: {} full-text docs · {} filenames indexed",
                            format_count(st.indexed_count),
                            format_count(name_only_cnt)
                        )
                    } else {
                        format!(
                            "Ready to search {} indexed documents",
                            format_count(st.indexed_count)
                        )
                    };
                    (
                        headline,
                        "Type keywords, filenames, pinyin initials (e.g. cwbb), or filters like ext:pdf."
                            .to_string(),
                    )
                } else {
                    let name_only_cnt = st.docs_count.saturating_sub(st.indexed_count);
                    let headline = if name_only_cnt > 0 {
                        format!(
                            "已建立 {} 份全文索引 · {} 项全盘文件名索引",
                            format_count(st.indexed_count),
                            format_count(name_only_cnt)
                        )
                    } else {
                        format!(
                            "已为 {} 份本地文档建立索引",
                            format_count(st.indexed_count)
                        )
                    };
                    (
                        headline,
                        "输入正文关键词、文件名、拼音首字母（如 cwbb）或语法（如 ext:pdf 合同）立即检索。"
                            .to_string(),
                    )
                };

                let text_top = (emblem_y + dip(30, d) as f32) as i32;
                let mut hrc = RECT {
                    left: m,
                    top: text_top,
                    right: client_rc.right - m,
                    bottom: text_top + dip(28, d),
                };
                let old_f = SelectObject(hdc, st.font_heading as HGDIOBJ);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, pal.ink_primary);
                let wh = to_wide(&headline);
                DrawTextW(
                    hdc,
                    wh.as_ptr(),
                    (wh.len() - 1) as i32,
                    &mut hrc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );

                let mut src = RECT {
                    left: m,
                    top: hrc.bottom + dip(4, d),
                    right: client_rc.right - m,
                    bottom: hrc.bottom + dip(26, d),
                };
                SelectObject(hdc, st.font_small as HGDIOBJ);
                SetTextColor(hdc, pal.ink_muted);
                let ws = to_wide(&subline);
                DrawTextW(
                    hdc,
                    ws.as_ptr(),
                    (ws.len() - 1) as i32,
                    &mut src,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(hdc, old_f);
            }

            // 4b. Smart Result Facet Strip (Top Extensions & Folders in Sidebar)
            if !st.hits.is_empty() && st.rc_facet_bar.bottom > st.rc_facet_bar.top {
                crate::facets::layout_and_paint_facets(
                    hdc,
                    gdip,
                    &st.rc_facet_bar,
                    &mut st.facet_chips.borrow_mut(),
                    st.hovered_facet_idx,
                    st.font_small,
                    st.font_small_bold,
                    pal,
                    d,
                );
            }

            // 5. macOS Thin 1px Split View Divider (brightens cleanly on hover/drag)
            let grip_clr = if st.dragging_splitter || st.splitter_hovered {
                pal.accent
            } else {
                pal.hairline
            };
            if !st.hits.is_empty() && st.splitter_x > 0 {
                draw_hairline(
                    hdc,
                    st.splitter_x,
                    st.rc_filter_rail.bottom,
                    st.splitter_x,
                    st.footer_y,
                    grip_clr,
                );
                if st.dragging_splitter || st.splitter_hovered {
                    draw_hairline(
                        hdc,
                        st.splitter_x + 1,
                        st.rc_filter_rail.bottom,
                        st.splitter_x + 1,
                        st.footer_y,
                        pal.accent,
                    );
                }
            } else if !st.hits.is_empty() && st.splitter_y > 0 {
                let split_rc = RECT {
                    left: 0,
                    top: st.splitter_y,
                    right: client_rc.right,
                    bottom: st.rc_dossier_header.top,
                };
                fill_solid(hdc, &split_rc, pal.chrome_bg);
                draw_hairline(hdc, 0, st.splitter_y, client_rc.right, st.splitter_y, pal.hairline);
                let grip_w = dip(38, d);
                let grip_h = dip(3, d).max(2);
                let gx = (client_rc.right - grip_w) / 2;
                let gy = st.splitter_y + (split_rc.bottom - split_rc.top - grip_h) / 2;
                let grip_rc = RECT {
                    left: gx,
                    top: gy,
                    right: gx + grip_w,
                    bottom: gy + grip_h,
                };
                if let Some(gp) = gdip {
                    gp.round_rect(hdc, &grip_rc, 2.0, Some(grip_clr), None);
                } else {
                    fill_solid(hdc, &grip_rc, grip_clr);
                }
            }

            // 6. Rich 2-Line Document Dossier Header + Reading Mode Bar
            let old_f = SelectObject(hdc, st.font_bold as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as i32);
            if !st.hits.is_empty() && st.rc_dossier_header.right > st.rc_dossier_header.left {
                let dh = st.rc_dossier_header;
                fill_solid(hdc, &dh, pal.surface);

                let pad = dip(16, d);
                let mut tx = dh.left + pad;
                let line1_top = dh.top + dip(8, d);
                let line1_bot = line1_top + dip(24, d);
                let action_reserve = dip(284, d);
                let title_max_r = (dh.right - action_reserve).max(tx + dip(80, d));

                if !st.inspector_badge_path.is_empty() {
                    let badge = file_badge(&st.inspector_badge_path, pal.is_dark);
                    let bw = dip(34, d);
                    let bh = dip(19, d);
                    let brc = RECT {
                        left: tx,
                        top: line1_top + dip(3, d),
                        right: tx + bw,
                        bottom: line1_top + dip(3, d) + bh,
                    };
                    if let Some(gp) = gdip {
                        gp.round_rect(hdc, &brc, dip(4, d) as f32, Some(badge.bg), None);
                    } else {
                        fill_solid(hdc, &brc, badge.bg);
                    }
                    SelectObject(hdc, st.font_badge as HGDIOBJ);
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
                    tx = brc.right + dip(9, d);
                }

                let title_txt = if st.inspector_title.is_empty() {
                    if st.lang.is_en() {
                        "Document Preview"
                    } else {
                        "文档预览"
                    }
                } else {
                    st.inspector_title.as_str()
                };
                SelectObject(hdc, st.font_heading as HGDIOBJ);
                SetTextColor(hdc, pal.ink_primary);
                let mut trc = RECT {
                    left: tx,
                    top: line1_top,
                    right: title_max_r,
                    bottom: line1_bot,
                };
                let wt = to_wide(title_txt);
                DrawTextW(
                    hdc,
                    wt.as_ptr(),
                    (wt.len() - 1) as i32,
                    &mut trc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );

                // Line 2: Quiet full path + size + date + doc stats
                let line2_top = line1_bot + dip(2, d);
                let line2_bot = dh.bottom - dip(6, d);
                SelectObject(hdc, st.font_small as HGDIOBJ);
                SetTextColor(hdc, pal.ink_muted);
                let sub_info = if !st.inspector_path.is_empty() && !st.inspector_meta.is_empty() {
                    format!("{}    {}", st.inspector_meta, st.inspector_path)
                } else if !st.inspector_meta.is_empty() {
                    st.inspector_meta.clone()
                } else {
                    st.inspector_path.clone()
                };
                let mut mrc = RECT {
                    left: dh.left + pad,
                    top: line2_top,
                    right: dh.right - pad,
                    bottom: line2_bot,
                };
                let wm = to_wide(&sub_info);
                DrawTextW(
                    hdc,
                    wm.as_ptr(),
                    (wm.len() - 1) as i32,
                    &mut mrc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX,
                );

                // Unified Pure-Paper Reading Mode Bar + Recessed Apple Segmented Track
                let mb = st.rc_inspector_bar;
                fill_solid(hdc, &mb, pal.surface);
                if st.rc_mode_track.right > st.rc_mode_track.left {
                    if let Some(gp) = gdip {
                        gp.round_rect(
                            hdc,
                            &st.rc_mode_track,
                            dip(8, d) as f32,
                            Some(pal.segment_track),
                            None,
                        );
                    } else {
                        fill_solid(hdc, &st.rc_mode_track, pal.segment_track);
                    }
                }
                draw_hairline(
                    hdc,
                    mb.left + dip(16, d),
                    mb.bottom - 1,
                    (mb.right - dip(16, d)).max(mb.left + dip(20, d)),
                    mb.bottom - 1,
                    pal.hairline,
                );

                // Draw PDF page indicator between Prev/Next buttons when in Visual Page mode
                if st.preview_mode == PreviewMode::VisualPage
                    && st.current_has_visual
                    && st.current_pdf_page_count > 1
                {
                    let pg_txt = if st.lang.is_en() {
                        format!(
                            "Page {} / {}",
                            st.current_pdf_page + 1,
                            st.current_pdf_page_count
                        )
                    } else {
                        format!(
                            "第 {} / {} 页",
                            st.current_pdf_page + 1,
                            st.current_pdf_page_count
                        )
                    };
                    let rpad = dip(16, d);
                    let w_nav = dip(68, d);
                    let mut pgrc = RECT {
                        left: mb.right - rpad - w_nav - dip(76, d),
                        top: mb.top,
                        right: mb.right - rpad - w_nav - dip(2, d),
                        bottom: mb.bottom - 1,
                    };
                    SelectObject(hdc, st.font_small_bold as HGDIOBJ);
                    SetTextColor(hdc, pal.ink_secondary);
                    let wpg = to_wide(&pg_txt);
                    DrawTextW(
                        hdc,
                        wpg.as_ptr(),
                        (wpg.len() - 1) as i32,
                        &mut pgrc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }

                // 6b. Preview In-Document Find Bar (when open in text modes)
                if st.preview_find_open
                    && st.preview_find_layout.bar_rc.bottom > st.preview_find_layout.bar_rc.top
                {
                    crate::preview_find::paint_find_bar(
                        hdc,
                        gdip,
                        &st.preview_find_layout,
                        !st.preview_find_query.trim().is_empty(),
                        st.current_match_idx,
                        st.match_entries.len(),
                        st.font_small,
                        pal,
                        d,
                        st.lang.is_en(),
                    );
                }

                // 7. Optical Reader Top Breathing Strip OR Full-Pane Visual Proof Mat
                if st.preview_mode == PreviewMode::VisualPage && st.current_has_visual {
                    fill_solid(hdc, &st.rc_preview_area, pal.thumb_mat);
                } else {
                    let top_strip = RECT {
                        left: st.rc_preview_area.left,
                        top: st.rc_preview_area.top,
                        right: st.rc_preview_area.right,
                        bottom: st.rc_preview_area.top + dip(8, d),
                    };
                    fill_solid(hdc, &top_strip, pal.surface);
                }
            }

            // 8. Quiet Structured Telemetry Footer (zero middle-dot spam)
            let foot_rc = RECT {
                left: 0,
                top: st.footer_y,
                right: client_rc.right,
                bottom: client_rc.bottom,
            };
            fill_solid(hdc, &foot_rc, pal.footer_bg);
            draw_hairline(hdc, 0, st.footer_y, client_rc.right, st.footer_y, pal.hairline);

            let dot_clr = if st.scanning || st.paused {
                pal.status_warn
            } else {
                pal.status_ok
            };
            let dot_x = (m + dip(4, d)) as f32;
            let dot_y = ((foot_rc.top + foot_rc.bottom) as f32) * 0.5;
            if let Some(gp) = gdip {
                gp.fill_dot(hdc, dot_x, dot_y, dip(3, d) as f32 + 0.4, dot_clr);
            }

            let left_status = if let Some(ref ov) = st.status_override {
                ov.clone()
            } else if st.lang.is_en() {
                let state_s = if st.scanning {
                    "Updating index"
                } else if st.paused {
                    "Monitoring paused"
                } else {
                    "Watching"
                };
                let name_only_cnt = st.docs_count.saturating_sub(st.indexed_count);
                if name_only_cnt > 0 {
                    format!(
                        "{state_s}   {} full-text · {} filenames",
                        format_count(st.indexed_count),
                        format_count(name_only_cnt)
                    )
                } else {
                    format!("{}   {} documents indexed", state_s, format_count(st.indexed_count))
                }
            } else {
                let state_s = if st.scanning {
                    "正在增量更新"
                } else if st.paused {
                    "监控已暂停"
                } else {
                    "实时监控中"
                };
                let name_only_cnt = st.docs_count.saturating_sub(st.indexed_count);
                if name_only_cnt > 0 {
                    format!(
                        "{state_s}   全文 {} · 文件名兜底 {}",
                        format_count(st.indexed_count),
                        format_count(name_only_cnt)
                    )
                } else {
                    format!("{}   已收录 {} 份文档", state_s, format_count(st.indexed_count))
                }
            };

            let mut mode_tags = Vec::new();
            let pwr = query_power_state();
            if pwr.on_battery {
                mode_tags.push(if st.lang.is_en() { "Battery Saver" } else { "省电模式" });
            }
            if st.opt_regex {
                mode_tags.push(if st.lang.is_en() { "Regex" } else { "正则" });
            }
            if st.opt_semantic {
                mode_tags.push(if st.lang.is_en() { "Semantic" } else { "语义" });
            }
            let right_hint = if !mode_tags.is_empty() {
                let tags = mode_tags.join("  ");
                if st.lang.is_en() {
                    format!("{tags}    Alt+Q Show   Ctrl+F Search   Esc Hide")
                } else {
                    format!("{tags}    Alt+Q 唤起   Ctrl+F 搜索   Esc 隐藏")
                }
            } else if st.lang.is_en() {
                "Alt+Q Show   Ctrl+F Search   F3 Next Match   Esc Hide".to_string()
            } else {
                "Alt+Q 唤起   Ctrl+F 搜索   F3 下一处   Esc 隐藏".to_string()
            };

            SelectObject(hdc, st.font_small as HGDIOBJ);
            SetTextColor(hdc, pal.ink_secondary);
            let mut lrc = RECT {
                left: m + dip(15, d),
                top: foot_rc.top + 1,
                right: client_rc.right / 2 + dip(120, d),
                bottom: foot_rc.bottom,
            };
            let wl = to_wide(&left_status);
            DrawTextW(
                hdc,
                wl.as_ptr(),
                (wl.len() - 1) as i32,
                &mut lrc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let mut pill_left_limit = client_rc.right - m;
            if let Some(ref upd) = st.available_update {
                let pill_text = if st.lang.is_en() {
                    format!("↑ Update v{}", upd.version)
                } else {
                    format!("↑ 新版本 v{}", upd.version)
                };
                let pill_w = dip(if st.lang.is_en() { 112 } else { 108 }, d);
                let pill_h = dip(20, d);
                let pill_y = foot_rc.top + ((foot_rc.bottom - foot_rc.top) - pill_h) / 2;
                let pill_rc = RECT {
                    left: client_rc.right - m - pill_w,
                    top: pill_y,
                    right: client_rc.right - m,
                    bottom: pill_y + pill_h,
                };
                st.rc_update_pill.set(pill_rc);
                pill_left_limit = pill_rc.left - dip(12, d);
                if let Some(gp) = gdip {
                    gp.round_rect(
                        hdc,
                        &pill_rc,
                        (pill_h as f32) * 0.5,
                        Some(pal.accent_soft),
                        Some((pal.accent, 1.0)),
                    );
                }
                SelectObject(hdc, st.font_small_bold as HGDIOBJ);
                SetTextColor(hdc, pal.accent);
                let mut prc = pill_rc;
                let wp = to_wide(&pill_text);
                DrawTextW(
                    hdc,
                    wp.as_ptr(),
                    (wp.len() - 1) as i32,
                    &mut prc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(hdc, st.font_small as HGDIOBJ);
            } else {
                st.rc_update_pill.set(zeroed());
            }

            SetTextColor(hdc, pal.ink_muted);
            let mut rrc = RECT {
                left: client_rc.right / 2,
                top: foot_rc.top + 1,
                right: pill_left_limit,
                bottom: foot_rc.bottom,
            };
            let wr = to_wide(&right_hint);
            DrawTextW(
                hdc,
                wr.as_ptr(),
                (wr.len() - 1) as i32,
                &mut rrc,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            SelectObject(hdc, old_f);
        });

        if let Some(c) = canvas {
            c.present();
        }
    }

    // -------------------------------------------------------------------------
    // Theme, Language, Typography & RichEdit Reader Formatting
    // -------------------------------------------------------------------------

    unsafe fn apply_dwm_chrome(hwnd: HWND, dark: bool) {
        let pal = palette(dark);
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
                let _ = f(hwnd, 34, &pal.hairline as *const _ as *const _, 4); // DWMWA_BORDER_COLOR
                let _ = f(hwnd, 35, &pal.chrome_bg as *const _ as *const _, 4); // DWMWA_CAPTION_COLOR
                let _ = f(hwnd, 36, &pal.ink_primary as *const _ as *const _, 4);
                // DWMWA_TEXT_COLOR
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
        if let Some(f) = GetProcAddress(ux, std::ptr::without_provenance::<u8>(135)) {
            type SetPrefMode = unsafe extern "system" fn(i32) -> i32;
            let set_mode: SetPrefMode = std::mem::transmute(f);
            let _ = set_mode(if dark { 2 } else { 3 });
        }
        allow_dark_window(hwnd, dark);
        if let Some(f) = GetProcAddress(ux, std::ptr::without_provenance::<u8>(136)) {
            type FlushFn = unsafe extern "system" fn();
            let flush: FlushFn = std::mem::transmute(f);
            flush();
        }
    }

    fn current_preview_font_pt() -> i32 {
        STATE.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|st| st.preview_font_pt))
                .unwrap_or(11)
        })
    }

    unsafe fn apply_richedit_reader_style(hwnd_preview: HWND, pal: &Palette, is_code: bool) {
        apply_richedit_reader_style_ex(
            hwnd_preview,
            pal,
            is_code,
            false,
            current_preview_font_pt(),
        );
    }

    unsafe fn apply_richedit_reader_style_ex(
        hwnd_preview: HWND,
        pal: &Palette,
        is_code: bool,
        is_table: bool,
        font_pt: i32,
    ) {
        SendMessageW(hwnd_preview, EM_SETBKGNDCOLOR, 0, pal.surface as isize);

        // Toggle word-wrap vs aligned horizontal-scroll spreadsheet grid mode
        let style = GetWindowLongPtrW(hwnd_preview, GWL_STYLE) as u32;
        let has_hscroll = (style & WS_HSCROLL_FLAG) != 0;
        if is_table {
            if !has_hscroll {
                SetWindowLongPtrW(hwnd_preview, GWL_STYLE, (style | WS_HSCROLL_FLAG) as isize);
                SetWindowPos(
                    hwnd_preview,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE_FLAG | SWP_NOSIZE_FLAG | SWP_NOZORDER_FLAG | SWP_FRAMECHANGED_FLAG,
                );
            }
            SendMessageW(hwnd_preview, EM_SETTARGETDEVICE_MSG, 0, 1);
        } else {
            if has_hscroll {
                SetWindowLongPtrW(hwnd_preview, GWL_STYLE, (style & !WS_HSCROLL_FLAG) as isize);
                SetWindowPos(
                    hwnd_preview,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE_FLAG | SWP_NOSIZE_FLAG | SWP_NOZORDER_FLAG | SWP_FRAMECHANGED_FLAG,
                );
            }
            SendMessageW(hwnd_preview, EM_SETTARGETDEVICE_MSG, 0, 0);
        }

        let clamped_pt = font_pt.clamp(8, 28);
        let twips = if is_table || is_code {
            (clamped_pt - 1).max(8) * 20
        } else {
            clamped_pt * 20
        };
        let mut cf: CharFormat2W = zeroed();
        cf.cb_size = size_of::<CharFormat2W>() as u32;
        cf.dw_mask = CFM_COLOR | CFM_FACE | CFM_SIZE;
        cf.cr_text_color = pal.ink_primary;
        cf.y_height = twips;
        // NSimSun has exact 2:1 CJK-to-ASCII column ratio on Windows for razor-straight spreadsheet columns
        let face = if is_table {
            "NSimSun"
        } else if is_code {
            "Consolas"
        } else {
            "Microsoft YaHei UI"
        };
        for (dst, ch) in cf.sz_face_name.iter_mut().zip(face.encode_utf16()) {
            *dst = ch;
        }
        SendMessageW(
            hwnd_preview,
            EM_SETCHARFORMAT,
            SCF_ALL,
            &cf as *const _ as isize,
        );

        let mut pf: ParaFormat2 = zeroed();
        pf.cb_size = size_of::<ParaFormat2>() as u32;
        pf.dw_mask = PFM_LINESPACING;
        pf.b_line_spacing_rule = 5; // Multiple of 20 -> 27 = 1.35x airy reading rhythm
        pf.dy_line_spacing = if is_table {
            23
        } else if is_code {
            24
        } else {
            27
        };
        SendMessageW(hwnd_preview, EM_SETPARAFORMAT, 0, &pf as *const _ as isize);
    }

    unsafe fn zoom_preview_font(delta_pt: Option<i32>) {
        let updated = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let next_pt = match delta_pt {
                Some(d) => (st.preview_font_pt + d).clamp(8, 28),
                None => 11,
            };
            if next_pt == st.preview_font_pt {
                return None;
            }
            st.preview_font_pt = next_pt;
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("ui.preview_font_pt", &next_pt.to_string());
            }
            Some((
                st.hwnd_preview,
                st.hwnd_main,
                st.rich_edit_loaded,
                palette(st.dark_mode),
                st.current_is_code,
                st.current_is_table,
                next_pt,
                st.lang.is_en(),
                st.current_hit.is_some(),
            ))
        });

        if let Some((hp, hm, rich, pal, is_code, is_table, pt, en, has_hit)) = updated {
            if rich {
                let top_line = SendMessageW(hp, EM_GETFIRSTVISIBLELINE_MSG, 0, 0) as i32;
                SendMessageW(hp, WM_SETREDRAW_MSG, 0, 0);
                apply_richedit_reader_style_ex(hp, pal, is_code, is_table, pt);
                if has_hit {
                    let info = STATE.with(|c| {
                        let b = c.borrow();
                        let st = b.as_ref()?;
                        Some((
                            get_window_text(st.hwnd_preview),
                            st.highlight_terms.clone(),
                            st.active_regex.clone(),
                        ))
                    });
                    if let Some((txt, terms, regex)) = info {
                        let _ = highlight_terms_in_richedit(
                            hp,
                            &txt,
                            &terms,
                            regex.as_deref(),
                            is_code,
                            en,
                        );
                    }
                }
                SendMessageW(hp, WM_SETREDRAW_MSG, 1, 0);
                let cur_top = SendMessageW(hp, EM_GETFIRSTVISIBLELINE_MSG, 0, 0) as i32;
                if top_line > 0 && cur_top != top_line {
                    SendMessageW(hp, EM_LINESCROLL_MSG, 0, (top_line - cur_top) as isize);
                }
                InvalidateRect(hp, null(), 1);
            }
            set_status_override(Some(if en {
                format!("Preview font: {pt} pt (Ctrl+Wheel zoom · Ctrl+0 reset)")
            } else {
                format!("预览字号：{pt} pt（Ctrl+滚轮缩放 · Ctrl+0 重置）")
            }));
            InvalidateRect(hm, null(), 0);
        }
    }

    unsafe extern "system" fn preview_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEWHEEL_MSG if (wparam & MK_CONTROL_FLAG) != 0 => {
                let delta = ((wparam >> 16) as u16) as i16;
                if delta > 0 {
                    zoom_preview_font(Some(1));
                } else if delta < 0 {
                    zoom_preview_font(Some(-1));
                }
                return 0;
            }
            WM_KEYDOWN => {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                if ctrl {
                    match wparam as u16 {
                        0x30 | 0x60 => {
                            zoom_preview_font(None);
                            return 0;
                        }
                        0xBB | 0x6B => {
                            zoom_preview_font(Some(1));
                            return 0;
                        }
                        0xBD | 0x6D => {
                            zoom_preview_font(Some(-1));
                            return 0;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        let orig = ORIG_PREVIEW_PROC.load(Ordering::Relaxed);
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

    unsafe fn apply_theme(hwnd: HWND, dark: bool) {
        apply_dwm_chrome(hwnd, dark);
        let pal = palette(dark);

        let handles = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            st.dark_mode = dark;
            st.brushes.destroy();
            st.brushes = ThemeBrushes::create(pal);
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("ui.dark_mode", if dark { "1" } else { "0" });
            }
            Some((
                st.rich_edit_loaded,
                st.hwnd_list,
                st.hwnd_header,
                st.hwnd_preview,
                st.selected_hit_idx,
                st.settings_dlg.as_ref().map(|d| d.hwnd),
            ))
        });
        let Some((rich_edit_loaded, h_list, h_header, h_preview, sel_idx, set_hwnd)) = handles
        else {
            return;
        };

        enable_uxtheme_dark_app(hwnd, dark);
        let en_now = STATE.with(|c| c.borrow().as_ref().map(|s| s.lang.is_en()).unwrap_or(false));
        crate::launcher::sync_appearance(dark, en_now);
        let explorer_theme = if dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        };
        allow_dark_window(h_list, dark);
        apply_uxtheme(h_list, explorer_theme);
        if !h_header.is_null() {
            allow_dark_window(h_header, dark);
            InvalidateRect(h_header, null(), 1);
        }
        allow_dark_window(h_preview, dark);
        apply_uxtheme(h_preview, explorer_theme);

        let side_by_side =
            STATE.with(|c| c.borrow().as_ref().map(|s| s.side_by_side).unwrap_or(true));
        let list_bg = if side_by_side {
            pal.sidebar_bg
        } else {
            pal.surface
        };
        SendMessageW(h_list, LVM_SETBKCOLOR, 0, list_bg as isize);
        SendMessageW(h_list, LVM_SETTEXTBKCOLOR, 0, list_bg as isize);
        SendMessageW(h_list, LVM_SETTEXTCOLOR, 0, pal.ink_primary as isize);
        if rich_edit_loaded {
            apply_richedit_reader_style(h_preview, pal, false);
        }

        if let Some(sh) = set_hwnd {
            apply_dwm_chrome(sh, dark);
            InvalidateRect(sh, null(), 1);
        }

        if let Some(idx) = sel_idx {
            show_preview_for_index(idx);
        } else {
            reset_preview_welcome();
        }
        InvalidateRect(h_list, null(), 1);
        InvalidateRect(h_preview, null(), 1);
        RedrawWindow(
            hwnd,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
        crate::diff_ui::sync_diff_theme(dark);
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
                st.date_idx,
                st.sort_idx,
                st.side_by_side,
                st.selected_hit_idx.is_none(),
                st.hwnd_search,
                st.hwnd_btn_search,
                st.hwnd_btn_rescan,
                st.hwnd_btn_settings,
                st.hwnd_tabs,
                st.hwnd_chk_name_only,
                st.hwnd_btn_date,
                st.hwnd_btn_sort,
                st.hwnd_btn_layout,
                st.hwnd_btn_empty_quick,
                st.hwnd_btn_empty_add,
                st.hwnd_btn_open_file,
                st.hwnd_btn_mode_full,
                st.hwnd_btn_mode_matches,
                st.hwnd_btn_mode_visual,
                st.hwnd_btn_pfind_toggle,
                st.hwnd_pfind_edit,
                st.hwnd_btn_page_prev,
                st.hwnd_btn_page_next,
                st.hwnd_btn_prev,
                st.hwnd_btn_next,
                st.hwnd_btn_open_dir,
                st.hwnd_btn_copy_all,
                st.hwnd_btn_doc_diff,
                st.hwnd_list,
            ))
        });
        let Some((
            scanning,
            date_idx,
            sort_idx,
            side_by_side,
            no_sel,
            h_search,
            h_btn_search,
            h_rescan,
            h_settings,
            tabs,
            h_name,
            h_date,
            h_sort,
            h_layout,
            h_empty_quick,
            h_empty_add,
            h_open_file,
            h_mode_full,
            h_mode_matches,
            h_mode_visual,
            h_pfind_toggle,
            h_pfind_edit,
            h_page_prev,
            h_page_next,
            h_prev,
            h_next,
            h_open_dir,
            h_copy,
            h_doc_diff,
            h_list,
        )) = snap
        else {
            return;
        };

        set_window_text(hwnd, if en { "WispSeek" } else { "WispSeek 轻觅" });
        set_window_text(h_btn_search, if en { "Search" } else { "搜索" });
        set_window_text(
            h_rescan,
            match (en, scanning) {
                (true, true) => "Stop",
                (true, false) => "Refresh",
                (false, true) => "停止更新",
                (false, false) => "更新索引",
            },
        );
        set_window_text(h_settings, if en { "Folders" } else { "索引目录" });
        set_window_text(
            h_empty_quick,
            if en {
                "Quick Start (Desktop, Docs & Downloads)"
            } else {
                "极速开始（桌面 + 文档 + 下载）"
            },
        );
        set_window_text(
            h_empty_add,
            if en {
                "Custom / Full disk..."
            } else {
                "自选目录 / 全盘..."
            },
        );
        set_window_text(h_pfind_toggle, if en { "Find" } else { "页内查找" });
        let pfind_cue = to_wide(if en {
            "Find in document... (Enter next · Esc close)"
        } else {
            "在当前文档内查找... (Enter 下一处 · Esc 关闭)"
        });
        SendMessageW(
            h_pfind_edit,
            EM_SETCUEBANNER_VAL,
            1,
            pfind_cue.as_ptr() as isize,
        );

        for (i, t) in tab_labels(en).iter().enumerate() {
            set_window_text(tabs[i], t);
            InvalidateRect(tabs[i], null(), 1);
        }
        set_window_text(h_name, if en { "Name only" } else { "仅文件名" });
        set_window_text(h_date, date_labels(en)[date_idx.min(4)]);
        set_window_text(h_sort, sort_labels(en)[sort_idx.min(3)]);
        set_window_text(
            h_layout,
            match (en, side_by_side) {
                (true, true) => "Stack",
                (true, false) => "Split",
                (false, true) => "上下分栏",
                (false, false) => "左右分栏",
            },
        );
        set_window_text(h_open_file, if en { "Open" } else { "打开文件" });
        set_window_text(h_mode_full, if en { "Full text" } else { "全文预览" });
        set_window_text(h_mode_matches, if en { "Matches" } else { "命中汇总" });
        set_window_text(h_mode_visual, if en { "Page view" } else { "原页预览" });
        set_window_text(h_page_prev, if en { "Prev" } else { "上一页" });
        set_window_text(h_page_next, if en { "Next" } else { "下一页" });
        set_window_text(h_prev, if en { "Prev" } else { "上一处" });
        set_window_text(h_next, if en { "Next" } else { "下一处" });
        set_window_text(h_open_dir, if en { "Folder" } else { "目录" });
        set_window_text(h_copy, if en { "Copy" } else { "复制" });
        set_window_text(h_doc_diff, if en { "Diff" } else { "对比" });

        let col_titles = if en {
            [
                "Filename",
                "Matched Snippet",
                "Size",
                "Modified",
                "Location",
            ]
        } else {
            ["文件名", "命中片段", "大小", "修改时间", "所在路径"]
        };
        for (i, t) in col_titles.iter().enumerate() {
            set_column_title(h_list, i as i32, t);
        }
        if no_sel {
            reset_preview_welcome();
        }
        layout_controls(hwnd);
        let cue = to_wide(if en {
            "Type keywords and press Enter or click Search (e.g. ext:pdf budget)"
        } else {
            "输入关键词后按 Enter 或点击右侧「搜索」（支持拼音首字母如 cwbb）"
        });
        SendMessageW(h_search, EM_SETCUEBANNER_VAL, 1, cue.as_ptr() as isize);
    }

    unsafe fn reset_preview_welcome() {
        let info = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.inspector_title.clear();
            st.inspector_path.clear();
            st.inspector_badge_path.clear();
            st.inspector_meta.clear();
            st.selected_hit_idx = None;
            st.current_hit = None;
            st.current_full_text.clear();
            st.current_has_visual = false;
            st.current_pdf_page = 0;
            st.current_pdf_page_count = 0;
            st.preview_mode = PreviewMode::FullText;
            st.preview_req_id = st.preview_req_id.wrapping_add(1);
            st.match_entries.clear();
            st.current_match_idx = 0;
            Some((
                st.hwnd_preview,
                st.lang.is_en(),
                palette(st.dark_mode),
                st.rich_edit_loaded,
                st.hwnd_main,
            ))
        });
        let Some((hp, en, pal, rich, hm)) = info else {
            return;
        };
        let body = if en {
            "Select any result to inspect its full text, all matches summary, or rendered PDF/image page.\r\n\r\n  ↑ / ↓          Navigate results while typing\r\n  Enter          Open selected file (Shift+Enter reveals folder)\r\n  F3 / Shift+F3  Jump between matches inside document\r\n  Alt+Q / Esc    Toggle window or hide to tray"
        } else {
            "选中任意结果，即可在右侧查看全文预览、全部命中上下文汇总或 PDF/图片原页。\r\n\r\n  ↑ / ↓          搜索框内直接上下切换结果\r\n  Enter          打开当前文档（Shift+Enter 定位目录）\r\n  F3 / Shift+F3  在文档内逐处跳转匹配\r\n  Alt+Q / Esc    全局呼出或隐藏至托盘"
        };
        set_window_text(hp, body);
        if rich {
            apply_richedit_reader_style(hp, pal, true);
            let mut cf: CharFormat2W = zeroed();
            cf.cb_size = size_of::<CharFormat2W>() as u32;
            cf.dw_mask = CFM_COLOR | CFM_FACE | CFM_SIZE;
            cf.cr_text_color = pal.ink_muted;
            cf.y_height = 195;
            for (dst, ch) in cf
                .sz_face_name
                .iter_mut()
                .zip("Microsoft YaHei UI".encode_utf16())
            {
                *dst = ch;
            }
            SendMessageW(hp, EM_SETCHARFORMAT, SCF_ALL, &cf as *const _ as isize);
        }
        clear_thumbnail();
        update_action_enabled_states();
        InvalidateRect(hm, null(), 0);
    }

    unsafe fn update_action_enabled_states() {
        let snap = STATE.with(|c| {
            let Ok(b) = c.try_borrow() else {
                return None;
            };
            let st = b.as_ref()?;
            let total = st.match_entries.len();
            let en = st.lang.is_en();
            let ml_label = if total > 0 {
                format!("{} / {}", st.current_match_idx + 1, total)
            } else {
                String::new()
            };
            let matches_tab_label = if total > 0 {
                if en {
                    format!("Matches ({total})")
                } else {
                    format!("命中汇总 ({total})")
                }
            } else if en {
                "Matches".to_string()
            } else {
                "命中汇总".to_string()
            };
            let is_visual = st.preview_mode == PreviewMode::VisualPage && st.current_has_visual;
            Some((
                st.selected_hit_idx.is_some(),
                !st.hits.is_empty(),
                total > 0,
                is_visual,
                st.current_pdf_page > 0,
                st.current_pdf_page + 1 < st.current_pdf_page_count,
                ml_label,
                matches_tab_label,
                st.hwnd_btn_open_file,
                st.hwnd_btn_mode_full,
                st.hwnd_btn_mode_matches,
                st.hwnd_btn_mode_visual,
                st.hwnd_btn_page_prev,
                st.hwnd_btn_page_next,
                st.hwnd_btn_matches,
                st.hwnd_btn_prev,
                st.hwnd_btn_next,
                st.hwnd_btn_open_dir,
                st.hwnd_btn_copy_all,
                st.hwnd_btn_doc_diff,
            ))
        });
        let Some((
            has_sel,
            has_hits,
            has_matches,
            is_visual,
            can_pg_prev,
            can_pg_next,
            ml_label,
            matches_tab_label,
            h_open,
            h_mfull,
            h_mmatch,
            h_mvis,
            h_pg_prev,
            h_pg_next,
            h_ml,
            h_prev,
            h_next,
            h_dir,
            h_copy,
            h_diff,
        )) = snap
        else {
            return;
        };
        set_window_text(h_ml, &ml_label);
        set_window_text(h_mmatch, &matches_tab_label);
        if has_hits {
            ShowWindow(
                h_ml,
                if !is_visual && has_matches {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
        EnableWindow(h_open, i32::from(has_sel));
        EnableWindow(h_ml, i32::from(has_matches));
        EnableWindow(h_prev, i32::from(has_matches));
        EnableWindow(h_next, i32::from(has_matches));
        EnableWindow(h_dir, i32::from(has_sel));
        EnableWindow(h_copy, i32::from(has_sel));
        EnableWindow(h_diff, i32::from(has_sel));
        EnableWindow(h_pg_prev, i32::from(can_pg_prev));
        EnableWindow(h_pg_next, i32::from(can_pg_next));
        for h in [
            h_open, h_mfull, h_mmatch, h_mvis, h_pg_prev, h_pg_next, h_ml, h_prev, h_next, h_dir,
            h_copy, h_diff,
        ] {
            InvalidateRect(h, null(), 0);
        }
    }

    unsafe fn toggle_split_layout(hwnd: HWND) {
        let info = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.side_by_side = !st.side_by_side;
            let side = st.side_by_side;
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("ui.split_layout", if side { "side" } else { "stack" });
            }
            Some((
                st.hwnd_list,
                st.hwnd_btn_layout,
                side,
                st.dpi,
                st.lang.is_en(),
            ))
        });
        let Some((hl, h_btn, side, dpi, en)) = info else {
            return;
        };
        let mut style = GetWindowLongPtrW(hl, GWL_STYLE) as u32;
        if side {
            style |= LVS_NOCOLUMNHEADER;
        } else {
            style &= !LVS_NOCOLUMNHEADER;
        }
        SetWindowLongPtrW(hl, GWL_STYLE, style as isize);
        set_listview_row_height(hl, dip(if side { 92 } else { 34 }, dpi));
        let dark_now = STATE.with(|c| c.borrow().as_ref().map(|s| s.dark_mode).unwrap_or(false));
        let pal_now = palette(dark_now);
        let list_bg = if side {
            pal_now.sidebar_bg
        } else {
            pal_now.surface
        };
        SendMessageW(hl, LVM_SETBKCOLOR, 0, list_bg as isize);
        SendMessageW(hl, LVM_SETTEXTBKCOLOR, 0, list_bg as isize);
        set_window_text(
            h_btn,
            match (en, side) {
                (true, true) => "Stack",
                (true, false) => "Split",
                (false, true) => "上下分栏",
                (false, false) => "左右分栏",
            },
        );
        layout_controls(hwnd);
        InvalidateRect(hl, null(), 1);
    }

    unsafe fn refresh_index_counts() {
        let hm = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            if let Ok(g) = st.store.lock() {
                if let Ok(s) = g.status() {
                    st.indexed_count = s.indexed;
                    st.docs_count = s.docs;
                    st.roots_count = s.roots.len();
                }
            }
            Some(st.hwnd_main)
        });
        if let Some(h) = hm {
            InvalidateRect(h, null(), 0);
        }
    }

    unsafe fn set_status_override(msg: Option<String>) {
        let hm = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.status_override = msg;
            Some((st.hwnd_main, st.footer_y))
        });
        if let Some((h, fy)) = hm {
            let mut rc: RECT = zeroed();
            GetClientRect(h, &mut rc);
            rc.top = fy;
            InvalidateRect(h, &rc, 0);
        }
    }

    // -------------------------------------------------------------------------
    // Shortcuts, Tray, Columns & Thumbnails
    // -------------------------------------------------------------------------

    unsafe fn handle_global_shortcuts(msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let vk = msg.wParam as u16;
        if vk == VK_ESCAPE {
            let close_pfind = STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.preview_find_open)
                    .unwrap_or(false)
            });
            if close_pfind {
                close_preview_find_bar();
                return true;
            }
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
            let shift = (GetKeyState(VK_SHIFT as i32) & (0x8000u16 as i16)) != 0;
            let open_in_doc = STATE
                .with(|c| {
                    let b = c.borrow();
                    let st = b.as_ref()?;
                    let can_pfind = st.current_hit.is_some()
                        && !(st.preview_mode == PreviewMode::VisualPage && st.current_has_visual);
                    Some(
                        can_pfind
                            && (shift
                                || msg.hwnd == st.hwnd_preview
                                || msg.hwnd == st.hwnd_pfind_edit),
                    )
                })
                .unwrap_or(false);
            if open_in_doc {
                open_preview_find_bar();
            } else {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        SetFocus(st.hwnd_search);
                        SendMessageW(st.hwnd_search, EM_SETSEL, 0, -1);
                    }
                });
            }
            return true;
        }
        if vk == b'D' as u16 && (GetKeyState(VK_CONTROL as i32) & (0x8000u16 as i16)) != 0 {
            let main_hwnd = STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd_main));
            if let Some(h) = main_hwnd {
                open_diff_for_current_selection(h);
                return true;
            }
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
                lv.stateMask = LVIS_SELECTED;
                lv.state = LVIS_SELECTED;
                SendMessageW(hl, 0x102B, usize::MAX, &lv as *const _ as isize);
                return true;
            }
        }
        if vk == VK_RETURN {
            let (is_list, is_pfind) = STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| (msg.hwnd == st.hwnd_list, msg.hwnd == st.hwnd_pfind_edit))
                    .unwrap_or((false, false))
            });
            if is_pfind {
                let shift = (GetKeyState(VK_SHIFT as i32) & (0x8000u16 as i16)) != 0;
                jump_preview_match(!shift);
                return true;
            }
            if is_list {
                open_selected_hit(false);
                return true;
            }
        }
        false
    }

    unsafe fn trigger_quick_start_onboarding(hwnd: HWND) {
        let folders = wispseek::disks::quick_start_user_folders();
        if folders.is_empty() {
            open_settings_window(hwnd);
            return;
        }
        let (added, en) = STATE.with(|c| {
            let b = c.borrow();
            let Some(st) = b.as_ref() else {
                return (0usize, false);
            };
            let mut count = 0usize;
            if let Ok(mut g) = st.store.lock() {
                for dir in &folders {
                    if g.add_root(dir).is_ok() {
                        count += 1;
                    }
                }
            }
            (count, st.lang.is_en())
        });
        if added > 0 {
            refresh_index_counts();
            layout_controls(hwnd);
            set_status_override(Some(if en {
                format!("Quick Start added {added} user folders — indexing now...")
            } else {
                format!("已极速添加 {added} 个常用目录（桌面/文档/下载），正在后台建立索引...")
            }));
            trigger_background_scan();
            STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    SetFocus(st.hwnd_search);
                }
            });
        } else {
            open_settings_window(hwnd);
        }
    }

    unsafe fn open_preview_find_bar() {
        let info = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.current_hit.as_ref()?;
            if st.preview_mode == PreviewMode::VisualPage && st.current_has_visual {
                st.preview_mode = PreviewMode::FullText;
            }
            st.preview_find_open = true;
            Some((st.hwnd_main, st.hwnd_pfind_edit))
        });
        if let Some((hm, he)) = info {
            layout_controls(hm);
            SetFocus(he);
            SendMessageW(he, EM_SETSEL, 0, -1);
            InvalidateRect(hm, null(), 0);
        }
    }

    unsafe fn close_preview_find_bar() {
        let info = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            if !st.preview_find_open {
                return None;
            }
            let had_q = !st.preview_find_query.trim().is_empty();
            st.preview_find_open = false;
            st.preview_find_query.clear();
            Some((st.hwnd_main, st.hwnd_pfind_edit, st.hwnd_preview, had_q))
        });
        if let Some((hm, he, hp, had_q)) = info {
            set_window_text(he, "");
            layout_controls(hm);
            if had_q {
                render_current_preview_mode();
            }
            SetFocus(hp);
            InvalidateRect(hm, null(), 0);
        }
    }

    unsafe fn insert_column(hwnd_list: HWND, idx: i32, title: &str, width: i32, fmt: i32) {
        let mut wide = to_wide(title);
        let col = LVCOLUMNW {
            mask: LVCF_FMT | LVCF_WIDTH | LVCF_TEXT,
            fmt,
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
        let tip = to_wide("WispSeek (Alt+Q)");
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
            let himl = create(1, height_px, 0x20, 1, 1);
            if himl != 0 {
                SendMessageW(hwnd_list, LVM_SETIMAGELIST_VAL, LVSIL_SMALL_VAL, himl);
            }
        }
    }

    unsafe fn load_image_hbitmap(
        st: &mut AppState,
        path: &Path,
        max_w: u32,
        max_h: u32,
    ) -> HBITMAP {
        let Some(ref gdip) = st.gdip else {
            return null_mut();
        };
        let m = gdip.module;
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
        let mw = max_w.clamp(160, 1200) as f64;
        let mh = max_h.clamp(160, 1200) as f64;
        let (tw, th) = if iw > 0 && ih > 0 {
            let scale = (mw / iw as f64).min(mh / ih as f64).min(1.0);
            (
                ((iw as f64 * scale).round() as u32).max(24),
                ((ih as f64 * scale).round() as u32).max(24),
            )
        } else {
            (mw as u32, mh as u32)
        };
        let mut thumb: *mut core::ffi::c_void = null_mut();
        let bg = if st.dark_mode {
            0xFF12_151A
        } else {
            0xFFF1_F3F6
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
        if let Ok(env_p) = std::env::var("WISPSEEK_PDFIUM_PATH") {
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

    unsafe fn paint_pdf_highlight_boxes(
        m: HMODULE,
        page: *mut core::ffi::c_void,
        tw: i32,
        th: i32,
        dib_bits: *mut u8,
        terms: &[String],
        pal: &Palette,
    ) {
        if terms.is_empty() || dib_bits.is_null() || tw <= 0 || th <= 0 {
            return;
        }
        let (
            Some(f_text_load),
            Some(f_text_close),
            Some(f_find_start),
            Some(f_find_next),
            Some(f_find_close),
            Some(f_sch_idx),
            Some(f_sch_cnt),
            Some(f_cnt_rects),
            Some(f_get_rect),
            Some(f_page_to_dev),
        ) = (
            GetProcAddress(m, c"FPDFText_LoadPage".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_ClosePage".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_FindStart".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_FindNext".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_FindClose".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_GetSchResultIndex".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_GetSchCount".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_CountRects".as_ptr().cast()),
            GetProcAddress(m, c"FPDFText_GetRect".as_ptr().cast()),
            GetProcAddress(m, c"FPDF_PageToDevice".as_ptr().cast()),
        )
        else {
            return;
        };

        type TextLoadFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> *mut core::ffi::c_void;
        type TextCloseFn = unsafe extern "C" fn(*mut core::ffi::c_void);
        type FindStartFn = unsafe extern "C" fn(
            *mut core::ffi::c_void,
            *const u16,
            u32,
            i32,
        ) -> *mut core::ffi::c_void;
        type FindNextFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;
        type SchIntFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;
        type CountRectsFn = unsafe extern "C" fn(*mut core::ffi::c_void, i32, i32) -> i32;
        type GetRectFn = unsafe extern "C" fn(
            *mut core::ffi::c_void,
            i32,
            *mut f64,
            *mut f64,
            *mut f64,
            *mut f64,
        ) -> i32;
        type PageToDevFn = unsafe extern "C" fn(
            *mut core::ffi::c_void,
            i32,
            i32,
            i32,
            i32,
            i32,
            f64,
            f64,
            *mut i32,
            *mut i32,
        ) -> i32;

        let text_load: TextLoadFn = std::mem::transmute(f_text_load);
        let text_close: TextCloseFn = std::mem::transmute(f_text_close);
        let find_start: FindStartFn = std::mem::transmute(f_find_start);
        let find_next: FindNextFn = std::mem::transmute(f_find_next);
        let find_close: TextCloseFn = std::mem::transmute(f_find_close);
        let sch_idx: SchIntFn = std::mem::transmute(f_sch_idx);
        let sch_cnt: SchIntFn = std::mem::transmute(f_sch_cnt);
        let cnt_rects: CountRectsFn = std::mem::transmute(f_cnt_rects);
        let get_rect: GetRectFn = std::mem::transmute(f_get_rect);
        let page_to_dev: PageToDevFn = std::mem::transmute(f_page_to_dev);

        let text_page = text_load(page);
        if text_page.is_null() {
            return;
        }

        for (t_idx, raw_term) in terms.iter().enumerate() {
            let needle = raw_term.trim_end_matches('*').trim();
            if needle.is_empty() {
                continue;
            }
            let (hr, hg, hb) = pal.pdf_highlight_rgb(t_idx);
            let wide: Vec<u16> = needle.encode_utf16().chain(Some(0)).collect();
            let handle = find_start(text_page, wide.as_ptr(), 0, 0);
            if handle.is_null() {
                continue;
            }
            let mut hits_drawn = 0usize;
            while find_next(handle) != 0 && hits_drawn < 80 {
                let start_idx = sch_idx(handle);
                let count = sch_cnt(handle);
                if start_idx >= 0 && count > 0 {
                    let rc_n = cnt_rects(text_page, start_idx, count);
                    for ri in 0..rc_n.min(8) {
                        let (mut l, mut t, mut r, mut b) = (0.0, 0.0, 0.0, 0.0);
                        if get_rect(text_page, ri, &mut l, &mut t, &mut r, &mut b) != 0 {
                            let (mut x0, mut y0, mut x1, mut y1) = (0, 0, 0, 0);
                            page_to_dev(page, 0, 0, tw, th, 0, l, t, &mut x0, &mut y0);
                            page_to_dev(page, 0, 0, tw, th, 0, r, b, &mut x1, &mut y1);
                            let rx0 = (x0.min(x1) - 2).clamp(0, tw - 1);
                            let rx1 = (x0.max(x1) + 2).clamp(0, tw - 1);
                            let ry0 = (y0.min(y1) - 2).clamp(0, th - 1);
                            let ry1 = (y0.max(y1) + 2).clamp(0, th - 1);
                            if rx1 <= rx0 || ry1 <= ry0 {
                                continue;
                            }
                            for py in ry0..=ry1 {
                                let is_border_y = py == ry0 || py == ry1;
                                for px in rx0..=rx1 {
                                    let is_border = is_border_y || px == rx0 || px == rx1;
                                    let alpha: u32 = if is_border { 190 } else { 96 };
                                    let inv: u32 = 255 - alpha;
                                    let off = ((py as usize) * (tw as usize) + (px as usize)) * 4;
                                    let dst_b = *dib_bits.add(off) as u32;
                                    let dst_g = *dib_bits.add(off + 1) as u32;
                                    let dst_r = *dib_bits.add(off + 2) as u32;
                                    *dib_bits.add(off) =
                                        ((dst_b * inv + (hb as u32) * alpha) / 255) as u8;
                                    *dib_bits.add(off + 1) =
                                        ((dst_g * inv + (hg as u32) * alpha) / 255) as u8;
                                    *dib_bits.add(off + 2) =
                                        ((dst_r * inv + (hr as u32) * alpha) / 255) as u8;
                                }
                            }
                        }
                    }
                }
                hits_drawn += 1;
            }
            find_close(handle);
        }
        text_close(text_page);
    }

    unsafe fn render_pdf_page_hbitmap(
        st: &mut AppState,
        path: &Path,
        page_idx: i32,
        max_w: i32,
        max_h: i32,
        terms: &[String],
    ) -> (HBITMAP, i32) {
        let Ok(meta) = fs::metadata(path) else {
            return (null_mut(), 0);
        };
        if meta.len() > 64 * 1024 * 1024 || !ensure_pdfium_loaded(st) {
            return (null_mut(), 0);
        }
        let Ok(bytes) = fs::read(path) else {
            return (null_mut(), 0);
        };
        let m = st.pdfium_mod;
        let (
            Some(f_load_mem),
            Some(f_close_doc),
            Some(f_page_cnt),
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
            GetProcAddress(m, c"FPDF_GetPageCount".as_ptr().cast()),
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
            return (null_mut(), 0);
        };

        type LoadMemFn = unsafe extern "C" fn(
            *const core::ffi::c_void,
            i32,
            *const i8,
        ) -> *mut core::ffi::c_void;
        type CloseFn = unsafe extern "C" fn(*mut core::ffi::c_void);
        type PageCntFn = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;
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
        let page_cnt_fn: PageCntFn = std::mem::transmute(f_page_cnt);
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
            return (null_mut(), 0);
        }
        let total_pages = page_cnt_fn(doc).max(0);
        if total_pages == 0 {
            close_doc(doc);
            return (null_mut(), 0);
        }
        let clamped_page = page_idx.clamp(0, total_pages - 1);
        let page = load_page(doc, clamped_page);
        if page.is_null() {
            close_doc(doc);
            return (null_mut(), total_pages);
        }
        let pw = page_w_fn(page).max(1.0);
        let ph = page_h_fn(page).max(1.0);
        let mw = max_w.clamp(200, 1200) as f64;
        let mh = max_h.clamp(200, 1200) as f64;
        let scale = (mw / pw).min(mh / ph);
        let tw = ((pw * scale).round() as i32).clamp(48, 1200);
        let th = ((ph * scale).round() as i32).clamp(48, 1200);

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
                    biHeight: -th,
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
                    // Paint translucent color-coded match bounding boxes directly onto rendered page
                    paint_pdf_highlight_boxes(
                        m,
                        page,
                        tw,
                        th,
                        bits as *mut u8,
                        terms,
                        palette(st.dark_mode),
                    );
                    hbm = dib;
                }
            }
            bmp_destroy(bmp);
        }
        close_page(page);
        close_doc(doc);
        (hbm, total_pages)
    }

    unsafe fn clear_thumbnail() {
        STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return;
            };
            if !st.thumb_hbitmap.is_null() {
                SendMessageW(st.hwnd_thumb, STM_SETIMAGE_VAL, IMAGE_BITMAP_VAL, 0);
                DeleteObject(st.thumb_hbitmap as HGDIOBJ);
                st.thumb_hbitmap = null_mut();
            }
            st.thumb_visible = false;
        });
    }

    fn path_visual_kind(raw_path: &str) -> u8 {
        let real = raw_path
            .split_once("!/")
            .map(|(a, _)| a)
            .unwrap_or(raw_path);
        let ext = Path::new(real)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" => 1,
            "pdf" => 2,
            _ => 0,
        }
    }

    unsafe fn render_visual_for_current() {
        let main_hwnd = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            let raw_path = st.current_hit.as_ref()?.path.clone();
            let real = raw_path
                .split_once("!/")
                .map(|(a, _)| a)
                .unwrap_or(&raw_path);
            let p = Path::new(real);
            let kind = path_visual_kind(&raw_path);
            let max_w = (st.rc_preview_area.right - st.rc_preview_area.left - dip(36, st.dpi))
                .clamp(240, 1000);
            let max_h = (st.rc_preview_area.bottom - st.rc_preview_area.top - dip(36, st.dpi))
                .clamp(240, 1000);
            let (new_hbm, page_cnt) = if kind == 1 {
                (load_image_hbitmap(st, p, max_w as u32, max_h as u32), 1)
            } else if kind == 2 {
                let hl_terms = st.highlight_terms.clone();
                render_pdf_page_hbitmap(st, p, st.current_pdf_page, max_w, max_h, &hl_terms)
            } else {
                (null_mut(), 0)
            };
            SendMessageW(
                st.hwnd_thumb,
                STM_SETIMAGE_VAL,
                IMAGE_BITMAP_VAL,
                new_hbm as isize,
            );
            if !st.thumb_hbitmap.is_null() {
                DeleteObject(st.thumb_hbitmap as HGDIOBJ);
            }
            st.thumb_hbitmap = new_hbm;
            st.thumb_visible = !new_hbm.is_null();
            st.current_pdf_page_count = page_cnt;
            if page_cnt > 0 && st.current_pdf_page >= page_cnt {
                st.current_pdf_page = page_cnt - 1;
            }
            Some(st.hwnd_main)
        });
        if let Some(hm) = main_hwnd {
            layout_controls(hm);
            update_action_enabled_states();
        }
    }

    unsafe fn step_pdf_page(delta: i32) {
        let changed = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return false;
            };
            if st.current_pdf_page_count <= 1 {
                return false;
            }
            let next = (st.current_pdf_page + delta).clamp(0, st.current_pdf_page_count - 1);
            if next != st.current_pdf_page {
                st.current_pdf_page = next;
                true
            } else {
                false
            }
        });
        if changed {
            render_visual_for_current();
        }
    }

    // -------------------------------------------------------------------------
    // Search, Preview & Menus
    // -------------------------------------------------------------------------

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
        let handles = STATE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|st| (st.hwnd_search, st.hwnd_main))
        });
        if let Some((hs, hm)) = handles {
            set_window_text(hs, &formatted);
            let u16_len = formatted.encode_utf16().count();
            SendMessageW(hs, EM_SETSEL, u16_len, u16_len as isize);
            ShowWindow(hm, SW_RESTORE);
            SetForegroundWindow(hm);
            SetFocus(hs);
        }
        perform_search();
    }

    unsafe fn save_window_layout(hwnd: HWND) {
        let mut wr: RECT = zeroed();
        if GetWindowRect(hwnd, &mut wr) == 0 {
            return;
        }
        let w = (wr.right - wr.left).clamp(840, 2400);
        let h = (wr.bottom - wr.top).clamp(540, 1600);
        STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                if let Ok(mut g) = st.store.lock() {
                    let _ = g.set_setting("ui.win_w", &w.to_string());
                    let _ = g.set_setting("ui.win_h", &h.to_string());
                    let _ = g.set_setting("ui.splitter_pct", &st.splitter_pct.to_string());
                    let _ = g.set_setting("ui.split_x_pct", &st.split_x_pct.to_string());
                    let _ = g.set_setting(
                        "ui.split_layout",
                        if st.side_by_side { "side" } else { "stack" },
                    );
                }
            }
        });
    }

    unsafe fn show_date_menu(hwnd: HWND) {
        let (en, cur_idx, anchor) = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| (s.lang.is_en(), s.date_idx, s.hwnd_btn_date))
                .unwrap_or((false, 0, null_mut()))
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, label) in date_labels(en).iter().enumerate() {
            let flags = MF_STRING | if i == cur_idx { MF_CHECKED_VAL } else { 0 };
            AppendMenuW(menu, flags, ID_DATE_MENU_BASE + i, to_wide(label).as_ptr());
        }
        track_menu_under(hwnd, anchor, menu);
    }

    unsafe fn show_sort_menu(hwnd: HWND) {
        let (en, cur_idx, anchor) = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| (s.lang.is_en(), s.sort_idx, s.hwnd_btn_sort))
                .unwrap_or((false, 0, null_mut()))
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, label) in sort_labels(en).iter().enumerate() {
            let flags = MF_STRING | if i == cur_idx { MF_CHECKED_VAL } else { 0 };
            AppendMenuW(menu, flags, ID_SORT_MENU_BASE + i, to_wide(label).as_ptr());
        }
        track_menu_under(hwnd, anchor, menu);
    }

    unsafe fn track_menu_under(
        owner: HWND,
        anchor: HWND,
        menu: windows_sys::Win32::UI::WindowsAndMessaging::HMENU,
    ) {
        let mut rc: RECT = zeroed();
        let (px, py) = if !anchor.is_null() && GetWindowRect(anchor, &mut rc) != 0 {
            (rc.left, rc.bottom + 3)
        } else {
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            (pt.x, pt.y)
        };
        SetForegroundWindow(owner);
        TrackPopupMenu(menu, TPM_LEFTALIGN, px, py, 0, owner, null());
        DestroyMenu(menu);
    }

    unsafe fn show_views_menu(hwnd: HWND) {
        let (en, views) = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return (false, Vec::new());
            };
            let list = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.list_saved_views().ok())
                .unwrap_or_default();
            st.saved_views = list.clone();
            (st.lang.is_en(), list)
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_VIEW_ADD,
            to_wide(if en {
                "Save current search view"
            } else {
                "收藏当前搜索条件"
            })
            .as_ptr(),
        );
        if !views.is_empty() {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            for (i, v) in views.iter().take(20).enumerate() {
                let label = if v.ext.is_empty() {
                    v.name.clone()
                } else {
                    format!("{} [{}]", v.name, v.ext)
                };
                AppendMenuW(menu, MF_STRING, ID_VIEW_BASE + i, to_wide(&label).as_ptr());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(
                menu,
                MF_STRING,
                ID_VIEW_DEL_LAST,
                to_wide(if en {
                    "Delete latest saved view"
                } else {
                    "删除最新一条收藏"
                })
                .as_ptr(),
            );
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe fn save_current_view() {
        let msg = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let q = get_window_text(st.hwnd_search).trim().to_string();
            let ext = st.ext_filter.trim().to_string();
            if q.is_empty() && ext.is_empty() {
                return Some(if st.lang.is_en() {
                    "Enter a query before saving a view.".to_string()
                } else {
                    "请先输入搜索词再收藏视图。".to_string()
                });
            }
            let grp = match st.active_tab {
                1 => "docs",
                2 => "text",
                3 => "image",
                4 => "archive",
                _ => "",
            };
            let sort = match st.sort_idx {
                1 => "mtime",
                2 => "size",
                3 => "name",
                _ => "relevance",
            };
            let label = if !q.is_empty() {
                q.chars().take(24).collect::<String>()
            } else {
                format!("ext:{ext}")
            };
            if let Ok(g) = st.store.lock() {
                if g.save_view(&label, &q, grp, &ext, sort, st.opt_name_only, st.opt_regex)
                    .is_ok()
                {
                    return Some(if st.lang.is_en() {
                        format!("Saved view: {label}")
                    } else {
                        format!("已收藏视图：{label}")
                    });
                }
            }
            Some("保存收藏失败".to_string())
        });
        if msg.is_some() {
            set_status_override(msg);
        }
    }

    unsafe fn apply_saved_view(idx: usize) {
        let view_opt = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            Some((
                st.saved_views.get(idx)?.clone(),
                st.lang.is_en(),
                st.hwnd_search,
                st.hwnd_chk_name_only,
                st.hwnd_btn_sort,
                st.hwnd_tabs,
            ))
        });
        let Some((v, en, h_search, h_name, h_sort, tabs)) = view_opt else {
            return;
        };
        set_window_text(h_search, &v.query);
        let grp_idx = match v.ext_group.as_str() {
            "docs" => 1,
            "text" => 2,
            "image" => 3,
            "archive" => 4,
            _ => 0,
        };
        let sort_idx = match v.sort_by.as_str() {
            "mtime" => 1,
            "size" => 2,
            "name" => 3,
            _ => 0,
        };
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.active_tab = grp_idx;
                st.ext_filter = v.ext.clone();
                st.opt_name_only = v.name_only;
                st.opt_regex = v.regex_mode;
                st.sort_idx = sort_idx;
            }
        });
        set_window_text(h_sort, sort_labels(en)[sort_idx]);
        InvalidateRect(h_name, null(), 0);
        InvalidateRect(h_sort, null(), 0);
        for t in tabs {
            InvalidateRect(t, null(), 0);
        }
        perform_search();
    }

    unsafe fn show_issue_files_report() {
        let report = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let items = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.list_issue_files(100).ok())
                .unwrap_or_default();
            let en = st.lang.is_en();
            st.inspector_title = if en {
                "Index Diagnostics".to_string()
            } else {
                "跳过与异常文件诊断".to_string()
            };
            st.inspector_meta = if en {
                format!("{} items", items.len())
            } else {
                format!("共 {} 条", items.len())
            };
            let body = if items.is_empty() {
                if en {
                    "No skipped or failed files. All tracked documents are indexed cleanly."
                        .to_string()
                } else {
                    "当前索引库没有跳过或异常文件，全部已跟踪文档均正常可检索。".to_string()
                }
            } else {
                let mut out = String::new();
                for item in &items {
                    let tag = if item.status == 2 {
                        if en {
                            "Error"
                        } else {
                            "错误"
                        }
                    } else if en {
                        "Skipped"
                    } else {
                        "跳过"
                    };
                    out.push_str(&format!(
                        "[{tag} / {}] {}\r\n  {}\r\n\r\n",
                        item.error_kind, item.path, item.error_msg
                    ));
                }
                out
            };
            Some((
                st.hwnd_preview,
                st.hwnd_main,
                palette(st.dark_mode),
                st.rich_edit_loaded,
                body,
            ))
        });
        if let Some((hp, hm, pal, rich, txt)) = report {
            set_window_text(hp, &txt);
            if rich {
                apply_richedit_reader_style(hp, pal, true);
            }
            InvalidateRect(hm, null(), 0);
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

    fn build_current_filter(st: &AppState) -> SearchFilter {
        let ext_group = match st.active_tab {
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
            match st.date_idx {
                1 => Some((now - 86_400.0).max(0.0)),
                2 => Some((now - 7.0 * 86_400.0).max(0.0)),
                3 => Some((now - 30.0 * 86_400.0).max(0.0)),
                4 => Some((now - 365.0 * 86_400.0).max(0.0)),
                _ => None,
            }
        };
        let ext = if let Some(ref fe) = st.facet_ext {
            Some(fe.clone())
        } else if st.ext_filter.trim().is_empty() {
            None
        } else {
            Some(st.ext_filter.trim().to_string())
        };
        let path_contains = st.facet_dir.clone();
        let sort_by = match st.sort_idx {
            1 => SortOrder::MtimeDesc,
            2 => SortOrder::SizeDesc,
            3 => SortOrder::NameAsc,
            _ => SortOrder::Relevance,
        };
        SearchFilter {
            ext_group,
            ext,
            path_contains,
            min_mtime,
            name_only: st.opt_name_only,
            regex_mode: st.opt_regex,
            semantic_rerank: st.opt_semantic,
            sort_by,
            ..SearchFilter::default()
        }
    }

    fn format_query_telemetry(
        searching: bool,
        total_hits: usize,
        last_ms: f64,
        en: bool,
    ) -> String {
        if searching {
            return if en {
                "Searching...".to_string()
            } else {
                "搜索中...".to_string()
            };
        }
        let time_str = if last_ms >= 1000.0 {
            format!("{:.1} s", last_ms / 1000.0)
        } else if last_ms >= 10.0 {
            format!("{:.0} ms", last_ms)
        } else {
            format!("{:.1} ms", last_ms.max(0.0))
        };
        if en {
            format!("{} hits · {}", format_count(total_hits), time_str)
        } else {
            format!("{} 项 · {}", format_count(total_hits), time_str)
        }
    }

    unsafe fn measure_text_width_px(font: HFONT, text: &str) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let hdc = GetDC(null_mut());
        if hdc.is_null() {
            return (text.chars().count() as i32) * 8;
        }
        let old_f = SelectObject(hdc, font as HGDIOBJ);
        let wide = to_wide(text);
        let mut sz: SIZE = zeroed();
        GetTextExtentPoint32W(hdc, wide.as_ptr(), (wide.len() - 1) as i32, &mut sz);
        SelectObject(hdc, old_f);
        ReleaseDC(null_mut(), hdc);
        sz.cx
    }

    unsafe fn clear_search_results() {
        let info = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            st.search_gen = st.search_gen.wrapping_add(1);
            st.search_gen_atomic.store(st.search_gen, Ordering::SeqCst);
            st.searching = false;
            st.searching_query.clear();
            st.hydrating_gen = 0;
            st.hydrated_ids.clear();
            st.pending_focus_path = None;
            let had_hits = !st.hits.is_empty();
            st.hits.clear();
            st.active_query.clear();
            st.highlight_terms.clear();
            st.active_regex = None;
            st.match_entries.clear();
            st.current_match_idx = 0;
            st.selected_hit_idx = None;
            st.facet_ext = None;
            st.facet_dir = None;
            st.facet_chips.borrow_mut().clear();
            st.hovered_facet_idx = None;
            st.preview_req_id = st.preview_req_id.wrapping_add(1);
            st.hovered_row = -1;
            st.total_hits = 0;
            st.last_query_ms = 0.0;
            Some((st.hwnd_main, st.hwnd_list, had_hits))
        });
        if let Some((hm, hl, had_hits)) = info {
            if !hl.is_null() {
                SendMessageW(hl, LVM_SETITEMCOUNT, 0, 0);
            }
            if had_hits {
                reset_preview_welcome();
            }
            layout_controls(hm);
            InvalidateRect(hm, null(), 0);
        }
    }

    /// Launches a non-blocking background search on a dedicated SQLite WAL reader connection
    /// (Stage A: instant ranked hits with zero heavy snippet extraction on the UI thread).
    unsafe fn perform_search() {
        LOADING_MORE_HITS.store(false, Ordering::SeqCst);
        enum SearchLaunch {
            Clear,
            Run {
                hm: HWND,
                gen: u64,
                query: String,
                filter: Box<SearchFilter>,
                db_path: String,
                pending_slot: Arc<Mutex<Option<SearchPendingPayload>>>,
                store_fallback: Arc<Mutex<Store>>,
            },
        }

        let plan = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            st.status_override = None;
            let q = get_window_text(st.hwnd_search);
            if q.trim().is_empty() {
                return Some(SearchLaunch::Clear);
            }

            let mut filter = build_current_filter(st);
            filter.skip_vector_recall = true;
            filter.skip_heavy_snippets = true;

            st.search_gen = st.search_gen.wrapping_add(1);
            let cur_gen = st.search_gen;
            st.search_gen_atomic.store(cur_gen, Ordering::SeqCst);
            st.searching = true;
            st.searching_query = q.clone();
            st.hydrating_gen = 0;

            Some(SearchLaunch::Run {
                hm: st.hwnd_main,
                gen: cur_gen,
                query: q,
                filter: Box::new(filter),
                db_path: st.db_path_str.clone(),
                pending_slot: Arc::clone(&st.search_pending),
                store_fallback: Arc::clone(&st.store),
            })
        });

        let Some(plan) = plan else {
            return;
        };

        match plan {
            SearchLaunch::Clear => {
                clear_search_results();
            }
            SearchLaunch::Run {
                hm,
                gen,
                query,
                filter: filter_box,
                db_path,
                pending_slot,
                store_fallback,
            } => {
                let filter = *filter_box;
                // Immediately show "Searching..." indicator in search capsule & center area
                layout_controls(hm);
                InvalidateRect(hm, null(), 0);

                let hm_raw = hm as usize;
                let worker = worker_exe_for_gui();
                thread::spawn(move || {
                    let t0 = Instant::now();
                    let mut should_async_vec = false;

                    let outcome = if !db_path.is_empty() && db_path != ":memory:" {
                        match Store::open(&db_path) {
                            Ok(mut reader) => {
                                if let Some(w) = worker {
                                    reader.set_worker_exe(w);
                                }
                                let r = reader.search_filtered(
                                    &query,
                                    PAGE_SIZE.min(MAX_GUI_HITS),
                                    0,
                                    &filter,
                                );
                                if r.is_ok() {
                                    if matches!(filter.sort_by, SortOrder::Relevance)
                                        && !filter.name_only
                                        && !filter.regex_mode
                                        && reader.semantic_config().is_some()
                                        && reader
                                            .vector_stats(None)
                                            .map(|(v, _)| v > 0)
                                            .unwrap_or(false)
                                    {
                                        should_async_vec = true;
                                    }
                                    let _ = reader.record_query_history(&query);
                                }
                                r.map_err(|e| e.to_string())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    } else {
                        store_fallback
                            .lock()
                            .map_err(|_| "store mutex poisoned".to_string())
                            .and_then(|mut g| {
                                let r = g.search_filtered(
                                    &query,
                                    PAGE_SIZE.min(MAX_GUI_HITS),
                                    0,
                                    &filter,
                                );
                                if r.is_ok() {
                                    let _ = g.record_query_history(&query);
                                }
                                r.map_err(|e| e.to_string())
                            })
                    };

                    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                    if let Ok(mut slot) = pending_slot.lock() {
                        *slot = Some(SearchPendingPayload {
                            gen,
                            query,
                            filter,
                            elapsed_ms,
                            should_async_vec,
                            result: outcome,
                        });
                    }
                    PostMessageW(hm_raw as HWND, WM_SEARCH_READY, 0, 0);
                });
            }
        }
    }

    /// Applies Stage-A instant search results on the UI thread and kicks off Stage-B
    /// viewport-first concurrent snippet hydration.
    unsafe fn handle_search_ready() {
        let applied = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            let payload = st.search_pending.lock().ok().and_then(|mut g| g.take())?;
            if payload.gen != st.search_gen {
                return None;
            }
            st.searching = false;
            st.searching_query.clear();
            st.last_query_ms = payload.elapsed_ms;
            st.active_query = payload.query.clone();
            st.active_filter = payload.filter.clone();

            if payload.filter.regex_mode {
                st.active_regex = Some(payload.query.trim().to_string());
                st.highlight_terms.clear();
            } else {
                let mods = extract_inline_modifiers(&payload.query);
                st.active_regex = mods.regex_pattern;
                st.highlight_terms = compile_query(&mods.residual_query)
                    .map(|c| c.highlight_terms)
                    .unwrap_or_default();
            }

            let prev_empty = st.hits.is_empty();
            match payload.result {
                Ok(sr) => {
                    st.total_hits = sr.total;
                    st.hits = sr.hits;
                    st.hovered_row = -1;
                    st.selected_hit_idx = None;
                    let chips = crate::facets::compute_facet_chips(
                        &st.hits,
                        st.facet_ext.as_deref(),
                        st.facet_dir.as_deref(),
                        st.lang.is_en(),
                    );
                    *st.facet_chips.borrow_mut() = chips;
                    st.hovered_facet_idx = None;
                    let cnt = st.hits.len();
                    let now_empty = cnt == 0;

                    let focus_idx = st
                        .pending_focus_path
                        .take()
                        .and_then(|fp| st.hits.iter().position(|h| h.path == fp))
                        .unwrap_or(0);

                    // Prepare Stage-B viewport-first snippet hydration targets
                    st.hydrated_ids.clear();
                    let hydrate_targets: Vec<(i64, String, u64)> = if !payload.filter.name_only {
                        let mut targets = Vec::new();
                        for h in st.hits.iter().take(64) {
                            if h.snippet.is_empty() && st.hydrated_ids.insert(h.id) {
                                targets.push((h.id, h.path.clone(), h.mtime.to_bits()));
                            }
                        }
                        targets
                    } else {
                        Vec::new()
                    };
                    if !hydrate_targets.is_empty() {
                        st.hydrating_gen = payload.gen;
                    } else {
                        st.hydrating_gen = 0;
                    }

                    // Optional async local vector recall
                    if payload.should_async_vec {
                        let bg_q = payload.query.clone();
                        let bg_hits = st.hits.clone();
                        let bg_filter = payload.filter.clone();
                        let bg_slot = Arc::clone(&st.semantic_pending);
                        let hm_raw = st.hwnd_main as usize;
                        let db_path = st.db_path_str.clone();
                        let worker = worker_exe_for_gui();
                        let cur_gen = payload.gen;
                        thread::spawn(move || {
                            if let Ok(mut bg_store) = Store::open(&db_path) {
                                if let Some(w) = worker {
                                    bg_store.set_worker_exe(w);
                                }
                                if let Ok(Some((fused, added))) = bg_store
                                    .fuse_with_persistent_vectors(
                                        &bg_q,
                                        bg_hits,
                                        PAGE_SIZE.min(MAX_GUI_HITS),
                                        &bg_filter,
                                    )
                                {
                                    if let Ok(mut slot) = bg_slot.lock() {
                                        *slot = Some((cur_gen, fused, added));
                                    }
                                    PostMessageW(hm_raw as HWND, WM_SEMANTIC_READY, 0, 0);
                                }
                            }
                        });
                    }

                    Some((
                        st.hwnd_main,
                        st.hwnd_list,
                        cnt,
                        focus_idx,
                        None::<(HWND, String)>,
                        prev_empty != now_empty,
                        !now_empty,
                        payload.gen,
                        hydrate_targets,
                        st.highlight_terms.clone(),
                        st.active_regex.clone(),
                        Arc::clone(&st.search_gen_atomic),
                        Arc::clone(&st.snippet_updates),
                        Arc::clone(&st.snippet_text_cache),
                    ))
                }
                Err(err) => {
                    st.hits.clear();
                    st.total_hits = 0;
                    st.selected_hit_idx = None;
                    st.hydrating_gen = 0;
                    Some((
                        st.hwnd_main,
                        st.hwnd_list,
                        0,
                        0,
                        Some((st.hwnd_preview, format!("查询语法提示：{err}"))),
                        !prev_empty,
                        false,
                        payload.gen,
                        Vec::new(),
                        Vec::new(),
                        None,
                        Arc::clone(&st.search_gen_atomic),
                        Arc::clone(&st.snippet_updates),
                        Arc::clone(&st.snippet_text_cache),
                    ))
                }
            }
        });

        let Some((
            hm,
            hwnd_list,
            hit_count,
            focus_idx,
            err_preview,
            was_empty_change,
            auto_preview,
            gen,
            hydrate_targets,
            terms,
            active_regex,
            gen_atomic,
            updates_slot,
            text_cache,
        )) = applied
        else {
            return;
        };

        if !hwnd_list.is_null() {
            SendMessageW(hwnd_list, LVM_SETITEMCOUNT, hit_count, 0);
        }
        if let Some((hp, msg)) = err_preview {
            set_window_text(hp, &msg);
        }
        if !hm.is_null() {
            layout_controls(hm);
            if auto_preview && focus_idx < hit_count {
                if !hwnd_list.is_null() {
                    let mut lv: LVITEMW = zeroed();
                    lv.stateMask = LVIS_SELECTED;
                    lv.state = LVIS_SELECTED;
                    SendMessageW(hwnd_list, 0x102B, focus_idx, &lv as *const _ as isize);
                    SendMessageW(hwnd_list, LVM_ENSUREVISIBLE_MSG, focus_idx, 0);
                }
                show_preview_for_index(focus_idx);
            } else if was_empty_change {
                reset_preview_welcome();
            }
            if !hwnd_list.is_null() {
                InvalidateRect(hwnd_list, null(), 1);
            }
            InvalidateRect(hm, null(), 0);
        }

        if !hydrate_targets.is_empty() {
            spawn_snippet_hydrator(
                hm,
                gen,
                hydrate_targets,
                terms,
                active_regex,
                gen_atomic,
                updates_slot,
                text_cache,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn spawn_snippet_hydrator(
        hm: HWND,
        gen: u64,
        targets: Vec<(i64, String, u64)>,
        terms: Vec<String>,
        active_regex: Option<String>,
        gen_atomic: Arc<AtomicU64>,
        updates_slot: Arc<Mutex<Vec<SnippetUpdate>>>,
        text_cache: SnippetTextCache,
    ) {
        let hm_raw = hm as usize;
        let worker_exe = worker_exe_for_gui();
        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(targets)));
        let worker_count = 3usize;

        for _ in 0..worker_count {
            let q = Arc::clone(&queue);
            let terms_c = terms.clone();
            let regex_c = active_regex.clone();
            let gen_c = Arc::clone(&gen_atomic);
            let upd_c = Arc::clone(&updates_slot);
            let cache_c = Arc::clone(&text_cache);
            let exe_c = worker_exe.clone();

            thread::spawn(move || {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                loop {
                    if gen_c.load(Ordering::SeqCst) != gen {
                        break;
                    }
                    let next = q.lock().ok().and_then(|mut dq| dq.pop_front());
                    let Some((file_id, path, mtime_bits)) = next else {
                        break;
                    };

                    // 1. Check bounded 64-entry / 4MB snippet text cache first (0ms hit!)
                    let cached = cache_c.lock().ok().and_then(|c| {
                        c.iter()
                            .find(|(p, mt, _, _)| p == &path && *mt == mtime_bits)
                            .map(|(_, _, txt, trunc)| (txt.clone(), *trunc))
                    });

                    let extracted = if let Some(pair) = cached {
                        Some(pair)
                    } else {
                        let res = extract_snippet_source_text(
                            Path::new(&path),
                            exe_c.as_deref(),
                            std::time::Duration::from_secs(6),
                        );
                        if let Some((ref txt, trunc)) = res {
                            if let Ok(mut c) = cache_c.lock() {
                                c.retain(|(p, _, _, _)| p != &path);
                                c.push((path.clone(), mtime_bits, txt.clone(), trunc));
                                // Bound to 64 entries / ~4 MiB total
                                while c.len() > 64
                                    || c.iter().map(|e| e.2.len()).sum::<usize>() > 4 * 1024 * 1024
                                {
                                    if c.len() <= 1 {
                                        break;
                                    }
                                    c.remove(0);
                                }
                            }
                        }
                        res
                    };

                    if gen_c.load(Ordering::SeqCst) != gen {
                        break;
                    }

                    let outcome = match extracted {
                        Some((txt, trunc)) => hydrate_snippet_from_text(
                            Path::new(&path),
                            &txt,
                            trunc,
                            &terms_c,
                            regex_c.as_deref(),
                        ),
                        None => {
                            let fname = Path::new(&path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&path);
                            if !terms_c.is_empty()
                                && (wispseek::tokenizer::contains_any_whole_term(fname, &terms_c)
                                    || wispseek::tokenizer::contains_any_whole_term(
                                        &path, &terms_c,
                                    ))
                            {
                                SnippetHydration::FilenameOnly(format!("[文件名匹配] {fname}"))
                            } else {
                                SnippetHydration::Empty
                            }
                        }
                    };

                    if let Ok(mut u) = upd_c.lock() {
                        u.push(SnippetUpdate {
                            gen,
                            file_id,
                            path,
                            outcome,
                        });
                    }
                    PostMessageW(hm_raw as HWND, WM_SNIPPET_READY, 0, 0);
                }
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
            });
        }
    }

    unsafe fn handle_snippet_ready() {
        let work = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let batch: Vec<SnippetUpdate> = st
                .snippet_updates
                .lock()
                .ok()
                .map(|mut u| std::mem::take(&mut *u))
                .unwrap_or_default();
            if batch.is_empty() {
                return None;
            }
            let cur_gen = st.search_gen;
            let mut redraw_rows: Vec<usize> = Vec::new();
            let mut removed_any = false;
            let mut sel_invalidated = false;

            for upd in batch {
                if upd.gen != cur_gen {
                    continue;
                }
                let Some(pos) = st
                    .hits
                    .iter()
                    .position(|h| h.id == upd.file_id && h.path == upd.path)
                else {
                    continue;
                };
                match upd.outcome {
                    SnippetHydration::Matched(s) | SnippetHydration::FilenameOnly(s) => {
                        st.hits[pos].snippet = s;
                        redraw_rows.push(pos);
                    }
                    SnippetHydration::FalsePositive => {
                        // Filter out legacy-index cross-punctuation false positive cleanly.
                        st.hits.remove(pos);
                        st.total_hits = st.total_hits.saturating_sub(1);
                        removed_any = true;
                        if let Some(sel) = st.selected_hit_idx {
                            if sel == pos {
                                st.selected_hit_idx = if st.hits.is_empty() {
                                    None
                                } else {
                                    Some(pos.min(st.hits.len() - 1))
                                };
                                sel_invalidated = true;
                            } else if sel > pos {
                                st.selected_hit_idx = Some(sel - 1);
                            }
                        }
                    }
                    SnippetHydration::Empty => {
                        redraw_rows.push(pos);
                    }
                }
            }

            if !st.hits.iter().take(64).any(|h| h.snippet.is_empty()) {
                st.hydrating_gen = 0;
            }

            Some((
                st.hwnd_main,
                st.hwnd_list,
                st.hits.len(),
                st.selected_hit_idx,
                redraw_rows,
                removed_any,
                sel_invalidated,
            ))
        });

        let Some((hm, hl, new_len, new_sel, redraw_rows, removed_any, sel_invalidated)) = work
        else {
            return;
        };

        if removed_any {
            if !hl.is_null() {
                SendMessageW(
                    hl,
                    LVM_SETITEMCOUNT,
                    new_len,
                    LVSICF_NOINVALIDATEALL_NOSCROLL,
                );
                InvalidateRect(hl, null(), 0);
            }
            if new_len == 0 {
                layout_controls(hm);
                reset_preview_welcome();
            } else if sel_invalidated {
                if let Some(s) = new_sel {
                    show_preview_for_index(s);
                }
            }
            InvalidateRect(hm, null(), 0);
        } else if !hl.is_null() {
            for r in redraw_rows {
                SendMessageW(hl, LVM_REDRAWITEMS_MSG, r, r as isize);
            }
        }
    }

    /// Loads the next 200 virtual rows asynchronously on a background WAL reader thread.
    unsafe fn load_more_hits() {
        let job = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let offset = st.hits.len();
            if st.active_query.trim().is_empty() || offset >= st.total_hits.min(MAX_GUI_HITS) {
                return None;
            }
            let remaining = MAX_GUI_HITS.saturating_sub(offset).min(PAGE_SIZE);
            if remaining == 0 {
                return None;
            }
            let mut filter = st.active_filter.clone();
            filter.skip_vector_recall = true;
            filter.skip_heavy_snippets = true;
            Some((
                st.hwnd_main,
                st.search_gen,
                offset,
                remaining,
                st.active_query.clone(),
                filter,
                st.db_path_str.clone(),
                Arc::clone(&st.load_more_pending),
                Arc::clone(&st.store),
            ))
        });

        let Some((hm, gen, offset, remaining, query, filter, db_path, slot, store_fallback)) = job
        else {
            LOADING_MORE_HITS.store(false, Ordering::SeqCst);
            return;
        };

        let hm_raw = hm as usize;
        let worker = worker_exe_for_gui();
        thread::spawn(move || {
            let hits = if !db_path.is_empty() && db_path != ":memory:" {
                Store::open(&db_path)
                    .ok()
                    .and_then(|mut r| {
                        if let Some(w) = worker {
                            r.set_worker_exe(w);
                        }
                        r.search_filtered(&query, remaining, offset, &filter).ok()
                    })
                    .map(|sr| sr.hits)
                    .unwrap_or_default()
            } else {
                store_fallback
                    .lock()
                    .ok()
                    .and_then(|g| g.search_filtered(&query, remaining, offset, &filter).ok())
                    .map(|sr| sr.hits)
                    .unwrap_or_default()
            };
            if let Ok(mut g) = slot.lock() {
                *g = Some(LoadMorePayload { gen, offset, hits });
            }
            PostMessageW(hm_raw as HWND, WM_LOAD_MORE_READY, 0, 0);
        });
    }

    unsafe fn handle_load_more_ready() {
        LOADING_MORE_HITS.store(false, Ordering::SeqCst);
        let applied = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let payload = st
                .load_more_pending
                .lock()
                .ok()
                .and_then(|mut g| g.take())?;
            if payload.gen != st.search_gen || payload.offset != st.hits.len() {
                return None;
            }
            if payload.hits.is_empty() {
                st.total_hits = st.hits.len();
                return None;
            }
            let hydrate_targets: Vec<(i64, String, u64)> = if !st.active_filter.name_only {
                let mut targets = Vec::new();
                for h in payload.hits.iter().take(32) {
                    if h.snippet.is_empty() && st.hydrated_ids.insert(h.id) {
                        targets.push((h.id, h.path.clone(), h.mtime.to_bits()));
                    }
                }
                targets
            } else {
                Vec::new()
            };
            st.hits.extend(payload.hits);
            Some((
                st.hwnd_main,
                st.hwnd_list,
                st.hits.len(),
                payload.gen,
                hydrate_targets,
                st.highlight_terms.clone(),
                st.active_regex.clone(),
                Arc::clone(&st.search_gen_atomic),
                Arc::clone(&st.snippet_updates),
                Arc::clone(&st.snippet_text_cache),
            ))
        });

        if let Some((
            hm,
            hl,
            new_len,
            gen,
            hydrate_targets,
            terms,
            active_regex,
            gen_atomic,
            updates_slot,
            text_cache,
        )) = applied
        {
            if !hl.is_null() {
                SendMessageW(
                    hl,
                    LVM_SETITEMCOUNT,
                    new_len,
                    LVSICF_NOINVALIDATEALL_NOSCROLL,
                );
            }
            if !hydrate_targets.is_empty() {
                spawn_snippet_hydrator(
                    hm,
                    gen,
                    hydrate_targets,
                    terms,
                    active_regex,
                    gen_atomic,
                    updates_slot,
                    text_cache,
                );
            }
        }
    }

    /// Hydrates a window of unhydrated document rows around the user's current scroll viewport
    /// so jumping straight to rows 65..200+ seamlessly fills matched snippets on demand.
    unsafe fn handle_hydrate_visible() {
        HYDRATE_VISIBLE_POSTED.store(false, Ordering::SeqCst);
        let plan = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            if st.active_filter.name_only || st.hits.is_empty() {
                return None;
            }
            let anchor = st.hydrate_anchor_row.min(st.hits.len().saturating_sub(1));
            let lo = anchor.saturating_sub(4);
            let hi = (anchor + 16).min(st.hits.len());
            let mut targets = Vec::new();
            for h in &st.hits[lo..hi] {
                if h.snippet.is_empty()
                    && matches!(
                        route_extractor(Path::new(&h.path)),
                        Some(
                            ExtractorKind::Text
                                | ExtractorKind::Office
                                | ExtractorKind::Pdf
                                | ExtractorKind::Archive
                        )
                    )
                    && st.hydrated_ids.insert(h.id)
                {
                    targets.push((h.id, h.path.clone(), h.mtime.to_bits()));
                }
            }
            if targets.is_empty() {
                return None;
            }
            st.hydrating_gen = st.search_gen;
            Some((
                st.hwnd_main,
                st.search_gen,
                targets,
                st.highlight_terms.clone(),
                st.active_regex.clone(),
                Arc::clone(&st.search_gen_atomic),
                Arc::clone(&st.snippet_updates),
                Arc::clone(&st.snippet_text_cache),
            ))
        });

        if let Some((hm, gen, targets, terms, active_regex, gen_atomic, updates_slot, text_cache)) =
            plan
        {
            spawn_snippet_hydrator(
                hm,
                gen,
                targets,
                terms,
                active_regex,
                gen_atomic,
                updates_slot,
                text_cache,
            );
        }
    }

    /// Initiates an instant cached or non-blocking background document preview for result `idx`.
    unsafe fn show_preview_for_index(idx: usize) {
        enum PreviewPlan {
            Cached {
                hit: SearchHit,
                text: String,
                is_code_like: bool,
                terms: Vec<String>,
                active_regex: Option<String>,
            },
            Spawn {
                req_id: u64,
                hit: SearchHit,
                terms: Vec<String>,
                active_regex: Option<String>,
                hwnd_main: HWND,
                hwnd_preview: HWND,
                rich_edit_loaded: bool,
                pal: &'static Palette,
                en: bool,
                pending_slot: Arc<Mutex<Option<PreviewPayload>>>,
            },
        }

        let plan = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let hit = st.hits.get(idx)?.clone();
            st.selected_hit_idx = Some(idx);
            st.preview_req_id = st.preview_req_id.wrapping_add(1);
            let req_id = st.preview_req_id;
            let mtime_bits = hit.mtime.to_bits();

            if let Some(pos) = st
                .preview_cache
                .iter()
                .position(|e| e.path == hit.path && e.mtime_bits == mtime_bits)
            {
                let entry = st.preview_cache.remove(pos);
                let text = entry.text.clone();
                let is_code_like = entry.is_code_like;
                st.preview_cache.push(entry);
                return Some(PreviewPlan::Cached {
                    hit,
                    text,
                    is_code_like,
                    terms: st.highlight_terms.clone(),
                    active_regex: st.active_regex.clone(),
                });
            }

            Some(PreviewPlan::Spawn {
                req_id,
                hit,
                terms: st.highlight_terms.clone(),
                active_regex: st.active_regex.clone(),
                hwnd_main: st.hwnd_main,
                hwnd_preview: st.hwnd_preview,
                rich_edit_loaded: st.rich_edit_loaded,
                pal: palette(st.dark_mode),
                en: st.lang.is_en(),
                pending_slot: Arc::clone(&st.preview_pending),
            })
        });

        let Some(plan) = plan else {
            return;
        };

        match plan {
            PreviewPlan::Cached {
                hit,
                text,
                is_code_like,
                terms,
                active_regex,
            } => {
                apply_loaded_preview(&hit, &text, is_code_like, &terms, active_regex.as_deref());
            }
            PreviewPlan::Spawn {
                req_id,
                hit,
                terms,
                active_regex,
                hwnd_main,
                hwnd_preview,
                rich_edit_loaded,
                pal,
                en,
                pending_slot,
            } => {
                // Show snippet immediately (0 ms UI latency) while extracting full text off-thread
                let fname = Path::new(&hit.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&hit.path)
                    .to_string();
                let loading_meta = if en {
                    format!(
                        "{}   {}   Loading full preview...",
                        format_size(hit.size),
                        format_unix_mtime(hit.mtime)
                    )
                } else {
                    format!(
                        "{}   {}   正在加载全文...",
                        format_size(hit.size),
                        format_unix_mtime(hit.mtime)
                    )
                };
                let quick_snip = hit.snippet.replace("\r\n", "\n").replace('\n', "\r\n");
                set_window_text(hwnd_preview, &quick_snip);
                if rich_edit_loaded {
                    apply_richedit_reader_style(hwnd_preview, pal, false);
                    if !terms.is_empty() || active_regex.is_some() {
                        let _ = highlight_terms_in_richedit(
                            hwnd_preview,
                            &quick_snip,
                            &terms,
                            active_regex.as_deref(),
                            false,
                            en,
                        );
                    }
                }
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.inspector_title = fname;
                        st.inspector_path = hit.path.clone();
                        st.inspector_badge_path = hit.path.clone();
                        st.inspector_meta = loading_meta;
                        st.match_entries.clear();
                        st.current_match_idx = 0;
                    }
                });
                update_action_enabled_states();
                InvalidateRect(hwnd_main, null(), 0);

                let hwnd_raw = hwnd_main as usize;
                thread::spawn(move || {
                    let is_code_like = matches!(
                        route_extractor(Path::new(&hit.path)),
                        Some(ExtractorKind::Text)
                    );
                    let text = load_preview_text(&hit, en);
                    if let Ok(mut slot) = pending_slot.lock() {
                        *slot = Some(PreviewPayload {
                            req_id,
                            hit,
                            text,
                            is_code_like,
                            terms,
                            active_regex,
                        });
                    }
                    unsafe {
                        PostMessageW(hwnd_raw as HWND, WM_PREVIEW_READY, 0, 0);
                    }
                });
            }
        }
    }

    unsafe fn handle_preview_ready() {
        let payload = STATE.with(|cell| {
            let mut b = cell.borrow_mut();
            let st = b.as_mut()?;
            let item = st.preview_pending.lock().ok()?.take()?;
            if item.req_id != st.preview_req_id {
                return None;
            }
            // Insert into bounded LRU preview cache
            let mtime_bits = item.hit.mtime.to_bits();
            st.preview_cache
                .retain(|e| !(e.path == item.hit.path && e.mtime_bits == mtime_bits));
            st.preview_cache.push(PreviewCacheEntry {
                path: item.hit.path.clone(),
                mtime_bits,
                text: item.text.clone(),
                is_code_like: item.is_code_like,
            });
            while st.preview_cache.len() > PREVIEW_CACHE_MAX_ITEMS
                || st.preview_cache.iter().map(|e| e.text.len()).sum::<usize>()
                    > PREVIEW_CACHE_MAX_BYTES
            {
                if st.preview_cache.len() <= 1 {
                    break;
                }
                st.preview_cache.remove(0);
            }
            Some(item)
        });

        if let Some(p) = payload {
            apply_loaded_preview(
                &p.hit,
                &p.text,
                p.is_code_like,
                &p.terms,
                p.active_regex.as_deref(),
            );
        }
    }

    unsafe fn apply_loaded_preview(
        hit: &SearchHit,
        preview_text: &str,
        is_code_like: bool,
        terms: &[String],
        active_regex: Option<&str>,
    ) {
        let normalized = preview_text.replace("\r\n", "\n").replace('\n', "\r\n");
        let fname = Path::new(&hit.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&hit.path)
            .to_string();
        let vis_kind = path_visual_kind(&hit.path);
        let has_visual = vis_kind != 0;
        let prefer_visual = vis_kind == 1 && preview_text.trim().is_empty();

        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.current_hit = Some(hit.clone());
                st.current_full_text = normalized;
                st.current_is_code = is_code_like;
                st.current_is_table = is_tabular_path(&hit.path);
                st.current_has_visual = has_visual;
                st.current_pdf_page = 0;
                st.current_pdf_page_count = 0;
                st.inspector_title = fname;
                st.inspector_path = hit.path.clone();
                st.inspector_badge_path = hit.path.clone();
                st.highlight_terms = terms.to_vec();
                st.active_regex = active_regex.map(|s| s.to_string());
                if prefer_visual {
                    st.preview_mode = PreviewMode::VisualPage;
                } else if !has_visual && st.preview_mode == PreviewMode::VisualPage {
                    st.preview_mode = PreviewMode::FullText;
                }
            }
        });

        render_current_preview_mode();
    }

    unsafe fn switch_preview_mode(mode: PreviewMode) {
        let changed = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return false;
            };
            if mode == PreviewMode::VisualPage && !st.current_has_visual {
                return false;
            }
            if st.preview_mode == mode {
                return false;
            }
            st.preview_mode = mode;
            true
        });
        if changed {
            render_current_preview_mode();
        }
    }

    unsafe fn render_current_preview_mode() {
        let snap = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let hit = st.current_hit.clone()?;
            let (eff_terms, eff_regex) =
                if st.preview_find_open && !st.preview_find_query.trim().is_empty() {
                    (vec![st.preview_find_query.trim().to_string()], None)
                } else {
                    (st.highlight_terms.clone(), st.active_regex.clone())
                };
            Some((
                hit,
                st.current_full_text.clone(),
                st.current_is_code,
                st.current_is_table,
                st.preview_font_pt,
                st.current_has_visual,
                st.preview_mode,
                eff_terms,
                eff_regex,
                st.hwnd_preview,
                st.hwnd_main,
                st.rich_edit_loaded,
                palette(st.dark_mode),
                st.lang.is_en(),
            ))
        });
        let Some((
            hit,
            full_text,
            is_code_like,
            is_table,
            font_pt,
            has_visual,
            mode,
            terms,
            active_regex,
            hwnd_preview,
            hwnd_main,
            rich_edit_loaded,
            pal,
            en,
        )) = snap
        else {
            return;
        };

        // Finalize preview pane geometry BEFORE populating & scrolling so wrapped line metrics are exact
        if !(mode == PreviewMode::VisualPage && has_visual) {
            clear_thumbnail();
            layout_controls(hwnd_main);
        }

        let char_cnt = full_text.chars().count();
        let display_text = match mode {
            PreviewMode::MatchesSummary => build_matches_summary_text(
                &full_text,
                &terms,
                active_regex.as_deref(),
                is_code_like,
                en,
            ),
            PreviewMode::FullText | PreviewMode::VisualPage => full_text.clone(),
        };

        SendMessageW(hwnd_preview, WM_SETREDRAW_MSG, 0, 0);
        set_window_text(hwnd_preview, &display_text);
        if rich_edit_loaded {
            let use_table_grid = is_table && mode == PreviewMode::FullText;
            apply_richedit_reader_style_ex(
                hwnd_preview,
                pal,
                is_code_like,
                use_table_grid,
                font_pt,
            );
        }

        let entries = if rich_edit_loaded {
            highlight_terms_in_richedit(
                hwnd_preview,
                &display_text,
                &terms,
                active_regex.as_deref(),
                is_code_like,
                en,
            )
        } else {
            Vec::new()
        };
        SendMessageW(hwnd_preview, WM_SETREDRAW_MSG, 1, 0);
        if let Some(first) = entries.first() {
            scroll_match_into_view(hwnd_preview, first.start, first.end);
        } else {
            SendMessageW(hwnd_preview, EM_SETSEL, 0, 0);
            SendMessageW(hwnd_preview, EM_SCROLLCARET, 0, 0);
        }
        InvalidateRect(hwnd_preview, null(), 1);

        let first_pg = entries
            .first()
            .and_then(|e| e.page_num)
            .map(|p| (p - 1).max(0));
        let meta = format_inspector_meta(&hit, &entries, 0, char_cnt, en);

        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.match_entries = entries;
                st.current_match_idx = 0;
                st.inspector_meta = meta;
                if let Some(pg0) = first_pg {
                    if st.current_pdf_page_count == 0 {
                        st.current_pdf_page = pg0;
                    }
                }
            }
        });

        if mode == PreviewMode::VisualPage && has_visual {
            render_visual_for_current();
        } else {
            update_action_enabled_states();
            InvalidateRect(hwnd_main, null(), 0);
        }
    }

    fn build_matches_summary_text(
        full_text: &str,
        terms: &[String],
        regex_pattern: Option<&str>,
        is_code_like: bool,
        en: bool,
    ) -> String {
        let clean = full_text.replace("\r\n", "\n");
        let lines: Vec<(usize, &str)> = {
            let mut v = Vec::new();
            let mut offset = 0usize;
            for line in clean.split('\n') {
                v.push((offset, line));
                offset += line.len() + 1;
            }
            v
        };
        if lines.is_empty() {
            return String::new();
        }

        // Collect all match byte positions
        let low_clean = clean.to_lowercase();
        let mut match_offsets: Vec<usize> = Vec::new();
        if let Some(pat) = regex_pattern {
            if let Ok(re) = RegexBuilder::new(pat)
                .case_insensitive(true)
                .size_limit(4 * 1024 * 1024)
                .build()
            {
                for m in re.find_iter(&clean).take(240) {
                    if m.start() < m.end() {
                        match_offsets.push(m.start());
                    }
                }
            }
        }
        for term in terms {
            let needle = term.trim_end_matches('*').to_lowercase();
            if needle.is_empty() {
                continue;
            }
            let mut from = 0usize;
            while let Some(rel) = low_clean[from..].find(&needle) {
                let bs = from + rel;
                let be = bs + needle.len();
                if be <= clean.len() && clean.is_char_boundary(bs) {
                    match_offsets.push(bs);
                }
                if match_offsets.len() >= 240 {
                    break;
                }
                from = be;
            }
            if match_offsets.len() >= 240 {
                break;
            }
        }
        match_offsets.sort_unstable();
        match_offsets.dedup();

        if match_offsets.is_empty() {
            return if en {
                "No in-body keyword matches (matched by filename or path). Switch to Full text to inspect the entire document."
                    .to_string()
            } else {
                "正文中未找到直接匹配的关键词（可能为文件名或路径命中）。可点击上方「全文预览」查看完整内容。"
                    .to_string()
            };
        }

        // Map match byte offsets to line windows (+/- 2 context lines) and coalesce overlapping windows
        let mut windows: Vec<(usize, usize, usize)> = Vec::new(); // (start_line, end_line, first_match_byte)
        for bs in match_offsets {
            let line_idx = match lines.binary_search_by_key(&bs, |(off, _)| *off) {
                Ok(i) => i,
                Err(i) => i.saturating_sub(1),
            };
            let ws = line_idx.saturating_sub(2);
            let we = (line_idx + 2).min(lines.len().saturating_sub(1));
            if let Some(last) = windows.last_mut() {
                if ws <= last.1 + 1 {
                    last.1 = last.1.max(we);
                    continue;
                }
            }
            windows.push((ws, we, bs));
            if windows.len() >= 60 {
                break;
            }
        }

        let mut out = String::new();
        for (idx, (ws, we, first_bs)) in windows.iter().enumerate() {
            let (_, loc, _) = describe_match_location(&clean, *first_bs, is_code_like, en);
            if idx > 0 {
                out.push_str("\r\n\r\n");
            }
            let is_line_only =
                loc.starts_with("Line ") || (loc.starts_with("第 ") && loc.ends_with(" 行"));
            if en {
                if is_line_only {
                    out.push_str(&format!(
                        "--- [Match #{} · Lines {}–{}] ---\r\n",
                        idx + 1,
                        ws + 1,
                        we + 1
                    ));
                } else {
                    out.push_str(&format!(
                        "--- [Match #{} · {} · Lines {}–{}] ---\r\n",
                        idx + 1,
                        loc,
                        ws + 1,
                        we + 1
                    ));
                }
            } else if is_line_only {
                out.push_str(&format!(
                    "--- [命中 #{} · 第 {}–{} 行] ---\r\n",
                    idx + 1,
                    ws + 1,
                    we + 1
                ));
            } else {
                out.push_str(&format!(
                    "--- [命中 #{} · {} · 第 {}–{} 行] ---\r\n",
                    idx + 1,
                    loc,
                    ws + 1,
                    we + 1
                ));
            }
            for (li, &(_, text)) in lines.iter().enumerate().take(*we + 1).skip(*ws) {
                if text.trim().starts_with("--- [") && text.trim().ends_with("] ---") {
                    continue;
                }
                out.push_str(text);
                if li < *we {
                    out.push_str("\r\n");
                }
            }
        }
        out
    }

    unsafe fn scroll_match_into_view(hwnd_preview: HWND, start: isize, _end: isize) {
        // Place caret at match start (leaves our warm yellow highlight unobstructed by OS selection)
        SendMessageW(hwnd_preview, EM_SETSEL, start as usize, start);
        SendMessageW(hwnd_preview, EM_SCROLLCARET, 0, 0);
        // Use 32-bit EM_EXLINEFROMCHAR to compute exact wrapped visual line index,
        // and position the match ~3 visual lines below the top edge for immediate visibility.
        let match_line = SendMessageW(hwnd_preview, EM_EXLINEFROMCHAR_MSG, 0, start) as i32;
        let first_vis = SendMessageW(hwnd_preview, EM_GETFIRSTVISIBLELINE_MSG, 0, 0) as i32;
        let desired_first = (match_line - 3).max(0);
        let delta = desired_first - first_vis;
        if delta != 0 {
            SendMessageW(hwnd_preview, EM_LINESCROLL_MSG, 0, delta as isize);
        }
        let first_vis2 = SendMessageW(hwnd_preview, EM_GETFIRSTVISIBLELINE_MSG, 0, 0) as i32;
        let delta2 = desired_first - first_vis2;
        if delta2 != 0 {
            SendMessageW(hwnd_preview, EM_LINESCROLL_MSG, 0, delta2 as isize);
        }
    }

    fn format_inspector_meta(
        hit: &SearchHit,
        entries: &[MatchEntry],
        cur_idx: usize,
        char_cnt: usize,
        en: bool,
    ) -> String {
        let loc_part = entries
            .get(cur_idx)
            .map(|m| m.location.as_str())
            .unwrap_or("");
        match (hit.width, hit.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                if !entries.is_empty() {
                    if loc_part.is_empty() {
                        format!("{w}×{h}   {}", format_size(hit.size))
                    } else {
                        format!("{w}×{h}   {}   {loc_part}", format_size(hit.size))
                    }
                } else if en {
                    format!("{w}x{h}   {}   OCR {char_cnt} chars", format_size(hit.size))
                } else {
                    format!("{w}×{h}   {}   OCR {char_cnt} 字", format_size(hit.size))
                }
            }
            _ => {
                if !entries.is_empty() {
                    if loc_part.is_empty() {
                        format!(
                            "{}   {}",
                            format_size(hit.size),
                            format_unix_mtime(hit.mtime)
                        )
                    } else {
                        format!(
                            "{}   {}   {loc_part}",
                            format_size(hit.size),
                            format_unix_mtime(hit.mtime)
                        )
                    }
                } else if en {
                    format!(
                        "{}   {}   {} chars",
                        format_size(hit.size),
                        format_unix_mtime(hit.mtime),
                        format_count(char_cnt)
                    )
                } else {
                    format!(
                        "{}   {}   {} 字",
                        format_size(hit.size),
                        format_unix_mtime(hit.mtime),
                        format_count(char_cnt)
                    )
                }
            }
        }
    }

    fn describe_match_location(
        clean: &str,
        byte_start: usize,
        is_code_like: bool,
        en: bool,
    ) -> (Option<i32>, String, String) {
        let prefix = &clean[..byte_start];
        let line_no = prefix.bytes().filter(|&b| b == b'\n').count() + 1;

        // Check for section markers emitted by extractors: `--- [第 N 页] ---`, `--- [工作表: ...] ---`, `--- [幻灯片 N] ---`
        let page_marker = prefix.rfind("--- [第 ").and_then(|pos| {
            let tail = &prefix[pos + "--- [第 ".len()..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<i32>().ok().map(|n| (pos, n))
        });
        let sheet_marker = prefix.rfind("--- [工作表: ").and_then(|pos| {
            let tail = &prefix[pos + "--- [工作表: ".len()..];
            let end = tail.find("] ---")?;
            Some((pos, tail[..end].trim().to_string()))
        });
        let slide_marker = prefix.rfind("--- [幻灯片 ").and_then(|pos| {
            let tail = &prefix[pos + "--- [幻灯片 ".len()..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                None
            } else {
                Some((pos, digits))
            }
        });

        let mut page_num: Option<i32> = None;
        let location = match (page_marker, sheet_marker, slide_marker) {
            (Some((pp, pg)), sm, slm)
                if sm.as_ref().map(|(sp, _)| pp >= *sp).unwrap_or(true)
                    && slm.as_ref().map(|(slp, _)| pp >= *slp).unwrap_or(true) =>
            {
                page_num = Some(pg);
                if en {
                    format!("Page {pg}")
                } else {
                    format!("第 {pg} 页")
                }
            }
            (_, Some((sp, sheet)), slm)
                if slm.as_ref().map(|(slp, _)| sp >= *slp).unwrap_or(true) =>
            {
                if en {
                    format!("Sheet: {sheet}")
                } else {
                    format!("工作表: {sheet}")
                }
            }
            (_, _, Some((_, slide))) => {
                if en {
                    format!("Slide {slide}")
                } else {
                    format!("幻灯片 {slide}")
                }
            }
            _ => {
                if en {
                    format!("Line {line_no}")
                } else {
                    format!("第 {line_no} 行")
                }
            }
        };

        let line_start = prefix.rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end = clean[byte_start..]
            .find('\n')
            .map(|rel| byte_start + rel)
            .unwrap_or(clean.len());
        let raw_line = clean[line_start..line_end].trim();
        let trimmed = if is_code_like {
            raw_line
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start()
        } else {
            raw_line
        };
        let mut excerpt: String = trimmed.chars().take(48).collect();
        if trimmed.chars().count() > 48 {
            excerpt.push('…');
        }
        (page_num, location, excerpt)
    }

    unsafe fn highlight_terms_in_richedit(
        hwnd_preview: HWND,
        full_text: &str,
        terms: &[String],
        regex_pattern: Option<&str>,
        is_code_like: bool,
        en: bool,
    ) -> Vec<MatchEntry> {
        let clean = full_text.replace("\r\n", "\n");
        let low_clean = clean.to_lowercase();
        let pal = STATE.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|b| b.as_ref().map(|st| palette(st.dark_mode)))
                .unwrap_or(palette(false))
        });

        // 1. Style structural section banners (`--- [...] ---`) in Prussian Ink / Cobalt bold + subtle band
        let mut cf_sec: CharFormat2W = zeroed();
        cf_sec.cb_size = size_of::<CharFormat2W>() as u32;
        cf_sec.dw_mask = CFM_BACKCOLOR | CFM_BOLD | CFM_COLOR;
        cf_sec.dw_effects = CFE_BOLD;
        cf_sec.cr_back_color = pal.chrome_bg;
        cf_sec.cr_text_color = pal.accent;

        let mut scan_off = 0usize;
        let mut styled_sections = 0usize;
        for line in clean.split('\n') {
            let trimmed = line.trim();
            if trimmed.starts_with("--- [") && trimmed.ends_with("] ---") {
                let u16_s = clean[..scan_off].encode_utf16().count() as isize;
                let u16_e = clean[..(scan_off + line.len())].encode_utf16().count() as isize;
                SendMessageW(hwnd_preview, EM_SETSEL, u16_s as usize, u16_e);
                SendMessageW(
                    hwnd_preview,
                    EM_SETCHARFORMAT,
                    SCF_SELECTION,
                    &cf_sec as *const _ as isize,
                );
                styled_sections += 1;
                if styled_sections >= 120 {
                    break;
                }
            }
            scan_off += line.len() + 1;
        }

        // 2. Highlight matched terms / regex spans with distinct per-keyword colors
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        if let Some(pat) = regex_pattern {
            if let Ok(re) = RegexBuilder::new(pat)
                .case_insensitive(true)
                .size_limit(4 * 1024 * 1024)
                .build()
            {
                for m in re.find_iter(&clean).take(160) {
                    if m.start() < m.end() {
                        spans.push((m.start(), m.end(), 0));
                    }
                }
            }
        }
        for (term_idx, term) in terms.iter().enumerate() {
            let needle = term.trim_end_matches('*').to_lowercase();
            if needle.is_empty() {
                continue;
            }
            let mut search_from = 0usize;
            while let Some(rel) = low_clean[search_from..].find(&needle) {
                let byte_start = search_from + rel;
                let byte_end = byte_start + needle.len();
                if byte_end <= clean.len()
                    && clean.is_char_boundary(byte_start)
                    && clean.is_char_boundary(byte_end)
                {
                    // Skip matches inside synthetic `--- [...] ---` banner lines
                    let ls = clean[..byte_start].rfind('\n').map(|p| p + 1).unwrap_or(0);
                    let le = clean[byte_start..]
                        .find('\n')
                        .map(|r| byte_start + r)
                        .unwrap_or(clean.len());
                    let lt = clean[ls..le].trim();
                    if !(lt.starts_with("--- [") && lt.ends_with("] ---")) {
                        spans.push((byte_start, byte_end, term_idx));
                    }
                }
                if spans.len() >= 200 {
                    break;
                }
                search_from = byte_end;
            }
            if spans.len() >= 200 {
                break;
            }
        }
        spans.sort_unstable_by_key(|&(bs, be, _)| (bs, be));
        spans.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

        let mut entries: Vec<MatchEntry> = Vec::with_capacity(spans.len());
        let mut cf: CharFormat2W = zeroed();
        cf.cb_size = size_of::<CharFormat2W>() as u32;
        cf.dw_mask = CFM_BACKCOLOR | CFM_BOLD | CFM_COLOR;
        cf.dw_effects = CFE_BOLD;
        for (bs, be, color_idx) in spans {
            let (hl_bg, hl_fg) = pal.highlight_slot(color_idx);
            cf.cr_back_color = hl_bg;
            cf.cr_text_color = hl_fg;
            let u16_start = clean[..bs].encode_utf16().count() as isize;
            let u16_end = clean[..be].encode_utf16().count() as isize;
            let (page_num, location, excerpt) =
                describe_match_location(&clean, bs, is_code_like, en);
            SendMessageW(hwnd_preview, EM_SETSEL, u16_start as usize, u16_end);
            SendMessageW(
                hwnd_preview,
                EM_SETCHARFORMAT,
                SCF_SELECTION,
                &cf as *const _ as isize,
            );
            entries.push(MatchEntry {
                start: u16_start,
                end: u16_end,
                page_num,
                location,
                excerpt,
            });
        }
        entries
    }

    unsafe fn jump_to_match_index(target_idx: usize) {
        let info = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            let total = st.match_entries.len();
            if total == 0 {
                return None;
            }
            let idx = target_idx % total;
            st.current_match_idx = idx;
            let entry = st.match_entries[idx].clone();
            if let Some(pg) = entry.page_num {
                st.current_pdf_page = (pg - 1).max(0);
            }
            if let Some(hit) = st.selected_hit_idx.and_then(|i| st.hits.get(i)).cloned() {
                st.inspector_meta =
                    format_inspector_meta(&hit, &st.match_entries, idx, 0, st.lang.is_en());
            }
            Some((
                st.hwnd_preview,
                st.hwnd_main,
                st.rc_dossier_header,
                st.rc_inspector_bar,
                st.preview_find_layout.bar_rc,
                entry.start,
                entry.end,
                st.preview_mode == PreviewMode::VisualPage && st.current_has_visual,
            ))
        });
        if let Some((hp, hm, rc_hdr, rc_bar, rc_pfind, s, e, is_visual)) = info {
            if is_visual {
                render_visual_for_current();
            } else {
                scroll_match_into_view(hp, s, e);
                update_action_enabled_states();
                InvalidateRect(hm, &rc_hdr, 0);
                InvalidateRect(hm, &rc_bar, 0);
                if rc_pfind.bottom > rc_pfind.top {
                    InvalidateRect(hm, &rc_pfind, 0);
                }
            }
        }
    }

    unsafe fn jump_preview_match(forward: bool) {
        let next = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let total = st.match_entries.len();
            if total == 0 {
                return None;
            }
            Some(if forward {
                (st.current_match_idx + 1) % total
            } else {
                (st.current_match_idx + total - 1) % total
            })
        });
        if let Some(idx) = next {
            jump_to_match_index(idx);
        }
    }

    unsafe fn show_match_list_menu(hwnd: HWND) {
        let snap = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            if st.match_entries.is_empty() {
                return None;
            }
            Some((
                st.match_entries.clone(),
                st.current_match_idx,
                st.hwnd_btn_matches,
            ))
        });
        let Some((entries, cur_idx, anchor)) = snap else {
            return;
        };
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, m) in entries.iter().take(30).enumerate() {
            let label = if m.excerpt.is_empty() {
                format!("{}  ({})", i + 1, m.location)
            } else {
                format!("{}  {}", m.location, m.excerpt)
            };
            let flags = MF_STRING | if i == cur_idx { MF_CHECKED_VAL } else { 0 };
            AppendMenuW(
                menu,
                flags,
                ID_MATCH_MENU_BASE + i,
                to_wide(&label).as_ptr(),
            );
        }
        track_menu_under(hwnd, anchor, menu);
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
        let (en, dark, paused, regex_on, sem_on, h_btn, avail_ver) = STATE.with(|c| {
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
                        st.available_update.as_ref().map(|u| u.version.clone()),
                    )
                })
                .unwrap_or((false, false, false, false, false, null_mut(), None))
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_HISTORY,
            to_wide(if en {
                "Search history..."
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
                "Saved views..."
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
                (true, true) => "Switch to light theme",
                (true, false) => "Switch to dark theme",
                (false, true) => "切换为浅色外观",
                (false, false) => "切换为深色外观",
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_LANG,
            to_wide(if en {
                "切换为中文"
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
                (true, true) => "Resume background monitoring",
                (true, false) => "Pause background monitoring",
                (false, true) => "恢复后台实时监控",
                (false, false) => "暂停后台实时监控",
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_DOC_DIFF_TOOL,
            to_wide(if en {
                "Cross-format Document Diff... (Ctrl+D)"
            } else {
                "跨格式文档对比... (Ctrl+D)"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_EXPORT_CSV,
            to_wide(if en {
                "Export results to CSV"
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
                "Inspect skipped / issue files"
            } else {
                "查看跳过与异常文件"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING | if regex_on { MF_CHECKED_VAL } else { 0 },
            ID_CHK_REGEX,
            to_wide(if en {
                "Regex search mode"
            } else {
                "正则表达式搜索"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | if sem_on { MF_CHECKED_VAL } else { 0 },
            ID_CHK_SEMANTIC,
            to_wide(if en {
                "Local semantic rerank"
            } else {
                "本地语义重排"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_SYNTAX,
            to_wide(if en {
                "Insert query filter template..."
            } else {
                "插入筛选语法模板..."
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let upd_label = match (&avail_ver, en) {
            (Some(v), true) => format!("Update available (v{v})..."),
            (Some(v), false) => format!("发现新版本 (v{v})..."),
            (None, true) => format!("Check for updates (v{})...", env!("CARGO_PKG_VERSION")),
            (None, false) => format!("检查更新 (当前 v{})...", env!("CARGO_PKG_VERSION")),
        };
        AppendMenuW(
            menu,
            MF_STRING,
            ID_BTN_CHECK_UPDATE,
            to_wide(&upd_label).as_ptr(),
        );
        track_menu_under(hwnd, h_btn, menu);
    }

    unsafe fn select_category_tab(idx: usize) {
        let tabs = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.active_tab = idx.min(4);
            Some(st.hwnd_tabs)
        });
        if let Some(tabs) = tabs {
            for t in tabs {
                if !t.is_null() {
                    InvalidateRect(t, null(), 0);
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
        let hs = STATE.with(|c| c.borrow().as_ref().map(|st| st.hwnd_search));
        if let Some(h) = hs {
            let mut cur = get_window_text(h);
            if !cur.is_empty() && !cur.ends_with(' ') {
                cur.push(' ');
            }
            cur.push_str(snippet);
            set_window_text(h, &cur);
            let len = cur.encode_utf16().count();
            SetFocus(h);
            SendMessageW(h, EM_SETSEL, len, len as isize);
        }
    }

    unsafe fn copy_preview_all_to_clipboard(hwnd: HWND) {
        let info = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|st| (get_window_text(st.hwnd_preview), st.lang.is_en()))
        });
        if let Some((txt, en)) = info {
            if !txt.trim().is_empty() {
                copy_text_to_clipboard(hwnd, &txt);
                set_status_override(Some(if en {
                    "Copied preview text to clipboard".to_string()
                } else {
                    "已复制当前预览全文到剪贴板".to_string()
                }));
            }
        }
    }

    unsafe fn show_history_menu(hwnd: HWND) {
        let (en, items) = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return (false, Vec::new());
            };
            let list = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.recent_queries(15).ok())
                .unwrap_or_default();
            st.history_items = list.clone();
            (st.lang.is_en(), list)
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if items.is_empty() {
            AppendMenuW(
                menu,
                MF_STRING,
                0,
                to_wide(if en {
                    "(No search history yet)"
                } else {
                    "（暂无搜索历史）"
                })
                .as_ptr(),
            );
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
            let out_path = db_dir.join("wispseek-results.csv");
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
            out.push_str(&format!("{:>4}  {line}\n", idx + 1));
        }
        out
    }

    fn format_filename_only_dossier(hit: &SearchHit, en: bool) -> String {
        let p = Path::new(&hit.path);
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or(&hit.path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| {
                if en {
                    "FILE".to_string()
                } else {
                    "未知类型".to_string()
                }
            });
        let sz = format_size(hit.size);
        let mt = format_unix_mtime(hit.mtime);
        if en {
            format!(
                "--- [File Dossier · Filename Index] ---\n\n\
                 Filename:  {fname}\n\
                 Format:    {ext} (non-text file, indexed by filename & pinyin)\n\
                 Size:      {sz}\n\
                 Modified:  {mt}\n\
                 Location:  {}\n\n\
                 Tips:\n\
                 • Press Enter or click \"Open\" in the top-right to open with default app\n\
                 • Press Shift+Enter or click \"Folder\" to reveal in File Explorer",
                hit.path
            )
        } else {
            format!(
                "--- [文件档案信息 · 全盘文件名索引] ---\n\n\
                 文件名：  {fname}\n\
                 文件类型：{ext} 文件（非正文文档，已通过全盘文件名与拼音索引收录）\n\
                 文件大小：{sz}\n\
                 修改时间：{mt}\n\
                 完整路径：{}\n\n\
                 快捷操作：\n\
                 • 按 Enter 或点击右上角「打开文件」，使用系统默认程序直接打开\n\
                 • 按 Shift+Enter 或点击「目录」，在资源管理器中快速定位该文件",
                hit.path
            )
        }
    }

    fn load_preview_text(hit: &SearchHit, en: bool) -> String {
        let path = hit.path.as_str();
        let fallback_snippet = hit.snippet.as_str();
        if let Some((archive, _)) = path.split_once("!/") {
            return format!("[压缩包内文档: {archive}]\n\n命中片段：\n{fallback_snippet}");
        }
        let p = Path::new(path);
        match route_extractor(p) {
            Some(ExtractorKind::Text) => extract_text_file(p, PREVIEW_MAX_BYTES)
                .map(|r| {
                    let ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    if ext == "csv" || ext == "tsv" {
                        let delim = if ext == "tsv" { '\t' } else { ',' };
                        let aligned = format_csv_as_aligned_table(&r.text, delim, 2000);
                        if !aligned.trim().is_empty() {
                            return aligned;
                        }
                    }
                    format_with_line_numbers(&r.text)
                })
                .unwrap_or_else(|_| {
                    if fallback_snippet.is_empty() {
                        format_filename_only_dossier(hit, en)
                    } else {
                        fallback_snippet.to_string()
                    }
                }),
            Some(ExtractorKind::Image) => {
                if let Some(exe) = worker_exe_for_gui() {
                    if let Ok(resp) =
                        run_subprocess_extract(&exe, p, PREVIEW_MAX_BYTES, DEFAULT_SUBPROC_TIMEOUT)
                    {
                        if resp.ok && !resp.text.trim().is_empty() {
                            return resp.text;
                        }
                    }
                }
                // Return empty string for images without OCR text so Visual Page preview auto-activates.
                String::new()
            }
            Some(ExtractorKind::Office | ExtractorKind::Pdf) => {
                if let Some(exe) = worker_exe_for_gui() {
                    if let Ok(resp) =
                        run_subprocess_extract(&exe, p, PREVIEW_MAX_BYTES, DEFAULT_SUBPROC_TIMEOUT)
                    {
                        if resp.ok && !resp.text.trim().is_empty() {
                            return resp.text;
                        }
                    }
                }
                if fallback_snippet.is_empty() {
                    format_filename_only_dossier(hit, en)
                } else {
                    fallback_snippet.to_string()
                }
            }
            _ => {
                if fallback_snippet.is_empty() {
                    format_filename_only_dossier(hit, en)
                } else {
                    fallback_snippet.to_string()
                }
            }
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
            let next = SendMessageW(hwnd_list, 0x100C, cur as usize, 2);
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

    /// Places selected file(s) onto the Windows clipboard as native `CF_HDROP` so users can
    /// press `Ctrl+V` directly inside WeChat, WPS, Outlook, or File Explorer.
    unsafe fn copy_selected_files_hdrop(hwnd: HWND) {
        #[repr(C)]
        struct DropFilesHeader {
            p_files: u32,
            pt_x: i32,
            pt_y: i32,
            f_nc: i32,
            f_wide: i32,
        }
        let (paths, en) = STATE.with(|cell| {
            let borrow = cell.borrow();
            let Some(st) = borrow.as_ref() else {
                return (Vec::new(), false);
            };
            let mut out: Vec<String> = Vec::new();
            for i in selected_hit_indices(st.hwnd_list) {
                if let Some(h) = st.hits.get(i) {
                    let real = h
                        .path
                        .split_once("!/")
                        .map(|(a, _)| a)
                        .unwrap_or(&h.path)
                        .trim();
                    if !real.is_empty()
                        && Path::new(real).exists()
                        && !out.iter().any(|p| p.eq_ignore_ascii_case(real))
                    {
                        out.push(real.to_string());
                    }
                }
            }
            (out, st.lang.is_en())
        });
        if paths.is_empty() {
            return;
        }
        let mut wide_buf: Vec<u16> = Vec::new();
        for p in &paths {
            wide_buf.extend(OsStr::new(p).encode_wide());
            wide_buf.push(0);
        }
        wide_buf.push(0); // double-NUL terminator required by CF_HDROP
        let total_bytes = size_of::<DropFilesHeader>() + wide_buf.len() * size_of::<u16>();

        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_bytes);
        if !hmem.is_null() {
            let dst = GlobalLock(hmem) as *mut u8;
            if !dst.is_null() {
                let hdr = DropFilesHeader {
                    p_files: size_of::<DropFilesHeader>() as u32,
                    pt_x: 0,
                    pt_y: 0,
                    f_nc: 0,
                    f_wide: 1,
                };
                std::ptr::copy_nonoverlapping(
                    &hdr as *const DropFilesHeader as *const u8,
                    dst,
                    size_of::<DropFilesHeader>(),
                );
                std::ptr::copy_nonoverlapping(
                    wide_buf.as_ptr() as *const u8,
                    dst.add(size_of::<DropFilesHeader>()),
                    wide_buf.len() * size_of::<u16>(),
                );
                GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_HDROP_VAL, hmem);
            }
        }
        CloseClipboard();
        let cnt = paths.len();
        set_status_override(Some(if en {
            format!("Copied {cnt} file(s) to clipboard (paste into WeChat/WPS/Explorer)")
        } else {
            format!("已复制 {cnt} 个文件实体（可直接 Ctrl+V 粘贴到微信 / WPS / 资源管理器）")
        }));
        InvalidateRect(hwnd, null(), 0);
    }

    /// Copies the selected hit(s) formatted as clean Markdown citations with clickable `file:///` links.
    unsafe fn copy_selected_as_markdown_citation(hwnd: HWND) {
        let info = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let idxs = selected_hit_indices(st.hwnd_list);
            let mut blocks: Vec<String> = Vec::new();
            for i in idxs {
                let Some(hit) = st.hits.get(i) else {
                    continue;
                };
                let fname = Path::new(&hit.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&hit.path);
                let real = hit
                    .path
                    .split_once("!/")
                    .map(|(a, _)| a)
                    .unwrap_or(&hit.path);
                let uri_path = real.replace('\\', "/").replace(' ', "%20");
                let dt = format_unix_mtime(hit.mtime);
                let loc_hint = if st
                    .current_hit
                    .as_ref()
                    .map(|c| c.path == hit.path)
                    .unwrap_or(false)
                {
                    st.match_entries
                        .get(st.current_match_idx)
                        .map(|m| format!(" · {}", m.location))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let snip = if !hit.snippet.trim().is_empty() {
                    let (clean, _) = wispseek::secrets::redact_secrets(hit.snippet.trim());
                    format!("\n> {}", clean.replace(['\r', '\n'], " "))
                } else {
                    String::new()
                };
                blocks.push(format!(
                    "> **[{fname}](file:///{uri_path})**（{dt}{loc_hint}）{snip}"
                ));
            }
            if blocks.is_empty() {
                None
            } else {
                Some((blocks.join("\r\n\r\n"), st.lang.is_en()))
            }
        });
        if let Some((md, en)) = info {
            copy_text_to_clipboard(hwnd, &md);
            set_status_override(Some(if en {
                "Copied as Markdown citation".to_string()
            } else {
                "已复制为 Markdown 引用（含文件路径与摘录）".to_string()
            }));
            InvalidateRect(hwnd, null(), 0);
        }
    }

    /// Copies structured, Secret-Firewall-redacted document context ready to paste into any AI chat.
    unsafe fn copy_selected_for_ai(hwnd: HWND) {
        let info = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            let idx = selected_hit_indices(st.hwnd_list)
                .into_iter()
                .next()
                .or(st.selected_hit_idx)?;
            let hit = st.hits.get(idx)?;
            let fname = Path::new(&hit.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&hit.path);
            let query = st.active_query.trim();
            let raw_excerpt = if st
                .current_hit
                .as_ref()
                .map(|c| c.path == hit.path)
                .unwrap_or(false)
                && !st.current_full_text.trim().is_empty()
            {
                let summary = build_matches_summary_text(
                    &st.current_full_text,
                    &st.highlight_terms,
                    st.active_regex.as_deref(),
                    st.current_is_code,
                    st.lang.is_en(),
                );
                let src = if !summary.trim().is_empty() && !st.match_entries.is_empty() {
                    summary
                } else {
                    st.current_full_text.clone()
                };
                src.chars().take(1800).collect::<String>()
            } else {
                hit.snippet.clone()
            };
            let (safe_excerpt, redacted) = wispseek::secrets::redact_secrets(raw_excerpt.trim());
            let redact_note = if redacted > 0 {
                if st.lang.is_en() {
                    format!(" (Secret Firewall redacted {redacted} token(s))")
                } else {
                    format!("（已由 Secret Firewall 自动脱敏 {redacted} 处敏感凭证）")
                }
            } else {
                String::new()
            };
            let block = format!(
                "【参考文档】{fname}\r\n【本地路径】{}\r\n【更新时间】{} · {}\r\n【检索词】{}{}\r\n---\r\n{}\r\n---",
                hit.path,
                format_unix_mtime(hit.mtime),
                format_size(hit.size),
                if query.is_empty() { "(无)" } else { query },
                redact_note,
                safe_excerpt.replace("\r\n", "\n").replace('\n', "\r\n"),
            );
            Some((block, st.lang.is_en()))
        });
        if let Some((text, en)) = info {
            copy_text_to_clipboard(hwnd, &text);
            set_status_override(Some(if en {
                "Copied AI-ready context (secret-redacted)".to_string()
            } else {
                "已复制「发给 AI」结构化摘录（已过敏感信息防火墙）".to_string()
            }));
            InvalidateRect(hwnd, null(), 0);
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
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "code", real])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    unsafe fn open_diff_for_current_selection(hwnd: HWND) {
        let info = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let idxs = selected_hit_indices(st.hwnd_list);
            let dark = st.dark_mode;
            let en = st.lang.is_en();
            let dpi = st.dpi;
            if idxs.len() >= 2 {
                let p1 = st.hits.get(idxs[0]).map(|h| PathBuf::from(&h.path));
                let p2 = st.hits.get(idxs[1]).map(|h| PathBuf::from(&h.path));
                return Some((p1, p2, Vec::new(), dark, en, dpi));
            }
            let primary = idxs
                .first()
                .copied()
                .or(st.selected_hit_idx)
                .and_then(|i| st.hits.get(i))
                .map(|h| PathBuf::from(&h.path));
            // Do NOT scan sibling directories synchronously on the UI thread;
            // pass current hit paths and let the Diff window resolve suggestions asynchronously.
            let candidates: Vec<PathBuf> = if primary.is_some() {
                st.hits.iter().map(|h| PathBuf::from(&h.path)).collect()
            } else {
                Vec::new()
            };
            Some((primary, None, candidates, dark, en, dpi))
        });
        if let Some((left, right, candidates, dark, en, dpi)) = info {
            crate::diff_ui::open_diff_window_with_candidates(
                hwnd, left, right, candidates, dark, en, dpi,
            );
        }
    }

    unsafe fn open_diff_with_suggested(hwnd: HWND) {
        let info = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let idxs = selected_hit_indices(st.hwnd_list);
            let left = idxs
                .first()
                .copied()
                .or(st.selected_hit_idx)
                .and_then(|i| st.hits.get(i))
                .map(|h| PathBuf::from(&h.path));
            let right = st.ctx_diff_suggested_path.clone();
            Some((left, right, st.dark_mode, st.lang.is_en(), st.dpi))
        });
        if let Some((left, right, dark, en, dpi)) = info {
            crate::diff_ui::open_diff_window(hwnd, left, right, dark, en, dpi);
        }
    }

    unsafe fn open_diff_pick_second(hwnd: HWND) {
        let info = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let idxs = selected_hit_indices(st.hwnd_list);
            let left = idxs
                .first()
                .copied()
                .or(st.selected_hit_idx)
                .and_then(|i| st.hits.get(i))
                .map(|h| PathBuf::from(&h.path));
            Some((left, st.dark_mode, st.lang.is_en(), st.dpi))
        });
        let Some((left, dark, en, dpi)) = info else {
            return;
        };
        let picked = crate::diff_ui::pick_diff_file_dialog(hwnd, en);
        if picked.is_some() {
            crate::diff_ui::open_diff_window(hwnd, left, picked, dark, en, dpi);
        }
    }

    unsafe fn open_diff_empty_workbench(hwnd: HWND) {
        let info = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|st| (st.dark_mode, st.lang.is_en(), st.dpi))
        });
        if let Some((dark, en, dpi)) = info {
            crate::diff_ui::open_diff_window(hwnd, None, None, dark, en, dpi);
        }
    }

    unsafe fn show_list_context_menu(hwnd: HWND) {
        let (en, sel_count, suggested_name) = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return (false, 0, None);
            };
            let idxs = selected_hit_indices(st.hwnd_list);
            st.ctx_diff_suggested_path = None;
            let sug_name = if idxs.len() == 1 {
                st.hits.get(idxs[0]).and_then(|hit| {
                    let candidates: Vec<PathBuf> =
                        st.hits.iter().map(|h| PathBuf::from(&h.path)).collect();
                    let found = wispseek::diff::suggest_counterpart_version(
                        Path::new(&hit.path),
                        &candidates,
                    )?;
                    let fname = found
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string());
                    st.ctx_diff_suggested_path = Some(found);
                    fname
                })
            } else {
                None
            };
            (st.lang.is_en(), idxs.len(), sug_name)
        });
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if sel_count == 2 {
            AppendMenuW(
                menu,
                MF_STRING,
                ID_CTX_DIFF_SELECTED,
                to_wide(if en {
                    "Compare selected 2 documents (Cross-format Diff)"
                } else {
                    "一键对比选中的 2 份文档（跨格式差异）"
                })
                .as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        } else if sel_count == 1 {
            if let Some(ref sug) = suggested_name {
                let lbl = if en {
                    format!("Diff with likely version: \"{sug}\"")
                } else {
                    format!("一键对比疑似版本：「{sug}」")
                };
                AppendMenuW(
                    menu,
                    MF_STRING,
                    ID_CTX_DIFF_SUGGESTED,
                    to_wide(&lbl).as_ptr(),
                );
            }
            AppendMenuW(
                menu,
                MF_STRING,
                ID_CTX_DIFF_PICK,
                to_wide(if en {
                    "Compare with another document..."
                } else {
                    "选择另一份文档对比差异..."
                })
                .as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_FILE,
            to_wide(if en {
                "Open file (Enter)"
            } else {
                "打开文件 (Enter)"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_DIR,
            to_wide(if en {
                "Reveal in File Explorer"
            } else {
                "在资源管理器中定位"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_OPEN_VSCODE,
            to_wide(if en {
                "Open in VS Code"
            } else {
                "用 VS Code 打开"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let copy_file_lbl = if sel_count > 1 {
            if en {
                format!("Copy files to clipboard ({sel_count}) — paste to WeChat/WPS")
            } else {
                format!("复制文件实体 ({sel_count} 项 · 可粘贴到微信/WPS)")
            }
        } else if en {
            "Copy file (paste into WeChat / WPS / Explorer)".to_string()
        } else {
            "复制文件（可 Ctrl+V 粘贴到微信 / WPS）".to_string()
        };
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_COPY_FILE,
            to_wide(&copy_file_lbl).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_COPY_MD_CITE,
            to_wide(if en {
                "Copy as Markdown citation"
            } else {
                "复制为 Markdown 引用"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_CTX_COPY_FOR_AI,
            to_wide(if en {
                "Copy structured excerpt for AI (secret-redacted)"
            } else {
                "整理为「发给 AI」摘录（自动脱敏）"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let copy_path_lbl = if sel_count > 1 {
            if en {
                format!("Copy selected paths ({sel_count})")
            } else {
                format!("批量复制选中路径 ({sel_count} 项)")
            }
        } else if en {
            "Copy full path".to_string()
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
            to_wide(if en {
                "Copy matched snippet"
            } else {
                "复制命中片段"
            })
            .as_ptr(),
        );
        let archive_lbl = if sel_count > 1 {
            if en {
                format!("Copy selected files to folder... ({sel_count})")
            } else {
                format!("批量归档拷贝到目录... ({sel_count} 项)")
            }
        } else if en {
            "Copy file to folder...".to_string()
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

    fn is_windows_executable_script(path: &str) -> bool {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        matches!(
            ext.as_str(),
            "js" | "jse"
                | "mjs"
                | "cjs"
                | "vbs"
                | "vbe"
                | "wsf"
                | "wsh"
                | "ps1"
                | "bat"
                | "cmd"
                | "sh"
                | "reg"
                | "hta"
        )
    }

    fn find_preferred_code_editor() -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(&local).join("Programs");
            candidates.push(base.join("Microsoft VS Code").join("Code.exe"));
            candidates.push(base.join("cursor").join("Cursor.exe"));
            candidates.push(base.join("Windsurf").join("Windsurf.exe"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let base = PathBuf::from(pf);
            candidates.push(base.join("Microsoft VS Code").join("Code.exe"));
            candidates.push(base.join("Notepad++").join("notepad++.exe"));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    unsafe fn open_selected_hit(reveal_in_explorer: bool) {
        let path_opt = STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            let idx = SendMessageW(st.hwnd_list, 0x100C, usize::MAX, 2);
            let hit_idx = if idx >= 0 {
                idx as usize
            } else {
                st.selected_hit_idx?
            };
            st.hits.get(hit_idx).map(|h| h.path.clone())
        });
        let Some(raw_path) = path_opt else {
            return;
        };
        open_path_safely(&raw_path, reveal_in_explorer);
    }

    unsafe fn open_path_safely(raw_path: &str, reveal_in_explorer: bool) {
        let target = raw_path
            .split_once("!/")
            .map(|(arc, _)| arc)
            .unwrap_or(raw_path);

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
        } else if is_windows_executable_script(target) {
            // Never execute scripts via Windows Script Host (wscript.exe / cmd.exe) when opening from search!
            let verb = to_wide("open");
            let args = to_wide(&format!("\"{target}\""));
            if let Some(editor) = find_preferred_code_editor() {
                let exe = to_wide(&editor.to_string_lossy());
                ShellExecuteW(
                    null_mut(),
                    verb.as_ptr(),
                    exe.as_ptr(),
                    args.as_ptr(),
                    null(),
                    SW_SHOW,
                );
            } else {
                let exe = to_wide("notepad.exe");
                ShellExecuteW(
                    null_mut(),
                    verb.as_ptr(),
                    exe.as_ptr(),
                    args.as_ptr(),
                    null(),
                    SW_SHOW,
                );
            }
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

    // -------------------------------------------------------------------------
    // Redesigned Settings Dialog (Full Light/Dark + Custom Controls + Bilingual)
    // -------------------------------------------------------------------------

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

        let (dark, en, d, font_body, font_bold, font_small) = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| {
                    (
                        s.dark_mode,
                        s.lang.is_en(),
                        s.dpi,
                        s.font_body,
                        s.font_bold,
                        s.font_small,
                    )
                })
                .unwrap_or((false, false, 96, null_mut(), null_mut(), null_mut()))
        });

        let hinstance = GetModuleHandleW(null());
        let cls = to_wide("WispSeekSettingsWindow");
        let title = to_wide(if en {
            "Index Folders & Settings"
        } else {
            "索引目录与偏好设置"
        });
        let drives = list_local_drives();
        let drive_extra = if drives.len() > 4 { 26 } else { 0 };
        let win_w = dip(632, d);
        let win_h = dip(768 + drive_extra, d);
        let dlg = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            win_w,
            win_h,
            owner,
            null_mut(),
            hinstance,
            null(),
        );
        if dlg.is_null() {
            return;
        }
        apply_dwm_chrome(dlg, dark);

        let static_cls = to_wide("STATIC");
        let list_cls = to_wide("LISTBOX");
        let btn_cls = to_wide("BUTTON");
        let edit_cls = to_wide("EDIT");

        let mk_sec = |text: &str, x: i32, y: i32, w: i32| {
            let hw = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE,
                dip(x, d),
                dip(y, d),
                dip(w, d),
                dip(22, d),
                dlg,
                null_mut(),
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font_bold as usize, 1);
        };
        let mk_sub = |text: &str, x: i32, y: i32, w: i32| {
            let hw = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE,
                dip(x, d),
                dip(y, d),
                dip(w, d),
                dip(20, d),
                dlg,
                null_mut(),
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font_small as usize, 1);
        };
        let mk_btn = |text: &str, id: usize, x: i32, y: i32, w: i32, h: i32| -> HWND {
            let hw = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                dip(x, d),
                dip(y, d),
                dip(w, d),
                dip(h, d),
                dlg,
                id as _,
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font_small as usize, 1);
            SetWindowLongPtrW(hw, GWLP_WNDPROC, btn_subclass_proc as *const () as isize);
            hw
        };
        let mk_chk = |text: &str, id: usize, x: i32, y: i32, w: i32| -> HWND {
            let hw = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                dip(x, d),
                dip(y, d),
                dip(w, d),
                dip(24, d),
                dlg,
                id as _,
                hinstance,
                null(),
            );
            SendMessageW(hw, WM_SETFONT, font_small as usize, 1);
            allow_dark_window(hw, dark);
            apply_uxtheme(
                hw,
                if dark {
                    "DarkMode_Explorer"
                } else {
                    "Explorer"
                },
            );
            hw
        };

        // Section 0: Quick Local Drives (Smart Full-Disk)
        mk_sec(
            if en {
                "Quick local drives (Smart Full-Disk)"
            } else {
                "本地磁盘快捷勾选（智能全盘 · C 盘自动跳过系统目录）"
            },
            20,
            14,
            458,
        );
        mk_btn(
            if en { "All drives" } else { "一键全盘" },
            ID_SET_BTN_ALL_DRIVES,
            488,
            10,
            108,
            28,
        );
        let mut drive_items: Vec<(HWND, LocalDrive)> = Vec::new();
        for (idx, drv) in drives.into_iter().take(8).enumerate() {
            let col = (idx % 4) as i32;
            let row = (idx / 4) as i32;
            let dx = 20 + col * 146;
            let dy = 44 + row * 26;
            let lbl = drv.display_label(en);
            let h_drv = mk_chk(&lbl, ID_SET_DRIVE_BASE + idx, dx, dy, 142);
            drive_items.push((h_drv, drv));
        }

        // Section 1: Indexed Folders
        let y_s1 = 82 + drive_extra;
        mk_sec(
            if en {
                "Indexed folders & drives"
            } else {
                "已配置的索引目录与磁盘"
            },
            20,
            y_s1,
            440,
        );
        let rc_roots = RECT {
            left: dip(20, d),
            top: dip(y_s1 + 26, d),
            right: dip(476, d),
            bottom: dip(y_s1 + 126, d),
        };
        let roots_list = CreateWindowExW(
            0,
            list_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_TABSTOP | LBS_NOTIFY as u32,
            rc_roots.left + dip(6, d),
            rc_roots.top + dip(6, d),
            (rc_roots.right - rc_roots.left) - dip(12, d),
            (rc_roots.bottom - rc_roots.top) - dip(12, d),
            dlg,
            ID_SET_ROOTS_LIST as _,
            hinstance,
            null(),
        );
        SendMessageW(roots_list, WM_SETFONT, font_body as usize, 1);
        allow_dark_window(roots_list, dark);
        apply_uxtheme(
            roots_list,
            if dark {
                "DarkMode_Explorer"
            } else {
                "Explorer"
            },
        );

        mk_btn(
            if en { "Add folder" } else { "添加目录" },
            ID_SET_BTN_ADD_ROOT,
            488,
            y_s1 + 26,
            108,
            34,
        );
        mk_btn(
            if en { "Remove" } else { "移除选中" },
            ID_SET_BTN_DEL_ROOT,
            488,
            y_s1 + 68,
            108,
            34,
        );

        // Section 2: File Formats, Filename Fallback & Power
        let y_s2 = y_s1 + 142;
        mk_sec(
            if en {
                "Full-text formats, filename fallback & battery saver"
            } else {
                "正文解析格式、全盘文件名兜底与省电策略"
            },
            20,
            y_s2,
            520,
        );
        let chk_text = mk_chk(
            if en {
                "Text & Code"
            } else {
                "纯文本与代码"
            },
            ID_SET_CHK_TEXT,
            20,
            y_s2 + 28,
            124,
        );
        let chk_office = mk_chk("Office / WPS / OFD", ID_SET_CHK_OFFICE, 152, y_s2 + 28, 166);
        let chk_pdf = mk_chk(
            if en {
                "PDF (+ OCR)"
            } else {
                "PDF（含扫描 OCR）"
            },
            ID_SET_CHK_PDF,
            326,
            y_s2 + 28,
            154,
        );
        let chk_archive = mk_chk(
            if en { "Archives" } else { "压缩包" },
            ID_SET_CHK_ARCHIVE,
            488,
            y_s2 + 28,
            96,
        );
        let chk_ocr = mk_chk(
            if en {
                "Image offline OCR"
            } else {
                "图片离线 OCR"
            },
            ID_SET_CHK_OCR,
            20,
            y_s2 + 56,
            162,
        );
        let chk_batt_defer = mk_chk(
            if en {
                "Defer OCR & large files (>4 MB) on battery"
            } else {
                "电池供电时延后 OCR 与 >4 MB 大文件"
            },
            ID_SET_CHK_BATT_DEFER,
            194,
            y_s2 + 56,
            396,
        );
        let chk_all_names = mk_chk(
            if en {
                "Index all filenames & pinyin (fallback for non-text files)"
            } else {
                "全盘文件名兜底索引（所有格式均支持按文件名/拼音秒搜，不读正文零伤盘）"
            },
            ID_SET_CHK_ALL_NAMES,
            20,
            y_s2 + 84,
            572,
        );

        // Section 3: Exclusions
        let y_s3 = y_s2 + 120;
        mk_sec(
            if en {
                "Exclusion rules"
            } else {
                "自定义排除规则"
            },
            20,
            y_s3,
            360,
        );
        mk_sub(
            if en {
                "Excluded folder names (comma-separated, also supports .wispseekignore)"
            } else {
                "排除目录名（逗号分隔，同时支持目录内 .wispseekignore）"
            },
            20,
            y_s3 + 24,
            560,
        );
        let rc_excl_dirs = RECT {
            left: dip(20, d),
            top: dip(y_s3 + 46, d),
            right: dip(596, d),
            bottom: dip(y_s3 + 76, d),
        };
        let edit_excl_dirs = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            rc_excl_dirs.left + dip(10, d),
            rc_excl_dirs.top + dip(6, d),
            (rc_excl_dirs.right - rc_excl_dirs.left) - dip(20, d),
            dip(20, d),
            dlg,
            ID_SET_EXCL_DIRS as _,
            hinstance,
            null(),
        );
        SendMessageW(edit_excl_dirs, WM_SETFONT, font_small as usize, 1);

        mk_sub(
            if en {
                "Excluded file extensions (e.g. .tmp, .bak, .log)"
            } else {
                "排除扩展名（逗号分隔，例如 .tmp, .bak, .log）"
            },
            20,
            y_s3 + 84,
            560,
        );
        let rc_excl_exts = RECT {
            left: dip(20, d),
            top: dip(y_s3 + 106, d),
            right: dip(596, d),
            bottom: dip(y_s3 + 136, d),
        };
        let edit_excl_exts = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            rc_excl_exts.left + dip(10, d),
            rc_excl_exts.top + dip(6, d),
            (rc_excl_exts.right - rc_excl_exts.left) - dip(20, d),
            dip(20, d),
            dlg,
            ID_SET_EXCL_EXTS as _,
            hinstance,
            null(),
        );
        SendMessageW(edit_excl_exts, WM_SETFONT, font_small as usize, 1);

        // Section 4: Local Persistent Vector Store, Chinese Precision & Quick Launcher
        let y_s4 = y_s3 + 152;
        let (vec_done, vec_total) = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .and_then(|s| s.store.lock().ok())
                .and_then(|g| g.vector_stats(None).ok())
                .unwrap_or((0, 0))
        });
        let s4_title = if en {
            format!("Advanced · Optional Local Vector Search (loopback Ollama · {vec_done}/{vec_total} embedded)")
        } else {
            format!("高级 · 可选本地向量搜索（需本机 Ollama，普通办公可忽略 · 已向量化 {vec_done}/{vec_total} 份）")
        };
        mk_sec(&s4_title, 20, y_s4, 576);
        let rc_sem_ep = RECT {
            left: dip(20, d),
            top: dip(y_s4 + 26, d),
            right: dip(292, d),
            bottom: dip(y_s4 + 56, d),
        };
        let edit_sem_endpoint = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            rc_sem_ep.left + dip(10, d),
            rc_sem_ep.top + dip(6, d),
            (rc_sem_ep.right - rc_sem_ep.left) - dip(20, d),
            dip(20, d),
            dlg,
            ID_SET_SEM_ENDPOINT as _,
            hinstance,
            null(),
        );
        SendMessageW(edit_sem_endpoint, WM_SETFONT, font_small as usize, 1);
        let ep_cue = to_wide("http://127.0.0.1:11434");
        SendMessageW(
            edit_sem_endpoint,
            EM_SETCUEBANNER_VAL,
            1,
            ep_cue.as_ptr() as isize,
        );

        let rc_sem_mdl = RECT {
            left: dip(300, d),
            top: dip(y_s4 + 26, d),
            right: dip(416, d),
            bottom: dip(y_s4 + 56, d),
        };
        let edit_sem_model = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            rc_sem_mdl.left + dip(10, d),
            rc_sem_mdl.top + dip(6, d),
            (rc_sem_mdl.right - rc_sem_mdl.left) - dip(20, d),
            dip(20, d),
            dlg,
            ID_SET_SEM_MODEL as _,
            hinstance,
            null(),
        );
        SendMessageW(edit_sem_model, WM_SETFONT, font_small as usize, 1);
        mk_btn(
            if en { "Test" } else { "探测连接" },
            ID_SET_BTN_TEST_SEM,
            424,
            y_s4 + 26,
            82,
            30,
        );
        mk_btn(
            if en { "Build Vec" } else { "构建向量库" },
            ID_SET_BTN_BUILD_VEC,
            512,
            y_s4 + 26,
            84,
            30,
        );

        let chk_cjk_seg = mk_chk(
            if en {
                "Chinese word-boundary precision filter (suppresses bigram cross-word false hits)"
            } else {
                "中文分词边界过滤（减少「联合|作业」跨词误命中，零常驻内存）"
            },
            ID_SET_CHK_CJK_SEG,
            20,
            y_s4 + 66,
            560,
        );
        let chk_quick_launcher = mk_chk(
            if en {
                "Alt+Q opens Spotlight Quick Launcher (with Open/Save File Dialog sync)"
            } else {
                "Alt+Q 优先唤起极速悬浮条（自动联动打开/保存文件对话框）"
            },
            ID_SET_CHK_QUICK_LAUNCHER,
            20,
            y_s4 + 92,
            560,
        );
        let chk_auto_update = mk_chk(
            if en {
                "Auto-check updates daily (no telemetry)"
            } else {
                "每日自动检查更新（不上传隐私）"
            },
            ID_SET_CHK_AUTO_UPDATE,
            20,
            y_s4 + 120,
            290,
        );
        let btn_update_source = mk_btn(
            wispseek::updater::UpdateSourcePref::Auto.display_label(en),
            ID_SET_BTN_UPDATE_SOURCE,
            318,
            y_s4 + 114,
            278,
            28,
        );

        // Footer Action Bar
        let y_foot = y_s4 + 158;
        let footer_y = dip(y_foot, d);
        mk_btn(
            if en {
                "Save & apply"
            } else {
                "保存并生效"
            },
            ID_SET_BTN_SAVE,
            20,
            y_foot + 14,
            116,
            36,
        );
        mk_btn(
            if en { "Export JSON" } else { "导出配置" },
            ID_SET_BTN_EXPORT,
            144,
            y_foot + 14,
            102,
            36,
        );
        mk_btn(
            if en { "Optimize DB" } else { "优化索引库" },
            ID_SET_BTN_OPTIMIZE,
            254,
            y_foot + 14,
            106,
            36,
        );
        mk_btn(
            if en { "Check Update" } else { "检查更新" },
            ID_SET_BTN_CHECK_UPDATE,
            368,
            y_foot + 14,
            108,
            36,
        );
        mk_btn(
            if en { "Clear index" } else { "清空索引" },
            ID_SET_BTN_RESET,
            488,
            y_foot + 14,
            108,
            36,
        );

        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.settings_dlg = Some(SettingsCtrls {
                    hwnd: dlg,
                    roots_list,
                    drive_items,
                    chk_text,
                    chk_office,
                    chk_pdf,
                    chk_archive,
                    chk_ocr,
                    chk_batt_defer,
                    chk_all_names,
                    chk_quick_launcher,
                    chk_cjk_seg,
                    chk_auto_update,
                    btn_update_source,
                    update_source_pref: wispseek::updater::UpdateSourcePref::Auto,
                    edit_excl_dirs,
                    edit_excl_exts,
                    edit_sem_endpoint,
                    edit_sem_model,
                    root_paths: Vec::new(),
                    rc_roots,
                    rc_excl_dirs,
                    rc_excl_exts,
                    rc_sem_ep,
                    rc_sem_mdl,
                    footer_y,
                    hovered_btn: null_mut(),
                });
            }
        });
        refresh_settings_dialog();
        InvalidateRect(dlg, null(), 1);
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
            for (h_drv, drv) in &dlg.drive_items {
                let is_on = dlg.root_paths.iter().any(|r| {
                    let norm = r.trim().trim_end_matches(['\\', '/']);
                    let target = drv.root_path.trim_end_matches(['\\', '/']);
                    norm.eq_ignore_ascii_case(target)
                });
                SendMessageW(*h_drv, BM_SETCHECK, usize::from(is_on), 0);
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
            SendMessageW(
                dlg.chk_all_names,
                BM_SETCHECK,
                usize::from(g.index_all_filenames()),
                0,
            );
            SendMessageW(
                dlg.chk_cjk_seg,
                BM_SETCHECK,
                usize::from(g.cjk_boundary_filter()),
                0,
            );
            SendMessageW(
                dlg.chk_quick_launcher,
                BM_SETCHECK,
                usize::from(st.quick_launcher_mode),
                0,
            );
            let auto_upd = g
                .get_setting("update.auto_check")
                .ok()
                .flatten()
                .is_some_and(|v| v == "true" || v == "1");
            SendMessageW(dlg.chk_auto_update, BM_SETCHECK, usize::from(auto_upd), 0);
            let src_pref = wispseek::updater::UpdateSourcePref::parse(
                g.get_setting("update.source").ok().flatten().as_deref(),
            );
            let en = st.lang.is_en();
            let btn_src = dlg.btn_update_source;
            drop(g);
            if let Some(ref mut d_mut) = st.settings_dlg {
                d_mut.update_source_pref = src_pref;
            }
            set_window_text(btn_src, src_pref.display_label(en));
            InvalidateRect(btn_src, null(), 0);
            let Ok(g) = st.store.lock() else {
                return;
            };
            let Some(ref dlg) = st.settings_dlg else {
                return;
            };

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
            let ql_on =
                SendMessageW(dlg.chk_quick_launcher, BM_GETCHECK, 0, 0) as usize == BST_CHECKED_VAL;
            st.quick_launcher_mode = ql_on;
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("enable_text", chk(dlg.chk_text));
                let _ = g.set_setting("enable_office", chk(dlg.chk_office));
                let _ = g.set_setting("enable_pdf", chk(dlg.chk_pdf));
                let _ = g.set_setting("enable_archive", chk(dlg.chk_archive));
                let _ = g.set_setting("enable_image_ocr", chk(dlg.chk_ocr));
                let _ = g.set_setting("power.defer_heavy_on_battery", chk(dlg.chk_batt_defer));
                let _ = g.set_setting("index_all_filenames", chk(dlg.chk_all_names));
                let _ = g.set_setting("cjk_boundary_filter", chk(dlg.chk_cjk_seg));
                let _ = g.set_setting("ui.quick_launcher", if ql_on { "1" } else { "0" });
                let _ = g.set_setting("update.auto_check", chk(dlg.chk_auto_update));
                let _ = g.set_setting("update.source", dlg.update_source_pref.as_setting());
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
            refresh_index_counts();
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
            WM_DRAWITEM => {
                if lparam != 0 {
                    let dis = &*(lparam as *const DRAWITEMSTRUCT);
                    draw_modern_button(dis, true);
                }
                1
            }
            WM_ERASEBKGND => {
                let brush = STATE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| s.brushes.chrome))
                });
                if let Some(br) = brush {
                    let mut rc: RECT = zeroed();
                    GetClientRect(hwnd, &mut rc);
                    FillRect(wparam as HDC, &rc, br);
                    1
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CTLCOLORSTATIC => {
                let info = STATE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| (palette(s.dark_mode), s.brushes.chrome)))
                });
                if let Some((pal, br)) = info {
                    let hdc = wparam as HDC;
                    SetTextColor(hdc, pal.ink_primary);
                    SetBkColor(hdc, pal.chrome_bg);
                    br as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        b.as_ref()
                            .map(|s| (palette(s.dark_mode), s.brushes.surface_elevated))
                    })
                });
                if let Some((pal, br)) = info {
                    let hdc = wparam as HDC;
                    SetTextColor(hdc, pal.ink_primary);
                    SetBkColor(hdc, pal.surface_elevated);
                    br as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut client_rc: RECT = zeroed();
                GetClientRect(hwnd, &mut client_rc);
                STATE.with(|c| {
                    let Ok(b) = c.try_borrow() else {
                        return;
                    };
                    let Some(st) = b.as_ref() else {
                        return;
                    };
                    let Some(ref dlg) = st.settings_dlg else {
                        return;
                    };
                    let pal = palette(st.dark_mode);
                    let r = dip(6, st.dpi) as f32;
                    for box_rc in [
                        dlg.rc_roots,
                        dlg.rc_excl_dirs,
                        dlg.rc_excl_exts,
                        dlg.rc_sem_ep,
                        dlg.rc_sem_mdl,
                    ] {
                        if let Some(ref gp) = st.gdip {
                            gp.round_rect(
                                hdc,
                                &box_rc,
                                r,
                                Some(pal.surface_elevated),
                                Some((pal.border, 1.0)),
                            );
                        } else {
                            fill_solid(hdc, &box_rc, pal.surface_elevated);
                            draw_rect_outline(hdc, &box_rc, pal.border);
                        }
                    }
                    // Footer divider hairline
                    draw_hairline(
                        hdc,
                        0,
                        dlg.footer_y,
                        client_rc.right,
                        dlg.footer_y,
                        pal.hairline,
                    );
                });
                EndPaint(hwnd, &ps);
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                if (ID_SET_DRIVE_BASE..ID_SET_DRIVE_BASE + 8).contains(&id) {
                    let idx = id - ID_SET_DRIVE_BASE;
                    let toggled = STATE.with(|cell| {
                        let mut borrow = cell.borrow_mut();
                        let st = borrow.as_mut()?;
                        let dlg = st.settings_dlg.as_ref()?;
                        let (h_drv, drv) = dlg.drive_items.get(idx)?;
                        let checked =
                            SendMessageW(*h_drv, BM_GETCHECK, 0, 0) as usize == BST_CHECKED_VAL;
                        if let Ok(mut g) = st.store.lock() {
                            if checked {
                                let _ = g.add_root(&drv.root_path);
                            } else {
                                let _ = g.remove_root(&drv.root_path);
                            }
                        }
                        Some(checked)
                    });
                    if let Some(added) = toggled {
                        restart_watcher_async();
                        refresh_settings_dialog();
                        refresh_index_counts();
                        if added {
                            trigger_background_scan();
                        } else {
                            perform_search();
                        }
                    }
                    return 0;
                }
                match id {
                    ID_SET_BTN_ALL_DRIVES => {
                        let summary = STATE.with(|cell| {
                            let borrow = cell.borrow();
                            let st = borrow.as_ref()?;
                            let en = st.lang.is_en();
                            let dlg = st.settings_dlg.as_ref()?;
                            let drive_roots: Vec<String> = dlg
                                .drive_items
                                .iter()
                                .map(|(_, d)| d.root_path.clone())
                                .collect();
                            if drive_roots.is_empty() {
                                return None;
                            }
                            if let Ok(mut g) = st.store.lock() {
                                for dr in &drive_roots {
                                    let _ = g.add_root(dr);
                                }
                                let _ = g.set_setting("index_all_filenames", "true");
                                let _ = g.set_setting("enable_image_ocr", "false");
                            }
                            Some((en, drive_roots.join("  ")))
                        });
                        if let Some((en, list_str)) = summary {
                            restart_watcher_async();
                            refresh_settings_dialog();
                            refresh_index_counts();
                            trigger_background_scan();
                            let body = if en {
                                format!(
                                    "Enabled Smart Full-Disk indexing for: {list_str}\n\n\
                                     • System drive (C:) automatically skips Windows / Program Files / AppData / junctions\n\
                                     • Full-disk filename & pinyin fallback is ON for all file types\n\
                                     • Global Image OCR was turned off to avoid scanning cache images (you can re-enable it anytime)\n\n\
                                     Background scan has started — you can search immediately without waiting."
                                )
                            } else {
                                format!(
                                    "已一键开启智能全盘索引：{list_str}\n\n\
                                     • C 盘自动跳过 Windows / Program Files / AppData 与系统联接点，无监控风暴\n\
                                     • 已开启「全盘文件名兜底索引」，所有格式均可按文件名与拼音秒搜\n\
                                     • 为避免全盘微信/缓存图片占用 CPU，已自动关闭全局图片 OCR（可随时重新勾选）\n\n\
                                     后台索引已启动（SQLite WAL 无锁并发），现在即可边建库边搜索！"
                                )
                            };
                            MessageBoxW(
                                hwnd,
                                to_wide(&body).as_ptr(),
                                to_wide(if en {
                                    "Smart Full-Disk Enabled"
                                } else {
                                    "一键全盘已开启"
                                })
                                .as_ptr(),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                    ID_SET_BTN_ADD_ROOT => {
                        if let Some(folder) = browse_folder(hwnd) {
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow().as_ref() {
                                    if let Ok(mut g) = st.store.lock() {
                                        let _ = g.add_root(&folder);
                                    }
                                }
                            });
                            restart_watcher_async();
                            refresh_settings_dialog();
                            refresh_index_counts();
                            trigger_background_scan();
                        }
                    }
                    ID_SET_BTN_DEL_ROOT => {
                        let removed_any = STATE.with(|cell| {
                            let borrow = cell.borrow();
                            let Some(st) = borrow.as_ref() else {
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
                            true
                        });
                        if removed_any {
                            restart_watcher_async();
                            refresh_settings_dialog();
                            refresh_index_counts();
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
                            match wispseek::rerank::probe_local_endpoint(&ep) {
                                Ok(models) => {
                                    let model_note = if models.is_empty() {
                                        "未列出模型列表（如用 llama.cpp 可直接填入模型名）。"
                                            .to_string()
                                    } else {
                                        format!(
                                            "已发现本机模型：\n• {}",
                                            models.iter().take(8).cloned().collect::<Vec<_>>().join("\n• ")
                                        )
                                    };
                                    (
                                        "本地语义服务连接成功",
                                        format!(
                                            "已连接到回环服务：{}\n\n{}\n\n提示：点击「构建向量库」后即可实现真正的 BM25 + 本地向量混合检索。",
                                            ep.trim(),
                                            model_note
                                        ),
                                        MB_OK | MB_ICONINFORMATION,
                                    )
                                }
                                Err(msg) => (
                                    "地址校验或连接未通过",
                                    format!(
                                        "{msg}\n\n请先在本机启动 Ollama（如：ollama pull bge-m3），并填入：\nhttp://127.0.0.1:11434"
                                    ),
                                    MB_OK | MB_ICONWARNING,
                                ),
                            };
                        MessageBoxW(hwnd, to_wide(&body).as_ptr(), to_wide(title).as_ptr(), icon);
                    }
                    ID_SET_BTN_BUILD_VEC => {
                        let cfg_opt = STATE.with(|c| {
                            let b = c.borrow();
                            let st = b.as_ref()?;
                            let d = st.settings_dlg.as_ref()?;
                            let ep = get_window_text(d.edit_sem_endpoint).trim().to_string();
                            let mdl = get_window_text(d.edit_sem_model).trim().to_string();
                            let eff_mdl = if mdl.is_empty() {
                                "bge-m3".to_string()
                            } else {
                                mdl
                            };
                            Some((
                                ep,
                                eff_mdl,
                                st.hwnd_main as usize,
                                Arc::clone(&st.vec_build_msg),
                            ))
                        });
                        if let Some((ep, mdl, main_raw, msg_slot)) = cfg_opt {
                            if let Err(err) = wispseek::rerank::parse_loopback_endpoint(&ep) {
                                MessageBoxW(
                                    hwnd,
                                    to_wide(&format!(
                                        "请先填入有效的本机回环地址（如 http://127.0.0.1:11434）：\n{err}"
                                    ))
                                    .as_ptr(),
                                    to_wide("构建本地向量库").as_ptr(),
                                    MB_OK | MB_ICONWARNING,
                                );
                            } else {
                                // Persist semantic config first
                                STATE.with(|c| {
                                    if let Some(st) = c.borrow().as_ref() {
                                        if let Ok(mut g) = st.store.lock() {
                                            let _ = g.set_semantic_config(&ep, &mdl);
                                        }
                                    }
                                });
                                set_status_override(Some(format!(
                                    "正在后台构建本地向量库（模型：{mdl}）..."
                                )));
                                let db_path = default_db_path();
                                let worker = worker_exe_for_gui();
                                let sem_cfg = wispseek::rerank::SemanticConfig {
                                    endpoint: ep,
                                    model: mdl.clone(),
                                };
                                thread::spawn(move || {
                                    let summary = match Store::open(&db_path) {
                                        Ok(mut bg_store) => {
                                            if let Some(w) = worker {
                                                bg_store.set_worker_exe(w);
                                            }
                                            match bg_store.build_vectors(&sem_cfg, 2000, None, None)
                                            {
                                                Ok(st) => format!(
                                                    "本地向量库更新完成（{}）：新增 {} 份 · 已有 {} 份{}",
                                                    mdl,
                                                    st.embedded,
                                                    st.skipped_up_to_date,
                                                    if st.failed > 0 {
                                                        format!(" · 跳过/失败 {} 份", st.failed)
                                                    } else {
                                                        String::new()
                                                    }
                                                ),
                                                Err(e) => format!("构建向量库失败：{e}"),
                                            }
                                        }
                                        Err(e) => format!("打开索引库失败：{e}"),
                                    };
                                    if let Ok(mut g) = msg_slot.lock() {
                                        *g = summary;
                                    }
                                    PostMessageW(main_raw as HWND, WM_VEC_BUILD_DONE, 0, 0);
                                });
                                MessageBoxW(
                                    hwnd,
                                    to_wide("已在后台开始构建本地持久化向量库（不阻塞搜索），完成后会在底部状态栏提示。").as_ptr(),
                                    to_wide("构建本地向量库").as_ptr(),
                                    MB_OK | MB_ICONINFORMATION,
                                );
                            }
                        }
                    }
                    ID_SET_BTN_SAVE => {
                        save_settings_from_dialog();
                        MessageBoxW(
                            hwnd,
                            to_wide("设置已保存并在后台生效。").as_ptr(),
                            to_wide("WispSeek 设置").as_ptr(),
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
                    ID_SET_BTN_UPDATE_SOURCE => {
                        let next_lbl = STATE.with(|cell| {
                            let mut b = cell.borrow_mut();
                            let st = b.as_mut()?;
                            let en = st.lang.is_en();
                            let dlg = st.settings_dlg.as_mut()?;
                            let next = match dlg.update_source_pref {
                                wispseek::updater::UpdateSourcePref::Auto => {
                                    wispseek::updater::UpdateSourcePref::GitCode
                                }
                                wispseek::updater::UpdateSourcePref::GitCode => {
                                    wispseek::updater::UpdateSourcePref::GitHub
                                }
                                wispseek::updater::UpdateSourcePref::GitHub => {
                                    wispseek::updater::UpdateSourcePref::Auto
                                }
                            };
                            dlg.update_source_pref = next;
                            let btn = dlg.btn_update_source;
                            if let Ok(mut g) = st.store.lock() {
                                let _ = g.set_setting("update.source", next.as_setting());
                            }
                            st.available_update = None;
                            Some((btn, next.display_label(en)))
                        });
                        if let Some((hb, lbl)) = next_lbl {
                            set_window_text(hb, lbl);
                            InvalidateRect(hb, null(), 0);
                        }
                    }
                    ID_SET_BTN_CHECK_UPDATE => {
                        trigger_update_check(true);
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
                            to_wide("清空索引确认").as_ptr(),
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
                            refresh_index_counts();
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

    // -------------------------------------------------------------------------
    // Background Sync, Non-Blocking Watcher Restart, Pause & System Tray
    // -------------------------------------------------------------------------

    unsafe fn restart_watcher_async() {
        let pair = STATE.with(|cell| {
            let b = cell.borrow();
            let st = b.as_ref()?;
            Some((Arc::clone(&st.store), Arc::clone(&st.watcher), st.paused))
        });
        let Some((store, watcher_slot, paused)) = pair else {
            return;
        };
        thread::spawn(move || {
            let old = watcher_slot.lock().ok().and_then(|mut g| g.take());
            if let Some(w) = old {
                w.stop_async();
            }
            if let Ok(new_handle) = WatchHandle::start(store, WatchConfig::default()) {
                if paused {
                    new_handle.pause();
                }
                if let Ok(mut g) = watcher_slot.lock() {
                    if let Some(prev) = g.replace(new_handle) {
                        prev.stop_async();
                    }
                }
            }
        });
    }

    unsafe fn trigger_background_scan() {
        let params = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let st = borrow.as_mut()?;
            let en = st.lang.is_en();
            if st.scanning {
                st.cancel_scan.store(true, Ordering::Relaxed);
                st.status_override = Some(if en {
                    "Stopping update safely (committed progress kept)...".to_string()
                } else {
                    "正在安全中止更新（已落盘进度将完整保留）...".to_string()
                });
                return None;
            }
            st.scanning = true;
            st.cancel_scan.store(false, Ordering::Relaxed);
            set_window_text(st.hwnd_btn_rescan, if en { "Stop" } else { "停止更新" });
            InvalidateRect(st.hwnd_btn_rescan, null(), 0);
            let db_path = st
                .store
                .lock()
                .ok()
                .map(|g| g.db_path().to_string())
                .unwrap_or_default();
            Some((
                Arc::clone(&st.store),
                db_path,
                st.hwnd_main as usize,
                Arc::clone(&st.last_scan_msg),
                Arc::clone(&st.scan_progress_msg),
                Arc::clone(&st.cancel_scan),
                st.hwnd_main,
            ))
        });

        let Some((store, db_path, hwnd_raw, msg_slot, prog_slot, cancel_flag, hm)) = params else {
            refresh_index_counts();
            return;
        };
        InvalidateRect(hm, null(), 0);

        thread::spawn(move || {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            let prog_cb = |p: wispseek::index::ScanProgress| {
                let msg = match p.phase {
                    ScanPhase::Discovering => format!(
                        "正在扫描磁盘目录... 已发现 {} 个文件 ({:.0} 文件/秒)",
                        format_count(p.done),
                        p.rate_fps
                    ),
                    ScanPhase::FastLane => format!(
                        "更新中 [快通道]  {} / {} ({:.0} 文件/秒)  全文 {}  文件名兜底 {}",
                        format_count(p.done),
                        format_count(p.total),
                        p.rate_fps,
                        format_count(p.indexed + p.updated),
                        format_count(p.skipped)
                    ),
                    ScanPhase::SlowLane => format!(
                        "更新中 [慢通道 OCR/大文件]  {} / {} ({:.0} 文件/秒)  全文 {}  文件名兜底 {}",
                        format_count(p.done),
                        format_count(p.total),
                        p.rate_fps,
                        format_count(p.indexed + p.updated),
                        format_count(p.skipped)
                    ),
                };
                if let Ok(mut slot) = prog_slot.lock() {
                    *slot = msg;
                }
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_SCAN_PROGRESS, 0, 0);
                }
            };
            // Use a dedicated SQLite WAL writer connection so GUI search stays 100% non-blocking!
            let result = if !db_path.is_empty() && db_path != ":memory:" {
                match Store::open(&db_path) {
                    Ok(mut bg_store) => {
                        if let Some(worker) = worker_exe_for_gui() {
                            bg_store.set_worker_exe(worker);
                        }
                        Some(bg_store.scan_with_control(false, Some(&cancel_flag), Some(&prog_cb)))
                    }
                    Err(err) => Some(Err(err)),
                }
            } else {
                store
                    .lock()
                    .ok()
                    .map(|mut g| g.scan_with_control(false, Some(&cancel_flag), Some(&prog_cb)))
            };
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);

            let text = match result {
                Some(Ok(s)) if s.cancelled => format!(
                    "更新已中止（保留进度）  全文 {}  文件名兜底 {}",
                    s.indexed + s.updated,
                    s.skipped
                ),
                Some(Ok(s)) => format!(
                    "索引已同步  新增全文 {}  更新 {}  文件名兜底 {}  移除 {}",
                    s.indexed, s.updated, s.skipped, s.removed
                ),
                Some(Err(err)) => format!("更新失败：{err}"),
                None => "更新已取消".to_string(),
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
            st.status_override = None;
            if let Ok(guard) = st.watcher.lock() {
                if let Some(ref w) = *guard {
                    if st.paused {
                        w.pause();
                    } else {
                        w.resume();
                    }
                }
            };
        });
        refresh_index_counts();
    }

    /// Releases idle caches, bitmap thumbnails, SQLite page cache, and OS working set when hiding to tray.
    unsafe fn trim_idle_memory() {
        clear_thumbnail();
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.preview_cache.clear();
                if let Ok(g) = st.store.lock() {
                    g.shrink_memory();
                }
            }
        });
        let k32 = LoadLibraryW(to_wide("kernel32.dll").as_ptr());
        if !k32.is_null() {
            if let (Some(p_cur), Some(p_trim)) = (
                GetProcAddress(k32, c"GetCurrentProcess".as_ptr().cast()),
                GetProcAddress(k32, c"SetProcessWorkingSetSize".as_ptr().cast()),
            ) {
                type FnCur = unsafe extern "system" fn() -> HANDLE;
                type FnTrim = unsafe extern "system" fn(HANDLE, usize, usize) -> i32;
                let get_cur: FnCur = std::mem::transmute(p_cur);
                let set_ws: FnTrim = std::mem::transmute(p_trim);
                let _ = set_ws(get_cur(), usize::MAX, usize::MAX);
            }
        }
    }

    unsafe fn toggle_main_window(hwnd: HWND) {
        if IsWindowVisible(hwnd) != 0 {
            ShowWindow(hwnd, SW_HIDE);
            trim_idle_memory();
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

    fn current_exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn now_unix_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// Runs a silent, opt-in update check after startup if `update.auto_check` is enabled
    /// and at least 24 hours have passed since the previous check.
    unsafe fn schedule_opt_in_auto_update_check() {
        let should_run = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let g = st.store.lock().ok()?;
            let enabled = g
                .get_setting("update.auto_check")
                .ok()
                .flatten()
                .is_some_and(|v| v == "true" || v == "1");
            if !enabled {
                return None;
            }
            let last_ts = g
                .get_setting("update.last_check_ts")
                .ok()
                .flatten()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            if now_unix_secs().saturating_sub(last_ts) < wispseek::updater::AUTO_CHECK_INTERVAL_SECS
            {
                return None;
            }
            let source_pref = wispseek::updater::UpdateSourcePref::parse(
                g.get_setting("update.source").ok().flatten().as_deref(),
            );
            Some((
                st.hwnd_main as usize,
                Arc::clone(&st.update_check_slot),
                source_pref,
            ))
        });

        let Some((main_raw, slot, source_pref)) = should_run else {
            return;
        };

        let exe_dir = current_exe_dir();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_secs(4));
            let res = wispseek::updater::check_for_update_with_source(
                env!("CARGO_PKG_VERSION"),
                &exe_dir,
                source_pref,
            );
            if let Ok(mut g) = slot.lock() {
                *g = Some((false, res));
            }
            PostMessageW(main_raw as HWND, WM_UPDATE_CHECK_DONE, 0, 0);
        });
    }

    unsafe fn trigger_update_check(interactive: bool) {
        // If we already know an update is available and the user clicked manually,
        // open the update dialog immediately without waiting for another network roundtrip.
        let cached = STATE.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            let upd = st.available_update.clone()?;
            Some((st.hwnd_main, upd, st.dark_mode, st.lang.is_en(), st.dpi))
        });
        if interactive {
            if let Some((owner, upd, dark, en, dpi)) = cached {
                crate::update_ui::show_update_dialog(
                    owner,
                    upd,
                    env!("CARGO_PKG_VERSION"),
                    current_exe_dir(),
                    dark,
                    en,
                    dpi,
                );
                return;
            }
        }

        let launch = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            if st.update_checking {
                return None;
            }
            st.update_checking = true;
            let source_pref = wispseek::updater::UpdateSourcePref::parse(
                st.store
                    .lock()
                    .ok()
                    .and_then(|g| g.get_setting("update.source").ok().flatten())
                    .as_deref(),
            );
            Some((
                st.hwnd_main as usize,
                Arc::clone(&st.update_check_slot),
                st.lang.is_en(),
                source_pref,
            ))
        });

        let Some((main_raw, slot, en, source_pref)) = launch else {
            return;
        };

        if interactive {
            set_status_override(Some(if en {
                "Checking domestic mirror / GitHub for updates...".to_string()
            } else {
                "正在通过国内镜像 / GitHub 检查更新...".to_string()
            }));
        }

        let exe_dir = current_exe_dir();
        thread::spawn(move || {
            let res = wispseek::updater::check_for_update_with_source(
                env!("CARGO_PKG_VERSION"),
                &exe_dir,
                source_pref,
            );
            if let Ok(mut g) = slot.lock() {
                *g = Some((interactive, res));
            }
            PostMessageW(main_raw as HWND, WM_UPDATE_CHECK_DONE, 0, 0);
        });
    }

    unsafe fn handle_update_check_done(hwnd: HWND) {
        let payload = STATE.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut()?;
            st.update_checking = false;
            let item = st.update_check_slot.lock().ok()?.take()?;
            if let Ok(mut g) = st.store.lock() {
                let _ = g.set_setting("update.last_check_ts", &now_unix_secs().to_string());
            }
            let skipped = st
                .store
                .lock()
                .ok()
                .and_then(|g| g.get_setting("update.skipped_version").ok().flatten());
            Some((item, st.dark_mode, st.lang.is_en(), st.dpi, skipped))
        });

        let Some(((interactive, outcome), dark, en, dpi, skipped)) = payload else {
            return;
        };

        if interactive {
            set_status_override(None);
        }

        match outcome {
            Ok(wispseek::updater::UpdateCheckOutcome::UpdateAvailable(info)) => {
                if !interactive && skipped.as_deref() == Some(info.version.as_str()) {
                    return;
                }
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.available_update = Some(info.clone());
                    }
                });
                InvalidateRect(hwnd, null(), 0);
                if interactive {
                    crate::update_ui::show_update_dialog(
                        hwnd,
                        info,
                        env!("CARGO_PKG_VERSION"),
                        current_exe_dir(),
                        dark,
                        en,
                        dpi,
                    );
                }
            }
            Ok(wispseek::updater::UpdateCheckOutcome::UpToDate { current, .. }) => {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.available_update = None;
                    }
                });
                InvalidateRect(hwnd, null(), 0);
                if interactive {
                    let title = if en {
                        "WispSeek Up to Date"
                    } else {
                        "检查更新"
                    };
                    let body = if en {
                        format!("You are already running the latest version: WispSeek v{current}.")
                    } else {
                        format!("当前已是最新版本：WispSeek 轻觅 v{current}。")
                    };
                    MessageBoxW(
                        hwnd,
                        to_wide(&body).as_ptr(),
                        to_wide(title).as_ptr(),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            Err(err) => {
                if interactive {
                    let title = if en {
                        "Update Check Failed"
                    } else {
                        "检查更新失败"
                    };
                    let body = if en {
                        format!("{err}\n\nOpen the GitHub Releases page in your browser instead?")
                    } else {
                        format!("{err}\n\n是否直接在浏览器中打开 GitHub Releases 页面手动查看？")
                    };
                    let ans = MessageBoxW(
                        hwnd,
                        to_wide(&body).as_ptr(),
                        to_wide(title).as_ptr(),
                        MB_YESNO | MB_ICONWARNING,
                    );
                    if ans == IDYES {
                        crate::update_ui::open_url_in_browser(wispseek::updater::RELEASES_PAGE_URL);
                    }
                }
            }
        }
    }

    unsafe fn show_tray_menu(hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let (en, paused) = STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| (s.lang.is_en(), s.paused))
                .unwrap_or((false, false))
        });
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_SHOW,
            to_wide(if en {
                "Show WispSeek (Alt+Q)"
            } else {
                "显示搜索窗口 (Alt+Q)"
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_SETTINGS,
            to_wide(if en {
                "Folders & settings..."
            } else {
                "索引目录与设置..."
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_PAUSE,
            to_wide(match (en, paused) {
                (true, true) => "Resume monitoring",
                (true, false) => "Pause monitoring",
                (false, true) => "恢复实时监控",
                (false, false) => "暂停实时监控",
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_RESCAN,
            to_wide(if en {
                "Refresh index now"
            } else {
                "立即增量更新"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_CHECK_UPDATE,
            to_wide(if en {
                "Check for updates..."
            } else {
                "检查更新..."
            })
            .as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            ID_TRAY_EXIT,
            to_wide(if en {
                "Quit WispSeek"
            } else {
                "退出 WispSeek"
            })
            .as_ptr(),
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

    // -------------------------------------------------------------------------
    // Main Window Procedure
    // -------------------------------------------------------------------------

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
                    draw_modern_button(dis, false);
                }
                1
            }
            WM_ERASEBKGND => {
                // Double-buffered WM_PAINT draws the entire client canvas cleanly.
                1
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let ctrl = lparam as HWND;
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        let st = b.as_ref()?;
                        let pal = palette(st.dark_mode);
                        if ctrl == st.hwnd_search && !st.search_focused {
                            Some((pal.ink_primary, pal.search_bg, st.brushes.search_rest))
                        } else {
                            Some((
                                pal.ink_primary,
                                pal.surface_elevated,
                                st.brushes.surface_elevated,
                            ))
                        }
                    })
                });
                if let Some((fg, bg, brush)) = info {
                    let hdc = wparam as HDC;
                    SetTextColor(hdc, fg);
                    SetBkColor(hdc, bg);
                    brush as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_CTLCOLORSTATIC => {
                let ctrl = lparam as HWND;
                let info = STATE.with(|c| {
                    c.try_borrow().ok().and_then(|b| {
                        let st = b.as_ref()?;
                        let pal = palette(st.dark_mode);
                        if ctrl == st.hwnd_thumb {
                            Some((pal.ink_primary, pal.thumb_mat, st.brushes.chrome))
                        } else {
                            Some((pal.ink_secondary, pal.chrome_bg, st.brushes.chrome))
                        }
                    })
                });
                if let Some((fg, bg, brush)) = info {
                    let hdc = wparam as HDC;
                    SetTextColor(hdc, fg);
                    SetBkColor(hdc, bg);
                    brush as LRESULT
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                paint_main_window(hwnd, hdc);
                EndPaint(hwnd, &ps);
                0
            }
            WM_SETCURSOR => {
                let cursor_kind = STATE.with(|c| {
                    let Ok(b) = c.try_borrow() else {
                        return 0u8;
                    };
                    let Some(st) = b.as_ref() else {
                        return 0u8;
                    };
                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    ScreenToClient(hwnd, &mut pt);
                    if st.available_update.is_some() {
                        let pr = st.rc_update_pill.get();
                        if pr.right > pr.left
                            && pt.x >= pr.left
                            && pt.x <= pr.right
                            && pt.y >= pr.top
                            && pt.y <= pr.bottom
                        {
                            return 3u8; // Clickable update badge -> IDC_HAND
                        }
                    }
                    if st.rc_facet_bar.bottom > st.rc_facet_bar.top
                        && crate::facets::hit_test_facet(&st.facet_chips.borrow(), pt.x, pt.y)
                            .is_some()
                    {
                        return 3u8; // Clickable facet chip -> IDC_HAND
                    }
                    if st.hits.is_empty() {
                        return 0u8;
                    }
                    if st.splitter_x > 0
                        && (st.rc_filter_rail.bottom..=st.footer_y).contains(&pt.y)
                        && (st.splitter_x - 3..=st.splitter_x + 10).contains(&pt.x)
                    {
                        1u8 // Vertical splitter -> IDC_SIZEWE
                    } else if st.splitter_y > 0
                        && (st.splitter_y - 3..=st.splitter_y + 10).contains(&pt.y)
                    {
                        2u8 // Horizontal splitter -> IDC_SIZENS
                    } else {
                        0u8
                    }
                });
                if cursor_kind == 1 {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
                    1
                } else if cursor_kind == 2 {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZENS));
                    1
                } else if cursor_kind == 3 {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    1
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let hit_update_pill = STATE.with(|c| {
                    let b = c.borrow();
                    let Some(st) = b.as_ref() else {
                        return false;
                    };
                    if st.available_update.is_none() {
                        return false;
                    }
                    let pr = st.rc_update_pill.get();
                    pr.right > pr.left
                        && x >= pr.left
                        && x <= pr.right
                        && y >= pr.top
                        && y <= pr.bottom
                });
                if hit_update_pill {
                    trigger_update_check(true);
                    return 0;
                }
                let clicked_facet = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    if st.rc_facet_bar.bottom <= st.rc_facet_bar.top {
                        return None;
                    }
                    let idx = crate::facets::hit_test_facet(&st.facet_chips.borrow(), x, y)?;
                    let kind = st.facet_chips.borrow().get(idx)?.kind.clone();
                    match kind {
                        crate::facets::FacetKind::ClearAll => {
                            st.facet_ext = None;
                            st.facet_dir = None;
                        }
                        crate::facets::FacetKind::Ext(ext) => {
                            if st
                                .facet_ext
                                .as_deref()
                                .is_some_and(|e| e.eq_ignore_ascii_case(&ext))
                            {
                                st.facet_ext = None;
                            } else {
                                st.facet_ext = Some(ext);
                            }
                        }
                        crate::facets::FacetKind::Dir(dir) => {
                            if st
                                .facet_dir
                                .as_deref()
                                .is_some_and(|d| d.eq_ignore_ascii_case(&dir))
                            {
                                st.facet_dir = None;
                            } else {
                                st.facet_dir = Some(dir);
                            }
                        }
                    }
                    Some(())
                });
                if clicked_facet.is_some() {
                    perform_search();
                    return 0;
                }
                let hit_split = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return false;
                    };
                    if st.hits.is_empty() {
                        return false;
                    }
                    let on_v = st.splitter_x > 0
                        && (st.rc_filter_rail.bottom..=st.footer_y).contains(&y)
                        && (st.splitter_x - 3..=st.splitter_x + 10).contains(&x);
                    let on_h =
                        st.splitter_y > 0 && (st.splitter_y - 3..=st.splitter_y + 10).contains(&y);
                    if on_v || on_h {
                        st.dragging_splitter = true;
                        true
                    } else {
                        false
                    }
                });
                if hit_split {
                    SetCapture(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let (updated, hover_changed) = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return (false, false);
                    };
                    if st.dragging_splitter {
                        let mut rc: RECT = zeroed();
                        GetClientRect(hwnd, &mut rc);
                        if st.splitter_x > 0 {
                            let w = rc.right.max(400);
                            st.split_x_pct = ((x * 100) / w).clamp(24, 58);
                        } else {
                            let list_top = st.rc_filter_rail.bottom;
                            let body_h = (st.footer_y - list_top - dip(88, st.dpi)).max(160);
                            st.splitter_pct = (((y - list_top) * 100) / body_h).clamp(22, 74);
                        }
                        return (true, false);
                    }
                    let over_split = if st.hits.is_empty() {
                        false
                    } else if st.splitter_x > 0 {
                        (st.rc_filter_rail.bottom..=st.footer_y).contains(&y)
                            && (st.splitter_x - 3..=st.splitter_x + 10).contains(&x)
                    } else {
                        st.splitter_y > 0 && (st.splitter_y - 3..=st.splitter_y + 10).contains(&y)
                    };
                    let new_facet_hov = if st.rc_facet_bar.bottom > st.rc_facet_bar.top {
                        crate::facets::hit_test_facet(&st.facet_chips.borrow(), x, y)
                    } else {
                        None
                    };
                    let hc =
                        st.splitter_hovered != over_split || st.hovered_facet_idx != new_facet_hov;
                    st.splitter_hovered = over_split;
                    st.hovered_facet_idx = new_facet_hov;
                    (false, hc)
                });
                if updated {
                    layout_controls(hwnd);
                    0
                } else if hover_changed {
                    InvalidateRect(hwnd, null(), 0);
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
                    InvalidateRect(hwnd, null(), 0);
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
                    let ql_snap = STATE.with(|c| {
                        let b = c.borrow();
                        let st = b.as_ref()?;
                        Some((
                            st.quick_launcher_mode,
                            Arc::clone(&st.store),
                            st.dark_mode,
                            st.lang.is_en(),
                            st.dpi,
                        ))
                    });
                    if let Some((true, store, dark, en, dpi)) = ql_snap {
                        crate::launcher::toggle(hwnd, store, dark, en, dpi);
                    } else {
                        toggle_main_window(hwnd);
                    }
                }
                0
            }
            crate::launcher::WM_QL_EXPAND_WORKBENCH => {
                if let Some(act) = crate::launcher::take_pending_action() {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                    let hs = STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd_search));
                    if let Some(h_search) = hs {
                        if !act.query.is_empty() {
                            set_window_text(h_search, &act.query);
                            let u16_len = act.query.encode_utf16().count();
                            SendMessageW(h_search, EM_SETSEL, u16_len, u16_len as isize);
                        }
                        SetFocus(h_search);
                    }
                    if !act.path.is_empty() {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.pending_focus_path = Some(act.path.clone());
                            }
                        });
                    }
                    perform_search();
                }
                0
            }
            crate::launcher::WM_QL_OPEN_PATH => {
                if let Some(act) = crate::launcher::take_pending_action() {
                    open_path_safely(&act.path, act.reveal_in_explorer);
                }
                0
            }
            WM_VEC_BUILD_DONE => {
                let msg = STATE.with(|c| {
                    c.borrow()
                        .as_ref()
                        .and_then(|s| s.vec_build_msg.lock().ok().map(|g| g.clone()))
                        .unwrap_or_default()
                });
                if !msg.is_empty() {
                    set_status_override(Some(msg));
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_UPDATE_CHECK_DONE => {
                handle_update_check_done(hwnd);
                0
            }
            crate::update_ui::WM_UPD_SKIP_VERSION => {
                if let Some(ver) = crate::update_ui::take_skipped_version() {
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            if let Ok(mut g) = st.store.lock() {
                                let _ = g.set_setting("update.skipped_version", &ver);
                            }
                            st.available_update = None;
                        }
                    });
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            crate::update_ui::WM_UPD_QUIT_FOR_APPLY => {
                save_window_layout(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_SEMANTIC_READY => {
                let applied = STATE.with(|c| {
                    let mut b = c.borrow_mut();
                    let st = b.as_mut()?;
                    let (gen_id, fused, added) = st.semantic_pending.lock().ok()?.take()?;
                    if gen_id != st.search_gen || fused.is_empty() {
                        return None;
                    }
                    let was_empty = st.hits.is_empty();
                    st.hits = fused;
                    st.total_hits = st.total_hits.saturating_add(added).max(st.hits.len());
                    Some((st.hwnd_list, st.hits.len(), was_empty))
                });
                if let Some((hl, cnt, was_empty)) = applied {
                    SendMessageW(hl, LVM_SETITEMCOUNT, cnt, 0);
                    if was_empty && cnt > 0 {
                        show_preview_for_index(0);
                    }
                    InvalidateRect(hl, null(), 1);
                    InvalidateRect(hwnd, null(), 0);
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
            WM_POWERBROADCAST_VAL => {
                if wparam == PBT_APMRESUMEAUTOMATIC_VAL || wparam == PBT_APMRESUMESUSPEND_VAL {
                    // Wait 5s after system wake for drives/network shares to settle, then
                    // restart directory watchers and reconcile any offline changes quietly.
                    SetTimer(hwnd, TIMER_WAKE_RECONCILE, 5_000, None);
                }
                1
            }
            WM_TIMER => {
                if wparam == TIMER_DEBOUNCE {
                    KillTimer(hwnd, TIMER_DEBOUNCE);
                    perform_search();
                } else if wparam == TIMER_WAKE_RECONCILE {
                    KillTimer(hwnd, TIMER_WAKE_RECONCILE);
                    restart_watcher_async();
                    let should_scan = STATE.with(|cell| {
                        cell.borrow().as_ref().is_some_and(|st| {
                            !st.scanning
                                && !st.paused
                                && st
                                    .store
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.roots().ok())
                                    .is_some_and(|r| !r.is_empty())
                        })
                    });
                    if should_scan {
                        trigger_background_scan();
                    }
                }
                0
            }
            WM_PREVIEW_READY => {
                handle_preview_ready();
                0
            }
            WM_SEARCH_READY => {
                handle_search_ready();
                0
            }
            WM_SNIPPET_READY => {
                handle_snippet_ready();
                0
            }
            WM_LOAD_MORE_HITS => {
                load_more_hits();
                0
            }
            WM_LOAD_MORE_READY => {
                handle_load_more_ready();
                0
            }
            WM_HYDRATE_VISIBLE => {
                handle_hydrate_visible();
                0
            }
            WM_SCAN_PROGRESS => {
                let prog = STATE.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .and_then(|st| st.scan_progress_msg.lock().ok().map(|m| m.clone()))
                        .filter(|s| !s.is_empty())
                });
                if prog.is_some() {
                    set_status_override(prog);
                }
                0
            }
            WM_SCAN_DONE => {
                let done_msg = STATE.with(|cell| {
                    let mut b = cell.borrow_mut();
                    let st = b.as_mut()?;
                    st.scanning = false;
                    set_window_text(
                        st.hwnd_btn_rescan,
                        if st.lang.is_en() {
                            "Refresh"
                        } else {
                            "更新索引"
                        },
                    );
                    InvalidateRect(st.hwnd_btn_rescan, null(), 0);
                    st.last_scan_msg
                        .lock()
                        .ok()
                        .map(|m| m.clone())
                        .filter(|s| !s.is_empty())
                });
                refresh_index_counts();
                let had_active = STATE.with(|c| {
                    c.borrow()
                        .as_ref()
                        .is_some_and(|s| !s.active_query.trim().is_empty())
                });
                if had_active {
                    perform_search();
                }
                if done_msg.is_some() {
                    set_status_override(done_msg);
                }
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;

                if (ID_DATE_MENU_BASE..ID_DATE_MENU_BASE + 5).contains(&id) {
                    let idx = id - ID_DATE_MENU_BASE;
                    let info = STATE.with(|c| {
                        let mut b = c.borrow_mut();
                        let st = b.as_mut()?;
                        st.date_idx = idx;
                        Some((st.hwnd_btn_date, st.lang.is_en()))
                    });
                    if let Some((hb, en)) = info {
                        set_window_text(hb, date_labels(en)[idx]);
                        InvalidateRect(hb, null(), 0);
                    }
                    perform_search();
                    return 0;
                }
                if (ID_SORT_MENU_BASE..ID_SORT_MENU_BASE + 4).contains(&id) {
                    let idx = id - ID_SORT_MENU_BASE;
                    let info = STATE.with(|c| {
                        let mut b = c.borrow_mut();
                        let st = b.as_mut()?;
                        st.sort_idx = idx;
                        Some((st.hwnd_btn_sort, st.hwnd_header, st.lang.is_en()))
                    });
                    if let Some((hb, hh, en)) = info {
                        set_window_text(hb, sort_labels(en)[idx]);
                        InvalidateRect(hb, null(), 0);
                        if !hh.is_null() {
                            InvalidateRect(hh, null(), 0);
                        }
                    }
                    perform_search();
                    return 0;
                }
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
                if (ID_MATCH_MENU_BASE..ID_MATCH_MENU_BASE + 32).contains(&id) {
                    jump_to_match_index(id - ID_MATCH_MENU_BASE);
                    return 0;
                }
                if (ID_VIEW_BASE..ID_VIEW_BASE + 25).contains(&id) {
                    apply_saved_view(id - ID_VIEW_BASE);
                    return 0;
                }

                match id {
                    ID_SEARCH_EDIT if code == EN_CHANGE as usize => {
                        let q_now = STATE
                            .with(|c| c.borrow().as_ref().map(|s| get_window_text(s.hwnd_search)))
                            .unwrap_or_default();
                        if q_now.trim().is_empty() {
                            clear_search_results();
                        } else {
                            layout_controls(hwnd);
                            InvalidateRect(hwnd, null(), 0);
                        }
                    }
                    ID_BTN_SEARCH => {
                        perform_search();
                    }
                    ID_PREVIEW_FIND_EDIT if code == EN_CHANGE as usize => {
                        let q_in = STATE.with(|c| {
                            let mut b = c.borrow_mut();
                            let st = b.as_mut()?;
                            st.preview_find_query = get_window_text(st.hwnd_pfind_edit);
                            Some(st.preview_find_layout.bar_rc)
                        });
                        if let Some(rc_bar) = q_in {
                            render_current_preview_mode();
                            InvalidateRect(hwnd, &rc_bar, 0);
                        }
                    }
                    ID_BTN_PREVIEW_FIND_TOGGLE => {
                        let is_open = STATE.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| s.preview_find_open)
                                .unwrap_or(false)
                        });
                        if is_open {
                            close_preview_find_bar();
                        } else {
                            open_preview_find_bar();
                        }
                    }
                    ID_BTN_PFIND_PREV => jump_preview_match(false),
                    ID_BTN_PFIND_NEXT => jump_preview_match(true),
                    ID_BTN_PFIND_CLOSE => close_preview_find_bar(),
                    ID_BTN_EMPTY_QUICK_START => trigger_quick_start_onboarding(hwnd),
                    ID_BTN_CLEAR => {
                        let hs = STATE.with(|c| c.borrow().as_ref().map(|s| s.hwnd_search));
                        if let Some(h) = hs {
                            set_window_text(h, "");
                            SetFocus(h);
                        }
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
                            InvalidateRect(h, null(), 0);
                        }
                        perform_search();
                    }
                    ID_CHK_REGEX => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.opt_regex = !st.opt_regex;
                            }
                        });
                        perform_search();
                    }
                    ID_CHK_SEMANTIC => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.opt_semantic = !st.opt_semantic;
                            }
                        });
                        perform_search();
                    }
                    ID_BTN_DATE_MENU => show_date_menu(hwnd),
                    ID_BTN_SORT_MENU => show_sort_menu(hwnd),
                    ID_BTN_LAYOUT => toggle_split_layout(hwnd),
                    ID_BTN_MORE => show_more_menu(hwnd),
                    ID_BTN_OPEN_FILE => open_selected_hit(false),
                    ID_BTN_DOC_DIFF | ID_CTX_DIFF_SELECTED => open_diff_for_current_selection(hwnd),
                    ID_BTN_DOC_DIFF_TOOL => open_diff_empty_workbench(hwnd),
                    ID_CTX_DIFF_SUGGESTED => open_diff_with_suggested(hwnd),
                    ID_CTX_DIFF_PICK => open_diff_pick_second(hwnd),
                    ID_BTN_MODE_FULL => switch_preview_mode(PreviewMode::FullText),
                    ID_BTN_MODE_MATCHES => switch_preview_mode(PreviewMode::MatchesSummary),
                    ID_BTN_MODE_VISUAL => switch_preview_mode(PreviewMode::VisualPage),
                    ID_BTN_PAGE_PREV => step_pdf_page(-1),
                    ID_BTN_PAGE_NEXT => step_pdf_page(1),
                    ID_TAB_ALL..=ID_TAB_ARCHIVE => select_category_tab(id - ID_TAB_ALL),
                    ID_BTN_HISTORY => show_history_menu(hwnd),
                    ID_BTN_SYNTAX => show_syntax_menu(hwnd),
                    ID_BTN_COPY_ALL => copy_preview_all_to_clipboard(hwnd),
                    ID_BTN_VIEWS => show_views_menu(hwnd),
                    ID_VIEW_ADD => save_current_view(),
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
                    ID_BTN_CHECK_UPDATE | ID_TRAY_CHECK_UPDATE => {
                        ShowWindow(hwnd, SW_RESTORE);
                        trigger_update_check(true);
                    }
                    ID_BTN_EXPORT_CSV => export_hits_to_csv(hwnd),
                    ID_BTN_MATCH_LIST => show_match_list_menu(hwnd),
                    ID_BTN_PREV_MATCH => jump_preview_match(false),
                    ID_BTN_NEXT_MATCH => jump_preview_match(true),
                    ID_BTN_SETTINGS | ID_BTN_EMPTY_ADD_ROOT | ID_TRAY_SETTINGS => {
                        ShowWindow(hwnd, SW_RESTORE);
                        open_settings_window(hwnd);
                    }
                    ID_BTN_RESCAN | ID_TRAY_RESCAN => trigger_background_scan(),
                    ID_BTN_PAUSE | ID_TRAY_PAUSE => toggle_pause(),
                    ID_BTN_OPEN_DIR | ID_CTX_OPEN_DIR => open_selected_hit(true),
                    ID_CTX_OPEN_FILE => open_selected_hit(false),
                    ID_CTX_OPEN_VSCODE => open_selected_in_vscode(),
                    ID_CTX_COPY_FILE => copy_selected_files_hdrop(hwnd),
                    ID_CTX_COPY_MD_CITE => copy_selected_as_markdown_citation(hwnd),
                    ID_CTX_COPY_FOR_AI => copy_selected_for_ai(hwnd),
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
                    if hdr.code == NM_CUSTOMDRAW {
                        let lvcd = &*(lparam as *const NMLVCUSTOMDRAW);
                        return draw_listview_row(lvcd);
                    } else if hdr.code == LVN_GETDISPINFOW {
                        let disp = &mut *(lparam as *mut NMLVDISPINFOW);
                        fill_virtual_list_cell(&mut disp.item);
                        return 0;
                    } else if hdr.code == LVN_ITEMCHANGED {
                        let lv = &*(lparam as *const NMLISTVIEW);
                        if (lv.uNewState & LVIS_SELECTED) != 0 && lv.iItem >= 0 {
                            show_preview_for_index(lv.iItem as usize);
                        }
                        return 0;
                    } else if hdr.code == LVN_COLUMNCLICK {
                        let lv = &*(lparam as *const NMLISTVIEW);
                        let sort_idx = match lv.iSubItem {
                            0 | 4 => 3usize,
                            2 => 2usize,
                            3 => 1usize,
                            _ => 0usize,
                        };
                        let info = STATE.with(|c| {
                            let mut b = c.borrow_mut();
                            let st = b.as_mut()?;
                            st.sort_idx = sort_idx;
                            Some((st.hwnd_btn_sort, st.hwnd_header, st.lang.is_en()))
                        });
                        if let Some((hb, hh, en)) = info {
                            set_window_text(hb, sort_labels(en)[sort_idx]);
                            InvalidateRect(hb, null(), 0);
                            if !hh.is_null() {
                                InvalidateRect(hh, null(), 0);
                            }
                        }
                        perform_search();
                        return 0;
                    } else if hdr.code == LVN_BEGINDRAG_CODE {
                        let lv = &*(lparam as *const NMLISTVIEW);
                        let drag_paths = STATE.with(|c| {
                            let b = c.borrow();
                            let Some(st) = b.as_ref() else {
                                return Vec::new();
                            };
                            let mut idxs = selected_hit_indices(st.hwnd_list);
                            if lv.iItem >= 0 && !idxs.contains(&(lv.iItem as usize)) {
                                idxs = vec![lv.iItem as usize];
                            }
                            idxs.into_iter()
                                .filter_map(|i| st.hits.get(i).map(|h| h.path.clone()))
                                .collect::<Vec<_>>()
                        });
                        if !drag_paths.is_empty() {
                            start_file_drag(hwnd, &drag_paths);
                        }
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
                trim_idle_memory();
                0
            }
            WM_DESTROY => {
                crate::launcher::destroy();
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
