# WispSeek Open-Source Benchmark Suite

Reproducible benchmark script for evaluating WispSeek on your own Windows hardware and comparing live resource usage against **Windows Search** and **AnyTXT Searcher**.

## Quick Start

```powershell
# Build release binary first (or let the script pick your installed WispSeek)
cargo build --release --bin wispseek

# Run with default Scale=50 (~308 real DOCX/WPS/XLSX/OFD/MD/TXT/Code files)
powershell -ExecutionPolicy Bypass -File .\benchmarks\run_benchmark.ps1

# Larger stress run (~3,008 multi-format files) and keep corpus for AnyTXT / Windows Search comparison
powershell -ExecutionPolicy Bypass -File .\benchmarks\run_benchmark.ps1 -Scale 500 -KeepCorpus
```

## What It Measures

1. **Deterministic Multi-Format Corpus**: Generates real ZIP/XML `.docx`, `.wps`, `.xlsx`, `.ofd`, plus Chinese Markdown/TXT noise traps (`2025年，会上...`, `联合作业`, `研发展示`, `网上海报`) and Rust/TypeScript source files (`camelCase` / `snake_case`).
2. **Cold Index Speed & DB Size**: Wall-clock indexing throughput (`files/s`) and total SQLite FTS5 WAL footprint.
3. **0-Change Incremental Rescan**: Measures `mtime/size` pruning speed on an unchanged corpus.
4. **Golden Recall & Precision (12 Queries)**: Verifies Chinese multi-format recall, Pinyin initials (`cwbb`), Traditional→Simplified (`財務報表`), anti-noise traps (`年会`, `合作`, `发展`, `上海`), and code identifier recall (`UserProfile`, `HTTPTimeout`), reporting engine query latency (median / max).
5. **Honest Live Host Memory**: Samples live `PrivateMemorySize64` and `WorkingSet64` of `wispseek-gui`, Windows Search (`SearchIndexer` + filter hosts), and AnyTXT (`ATGUI` / `ATService`) if running on your machine. Never fabricates competitor numbers.
