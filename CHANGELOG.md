# Changelog

All notable changes to **BoundParse** (`boundparse`, provisional internal specification codename `Tika-RS`) are documented in this file.

## [0.1.0] — 2026-12-11 (M0–M11 Initial Release Candidate)

### Added
- **Core Model & Resource Policy (`boundparse-model`, `boundparse-policy`, `boundparse-source`):**
  - Versioned `1.0` canonical `Extraction`, `Document`, `Block`, `SourceSpan`, `Embedded`, `Diagnostic`, and `Completeness` schemas with acyclic DAG and span validation.
  - Checked resource counters (`Budget::consume`, expansion ratio after 1 MiB, cancellation tokens, TOML configuration, policy hash).
  - Single-pass verified input spooler with simultaneous SHA-256 and BLAKE3 hashing (`Spooler`).
- **Format Detection & Extraction Adapters (`detector`, `parsers`, `parser-office`, `parser-pdf`, `parser-mail`, `parser-archive`, `normalize`):**
  - Bounded 64 KiB magic-byte, BOM/encoding (`UTF-8`, `UTF-16LE/BE`), ZIP container marker inspection, and polyglot diagnostics.
  - Adapters for Plain text/Markdown, CSV/TSV (formula-neutralizing export), JSON/XML (DTD/XXE/XInclude forbidden), HTML (no scripts/network), DOCX, XLSX (formula literals preserved, sparse coords capped), PPTX, PDF (`lopdf 0.48.0` bounded FlateDecode/ToUnicode/scan detection), EML (RFC 5322 multipart selection & attachment graph), ZIP/TAR/GZIP (symlink/traversal rejection, cumulative expansion cap), and PNG/JPEG image dimensions & EXIF metadata.
  - Deterministic renderers (`text`, `markdown`, sanitized `html`, CSV safe/raw) and deterministic text chunking.
- **Process Isolation & Worker Supervision (`worker-protocol`, `worker`, `supervisor`, `sdk`):**
  - Length-prefixed IPC framing capped at `1 MiB` per frame and `20 MiB` per result stream.
  - Disposable `boundparse-worker` running under scrubbed env/FD inheritance, `RLIMIT_*`, `PR_SET_NO_NEW_PRIVS`, Linux Landlock ABI 7 filesystem jail, seccomp-bpf syscall allowlist, and user/network namespaces (plus Windows Job Object support in `crates/supervisor/src/windows.rs`, API-compiled via `rustc --target x86_64-pc-windows-msvc`).
  - Fail-closed capability probing (`boundparse doctor --require-hardened`) and per-job watchdog tree termination.
- **CLI, Server, Console & Bindings (`cli`, `server`, `console`, `bindings/python`, `bindings/node`):**
  - `boundparse` CLI (`detect`, `extract`, `batch`, `inspect`, `formats`, `doctor`, `serve`, `compare`, `cache`, `completions`) with optional `--ocr` local Tesseract integration (off by default).
  - Axum HTTP service (`POST /v1/detect`, `POST /v1/extract`, `/v1/formats`, `/v1/capabilities`, `/health/{live,ready}`, optional auth-gated `/metrics`), checked-in OpenAPI 3.1 spec, and pinned Apache Tika `3.3.3` compatibility subset under `/compat/tika/*`.
  - Embedded zero-CDN static inspection console (`/console/`) tested with headless Chromium Playwright against XSS and horizontal overflow.
  - Python and TypeScript/Node SDKs delegating extraction to the explicit version-verified isolated `boundparse` binary.
  - Static documentation & benchmark portal (`web/site/`) hydrated from verified `docs/benchmarks/results.json`.
