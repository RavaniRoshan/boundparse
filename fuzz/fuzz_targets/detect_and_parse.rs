#![no_main]

use boundparse_detector::Detector;
use boundparse_model::{ExtractOptions, IdGenerator, PolicyMode};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;
use std::sync::{Arc, atomic::AtomicBool};

fuzz_target!(|data: &[u8]| {
    let lim = Limits {
        max_input_bytes: 1024 * 1024,
        ..Limits::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut spooled) = Spooler::spool_reader(Cursor::new(data), None, None, &lim, &cancel, None) {
        if let Ok(det) = Detector::detect(&mut spooled, &lim) {
            let budget = Budget::new(lim, cancel);
            let mut ids = IdGenerator::new();
            let reg = AdapterRegistry::default();
            let _ = reg.extract(
                &mut spooled,
                &det,
                &ExtractOptions {
                    mode: PolicyMode::BestEffort,
                    ..Default::default()
                },
                &budget,
                &mut ids,
            );
        }
    }
});
