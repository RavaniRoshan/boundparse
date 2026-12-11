# BoundParse Migration Comparison Report

- **Baseline:** `tika`
- **Corpus:** `fixtures/legal` (20 files)
- **MIME agreement:** 100.0%
- **Mean token F1:** 0.748
- **Unsupported files:** 0

| File | BoundParse MIME | Baseline MIME | MIME Match | Completeness | Token F1 | BP (ms) |
| :--- | :--- | :--- | :--- | :--- | :--- | ---: |
| 01_contract_summary.txt | `text/plain` | `text/plain` | yes | `complete` | 1.000 | 15 |
| 02_policy_utf16le.txt | `text/plain` | `text/plain` | yes | `complete` | 1.000 | 12 |
| 03_clause_notes.md | `text/markdown` | `text/markdown` | yes | `complete` | 0.828 | 12 |
| 04_ledger_records.csv | `text/csv` | `text/csv` | yes | `complete` | 0.100 | 12 |
| 05_docket_export.tsv | `text/tab-separated-values` | `text/tab-separated-values` | yes | `complete` | 1.000 | 12 |
| 06_filing_metadata.json | `application/json` | `application/json` | yes | `complete` | 0.080 | 12 |
| 07_statutory_notice.xml | `application/xml` | `application/xml` | yes | `complete` | 1.000 | 12 |
| 08_terms_of_service.html | `text/html` | `text/html` | yes | `complete` | 1.000 | 12 |
| 09_master_service_agreement.docx | `application/vnd.openxmlformats-officedocument.wordprocessingml.document` | `application/vnd.openxmlformats-officedocument.wordprocessingml.document` | yes | `complete` | 1.000 | 12 |
| 10_damages_schedule.xlsx | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` | yes | `complete` | 1.000 | 12 |
| 11_board_briefing.pptx | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | yes | `complete` | 1.000 | 12 |
| 12_compliance_memo.pdf | `application/pdf` | `application/pdf` | yes | `complete` | 1.000 | 12 |
| 13_hearing_transcript.pdf | `application/pdf` | `application/pdf` | yes | `complete` | 1.000 | 12 |
| 14_compressed_filing.pdf | `application/pdf` | `application/pdf` | yes | `complete` | 1.000 | 11 |
| 15_counsel_correspondence.eml | `message/rfc822` | `message/rfc822` | yes | `complete` | 0.769 | 12 |
| 16_evidence_bundle.zip | `application/zip` | `application/zip` | yes | `complete` | 0.476 | 12 |
| 17_audit_archive.tar.gz | `application/gzip` | `application/gzip` | yes | `complete` | 0.714 | 12 |
| 18_exhibit_diagram.png | `image/png` | `image/png` | yes | `complete` | 0.000 | 12 |
| 19_scan_exhibit.jpg | `image/jpeg` | `image/jpeg` | yes | `complete` | 0.000 | 12 |
| 20_scanned_affidavit.pdf | `application/pdf` | `application/pdf` | yes | `partial` | 1.000 | 12 |
