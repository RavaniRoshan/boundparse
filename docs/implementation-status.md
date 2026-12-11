# BoundParse Implementation Status Ledger

| Milestone | Scope | Status | Verification Command(s) | Evidence / Artifact Path | Notes |
| :--- | :--- | :--- | :--- | :--- | :--- |
| M0 | Research, name checks, PDF & sandbox spikes, ADRs, threat model, 20 legal fixtures | PASS | `python3 scripts/verify_manifest.py && cargo build --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo fmt --check` | `fixtures/manifest.json`, `docs/adr/`, `docs/security/threat-model.md`, `docs/benchmarks/m0-competitor-spike.md`, `Cargo.lock` | Selected public name `BoundParse` (`boundparse`); validated `lopdf`+custom decoder; verified Linux Landlock ABI 7 + seccomp + net/user namespaces; cgroup v2 unprivileged write unavailable on WSL2 (`Permission denied`); Windows Job Object API cross-compiled cleanly |
| M1 | Model, schema v1, policy/limits, bounded spool, hashes, config, CLI skeleton | PASS | `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` | `crates/model/`, `crates/policy/`, `crates/source/`, `crates/cli/`, `schemas/v1/extraction.schema.json` | 17 tests pass (model=4, policy=6 incl proptest, source=3, cli=4); deterministic IDs, checked atomic budgets, single-pass SHA-256/BLAKE3 spool |
| M2 | Detector & text/CSV/JSON/XML/HTML adapters + renderers + fuzz smoke | PASS | `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` | `crates/detector/`, `crates/parsers/`, `crates/normalize/`, `fuzz/` | 25 workspace tests pass; 20/20 legal fixtures detected; XXE DTD, deep JSON >128, polyglot, XSS/CSV neutralization verified |
| M3 | Worker protocol, supervisor, Linux sandbox, Windows Job Object cross-check, DOCX | IN_PROGRESS | - | `docs/superpowers/plans/2026-12-11-m3-isolation-and-docx.md` | Starting TDD red-green implementation |
| M4 | XLSX, PPTX, PDF adapter & page/cell evidence | NOT_STARTED | - | - | - |
| M5 | EML, ZIP/TAR/GZIP, PNG/JPEG, recursive embedded graph & shared budget | NOT_STARTED | - | - | - |
| M6 | Batch scheduler, optional BLAKE3 SQLite cache, local inspection console UI | NOT_STARTED | - | - | - |
| M7 | HTTP service (`axum`), bearer auth, OpenAPI, hardened fail-closed mode | NOT_STARTED | - | - | - |
| M8 | `/compat/tika` migration routes, pinned differential tests, migration checker | NOT_STARTED | - | - | - |
| M9 | Python (`PyO3`/`maturin`) & TypeScript/Node SDKs, optional OCR plugin spike | NOT_STARTED | - | - | - |
| M10 | Profiling, copy reduction, docs/marketing site, published benchmarks | NOT_STARTED | - | - | - |
| M11 | Release packaging, SBOM, cargo audit/deny checks, upgrade & security gates | NOT_STARTED | - | - | - |
