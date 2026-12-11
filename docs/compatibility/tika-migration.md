# Migrating from Apache Tika to BoundParse

> **Non-Affiliation Notice:** BoundParse is an independent Rust-native extraction engine. It is NOT affiliated with, endorsed by, or derived from Apache Tika or the Apache Software Foundation.

## Compatibility Baseline
- **Pinned Upstream Contract:** Apache Tika `3.3.3` (`tika-server-standard`)
- **Upstream 4.x Differences:** Apache Tika `4.3.0` removed `Accept`-header routing on `PUT /tika`, changed `PUT /tika` default to Markdown, added `PUT /tika/text`, and renamed `PUT /detect/stream` to `PUT /detect`. BoundParse's `/compat/tika` adapter targets the widely deployed Tika 3.x REST route shapes specified for migration (`PUT /tika`, `PUT /meta`, `PUT /rmeta/text`, `PUT /detect/stream`, `GET /version`, `GET /parsers/details`), mounted under `/compat/tika` by default (optional root aliases via config).

## Route Support Matrix (Implemented at M8)

| Upstream Route | BoundParse Route | Support Status | Notes & Differences |
| :--- | :--- | :--- | :--- |
| `PUT /tika` | `PUT /compat/tika/tika` | Supported (subset) | `Accept: text/plain` or `text/html` (escaped safe HTML); default `text/plain` |
| `PUT /meta` | `PUT /compat/tika/meta` | Supported (subset) | Returns JSON object of normalized + native metadata keys |
| `PUT /rmeta/text` | `PUT /compat/tika/rmeta/text` | Supported (subset) | Returns JSON array `[root, child...]` with `X-TIKA:content`, `Content-Type`, and `X-BoundParse-Completeness` |
| `PUT /detect/stream` | `PUT /compat/tika/detect/stream` | Supported | Returns detected MIME type (`text/plain` response body) |
| `GET /version` | `GET /compat/tika/version` | Supported (honest) | Returns `BoundParse <version> (compat=tika-3.3-subset; not Apache Tika)` |
| `GET /parsers/details` | `GET /compat/tika/parsers/details` | Supported | Lists BoundParse compiled adapters, never fake Java class names |
| `POST /pipes`, `/async`, `/config` | Any | **Unsupported (`501`)** | Rejected explicitly; no caller-supplied remote fetchers or dynamic parser config |

## Pre-Migration Verification
Run `boundparse compare --baseline tika --corpus ./corpus --report ./reports` to measure MIME agreement, text token F1, metadata deltas, and unsupported formats before switching workloads.

### Pinned Legal Baseline Triage (`Apache Tika 3.3.3` on 20 fixtures)
- **MIME agreement:** `100.0%` (`20/20`, see `docs/compatibility/m8-differential/migration-report.md`).
- **Exact `1.000` token F1 match vs Tika `--text`:** Plain text, UTF-16LE, TSV, XML, HTML, DOCX, XLSX, PPTX, all 3 text PDFs, and scanned PDF (12/20).
- **Documented intentional formatting differences (8/20):**
  - `03_clause_notes.md` (`0.828`): BoundParse strips Markdown punctuation into semantic `Heading`/`ListItem` blocks vs raw syntax tokens in Tika.
  - `04_ledger_records.csv` (`0.100`) & `06_filing_metadata.json` (`0.080`): BoundParse emits structured tab-delimited cells and flattened JSON key/value paths rather than raw unparsed delimiter strings.
  - `15_counsel_correspondence.eml` (`0.769`), `16_evidence_bundle.zip` (`0.476`), `17_audit_archive.tar.gz` (`0.714`): BoundParse emits explicit `[embedded: ...]` headers and entry size manifests while selecting `text/plain` over duplicate HTML in `multipart/alternative`.
  - `18_exhibit_diagram.png` & `19_scan_exhibit.jpg` (`0.000`): BoundParse emits an `ImageReference` descriptor block (`Image (image/png, 8x8 px)`) while Tika `--text` emits empty output (`""`) without OCR.
