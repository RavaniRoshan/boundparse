# ADR-0001: Public Product Name, Non-Affiliation, and 1.0 Scope

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** The initial engineering specification uses the provisional internal codename `Tika-RS` and instructs selecting a distinct public name after trademark, package registry, and repository checks without implying Apache Software Foundation affiliation.

## Verification Checks Performed (2026-12-11)
Queried `crates.io`, `PyPI`, `npm`, GitHub repository search, and web search for candidate names:
- `docfence` -> existing GitHub DOCX diff/assurance CLI (`DocFence`). Rejected.
- `verisieve` -> existing iOS/macOS app (`VeriSieve`). Rejected.
- `docseal` / `scribeward` / `docledger` / `sieveparse` / `textward` / `pageward` / `docproof` / `veridoc` / `docket-rs` -> existing PyPI/npm/crates or active commercial/OSS apps. Rejected.
- **`boundparse`** ->
  - `crates.io`: HTTP 404 (unclaimed)
  - `PyPI`: HTTP 404 (unclaimed)
  - `npm`: HTTP 404 (unclaimed)
  - `GitHub`: `total_count = 0` repositories
  - Web/trademark search: no competing software or trademark conflicts identified.

## Decision
1. Adopt **BoundParse** (CLI/package slug: `boundparse`, Rust workspace crates: `boundparse-*`) as the public name of the project.
2. Retire `Tika-RS` as a public brand name; document it strictly as the provisional specification codename. Do not imply Apache Software Foundation endorsement or affiliation.
3. Freeze 1.0 stable format scope to: Plain Text, Markdown, CSV/TSV, JSON, XML, HTML, DOCX, XLSX, PPTX, PDF, EML, ZIP/TAR/GZIP, and PNG/JPEG metadata (no OCR by default; optional gated local OCR plugin only). Legacy OLE2 binary Office, ODF, EPUB, RTF, MSG, audio/video, remote URL ingestion, macro/JS execution, and password cracking remain explicitly out of 1.0 scope.

## Consequences
- Primary CLI binary is `boundparse` (with `boundparse-worker` as the isolated worker executable).
- Compatibility adapter for Apache Tika 3.x HTTP workflows lives explicitly behind `/compat/tika` (with optional opt-in root aliases) and reports honest BoundParse version/capability headers rather than impersonating Apache Tika.
