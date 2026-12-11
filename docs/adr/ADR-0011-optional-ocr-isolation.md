# ADR-0011: Optional Local OCR Isolation and Default Opt-Out

## Status
Accepted (2026-12-11)

## Context
Section 3 and Section 9 require:
- Normal text/Office/PDF extraction MUST have zero dependency on OCR.
- Optional local OCR evaluation using local Tesseract (`tesseract 5.3.4` + `eng` verified on host) or `oar-ocr`.
- `boundparse-worker` enforces seccomp `execve`/`execveat` blocking and Landlock directory restriction to the scratch directory only.

## Decision
Keep OCR strictly opt-in (`ExtractOptions::ocr = false` by default, CLI `--ocr`, HTTP `X-BoundParse-Ocr: true`) and preserve `boundparse-worker`'s seccomp `execve` prohibition intact:
1. Every document/image first runs through the isolated `boundparse-worker`, enforcing pixel dimension limits (`max_image_pixels = 40_000_000`) and detecting scanned PDFs (`ocr_required`).
2. When `options.ocr == true` on supported raster images (`image/png`, `image/jpeg`), `crates/sdk::ocr` runs an explicit verified local `tesseract` subprocess (`env_clear()`, `stdin stdout -l eng`, bounded `ocr_wall_time_ms = 120s`, watchdog process-group kill) on validated bytes and emits `EvidenceQuality::Approximate` text blocks + `ocr:engine` metadata.
3. Normal document paths do not depend on `tesseract` at compile time or runtime. Scanned PDF page rasterization remains a separate expansion gate (`pdf_scan_ocr_required` diagnostic preserved without silent empty claims).
