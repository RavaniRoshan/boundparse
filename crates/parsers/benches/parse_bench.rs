use boundparse_detector::Detector;
use boundparse_model::{ExtractOptions, IdGenerator};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/legal")
        .join(rel)
}

fn bench_parse(c: &mut Criterion) {
    let limits = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let registry = AdapterRegistry::new();
    let opts = ExtractOptions {
        recursive: true,
        ..ExtractOptions::default()
    };

    let cases = [
        ("csv", "04_ledger_records.csv"),
        ("html", "08_terms_of_service.html"),
        ("docx", "09_master_service_agreement.docx"),
        ("xlsx", "10_damages_schedule.xlsx"),
        ("pptx", "11_board_briefing.pptx"),
        ("pdf", "13_hearing_transcript.pdf"),
        ("eml", "15_counsel_correspondence.eml"),
        ("zip", "16_evidence_bundle.zip"),
    ];

    let mut group = c.benchmark_group("parsers_extract_file");
    for (label, rel) in cases {
        let path = fixture_path(rel);
        group.bench_with_input(BenchmarkId::from_parameter(label), &path, |b, p| {
            b.iter(|| {
                let mut spooled = Spooler::spool_path(p, None, None, &limits, &cancel, None)
                    .expect("open fixture");
                let det = Detector::detect(&mut spooled, &limits).expect("detect");
                let budget = Budget::new(limits.clone(), cancel.clone());
                let mut ids = IdGenerator::new();
                let res = registry
                    .extract(black_box(&mut spooled), &det, &opts, &budget, &mut ids)
                    .expect("extract");
                black_box(res.document.blocks.len());
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_parse);
criterion_main!(benches);
