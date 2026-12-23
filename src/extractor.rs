//! Text format routing and encoding-aware text extraction.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use encoding_rs::{GB18030, UTF_16BE, UTF_16LE, WINDOWS_1252};

use crate::errkind::{AppError, ErrorKind};

/// Default per-file read limit (8 MiB) to bound memory usage and prevent OOM on huge files.
pub const DEFAULT_MAX_BYTES: usize = 8 * 1024 * 1024;

/// Number of leading bytes inspected for NUL bytes when rejecting binary files.
const BINARY_SNIFF_LEN: usize = 8192;

/// Built-in text and source-code extensions supported without external subprocesses.
pub const TEXT_EXTENSIONS: &[&str] = &[
    ".txt",
    ".md",
    ".markdown",
    ".mdown",
    ".mdx",
    ".rst",
    ".log",
    ".csv",
    ".tsv",
    ".json",
    ".jsonl",
    ".geojson",
    ".topojson",
    ".yaml",
    ".yml",
    ".toml",
    ".ini",
    ".cfg",
    ".conf",
    ".cnf",
    ".config",
    ".env",
    ".prop",
    ".inf",
    ".xml",
    ".html",
    ".htm",
    ".wxml",
    ".kml",
    ".gml",
    ".gpx",
    ".osm",
    ".css",
    ".scss",
    ".less",
    ".c",
    ".h",
    ".cc",
    ".cpp",
    ".cxx",
    ".hpp",
    ".hh",
    ".hxx",
    ".ipp",
    ".cu",
    ".cuh",
    ".cs",
    ".java",
    ".kt",
    ".kts",
    ".scala",
    ".go",
    ".rs",
    ".py",
    ".rb",
    ".php",
    ".asp",
    ".aspx",
    ".js",
    ".jsx",
    ".ts",
    ".tsx",
    ".vue",
    ".svelte",
    ".coffee",
    ".lua",
    ".pl",
    ".r",
    ".m",
    ".swift",
    ".awk",
    ".sql",
    ".sh",
    ".bash",
    ".zsh",
    ".ps1",
    ".bat",
    ".cmd",
    ".asm",
    ".s",
    ".proto",
    ".gradle",
    ".cmake",
    ".mk",
    ".ninja",
    ".dockerfile",
    ".tex",
    ".bib",
    ".srt",
    ".lrc",
    ".ass",
    ".vtt",
    ".sub",
    ".mpl",
    ".patch",
    ".diff",
    ".mht",
    ".mhtml",
    ".dxf",
    ".ifc",
    ".step",
    ".stp",
    ".kicad_sch",
    ".kicad_pcb",
    ".pem",
    ".crt",
    ".example",
    ".bnf",
    ".lex",
    ".pri",
    ".rc",
    ".def",
    ".inc",
    ".tpl",
    ".gyp",
    ".gypi",
    ".vcproj",
    ".vcxproj",
    ".pbxproj",
    ".iml",
    ".nanorc",
    ".lock",
];

/// Extensionless filenames treated as plain text documents.
pub const SPECIAL_TEXT_NAMES: &[&str] = &[
    "README",
    "LICENSE",
    "Makefile",
    "Dockerfile",
    ".gitignore",
    ".env",
];

/// Kind of extractor routed for a given file path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractorKind {
    /// Built-in plain-text and source-code extractor.
    Text,
    /// Office Open XML extractor (routed to subprocess in M4).
    Office,
    /// PDF document extractor (routed to subprocess in M4).
    Pdf,
    /// Archive container extractor (routed to subprocess in M4).
    Archive,
    /// Image OCR and EXIF/dimension metadata extractor (routed to subprocess in M5).
    Image,
}

/// Output produced by extracting text from a file or byte slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedText {
    /// Decoded UTF-8 text content.
    pub text: String,
    /// Detected character encoding label.
    pub encoding: &'static str,
    /// Whether the source file exceeded `max_bytes` and was truncated.
    pub truncated: bool,
}

/// Resolves which extractor handles `path`, returning `None` for unsupported formats.
pub fn route_extractor(path: &Path) -> Option<ExtractorKind> {
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if SPECIAL_TEXT_NAMES
        .iter()
        .any(|special| file_name.eq_ignore_ascii_case(special))
        || file_name.to_ascii_uppercase().starts_with("README")
    {
        return Some(ExtractorKind::Text);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))?;

    if TEXT_EXTENSIONS.contains(&ext.as_str()) {
        return Some(ExtractorKind::Text);
    }

    match ext.as_str() {
        ".docx" | ".xlsx" | ".pptx" | ".docm" | ".xlsm" | ".pptm" | ".doc" | ".xls" | ".xlsb"
        | ".ppt" | ".wps" | ".et" | ".dps" | ".odt" | ".ods" | ".odp" | ".ofd" | ".xmind"
        | ".epub" | ".mobi" | ".azw3" | ".prc" | ".chm" | ".rtf" | ".msg" | ".eml" | ".ipynb"
        | ".sqlite" | ".sqlite3" => Some(ExtractorKind::Office),
        ".pdf" => Some(ExtractorKind::Pdf),
        ".zip" | ".7z" | ".tar" | ".tgz" | ".gz" | ".rar" => Some(ExtractorKind::Archive),
        ".png" | ".jpg" | ".jpeg" | ".bmp" | ".tif" | ".tiff" | ".gif" | ".webp" => {
            Some(ExtractorKind::Image)
        }
        _ => None,
    }
}

/// Reports whether `path` is handled by the built-in plain-text extractor.
pub fn is_text_like(path: &Path) -> bool {
    matches!(route_extractor(path), Some(ExtractorKind::Text))
}

/// Decodes raw bytes into UTF-8 text using BOM, UTF-8, GB18030, and Windows-1252 fallback.
pub fn decode_bytes(raw: &[u8]) -> Result<(String, &'static str), AppError> {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8_lossy(rest).into_owned();
        return Ok((text, "utf-8-bom"));
    }

    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        let (decoded, _, _) = UTF_16LE.decode(rest);
        return Ok((decoded.into_owned(), "utf-16le"));
    }

    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        let (decoded, _, _) = UTF_16BE.decode(rest);
        return Ok((decoded.into_owned(), "utf-16be"));
    }

    let sniff_len = raw.len().min(BINARY_SNIFF_LEN);
    if raw[..sniff_len].contains(&0u8) {
        return Err(AppError::new(
            ErrorKind::Unsupported,
            "binary file detected (NUL byte in header)",
        ));
    }

    if let Ok(utf8) = std::str::from_utf8(raw) {
        return Ok((utf8.to_string(), "utf-8"));
    }

    let (gb_decoded, _, gb_had_errors) = GB18030.decode(raw);
    if !gb_had_errors {
        return Ok((gb_decoded.into_owned(), "gb18030"));
    }

    let (cp_decoded, _, _) = WINDOWS_1252.decode(raw);
    Ok((cp_decoded.into_owned(), "cp1252"))
}

/// Reads and decodes a text file up to `max_bytes`, truncating and tagging oversized files.
pub fn extract_text_file(path: &Path, max_bytes: usize) -> Result<ExtractedText, AppError> {
    let file = File::open(path)
        .map_err(|err| AppError::with_source(ErrorKind::Io, "open text file failed", err))?;

    let read_cap = max_bytes.saturating_add(1);
    let mut raw = Vec::with_capacity(read_cap.min(64 * 1024));
    file.take(read_cap as u64)
        .read_to_end(&mut raw)
        .map_err(|err| AppError::with_source(ErrorKind::Io, "read text file failed", err))?;

    let truncated = raw.len() > max_bytes;
    if truncated {
        raw.truncate(max_bytes);
    }

    let (mut text, encoding) = decode_bytes(&raw)?;
    if truncated {
        text.push_str("\n[truncated]");
    }

    Ok(ExtractedText {
        text,
        encoding,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "wispseek-extract-{label}-{}-{nanos}.txt",
            std::process::id()
        ))
    }

    #[test]
    fn decodes_five_character_encodings() {
        // 1. UTF-8 without BOM
        let (t1, e1) = decode_bytes("hello 机器学习".as_bytes()).expect("utf-8");
        assert_eq!(t1, "hello 机器学习");
        assert_eq!(e1, "utf-8");

        // 2. UTF-8 with BOM
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice("bom 内容".as_bytes());
        let (t2, e2) = decode_bytes(&utf8_bom).expect("utf-8-bom");
        assert_eq!(t2, "bom 内容");
        assert_eq!(e2, "utf-8-bom");

        // 3. UTF-16LE with BOM
        let mut utf16le = vec![0xFF, 0xFE];
        for unit in "你好UTF16".encode_utf16() {
            utf16le.extend_from_slice(&unit.to_le_bytes());
        }
        let (t3, e3) = decode_bytes(&utf16le).expect("utf-16le");
        assert_eq!(t3, "你好UTF16");
        assert_eq!(e3, "utf-16le");

        // 4. GB18030
        let (gb_bytes, _, had_err) = GB18030.encode("中文检索测试");
        assert!(!had_err);
        let (t4, e4) = decode_bytes(&gb_bytes).expect("gb18030");
        assert_eq!(t4, "中文检索测试");
        assert_eq!(e4, "gb18030");

        // 5. CP1252 (0x80 = '€', invalid in UTF-8 and GB18030 single byte)
        let cp1252_bytes = b"Price: \x80 99 caf\xe9";
        let (t5, e5) = decode_bytes(cp1252_bytes).expect("cp1252");
        assert_eq!(t5, "Price: € 99 café");
        assert_eq!(e5, "cp1252");
    }

    #[test]
    fn rejects_binary_with_nul_byte_as_unsupported() {
        let bin = b"ELF\x00\x01\x02\x03binary payload";
        let err = decode_bytes(bin).expect_err("binary must fail");
        assert_eq!(err.kind, ErrorKind::Unsupported);
    }

    #[test]
    fn truncates_and_marks_oversized_files() {
        let path = temp_file_path("trunc");
        fs::write(&path, "abcdefghij1234567890").expect("write temp file");

        let extracted = extract_text_file(&path, 10).expect("extract truncated");
        assert!(extracted.truncated);
        assert!(extracted.text.starts_with("abcdefghij"));
        assert!(extracted.text.ends_with("\n[truncated]"));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn routes_special_names_and_extensions() {
        assert_eq!(
            route_extractor(Path::new("README")),
            Some(ExtractorKind::Text)
        );
        assert_eq!(
            route_extractor(Path::new("notes.md")),
            Some(ExtractorKind::Text)
        );
        assert_eq!(
            route_extractor(Path::new("report.docx")),
            Some(ExtractorKind::Office)
        );
        assert_eq!(
            route_extractor(Path::new("spec.pdf")),
            Some(ExtractorKind::Pdf)
        );
        assert_eq!(route_extractor(Path::new("movie.mp4")), None);
    }
}
