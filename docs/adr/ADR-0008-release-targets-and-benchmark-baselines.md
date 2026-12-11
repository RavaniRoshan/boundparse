# ADR-0008: Benchmark Baselines, Competitor Evaluation, and Provisional Release Targets

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 11 & Section 12 require freezing M0 baseline versions, running a 20-fixture comparison across Apache Tika and direct Rust/Python alternatives, and explicitly grounding provisional release targets in measured reality.

## Pinned Baseline Versions (Verified 2026-12-11)
- **Apache Tika:** `3.3.3` (`tika-app-3.3.3.jar` SHA/Maven Central, Java 21.0.13.1) and documented `4.3.0` (tag `e6f0a38c9345`)
- **Extractous:** `v0.3.0` (`yobix-ai/extractous` tag `0a87bea0f3a8`, PyPI `extractous==0.3.0`)
- **Kreuzberg:** `4.10.4` (PyPI `kreuzberg==4.10.4`) / **Xberg:** `v1.5.5` (`xberg-io/xberg` tag `85eca5d6`)
- **Omniparse:** `0.6.8` (crates.io `omniparse 0.6.8`)
- **Docling:** `v2.158.0` (`docling-project/docling` tag `b7d528cc`) / **Unstructured:** `0.27.39` (`fed8942c`)

## M0 Empirical Observations on 20 Synthetic Legal Fixtures (`fixtures/legal/`)
1. **Apache Tika 3.3.3 (`tika-app -d` + `-t` cold JVM per doc):**
   - Cold latency: `2,562ms–5,086ms` per invocation (JVM startup dominates).
   - Gaps observed: `-t` dropped HTML `<title>`, omitted XLSX formula literal (`SUM(B2:B3)`), omitted EML attachment body without recursive `-J`, and produced 7 whitespace chars on `20_scanned_affidavit.pdf` without `ocr_required` diagnostic.
2. **Extractous 0.3.0 (in-process GraalVM Tika native):**
   - Latency: `89ms–1,593ms` (invokes Tesseract on images/scans automatically).
   - Crashed (`RuntimeException` in `OOXMLParser`) on valid minimal `11_board_briefing.pptx` (`tok=0/4`).
   - Same Tika omissions on XLSX formula literal and EML attachment in default string extraction.
3. **Kreuzberg 4.10.4 (Rust core + Python bindings):**
   - Latency: `0.58ms–92.17ms` on text/Office/PDF; `609.73ms` on PNG (invoked Tesseract with `ObjectCache WARNING! LEAK!` stderr noise).
   - **Failed UTF-16LE BOM decoding** on `02_policy_utf16le.txt` (`tok=0/4`).
   - Missed DOCX header (`CONFIDENTIAL` on `09_master_service_agreement.docx`, `4/5`) and EML attachment (`2/3`).
   - Returned empty string with `err=None` and no `ocr_required` flag on `20_scanned_affidavit.pdf`.
4. **Omniparse 0.6.8 (pure Rust crate):**
   - Latency: `0.25ms–1.69ms` in-process.
   - Misdetected `05_docket_export.tsv` as `text/csv`, did not extract nested archive children recursively (`16_evidence_bundle.zip` = filename list only), gave no `ocr_required` signal on scan PDF, and provides zero OS sandbox isolation or resource accounting.

## Reference Hardware & Provisional Release Targets
- **Local Test Machine:** AMD Ryzen 7 4800H (16 logical CPUs), 7.5 GiB RAM (WSL2 Linux 6.18.58.1 x86_64).
- **Provisional Targets (subject to M10 measurement validation; never weaken security/quality to hit numbers):**
  - Detector accuracy >= 99% on supported labeled corpus (`fixtures/legal/` + expanded suite).
  - Normalized token F1 >= 0.98 on clean text/OOXML and >= 0.93 on curated text PDFs.
  - Table cell correctness >= 95% on supported simple tables; 100% reviewed locators valid.
  - 100% hostile-limit cases terminate with typed diagnostic/reason; 0 sandbox canary reads or lost jobs.
  - Supervisor idle RSS < 50 MiB; CLI cold detect p95 < 150ms.
  - Throughput >= 2x or peak tree memory >= 35% lower vs Tika at equivalent isolation/quality.
