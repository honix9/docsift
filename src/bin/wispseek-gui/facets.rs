//! Smart Result Facet Bar — Apple-style compact filter chips for top extensions & folders.
//!
//! Computes live facet counts over search results without mutating the user's typed query,
//! renders recessed/tinted rounded pills in the left sidebar rail, and provides hit-testing.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextColor, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, HFONT, HGDIOBJ, TRANSPARENT,
};
use wispseek::index::SearchHit;

use crate::gfx::{draw_hairline, fill_solid, Gdip};
use crate::theme::{dip, Palette};

/// Minimum hit count required to automatically reveal the Facet strip when no facet is active.
pub const FACET_AUTO_THRESHOLD: usize = 6;

/// Filter dimension represented by a facet chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FacetKind {
    Ext(String),
    Dir(String),
    ClearAll,
}

/// Single interactive facet chip in the sidebar header strip.
#[derive(Clone)]
pub struct FacetChip {
    pub kind: FacetKind,
    pub label: String,
    pub active: bool,
    pub rect: RECT,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn extract_ext_lower(path: &str) -> Option<String> {
    let real = path
        .split_once("!/")
        .map(|(_, inner)| inner)
        .unwrap_or(path);
    let ext = real
        .rsplit('.')
        .next()
        .filter(|e| !e.is_empty() && e.len() <= 8 && !e.contains(['\\', '/']))?;
    Some(ext.to_ascii_lowercase())
}

fn extract_parent_dir(path: &str) -> Option<(String, String)> {
    let real = path
        .split_once("!/")
        .map(|(outer, _)| outer)
        .unwrap_or(path);
    let parent = Path::new(real).parent()?;
    let full = parent
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    if full.is_empty() {
        return None;
    }
    let leaf = parent
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&full);
    let short_leaf: String = if leaf.chars().count() > 10 {
        format!("{}…", leaf.chars().take(9).collect::<String>())
    } else {
        leaf.to_string()
    };
    Some((full, short_leaf))
}

/// Computes compact Top-Extension and Top-Folder facet chips from the current result set.
/// Returns an empty vector when results are small and no facet filter is active, keeping
/// focused queries completely uncluttered.
pub fn compute_facet_chips(
    hits: &[SearchHit],
    active_ext: Option<&str>,
    active_dir: Option<&str>,
    en: bool,
) -> Vec<FacetChip> {
    let has_active = active_ext.is_some() || active_dir.is_some();
    if !has_active && hits.len() < FACET_AUTO_THRESHOLD {
        return Vec::new();
    }

    let mut ext_counts: HashMap<String, usize> = HashMap::new();
    let mut dir_counts: HashMap<String, (String, usize)> = HashMap::new();
    for h in hits {
        if let Some(ext) = extract_ext_lower(&h.path) {
            *ext_counts.entry(ext).or_insert(0) += 1;
        }
        if let Some((full_dir, short_leaf)) = extract_parent_dir(&h.path) {
            let key = full_dir.to_ascii_lowercase();
            let entry = dir_counts.entry(key).or_insert((full_dir, 0));
            entry.1 += 1;
            let _ = short_leaf;
        }
    }

    let mut chips: Vec<FacetChip> = Vec::new();
    let zero_rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };

    if has_active {
        chips.push(FacetChip {
            kind: FacetKind::ClearAll,
            label: if en {
                "× Clear".to_string()
            } else {
                "× 清除".to_string()
            },
            active: false,
            rect: zero_rc,
        });
    }

    // Active extension chip always pinned first (if set)
    if let Some(ae) = active_ext {
        let low = ae.trim_start_matches('.').to_ascii_lowercase();
        let cnt = ext_counts.get(&low).copied().unwrap_or(hits.len());
        chips.push(FacetChip {
            kind: FacetKind::Ext(low.clone()),
            label: format!("{} · {cnt}", low.to_ascii_uppercase()),
            active: true,
            rect: zero_rc,
        });
    } else if ext_counts.len() >= 2 {
        // Only show extension chips when results actually span multiple file types
        let mut exts: Vec<(String, usize)> = ext_counts.into_iter().collect();
        exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (ext, cnt) in exts.into_iter().take(3) {
            chips.push(FacetChip {
                kind: FacetKind::Ext(ext.clone()),
                label: format!("{} · {cnt}", ext.to_ascii_uppercase()),
                active: false,
                rect: zero_rc,
            });
        }
    }

    // Active folder chip or Top-2 folders when hits span >= 2 folders
    if let Some(ad) = active_dir {
        let leaf = Path::new(ad)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(ad);
        let short: String = if leaf.chars().count() > 10 {
            format!("{}…", leaf.chars().take(9).collect::<String>())
        } else {
            leaf.to_string()
        };
        chips.push(FacetChip {
            kind: FacetKind::Dir(ad.to_string()),
            label: format!("{short} · {}", hits.len()),
            active: true,
            rect: zero_rc,
        });
    } else if dir_counts.len() >= 2 {
        let mut dirs: Vec<(String, usize)> = dir_counts.into_values().collect();
        dirs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (full_dir, cnt) in dirs.into_iter().take(2) {
            let leaf = Path::new(&full_dir)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&full_dir);
            let short: String = if leaf.chars().count() > 10 {
                format!("{}…", leaf.chars().take(9).collect::<String>())
            } else {
                leaf.to_string()
            };
            chips.push(FacetChip {
                kind: FacetKind::Dir(full_dir),
                label: format!("{short} · {cnt}"),
                active: false,
                rect: zero_rc,
            });
        }
    }

    // If neither multiple extensions nor multiple folders exist and nothing is active, stay hidden.
    if !has_active && chips.is_empty() {
        return Vec::new();
    }
    chips
}

/// Computes exact horizontal pill rectangles and paints the Apple-style Facet strip.
#[allow(clippy::too_many_arguments)]
pub unsafe fn layout_and_paint_facets(
    hdc: HDC,
    gdip: Option<&Gdip>,
    area: &RECT,
    chips: &mut [FacetChip],
    hovered_idx: Option<usize>,
    font_small: HFONT,
    font_small_bold: HFONT,
    pal: &Palette,
    dpi: i32,
) {
    fill_solid(hdc, area, pal.sidebar_bg);
    draw_hairline(
        hdc,
        area.left + dip(10, dpi),
        area.bottom - 1,
        (area.right - dip(10, dpi)).max(area.left + dip(16, dpi)),
        area.bottom - 1,
        pal.row_divider,
    );

    let mut x = area.left + dip(10, dpi);
    let max_x = area.right - dip(10, dpi);
    let pill_h = dip(22, dpi);
    let pill_y = area.top + ((area.bottom - area.top - 1) - pill_h) / 2;
    let gap = dip(6, dpi);
    let pad_x = dip(10, dpi);

    SetBkMode(hdc, TRANSPARENT as i32);
    let old_f = SelectObject(hdc, font_small as HGDIOBJ);

    for (idx, chip) in chips.iter_mut().enumerate() {
        let use_f = if chip.active {
            font_small_bold
        } else {
            font_small
        };
        SelectObject(hdc, use_f as HGDIOBJ);

        let wtxt = to_wide(&chip.label);
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, wtxt.as_ptr(), (wtxt.len() - 1) as i32, &mut sz);
        let w = sz.cx + pad_x * 2;
        if x + w > max_x && idx > 0 {
            chip.rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            continue;
        }
        let prc = RECT {
            left: x,
            top: pill_y,
            right: (x + w).min(max_x),
            bottom: pill_y + pill_h,
        };
        chip.rect = prc;

        let is_hov = hovered_idx == Some(idx);
        let (fill, ink) = if chip.active {
            (pal.accent_soft, pal.accent_text)
        } else if matches!(chip.kind, FacetKind::ClearAll) {
            if is_hov {
                (pal.danger_soft, pal.danger)
            } else {
                (pal.pill_bg, pal.ink_secondary)
            }
        } else if is_hov {
            (pal.pill_hover, pal.ink_primary)
        } else {
            (pal.pill_bg, pal.ink_secondary)
        };

        if let Some(gp) = gdip {
            let border = if chip.active {
                Some((pal.accent, 1.0))
            } else {
                None
            };
            gp.round_rect(hdc, &prc, (pill_h as f32) * 0.5, Some(fill), border);
        } else {
            fill_solid(hdc, &prc, fill);
        }

        SetTextColor(hdc, ink);
        let mut trc = prc;
        DrawTextW(
            hdc,
            wtxt.as_ptr(),
            (wtxt.len() - 1) as i32,
            &mut trc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        x = prc.right + gap;
    }

    SelectObject(hdc, old_f);
}

/// Returns the index of the facet chip containing client point `(x, y)`, if any.
pub fn hit_test_facet(chips: &[FacetChip], x: i32, y: i32) -> Option<usize> {
    chips.iter().position(|c| {
        c.rect.right > c.rect.left
            && x >= c.rect.left
            && x <= c.rect.right
            && y >= c.rect.top
            && y <= c.rect.bottom
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_hit(path: &str) -> SearchHit {
        SearchHit {
            id: 0,
            path: path.to_string(),
            size: 100,
            mtime: 0.0,
            score: 1.0,
            snippet: String::new(),
            width: None,
            height: None,
            taken_at: None,
        }
    }

    #[test]
    fn facet_hidden_on_small_result_set_unless_active() {
        let small = vec![mk_hit(r"D:\docs\a.pdf"), mk_hit(r"D:\work\b.docx")];
        assert!(compute_facet_chips(&small, None, None, false).is_empty());
        let with_active = compute_facet_chips(&small, Some("pdf"), None, false);
        assert!(with_active
            .iter()
            .any(|c| matches!(c.kind, FacetKind::ClearAll)));
        assert!(with_active
            .iter()
            .any(|c| matches!(&c.kind, FacetKind::Ext(e) if e == "pdf" && c.active)));
    }

    #[test]
    fn facet_aggregates_top_extensions_and_folders() {
        let hits = vec![
            mk_hit(r"D:\2026材料\a.pdf"),
            mk_hit(r"D:\2026材料\b.pdf"),
            mk_hit(r"D:\2026材料\c.pdf"),
            mk_hit(r"D:\合同台账\d.docx"),
            mk_hit(r"D:\合同台账\e.docx"),
            mk_hit(r"D:\其他\f.xlsx"),
        ];
        let chips = compute_facet_chips(&hits, None, None, false);
        assert!(chips.iter().any(|c| c.label == "PDF · 3"));
        assert!(chips.iter().any(|c| c.label == "DOCX · 2"));
        assert!(chips.iter().any(|c| c.label == "2026材料 · 3"));
    }
}
