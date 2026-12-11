# M2: Detector, Text/CSV/JSON/XML/HTML Adapters, Normalizers, and Fuzz Smoke Plan

**Goal:** Implement the bounded media-type detector (`crates/detector`), lightweight format adapters (`crates/parsers`), safe output renderers (`crates/normalize`), and `fuzz/` smoke targets.

**Architecture:** `boundparse-detector` sniffs up to 64 KiB + bounded ZIP markers without full decompression. `boundparse-parsers` defines `FormatAdapter` + `AdapterRegistry` and implements Plain Text, Markdown, CSV/TSV, JSON, XML, and HTML with checked `Budget` accounting and `SourceSpan` locators. `boundparse-normalize` renders LF text, CommonMark-escaped Markdown, HTML-escaped safe links, and formula-neutralized CSV.

## Tasks
- [ ] Task 1 (`crates/detector`): Magic signature, BOM/UTF-16, ZIP container `[Content_Types].xml`, polyglot detection, extension conflict diagnostics.
- [ ] Task 2 (`crates/parsers`): `FormatAdapter` + `AdapterRegistry` + Plain Text / Markdown / CSV / TSV / JSON (streaming depth/node bounded) / XML (DTD/XXE forbidden) / HTML (visible text, no JS/CSS).
- [ ] Task 3 (`crates/normalize`): Safe text, Markdown, HTML, formula-neutralized CSV, deterministic chunker.
- [ ] Task 4 (`fuzz/` + `crates/cli`): Wire `detect` and local `extract --trusted-in-process` for M2 formats, run 20-fixture subset + adversarial (`xxe_entity.xml`, `script_xss.html`, `formula_injection.csv`, `deep_json.json`, `polyglot_zip_pdf.bin`) + fuzz smoke.
