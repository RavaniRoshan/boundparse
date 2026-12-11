# ADR-0010: Python and TypeScript/Node SDK Packaging Architecture

## Status
Accepted (2026-12-11)

## Context
Section 8 evaluates PyO3/`maturin` for Python and `napi-rs` or thin isolated worker/HTTP clients for Node, with strict security requirements:
- Default untrusted Python/JS usage MUST execute through the isolated worker/service boundary, never accidental in-process parsing in host interpreter memory.
- Worker binary discovery MUST be explicit and version-verified (`--version`), with zero unsanitized `PATH` injection.
- Packages must install offline without C toolchains for end users and avoid GIL stalls.

## Decision
Implement version-matched **`boundparse` (`0.1.0`) Python and TypeScript/Node SDKs** (`bindings/python/`, `bindings/node/`) backed strictly by:
1. **Explicit isolated CLI/worker subprocess transport** (`BoundParseClient` / `AsyncBoundParseClient`), discovering a sibling or explicitly passed `boundparse` binary (never `shell=True`), validating `schema=1.0` via `--version` before parsing untrusted inputs, and spawning `boundparse` which executes format adapters inside the disposable sandboxed `boundparse-worker`. This keeps the Python GIL completely unblocked during extraction without embedding Rust parser FFI inside CPython or Node V8 heaps.
2. **Typed HTTP transport** (`BoundParseHttpClient`) against `/v1/detect`, `/v1/extract`, `/v1/formats`, `/v1/capabilities`.

Pure-Python and pure-ESM TypeScript packages allow zero-compiler offline wheel/npm installation while retaining native PyO3 / napi-rs acceleration as a future opt-in optimization behind separate packaging gates if profiling justifies IPC bypass (subject to preserving process isolation).
