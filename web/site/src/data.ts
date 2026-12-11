import type { FormatSpec, SiteRoute, SpecimenCase } from "./types";

export const NAV_ROUTES: { id: SiteRoute; label: string }[] = [
  { id: "home", label: "Home" },
  { id: "installation", label: "Installation" },
  { id: "formats", label: "Formats" },
  { id: "migration", label: "Migration" },
  { id: "security", label: "Security" },
  { id: "benchmarks", label: "Benchmarks" },
  { id: "docs", label: "Docs" },
  { id: "changelog", label: "Changelog" },
];

export const SPECIMEN_CASES: SpecimenCase[] = [
  {
    id: "pdf",
    label: "contract.pdf",
    filename: "13_hearing_transcript.pdf",
    detectedMime: "application/pdf",
    sha256Prefix: "7b49f1c2e8a039...",
    isolation: "standard (Landlock ABI 7 + seccomp + netns)",
    completeness: "complete",
    statusTone: "pass",
    budgetUsed: "1 page / 14 KiB decoded / 30s limit",
    locatorJson: `{ "type": "pdf_page", "page": 1, "quality": "derived" }`,
    diagnosticNote: "Decoded text via ToUnicode / font stream without executing scripts or actions.",
    outputPreview: "Case No. 2026-CV-0412 — Panel Hearing Transcript\nStipulation 4.2 entered into evidentiary record.",
  },
  {
    id: "bomb",
    label: "hostile_bomb.zip",
    filename: "zip_bomb_100x.zip",
    detectedMime: "application/zip",
    sha256Prefix: "9e118d40a214b6...",
    isolation: "standard (Landlock ABI 7 + seccomp + netns)",
    completeness: "partial",
    statusTone: "warn",
    budgetUsed: "halted at 100:1 expansion ratio after 1 MiB",
    locatorJson: `{ "type": "byte_range", "container_path": ["bomb.deflate"], "quality": "exact" }`,
    diagnosticNote: "expansion_ratio_exceeded: supervisor kept heap bounded and tore down disposable worker.",
    outputPreview: "Child entry 'bomb.deflate' rejected before host allocation; parent manifest preserved.",
  },
  {
    id: "xlsx",
    label: "ledger.xlsx",
    filename: "10_damages_schedule.xlsx",
    detectedMime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    sha256Prefix: "3d804ca751fe90...",
    isolation: "standard (Landlock ABI 7 + seccomp + netns)",
    completeness: "complete",
    statusTone: "pass",
    budgetUsed: "12 cells / 1,000,000 cap / 1904 date check",
    locatorJson: `{ "type": "spreadsheet_cell", "sheet": "Summary", "row": 4, "col": 3 }`,
    diagnosticNote: "Formula '=SUM(B2:B3)' preserved literally alongside cached display value without calculation.",
    outputPreview: "Summary!C4 raw='142500' cached='142500' formula='=SUM(B2:B3)'",
  },
];

export const FORMAT_MATRIX: FormatSpec[] = [
  {
    family: "Plain Text / Markdown",
    mimes: "text/plain, text/markdown, text/x-markdown",
    tier: "1.0 Stable",
    contract: "Normalized UTF-8 text, BOM and UTF-16LE/BE decode, Markdown headings/code/lists",
    limits: "No template evaluation or includes; replacement character triggers lossy warning",
  },
  {
    family: "CSV / TSV",
    mimes: "text/csv, text/tab-separated-values",
    tier: "1.0 Stable",
    contract: "Delimited records, optional headers, cell row and column coordinates",
    limits: "Bounded rows/cols/bytes; exports neutralize = + - @ formula triggers by default",
  },
  {
    family: "JSON / XML",
    mimes: "application/json, application/xml, text/xml",
    tier: "1.0 Stable",
    contract: "Structured path/node text projection with XmlPart locators",
    limits: "Depth capped at 128 and nodes at 1,000,000; DTD, XXE, and XInclude rejected",
  },
  {
    family: "HTML / XHTML",
    mimes: "text/html, application/xhtml+xml",
    tier: "1.0 Stable",
    contract: "Visible text, headings, lists, tables, <title>, meta entries, sanitized links",
    limits: "Zero script or CSS execution, zero remote resource requests",
  },
  {
    family: "DOCX",
    mimes: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    tier: "1.0 Stable",
    contract: "Paragraphs, headings, lists, tables, core props, headers/footers, OOXML part paths",
    limits: "Package-relative relationships only; external URLs and VBA macros ignored",
  },
  {
    family: "XLSX",
    mimes: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    tier: "1.0 Stable",
    contract: "Ordered worksheets, raw/cached values, literal formulas, merged spans, date system",
    limits: "Sparse coordinate explosion capped at 1,000,000 cells; no formula evaluation",
  },
  {
    family: "PPTX",
    mimes: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    tier: "1.0 Stable",
    contract: "Slides in relationship order, text shapes, speaker notes, slide and shape locators",
    limits: "Preserves shape traversal order without claiming visual geometry",
  },
  {
    family: "PDF",
    mimes: "application/pdf",
    tier: "1.0 Stable",
    contract: "Page-ordered decoded text, /Info metadata, encrypted status, scan ocr_required hint",
    limits: "No JS/action evaluation; encrypted PDFs fail explicitly; scans never claim empty",
  },
  {
    family: "EML",
    mimes: "message/rfc822",
    tier: "1.0 Stable",
    contract: "RFC 5322 headers, text/plain selection over duplicate HTML, recursive attachments",
    limits: "Bounded parts, decoded bytes, and nesting depth under shared job budget",
  },
  {
    family: "Archives (ZIP / TAR / GZIP)",
    mimes: "application/zip, application/x-tar, application/gzip",
    tier: "1.0 Stable",
    contract: "Streaming entry inventory plus recursive child extraction with per-child status",
    limits: "Never unpacks onto host disk; rejects traversal, links, devices, and bombs",
  },
  {
    family: "Raster Images (PNG / JPEG)",
    mimes: "image/png, image/jpeg",
    tier: "1.0 Stable",
    contract: "Format verification, pixel dimensions, EXIF and PNG tEXt metadata, optional --ocr",
    limits: "Bounded 40 million pixels; OCR disabled by default (emits approximate quality)",
  },
  {
    family: "Legacy OLE2 / ODF / EPUB / RTF / MSG",
    mimes: "application/msword, vnd.oasis.opendocument.*, application/epub+zip",
    tier: "1.x Expansion",
    contract: "Explicitly outside the 1.0 gate; planned under separate adapter gates",
    limits: "Returns typed unsupported status instead of unverified fallback guesses",
  },
];

export const QUICKSTART_TABS: { id: string; label: string; title: string; code: string }[] = [
  {
    id: "cli",
    label: "CLI",
    title: "Local CLI (runs boundparse-worker automatically)",
    code: "boundparse doctor\nboundparse detect report.pdf --format json\nboundparse extract report.pdf --format markdown --output report.md\nboundparse extract bundle.zip --embedded recursive --policy strict",
  },
  {
    id: "http",
    label: "HTTP API",
    title: "Axum Service & Local Console on Loopback",
    code: "boundparse serve --bind 127.0.0.1:8777\ncurl -sS -X POST --data-binary @report.pdf \\\n  -H 'Content-Type: application/octet-stream' \\\n  http://127.0.0.1:8777/v1/extract | jq .completeness",
  },
  {
    id: "rust",
    label: "Rust SDK",
    title: "Embeddable Engine Builder",
    code: "use boundparse_sdk::Engine;\nlet engine = Engine::builder().build()?;\nlet out = engine.extract_path(\"report.pdf\")?;\nprintln!(\"{} blocks ({:?})\", out.document.blocks.len(), out.completeness);",
  },
  {
    id: "python",
    label: "Python / Node",
    title: "Subprocess-Isolated Language Clients",
    code: "# Python\nfrom boundparse import BoundParseClient\nresult = BoundParseClient().extract_file(\"contract.docx\")\n\n// TypeScript / Node\nimport { BoundParseClient } from \"boundparse\";\nconst res = await new BoundParseClient().extractFile(\"contract.docx\");",
  },
];

export const INSTALL_METHODS: { id: string; label: string; summary: string; command: string }[] = [
  {
    id: "tarball",
    label: "Linux x86_64 Release Archive",
    summary: "Offline archive bundling matched boundparse + boundparse-worker binaries, JSON schemas, notices, and SPDX SBOM.",
    command:
      "tar -xzf boundparse-0.1.0-x86_64-unknown-linux-gnu.tar.gz\ncd boundparse-0.1.0-x86_64-unknown-linux-gnu\n./boundparse --version\n./boundparse doctor",
  },
  {
    id: "source",
    label: "Build from Source (Rust >= 1.92)",
    summary: "Compiles the CLI and isolated worker directly using pinned Edition 2024 crates and Cargo.lock.",
    command:
      "git clone https://github.com/RavaniRoshan/boundparse.git\ncd boundparse\ncargo build --release --locked --bin boundparse --bin boundparse-worker\n./target/release/boundparse extract fixtures/legal/09_master_service_agreement.docx --format json",
  },
  {
    id: "container",
    label: "Non-Root Container (deploy/Containerfile)",
    summary: "Runs boundparse serve as an unprivileged user with a dedicated writable scratch mount.",
    command:
      "docker build -f deploy/Containerfile -t boundparse:0.1.0 .\ndocker run --rm -p 127.0.0.1:8777:8777 \\\n  -e BOUNDPARSE_AUTH_TOKEN=replace-me boundparse:0.1.0",
  },
  {
    id: "sdks",
    label: "Python & Node Clients",
    summary: "Both clients verify the explicit boundparse binary version and refuse PATH lookups by default.",
    command:
      "# Python client\npip install ./bindings/python\n\n# Node / TypeScript client\ncd bindings/node && npm ci && npm run build && npm test",
  },
];
