# Security Policy

## Local-First Privacy Guarantee

WispSeek is designed for confidential and air-gapped document workflows:

- **Zero Cloud / Zero Telemetry**: WispSeek performs zero outbound network requests by default.
- **Loopback-Only Local Services**: Both the embedded HTTP API (`wispseek serve`) and optional local semantic reranker (`rerank.endpoint`) strictly reject non-loopback hosts (`127.0.0.1` / `localhost` / `[::1]` only).
- **Subprocess Sandboxing for Untrusted Documents**: Complex binary parsers (Office, PDF, PDFium, WinRT OCR, archives) execute inside isolated `--extract-worker` child processes with Windows Job Object memory/process limits and hard timeouts, protecting the main index and UI against malformed documents or parser crashes.
- **No Unbounded Regex ReDoS**: Regular expression search uses Rust's linear-time NFA `regex` engine with compiled size caps.

## Reporting a Vulnerability

If you discover a security issue (such as a path traversal, parser crash/DoS, privilege escalation, or unintended network egress), please **do not** open a public issue with exploit details.

Instead:
1. Use GitHub's private **Security Advisory** ("Report a vulnerability") on the repository, or contact the maintainers privately.
2. Include a minimal reproduction file or command, OS version, and WispSeek version (`wispseek --version`).
3. We aim to acknowledge reports within 72 hours and publish a patched release with a clear advisory.
