# BoundParse Benchmarks

## Criterion Microbenchmarks (In-Process Spool + Detect + Format Adapters)

```bash
cargo bench --bench detect_bench --bench parse_bench
```

Criterion benchmark harnesses live in:
- `crates/detector/benches/detect_bench.rs`
- `crates/parsers/benches/parse_bench.rs`

## End-to-End Release Benchmark & Quality Gate Harness

Build release binaries (including the isolated worker binary):

```bash
cargo build --release --bin boundparse --bin boundparse-worker
python3 scripts/run_benchmarks.py
```

Outputs are written to:
- `docs/benchmarks/results.json`
- `docs/benchmarks/m10-benchmark-report.md`
