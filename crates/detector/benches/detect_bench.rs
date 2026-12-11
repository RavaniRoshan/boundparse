use boundparse_detector::Detector;
use boundparse_policy::Limits;
use boundparse_source::Spooler;
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/legal")
        .join(rel)
}

fn bench_detect(c: &mut Criterion) {
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);

    let cases = [
        ("docx", "09_master_service_agreement.docx"),
        ("xlsx", "10_damages_schedule.xlsx"),
        ("pdf", "13_hearing_transcript.pdf"),
        ("eml", "15_counsel_correspondence.eml"),
        ("zip", "16_evidence_bundle.zip"),
        ("html", "08_terms_of_service.html"),
    ];

    let mut group = c.benchmark_group("detector_detect_file");
    for (label, rel) in cases {
        let path = fixture_path(rel);
        group.bench_with_input(BenchmarkId::from_parameter(label), &path, |b, p| {
            b.iter(|| {
                let mut spooled = Spooler::spool_path(p, None, None, &limits, &cancel, None)
                    .expect("open fixture");
                let out = Detector::detect(black_box(&mut spooled), &limits).expect("detect");
                black_box(out.detection.mime);
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_detect);
criterion_main!(benches);
