//! Pure-Rust image dimension and EXIF metadata parser (PNG, JPEG, BMP, GIF, WEBP).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Extracted visual dimensions and EXIF capture metadata for an image file.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageMetadata {
    /// Image width in pixels (`0` if unknown).
    pub width: u32,
    /// Image height in pixels (`0` if unknown).
    pub height: u32,
    /// Capture timestamp from EXIF `DateTimeOriginal` or `DateTime` (e.g. `2026:12:19 10:00:00`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_at: Option<String>,
    /// Camera make/model from EXIF IFD0 if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
}

/// Reads the header of an image file (up to 128 KiB) and extracts dimensions and EXIF metadata.
pub fn parse_image_file(path: &Path) -> Option<ImageMetadata> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::with_capacity(16 * 1024);
    file.take(128 * 1024).read_to_end(&mut buf).ok()?;
    parse_image_bytes(&buf)
}

/// Parses image dimensions and JPEG EXIF metadata from leading image bytes.
pub fn parse_image_bytes(data: &[u8]) -> Option<ImageMetadata> {
    if data.len() >= 24 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        return parse_png(data);
    }
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        return parse_jpeg(data);
    }
    if data.len() >= 26 && &data[0..2] == b"BM" {
        return parse_bmp(data);
    }
    if data.len() >= 10 && (&data[0..6] == b"GIF87a" || &data[0..6] == b"GIF89a") {
        let width = u16::from_le_bytes([data[6], data[7]]) as u32;
        let height = u16::from_le_bytes([data[8], data[9]]) as u32;
        return Some(ImageMetadata {
            width,
            height,
            taken_at: None,
            camera: None,
        });
    }
    if data.len() >= 30 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return parse_webp(data);
    }
    None
}

fn parse_png(data: &[u8]) -> Option<ImageMetadata> {
    if &data[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    Some(ImageMetadata {
        width,
        height,
        taken_at: None,
        camera: None,
    })
}

fn parse_bmp(data: &[u8]) -> Option<ImageMetadata> {
    let width = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
    let height = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
    Some(ImageMetadata {
        width,
        height,
        taken_at: None,
        camera: None,
    })
}

fn parse_webp(data: &[u8]) -> Option<ImageMetadata> {
    let chunk = &data[12..16];
    if chunk == b"VP8X" && data.len() >= 30 {
        let w = 1 + (data[24] as u32 | ((data[25] as u32) << 8) | ((data[26] as u32) << 16));
        let h = 1 + (data[27] as u32 | ((data[28] as u32) << 8) | ((data[29] as u32) << 16));
        return Some(ImageMetadata {
            width: w,
            height: h,
            taken_at: None,
            camera: None,
        });
    }
    if chunk == b"VP8 " && data.len() >= 30 {
        let w = (u16::from_le_bytes([data[26], data[27]]) & 0x3FFF) as u32;
        let h = (u16::from_le_bytes([data[28], data[29]]) & 0x3FFF) as u32;
        return Some(ImageMetadata {
            width: w,
            height: h,
            taken_at: None,
            camera: None,
        });
    }
    if chunk == b"VP8L" && data.len() >= 25 && data[20] == 0x2F {
        let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
        let w = (bits & 0x3FFF) + 1;
        let h = ((bits >> 14) & 0x3FFF) + 1;
        return Some(ImageMetadata {
            width: w,
            height: h,
            taken_at: None,
            camera: None,
        });
    }
    None
}

fn parse_jpeg(data: &[u8]) -> Option<ImageMetadata> {
    let mut meta = ImageMetadata::default();
    let mut i = 2usize;

    while i + 3 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;

        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if i + 1 >= data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            break;
        }
        let payload = &data[i + 2..i + seg_len];

        // SOF0 / SOF1 / SOF2 frame headers carry dimensions.
        if matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        ) && payload.len() >= 5
            && meta.width == 0
        {
            meta.height = u16::from_be_bytes([payload[1], payload[2]]) as u32;
            meta.width = u16::from_be_bytes([payload[3], payload[4]]) as u32;
        }

        // APP1 Exif header
        if marker == 0xE1 && payload.len() > 14 && &payload[0..6] == b"Exif\0\0" {
            parse_exif_tiff(&payload[6..], &mut meta);
        }

        i += seg_len;
    }

    if meta.width > 0 || meta.height > 0 || meta.taken_at.is_some() || meta.camera.is_some() {
        Some(meta)
    } else {
        None
    }
}

fn parse_exif_tiff(tiff: &[u8], meta: &mut ImageMetadata) {
    if tiff.len() < 8 {
        return;
    }
    let little = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let s = tiff.get(off..off + 2)?;
        Some(if little {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let s = tiff.get(off..off + 4)?;
        Some(if little {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        })
    };

    if read_u16(2) != Some(42) {
        return;
    }
    let Some(ifd0_off) = read_u32(4).map(|v| v as usize) else {
        return;
    };

    let mut make: Option<String> = None;
    let mut model: Option<String> = None;
    let mut exif_ifd_off: Option<usize> = None;

    scan_ifd(tiff, ifd0_off, little, |tag, val_bytes| match tag {
        0x010F => make = decode_ascii_exif(val_bytes),
        0x0110 => model = decode_ascii_exif(val_bytes),
        0x0132 if meta.taken_at.is_none() => meta.taken_at = decode_ascii_exif(val_bytes),
        0x8769 if val_bytes.len() >= 4 => {
            let off = if little {
                u32::from_le_bytes([val_bytes[0], val_bytes[1], val_bytes[2], val_bytes[3]])
            } else {
                u32::from_be_bytes([val_bytes[0], val_bytes[1], val_bytes[2], val_bytes[3]])
            };
            exif_ifd_off = Some(off as usize);
        }
        _ => {}
    });

    if let Some(sub_off) = exif_ifd_off {
        scan_ifd(tiff, sub_off, little, |tag, val_bytes| {
            if tag == 0x9003 {
                if let Some(dt) = decode_ascii_exif(val_bytes) {
                    meta.taken_at = Some(dt);
                }
            }
        });
    }

    meta.camera = match (make, model) {
        (Some(mk), Some(md)) => {
            if md.to_lowercase().starts_with(&mk.to_lowercase()) {
                Some(md)
            } else {
                Some(format!("{mk} {md}"))
            }
        }
        (Some(mk), None) => Some(mk),
        (None, Some(md)) => Some(md),
        (None, None) => None,
    };
}

fn scan_ifd<F: FnMut(u16, &[u8])>(tiff: &[u8], offset: usize, little: bool, mut on_entry: F) {
    let Some(cnt_slice) = tiff.get(offset..offset + 2) else {
        return;
    };
    let count = if little {
        u16::from_le_bytes([cnt_slice[0], cnt_slice[1]]) as usize
    } else {
        u16::from_be_bytes([cnt_slice[0], cnt_slice[1]]) as usize
    };

    for idx in 0..count.min(128) {
        let entry_off = offset + 2 + idx * 12;
        let Some(e) = tiff.get(entry_off..entry_off + 12) else {
            break;
        };
        let tag = if little {
            u16::from_le_bytes([e[0], e[1]])
        } else {
            u16::from_be_bytes([e[0], e[1]])
        };
        let dtype = if little {
            u16::from_le_bytes([e[2], e[3]])
        } else {
            u16::from_be_bytes([e[2], e[3]])
        };
        let num = if little {
            u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize
        } else {
            u32::from_be_bytes([e[4], e[5], e[6], e[7]]) as usize
        };

        let unit_size = match dtype {
            1 | 2 | 6 | 7 => 1usize,
            3 | 8 => 2usize,
            4 | 9 | 11 => 4usize,
            5 | 10 | 12 => 8usize,
            _ => continue,
        };
        let total_bytes = num.saturating_mul(unit_size);
        let val_slice = if total_bytes <= 4 {
            &e[8..8 + total_bytes]
        } else {
            let val_off = if little {
                u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize
            } else {
                u32::from_be_bytes([e[8], e[9], e[10], e[11]]) as usize
            };
            match tiff.get(val_off..val_off.saturating_add(total_bytes)) {
                Some(s) => s,
                None => continue,
            }
        };
        on_entry(tag, val_slice);
    }
}

fn decode_ascii_exif(raw: &[u8]) -> Option<String> {
    let trimmed = raw
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect::<Vec<_>>();
    let s = String::from_utf8_lossy(&trimmed).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_and_bmp_dimensions() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let meta = parse_image_bytes(&png).expect("png meta");
        assert_eq!(meta.width, 1920);
        assert_eq!(meta.height, 1080);

        let mut bmp = vec![0u8; 26];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[18..22].copy_from_slice(&640i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&480i32.to_le_bytes());
        let bmeta = parse_image_bytes(&bmp).expect("bmp meta");
        assert_eq!(bmeta.width, 640);
        assert_eq!(bmeta.height, 480);
    }

    #[test]
    fn parses_jpeg_dimensions_and_exif_fields() {
        // Construct minimal valid JPEG with APP1 Exif (Make + DateTime) + SOF0 (800x600).
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset = 8
        tiff.extend_from_slice(&2u16.to_le_bytes()); // 2 entries

        // Data area starts at 8 + 2 + 2*12 + 4 = 38
        let make_str = b"Canon\0";
        let dt_str = b"2026:12:19 18:30:00\0";
        let make_off: u32 = 38;
        let dt_off: u32 = make_off + make_str.len() as u32;

        // Entry 1: Make (0x010F), ASCII (2)
        tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(make_str.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&make_off.to_le_bytes());

        // Entry 2: DateTime (0x0132), ASCII (2)
        tiff.extend_from_slice(&0x0132u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(dt_str.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&dt_off.to_le_bytes());

        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0
        tiff.extend_from_slice(make_str);
        tiff.extend_from_slice(dt_str);

        let mut jpg = vec![0xFF, 0xD8];
        // APP1 segment
        let app1_len = (2 + 6 + tiff.len()) as u16;
        jpg.extend_from_slice(&[0xFF, 0xE1]);
        jpg.extend_from_slice(&app1_len.to_be_bytes());
        jpg.extend_from_slice(b"Exif\0\0");
        jpg.extend_from_slice(&tiff);
        // SOF0 segment (800x600)
        jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        jpg.extend_from_slice(&600u16.to_be_bytes());
        jpg.extend_from_slice(&800u16.to_be_bytes());
        jpg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        jpg.extend_from_slice(&[0xFF, 0xD9]);

        let meta = parse_image_bytes(&jpg).expect("jpeg meta");
        assert_eq!(meta.width, 800);
        assert_eq!(meta.height, 600);
        assert_eq!(meta.camera.as_deref(), Some("Canon"));
        assert_eq!(meta.taken_at.as_deref(), Some("2026:12:19 18:30:00"));
    }
}
