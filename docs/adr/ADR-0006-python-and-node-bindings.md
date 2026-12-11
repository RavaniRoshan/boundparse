# ADR-0006: Python and TypeScript/Node SDK Binding Architecture

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 8 requires Python and TypeScript/Node SDKs where default untrusted usage runs through the isolated worker/service boundary rather than accidental in-process parsing of hostile documents, and without fragile runtime requirements.

## Decision
1. **Python (`bindings/python/`, package `boundparse`)**:
   - Build a hybrid PyO3 (`maturin`) + pure-Python isolated client package: expose fast Rust-backed schema/policy types and explicit `IsolatedClient` (spawning `boundparse-worker` via verified sibling/explicit path without PATH injection, or connecting to `boundparse serve`), plus explicit `InProcessTrustedClient` (only when caller explicitly opts into trusted local mode).
   - Release the Python GIL (`py.allow_threads`) around synchronous worker IPC / local parse execution.
2. **TypeScript / Node (`bindings/node/`, package `boundparse`)**:
   - Ship a zero-native-toolchain-friction, strictly typed TypeScript/ESM+CJS client that executes `boundparse-worker` (version-verified explicit path, framed IPC/JSON) or calls `boundparse serve` HTTP `/v1/*` endpoints, keeping untrusted inputs strictly isolated out-of-process by default.
   - Include generated TypeScript types synchronized with `schemas/v1/` and contract roundtrip tests against the Rust CLI/server.

## Consequences
- Untrusted inputs in Python and Node always cross the isolated worker or HTTP service boundary by default.
- Zero `node-gyp` / native ABI breakages across Node versions while preserving native PyO3 performance and GIL release for Python.
