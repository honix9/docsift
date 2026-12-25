# Code Signing Policy

This program uses free code signing provided by [SignPath.io](https://about.signpath.io/), and a free code signing certificate by the [SignPath Foundation](https://signpath.org/).

## Committers & Reviewers
- **Approvers / Maintainers**: Repository owners of [`honix9/wispseek`](https://github.com/honix9/wispseek) who review pull requests and trigger tagged releases.
- **Signing Workflow**: Only binaries built from tagged commits on the `main` branch via reproducible CI pipelines are submitted for signing.

## Privacy Policy
WispSeek is a **100% local, offline-first desktop document search engine**:
- **Zero Telemetry**: WispSeek does not collect, store, or transmit analytics, crash dumps, search queries, document contents, or hardware identifiers.
- **Strictly Opt-In Network Access**:
  - Automatic update checks are **disabled by default** (`update.auto_check = false`) and, when explicitly invoked or opted in by the user, only contact HTTPS GitHub Releases endpoints (`api.github.com`, `github.com`, `*.githubusercontent.com`) and verify `SHA256SUMS.txt` before execution.
  - Optional local semantic vector search strictly enforces loopback-only addresses (`127.0.0.1`, `localhost`, `::1`).
- **Secret Firewall**: Credential files (`.env`, `.pem`, `.key`, etc.) are never indexed, and inline secrets are redacted before copying excerpts or serving local MCP responses.

## Integrity Verification
Every official release on GitHub includes a `SHA256SUMS.txt` manifest covering all Windows installers and portable ZIP archives.
