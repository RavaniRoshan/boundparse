# BoundParse Master Task Checklist (M0–M11)

## M0 — Research & Spikes
- [x] Initialize repository, `.gitignore`, `AGENTS.md`, `rust-toolchain.toml` (`1.99.0`)
- [x] Verify candidate public brand name (`BoundParse` / `boundparse`) across crates.io, PyPI, npm, GitHub, and web search
- [x] Verify upstream references R1–R17, pin exact versions/tags (`apache/tika` 3.3.3 & 4.3.0, `xberg-io/xberg` v1.5.5, `kreuzberg` 4.10.4, `yobix-ai/extractous` v0.3.0, `omniparse` 0.6.8, `docling` 2.158.0, `unstructured` 0.27.39)
- [x] Generate 20 legal baseline fixtures + 11 adversarial fixtures + `fixtures/manifest.json`
- [x] Complete M0 baseline harness measurements (Tika 3.3.3, Extractous 0.3.0, Kreuzberg 4.10.4, Omniparse 0.6.8)
- [x] Complete M0 PDF reader spike (`lopdf` vs `pdf_oxide` vs `oxidize-pdf` vs `hayro-syntax`)
- [x] Complete M0 Linux sandbox & Windows Job Object capability probes (namespaces, Landlock ABI 7, seccomp, RLIMITs, cgroup v2 probe)
- [x] Author ADRs `ADR-0001` through `ADR-0008` in `docs/adr/`
- [x] Author `docs/security/threat-model.md` and perform self-review
- [x] Create full `Cargo.toml` workspace skeleton across all `crates/*` and verify `cargo check --workspace` + `cargo test --workspace`

## M1 — Model and Inputs
- [x] Implement `crates/model` (v1.0 schema, deterministic IDs, `Document`, `Block`, `SourceSpan`, `Locator`, `EvidenceQuality`, `Completeness`, `Diagnostic`, `MetadataEntry`, `Embedded`, `OperationalEnvelope`, JSON Schema in `schemas/v1/`)
- [x] Implement `crates/policy` (checked `Budget`, `PolicyMode`, `Limits`, `PolicySnapshot`, `PolicyHash`, `CapabilityMatrix`)
- [x] Implement `crates/source` (single-pass bounded spooling, streaming SHA-256 + BLAKE3, verified file handle without path re-resolution, short-read/oversize cleanup)
- [x] Implement TOML config parser and `crates/cli` (`boundparse`) skeleton + exit codes (0, 2..9, 130) + golden roundtrip tests

## M2 — Detector and Text Adapters
- [x] Implement `crates/detector` (64 KiB sniff, magic signatures, ZIP OOXML/ODF bounded probe, BOM/UTF-16/encoding plausibility, polyglot alternative detection + diagnostics)
- [x] Implement `crates/parsers` internal `FormatAdapter` trait + Plain Text, Markdown, CSV/TSV, JSON, XML (no DTD/XXE/XInclude), HTML (no JS/CSS/network)
- [x] Implement `crates/normalize` (LF text renderer, context-escaped CommonMark Markdown renderer, HTML-escaped safe renderer, CSV formula-neutralized exporter, deterministic chunker)
- [x] Add fuzz smoke harness (`fuzz/`) and corpus metric checks

## M3 — Isolation and DOCX
- [x] Implement `crates/worker-protocol` (length-prefixed versioned IPC frames, 1 MiB frame limit, 20 MiB stream cap, malformed/oversize/out-of-order rejection before alloc)
- [x] Implement `crates/worker` + `crates/supervisor` (process pool/per-job isolation, OS sandbox profiles, deadline watchdog, tree kill, scratch cleanup, `doctor --require-hardened`)
- [x] Implement OOXML package/relationship reader (`[Content_Types].xml`, traversal & external target rejection) + DOCX adapter (`crates/parser-office`)
- [x] Run canary file outside sandbox, network denial, timeout kill, and crash recovery tests

## M4 — Office & PDF
- [x] Implement XLSX adapter (sheets, shared strings, formulas as literal, cached values, merged cells, 1900/1904 dates, sparse cell coordinate cap)
- [x] Implement PPTX adapter (relationship slide order, text shapes, speaker notes, slide+shape locators)
- [x] Implement PDF adapter (`crates/parser-pdf`) with page provenance, metadata, scan detection (`ocr_required`), encryption refusal, malformed/font diagnostics, object/stream limits

## M5 — Recursive Formats
- [x] Implement EML adapter (`crates/parser-mail`) with RFC headers, multipart alternative preference, sanitized HTML fallback, attachment graph
- [x] Implement ZIP/TAR/GZIP adapter (`crates/parser-archive`) with streaming enumeration, zip-bomb ratio enforcement, traversal/symlink/device rejection, shared budget
- [x] Implement PNG/JPEG image metadata & pixel-bound adapter (no OCR by default)
- [x] Verify deterministic recursive `Embedded` graph invariants (acyclic, valid IDs, explicit child states)

## M6 — Batch and Local Console
- [x] Implement batch scheduler (`boundparse batch`), deterministic JSONL ordering, per-item exit codes
- [x] Implement optional opt-in BLAKE3 + SQLite (`rusqlite`) cache with owner-only perms, atomic writes, `cache prune`
- [x] Build accessible local inspection console (`web/console/`, embedded via `crates/console` with zero CDN, strict CSP, light/dark, WCAG 2.2 AA, Playwright XSS & keyboard tests)

## M7 — Service
- [x] Implement `crates/server` (`axum`, `POST /v1/detect`, `POST /v1/extract`, `GET /v1/formats`, `GET /v1/capabilities`, `/health/live`, `/health/ready`, `/metrics`)
- [x] Implement constant-time bearer token auth before body spool, loopback CSRF/Origin guards, queue backpressure (`429`), `413`/`415`/`422`/`503`/`504` mappings, graceful drain
- [x] Generate & test OpenAPI schema + hardened fail-closed deployment tests (`deploy/`)

## M8 — Tika Migration
- [x] Implement `/compat/tika` pinned Tika 3.x subset (`PUT /tika`, `PUT /meta`, `PUT /rmeta/text`, `PUT /detect/stream`, `GET /version`, `GET /parsers/details`) + honest capability headers
- [x] Implement differential test suite against `tika-app-3.3.3.jar` / `tika-server` and `boundparse compare` / migration checker + `docs/compatibility/tika-migration.md`

## M9 — Bindings & Optional OCR
- [x] Implement Python SDK (`bindings/python/`, `BoundParseClient` isolated worker path + async/HTTP + wheel install test) and run contract tests
- [x] Implement TypeScript/Node SDK (`bindings/node/`, isolated worker subprocess/HTTP client + TypeScript `.d.ts`) and run contract tests
- [x] Evaluate & implement optional local Tesseract OCR adapter behind explicit opt-in flag (`--ocr`, off by default) with bounded quality test and ADR-0011

## M10 — Polish & Performance
- [x] Profile & optimize copies/allocations, publish real benchmarks (`docs/benchmarks/`) comparing BoundParse vs Tika 3.3.3 / Extractous / Kreuzberg / Omniparse
- [x] Build static docs & landing site (`web/site/`) from real benchmark JSON & honest compatibility claims
- [x] Verify accessibility, privacy controls, and quality/latency/memory thresholds

## M11 — Release Packaging & Gates
- [x] Build cross-platform / release artifacts (`dist/`, Linux GNU packaged & smoke-tested; Windows/macOS/aarch64 configured in `.github/workflows/release.yml`)
- [x] Generate SPDX SBOM (`dist/sbom.spdx.json`), SHA-256 checksums (`dist/artifacts/SHA256SUMS`), dependency license inventory (`THIRD_PARTY_NOTICES.md`), `deny.toml` policy, CI audit workflow
- [x] Complete final whole-branch security & code review, verify zero release blockers on Linux GNU, finalize `docs/implementation-status.md`
