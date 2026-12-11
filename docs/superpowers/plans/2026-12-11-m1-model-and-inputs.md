# M1: Model, Policy, Source Spool, Config, and CLI Skeleton Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans / TDD red-green-refactor.

**Goal:** Implement the deterministic v1.0 extraction model, checked resource budget/policy engine, single-pass bounded spooler, TOML config loader, and `boundparse` CLI skeleton with exit codes.

**Architecture:** `boundparse-model` defines pure acyclic schema types and invariant validators; `boundparse-policy` enforces checked `AtomicU64` resource budgets, policy hashing, and capability matrices; `boundparse-source` performs single-pass SHA-256/BLAKE3 spooling from verified handles; `boundparse-cli` exposes the command tree and exact exit codes.

**Tech Stack:** Rust 2024 (`1.99.0`), `serde`/`serde_json`, `thiserror`, `sha2`, `blake3`, `tempfile`, `toml`, `clap`, `proptest`.

## Global Constraints
- Zero `unwrap()` / `expect()` on external or document data.
- Half-open `[start, end)` byte ranges; deterministic IDs (`d0`, `b0..`, `e0..`).
- `Cargo.lock` committed; no `println!` in libraries; `clippy -D warnings` clean.
- Policy `Limits` can only narrow downward from operator ceiling; unknown TOML keys fail loudly.

## Review Focus
1. Oversized stream exceeding `max_input_bytes` mid-read -> must abort cleanly and delete temp spool file.
2. Cyclic `Block.children` or missing child ID or non-finite bbox float -> `validate_graph()` must reject.
3. Hostile filename (`../../etc/passwd\x00\n`) -> `sanitize_display_name()` strips paths/controls while preserving exact original bytes in `original_name_bytes_b64`.
4. Arithmetic overflow on `Budget::consume` (`u64::MAX`) -> checked addition prevents wrap-around.
5. Unknown TOML config key -> fails loudly with exit code `2`.

---

### Task 1: `boundparse-model` v1.0 schema, provenance, diagnostics, and graph validation
- **Files:** `crates/model/src/lib.rs`, `crates/model/src/validate.rs`, `crates/model/tests/schema_roundtrip.rs`
- **Steps:**
  - [ ] Write failing tests for canonical JSON roundtrip matching spec example, deterministic ID generation, `sanitize_display_name`, cycle detection, missing child ID rejection, and non-finite float rejection.
  - [ ] Run `cargo test -p boundparse-model` -> verify FAIL.
  - [ ] Implement `Extraction`, `Document`, `Block`, `BlockKind`, `TableCellData`, `SourceSpan`, `Locator`, `EvidenceQuality`, `Completeness`, `Diagnostic`, `MetadataEntry`, `Embedded`, `OperationalEnvelope`, `Detection`, `ExtractOptions`, `InputRef`.
  - [ ] Run `cargo test -p boundparse-model` -> verify PASS.

### Task 2: `boundparse-policy` checked budgets, cancellation, policy hash, and TOML config
- **Files:** `crates/policy/src/lib.rs`, `crates/policy/src/budget.rs`, `crates/policy/src/config.rs`, `crates/policy/tests/policy_tests.rs`
- **Steps:**
  - [ ] Write failing tests (including `proptest`!) for monotonic counters, overflow rejection, expansion ratio enforcement after 1 MiB, clamp-down ceiling enforcement, deadline/cancellation checkpointing, and unknown TOML key rejection.
  - [ ] Run `cargo test -p boundparse-policy` -> verify FAIL.
  - [ ] Implement `Limits`, `PolicyMode`, `PolicySnapshot`, `Budget`, `BudgetKind`, `BudgetError`, `BoundParseConfig`, `CapabilityMatrix`.
  - [ ] Run `cargo test -p boundparse-policy` -> verify PASS.

### Task 3: `boundparse-source` single-pass bounded spooler and streaming SHA-256/BLAKE3
- **Files:** `crates/source/src/lib.rs`, `crates/source/tests/spool_tests.rs`
- **Steps:**
  - [ ] Write failing tests for short reads (`Interrupted` + chunked reader), oversize rejection with temp file cleanup, exact SHA-256/BLAKE3 match, and `spool_path` rejecting non-files.
  - [ ] Run `cargo test -p boundparse-source` -> verify FAIL.
  - [ ] Implement `Spooler`, `SpooledInput`, `InputError`.
  - [ ] Run `cargo test -p boundparse-source` -> verify PASS.

### Task 4: `boundparse-cli` command skeleton, exit codes, completions, and `--version`
- **Files:** `crates/cli/src/main.rs`, `crates/cli/tests/cli_skeleton.rs`
- **Steps:**
  - [ ] Write failing CLI tests for `--version` output, exit code mappings, `--help`, unknown config error exit `2`, and `completions bash`.
  - [ ] Implement `clap` CLI structure for `detect`, `extract`, `batch`, `inspect`, `formats`, `doctor`, `serve`, `compare`, `cache`, `completions`.
  - [ ] Run `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`.
