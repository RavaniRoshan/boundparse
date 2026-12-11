# BoundParse Supported Format Matrix

> **Product Identity:** BoundParse (`boundparse`, provisional internal codename `Tika-RS`). Independent Rust-native engine; NOT affiliated with the Apache Software Foundation or Apache Tika.

## 1.0 Stable Support Contract

| Format Family | MIME Types | Tier | 1.0 Extraction Contract | Explicit Limits & Non-Goals |
| :--- | :--- | :--- | :--- | :--- |
| Plain Text / Markdown | `text/plain`, `text/markdown`, `text/x-markdown` | 1.0 | Normalized UTF-8 text, line/paragraph structure, BOM/encoding detection (`UTF-8`, `UTF-16LE/BE`, conservative fallback + replacement warning), Markdown heading/code/list blocks | Markdown treated strictly as untrusted data; no includes, template evaluation, or instruction execution |
| CSV / TSV | `text/csv`, `text/tab-separated-values` | 1.0 | RFC 4180 / delimited fields, optional header row, table/row/cell provenance with row/col coordinates | Bounded rows, columns, and field bytes; formulas stored literally and neutralized by default in CSV exports (explicit `--raw` opt-in) |
| JSON / XML | `application/json`, `application/xml`, `text/xml` | 1.0 | Structured text projection, node/key paths (`XmlPart`/path locators), parse diagnostics | Bounded depth (`128`), nodes (`1,000,000`), and token sizes; DTD, external entity expansion (XXE), and XInclude strictly forbidden |
| HTML | `text/html`, `application/xhtml+xml` | 1.0 | Visible text, headings, lists, tables, `<title>` & `<meta>`, sanitized link extraction | Zero JS/CSS execution, zero remote resource fetching, zero layout rendering claims; active tags/attributes neutralized in safe exports |
| DOCX | `application/vnd.openxmlformats-officedocument.wordprocessingml.document` | 1.0 | Paragraphs, headings, lists, tables, `docProps/core.xml` metadata, supported headers/footers, OOXML part/element locators | Package-relative relationship traversal only; external targets rejected; macros (`vbaProject.bin`) never executed; tracked changes documented if present |
| XLSX | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` | 1.0 | Worksheet order, displayed/cached/raw values, formula literals (`Formula`), merged cell metadata, sheet/cell coordinates, workbook properties, 1900/1904 date system documented | Sparse coordinate explosion capped (`1,000,000` cells default); zero formula evaluation |
| PPTX | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | 1.0 | Slides in presentation relationship order, text shapes, speaker notes when present, core metadata, slide + shape locators | Shape order reading order only; no visual geometry layout guarantee |
| PDF | `application/pdf` | 1.0 | Page-ordered decoded text, `/Info` metadata, per-page provenance (`PdfPage`), encrypted flag, scan-only detection (`ocr_required`) | No JS/actions execution; unsupported fonts/missing `ToUnicode` CMap flagged with diagnostics; no invented reading order; password cracking unsupported (`encrypted` diagnostic) |
| EML | `message/rfc822` | 1.0 | RFC 5322 headers (`From`, `To`, `Subject`, `Date`, `Message-ID`), multipart text selection (`text/plain` preferred over `text/html` in `multipart/alternative` without duplicate text), sanitized HTML fallback, recursive attachment graph | Bounded decoded bytes, part count, and nesting depth under shared job budget |
| Archives (ZIP / TAR / GZIP) | `application/zip`, `application/x-tar`, `application/gzip` | 1.0 | Streaming entry inventory plus permitted recursive child extraction with explicit per-child state (`Complete`, `Partial`, `Unsupported`, `Failed`) | No host filesystem extraction; reject symlinks/hardlinks, traversal (`..`), device/FIFO nodes; reject forged sizes & zip bombs under shared cumulative budget |
| Raster Images (PNG / JPEG) | `image/png`, `image/jpeg` | 1.0 | Format verification, pixel dimensions (`width`, `height`), safe metadata (`tEXt`/`EXIF`), optional opt-in local Tesseract OCR (`--ocr`, off by default) | Bounded pixel count (`40,000,000` pixels default) and compressed payload size; **no OCR enabled by default**; raster OCR emits `EvidenceQuality::Approximate` |

## Explicitly Out of 1.0 Scope (1.x Expansion / Non-Goals)

- Legacy binary Office formats (`.doc`, `.xls`, `.ppt` OLE2) — **1.x expansion** (separate adapter gate)
- OpenDocument formats (`.odt`, `.ods`, `.odp`), EPUB, RTF, Outlook `.msg` — **1.x expansion**
- Audio / video metadata & transcription — **not 1.0**
- Arbitrary custom Apache Tika Java parsers or JVM execution — **never in production**
- Remote URL ingestion — **forbidden at 1.0**
- Digital signature cryptographic verification, macro/JS execution, credential cracking — **explicitly out of scope**
