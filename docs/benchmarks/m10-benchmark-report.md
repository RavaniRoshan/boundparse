# BoundParse M10 Reproducible Benchmarks & Quality Gate Report

## Test Environment
- **OS / Arch:** Linux 6.18.58.1-microsoft-standard-WSL2 (`x86_64`)
- **CPU:** AMD Ryzen 7 4800H with Radeon Graphics (16 logical CPUs)
- **RAM:** 7647.9 MiB
- **Compiler / Binary:** `rustc 1.99.0 (b940084d7 2026-09-28)`, `boundparse 0.1.0 schema=1.0 registry=ecc31a9a0f2b4c97` (`--release`)
- **Recorded:** 2026-12-11T15:05:23Z

## Provisional Quality Gate Measurements (Section 11 Targets)

| Gate | Target | Observed | Status |
| :--- | :--- | :--- | :--- |
| Detector accuracy (20 legal) | >= 99% | 100.0% | PASS |
| Clean text/OOXML token recall | >= 0.98 | 1.000 | PASS |
| Curated text PDF token recall | >= 0.93 | 1.000 | PASS |
| Table cell structure rate | >= 95% | 100.0% | PASS |
| Reviewed locators valid | 100% | 100.0% | PASS |
| Hostile cases terminated safely (11) | 100% | 100.0% | PASS |
| Supervisor idle RSS | < 50 MiB | 6.63 MiB (PSS: 4.65 MiB) | PASS |
| Cold CLI detect p95 (30 runs) | < 150 ms | 3.96 ms (p50=3.53 ms) | PASS |

## Cold CLI vs Isolated Worker Performance (30 Runs)

- **Detect PDF:** p50 = `3.53 ms`, p95 = `3.96 ms`, p99 = `4.37 ms`, max RSS = `5.56 MiB`
- **Extract DOCX (isolated worker):** p50 = `15.33 ms`, p95 = `15.85 ms`, p99 = `15.95 ms`, max RSS = `6.05 MiB`
- **Extract PDF (isolated worker):** p50 = `15.51 ms`, p95 = `16.17 ms`, p99 = `17.4 ms`, max RSS = `6.07 MiB`

## HTTP Isolated Service Concurrency (48 docs/run ceiling)

- **concurrency_1:** 72.4 docs/s (p50 = `13.81 ms`, p95 = `14.19 ms`, wall = `0.166 s`)
- **concurrency_4:** 262.36 docs/s (p50 = `14.17 ms`, p95 = `17.63 ms`, wall = `0.183 s`)
- **concurrency_8:** 293.73 docs/s (p50 = `26.25 ms`, p95 = `27.59 ms`, wall = `0.327 s`)

## Batch Throughput (5 Repeats)
- **1,000 mixed docs (trusted mode):** `31392.0 docs/s` (`0.032 s` median, peak RSS = `6.92 MiB`)
- **200 docs (per-job isolated Landlock+seccomp workers):** `321.8 docs/s` (`0.622 s` median)

## Apache Tika 3.3.3 CLI Cold Comparison (Same Host)
- **Tika DOCX CLI cold median (5 runs):** `1815.7 ms` vs BoundParse `15.33 ms` (118.4x faster cold process)
- **Tika PDF CLI cold median (5 runs):** `1996.1 ms` vs BoundParse `15.51 ms` (128.7x faster cold process)
- **Peak RSS (Tika JVM CLI vs BoundParse supervisor+worker):** `176.4 MiB` vs `6.05 MiB`

> **Methodology Note:** CLI cold numbers include JVM/process startup and per-job sandboxing overhead. Warm Tika server benchmarks require running Tika's Jetty HTTP daemon separately and comparing equivalent per-job isolation.
