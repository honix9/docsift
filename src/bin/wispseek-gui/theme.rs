//! Design token system for WispSeek native Win32 UI.
//!
//! Styled after Apple Human Interface Guidelines (macOS Finder / Notes Clarity):
//! - Light: "macOS Finder & Notes Clarity" — #F5F5F7 soft sidebar/toolbar, #FFFFFF pure paper,
//!   #007AFF / #0071EC Apple System Blue (WCAG AA >= 4.5:1 verified), recessed segmented controls.
//! - Dark:  "macOS Dark Appearance" — #1C1C1E elevated sidebar/chrome, #141416 calm dark paper,
//!   #0A84FF / #0974DF Apple Dark System Blue.

/// Converts standard 8-bit RGB channels into Win32 `COLORREF` (`0x00BB_GGRR`).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Converts a Win32 `COLORREF` (`0x00BB_GGRR`) to an opaque GDI+ `ARGB`.
pub const fn colorref_to_argb(clr: u32, alpha: u8) -> u32 {
    let r = clr & 0xFF;
    let g = (clr >> 8) & 0xFF;
    let b = (clr >> 16) & 0xFF;
    ((alpha as u32) << 24) | (r << 16) | (g << 8) | b
}

/// Semantic color tokens for one theme mode.
#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    // Architectural surfaces
    pub chrome_bg: u32,
    pub sidebar_bg: u32,
    pub surface: u32,
    pub surface_elevated: u32,
    pub surface_alt: u32,
    pub surface_hover: u32,
    pub surface_active: u32,
    pub search_bg: u32,
    pub segment_track: u32,
    pub segment_selected: u32,
    pub segment_border: u32,
    pub pill_bg: u32,
    pub pill_hover: u32,
    pub row_selected_bg: u32,
    pub row_hover_bg: u32,
    pub thumb_mat: u32,
    pub footer_bg: u32,
    // Structural hairlines & borders
    pub hairline: u32,
    pub row_divider: u32,
    pub border: u32,
    pub border_hover: u32,
    // Typography inks
    pub ink_primary: u32,
    pub ink_secondary: u32,
    pub ink_muted: u32,
    pub ink_disabled: u32,
    // Apple System Blue accent (accent=ring/icons, accent_btn>=4.5:1 white text, accent_text>=4.5:1 on light/tint)
    pub accent: u32,
    pub accent_text: u32,
    pub accent_btn: u32,
    pub accent_btn_hover: u32,
    pub accent_btn_down: u32,
    pub accent_ink: u32,
    pub accent_soft: u32,
    // Search hit highlighter (5-color multi-keyword optical palette)
    #[allow(dead_code)]
    pub highlight_bg: u32,
    #[allow(dead_code)]
    pub highlight_ink: u32,
    pub highlight_palette: [(u32, u32); 5],
    pub highlight_pdf_rgb: [(u8, u8, u8); 5],
    // Telemetry & destructive accents
    pub status_ok: u32,
    pub status_warn: u32,
    pub danger: u32,
    pub danger_hover: u32,
    pub danger_soft: u32,
}

pub const LIGHT: Palette = Palette {
    is_dark: false,
    chrome_bg: rgb(245, 245, 247),  // #F5F5F7 Apple macOS light toolbar
    sidebar_bg: rgb(245, 245, 247), // #F5F5F7 Apple Finder/Notes calm sidebar
    surface: rgb(255, 255, 255),    // #FFFFFF pure archival reading paper
    surface_elevated: rgb(255, 255, 255), // #FFFFFF focused fields & elevated cards
    surface_alt: rgb(249, 249, 251), // #F9F9FB quiet zebra (stack mode)
    surface_hover: rgb(235, 235, 240), // #EBEBF0 gentle Apple neutral hover
    surface_active: rgb(225, 225, 232), // #E1E1E8 active press tint
    search_bg: rgb(233, 233, 238),  // #E9E9EE recessed Spotlight/Finder search capsule
    segment_track: rgb(229, 229, 234), // #E5E5EA Apple systemGray5 segmented track
    segment_selected: rgb(255, 255, 255), // #FFFFFF elevated floating active segment
    segment_border: rgb(209, 209, 214), // #D1D1D6 Apple systemGray4 crisp capsule rim
    pill_bg: rgb(235, 235, 240),    // #EBEBF0 quiet borderless filter pill
    pill_hover: rgb(224, 224, 231), // #E0E0E7 filter pill hover
    row_selected_bg: rgb(216, 234, 255), // #D8EAFF macOS Notes/Finder inset blue selection
    row_hover_bg: rgb(234, 234, 239), // #EAEAEF macOS inset sidebar hover capsule
    thumb_mat: rgb(242, 242, 247),  // #F2F2F7 Apple systemGray6 proof mat
    footer_bg: rgb(245, 245, 247),  // #F5F5F7 unified quiet bottom bar

    hairline: rgb(226, 226, 231),     // #E2E2E7 delicate Apple separator
    row_divider: rgb(232, 232, 237),  // #E8E8ED inset row separator
    border: rgb(209, 209, 214),       // #D1D1D6 Apple systemGray4 outline
    border_hover: rgb(174, 174, 178), // #AEAEB2 Apple systemGray2 hover outline

    ink_primary: rgb(29, 29, 31), // #1D1D1F Apple hardware near-black ink
    ink_secondary: rgb(82, 82, 87), // #525257 >= 4.5:1 secondary label
    ink_muted: rgb(118, 118, 124), // #76767C >= 4.5:1 on white, quiet metadata
    ink_disabled: rgb(174, 174, 178),

    accent: rgb(0, 122, 255),     // #007AFF Apple System Blue (rings/icons)
    accent_text: rgb(0, 98, 206), // #0062CE Apple HIG computed >= 4.5:1 text blue
    accent_btn: rgb(0, 113, 236), // #0071EC Apple HIG computed >= 4.5:1 prominent fill
    accent_btn_hover: rgb(0, 98, 206), // #0062CE hover fill
    accent_btn_down: rgb(0, 81, 173), // #0051AD pressed fill
    accent_ink: rgb(255, 255, 255), // #FFFFFF ink on accent
    accent_soft: rgb(224, 239, 255), // #E0EFFF Apple tinted pill fill

    highlight_bg: rgb(254, 235, 160), // warm Apple Notes yellow highlighter
    highlight_ink: rgb(29, 29, 31),
    highlight_palette: [
        (rgb(254, 235, 160), rgb(29, 29, 31)),  // 0: Apple Notes Amber
        (rgb(189, 232, 255), rgb(0, 64, 128)),  // 1: Apple Sky Cyan
        (rgb(194, 245, 214), rgb(16, 86, 44)),  // 2: Apple Mint Green
        (rgb(255, 209, 218), rgb(138, 18, 48)), // 3: Apple Rose Pink
        (rgb(225, 217, 255), rgb(72, 34, 148)), // 4: Apple Indigo Lavender
    ],
    highlight_pdf_rgb: [
        (255, 204, 0), // Apple Yellow
        (0, 192, 232), // Apple Cyan
        (52, 199, 89), // Apple Green
        (255, 45, 85), // Apple Pink
        (97, 85, 245), // Apple Indigo
    ],

    status_ok: rgb(52, 199, 89),    // #34C759 Apple System Green
    status_warn: rgb(255, 149, 0),  // #FF9500 Apple System Orange
    danger: rgb(222, 51, 42),       // #DE332A Apple HIG computed >= 4.5:1 red fill
    danger_hover: rgb(196, 39, 31), // #C4271F
    danger_soft: rgb(255, 237, 236),
};

pub const DARK: Palette = Palette {
    is_dark: true,
    chrome_bg: rgb(28, 28, 30),  // #1C1C1E Apple systemGray6 dark toolbar
    sidebar_bg: rgb(28, 28, 30), // #1C1C1E Apple macOS dark sidebar
    surface: rgb(20, 20, 22),    // #141416 calm dark reading surface
    surface_elevated: rgb(44, 44, 46), // #2C2C2E Apple systemGray5 dark elevated
    surface_alt: rgb(25, 25, 28), // #19191C subtle zebra (stack mode)
    surface_hover: rgb(52, 52, 56), // #343438 dark neutral hover
    surface_active: rgb(64, 64, 68), // #404044 dark pressed
    search_bg: rgb(44, 44, 46),  // #2C2C2E dark recessed search capsule
    segment_track: rgb(44, 44, 46), // #2C2C2E dark segmented track
    segment_selected: rgb(72, 72, 74), // #48484A Apple systemGray3 dark active segment
    segment_border: rgb(92, 92, 96), // #5C5C60 subtle top edge
    pill_bg: rgb(44, 44, 46),    // #2C2C2E dark borderless filter pill
    pill_hover: rgb(58, 58, 60), // #3A3A3C Apple systemGray4 dark hover
    row_selected_bg: rgb(26, 56, 94), // #1A385E macOS Dark Finder blue selection
    row_hover_bg: rgb(42, 42, 46), // #2A2A2E macOS Dark inset hover capsule
    thumb_mat: rgb(18, 18, 20),  // #121214 proof mat
    footer_bg: rgb(28, 28, 30),  // #1C1C1E unified dark bottom bar

    hairline: rgb(56, 56, 58),      // #38383A Apple dark separator
    row_divider: rgb(44, 44, 46),   // #2C2C2E inset dark separator
    border: rgb(68, 68, 72),        // #444448 dark outline
    border_hover: rgb(99, 99, 102), // #636366 Apple systemGray2 dark

    ink_primary: rgb(245, 245, 247), // #F5F5F7 crisp Apple dark label
    ink_secondary: rgb(174, 174, 178), // #AEAEB2 secondary label
    ink_muted: rgb(142, 142, 147),   // #8E8E93 Apple systemGray
    ink_disabled: rgb(99, 99, 102),

    accent: rgb(10, 132, 255),      // #0A84FF Apple Dark System Blue
    accent_text: rgb(77, 163, 255), // #4DA3FF >= 4.5:1 dark blue text
    accent_btn: rgb(9, 116, 223),   // #0974DF Apple HIG computed >= 4.5:1 fill
    accent_btn_hover: rgb(28, 132, 238),
    accent_btn_down: rgb(7, 94, 182),
    accent_ink: rgb(255, 255, 255),
    accent_soft: rgb(24, 48, 82), // #183052 dark blue tinted pill

    highlight_bg: rgb(116, 78, 12),
    highlight_ink: rgb(255, 244, 204),
    highlight_palette: [
        (rgb(116, 78, 12), rgb(255, 244, 204)), // 0: Dark Amber
        (rgb(14, 78, 118), rgb(224, 242, 254)), // 1: Dark Cyan
        (rgb(20, 86, 48), rgb(220, 252, 231)),  // 2: Dark Mint
        (rgb(138, 22, 56), rgb(255, 228, 232)), // 3: Dark Rose
        (rgb(74, 34, 148), rgb(237, 233, 254)), // 4: Dark Indigo
    ],
    highlight_pdf_rgb: [
        (255, 214, 10),
        (60, 211, 254),
        (48, 209, 88),
        (255, 55, 95),
        (109, 124, 255),
    ],

    status_ok: rgb(48, 209, 88),    // #30D158 Apple Dark Green
    status_warn: rgb(255, 159, 10), // #FF9F0A Apple Dark Orange
    danger: rgb(216, 59, 49),       // #D83B31 Apple HIG computed >= 4.5:1 dark red
    danger_hover: rgb(235, 74, 64),
    danger_soft: rgb(58, 24, 26),
};

pub fn palette(dark: bool) -> &'static Palette {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

impl Palette {
    /// Returns `(background_colorref, foreground_colorref)` for the N-th distinct query term.
    pub fn highlight_slot(&self, term_idx: usize) -> (u32, u32) {
        self.highlight_palette[term_idx % self.highlight_palette.len()]
    }

    /// Returns `(r, g, b)` for PDF visual page bounding-box highlights for the N-th query term.
    pub fn pdf_highlight_rgb(&self, term_idx: usize) -> (u8, u8, u8) {
        self.highlight_pdf_rgb[term_idx % self.highlight_pdf_rgb.len()]
    }
}

/// Visual spec for a compact file-type micro badge in the results ledger.
#[derive(Clone, Copy)]
pub struct FileBadge {
    pub label: &'static str,
    pub bg: u32,
    pub fg: u32,
}

/// Returns a restrained, archival color-coded badge for a file path.
pub fn file_badge(path: &str, dark: bool) -> FileBadge {
    let real = path
        .split_once("!/")
        .map(|(_, inner)| inner)
        .unwrap_or(path);
    let ext = real
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 8 && !e.contains(['\\', '/']))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let is_inside_archive = path.contains("!/");
    match ext.as_str() {
        "pdf" => FileBadge {
            label: "PDF",
            bg: if dark {
                rgb(60, 28, 33)
            } else {
                rgb(252, 232, 232)
            },
            fg: if dark {
                rgb(248, 165, 165)
            } else {
                rgb(155, 28, 28)
            },
        },
        "doc" | "docx" | "wps" | "odt" | "rtf" => FileBadge {
            label: if ext == "wps" { "WPS" } else { "DOC" },
            bg: if dark {
                rgb(27, 45, 74)
            } else {
                rgb(232, 240, 254)
            },
            fg: if dark {
                rgb(147, 197, 253)
            } else {
                rgb(29, 78, 216)
            },
        },
        "ofd" => FileBadge {
            label: "OFD",
            bg: if dark {
                rgb(27, 45, 74)
            } else {
                rgb(232, 240, 254)
            },
            fg: if dark {
                rgb(147, 197, 253)
            } else {
                rgb(29, 78, 216)
            },
        },
        "xls" | "xlsx" | "xlsb" | "et" | "ods" | "csv" => FileBadge {
            label: if ext == "csv" { "CSV" } else { "XLS" },
            bg: if dark {
                rgb(23, 54, 38)
            } else {
                rgb(230, 244, 234)
            },
            fg: if dark {
                rgb(134, 239, 172)
            } else {
                rgb(22, 101, 52)
            },
        },
        "ppt" | "pptx" | "dps" | "odp" => FileBadge {
            label: "PPT",
            bg: if dark {
                rgb(61, 39, 24)
            } else {
                rgb(254, 240, 229)
            },
            fg: if dark {
                rgb(253, 186, 116)
            } else {
                rgb(180, 83, 9)
            },
        },
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "webp" => FileBadge {
            label: "IMG",
            bg: if dark {
                rgb(46, 30, 68)
            } else {
                rgb(243, 232, 255)
            },
            fg: if dark {
                rgb(216, 180, 254)
            } else {
                rgb(109, 40, 217)
            },
        },
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" => FileBadge {
            label: "ZIP",
            bg: if dark {
                rgb(58, 47, 22)
            } else {
                rgb(254, 243, 199)
            },
            fg: if dark {
                rgb(252, 211, 77)
            } else {
                rgb(146, 64, 14)
            },
        },
        "epub" | "mobi" | "azw3" | "prc" | "chm" => FileBadge {
            label: "BK",
            bg: if dark {
                rgb(26, 52, 56)
            } else {
                rgb(227, 243, 245)
            },
            fg: if dark {
                rgb(125, 211, 216)
            } else {
                rgb(15, 110, 118)
            },
        },
        "eml" | "msg" => FileBadge {
            label: "EML",
            bg: if dark {
                rgb(39, 44, 62)
            } else {
                rgb(236, 239, 250)
            },
            fg: if dark {
                rgb(179, 190, 245)
            } else {
                rgb(67, 56, 202)
            },
        },
        "md" | "markdown" => FileBadge {
            label: "MD",
            bg: if dark {
                rgb(38, 44, 54)
            } else {
                rgb(237, 240, 244)
            },
            fg: if dark {
                rgb(203, 213, 225)
            } else {
                rgb(55, 65, 81)
            },
        },
        "rs" | "py" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "vue" | "svelte" | "astro"
        | "go" | "java" | "kt" | "swift" | "dart" | "rb" | "php" | "lua" | "c" | "cpp" | "h"
        | "hpp" | "cs" | "json" | "yaml" | "yml" | "toml" | "xml" | "html" | "css" | "scss"
        | "less" | "sql" | "sh" | "ps1" | "bat" | "cmd" => FileBadge {
            label: "SRC",
            bg: if dark {
                rgb(38, 44, 54)
            } else {
                rgb(237, 240, 244)
            },
            fg: if dark {
                rgb(196, 208, 224)
            } else {
                rgb(55, 65, 81)
            },
        },
        _ if is_inside_archive => FileBadge {
            label: "ZIP",
            bg: if dark {
                rgb(58, 47, 22)
            } else {
                rgb(254, 243, 199)
            },
            fg: if dark {
                rgb(252, 211, 77)
            } else {
                rgb(146, 64, 14)
            },
        },
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "flv" | "webm" | "m4v" => FileBadge {
            label: "VID",
            bg: if dark {
                rgb(54, 31, 56)
            } else {
                rgb(250, 232, 255)
            },
            fg: if dark {
                rgb(232, 168, 240)
            } else {
                rgb(134, 25, 143)
            },
        },
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "wma" => FileBadge {
            label: "AUD",
            bg: if dark {
                rgb(24, 52, 54)
            } else {
                rgb(224, 247, 250)
            },
            fg: if dark {
                rgb(110, 218, 224)
            } else {
                rgb(14, 116, 144)
            },
        },
        "dwg" | "dxf" | "psd" | "ai" | "fig" | "sketch" | "indd" | "cdr" => FileBadge {
            label: "CAD",
            bg: if dark {
                rgb(56, 36, 46)
            } else {
                rgb(252, 231, 243)
            },
            fg: if dark {
                rgb(244, 162, 200)
            } else {
                rgb(157, 23, 77)
            },
        },
        "exe" | "msi" | "msix" | "dmg" | "iso" | "apk" => FileBadge {
            label: "APP",
            bg: if dark {
                rgb(46, 43, 38)
            } else {
                rgb(243, 241, 236)
            },
            fg: if dark {
                rgb(209, 198, 178)
            } else {
                rgb(87, 83, 78)
            },
        },
        "txt" | "log" | "ini" | "cfg" | "conf" | "env" => FileBadge {
            label: "TXT",
            bg: if dark {
                rgb(38, 44, 54)
            } else {
                rgb(238, 241, 245)
            },
            fg: if dark {
                rgb(186, 197, 212)
            } else {
                rgb(75, 85, 99)
            },
        },
        _ => FileBadge {
            label: "FILE",
            bg: if dark {
                rgb(38, 44, 54)
            } else {
                rgb(238, 241, 245)
            },
            fg: if dark {
                rgb(186, 197, 212)
            } else {
                rgb(75, 85, 99)
            },
        },
    }
}

/// Scales a 96-DPI logical pixel measurement to the current monitor DPI.
#[inline]
pub fn dip(px: i32, dpi: i32) -> i32 {
    (px * dpi + 48) / 96
}
