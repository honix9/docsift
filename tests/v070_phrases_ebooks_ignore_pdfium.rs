//! End-to-end integration tests for WispSeek v0.7.0:
//! - Phrase-level regional Traditional/Simplified normalization (軟體↔软件, 記憶體↔内存, 專案↔项目)
//! - Per-directory `.wispseekignore` exclusion rules (dir/, *.ext, exact filename)
//! - Pure-Rust `.mobi` PalmDOC ebook extraction (both uncompressed & PalmDOC LZ77 compressed)
//! - `.chm` ITSF text extraction

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use wispseek::index::Store;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-v070-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Builds a minimal valid PalmDOC/MOBI file with 1 text record (`compression`: 1=none, 2=LZ77).
fn write_minimal_mobi(path: &Path, compression: u16, payload: &[u8]) {
    let mut buf = vec![0u8; 78 + 2 * 8];
    buf[..4].copy_from_slice(b"BOOK");
    buf[60..68].copy_from_slice(b"BOOKMOBI");
    // Record count = 2 (record 0 = PalmDOC header, record 1 = text payload)
    buf[76..78].copy_from_slice(&2u16.to_be_bytes());
    let rec0_off = buf.len() as u32;
    let rec1_off = rec0_off + 16;
    buf[78..82].copy_from_slice(&rec0_off.to_be_bytes());
    buf[86..90].copy_from_slice(&rec1_off.to_be_bytes());

    // Record 0: 16-byte PalmDOC header
    let mut rec0 = [0u8; 16];
    rec0[0..2].copy_from_slice(&compression.to_be_bytes());
    rec0[4..8].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    rec0[8..10].copy_from_slice(&1u16.to_be_bytes()); // 1 text record
    rec0[10..12].copy_from_slice(&4096u16.to_be_bytes());
    buf.extend_from_slice(&rec0);
    buf.extend_from_slice(payload);
    fs::write(path, buf).expect("write mobi");
}

#[test]
fn v070_regional_phrases_wispseekignore_and_ebooks_end_to_end() {
    let root = make_temp_dir("corpus");
    let db_dir = make_temp_dir("db");

    // 1. `.wispseekignore` rules: ignore `drafts/` dir, `*.bak`, and `secret_note.txt`
    fs::write(
        root.join(".wispseekignore"),
        "# comment line\ndrafts/\n*.bak\nsecret_note.txt\n",
    )
    .expect("write ignore");
    fs::create_dir_all(root.join("drafts")).expect("mkdir drafts");
    fs::write(
        root.join("drafts").join("hidden.txt"),
        "should_never_be_indexed_draft",
    )
    .expect("draft");
    fs::write(root.join("old.bak"), "should_never_be_indexed_bak").expect("bak");
    fs::write(
        root.join("secret_note.txt"),
        "should_never_be_indexed_secret",
    )
    .expect("secret");

    // 2. Traditional/Taiwan technical phrases document
    fs::write(
        root.join("tw_spec.txt"),
        "本專案採用高效能伺服器與低記憶體資料庫，完成跨平台軟體開發。",
    )
    .expect("write tw");

    // 3. Uncompressed MOBI ebook
    write_minimal_mobi(
        &root.join("guide.mobi"),
        1,
        "<html><body><h1>电子书指南</h1><p>mobi_uncompressed_token_2026</p></body></html>"
            .as_bytes(),
    );

    // 4. PalmDOC LZ77 compressed MOBI ebook (uses 0xC0..0xFF space+char encoding)
    // "hello world" -> b"hello" + (b'w' | 0x80) + b"orld"
    let mut lz77 = Vec::new();
    lz77.extend_from_slice(b"<p>mobi_lz77");
    lz77.push(b't' | 0x80); // " t"
    lz77.extend_from_slice(b"oken_2026</p>");
    write_minimal_mobi(&root.join("compressed.azw3"), 2, &lz77);

    // 5. Minimal ITSF CHM file containing readable HTML topic
    let mut chm_bytes = b"ITSF\x03\x00\x00\x00\x60\x00\x00\x00".to_vec();
    chm_bytes.extend_from_slice(&[0u8; 32]);
    chm_bytes.extend_from_slice(
        "<html><body>帮助手册内容 chm_manual_token_2026</body></html>".as_bytes(),
    );
    fs::write(root.join("help.chm"), chm_bytes).expect("write chm");

    let mut store = Store::open(db_dir.join("v070.db")).expect("open");
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store.add_root(&root).expect("add root");
    let stats = store.scan().expect("scan");
    assert_eq!(
        stats.indexed, 4,
        "expected 4 indexed docs (tw + mobi + azw3 + chm), got {stats:?}"
    );

    // Verify `.wispseekignore` excluded all 3 ignored targets + `.wispseekignore` itself
    assert_eq!(
        store
            .search("should_never_be_indexed_draft", 10, 0)
            .expect("s1")
            .total,
        0
    );
    assert_eq!(
        store
            .search("should_never_be_indexed_bak", 10, 0)
            .expect("s2")
            .total,
        0
    );
    assert_eq!(
        store
            .search("should_never_be_indexed_secret", 10, 0)
            .expect("s3")
            .total,
        0
    );

    // Verify regional phrase normalization (Simplified mainland terms hit Taiwan Traditional doc!)
    assert_eq!(
        store
            .search("软件开发 & 内存数据库 & 项目 & 服务器", 10, 0)
            .expect("phrases")
            .total,
        1
    );

    // Verify MOBI, LZ77 AZW3, and CHM extraction
    assert_eq!(
        store
            .search("电子书指南 & mobi_uncompressed_token_2026", 10, 0)
            .expect("mobi")
            .total,
        1
    );
    assert_eq!(
        store
            .search("mobi_lz77 & token_2026", 10, 0)
            .expect("azw3")
            .total,
        1
    );
    assert_eq!(
        store
            .search("帮助手册内容 & chm_manual_token_2026", 10, 0)
            .expect("chm")
            .total,
        1
    );

    drop(store);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&db_dir);
}
