//! Anti-aliased GDI+ flat-API vector drawing and double-buffered GDI helpers.
//!
//! Dynamically binds to built-in Windows `gdiplus.dll` (zero external dependencies)
//! to render smooth rounded rectangles, crisp geometric icons, status dots, and
//! micro badges without jagged Win32 GDI corners.

#![allow(clippy::too_many_arguments)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, FillRect, LineTo, MoveToEx, Rectangle, RoundRect, SelectObject, HBITMAP, HDC,
    HGDIOBJ, PS_SOLID, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::theme::colorref_to_argb;

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *const c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

type FnStartup =
    unsafe extern "system" fn(*mut usize, *const GdiplusStartupInput, *mut c_void) -> i32;
type FnShutdown = unsafe extern "system" fn(usize);
type FnCreateFromHdc = unsafe extern "system" fn(HDC, *mut *mut c_void) -> i32;
type FnDeleteGraphics = unsafe extern "system" fn(*mut c_void) -> i32;
type FnSetSmoothing = unsafe extern "system" fn(*mut c_void, i32) -> i32;
type FnCreateSolidFill = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
type FnDeleteBrush = unsafe extern "system" fn(*mut c_void) -> i32;
type FnCreatePen1 = unsafe extern "system" fn(u32, f32, i32, *mut *mut c_void) -> i32;
type FnSetPenCap = unsafe extern "system" fn(*mut c_void, i32, i32, i32) -> i32;
type FnDeletePen = unsafe extern "system" fn(*mut c_void) -> i32;
type FnCreatePath = unsafe extern "system" fn(i32, *mut *mut c_void) -> i32;
type FnAddPathArc = unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32, f32, f32) -> i32;
type FnClosePathFigure = unsafe extern "system" fn(*mut c_void) -> i32;
type FnDeletePath = unsafe extern "system" fn(*mut c_void) -> i32;
type FnFillPath = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
type FnDrawPath = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
type FnDrawLine = unsafe extern "system" fn(*mut c_void, *mut c_void, f32, f32, f32, f32) -> i32;
type FnDrawEllipse = unsafe extern "system" fn(*mut c_void, *mut c_void, f32, f32, f32, f32) -> i32;
type FnFillEllipse = unsafe extern "system" fn(*mut c_void, *mut c_void, f32, f32, f32, f32) -> i32;

const SMOOTHING_MODE_ANTIALIAS: i32 = 4;
const UNIT_PIXEL: i32 = 2;
const LINE_CAP_ROUND: i32 = 2;

/// Cached GDI+ flat-API function table for smooth vector UI rendering.
pub struct Gdip {
    pub module: HMODULE,
    token: usize,
    shutdown: FnShutdown,
    create_from_hdc: FnCreateFromHdc,
    delete_graphics: FnDeleteGraphics,
    set_smoothing: FnSetSmoothing,
    create_solid_fill: FnCreateSolidFill,
    delete_brush: FnDeleteBrush,
    create_pen1: FnCreatePen1,
    set_pen_cap: Option<FnSetPenCap>,
    delete_pen: FnDeletePen,
    create_path: FnCreatePath,
    add_path_arc: FnAddPathArc,
    close_path_figure: FnClosePathFigure,
    delete_path: FnDeletePath,
    fill_path: FnFillPath,
    draw_path: FnDrawPath,
    draw_line: FnDrawLine,
    draw_ellipse: FnDrawEllipse,
    fill_ellipse: FnFillEllipse,
}

impl Gdip {
    pub unsafe fn init() -> Option<Self> {
        let wide: Vec<u16> = "gdiplus.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return None;
        }
        type FarProc = unsafe extern "system" fn() -> isize;
        macro_rules! sym {
            ($name:literal, $ty:ty) => {
                match GetProcAddress(module, concat!($name, "\0").as_ptr()) {
                    Some(p) => std::mem::transmute::<FarProc, $ty>(p),
                    None => {
                        FreeLibrary(module);
                        return None;
                    }
                }
            };
        }
        let startup: FnStartup = sym!("GdiplusStartup", FnStartup);
        let shutdown: FnShutdown = sym!("GdiplusShutdown", FnShutdown);
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0usize;
        if startup(&mut token, &input, null_mut()) != 0 || token == 0 {
            FreeLibrary(module);
            return None;
        }

        let set_pen_cap = GetProcAddress(module, c"GdipSetPenLineCap197819".as_ptr().cast())
            .map(|p| std::mem::transmute::<FarProc, FnSetPenCap>(p));

        Some(Self {
            module,
            token,
            shutdown,
            create_from_hdc: sym!("GdipCreateFromHDC", FnCreateFromHdc),
            delete_graphics: sym!("GdipDeleteGraphics", FnDeleteGraphics),
            set_smoothing: sym!("GdipSetSmoothingMode", FnSetSmoothing),
            create_solid_fill: sym!("GdipCreateSolidFill", FnCreateSolidFill),
            delete_brush: sym!("GdipDeleteBrush", FnDeleteBrush),
            create_pen1: sym!("GdipCreatePen1", FnCreatePen1),
            set_pen_cap,
            delete_pen: sym!("GdipDeletePen", FnDeletePen),
            create_path: sym!("GdipCreatePath", FnCreatePath),
            add_path_arc: sym!("GdipAddPathArc", FnAddPathArc),
            close_path_figure: sym!("GdipClosePathFigure", FnClosePathFigure),
            delete_path: sym!("GdipDeletePath", FnDeletePath),
            fill_path: sym!("GdipFillPath", FnFillPath),
            draw_path: sym!("GdipDrawPath", FnDrawPath),
            draw_line: sym!("GdipDrawLine", FnDrawLine),
            draw_ellipse: sym!("GdipDrawEllipse", FnDrawEllipse),
            fill_ellipse: sym!("GdipFillEllipse", FnFillEllipse),
        })
    }

    unsafe fn with_graphics<F: FnOnce(*mut c_void)>(&self, hdc: HDC, f: F) {
        let mut g: *mut c_void = null_mut();
        if (self.create_from_hdc)(hdc, &mut g) == 0 && !g.is_null() {
            let _ = (self.set_smoothing)(g, SMOOTHING_MODE_ANTIALIAS);
            f(g);
            let _ = (self.delete_graphics)(g);
        }
    }

    unsafe fn build_round_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut c_void {
        let mut path: *mut c_void = null_mut();
        if (self.create_path)(0, &mut path) != 0 || path.is_null() {
            return null_mut();
        }
        let r = r.min(w * 0.5).min(h * 0.5).max(0.5);
        let d = r * 2.0;
        let _ = (self.add_path_arc)(path, x, y, d, d, 180.0, 90.0);
        let _ = (self.add_path_arc)(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = (self.add_path_arc)(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = (self.add_path_arc)(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = (self.close_path_figure)(path);
        path
    }

    /// Fills and optionally strokes an anti-aliased rounded rectangle.
    pub unsafe fn round_rect(
        &self,
        hdc: HDC,
        rc: &RECT,
        radius: f32,
        fill_clr: Option<u32>,
        stroke: Option<(u32, f32)>,
    ) {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        self.with_graphics(hdc, |g| {
            let inset = stroke.map(|(_, sw)| sw * 0.5).unwrap_or(0.0);
            let path = self.build_round_path(
                rc.left as f32 + inset,
                rc.top as f32 + inset,
                (w - inset * 2.0 - 0.5).max(1.0),
                (h - inset * 2.0 - 0.5).max(1.0),
                radius,
            );
            if path.is_null() {
                return;
            }
            if let Some(fill) = fill_clr {
                let mut brush: *mut c_void = null_mut();
                if (self.create_solid_fill)(colorref_to_argb(fill, 255), &mut brush) == 0
                    && !brush.is_null()
                {
                    let _ = (self.fill_path)(g, brush, path);
                    let _ = (self.delete_brush)(brush);
                }
            }
            if let Some((stroke_clr, width)) = stroke {
                let mut pen: *mut c_void = null_mut();
                if (self.create_pen1)(
                    colorref_to_argb(stroke_clr, 255),
                    width,
                    UNIT_PIXEL,
                    &mut pen,
                ) == 0
                    && !pen.is_null()
                {
                    let _ = (self.draw_path)(g, pen, path);
                    let _ = (self.delete_pen)(pen);
                }
            }
            let _ = (self.delete_path)(path);
        });
    }

    /// Fills and optionally strokes an anti-aliased rounded rectangle with explicit alpha (0..=255),
    /// used for subtle macOS drop shadows and translucent halos.
    pub unsafe fn round_rect_alpha(
        &self,
        hdc: HDC,
        rc: &RECT,
        radius: f32,
        fill_clr: Option<(u32, u8)>,
        stroke: Option<(u32, u8, f32)>,
    ) {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        self.with_graphics(hdc, |g| {
            let inset = stroke.map(|(_, _, sw)| sw * 0.5).unwrap_or(0.0);
            let path = self.build_round_path(
                rc.left as f32 + inset,
                rc.top as f32 + inset,
                (w - inset * 2.0 - 0.5).max(1.0),
                (h - inset * 2.0 - 0.5).max(1.0),
                radius,
            );
            if path.is_null() {
                return;
            }
            if let Some((fill, alpha)) = fill_clr {
                let mut brush: *mut c_void = null_mut();
                if (self.create_solid_fill)(colorref_to_argb(fill, alpha), &mut brush) == 0
                    && !brush.is_null()
                {
                    let _ = (self.fill_path)(g, brush, path);
                    let _ = (self.delete_brush)(brush);
                }
            }
            if let Some((stroke_clr, alpha, width)) = stroke {
                let mut pen: *mut c_void = null_mut();
                if (self.create_pen1)(
                    colorref_to_argb(stroke_clr, alpha),
                    width,
                    UNIT_PIXEL,
                    &mut pen,
                ) == 0
                    && !pen.is_null()
                {
                    let _ = (self.draw_path)(g, pen, path);
                    let _ = (self.delete_pen)(pen);
                }
            }
            let _ = (self.delete_path)(path);
        });
    }

    unsafe fn make_round_pen(&self, clr: u32, width: f32) -> *mut c_void {
        let mut pen: *mut c_void = null_mut();
        if (self.create_pen1)(colorref_to_argb(clr, 255), width, UNIT_PIXEL, &mut pen) == 0
            && !pen.is_null()
        {
            if let Some(cap) = self.set_pen_cap {
                let _ = cap(pen, LINE_CAP_ROUND, LINE_CAP_ROUND, 0);
            }
            pen
        } else {
            null_mut()
        }
    }

    /// Draws a crisp optical search loupe icon centered at `(cx, cy)` with size `s`.
    pub unsafe fn draw_search_icon(&self, hdc: HDC, cx: f32, cy: f32, s: f32, clr: u32) {
        self.with_graphics(hdc, |g| {
            let pen = self.make_round_pen(clr, (s * 0.115).max(1.4));
            if pen.is_null() {
                return;
            }
            let r = s * 0.34;
            let ox = cx - s * 0.08;
            let oy = cy - s * 0.08;
            let _ = (self.draw_ellipse)(g, pen, ox - r, oy - r, r * 2.0, r * 2.0);
            let h_start = r * 0.72;
            let h_end = r + s * 0.25;
            let _ = (self.draw_line)(g, pen, ox + h_start, oy + h_start, ox + h_end, oy + h_end);
            let _ = (self.delete_pen)(pen);
        });
    }

    /// Draws a clean geometric `×` clear glyph centered at `(cx, cy)`.
    pub unsafe fn draw_close_icon(&self, hdc: HDC, cx: f32, cy: f32, half: f32, clr: u32) {
        self.with_graphics(hdc, |g| {
            let pen = self.make_round_pen(clr, 1.5);
            if pen.is_null() {
                return;
            }
            let _ = (self.draw_line)(g, pen, cx - half, cy - half, cx + half, cy + half);
            let _ = (self.draw_line)(g, pen, cx + half, cy - half, cx - half, cy + half);
            let _ = (self.delete_pen)(pen);
        });
    }

    /// Draws a crisp chevron (`dir`: 0=left, 1=right, 2=down, 3=up).
    pub unsafe fn draw_chevron(&self, hdc: HDC, cx: f32, cy: f32, size: f32, dir: u8, clr: u32) {
        self.with_graphics(hdc, |g| {
            let pen = self.make_round_pen(clr, 1.5);
            if pen.is_null() {
                return;
            }
            let h = size * 0.5;
            let q = size * 0.26;
            match dir {
                0 => {
                    // Left <
                    let _ = (self.draw_line)(g, pen, cx + q, cy - h, cx - q, cy);
                    let _ = (self.draw_line)(g, pen, cx - q, cy, cx + q, cy + h);
                }
                1 => {
                    // Right >
                    let _ = (self.draw_line)(g, pen, cx - q, cy - h, cx + q, cy);
                    let _ = (self.draw_line)(g, pen, cx + q, cy, cx - q, cy + h);
                }
                3 => {
                    // Up ^
                    let _ = (self.draw_line)(g, pen, cx - h, cy + q, cx, cy - q);
                    let _ = (self.draw_line)(g, pen, cx, cy - q, cx + h, cy + q);
                }
                _ => {
                    // Down v
                    let _ = (self.draw_line)(g, pen, cx - h, cy - q, cx, cy + q);
                    let _ = (self.draw_line)(g, pen, cx, cy + q, cx + h, cy - q);
                }
            }
            let _ = (self.delete_pen)(pen);
        });
    }

    /// Draws three horizontal overflow dots centered at `(cx, cy)`.
    pub unsafe fn draw_more_dots(&self, hdc: HDC, cx: f32, cy: f32, r: f32, gap: f32, clr: u32) {
        self.with_graphics(hdc, |g| {
            let mut brush: *mut c_void = null_mut();
            if (self.create_solid_fill)(colorref_to_argb(clr, 255), &mut brush) != 0
                || brush.is_null()
            {
                return;
            }
            for offset in [-gap, 0.0, gap] {
                let _ = (self.fill_ellipse)(g, brush, cx + offset - r, cy - r, r * 2.0, r * 2.0);
            }
            let _ = (self.delete_brush)(brush);
        });
    }

    /// Draws a filled anti-aliased circle (used for live status dot).
    pub unsafe fn fill_dot(&self, hdc: HDC, cx: f32, cy: f32, r: f32, clr: u32) {
        self.with_graphics(hdc, |g| {
            let mut brush: *mut c_void = null_mut();
            if (self.create_solid_fill)(colorref_to_argb(clr, 255), &mut brush) == 0
                && !brush.is_null()
            {
                let _ = (self.fill_ellipse)(g, brush, cx - r, cy - r, r * 2.0, r * 2.0);
                let _ = (self.delete_brush)(brush);
            }
        });
    }

    /// Draws a refined architectural empty-state emblem (document sheet + optical sieve lens).
    pub unsafe fn draw_empty_emblem(
        &self,
        hdc: HDC,
        cx: f32,
        cy: f32,
        scale: f32,
        stroke_clr: u32,
        accent_clr: u32,
        fill_clr: u32,
    ) {
        self.with_graphics(hdc, |g| {
            let s = scale;
            // Subtle document sheet
            let doc_x = cx - 18.0 * s;
            let doc_y = cy - 22.0 * s;
            let doc_w = 28.0 * s;
            let doc_h = 36.0 * s;
            let path = self.build_round_path(doc_x, doc_y, doc_w, doc_h, 4.0 * s);
            if !path.is_null() {
                let mut fb: *mut c_void = null_mut();
                if (self.create_solid_fill)(colorref_to_argb(fill_clr, 255), &mut fb) == 0
                    && !fb.is_null()
                {
                    let _ = (self.fill_path)(g, fb, path);
                    let _ = (self.delete_brush)(fb);
                }
                let pen = self.make_round_pen(stroke_clr, 1.5 * s);
                if !pen.is_null() {
                    let _ = (self.draw_path)(g, pen, path);
                    let _ = (self.delete_pen)(pen);
                }
                let _ = (self.delete_path)(path);
            }

            // Document text rule lines
            let line_pen = self.make_round_pen(stroke_clr, 1.4 * s);
            if !line_pen.is_null() {
                let _ = (self.draw_line)(
                    g,
                    line_pen,
                    doc_x + 6.0 * s,
                    doc_y + 10.0 * s,
                    doc_x + 21.0 * s,
                    doc_y + 10.0 * s,
                );
                let _ = (self.draw_line)(
                    g,
                    line_pen,
                    doc_x + 6.0 * s,
                    doc_y + 17.0 * s,
                    doc_x + 17.0 * s,
                    doc_y + 17.0 * s,
                );
                let _ = (self.draw_line)(
                    g,
                    line_pen,
                    doc_x + 6.0 * s,
                    doc_y + 24.0 * s,
                    doc_x + 14.0 * s,
                    doc_y + 24.0 * s,
                );
                let _ = (self.delete_pen)(line_pen);
            }

            // Optical loupe overlapping lower-right corner
            let lx = cx + 10.0 * s;
            let ly = cy + 6.0 * s;
            let lr = 9.5 * s;
            let mut lbg: *mut c_void = null_mut();
            if (self.create_solid_fill)(colorref_to_argb(fill_clr, 255), &mut lbg) == 0
                && !lbg.is_null()
            {
                let _ = (self.fill_ellipse)(g, lbg, lx - lr, ly - lr, lr * 2.0, lr * 2.0);
                let _ = (self.delete_brush)(lbg);
            }
            let apen = self.make_round_pen(accent_clr, 2.0 * s);
            if !apen.is_null() {
                let _ = (self.draw_ellipse)(g, apen, lx - lr, ly - lr, lr * 2.0, lr * 2.0);
                let _ = (self.draw_line)(
                    g,
                    apen,
                    lx + lr * 0.72,
                    ly + lr * 0.72,
                    lx + lr * 1.45,
                    ly + lr * 1.45,
                );
                let _ = (self.delete_pen)(apen);
            }
        });
    }
}

impl Drop for Gdip {
    fn drop(&mut self) {
        unsafe {
            if self.token != 0 {
                (self.shutdown)(self.token);
            }
            if !self.module.is_null() {
                FreeLibrary(self.module);
            }
        }
    }
}

/// Fallback rounded rectangle using standard GDI when GDI+ is unavailable.
pub unsafe fn gdi_round_rect(hdc: HDC, rc: &RECT, radius: i32, fill_clr: u32, stroke_clr: u32) {
    let brush = CreateSolidBrush(fill_clr);
    let pen = CreatePen(PS_SOLID, 1, stroke_clr);
    let old_b = SelectObject(hdc, brush as HGDIOBJ);
    let old_p = SelectObject(hdc, pen as HGDIOBJ);
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    DeleteObject(brush as HGDIOBJ);
    DeleteObject(pen as HGDIOBJ);
}

/// Fills an exact rectangle with a solid `COLORREF`.
pub unsafe fn fill_solid(hdc: HDC, rc: &RECT, clr: u32) {
    let b = CreateSolidBrush(clr);
    FillRect(hdc, rc, b);
    DeleteObject(b as HGDIOBJ);
}

/// Draws a crisp 1px line in standard GDI.
pub unsafe fn draw_hairline(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32, clr: u32) {
    let pen = CreatePen(PS_SOLID, 1, clr);
    let old = SelectObject(hdc, pen as HGDIOBJ);
    MoveToEx(hdc, x1, y1, null_mut());
    LineTo(hdc, x2, y2);
    SelectObject(hdc, old);
    DeleteObject(pen as HGDIOBJ);
}

/// Draws an exact solid rectangle frame (for focus rings or crisp borders).
pub unsafe fn draw_rect_outline(hdc: HDC, rc: &RECT, clr: u32) {
    let pen = CreatePen(PS_SOLID, 1, clr);
    let old_p = SelectObject(hdc, pen as HGDIOBJ);
    let null_brush = windows_sys::Win32::Graphics::Gdi::GetStockObject(
        windows_sys::Win32::Graphics::Gdi::NULL_BRUSH,
    );
    let old_b = SelectObject(hdc, null_brush);
    Rectangle(hdc, rc.left, rc.top, rc.right, rc.bottom);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    DeleteObject(pen as HGDIOBJ);
}

/// RAII double-buffered offscreen canvas to eliminate paint flicker.
pub struct OffscreenCanvas {
    target: HDC,
    pub mem_dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl OffscreenCanvas {
    pub unsafe fn new(target: HDC, rc: &RECT) -> Option<Self> {
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        let mem_dc = CreateCompatibleDC(target);
        if mem_dc.is_null() {
            return None;
        }
        let bmp = CreateCompatibleBitmap(target, w, h);
        if bmp.is_null() {
            DeleteDC(mem_dc);
            return None;
        }
        let old_bmp = SelectObject(mem_dc, bmp as HGDIOBJ);
        Some(Self {
            target,
            mem_dc,
            bmp,
            old_bmp,
            x: rc.left,
            y: rc.top,
            w,
            h,
        })
    }

    pub unsafe fn present(self) {
        BitBlt(
            self.target,
            self.x,
            self.y,
            self.w,
            self.h,
            self.mem_dc,
            0,
            0,
            SRCCOPY,
        );
        // Drop runs immediately after.
    }
}

impl Drop for OffscreenCanvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_bmp);
            DeleteObject(self.bmp as HGDIOBJ);
            DeleteDC(self.mem_dc);
        }
    }
}
