# ADR-0003: PDF Adapter Architecture (M0 Comparative Spike)

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 3 requires an M0 spike comparing `lopdf` plus custom extraction logic against suitable Rust PDF readers, documenting fidelity limits and hard-limit capabilities.

## Empirical M0 Spike Results (Measured on Local Synthetic PDF Suite)
Tested `lopdf 0.48.0`, `pdf_oxide 0.3.78`, `oxidize-pdf 5.7.0`, and `hayro-syntax 0.10.0` on 6 PDFs (`12_compliance_memo.pdf`, `13_hearing_transcript.pdf` 3-page, `14_compressed_filing.pdf` FlateDecode, `20_scanned_affidavit.pdf` image-only scan, `encrypted.pdf`, `truncated.pdf`):

| Crate | Clean 1-Page | 3-Page Per-Page Text | FlateDecode | Scan PDF (No Text) | Encrypted PDF | Truncated PDF | Transitive C Deps |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `lopdf 0.48.0` | Pass (0.90ms) — raw `extract_text` omits `Td` line breaks | Pass (0.99ms) | Pass (0.64ms) — omits `Td` line breaks | `Ok("")` (0.71ms) | `encrypted=true` explicitly detected (0.96ms) | Explicit `Err` (`failed parsing xref`, 0.15ms) | None |
| `pdf_oxide 0.3.78` | Pass with `\n` (5.34ms) | Pass per page (4.58ms) | Pass with `\n` (3.80ms) | `[""]` (3.28ms) | **Silent miss** (`pages=1, txt=[""]`, no encrypt err) | **Silent miss** (`ok=true, pages=0`) | `zstd-sys`, `office_oxide`, `taffy`, `ravif` |
| `oxidize-pdf 5.7.0` | Pass with `\n` (1.11ms) | Pass per page (1.13ms) | Pass with `\n` (0.82ms) | `[""]` (0.99ms) | Generic `SyntaxError` on catalog | Explicit `MissingKey("Root")` (0.18ms) | Minimal |
| `hayro-syntax 0.10.0` | Syntax only (0.28ms) | Syntax only (0.25ms) | Syntax only (0.16ms) | Syntax only (0.21ms) | Explicit `Decryption(PasswordProtected)` (1.07ms) | Explicit `Invalid` (0.04ms) | Minimal |

## Decision
1. Use **`lopdf 0.48.0` + BoundParse's custom bounded content-stream & font-mapping extractor** in `crates/parser-pdf`.
2. Do NOT rely on `lopdf::Document::extract_text()` directly (which concatenates `Td`/`TD`-separated lines without whitespace/newlines and lacks per-page `Budget::consume` accounting, font CMap failure diagnostics, or scan detection).
3. Implement explicit BoundParse PDF extraction logic over `lopdf`'s parsed object graph:
   - Check `/Encrypt` before decoding any page -> return `Unsupported` / `encrypted_pdf` diagnostic (no password guessing).
   - Enforce `max_pdf_pages` (`500` default) and `max_pdf_objects` (`250,000` default) and decompressed stream `Budget::consume` limits on every stream/page.
   - Decode content stream operators (`BT/ET`, `Tf`, `Td/TD/Tm/T*`, `Tj/TJ/'/"`, `Do`) per page to emit separate `PdfPage { page, bbox: None }` blocks with proper word/line spacing and without inventing reading order across multi-column visual layouts.
   - Inspect page `/Resources/Font` (`ToUnicode`, `/Encoding` `/Differences`, WinAnsi/MacRoman/Identity-H heuristics) and flag unsupported/unmapped fonts with `warning` diagnostics.
   - Track `/XObject` `/Subtype /Image` draws (`Do`) and zero decoded text per page -> emit `ocr_required` diagnostic and `Completeness::Partial` instead of claiming a clean empty document.

## Known 1.0 Fidelity Limits
- Complex multi-column layouts, Type3 custom glyph programs without `ToUnicode`, and embedded CJK CID fonts without `ToUnicode` CMap produce partial/approximate text with explicit diagnostics rather than layout reconstruction or invented characters.
- `lopdf` parsing of malformed objects is bounded by OS worker `RLIMIT_AS` / memory cap and wall-clock watchdog as mandatory containment.
