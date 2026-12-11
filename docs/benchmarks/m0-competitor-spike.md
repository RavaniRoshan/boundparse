# M0 Competitor & PDF Crate Evaluation Report

- **Date:** 2026-12-11
- **Corpus:** 20 synthetic legal baseline fixtures (`fixtures/legal/`, manifest `fixtures/manifest.json`)
- **Host:** Linux `6.18.58.1-microsoft-standard-WSL2 x86_64`, AMD Ryzen 7 4800H (16 logical CPUs), 7.5 GiB RAM

## 1. Local Baseline Comparison (20 Legal Fixtures)

| Engine | Version | Execution Model | Cold / Per-Doc Latency Range | Observed Quality & Contract Gaps |
| :--- | :--- | :--- | :--- | :--- |
| **Apache Tika** | `3.3.3` (`tika-app-3.3.3.jar`, OpenJDK 21.0.13.1) | Cold JVM per CLI call | `2,562ms – 5,086ms` | `-t` dropped HTML `<title>`, omitted XLSX formula literal (`SUM(B2:B3)`), omitted EML attachment body without `-J`, emitted 7 chars on image-only scan PDF (`20_scanned_affidavit.pdf`) with no `ocr_required` flag |
| **Extractous** | `0.3.0` (`yobix-ai/extractous` GraalVM native Tika) | In-process native image | `89.3ms – 1,593.3ms` | **Crashed** (`Unexpected RuntimeException` in `OOXMLParser`) on valid minimal PPTX (`11_board_briefing.pptx`); invokes Tesseract implicitly on images (`801–932ms`) |
| **Kreuzberg** | `4.10.4` (`kreuzberg` PyPI wheel) | In-process Rust core | `0.58ms – 609.7ms` | **Failed UTF-16LE BOM** text (`02_policy_utf16le.txt`: 0/4 tokens); missed DOCX header (`4/5`) & EML attachment (`2/3`); returned empty string without `ocr_required` on scan PDF; Tesseract `ObjectCache WARNING! LEAK!` on PNG |
| **Omniparse** | `0.6.8` (crates.io pure Rust) | In-process Rust crate | `0.25ms – 1.69ms` | Misdetected TSV as `text/csv`; did not extract nested ZIP contents recursively (`chars=56` filenames only); no scan diagnostic; no worker isolation, resource budget, or provenance spans |
| **Xberg** | `v1.5.5` (`xberg-io/xberg` tag `85eca5d6`) | In-process Rust core | `NOT_MEASURED` (PyPI CDN read timeout) | GitHub inspection (`Cargo.toml` on `main`) confirmed `edition = "2024"`, `rust-version = "1.99"`, MIT, optional native `pdfium-render` / `candle` / `tesseract` / `jni`; no per-job OS-isolated worker boundary or Tika HTTP compat adapter |
| **Docling** | `v2.158.0` (`b7d528cc`) | Python + layout/VLM models | `NOT_RUN` (M0 inspection only) | Heavy Python/model dependency chain (`docling-slim[standard]` + OCR/VLM stacks); outside offline lightweight Rust goal |
| **Unstructured** | `0.27.39` (`fed8942c`) | Python pipeline | `NOT_RUN` (M0 inspection only) | 118 declared transitive/extra Python packages; outside lightweight Rust sidecar goal |

## 2. PDF Adapter Crate Spike (6 PDF Fixtures)

Measured on `12_compliance_memo.pdf`, `13_hearing_transcript.pdf`, `14_compressed_filing.pdf`, `20_scanned_affidavit.pdf`, `encrypted.pdf`, and `truncated.pdf`:
- **`lopdf 0.48.0`**: Explicit `encrypted=true` detection (`0.96ms`), explicit xref error on truncated PDF (`0.15ms`), zero transitive C dependencies, full object/stream/font dictionary access; raw `extract_text()` omits `Td` newlines (resolved by BoundParse's custom stream operator decoder).
- **`pdf_oxide 0.3.78`**: Clean newlines on valid PDFs (`3.28–5.34ms`), but silently returned `pages=1, txt=[""]` on `encrypted.pdf` and `ok=true, pages=0` on `truncated.pdf`, and pulled C `zstd-sys` + unrelated `office_oxide`/`taffy`/`ravif` crates.
- **`oxidize-pdf 5.7.0`**: Clean text (`0.82–1.13ms`), but returned generic `SyntaxError` on `encrypted.pdf` instead of explicit encryption detection.
- **`hayro-syntax 0.10.0`**: Fast (`0.04–1.07ms`) and explicit `PasswordProtected`/`Invalid` errors, but provides low-level syntax parsing without text/font extraction.

**Outcome:** Selected **`lopdf 0.48.0` + custom BoundParse bounded stream/font decoder** (see [ADR-0003](../adr/ADR-0003-pdf-extraction-spike.md)).
