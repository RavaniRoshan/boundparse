# BoundParse

> Independent Rust-native document detection, extraction, and ingestion engine with explicit provenance, completeness status, and enforceable resource boundaries.

**Non-Affiliation Notice:** BoundParse (provisional internal specification codename: `Tika-RS`) is an independent open-source project licensed under `MIT OR Apache-2.0`. It is **not** affiliated with, endorsed by, or derived from Apache Tika or the Apache Software Foundation.

- **Repository:** https://github.com/RavaniRoshan/boundparse
- **Docs & Benchmarks Site (GitHub Pages):** https://ravaniroshan.github.io/boundparse/

## Project Documentation
- Architecture & Status: [Implementation Status Ledger](docs/implementation-status.md), [Master Task Checklist](docs/task-checklist.md)
- Decisions: [ADR Index](docs/adr/)
- Security & Threat Model: [Threat Model](docs/security/threat-model.md), [Disclosure Policy](docs/security/disclosure.md)
- Formats & Migration: [Supported Format Matrix](docs/compatibility/format-matrix.md), [Tika Migration Guide](docs/compatibility/tika-migration.md)
- Benchmarks & Spikes: [M0 Competitor & PDF Crate Evaluation](docs/benchmarks/m0-competitor-spike.md)

## Workspace Build & Verification
```bash
cargo build --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo fmt --check
```
