# ADR-0002: Rust Toolchain, Edition 2024, License, and Audited Dependencies

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 3 requests Rust edition 2024 if verified with toolchain and dependencies, pinning `rust-toolchain.toml`, declaring MSRV, licensing original code Apache-2.0 or MIT/Apache-2.0 dual, and banning JVM/Tika in production.

## Verification Performed (2026-12-11)
- Local toolchain verified: `rustc 1.99.0 (b940084d7 2026-09-28)`, `cargo 1.99.0`.
- Targets installed: `x86_64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `x86_64-pc-windows-msvc`.
- `rust-toolchain.toml` pins `channel = "1.99.0"`.
- Verified crate licenses, versions, and MSRVs directly against `crates.io` API:
  - Core/Schema/Policy/CLI: `serde 1.0.230` (MIT/Apache-2.0), `serde_json 1.0.157` (MIT/Apache-2.0), `thiserror 2.0.21` (MIT/Apache-2.0), `clap 4.6.10` (MIT/Apache-2.0, MSRV 1.85), `toml 0.9` (MIT/Apache-2.0), `tracing 0.1.44` (MIT), `sha2 0.10/0.11` (MIT/Apache-2.0), `blake3 1.8.9` (CC0-1.0 OR Apache-2.0), `tempfile 3.27.0` (MIT/Apache-2.0), `subtle 2.6.1` (BSD-3-Clause).
  - Formats: `encoding_rs 0.8.44` ((Apache-2.0 OR MIT) AND BSD-3-Clause, MSRV 1.88), `csv 1.4.0` (Unlicense/MIT), `quick-xml 0.42.0` (MIT, MSRV 1.86), `html5ever 0.26.0` (MIT/Apache-2.0) / `scraper 0.18.1` (ISC), `zip 9.9.0` (MIT, MSRV 1.89, `default-features = false, features = ["deflate"]` to avoid C `zstd-sys`), `tar 0.4.46` (MIT/Apache-2.0), `flate2 1.1.11` (MIT/Apache-2.0), `calamine 0.40.0` (MIT, MSRV 1.89), `lopdf 0.48.0` (MIT, MSRV 1.88), `mailparse 0.19.0` (0BSD, MSRV 1.85), `image 0.25.10` (MIT/Apache-2.0, `default-features = false, features = ["png", "jpeg"]`), `kamadak-exif 0.5.5` (BSD-2-Clause).
  - Sandbox/Service: `rustix 1.1.6` (Apache-2.0/MIT), `nix 0.32.0` (MIT), `landlock 0.4.8` (MIT/Apache-2.0), `seccompiler 0.5.0` (Apache-2.0 OR BSD-3-Clause), `windows-sys 0.101.0` (MIT/Apache-2.0), `axum 0.8.9` (MIT), `tokio 1.54.1` (MIT), `tower 0.5.3` (MIT), `tower-http 0.7.1` (MIT), `utoipa 6.0.0` (MIT/Apache-2.0), `rusqlite 0.44.0` (MIT, MSRV 1.89, `bundled` SQLite C code isolated strictly to optional local cache in `sdk`).
  - Testing/Fuzzing/Benches: `proptest 1.12.0` (MIT/Apache-2.0), `criterion 0.8.2` (MIT/Apache-2.0), `libfuzzer-sys 0.4.13`.

## Decision
1. Use **Rust edition 2024** and declare workspace MSRV **`rust-version = "1.92"`** (all chosen crates are <= 1.89 MSRV, and pinned `rust-toolchain.toml` is `1.99.0`).
2. Dual-license all original code under **`MIT OR Apache-2.0`**.
3. Keep all document parsers pure Rust (no C/C++ native parsers like PDFium or `zstd-sys` in default builds). Disclose `rusqlite` `bundled` C SQLite strictly for the optional, off-by-default local cache in `sdk`.
4. Commit `Cargo.lock` for deterministic application/workspace builds and enforce `deny.toml` license/source/advisory checks.
