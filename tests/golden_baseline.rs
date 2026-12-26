//! WispSeek Golden Baseline Suite (Step 2 — Reproducible Recall, Incremental & Mutation Gate).
//!
//! Programmatically generates a deterministic multi-format corpus (DOCX, WPS, XLSX, OFD, PDF,
//! Chinese Markdown/Text noise traps, and Rust/TypeScript/Python code files) and verifies:
//!   1. Chinese phrase recall & cross-boundary/cross-punctuation precision across all formats.
//!   2. Incremental update lifecycle (0-change idempotency, modify old->new with zero stale ghosts, add).
//!   3. File rename, directory move, and deletion convergence with SQLite integrity check.
//!
//! Run solo before any tokenizer or index change:
//!   `cargo test --test golden_baseline -- --nocapture`

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use wispseek::index::{SearchFilter, Store};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "wispseek-golden-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_ooxml_word_doc(path: &Path, paragraphs: &[&str]) {
    let f = File::create(path).expect("create docx/wps");
    let mut z = ZipWriter::new(f);
    let opts = SimpleFileOptions::default();
    z.start_file("[Content_Types].xml", opts).expect("ct");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#,
    )
    .expect("ct write");
    z.start_file("word/document.xml", opts).expect("doc");
    let mut body = String::new();
    for p in paragraphs {
        body.push_str("<w:p><w:r><w:t>");
        body.push_str(p);
        body.push_str("</w:t></w:r></w:p>");
    }
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{body}</w:body>
</w:document>"#
    );
    z.write_all(xml.as_bytes()).expect("doc write");
    z.finish().expect("finish docx/wps");
}

fn write_minimal_xlsx(path: &Path, shared_strings: &[&str]) {
    let f = File::create(path).expect("create xlsx");
    let mut z = ZipWriter::new(f);
    let opts = SimpleFileOptions::default();
    z.start_file("[Content_Types].xml", opts).expect("ct");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
</Types>"#,
    )
    .expect("ct write");
    z.start_file("_rels/.rels", opts).expect("rels");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
    )
    .expect("rels write");
    z.start_file("xl/_rels/workbook.xml.rels", opts)
        .expect("wb rels");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#,
    )
    .expect("wb rels write");
    z.start_file("xl/workbook.xml", opts).expect("wb");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Summary" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
    )
    .expect("wb write");

    z.start_file("xl/sharedStrings.xml", opts).expect("ss");
    let mut ss = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{0}" uniqueCount="{0}">"#,
        shared_strings.len()
    );
    for s in shared_strings {
        ss.push_str("<si><t>");
        ss.push_str(s);
        ss.push_str("</t></si>");
    }
    ss.push_str("</sst>");
    z.write_all(ss.as_bytes()).expect("ss write");

    z.start_file("xl/worksheets/sheet1.xml", opts)
        .expect("sheet1");
    let mut rows = String::new();
    for (idx, _) in shared_strings.iter().enumerate() {
        let r = idx + 1;
        rows.push_str(&format!(
            r#"<row r="{r}"><c r="A{r}" t="s"><v>{idx}</v></c></row>"#
        ));
    }
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#
    );
    z.write_all(sheet.as_bytes()).expect("sheet1 write");
    z.finish().expect("finish xlsx");
}

fn write_minimal_ofd(path: &Path, lines: &[&str]) {
    let f = File::create(path).expect("create ofd");
    let mut z = ZipWriter::new(f);
    let opts = SimpleFileOptions::default();
    z.start_file("OFD.xml", opts).expect("ofd.xml");
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016" Version="1.1">
  <ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody>
</ofd:OFD>"#,
    )
    .expect("ofd.xml write");
    z.start_file("Doc_0/Pages/Page_0/Content.xml", opts)
        .expect("content.xml");
    let mut objs = String::new();
    for (i, line) in lines.iter().enumerate() {
        objs.push_str(&format!(
            r#"<ofd:TextObject ID="{i}"><ofd:TextCode>{line}</ofd:TextCode></ofd:TextObject>"#
        ));
    }
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:Page xmlns:ofd="http://www.ofdspec.org/2016">
  <ofd:Content><ofd:Layer ID="1">{objs}</ofd:Layer></ofd:Content>
</ofd:Page>"#
    );
    z.write_all(content.as_bytes()).expect("content write");
    z.finish().expect("finish ofd");
}

/// Writes a valid, cross-platform PDF 1.5 file using `lopdf` extractable identically by
/// both `lopdf` (Linux/macOS/Lite) and `pdfium.dll` (Windows Full).
fn write_minimal_pdf(path: &Path, ascii_lines: &[&str]) {
    use lopdf::content::{Content, Operation};
    use lopdf::{dictionary, Document, Object, Stream};

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });

    let mut ops = Vec::new();
    for (idx, line) in ascii_lines.iter().enumerate() {
        let y = 720 - (idx as i32) * 20;
        ops.push(Operation::new("BT", vec![]));
        ops.push(Operation::new("Tf", vec!["F1".into(), 12.into()]));
        ops.push(Operation::new("Td", vec![50.into(), y.into()]));
        ops.push(Operation::new("Tj", vec![Object::string_literal(*line)]));
        ops.push(Operation::new("ET", vec![]));
    }

    let content = Content { operations: ops };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("save pdf");
}

fn populate_golden_corpus(corpus: &Path) {
    let office_dir = corpus.join("office");
    let gov_dir = corpus.join("gov");
    let code_dir = corpus.join("code");
    let notes_dir = corpus.join("notes");
    fs::create_dir_all(&office_dir).expect("mkdir office");
    fs::create_dir_all(&gov_dir).expect("mkdir gov");
    fs::create_dir_all(&code_dir).expect("mkdir code");
    fs::create_dir_all(&notes_dir).expect("mkdir notes");

    // 1) DOCX (Chinese office report)
    write_ooxml_word_doc(
        &office_dir.join("2026年丹东港年度预算执行方案_终稿.docx"),
        &[
            "丹东港口集团2026年度预算执行与合规治理专项方案",
            "各部门严格落实旧审批条款与安全生产责任制，推动战略合作协议落地。",
        ],
    );

    // 2) WPS (modern XML/ZIP `.wps` Chinese SOE meeting minutes)
    write_ooxml_word_doc(
        &gov_dir.join("党委会纪要_三重一大制度落实.wps"),
        &[
            "专题审议三重一大决策清单与年度工作会议部署要求",
            "建立廉洁风险防控机制与巡察整改台账闭环销号制度。",
        ],
    );

    // 3) XLSX (Chinese financial summary — also tests pinyin `cwbb` & T2S `財務報表`)
    write_minimal_xlsx(
        &office_dir.join("2026财务报表_季度汇总.xlsx"),
        &[
            "2026年一季度财务报表汇总",
            "营业收入同比增长",
            "归母净利润专项核算",
            "资产负债率控制目标",
        ],
    );

    // 4) OFD (Chinese government standard electronic document)
    write_minimal_ofd(
        &gov_dir.join("关于开展安全隐患排查的通知.ofd"),
        &[
            "丹东港口集团有限公司关于开展安全隐患排查的通知",
            "请各基层单位于月底前完成应急预案演练并报送整改台账。",
        ],
    );

    // 5) PDF (cross-platform extractable PDF 1.4)
    write_minimal_pdf(
        &office_dir.join("port_contract_2026.pdf"),
        &[
            "Contract ID: PORT-2026-AUDIT-8841",
            "ISO27001 Security Compliance Review for DandongPort",
        ],
    );

    // 6) Chinese positive document (genuine phrase occurrences)
    fs::write(
        notes_dir.join("positive_cjk.txt"),
        "2026年公司年会筹备方案已经批准。\n推动高质量发展，深化上海港口集团战略合作项目。\n",
    )
    .expect("write positive_cjk");

    // 7) Chinese noise-trap document (cross-punctuation & cross-word bigram glue traps)
    fs::write(
        notes_dir.join("noise_traps.md"),
        "# 历史记录\n2025年，会上讨论了港区联合作业安全规范。\n最新成果研发展示中心发布了网上海报宣传物料。\n",
    )
    .expect("write noise_traps");

    // 8) Source code corpus (baseline for exact identifiers & future camelCase/snake_case work)
    fs::write(
        code_dir.join("user_service.rs"),
        "pub fn sync_ledger_records(batch_size: usize) -> usize { batch_size }\nconst HTTP_TIMEOUT_MS: u64 = 4000;\n",
    )
    .expect("write rust file");

    fs::write(
        code_dir.join("OrderController.ts"),
        "export async function getUserProfile(orderId: string) { return parseInvoicePdf(orderId); }\n",
    )
    .expect("write ts file");
}

fn open_golden_store(db_path: &Path, corpus: &Path) -> Store {
    let mut store = Store::open(db_path).expect("open store");
    store.set_worker_exe(PathBuf::from(env!("CARGO_BIN_EXE_wispseek")));
    store.add_root(corpus).expect("add root");
    store
}

fn hit_basenames(store: &Store, query: &str) -> Vec<String> {
    let res = store
        .search_filtered(query, 50, 0, &SearchFilter::default())
        .unwrap_or_else(|e| panic!("search failed for `{query}`: {e:?}"));
    res.hits
        .into_iter()
        .map(|h| {
            Path::new(&h.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&h.path)
                .to_string()
        })
        .collect()
}

#[test]
fn golden_01_cjk_phrase_recall_and_precision_baseline() {
    let root = unique_temp_dir("recall");
    let corpus = root.join("corpus");
    let db_path = root.join("golden.db");
    populate_golden_corpus(&corpus);

    let mut store = open_golden_store(&db_path, &corpus);
    let t0 = Instant::now();
    let stats = store.scan_with_control(false, None, None).expect("scan");
    let index_ms = t0.elapsed().as_millis();

    assert_eq!(stats.seen, 9, "expected all 9 synthetic golden files seen");
    assert_eq!(
        stats.indexed, 9,
        "expected all 9 golden files indexed cleanly without errors (errors={})",
        stats.errors
    );

    struct GoldenCase<'a> {
        query: &'a str,
        must_include: &'a [&'a str],
        must_exclude: &'a [&'a str],
    }

    let cases = [
        // Multi-format Chinese & office recall
        GoldenCase {
            query: "年度预算",
            must_include: &["2026年丹东港年度预算执行方案_终稿.docx"],
            must_exclude: &["noise_traps.md"],
        },
        GoldenCase {
            query: "三重一大",
            must_include: &["党委会纪要_三重一大制度落实.wps"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "廉洁风险防控",
            must_include: &["党委会纪要_三重一大制度落实.wps"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "归母净利润",
            must_include: &["2026财务报表_季度汇总.xlsx"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "安全隐患排查",
            must_include: &["关于开展安全隐患排查的通知.ofd"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "PORT-2026-AUDIT-8841",
            must_include: &["port_contract_2026.pdf"],
            must_exclude: &[],
        },
        // Proper noun recall across formats
        GoldenCase {
            query: "丹东港",
            must_include: &[
                "2026年丹东港年度预算执行方案_终稿.docx",
                "关于开展安全隐患排查的通知.ofd",
            ],
            must_exclude: &["noise_traps.md"],
        },
        // Pinyin initials filename recall + Traditional-to-Simplified recall
        GoldenCase {
            query: "cwbb",
            must_include: &["2026财务报表_季度汇总.xlsx"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "財務報表",
            must_include: &["2026财务报表_季度汇总.xlsx"],
            must_exclude: &[],
        },
        // Chinese clause-barrier & cross-word boundary precision (ZERO false noise!)
        GoldenCase {
            query: "年会",
            must_include: &["positive_cjk.txt"],
            must_exclude: &["noise_traps.md"],
        },
        GoldenCase {
            query: "合作",
            must_include: &["positive_cjk.txt", "2026年丹东港年度预算执行方案_终稿.docx"],
            must_exclude: &["noise_traps.md"],
        },
        GoldenCase {
            query: "发展",
            must_include: &["positive_cjk.txt"],
            must_exclude: &["noise_traps.md"],
        },
        GoldenCase {
            query: "上海",
            must_include: &["positive_cjk.txt"],
            must_exclude: &["noise_traps.md"],
        },
        // Code exact identifier baseline
        GoldenCase {
            query: "sync_ledger_records",
            must_include: &["user_service.rs"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "getUserProfile",
            must_include: &["OrderController.ts"],
            must_exclude: &[],
        },
        // Step 3.1: camelCase / PascalCase / snake_case / cross-convention code identifier recall
        GoldenCase {
            query: "UserProfile",
            must_include: &["OrderController.ts"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "InvoicePdf",
            must_include: &["OrderController.ts"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "Controller",
            must_include: &["OrderController.ts"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "ledger",
            must_include: &["user_service.rs"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "Timeout",
            must_include: &["user_service.rs"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "HTTPTimeout",
            must_include: &["user_service.rs"],
            must_exclude: &[],
        },
        GoldenCase {
            query: "user_profile",
            must_include: &["OrderController.ts"],
            must_exclude: &[],
        },
    ];

    let q_start = Instant::now();
    for c in &cases {
        let hits = hit_basenames(&store, c.query);
        for req in c.must_include {
            assert!(
                hits.iter().any(|h| h == req),
                "GOLDEN RECALL FAIL: query `{}` missed expected `{req}` (got: {hits:?})",
                c.query
            );
        }
        for bad in c.must_exclude {
            assert!(
                !hits.iter().any(|h| h == bad),
                "GOLDEN PRECISION FAIL: query `{}` returned forbidden noise `{bad}` (got: {hits:?})",
                c.query
            );
        }
    }
    let q_ms = q_start.elapsed().as_millis();
    println!(
        "GOLDEN_BASELINE_01_PASS: corpus=9_files index_ms={index_ms} queries={} query_total_ms={q_ms}",
        cases.len()
    );

    drop(store);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_02_incremental_update_lifecycle() {
    let root = unique_temp_dir("incremental");
    let corpus = root.join("corpus");
    let db_path = root.join("golden.db");
    populate_golden_corpus(&corpus);

    let mut store = open_golden_store(&db_path, &corpus);
    let s1 = store
        .scan_with_control(false, None, None)
        .expect("initial scan");
    assert_eq!(s1.indexed, 9);

    // 1) Zero-change rescan must be strictly idempotent.
    let s2 = store
        .scan_with_control(false, None, None)
        .expect("no-op rescan");
    assert_eq!(s2.indexed, 0);
    assert_eq!(s2.updated, 0);
    assert_eq!(s2.removed, 0);

    // 2) Modify existing DOCX + TXT (ensure size & mtime advance) and add a brand-new OFD.
    let docx_path = corpus
        .join("office")
        .join("2026年丹东港年度预算执行方案_终稿.docx");
    write_ooxml_word_doc(
        &docx_path,
        &[
            "丹东港口集团2026年度预算执行与合规治理专项方案（修订版）",
            "已废止旧条文，全面执行新修订合规细则2026与数字化监管要求。",
        ],
    );
    let txt_path = corpus.join("notes").join("positive_cjk.txt");
    fs::write(
        &txt_path,
        "2026年公司年会筹备方案已更新为冬季港区专项保障会。\n新增增量索引验证关键词：翡翠湾码头扩建工程。\n",
    )
    .expect("update txt");
    let new_ofd = corpus.join("gov").join("新增应急预案2026.ofd");
    write_minimal_ofd(
        &new_ofd,
        &["2026年冬季防寒防冻应急预案正式发布，强化码头巡检。"],
    );

    let s3 = store
        .scan_with_control(false, None, None)
        .expect("incremental rescan");
    assert_eq!(s3.updated, 2, "expected 2 updated files, got {:?}", s3);
    assert_eq!(s3.indexed, 1, "expected 1 newly added file, got {:?}", s3);
    assert_eq!(s3.removed, 0);

    // Old removed text MUST NOT linger as stale ghost hits.
    assert!(
        hit_basenames(&store, "旧审批条款").is_empty(),
        "stale text `旧审批条款` leaked after DOCX update"
    );
    // Updated & added texts MUST be recalled immediately.
    assert!(hit_basenames(&store, "新修订合规细则2026")
        .contains(&"2026年丹东港年度预算执行方案_终稿.docx".to_string()));
    assert!(hit_basenames(&store, "翡翠湾码头扩建工程").contains(&"positive_cjk.txt".to_string()));
    assert!(hit_basenames(&store, "防寒防冻应急预案").contains(&"新增应急预案2026.ofd".to_string()));
    assert_eq!(
        store.quick_integrity_check().expect("integrity check"),
        "ok"
    );

    println!("GOLDEN_BASELINE_02_PASS: noop=0 updated=2 added=1 stale_ghosts=0");
    drop(store);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn golden_03_rename_move_and_delete_convergence() {
    let root = unique_temp_dir("rename-delete");
    let corpus = root.join("corpus");
    let db_path = root.join("golden.db");
    populate_golden_corpus(&corpus);

    let mut store = open_golden_store(&db_path, &corpus);
    let s1 = store
        .scan_with_control(false, None, None)
        .expect("initial scan");
    assert_eq!(s1.indexed, 9);

    // 1) Rename + move `notes/positive_cjk.txt` -> `archive/2026_年会终版_renamed.txt`
    let archive_dir = corpus.join("archive");
    fs::create_dir_all(&archive_dir).expect("mkdir archive");
    let old_txt = corpus.join("notes").join("positive_cjk.txt");
    let moved_txt = archive_dir.join("2026_年会终版_renamed.txt");
    fs::rename(&old_txt, &moved_txt).expect("rename & move txt");

    // 2) Delete XLSX and PDF files
    fs::remove_file(corpus.join("office").join("2026财务报表_季度汇总.xlsx")).expect("rm xlsx");
    fs::remove_file(corpus.join("office").join("port_contract_2026.pdf")).expect("rm pdf");

    let s2 = store
        .scan_with_control(false, None, None)
        .expect("post-mutation scan");
    assert_eq!(s2.seen, 7, "9 initial - 2 deleted = 7 remaining files");
    assert_eq!(
        s2.indexed, 1,
        "renamed/moved file should be indexed at its new path"
    );
    assert_eq!(
        s2.removed, 3,
        "1 old moved path + 2 deleted files = 3 removed entries"
    );

    // Renamed/moved file must appear ONLY at the new path, zero duplicates!
    let moved_hits = hit_basenames(&store, "高质量发展");
    assert_eq!(
        moved_hits,
        vec!["2026_年会终版_renamed.txt".to_string()],
        "expected only the new moved path without old duplicate"
    );
    assert!(
        hit_basenames(&store, "年会终版").contains(&"2026_年会终版_renamed.txt".to_string()),
        "new filename should be searchable immediately"
    );

    // Deleted files must yield zero hits.
    assert!(hit_basenames(&store, "PORT-2026-AUDIT-8841").is_empty());
    assert!(hit_basenames(&store, "归母净利润").is_empty());

    // Database integrity must remain spotless.
    assert_eq!(
        store.quick_integrity_check().expect("integrity check"),
        "ok"
    );
    assert_eq!(store.status().expect("status").files, 7);

    println!("GOLDEN_BASELINE_03_PASS: renamed_moved=1 deleted=2 duplicates=0 integrity=ok");
    drop(store);
    let _ = fs::remove_dir_all(&root);
}
