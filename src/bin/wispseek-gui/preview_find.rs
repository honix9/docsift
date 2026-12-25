//! Preview Pane In-Document Find Bar (`Ctrl+F` in preview / `Ctrl+Shift+F` globally).
//!
//! Renders an Apple-style inline find capsule strip tucked cleanly above the RichEdit reader,
//! displaying live match count (`current / total`) alongside previous/next/close controls.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetBkMode, SetTextColor, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, HFONT, HGDIOBJ, TRANSPARENT,
};

use crate::gfx::{draw_hairline, fill_solid, Gdip};
use crate::theme::{dip, Palette};

/// Computed layout geometry for the Preview In-Document Find Bar.
#[derive(Clone, Copy)]
pub struct PreviewFindLayout {
    pub bar_rc: RECT,
    pub input_capsule_rc: RECT,
    pub edit_rc: RECT,
    pub counter_rc: RECT,
    pub prev_rc: RECT,
    pub next_rc: RECT,
    pub close_rc: RECT,
}

impl Default for PreviewFindLayout {
    fn default() -> Self {
        let z = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        Self {
            bar_rc: z,
            input_capsule_rc: z,
            edit_rc: z,
            counter_rc: z,
            prev_rc: z,
            next_rc: z,
            close_rc: z,
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// Computes exact child rects for the inline Preview Find Bar inside `[left..right]`.
pub fn compute_find_bar_layout(
    left: i32,
    top: i32,
    right: i32,
    height: i32,
    dpi: i32,
) -> PreviewFindLayout {
    let pad_x = dip(16, dpi);
    let bar_rc = RECT {
        left,
        top,
        right,
        bottom: top + height,
    };

    let btn_sz = dip(24, dpi);
    let btn_gap = dip(4, dpi);
    let btn_y = top + (height - btn_sz) / 2;

    let close_x = right - pad_x - btn_sz;
    let next_x = close_x - btn_gap - btn_sz;
    let prev_x = next_x - btn_gap - btn_sz;

    let cap_h = dip(26, dpi);
    let cap_y = top + (height - cap_h) / 2;
    let cap_l = left + pad_x;
    let cap_r = (prev_x - dip(8, dpi)).max(cap_l + dip(140, dpi));

    let counter_w = dip(64, dpi);
    let counter_rc = RECT {
        left: (cap_r - counter_w - dip(8, dpi)).max(cap_l + dip(80, dpi)),
        top: cap_y,
        right: cap_r - dip(10, dpi),
        bottom: cap_y + cap_h,
    };

    let edit_l = cap_l + dip(28, dpi);
    let edit_h = dip(18, dpi);
    let edit_y = cap_y + (cap_h - edit_h) / 2 + 1;
    let edit_r = (counter_rc.left - dip(6, dpi)).max(edit_l + dip(40, dpi));

    PreviewFindLayout {
        bar_rc,
        input_capsule_rc: RECT {
            left: cap_l,
            top: cap_y,
            right: cap_r,
            bottom: cap_y + cap_h,
        },
        edit_rc: RECT {
            left: edit_l,
            top: edit_y,
            right: edit_r,
            bottom: edit_y + edit_h,
        },
        counter_rc,
        prev_rc: RECT {
            left: prev_x,
            top: btn_y,
            right: prev_x + btn_sz,
            bottom: btn_y + btn_sz,
        },
        next_rc: RECT {
            left: next_x,
            top: btn_y,
            right: next_x + btn_sz,
            bottom: btn_y + btn_sz,
        },
        close_rc: RECT {
            left: close_x,
            top: btn_y,
            right: close_x + btn_sz,
            bottom: btn_y + btn_sz,
        },
    }
}

/// Paints the Apple-style Preview In-Document Find Bar chrome, search icon, and match count.
#[allow(clippy::too_many_arguments)]
pub unsafe fn paint_find_bar(
    hdc: HDC,
    gdip: Option<&Gdip>,
    layout: &PreviewFindLayout,
    query_nonempty: bool,
    cur_idx: usize,
    total_matches: usize,
    font_small: HFONT,
    pal: &Palette,
    dpi: i32,
    en: bool,
) {
    fill_solid(hdc, &layout.bar_rc, pal.surface);
    draw_hairline(
        hdc,
        layout.bar_rc.left + dip(16, dpi),
        layout.bar_rc.bottom - 1,
        (layout.bar_rc.right - dip(16, dpi)).max(layout.bar_rc.left + dip(24, dpi)),
        layout.bar_rc.bottom - 1,
        pal.hairline,
    );

    let cap_r = ((layout.input_capsule_rc.bottom - layout.input_capsule_rc.top) as f32) * 0.5;
    if let Some(gp) = gdip {
        gp.round_rect(
            hdc,
            &layout.input_capsule_rc,
            cap_r,
            Some(pal.surface_elevated),
            Some((pal.accent, 1.5)),
        );
        let lx = (layout.input_capsule_rc.left + dip(14, dpi)) as f32;
        let ly = ((layout.input_capsule_rc.top + layout.input_capsule_rc.bottom) as f32) * 0.5;
        gp.draw_search_icon(hdc, lx, ly, dip(11, dpi) as f32, pal.accent);
    } else {
        fill_solid(hdc, &layout.input_capsule_rc, pal.surface_elevated);
    }

    if query_nonempty {
        let txt = if total_matches == 0 {
            if en {
                "0 hits".to_string()
            } else {
                "无匹配".to_string()
            }
        } else {
            format!("{} / {}", cur_idx + 1, total_matches)
        };
        let old_f = SelectObject(hdc, font_small as HGDIOBJ);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(
            hdc,
            if total_matches == 0 {
                pal.danger
            } else {
                pal.ink_muted
            },
        );
        let mut crc = layout.counter_rc;
        let wt = to_wide(&txt);
        DrawTextW(
            hdc,
            wt.as_ptr(),
            (wt.len() - 1) as i32,
            &mut crc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old_f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_bar_layout_keeps_controls_ordered_and_non_overlapping() {
        let l = compute_find_bar_layout(400, 200, 1160, 36, 96);
        assert!(l.input_capsule_rc.left >= 416);
        assert!(l.edit_rc.right < l.counter_rc.left);
        assert!(l.input_capsule_rc.right < l.prev_rc.left);
        assert!(l.prev_rc.right < l.next_rc.left);
        assert!(l.next_rc.right < l.close_rc.left);
        assert!(l.close_rc.right <= 1160);
    }
}
