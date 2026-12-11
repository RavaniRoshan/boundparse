# BoundParse (provisional internal codename: Tika-RS) — Engineering Guide

> This repository builds **BoundParse** (`boundparse`), an independent, Rust-native document detection, extraction, and ingestion engine with explicit provenance, completeness status, and enforceable resource boundaries. `Tika-RS` was the provisional internal codename used in the initial specification and MUST NOT be used to imply Apache Software Foundation affiliation.

## Core Architectural Invariants
1. **Dependency direction flows inward:**
   - `boundparse-model`: pure versioned schemas, provenance spans, diagnostics, and completeness enums. Zero parser, IO, HTTP, or runtime dependencies.
   - `boundparse-policy`: typed budgets, checked resource accounting, policy snapshots, and enforcement capability records. Depends only on `boundparse-model`.
   - `boundparse-source`: bounded input spooling, streaming SHA-256/BLAKE3 hashing, safe handle opening (no path re-resolution). Depends on `boundparse-model` and `boundparse-policy`.
   - `boundparse-detector`: magic bytes, bounded 64 KiB sniff, container markers, BOM/encoding plausibility, polyglot warnings.
   - `boundparse-parsers` & format crates (`parser-office`, `parser-pdf`, `parser-mail`, `parser-archive`): implement internal `FormatAdapter` with `Budget` & `Checkpoint` checks. No async inside CPU parser hot paths.
   - `boundparse-normalize`: deterministic block ordering, text/Markdown/HTML/CSV safe renderers, deterministic chunking.
   - `boundparse-worker-protocol`: length-prefixed versioned IPC framing (1 MiB max frame, 20 MiB max stream).
   - `boundparse-worker`: sandbox payload binary owning all format adapters. Drops privileges, enforces scratch/RLIMITs/Landlock/seccomp/namespaces on supported Linux.
   - `boundparse-supervisor`: worker pool, process-tree killing, deadline enforcement, OS sandbox setup. Depends on `worker-protocol` and OS shims, NEVER on format parsers.
   - `boundparse-sdk`: public `Engine::builder().policy(...).build()`, sync & async isolated wrappers, typed `ExtractionError`.
   - `boundparse-cli` (`boundparse`), `boundparse-server`, `boundparse-console`: depend on `sdk`/`supervisor`/`model`/`policy`. Server NEVER invokes parsers in-process for untrusted requests.

2. **Trust & Safety Rules:**
   - Never use `unwrap()` or `expect()` on external or document-derived data.
   - Never trust filenames, `Content-Length`, declared ZIP uncompressed sizes, or client MIME headers.
   - Never execute macros, JavaScript, formulas, DTD/external entities, XInclude, or fetch remote URLs during extraction.
   - Never claim a control is enforced when the OS/kernel denies it; record `Enforced`, `Cooperative`, or `Unavailable` truthfully and fail closed in hardened mode.
   - Never use `std::println!` / `eprintln!` inside library crates; use `tracing` (stderr) in supervisor/server/worker and explicit stdout writers only in `cli`.
   - All `unsafe` code is isolated to OS sandbox shim modules (`supervisor` / `worker`) with explicit `// SAFETY:` comments.

3. **Verification Gates:**
   - Always run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` after every meaningful vertical slice.
   - Maintain `docs/implementation-status.md` with exact commands and artifact paths.
   - Only run adversarial/hostile fixtures inside isolated worker execution or dedicated unit/integration tests designed for containment.
