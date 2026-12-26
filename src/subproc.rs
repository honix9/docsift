//! Isolated subprocess protocol (SPEC 3.4) and multi-format/OCR extractors.

use std::fs::File;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use calamine::{open_workbook_auto, Reader as CalamineReader};
use flate2::read::GzDecoder;
use quick_xml::events::Event as XmlEvent;
use quick_xml::Reader as XmlReader;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::errkind::{AppError, ErrorKind};
use crate::extractor::{decode_bytes, is_text_like, route_extractor, ExtractorKind};
use crate::media::{parse_image_file, ImageMetadata};

/// Default subprocess execution timeout (30 seconds per SPEC 3.1).
pub const DEFAULT_SUBPROC_TIMEOUT: Duration = Duration::from_secs(30);

/// Default per-subprocess memory ceiling (1 GiB per SPEC 3.1).
pub const DEFAULT_SUBPROC_MEM_LIMIT: usize = 1024 * 1024 * 1024;

/// Maximum allowed framed JSON message size (32 MiB).
const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// Maximum allowed decompression ratio for archive entries before rejecting as a zip bomb.
const MAX_ZIP_COMPRESSION_RATIO: u64 = 100;

/// Maximum pages rendered for offline OCR on scanned PDFs to keep indexing bounded.
#[cfg(windows)]
const MAX_PDF_OCR_PAGES: u32 = 30;

/// Single-task extraction request sent over stdin using 4-byte LE length framing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractRequest {
    /// Task identifier (`"extract"`).
    pub task: String,
    /// Absolute path to the target file.
    pub path: String,
    /// Maximum extracted text byte limit.
    pub max_bytes: usize,
}

/// Optional metadata returned alongside extracted document text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractMeta {
    /// Extractor engine name (e.g. `ooxml`, `calamine`, `ole2`, `ofd`, `xmind`, `lopdf`, `winrt-pdf-ocr`, `zip`, `7z`, `tar`).
    pub engine: String,
    /// Optional page or slide count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    /// Optional archive inner entries (`archive.zip!/inner.txt`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<ArchiveEntry>,
    /// Optional image dimensions and EXIF metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_meta: Option<ImageMetadata>,
}

/// Extracted text for a single file located inside an archive container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntry {
    /// Virtual display path formatted as `<archive>!/<inner>`.
    pub virtual_path: String,
    /// Extracted UTF-8 text of the archive member.
    pub text: String,
}

/// Structured error object returned inside an [`ExtractResponse`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractErrorPayload {
    /// Error category (`parse`, `timeout`, `unsupported`, `io`, `no_text`, `internal`).
    pub kind: String,
    /// Human-readable error explanation.
    pub message: String,
}

/// Response returned over stdout by the isolated extractor worker subprocess.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractResponse {
    /// Whether extraction succeeded.
    pub ok: bool,
    /// Extracted plain text when `ok == true`.
    #[serde(default)]
    pub text: String,
    /// Extraction metadata.
    #[serde(default)]
    pub meta: ExtractMeta,
    /// Structured error details when `ok == false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ExtractErrorPayload>,
}

/// Writes a 4-byte little-endian length-prefixed UTF-8 JSON frame to `writer`.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let payload =
        serde_json::to_vec(value).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame exceeds u32 length"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()
}

/// Reads a 4-byte little-endian length-prefixed UTF-8 JSON frame from `reader`.
pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(reader: &mut R) -> io::Result<T> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid frame length: {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    serde_json::from_slice(&payload).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Builds a `Command` that never flashes a console window when spawned from a Windows GUI process.
fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Executes a single framed extraction request inside a fresh isolated worker subprocess.
pub fn run_subprocess_extract(
    worker_exe: &Path,
    file_path: &Path,
    max_bytes: usize,
    timeout: Duration,
) -> Result<ExtractResponse, AppError> {
    let req = ExtractRequest {
        task: "extract".to_string(),
        path: file_path.to_string_lossy().into_owned(),
        max_bytes,
    };

    let mut child = background_command(worker_exe)
        .arg("--extract-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            AppError::with_source(ErrorKind::Internal, "spawn extractor worker failed", err)
        })?;

    #[cfg(windows)]
    let _job_guard = attach_windows_memory_job(&child, DEFAULT_SUBPROC_MEM_LIMIT);

    if let Some(mut stdin) = child.stdin.take() {
        if let Err(err) = write_frame(&mut stdin, &req) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::with_source(
                ErrorKind::Internal,
                "write request frame to extractor worker failed",
                err,
            ));
        }
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::new(ErrorKind::Internal, "extractor worker stdout unavailable"))?;
    let reader_handle = thread::spawn(move || {
        let mut r = stdout;
        read_frame::<_, ExtractResponse>(&mut r)
    });

    let deadline = Instant::now() + timeout;
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(AppError::new(
                        ErrorKind::Timeout,
                        format!("extractor worker timed out after {}s", timeout.as_secs()),
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::with_source(
                    ErrorKind::Internal,
                    "wait for extractor worker failed",
                    err,
                ));
            }
        }
    };

    if !exit_status.success() {
        return Err(AppError::new(
            ErrorKind::Internal,
            format!("extractor worker crashed with status {exit_status}"),
        ));
    }

    match reader_handle.join() {
        Ok(Ok(resp)) => Ok(resp),
        Ok(Err(err)) => Err(AppError::with_source(
            ErrorKind::Internal,
            "malformed response frame from extractor worker",
            err,
        )),
        Err(_) => Err(AppError::new(
            ErrorKind::Internal,
            "stdout reader thread panicked",
        )),
    }
}

/// Maximum number of extraction requests served by one persistent worker before proactive recycle
/// (prevents unbounded native heap fragmentation inside third-party DLLs such as `pdfium.dll`).
const MAX_TASKS_PER_PERSISTENT_WORKER: usize = 250;

struct LiveWorkerProcess {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<io::Result<ExtractResponse>>,
    #[cfg(windows)]
    _job_guard: Option<JobObjectGuard>,
    handled: usize,
}

impl LiveWorkerProcess {
    fn spawn(worker_exe: &Path) -> Result<Self, AppError> {
        let mut child = background_command(worker_exe)
            .arg("--extract-worker-batch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                AppError::with_source(
                    ErrorKind::Internal,
                    "spawn persistent extractor worker failed",
                    err,
                )
            })?;

        #[cfg(windows)]
        let _job_guard = attach_windows_memory_job(&child, DEFAULT_SUBPROC_MEM_LIMIT);

        let stdin = child.stdin.take().ok_or_else(|| {
            AppError::new(ErrorKind::Internal, "persistent worker stdin unavailable")
        })?;
        let mut stdout = child.stdout.take().ok_or_else(|| {
            AppError::new(ErrorKind::Internal, "persistent worker stdout unavailable")
        })?;

        let (tx, rx) = mpsc::channel();
        thread::spawn(move || loop {
            match read_frame::<_, ExtractResponse>(&mut stdout) {
                Ok(resp) => {
                    if tx.send(Ok(resp)).is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = tx.send(Err(err));
                    break;
                }
            }
        });

        Ok(Self {
            child,
            stdin,
            rx,
            #[cfg(windows)]
            _job_guard,
            handled: 0,
        })
    }

    fn terminate(mut self) {
        // Close stdin first so healthy workers exit cleanly on EOF.
        drop(self.stdin);
        let deadline = Instant::now() + Duration::from_millis(250);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return;
                }
            }
        }
    }

    fn kill_now(mut self) {
        drop(self.stdin);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reusable isolated extractor subprocess that keeps OS crash/OOM/timeout isolation
/// while avoiding per-file `CreateProcessW` and DLL reload overhead during bulk indexing.
pub struct PersistentWorker {
    worker_exe: PathBuf,
    live: Option<LiveWorkerProcess>,
}

impl PersistentWorker {
    /// Creates a lazy persistent worker backed by `worker_exe`.
    pub fn new(worker_exe: PathBuf) -> Self {
        Self {
            worker_exe,
            live: None,
        }
    }

    /// Returns the OS process ID of the currently active worker child, if spawned.
    pub fn current_pid(&self) -> Option<u32> {
        self.live.as_ref().map(|w| w.child.id())
    }

    /// Extracts `file_path` inside the isolated persistent worker with hard timeout protection.
    /// Automatically respawns a fresh worker if a previous file caused a crash, OOM, or timeout,
    /// and proactively recycles after `MAX_TASKS_PER_PERSISTENT_WORKER` files.
    pub fn extract(
        &mut self,
        file_path: &Path,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<ExtractResponse, AppError> {
        if self
            .live
            .as_ref()
            .is_some_and(|w| w.handled >= MAX_TASKS_PER_PERSISTENT_WORKER)
        {
            if let Some(old) = self.live.take() {
                old.terminate();
            }
        }

        if self.live.is_none() {
            self.live = Some(LiveWorkerProcess::spawn(&self.worker_exe)?);
        }

        let req = ExtractRequest {
            task: "extract".to_string(),
            path: file_path.to_string_lossy().into_owned(),
            max_bytes,
        };

        let write_err = {
            let live = self.live.as_mut().expect("worker just initialized");
            write_frame(&mut live.stdin, &req).err()
        };
        if write_err.is_some() {
            // Worker likely died between tasks; respawn once cleanly and retry write.
            if let Some(dead) = self.live.take() {
                dead.kill_now();
            }
            self.live = Some(LiveWorkerProcess::spawn(&self.worker_exe)?);
            let live = self.live.as_mut().expect("worker respawned");
            if let Err(err) = write_frame(&mut live.stdin, &req) {
                if let Some(dead) = self.live.take() {
                    dead.kill_now();
                }
                return Err(AppError::with_source(
                    ErrorKind::Internal,
                    "write request frame to persistent worker failed",
                    err,
                ));
            }
        }

        let recv_res = {
            let live = self.live.as_ref().expect("worker active");
            live.rx.recv_timeout(timeout)
        };

        match recv_res {
            Ok(Ok(resp)) => {
                if let Some(live) = self.live.as_mut() {
                    live.handled += 1;
                }
                Ok(resp)
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(hung) = self.live.take() {
                    hung.kill_now();
                }
                Err(AppError::new(
                    ErrorKind::Timeout,
                    format!("extractor worker timed out after {}s", timeout.as_secs()),
                ))
            }
            Ok(Err(err)) => {
                if let Some(dead) = self.live.take() {
                    dead.kill_now();
                }
                Err(AppError::with_source(
                    ErrorKind::Internal,
                    "persistent extractor worker crashed or closed stream",
                    err,
                ))
            }
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(dead) = self.live.take() {
                    dead.kill_now();
                }
                Err(AppError::new(
                    ErrorKind::Internal,
                    "persistent extractor worker terminated unexpectedly",
                ))
            }
        }
    }
}

impl Drop for PersistentWorker {
    fn drop(&mut self) {
        if let Some(live) = self.live.take() {
            live.terminate();
        }
    }
}

/// Entrypoint executed when `wispseek --extract-worker` is launched as an isolated subprocess.
pub fn run_worker_stdio() -> i32 {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();

    let req: ExtractRequest = match read_frame(&mut stdin) {
        Ok(r) => r,
        Err(err) => {
            let resp = err_response("parse", format!("invalid request frame: {err}"));
            let _ = write_frame(&mut stdout, &resp);
            return 0;
        }
    };

    let resp = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_extraction(Path::new(&req.path), req.max_bytes)
    }))
    .unwrap_or_else(|_| err_response("internal", "extractor panicked safely"));
    if write_frame(&mut stdout, &resp).is_err() {
        return 1;
    }
    0
}

/// Persistent batch worker entrypoint (`wispseek --extract-worker-batch`).
/// Serves framed requests sequentially over stdio until stdin reaches EOF.
pub fn run_worker_batch_stdio() -> i32 {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();

    loop {
        let req: ExtractRequest = match read_frame(&mut stdin) {
            Ok(r) => r,
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return 0,
            Err(err) => {
                let resp = err_response("parse", format!("invalid request frame: {err}"));
                let _ = write_frame(&mut stdout, &resp);
                return 0;
            }
        };

        let resp = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dispatch_extraction(Path::new(&req.path), req.max_bytes)
        }))
        .unwrap_or_else(|_| err_response("internal", "extractor panicked safely"));

        if write_frame(&mut stdout, &resp).is_err() {
            return 1;
        }
    }
}

/// Executes the format-specific extraction inside the worker process without panicking.
pub fn dispatch_extraction(path: &Path, max_bytes: usize) -> ExtractResponse {
    if !path.exists() {
        return err_response("io", format!("file not found: {}", path.display()));
    }

    match route_extractor(path) {
        Some(ExtractorKind::Office) => extract_office(path, max_bytes),
        Some(ExtractorKind::Pdf) => extract_pdf(path, max_bytes),
        Some(ExtractorKind::Archive) => extract_archive(path, max_bytes),
        Some(ExtractorKind::Image) => extract_image(path, max_bytes),
        Some(ExtractorKind::Text) => match crate::extractor::extract_text_file(path, max_bytes) {
            Ok(res) => ok_response(res.text, "text", None),
            Err(err) => err_response(err.kind.as_str(), err.to_string()),
        },
        None => err_response("unsupported", "format not supported by worker"),
    }
}

fn ok_response(text: String, engine: &str, pages: Option<usize>) -> ExtractResponse {
    ExtractResponse {
        ok: true,
        text,
        meta: ExtractMeta {
            engine: engine.to_string(),
            pages,
            entries: Vec::new(),
            image_meta: None,
        },
        error: None,
    }
}

fn err_response(kind: &str, message: impl Into<String>) -> ExtractResponse {
    ExtractResponse {
        ok: false,
        text: String::new(),
        meta: ExtractMeta::default(),
        error: Some(ExtractErrorPayload {
            kind: kind.to_string(),
            message: message.into(),
        }),
    }
}

fn has_zip_magic(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic[..2] == b"PK"
}

/// Extracts plain text from Office, legacy Office/WPS, ODF, OFD, XMind, EPUB, RTF, EML, and MSG.
pub fn extract_office(path: &Path, max_bytes: usize) -> ExtractResponse {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "rtf" => return extract_rtf(path, max_bytes),
        "eml" => return extract_eml(path, max_bytes),
        "ipynb" => return extract_ipynb(path, max_bytes),
        "sqlite" | "sqlite3" => return extract_sqlite(path, max_bytes),
        "mobi" | "azw3" | "prc" => return extract_mobi(path, max_bytes),
        "chm" => return extract_chm(path, max_bytes),
        "xls" | "xlsb" => return extract_spreadsheet_calamine(path, max_bytes),
        "xlsx" | "xlsm" | "ods" => {
            let cal = extract_spreadsheet_calamine(path, max_bytes);
            if cal.ok && !cal.text.trim().is_empty() {
                return cal;
            }
        }
        "et" => {
            let cal = extract_spreadsheet_calamine(path, max_bytes);
            if cal.ok && !cal.text.trim().is_empty() {
                return cal;
            }
            if !has_zip_magic(path) {
                return cal;
            }
        }
        "doc" | "wps" if !has_zip_magic(path) => return extract_ole_doc(path, max_bytes),
        "ppt" | "dps" if !has_zip_magic(path) => return extract_ole_ppt(path, max_bytes),
        "msg" => return extract_ole_msg(path, max_bytes),
        _ => {}
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open document failed: {err}")),
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(a) => a,
        Err(err) => {
            return err_response("parse", format!("corrupted document zip container: {err}"))
        }
    };

    let eff_ext = match ext.as_str() {
        "wps" => "docx",
        "et" => "xlsx",
        "dps" => "pptx",
        other => other,
    };

    if eff_ext == "xmind" {
        return extract_xmind_zip(&mut archive, max_bytes);
    }

    extract_zip_xml_document(&mut archive, eff_ext, max_bytes)
}

fn extract_zip_xml_document<R: Read + io::Seek>(
    archive: &mut ZipArchive<R>,
    ext: &str,
    max_bytes: usize,
) -> ExtractResponse {
    let mut target_parts: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        let name_low = name.to_ascii_lowercase();
        let include = match ext {
            "docx" | "docm" => {
                name == "word/document.xml"
                    || (name.starts_with("word/header") && name.ends_with(".xml"))
                    || (name.starts_with("word/footer") && name.ends_with(".xml"))
                    || name == "word/footnotes.xml"
            }
            "xlsx" | "xlsm" => {
                name == "xl/sharedStrings.xml"
                    || (name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml"))
            }
            "pptx" | "pptm" => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
            "odt" | "ods" | "odp" => name == "content.xml",
            "ofd" => {
                (name_low.ends_with("/content.xml") || name_low == "content.xml")
                    && !name_low.contains("res.xml")
            }
            "epub" => {
                name_low.ends_with(".xhtml")
                    || name_low.ends_with(".html")
                    || name_low.ends_with(".htm")
            }
            _ => false,
        };
        if include {
            target_parts.push(name);
        }
    }
    // Natural sort so slide2.xml precedes slide10.xml and Page_2 precedes Page_10
    target_parts.sort_by(|a, b| {
        let num = |s: &str| -> u64 {
            s.rsplit(|c: char| !c.is_ascii_digit())
                .find(|seg| !seg.is_empty())
                .and_then(|d| d.parse::<u64>().ok())
                .unwrap_or(0)
        };
        num(a).cmp(&num(b)).then_with(|| a.cmp(b))
    });

    if target_parts.is_empty() {
        return err_response(
            "parse",
            "no recognizable document XML/HTML text parts found",
        );
    }

    let mut out = String::new();
    let multi_part = target_parts.len() > 1;
    for (idx, part_name) in target_parts.iter().enumerate() {
        if out.len() >= max_bytes {
            break;
        }
        let Ok(entry) = archive.by_name(part_name) else {
            continue;
        };
        if is_zip_bomb(entry.size(), entry.compressed_size(), max_bytes) {
            return err_response("unsupported", "document XML entry rejected as zip bomb");
        }
        let mut bytes = Vec::new();
        if entry
            .take((max_bytes.saturating_sub(out.len()).saturating_add(4096)) as u64)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return err_response("parse", format!("failed to read part {part_name}"));
        }
        let extracted_part = if ext == "epub" {
            Ok(strip_html_tags(&String::from_utf8_lossy(&bytes)))
        } else {
            extract_xml_text(&bytes, ext)
        };
        match extracted_part {
            Ok(part_text) => {
                if !part_text.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    if multi_part && matches!(ext, "pptx" | "pptm") {
                        out.push_str(&format!("--- [幻灯片 {}] ---\n", idx + 1));
                    } else if multi_part && ext == "ofd" {
                        out.push_str(&format!("--- [第 {} 页] ---\n", idx + 1));
                    }
                    out.push_str(&part_text);
                }
            }
            Err(msg) => return err_response("parse", msg),
        }
    }

    truncate_utf8(&mut out, max_bytes);
    let engine = match ext {
        "odt" | "ods" | "odp" => "odf",
        "ofd" => "ofd",
        "epub" => "epub",
        _ => "ooxml",
    };
    ok_response(out, engine, Some(target_parts.len()))
}

fn extract_xmind_zip<R: Read + io::Seek>(
    archive: &mut ZipArchive<R>,
    max_bytes: usize,
) -> ExtractResponse {
    if let Ok(entry) = archive.by_name("content.json") {
        if is_zip_bomb(entry.size(), entry.compressed_size(), max_bytes) {
            return err_response("unsupported", "xmind content.json rejected as zip bomb");
        }
        let mut raw = Vec::new();
        if entry.take(max_bytes as u64).read_to_end(&mut raw).is_ok() {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&raw) {
                let mut out = String::new();
                collect_xmind_json_text(&val, &mut out, max_bytes);
                truncate_utf8(&mut out, max_bytes);
                return ok_response(out.trim().to_string(), "xmind", Some(1));
            }
        }
    }

    if let Ok(entry) = archive.by_name("content.xml") {
        if is_zip_bomb(entry.size(), entry.compressed_size(), max_bytes) {
            return err_response("unsupported", "xmind content.xml rejected as zip bomb");
        }
        let mut raw = Vec::new();
        if entry.take(max_bytes as u64).read_to_end(&mut raw).is_ok() {
            if let Ok(mut text) = extract_xml_text(&raw, "xmind") {
                truncate_utf8(&mut text, max_bytes);
                return ok_response(text, "xmind", Some(1));
            }
        }
    }

    err_response(
        "parse",
        "xmind archive missing readable content.json/content.xml",
    )
}

fn collect_xmind_json_text(val: &serde_json::Value, out: &mut String, max_bytes: usize) {
    if out.len() >= max_bytes {
        return;
    }
    match val {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_xmind_json_text(item, out, max_bytes);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(title) = map.get("title").and_then(serde_json::Value::as_str) {
                let t = title.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
            }
            if let Some(content) = map.get("content").and_then(serde_json::Value::as_str) {
                let t = content.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
            }
            for (k, v) in map {
                if k != "title" && k != "content" {
                    collect_xmind_json_text(v, out, max_bytes);
                }
            }
        }
        _ => {}
    }
}

/// Estimates fixed-width terminal/NSimSun display column width of a Unicode character
/// (CJK / Fullwidth glyphs count as 2 columns; ASCII and narrow glyphs count as 1).
#[inline]
pub fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if ch.is_control() {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}

/// Computes fixed-width display column width of a string.
pub fn str_display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

/// Pads `cell` with trailing spaces to reach `target_w` display columns (never truncates data
/// so full-text search & in-document highlighting never miss a keyword).
fn pad_cell_display(cell: &str, target_w: usize, out: &mut String) {
    let w = str_display_width(cell);
    out.push_str(cell);
    if w < target_w {
        for _ in 0..(target_w - w) {
            out.push(' ');
        }
    }
}

/// Formats tabular rows with true column alignment (` | ` separators + `-+-` header rule)
/// tuned for fixed-width CJK fonts (`NSimSun` / `SimSun`) where ASCII `-`/`+`/`|` are exact 1-col
/// and CJK glyphs are exact 2-col.
pub fn format_aligned_table(rows: &[Vec<String>], max_col_width: usize) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        return String::new();
    }
    let mut widths = vec![2usize; col_count];
    for row in rows.iter().take(400) {
        for (c, cell) in row.iter().enumerate() {
            let w = str_display_width(cell).min(max_col_width);
            if w > widths[c] {
                widths[c] = w;
            }
        }
    }

    let mut out = String::new();
    for (r_idx, row) in rows.iter().enumerate() {
        for (c, &col_w) in widths.iter().enumerate().take(col_count) {
            if c > 0 {
                out.push_str(" | ");
            }
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            if c + 1 == col_count {
                out.push_str(cell);
            } else {
                pad_cell_display(cell, col_w, &mut out);
            }
        }
        out.push('\n');
        if r_idx == 0 && rows.len() > 1 {
            for (c, &w) in widths.iter().enumerate() {
                if c > 0 {
                    out.push_str("-+-");
                }
                for _ in 0..w.max(2) {
                    out.push('-');
                }
            }
            out.push('\n');
        }
    }
    out
}

/// Parses CSV/TSV text (handling quoted commas) into an aligned multi-column table for preview.
pub fn format_csv_as_aligned_table(raw: &str, delimiter: char, max_rows: usize) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for line in raw.lines().take(max_rows) {
        if line.trim().is_empty() {
            continue;
        }
        let mut cells: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                if in_quotes && chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            } else if ch == delimiter && !in_quotes {
                cells.push(cur.trim().replace(['\r', '\n', '\t'], " "));
                cur.clear();
            } else {
                cur.push(ch);
            }
        }
        cells.push(cur.trim().replace(['\r', '\n', '\t'], " "));
        if cells.iter().any(|c| !c.is_empty()) {
            rows.push(cells);
        }
    }
    format_aligned_table(&rows, 28)
}

fn extract_spreadsheet_calamine(path: &Path, max_bytes: usize) -> ExtractResponse {
    let mut wb = match open_workbook_auto(path) {
        Ok(w) => w,
        Err(err) => return err_response("parse", format!("corrupted spreadsheet: {err}")),
    };
    let names = wb.sheet_names();
    let multi_sheet = names.len() > 1;
    let mut out = String::new();
    for sheet in &names {
        if out.len() >= max_bytes {
            break;
        }
        if let Ok(range) = wb.worksheet_range(sheet) {
            let mut rows: Vec<Vec<String>> = Vec::new();
            let mut est_bytes = 0usize;
            for row in range.rows() {
                if out.len() + est_bytes >= max_bytes {
                    break;
                }
                let mut cells: Vec<String> = row
                    .iter()
                    .map(|c| c.to_string().trim().replace(['\r', '\n', '\t'], " "))
                    .collect();
                while cells.last().map(|s| s.is_empty()).unwrap_or(false) {
                    cells.pop();
                }
                if cells.iter().any(|s| !s.is_empty()) {
                    est_bytes += cells.iter().map(|s| s.len() + 4).sum::<usize>() + 8;
                    rows.push(cells);
                }
            }
            if !rows.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                if multi_sheet || !sheet.trim().is_empty() {
                    out.push_str(&format!("--- [工作表: {}] ---\n", sheet.trim()));
                }
                out.push_str(&format_aligned_table(&rows, 28));
            }
        }
    }
    truncate_utf8(&mut out, max_bytes);
    ok_response(out.trim().to_string(), "calamine", Some(names.len()))
}

fn extract_ole_doc(path: &Path, max_bytes: usize) -> ExtractResponse {
    let mut comp = match cfb::open(path) {
        Ok(c) => c,
        Err(err) => return err_response("parse", format!("invalid OLE2 document: {err}")),
    };
    let mut stream_bytes = Vec::new();
    let read_ok = comp
        .open_stream("/WordDocument")
        .or_else(|_| comp.open_stream("WordDocument"))
        .and_then(|s| {
            s.take((max_bytes.saturating_mul(2)) as u64)
                .read_to_end(&mut stream_bytes)
        });
    if read_ok.is_err() || stream_bytes.is_empty() {
        return err_response("parse", "OLE2 document missing WordDocument stream");
    }
    let mut text = extract_ole_readable_runs(&stream_bytes, max_bytes);
    truncate_utf8(&mut text, max_bytes);
    if text.trim().is_empty() {
        return err_response(
            "parse",
            "no readable text found in legacy Word/WPS document",
        );
    }
    ok_response(text, "ole2-doc", Some(1))
}

fn extract_ole_ppt(path: &Path, max_bytes: usize) -> ExtractResponse {
    let mut comp = match cfb::open(path) {
        Ok(c) => c,
        Err(err) => return err_response("parse", format!("invalid OLE2 presentation: {err}")),
    };
    let mut stream_bytes = Vec::new();
    let read_ok = comp
        .open_stream("/PowerPoint Document")
        .or_else(|_| comp.open_stream("PowerPoint Document"))
        .and_then(|s| {
            s.take((max_bytes.saturating_mul(2)) as u64)
                .read_to_end(&mut stream_bytes)
        });
    if read_ok.is_err() || stream_bytes.is_empty() {
        return err_response(
            "parse",
            "OLE2 presentation missing PowerPoint Document stream",
        );
    }

    // Parse MS-PPT binary record headers: TextCharsAtom (0x0FA0, UTF-16LE) & TextBytesAtom (0x0FA8, Latin-1).
    let mut out = String::new();
    let mut i = 0usize;
    let n = stream_bytes.len();
    while i + 8 <= n && out.len() < max_bytes {
        let ver_inst = u16::from_le_bytes([stream_bytes[i], stream_bytes[i + 1]]);
        let rec_type = u16::from_le_bytes([stream_bytes[i + 2], stream_bytes[i + 3]]);
        let rec_len = u32::from_le_bytes([
            stream_bytes[i + 4],
            stream_bytes[i + 5],
            stream_bytes[i + 6],
            stream_bytes[i + 7],
        ]) as usize;
        let is_container = (ver_inst & 0x000F) == 0x000F;
        i += 8;
        if is_container {
            continue;
        }
        let end = i.saturating_add(rec_len).min(n);
        let payload = &stream_bytes[i..end];
        if rec_type == 0x0FA0 && payload.len() >= 2 {
            let units: Vec<u16> = payload
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let s = String::from_utf16_lossy(&units);
            let cleaned = s.replace('\r', "\n");
            if !cleaned.trim().is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(cleaned.trim());
            }
        } else if rec_type == 0x0FA8 && !payload.is_empty() {
            let s: String = payload
                .iter()
                .map(|&b| if b == b'\r' { '\n' } else { b as char })
                .collect();
            if !s.trim().is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(s.trim());
            }
        }
        i = end;
    }

    if out.trim().is_empty() {
        out = extract_ole_readable_runs(&stream_bytes, max_bytes);
    }
    truncate_utf8(&mut out, max_bytes);
    if out.trim().is_empty() {
        return err_response("parse", "no readable text found in legacy PowerPoint file");
    }
    ok_response(out, "ole2-ppt", Some(1))
}

fn extract_ole_msg(path: &Path, max_bytes: usize) -> ExtractResponse {
    let mut comp = match cfb::open(path) {
        Ok(c) => c,
        Err(err) => return err_response("parse", format!("invalid Outlook MSG file: {err}")),
    };
    let stream_names: Vec<String> = comp
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().into_owned())
        .filter(|name| {
            let low = name.to_ascii_lowercase();
            low.contains("__substg1.0_0037001f") // Subject
                || low.contains("__substg1.0_1000001f") // Plain body
                || low.contains("__substg1.0_0c1a001f") // Sender
                || low.contains("__substg1.0_0e04001f") // To
        })
        .collect();

    let mut out = String::new();
    for name in stream_names {
        if out.len() >= max_bytes {
            break;
        }
        if let Ok(s) = comp.open_stream(&name) {
            let mut raw = Vec::new();
            if s.take(max_bytes as u64).read_to_end(&mut raw).is_ok() && raw.len() >= 2 {
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                let txt = String::from_utf16_lossy(&units);
                let trimmed = txt.trim_matches('\0').trim();
                if !trimmed.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(trimmed);
                }
            }
        }
    }
    truncate_utf8(&mut out, max_bytes);
    if out.trim().is_empty() {
        return err_response("parse", "no readable text properties found in MSG file");
    }
    ok_response(out, "ole2-msg", Some(1))
}

fn extract_ole_readable_runs(raw: &[u8], max_bytes: usize) -> String {
    // Prefer UTF-16LE runs (used by Word/WPS for CJK and modern text), plus clean ASCII runs.
    let mut out = String::new();
    let mut run = String::new();

    for chunk in raw.as_chunks::<2>().0 {
        if out.len() >= max_bytes {
            break;
        }
        let u = u16::from_le_bytes(*chunk);
        let ch = char::from_u32(u32::from(u));
        let ok = match ch {
            Some(c) if crate::tokenizer::is_cjk(c) => true,
            Some(c) if c.is_ascii_graphic() || c == ' ' || c == '\t' => true,
            Some('，' | '。' | '：' | '；' | '（' | '）' | '、' | '《' | '》' | '！' | '？') => {
                true
            }
            _ => false,
        };
        if ok {
            if let Some(c) = ch {
                run.push(c);
            }
        } else {
            let trimmed = run.trim();
            let cjk_cnt = trimmed
                .chars()
                .filter(|&c| crate::tokenizer::is_cjk(c))
                .count();
            if cjk_cnt >= 2 || trimmed.len() >= 6 {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(trimmed);
            }
            run.clear();
        }
    }
    let trimmed = run.trim();
    if trimmed
        .chars()
        .filter(|&c| crate::tokenizer::is_cjk(c))
        .count()
        >= 2
        || trimmed.len() >= 6
    {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(trimmed);
    }

    if out.trim().is_empty() {
        // Fallback: extract clean printable ASCII runs for pure-ASCII legacy .doc files.
        let mut ascii_run = String::new();
        for &b in raw {
            if out.len() >= max_bytes {
                break;
            }
            if (0x20..=0x7E).contains(&b) {
                ascii_run.push(b as char);
            } else {
                let t = ascii_run.trim();
                if t.len() >= 6 && t.chars().any(|c| c.is_ascii_alphabetic()) {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
                ascii_run.clear();
            }
        }
    }

    out
}

fn extract_eml(path: &Path, max_bytes: usize) -> ExtractResponse {
    let extracted = match crate::extractor::extract_text_file(path, max_bytes) {
        Ok(r) => r,
        Err(err) => return err_response(err.kind.as_str(), err.to_string()),
    };
    let mut out = String::new();
    let mut in_body = false;
    for line in extracted.text.lines() {
        if !in_body {
            if line.trim().is_empty() {
                in_body = true;
                continue;
            }
            let low = line.to_ascii_lowercase();
            if low.starts_with("subject:") || low.starts_with("from:") || low.starts_with("to:") {
                out.push_str(line);
                out.push('\n');
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
        if out.len() >= max_bytes {
            break;
        }
    }
    truncate_utf8(&mut out, max_bytes);
    ok_response(out.trim().to_string(), "eml", Some(1))
}

fn extract_ipynb(path: &Path, max_bytes: usize) -> ExtractResponse {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open ipynb failed: {err}")),
    };
    let mut raw = Vec::new();
    if file
        .take((max_bytes.saturating_mul(2)) as u64)
        .read_to_end(&mut raw)
        .is_err()
    {
        return err_response("io", "read ipynb failed");
    }
    let val: serde_json::Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(err) => return err_response("parse", format!("invalid ipynb JSON: {err}")),
    };
    let Some(cells) = val.get("cells").and_then(serde_json::Value::as_array) else {
        return err_response("parse", "ipynb missing cells array");
    };
    let mut out = String::new();
    for cell in cells {
        if out.len() >= max_bytes {
            break;
        }
        if let Some(src) = cell.get("source") {
            match src {
                serde_json::Value::Array(lines) => {
                    for line in lines {
                        if let Some(s) = line.as_str() {
                            out.push_str(s);
                        }
                    }
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                serde_json::Value::String(s) => {
                    out.push_str(s);
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                _ => {}
            }
        }
    }
    truncate_utf8(&mut out, max_bytes);
    ok_response(out.trim().to_string(), "ipynb", Some(cells.len()))
}

fn extract_sqlite(path: &Path, max_bytes: usize) -> ExtractResponse {
    use rusqlite::{Connection, OpenFlags};

    let conn = match Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(c) => c,
        Err(err) => return err_response("parse", format!("open sqlite failed: {err}")),
    };

    // Guard against recursively indexing a WispSeek index database.
    let is_self_index: bool = conn
        .query_row(
            "SELECT 1 FROM meta WHERE key = 'tokenizer_version' LIMIT 1",
            [],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if is_self_index {
        return err_response("unsupported", "skipping WispSeek index database");
    }

    let mut tables = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for t in rows.flatten() {
                tables.push(t);
            }
        }
    }
    if tables.is_empty() {
        return err_response("parse", "sqlite database has no user tables");
    }

    let mut out = String::new();
    for table in &tables {
        if out.len() >= max_bytes {
            break;
        }
        let quoted = format!("\"{}\"", table.replace('"', "\"\""));
        out.push_str("[table] ");
        out.push_str(table);
        out.push('\n');

        let sql = format!("SELECT * FROM {quoted} LIMIT 500");
        let Ok(mut stmt) = conn.prepare(&sql) else {
            continue;
        };
        let col_count = stmt.column_count();
        let col_names: Vec<String> = (0..col_count)
            .filter_map(|i| stmt.column_name(i).ok().map(str::to_string))
            .collect();
        if !col_names.is_empty() {
            out.push_str(&col_names.join(" | "));
            out.push('\n');
        }
        if let Ok(mut rows) = stmt.query([]) {
            while let Ok(Some(row)) = rows.next() {
                if out.len() >= max_bytes {
                    break;
                }
                let mut cells = Vec::new();
                for idx in 0..col_count {
                    match row.get_ref(idx) {
                        Ok(rusqlite::types::ValueRef::Text(bytes)) => {
                            if let Ok(s) = std::str::from_utf8(bytes) {
                                let t = s.trim();
                                if !t.is_empty() {
                                    cells.push(t.to_string());
                                }
                            }
                        }
                        Ok(rusqlite::types::ValueRef::Integer(n)) => cells.push(n.to_string()),
                        Ok(rusqlite::types::ValueRef::Real(f)) => cells.push(f.to_string()),
                        _ => {}
                    }
                }
                if !cells.is_empty() {
                    out.push_str(&cells.join(" "));
                    out.push('\n');
                }
            }
        };
    }
    truncate_utf8(&mut out, max_bytes);
    ok_response(out.trim().to_string(), "sqlite", Some(tables.len()))
}

fn decompress_palmdoc_lz77(src: &[u8], out: &mut Vec<u8>, cap: usize) {
    let mut i = 0usize;
    let n = src.len();
    while i < n && out.len() < cap {
        let b = src[i];
        i += 1;
        match b {
            0x00 | 0x09..=0x7F => out.push(b),
            0x01..=0x08 => {
                let count = usize::from(b);
                let end = (i + count).min(n);
                let take = (cap - out.len()).min(end - i);
                out.extend_from_slice(&src[i..i + take]);
                i = end;
            }
            0x80..=0xBF => {
                if i >= n {
                    break;
                }
                let b2 = src[i];
                i += 1;
                let pair = ((u16::from(b) << 8) | u16::from(b2)) & 0x3FFF;
                let dist = usize::from(pair >> 3);
                let len = usize::from((pair & 0x07) + 3);
                if dist == 0 || dist > out.len() {
                    continue;
                }
                for _ in 0..len {
                    if out.len() >= cap {
                        break;
                    }
                    let ch = out[out.len() - dist];
                    out.push(ch);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                if out.len() < cap {
                    out.push(b ^ 0x80);
                }
            }
        }
    }
}

fn extract_mobi(path: &Path, max_bytes: usize) -> ExtractResponse {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open mobi failed: {err}")),
    };
    let mut raw = Vec::new();
    if file
        .take((max_bytes.saturating_mul(3).max(4 * 1024 * 1024)) as u64)
        .read_to_end(&mut raw)
        .is_err()
    {
        return err_response("io", "read mobi failed");
    }
    if raw.len() < 86 {
        return err_response("parse", "file too small to be a valid MOBI/PalmDOC ebook");
    }
    let rec_count = u16::from_be_bytes([raw[76], raw[77]]) as usize;
    if rec_count < 2 || 78 + rec_count * 8 > raw.len() {
        return err_response("parse", "invalid PDB record table in MOBI file");
    }
    let mut offsets = Vec::with_capacity(rec_count);
    for r in 0..rec_count {
        let base = 78 + r * 8;
        let off =
            u32::from_be_bytes([raw[base], raw[base + 1], raw[base + 2], raw[base + 3]]) as usize;
        offsets.push(off);
    }
    let rec0_start = offsets[0];
    let rec0_end = offsets[1].min(raw.len());
    if rec0_start + 16 > rec0_end {
        return err_response("parse", "invalid PalmDOC record 0 header");
    }
    let compression = u16::from_be_bytes([raw[rec0_start], raw[rec0_start + 1]]);
    let text_rec_count = (u16::from_be_bytes([raw[rec0_start + 8], raw[rec0_start + 9]]) as usize)
        .min(rec_count - 1);
    if compression != 1 && compression != 2 {
        return err_response(
            "unsupported",
            format!("MOBI compression mode {compression} (e.g. HuffCDIC/DRM) is not supported"),
        );
    }

    let mut html_bytes = Vec::new();
    let cap = max_bytes.saturating_mul(2);
    for idx in 1..=text_rec_count {
        if html_bytes.len() >= cap {
            break;
        }
        let start = offsets[idx];
        let end = if idx + 1 < offsets.len() {
            offsets[idx + 1].min(raw.len())
        } else {
            raw.len()
        };
        if start >= end {
            continue;
        }
        let slice = &raw[start..end];
        if compression == 1 {
            let take = (cap - html_bytes.len()).min(slice.len());
            html_bytes.extend_from_slice(&slice[..take]);
        } else {
            decompress_palmdoc_lz77(slice, &mut html_bytes, cap);
        }
    }

    let decoded = decode_bytes(&html_bytes)
        .map(|(t, _)| t)
        .unwrap_or_else(|_| String::from_utf8_lossy(&html_bytes).into_owned());
    let mut text = strip_html_tags(&decoded);
    truncate_utf8(&mut text, max_bytes);
    if text.trim().is_empty() {
        return err_response("parse", "no readable text extracted from MOBI file");
    }
    ok_response(text, "mobi", Some(text_rec_count))
}

fn extract_chm(path: &Path, max_bytes: usize) -> ExtractResponse {
    // Prefer external 7z plugin when available because standard CHM archives use LZX compression.
    if let Some((plugin_exe, true)) = find_external_archive_plugin() {
        if let Ok(list_out) = background_command(&plugin_exe)
            .args(["l", "-slt", "-ba"])
            .arg(path)
            .output()
        {
            if list_out.status.success() {
                let listing = String::from_utf8_lossy(&list_out.stdout);
                let mut html_entries = Vec::new();
                for line in listing.lines() {
                    if let Some(p) = line.strip_prefix("Path = ") {
                        let low = p.trim().to_ascii_lowercase();
                        if low.ends_with(".htm") || low.ends_with(".html") || low.ends_with(".txt")
                        {
                            html_entries.push(p.trim().to_string());
                        }
                    }
                }
                let mut out = String::new();
                for entry in html_entries.into_iter().take(64) {
                    if out.len() >= max_bytes {
                        break;
                    }
                    if let Ok(ex) = background_command(&plugin_exe)
                        .args(["x", "-so", "-y"])
                        .arg(path)
                        .arg(&entry)
                        .output()
                    {
                        if ex.status.success() && !ex.stdout.is_empty() {
                            let decoded =
                                decode_bytes(&ex.stdout)
                                    .map(|(t, _)| t)
                                    .unwrap_or_else(|_| {
                                        String::from_utf8_lossy(&ex.stdout).into_owned()
                                    });
                            let clean = strip_html_tags(&decoded);
                            if !clean.is_empty() {
                                if !out.is_empty() {
                                    out.push('\n');
                                }
                                out.push_str(&clean);
                            }
                        }
                    }
                }
                if !out.trim().is_empty() {
                    truncate_utf8(&mut out, max_bytes);
                    return ok_response(out, "chm-7z", Some(1));
                }
            }
        }
    }

    // Pure-Rust fallback: verify ITSF header and extract uncompressed UTF-8/HTML text runs.
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open chm failed: {err}")),
    };
    let mut raw = Vec::new();
    if file
        .take((max_bytes.saturating_mul(2)) as u64)
        .read_to_end(&mut raw)
        .is_err()
    {
        return err_response("io", "read chm failed");
    }
    if !raw.starts_with(b"ITSF") {
        return err_response("parse", "invalid CHM header (missing ITSF magic)");
    }
    let lossy = String::from_utf8_lossy(&raw);
    let mut out = String::new();
    let mut cur = String::new();
    for ch in lossy.chars() {
        if crate::tokenizer::is_cjk(ch)
            || ch.is_ascii_graphic()
            || ch == ' '
            || ch == '\n'
            || ch == '\r'
            || ch == '\t'
        {
            cur.push(ch);
        } else {
            let trimmed = strip_html_tags(cur.trim());
            if trimmed.chars().count() >= 8 {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&trimmed);
                if out.len() >= max_bytes {
                    break;
                }
            }
            cur.clear();
        }
    }
    let tail = strip_html_tags(cur.trim());
    if tail.chars().count() >= 8 && out.len() < max_bytes {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&tail);
    }
    truncate_utf8(&mut out, max_bytes);
    if out.trim().is_empty() {
        return err_response(
            "unsupported",
            "LZX-compressed CHM requires optional 7z.exe plugin in plugins/ or PATH",
        );
    }
    ok_response(out, "chm", Some(1))
}

fn extract_rtf(path: &Path, max_bytes: usize) -> ExtractResponse {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open rtf file failed: {err}")),
    };
    let mut raw = Vec::new();
    if file
        .take(max_bytes.saturating_mul(2) as u64)
        .read_to_end(&mut raw)
        .is_err()
    {
        return err_response("io", "read rtf file failed");
    }
    if !raw.starts_with(b"{\\rtf") {
        return err_response("parse", "invalid RTF header");
    }
    let mut text = strip_rtf_controls(&raw);
    truncate_utf8(&mut text, max_bytes);
    ok_response(text, "rtf", Some(1))
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut in_script_or_style = false;
    let mut tag_buf = String::new();

    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            let t = tag_buf.trim().to_ascii_lowercase();
            if t.starts_with("script") || t.starts_with("style") {
                in_script_or_style = true;
            } else if t.starts_with("/script") || t.starts_with("/style") {
                in_script_or_style = false;
            } else if matches!(
                t.split_whitespace().next().unwrap_or(""),
                "p" | "/p" | "br" | "br/" | "div" | "/div" | "h1" | "h2" | "h3" | "li" | "tr"
            ) && !out.ends_with('\n')
            {
                out.push('\n');
            }
            continue;
        }
        if in_tag {
            tag_buf.push(ch);
        } else if !in_script_or_style {
            out.push(ch);
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .trim()
        .to_string()
}

fn strip_rtf_controls(raw: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    let mut skip_depth = 0usize;
    let mut depth = 0usize;
    let n = raw.len();

    while i < n {
        match raw[i] {
            b'{' => {
                depth += 1;
                i += 1;
                if i + 2 < n && raw[i] == b'\\' && raw[i + 1] == b'*' && skip_depth == 0 {
                    skip_depth = depth;
                }
            }
            b'}' => {
                if skip_depth == depth {
                    skip_depth = 0;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= n {
                    break;
                }
                match raw[i] {
                    b'\\' | b'{' | b'}' => {
                        if skip_depth == 0 {
                            out.push(raw[i] as char);
                        }
                        i += 1;
                    }
                    b'\'' if i + 2 < n => {
                        if skip_depth == 0 {
                            if let Ok(hex) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                                if let Ok(val) = u8::from_str_radix(hex, 16) {
                                    out.push(val as char);
                                }
                            }
                        }
                        i += 3;
                    }
                    b'u' if i + 1 < n && (raw[i + 1] == b'-' || raw[i + 1].is_ascii_digit()) => {
                        i += 1;
                        let start = i;
                        if raw[i] == b'-' {
                            i += 1;
                        }
                        while i < n && raw[i].is_ascii_digit() {
                            i += 1;
                        }
                        if skip_depth == 0 {
                            if let Ok(num_str) = std::str::from_utf8(&raw[start..i]) {
                                if let Ok(code) = num_str.parse::<i32>() {
                                    let cp = if code < 0 {
                                        (code + 65536) as u32
                                    } else {
                                        code as u32
                                    };
                                    if let Some(ch) = char::from_u32(cp) {
                                        out.push(ch);
                                    }
                                }
                            }
                        }
                        if i < n && raw[i] == b' ' {
                            i += 1;
                        }
                        if i < n && raw[i] == b'?' {
                            i += 1;
                        }
                    }
                    _ => {
                        let start = i;
                        while i < n && raw[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = std::str::from_utf8(&raw[start..i]).unwrap_or("");
                        if i < n && raw[i] == b'-' {
                            i += 1;
                        }
                        while i < n && raw[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i < n && raw[i] == b' ' {
                            i += 1;
                        }
                        if matches!(
                            word,
                            "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header"
                        ) && skip_depth == 0
                        {
                            skip_depth = depth;
                        } else if skip_depth == 0 && matches!(word, "par" | "line") {
                            out.push('\n');
                        } else if skip_depth == 0 && word == "tab" {
                            out.push('\t');
                        }
                    }
                }
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            b => {
                if skip_depth == 0 {
                    out.push(b as char);
                }
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

fn extract_xml_text(xml_bytes: &[u8], ext: &str) -> Result<String, String> {
    let mut reader = XmlReader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut capture = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(ref e)) => {
                let name = e.name();
                let local = local_xml_name(name.as_ref());
                if is_text_element(local, ext) {
                    capture = true;
                }
            }
            Ok(XmlEvent::End(ref e)) => {
                let name = e.name();
                let local = local_xml_name(name.as_ref());
                if is_text_element(local, ext) {
                    capture = false;
                    if ext == "ofd" && !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if local == b"tc" && matches!(ext, "docx" | "docm") {
                    if !out.ends_with('\n') && !out.ends_with("  |  ") && !out.is_empty() {
                        out.push_str("  |  ");
                    }
                } else if matches!(local, b"p" | b"tr" | b"row" | b"si" | b"br" | b"title")
                    && !out.ends_with('\n')
                {
                    if out.ends_with("  |  ") {
                        out.truncate(out.len() - "  |  ".len());
                    }
                    out.push('\n');
                }
            }
            Ok(XmlEvent::Text(e)) if capture => {
                let text = e
                    .unescape()
                    .map_err(|err| format!("xml text unescape error: {err}"))?;
                out.push_str(&text);
                if matches!(ext, "xlsx" | "xlsm") {
                    out.push(' ');
                }
            }
            Ok(XmlEvent::CData(e)) if capture => {
                out.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(XmlEvent::Eof) => break,
            Err(err) => return Err(format!("malformed office XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(out.trim().to_string())
}

fn local_xml_name(full: &[u8]) -> &[u8] {
    match full.iter().rposition(|&b| b == b':') {
        Some(idx) => &full[idx + 1..],
        None => full,
    }
}

fn is_text_element(local: &[u8], ext: &str) -> bool {
    match ext {
        "docx" | "docm" | "pptx" | "pptm" => local == b"t",
        "xlsx" | "xlsm" => local == b"t" || local == b"v",
        "odt" | "ods" | "odp" => matches!(local, b"p" | b"h" | b"span" | b"a"),
        "ofd" => local == b"TextCode",
        "xmind" => matches!(local, b"title" | b"plain"),
        _ => local == b"t",
    }
}

/// Extracts embedded text from a PDF file using dynamic PDFium (when `pdfium.dll` is present),
/// falling back cleanly to pure-Rust `lopdf`, and then automatic offline WinRT PDF OCR for scanned PDFs.
pub fn extract_pdf(path: &Path, max_bytes: usize) -> ExtractResponse {
    #[cfg(windows)]
    if let Some(Ok((mut pdfium_text, pdfium_pages))) = try_extract_pdf_pdfium(path, max_bytes) {
        if !pdfium_text.trim().is_empty() {
            truncate_utf8(&mut pdfium_text, max_bytes);
            return ok_response(pdfium_text, "pdfium", Some(pdfium_pages));
        }
    }

    let doc = match lopdf::Document::load(path) {
        Ok(d) => d,
        Err(err) => return err_response("parse", format!("corrupted or unreadable PDF: {err}")),
    };

    let pages = doc.get_pages();
    let page_count = pages.len();
    let mut page_nums: Vec<u32> = pages.keys().copied().collect();
    page_nums.sort_unstable();

    let mut out = String::new();
    for page_num in page_nums {
        if out.len() >= max_bytes {
            break;
        }
        if let Ok(text) = doc.extract_text(&[page_num]) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                if page_count > 1 {
                    out.push_str(&format!("--- [第 {page_num} 页] ---\n"));
                }
                out.push_str(trimmed);
            }
        }
    }

    if !out.trim().is_empty() {
        truncate_utf8(&mut out, max_bytes);
        return ok_response(out, "lopdf", Some(page_count));
    }

    // Automatic offline OCR for scanned/image-only PDFs on Windows via WinRT PdfDocument + OcrEngine.
    #[cfg(windows)]
    if page_count > 0 {
        if let Ok(mut ocr_text) = ocr_pdf_winrt(path, max_bytes) {
            if !ocr_text.trim().is_empty() {
                truncate_utf8(&mut ocr_text, max_bytes);
                return ok_response(ocr_text, "winrt-pdf-ocr", Some(page_count));
            }
        }
    }

    err_response(
        "no_text",
        format!("PDF has {page_count} page(s) with no extractable text"),
    )
}

/// Returns the detected optional `pdfium.dll` path on Windows (or `None` when absent / non-Windows).
pub fn detect_pdfium_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        find_pdfium_dll()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn find_pdfium_dll() -> Option<PathBuf> {
    if let Ok(env_p) = std::env::var("WISPSEEK_PDFIUM_PATH") {
        let trimmed = env_p.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(exe) = current_worker_executable() {
        if let Some(dir) = exe.parent() {
            let direct = dir.join("pdfium.dll");
            if direct.is_file() {
                return Some(direct);
            }
            let plugin = dir.join("plugins").join("pdfium.dll");
            if plugin.is_file() {
                return Some(plugin);
            }
        }
    }
    None
}

#[cfg(windows)]
fn try_extract_pdf_pdfium(
    path: &Path,
    max_bytes: usize,
) -> Option<Result<(String, usize), String>> {
    use core::ffi::c_void;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    let dll_path = find_pdfium_dll()?;
    let bytes = match std::fs::read(path) {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return Some(Err("empty pdf".to_string())),
        Err(e) => return Some(Err(format!("read pdf failed: {e}"))),
    };

    let wide: Vec<u16> = OsStr::new(&dll_path).encode_wide().chain(Some(0)).collect();
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        return None;
    }

    type FnInit = unsafe extern "C" fn();
    type FnDestroy = unsafe extern "C" fn();
    type FnLoadMem = unsafe extern "C" fn(*const c_void, i32, *const i8) -> *mut c_void;
    type FnCloseDoc = unsafe extern "C" fn(*mut c_void);
    type FnGetPageCount = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnLoadPage = unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void;
    type FnClosePage = unsafe extern "C" fn(*mut c_void);
    type FnTextLoad = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type FnTextClose = unsafe extern "C" fn(*mut c_void);
    type FnTextCount = unsafe extern "C" fn(*mut c_void) -> i32;
    type FnTextGet = unsafe extern "C" fn(*mut c_void, i32, i32, *mut u16) -> i32;

    let res = unsafe {
        let p_init = GetProcAddress(module, c"FPDF_InitLibrary".as_ptr().cast());
        let p_destroy = GetProcAddress(module, c"FPDF_DestroyLibrary".as_ptr().cast());
        let p_load = GetProcAddress(module, c"FPDF_LoadMemDocument".as_ptr().cast());
        let p_close = GetProcAddress(module, c"FPDF_CloseDocument".as_ptr().cast());
        let p_count = GetProcAddress(module, c"FPDF_GetPageCount".as_ptr().cast());
        let p_page = GetProcAddress(module, c"FPDF_LoadPage".as_ptr().cast());
        let p_close_page = GetProcAddress(module, c"FPDF_ClosePage".as_ptr().cast());
        let p_tload = GetProcAddress(module, c"FPDFText_LoadPage".as_ptr().cast());
        let p_tclose = GetProcAddress(module, c"FPDFText_ClosePage".as_ptr().cast());
        let p_tcount = GetProcAddress(module, c"FPDFText_CountChars".as_ptr().cast());
        let p_tget = GetProcAddress(module, c"FPDFText_GetText".as_ptr().cast());

        let (
            Some(f_init),
            Some(f_destroy),
            Some(f_load),
            Some(f_close),
            Some(f_count),
            Some(f_page),
            Some(f_close_page),
            Some(f_tload),
            Some(f_tclose),
            Some(f_tcount),
            Some(f_tget),
        ) = (
            p_init,
            p_destroy,
            p_load,
            p_close,
            p_count,
            p_page,
            p_close_page,
            p_tload,
            p_tclose,
            p_tcount,
            p_tget,
        )
        else {
            FreeLibrary(module);
            return None;
        };

        let init: FnInit = std::mem::transmute(f_init);
        let destroy: FnDestroy = std::mem::transmute(f_destroy);
        let load_mem: FnLoadMem = std::mem::transmute(f_load);
        let close_doc: FnCloseDoc = std::mem::transmute(f_close);
        let get_page_count: FnGetPageCount = std::mem::transmute(f_count);
        let load_page: FnLoadPage = std::mem::transmute(f_page);
        let close_page: FnClosePage = std::mem::transmute(f_close_page);
        let text_load: FnTextLoad = std::mem::transmute(f_tload);
        let text_close: FnTextClose = std::mem::transmute(f_tclose);
        let text_count: FnTextCount = std::mem::transmute(f_tcount);
        let text_get: FnTextGet = std::mem::transmute(f_tget);

        init();
        let doc = load_mem(bytes.as_ptr().cast(), bytes.len() as i32, std::ptr::null());
        let extracted = if doc.is_null() {
            Err("pdfium could not open document".to_string())
        } else {
            let total_pages = get_page_count(doc).max(0) as usize;
            let mut out = String::new();
            for p_idx in 0..total_pages {
                if out.len() >= max_bytes {
                    break;
                }
                let page = load_page(doc, p_idx as i32);
                if page.is_null() {
                    continue;
                }
                let tp = text_load(page);
                if !tp.is_null() {
                    let n_chars = text_count(tp);
                    if n_chars > 0 {
                        let mut buf = vec![0u16; (n_chars as usize) + 2];
                        let written = text_get(tp, 0, n_chars, buf.as_mut_ptr());
                        if written > 1 {
                            let s = String::from_utf16_lossy(&buf[..(written as usize - 1)]);
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                if !out.is_empty() {
                                    out.push('\n');
                                }
                                if total_pages > 1 {
                                    out.push_str(&format!("--- [第 {} 页] ---\n", p_idx + 1));
                                }
                                out.push_str(trimmed);
                            }
                        }
                    }
                    text_close(tp);
                }
                close_page(page);
            }
            close_doc(doc);
            Ok((out, total_pages))
        };
        destroy();
        FreeLibrary(module);
        extracted
    };
    Some(res)
}

#[cfg(windows)]
fn ocr_pdf_winrt(path: &Path, max_bytes: usize) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::PdfDocument;
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::InMemoryRandomAccessStream;

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let hpath = HSTRING::from(abs.to_string_lossy().replace('/', "\\"));
    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .and_then(|op| op.get())
        .map_err(|e| format!("open pdf for winrt ocr: {e}"))?;
    let pdf = PdfDocument::LoadFromFileAsync(&file)
        .and_then(|op| op.get())
        .map_err(|e| format!("load winrt pdf: {e}"))?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("create winrt ocr engine: {e}"))?;

    let count = pdf.PageCount().unwrap_or(0).min(MAX_PDF_OCR_PAGES);
    let mut out = String::new();
    for idx in 0..count {
        if out.len() >= max_bytes {
            break;
        }
        let Ok(page) = pdf.GetPage(idx) else {
            continue;
        };
        let Ok(stream) = InMemoryRandomAccessStream::new() else {
            continue;
        };
        if page
            .RenderToStreamAsync(&stream)
            .and_then(|op| op.get())
            .is_err()
        {
            continue;
        }
        let _ = stream.Seek(0);
        let Ok(decoder) = BitmapDecoder::CreateAsync(&stream).and_then(|op| op.get()) else {
            continue;
        };
        let Ok(bitmap) = decoder.GetSoftwareBitmapAsync().and_then(|op| op.get()) else {
            continue;
        };
        if let Ok(res) = engine.RecognizeAsync(&bitmap).and_then(|op| op.get()) {
            let page_txt = collect_ocr_result_text(&res);
            if !page_txt.trim().is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                if count > 1 {
                    out.push_str(&format!("--- [第 {} 页] ---\n", idx + 1));
                }
                out.push_str(page_txt.trim());
            }
        }
    }
    Ok(out)
}

/// Dispatches archive extraction across `.zip`, `.7z`, `.tar`, and `.tar.gz`/`.tgz`.
pub fn extract_archive(path: &Path, max_bytes: usize) -> ExtractResponse {
    let low_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "zip" {
        return extract_zip_archive(path, max_bytes);
    }
    if ext == "7z" {
        return extract_7z_archive(path, max_bytes);
    }
    if ext == "tar" || ext == "tgz" || low_name.ends_with(".tar.gz") {
        return extract_tar_archive(
            path,
            ext == "tgz" || low_name.ends_with(".tar.gz"),
            max_bytes,
        );
    }
    if ext == "rar" {
        return extract_rar_via_plugin(path, max_bytes);
    }
    err_response(
        "unsupported",
        format!("archive format .{ext} requires optional external extractor"),
    )
}

fn find_external_archive_plugin() -> Option<(PathBuf, bool)> {
    // Returns (binary_path, is_7z). Searches sibling plugins/ folder first, then standard paths.
    let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(exe) = current_worker_executable() {
        if let Some(dir) = exe.parent() {
            let pdir = dir.join("plugins");
            candidates.push((pdir.join("7z.exe"), true));
            candidates.push((pdir.join("7z"), true));
            candidates.push((pdir.join("unrar.exe"), false));
            candidates.push((pdir.join("unrar"), false));
        }
    }
    #[cfg(windows)]
    {
        candidates.push((PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"), true));
        candidates.push((PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"), true));
        candidates.push((PathBuf::from(r"C:\Program Files\WinRAR\UnRAR.exe"), false));
    }
    for (p, is_7z) in candidates {
        if p.is_file() {
            return Some((p, is_7z));
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for (name, is_7z) in [
                ("7z.exe", true),
                ("7z", true),
                ("unrar.exe", false),
                ("unrar", false),
            ] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some((p, is_7z));
                }
            }
        }
    }
    None
}

fn extract_rar_via_plugin(path: &Path, max_bytes: usize) -> ExtractResponse {
    let Some((plugin_exe, is_7z)) = find_external_archive_plugin() else {
        return err_response(
            "unsupported",
            "archive format .rar requires optional external plugin (7z.exe or unrar.exe in plugins/ or PATH)",
        );
    };

    let list_out = if is_7z {
        background_command(&plugin_exe)
            .args(["l", "-slt", "-ba"])
            .arg(path)
            .output()
    } else {
        background_command(&plugin_exe)
            .args(["lb"])
            .arg(path)
            .output()
    };
    let Ok(list_out) = list_out else {
        return err_response("parse", "failed to invoke external rar plugin");
    };
    if !list_out.status.success() {
        return err_response("parse", "external rar plugin failed to list archive");
    }

    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut inner_names: Vec<String> = Vec::new();
    if is_7z {
        for line in listing.lines() {
            if let Some(p) = line.strip_prefix("Path = ") {
                let trimmed = p.trim();
                if !trimmed.is_empty() && is_text_like(Path::new(trimmed)) {
                    inner_names.push(trimmed.to_string());
                }
            }
        }
    } else {
        for line in listing.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && is_text_like(Path::new(trimmed)) {
                inner_names.push(trimmed.to_string());
            }
        }
    }

    let archive_display = path.to_string_lossy();
    let mut entries = Vec::new();
    let mut combined = String::new();
    for inner_name in inner_names.into_iter().take(64) {
        let remaining = max_bytes.saturating_sub(combined.len());
        if remaining == 0 {
            break;
        }
        let ex_out = if is_7z {
            background_command(&plugin_exe)
                .args(["x", "-so", "-y"])
                .arg(path)
                .arg(&inner_name)
                .output()
        } else {
            background_command(&plugin_exe)
                .args(["p", "-inul"])
                .arg(path)
                .arg(&inner_name)
                .output()
        };
        if let Ok(out) = ex_out {
            if out.status.success() && !out.stdout.is_empty() {
                let slice = &out.stdout[..out.stdout.len().min(remaining)];
                if let Ok((text, _)) = decode_bytes(slice) {
                    let virtual_path = format!("{archive_display}!/{inner_name}");
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(&text);
                    entries.push(ArchiveEntry { virtual_path, text });
                }
            }
        }
    }

    ExtractResponse {
        ok: true,
        text: combined,
        meta: ExtractMeta {
            engine: if is_7z { "plugin-7z" } else { "plugin-unrar" }.to_string(),
            pages: Some(entries.len()),
            entries,
            image_meta: None,
        },
        error: None,
    }
}

/// Extracts inner text and nested OOXML/OFD/ODF documents from a `.zip` archive with zip-bomb protection.
pub fn extract_zip_archive(path: &Path, max_bytes: usize) -> ExtractResponse {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open zip archive failed: {err}")),
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(a) => a,
        Err(err) => return err_response("parse", format!("corrupted zip archive: {err}")),
    };

    let archive_display = path.to_string_lossy();
    let mut entries = Vec::new();
    let mut combined = String::new();
    let mut total_uncompressed: u64 = 0;

    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let inner_name = entry.name().to_string();
        if is_zip_bomb(entry.size(), entry.compressed_size(), max_bytes) {
            return err_response(
                "unsupported",
                format!(
                    "zip bomb detected in entry {inner_name} (ratio > {MAX_ZIP_COMPRESSION_RATIO})"
                ),
            );
        }
        total_uncompressed = total_uncompressed.saturating_add(entry.size());
        if total_uncompressed > (max_bytes as u64).saturating_mul(4) {
            return err_response(
                "unsupported",
                "zip archive rejected: aggregate uncompressed size exceeds safety cap",
            );
        }

        let remaining = max_bytes.saturating_sub(combined.len());
        if remaining == 0 {
            break;
        }

        let inner_path = Path::new(&inner_name);
        let inner_ext = inner_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let extracted_opt = if is_text_like(inner_path) {
            let mut raw = Vec::new();
            if entry.take(remaining as u64).read_to_end(&mut raw).is_ok() {
                decode_bytes(&raw).ok().map(|(t, _)| t)
            } else {
                None
            }
        } else if matches!(
            inner_ext.as_str(),
            "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "ofd" | "epub" | "xmind"
        ) {
            let mut raw = Vec::new();
            if entry.take(remaining as u64).read_to_end(&mut raw).is_ok() {
                if let Ok(mut nested) = ZipArchive::new(Cursor::new(raw)) {
                    let resp = if inner_ext == "xmind" {
                        extract_xmind_zip(&mut nested, remaining)
                    } else {
                        extract_zip_xml_document(&mut nested, &inner_ext, remaining)
                    };
                    if resp.ok && !resp.text.is_empty() {
                        Some(resp.text)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some(text) = extracted_opt {
            let virtual_path = format!("{archive_display}!/{inner_name}");
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(&text);
            entries.push(ArchiveEntry { virtual_path, text });
        }
    }

    ExtractResponse {
        ok: true,
        text: combined,
        meta: ExtractMeta {
            engine: "zip".to_string(),
            pages: Some(entries.len()),
            entries,
            image_meta: None,
        },
        error: None,
    }
}

fn extract_7z_archive(path: &Path, max_bytes: usize) -> ExtractResponse {
    let mut reader = match sevenz_rust::SevenZReader::open(path, sevenz_rust::Password::empty()) {
        Ok(r) => r,
        Err(err) => return err_response("parse", format!("corrupted 7z archive: {err}")),
    };

    let archive_display = path.to_string_lossy().into_owned();
    let mut entries = Vec::new();
    let mut combined = String::new();
    let mut total_uncompressed: u64 = 0;
    let mut bomb_error: Option<String> = None;

    let _ = reader.for_each_entries(|entry, reader_stream| {
        if entry.is_directory() || bomb_error.is_some() {
            return Ok(true);
        }
        total_uncompressed = total_uncompressed.saturating_add(entry.size());
        if total_uncompressed > (max_bytes as u64).saturating_mul(4) {
            bomb_error = Some("7z archive rejected: uncompressed size exceeds safety cap".into());
            return Ok(false);
        }
        let inner_name = entry.name().to_string();
        if !is_text_like(Path::new(&inner_name)) {
            return Ok(true);
        }
        let remaining = max_bytes.saturating_sub(combined.len());
        if remaining == 0 {
            return Ok(false);
        }
        let mut raw = Vec::new();
        if reader_stream
            .take(remaining as u64)
            .read_to_end(&mut raw)
            .is_ok()
        {
            if let Ok((text, _)) = decode_bytes(&raw) {
                let virtual_path = format!("{archive_display}!/{inner_name}");
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&text);
                entries.push(ArchiveEntry { virtual_path, text });
            }
        }
        Ok(true)
    });

    if let Some(msg) = bomb_error {
        return err_response("unsupported", msg);
    }

    ExtractResponse {
        ok: true,
        text: combined,
        meta: ExtractMeta {
            engine: "7z".to_string(),
            pages: Some(entries.len()),
            entries,
            image_meta: None,
        },
        error: None,
    }
}

fn extract_tar_archive(path: &Path, gzipped: bool, max_bytes: usize) -> ExtractResponse {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return err_response("io", format!("open tar archive failed: {err}")),
    };
    let boxed: Box<dyn Read> = if gzipped {
        Box::new(GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut archive = tar::Archive::new(boxed);
    let iter = match archive.entries() {
        Ok(it) => it,
        Err(err) => return err_response("parse", format!("corrupted tar archive: {err}")),
    };

    let archive_display = path.to_string_lossy();
    let mut entries = Vec::new();
    let mut combined = String::new();
    let mut total_uncompressed: u64 = 0;

    for item in iter {
        let Ok(entry) = item else {
            break;
        };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let sz = entry.size();
        total_uncompressed = total_uncompressed.saturating_add(sz);
        if total_uncompressed > (max_bytes as u64).saturating_mul(4) {
            return err_response(
                "unsupported",
                "tar archive rejected: uncompressed size exceeds safety cap",
            );
        }
        let Ok(inner_path) = entry.path() else {
            continue;
        };
        let inner_name = inner_path.to_string_lossy().into_owned();
        if !is_text_like(Path::new(&inner_name)) {
            continue;
        }
        let remaining = max_bytes.saturating_sub(combined.len());
        if remaining == 0 {
            break;
        }
        let mut raw = Vec::new();
        if entry.take(remaining as u64).read_to_end(&mut raw).is_ok() {
            if let Ok((text, _)) = decode_bytes(&raw) {
                let virtual_path = format!("{archive_display}!/{inner_name}");
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&text);
                entries.push(ArchiveEntry { virtual_path, text });
            }
        }
    }

    ExtractResponse {
        ok: true,
        text: combined,
        meta: ExtractMeta {
            engine: if gzipped { "tar.gz" } else { "tar" }.to_string(),
            pages: Some(entries.len()),
            entries,
            image_meta: None,
        },
        error: None,
    }
}

/// Extracts image dimensions/EXIF metadata and runs offline OCR inside the isolated worker.
pub fn extract_image(path: &Path, max_bytes: usize) -> ExtractResponse {
    let image_meta = parse_image_file(path);
    match run_platform_ocr(path) {
        Ok((mut text, engine)) => {
            truncate_utf8(&mut text, max_bytes);
            if text.trim().is_empty() {
                ExtractResponse {
                    ok: false,
                    text: String::new(),
                    meta: ExtractMeta {
                        engine: engine.to_string(),
                        pages: Some(1),
                        entries: Vec::new(),
                        image_meta,
                    },
                    error: Some(ExtractErrorPayload {
                        kind: "no_text".to_string(),
                        message: "no recognizable text found in image".to_string(),
                    }),
                }
            } else {
                ExtractResponse {
                    ok: true,
                    text,
                    meta: ExtractMeta {
                        engine: engine.to_string(),
                        pages: Some(1),
                        entries: Vec::new(),
                        image_meta,
                    },
                    error: None,
                }
            }
        }
        Err((kind, msg)) => ExtractResponse {
            ok: false,
            text: String::new(),
            meta: ExtractMeta {
                engine: "ocr".to_string(),
                pages: None,
                entries: Vec::new(),
                image_meta,
            },
            error: Some(ExtractErrorPayload { kind, message: msg }),
        },
    }
}

#[cfg(windows)]
fn collect_ocr_result_text(result: &windows::Media::Ocr::OcrResult) -> String {
    let mut lines_out = Vec::new();
    if let Ok(lines) = result.Lines() {
        if let Ok(cnt) = lines.Size() {
            for idx in 0..cnt {
                if let Ok(line) = lines.GetAt(idx) {
                    if let Ok(t) = line.Text() {
                        let s = t.to_string();
                        if !s.trim().is_empty() {
                            lines_out.push(s);
                        }
                    }
                }
            }
        }
    }
    let raw_text = if lines_out.is_empty() {
        result.Text().map(|t| t.to_string()).unwrap_or_default()
    } else {
        lines_out.join("\n")
    };
    normalize_ocr_cjk_spacing(&raw_text)
}

#[cfg(windows)]
fn run_platform_ocr(path: &Path) -> Result<(String, &'static str), (String, String)> {
    use windows::core::HSTRING;
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let clean_path = abs.to_string_lossy().replace('/', "\\");
    let hpath = HSTRING::from(clean_path);

    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .and_then(|op| op.get())
        .map_err(|e| ("io".to_string(), format!("winrt open image failed: {e}")))?;

    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .and_then(|op| op.get())
        .map_err(|e| ("io".to_string(), format!("winrt stream open failed: {e}")))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.get())
        .map_err(|e| {
            (
                "parse".to_string(),
                format!("winrt decode image failed: {e}"),
            )
        })?;

    let bitmap = decoder
        .GetSoftwareBitmapAsync()
        .and_then(|op| op.get())
        .map_err(|e| {
            (
                "parse".to_string(),
                format!("winrt bitmap decode failed: {e}"),
            )
        })?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
        (
            "unsupported".to_string(),
            format!("no Windows OCR language pack installed: {e}"),
        )
    })?;

    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.get())
        .map_err(|e| ("parse".to_string(), format!("winrt OCR failed: {e}")))?;

    Ok((collect_ocr_result_text(&result), "winrt-ocr"))
}

/// Removes extraneous spaces that Windows WinRT OCR inserts between adjacent CJK characters.
#[cfg(windows)]
fn normalize_ocr_cjk_spacing(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == ' ' && i > 0 && i + 1 < chars.len() {
            let prev = chars[i - 1];
            let next = chars[i + 1];
            if crate::tokenizer::is_cjk(prev) && crate::tokenizer::is_cjk(next) {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

#[cfg(not(windows))]
fn run_platform_ocr(path: &Path) -> Result<(String, &'static str), (String, String)> {
    let output = Command::new("tesseract")
        .arg(path)
        .arg("stdout")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(out) if out.status.success() => Ok((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            "tesseract",
        )),
        Ok(_) => Err((
            "parse".to_string(),
            "tesseract returned non-zero status".to_string(),
        )),
        Err(_) => Err((
            "unsupported".to_string(),
            "no local OCR engine (tesseract) available on this platform".to_string(),
        )),
    }
}

fn is_zip_bomb(uncompressed: u64, compressed: u64, max_bytes: usize) -> bool {
    if uncompressed > (max_bytes as u64).saturating_mul(2) {
        return true;
    }
    if compressed > 0
        && uncompressed > 4096
        && (uncompressed / compressed) > MAX_ZIP_COMPRESSION_RATIO
    {
        return true;
    }
    false
}

fn truncate_utf8(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
}

/// Resolves the path to the current executable for spawning isolated `--extract-worker` children.
pub fn current_worker_executable() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

#[cfg(windows)]
struct JobObjectGuard(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: A Windows Job Object kernel handle is owned exclusively by this guard and may
// safely be moved across threads and closed via `CloseHandle` from any thread in the process.
#[cfg(windows)]
unsafe impl Send for JobObjectGuard {}

#[cfg(windows)]
impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn attach_windows_memory_job(
    child: &std::process::Child,
    mem_limit: usize,
) -> Option<JobObjectGuard> {
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };

    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        info.ProcessMemoryLimit = mem_limit;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(job);
            return None;
        }
        let _ = AssignProcessToJobObject(job, child.as_raw_handle() as _);
        Some(JobObjectGuard(job))
    }
}
