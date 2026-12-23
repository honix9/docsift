//! Design token system for WispSeek native Win32 UI.
//!
//! Light: "Archival Vellum & Prussian Ink"
//! Dark:  "Darkroom Loupe & Cobalt Blueprint"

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
    pub surface: u32,
    pub surface_elevated: u32,
    pub surface_alt: u32,
    pub surface_hover: u32,
    pub surface_active: u32,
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
    // Brand Prussian Ink / Cobalt Blueprint
    pub accent: u32,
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
    chrome_bg: rgb(244, 245, 247), // #F4F5F7 cool mineral stone rail
    surface: rgb(255, 255, 255),   // #FFFFFF optical archival paper
    surface_elevated: rgb(255, 255, 255), // #FFFFFF crisp search field / buttons
    surface_alt: rgb(249, 250, 251), // #F9FAFB subtle alternating ledger row
    surface_hover: rgb(237, 241, 247), // #EDF1F7 quiet hover tint
    surface_active: rgb(228, 236, 247), // #E4ECF7 selected row wash
    thumb_mat: rgb(241, 243, 246), // #F1F3F6 proof contact-sheet mat
    footer_bg: rgb(240, 242, 245), // #F0F2F5 quiet telemetry bar

    hairline: rgb(222, 226, 233),     // #DEE2E9 structural 1px divider
    row_divider: rgb(238, 241, 245),  // #EEF1F5 barely-there ledger rule
    border: rgb(203, 210, 220),       // #CBD2DC resting control outline
    border_hover: rgb(163, 174, 190), // #A3AEBE hovered outline

    ink_primary: rgb(22, 27, 34),    // #161B22 deep archival ink
    ink_secondary: rgb(74, 85, 101), // #4A5565 legible secondary ink
    ink_muted: rgb(121, 132, 148),   // #798494 paths, timestamps, hints
    ink_disabled: rgb(172, 180, 192),

    accent: rgb(27, 59, 111),          // #1B3B6F Prussian Blueprint Ink
    accent_btn: rgb(27, 59, 111),      // #1B3B6F primary action fill
    accent_btn_hover: rgb(21, 47, 90), // #152F5A primary hover
    accent_btn_down: rgb(15, 35, 68),  // #0F2344 primary pressed
    accent_ink: rgb(255, 255, 255),    // #FFFFFF ink on accent
    accent_soft: rgb(232, 239, 249),   // #E8EFF9 active chip / focus wash

    highlight_bg: rgb(253, 230, 138), // #FDE68A optical yellow highlighter
    highlight_ink: rgb(22, 27, 34),
    highlight_palette: [
        (rgb(253, 230, 138), rgb(22, 27, 34)),  // 0: Warm Amber
        (rgb(186, 230, 253), rgb(12, 74, 110)), // 1: Soft Cyan
        (rgb(187, 247, 208), rgb(20, 83, 45)),  // 2: Soft Mint
        (rgb(254, 205, 211), rgb(136, 19, 55)), // 3: Soft Rose
        (rgb(221, 214, 254), rgb(76, 29, 149)), // 4: Soft Lavender
    ],
    highlight_pdf_rgb: [
        (250, 204, 21),  // Warm Amber
        (56, 189, 248),  // Soft Cyan
        (74, 222, 128),  // Soft Mint
        (251, 113, 133), // Soft Rose
        (167, 139, 250), // Soft Lavender
    ],

    status_ok: rgb(21, 128, 61),    // #15803D live monitor dot
    status_warn: rgb(180, 83, 9),   // #B45309 paused / scanning dot
    danger: rgb(185, 28, 28),       // #B91C1C stop sync / reset
    danger_hover: rgb(153, 27, 27), // #991B1B
    danger_soft: rgb(254, 242, 242),
};

pub const DARK: Palette = Palette {
    is_dark: true,
    chrome_bg: rgb(19, 22, 27),        // #13161B darkroom chrome
    surface: rgb(24, 28, 35),          // #181C23 darkroom paper / ledger
    surface_elevated: rgb(32, 37, 46), // #20252E elevated search field / controls
    surface_alt: rgb(27, 32, 40),      // #1B2028 subtle zebra ledger row
    surface_hover: rgb(37, 44, 56),    // #252C38 hover wash
    surface_active: rgb(28, 44, 68),   // #1C2C44 selected row wash
    thumb_mat: rgb(18, 21, 26),        // #12151A proof mat
    footer_bg: rgb(16, 19, 24),        // #101318 deep telemetry bar

    hairline: rgb(41, 48, 60),      // #29303C structural 1px divider
    row_divider: rgb(31, 36, 46),   // #1F242E barely-there ledger rule
    border: rgb(56, 65, 81),        // #384151 resting control outline
    border_hover: rgb(82, 95, 117), // #525F75 hovered outline

    ink_primary: rgb(236, 240, 246),   // #ECF0F6 crisp archival snow
    ink_secondary: rgb(164, 174, 189), // #A4AEBD readable secondary
    ink_muted: rgb(110, 121, 138),     // #6E798A paths, timestamps, hints
    ink_disabled: rgb(76, 85, 99),

    accent: rgb(91, 155, 255),    // #5B9BFF Luminous Cobalt Blueprint
    accent_btn: rgb(42, 91, 174), // #2A5BAE high-contrast cobalt fill
    accent_btn_hover: rgb(53, 106, 196), // #356AC4
    accent_btn_down: rgb(33, 73, 142), // #21498E
    accent_ink: rgb(255, 255, 255),
    accent_soft: rgb(28, 44, 68), // #1C2C44 active chip wash

    highlight_bg: rgb(112, 72, 12),    // #70480C darkroom amber loupe
    highlight_ink: rgb(254, 243, 199), // #FEF3C7
    highlight_palette: [
        (rgb(112, 72, 12), rgb(254, 243, 199)), // 0: Darkroom Amber
        (rgb(12, 74, 110), rgb(224, 242, 254)), // 1: Deep Cyan
        (rgb(20, 83, 45), rgb(220, 252, 231)),  // 2: Deep Mint
        (rgb(136, 19, 55), rgb(255, 228, 230)), // 3: Deep Rose
        (rgb(76, 29, 149), rgb(237, 233, 254)), // 4: Deep Lavender
    ],
    highlight_pdf_rgb: [
        (250, 204, 21),
        (56, 189, 248),
        (74, 222, 128),
        (251, 113, 133),
        (167, 139, 250),
    ],

    status_ok: rgb(52, 211, 153),   // #34D399
    status_warn: rgb(251, 191, 36), // #FBBF24
    danger: rgb(220, 38, 38),       // #DC2626
    danger_hover: rgb(185, 28, 28),
    danger_soft: rgb(52, 24, 28),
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
