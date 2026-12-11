use boundparse_detector::Detector;
use boundparse_model::{ExtractOptions, IdGenerator, PolicyMode};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use proptest::prelude::*;
use std::io::Cursor;
use std::sync::{Arc, atomic::AtomicBool};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn detector_and_parsers_never_panic_on_arbitrary_bytes(data in prop::collection::vec(any::<u8>(), 0..4096)) {
        let lim = Limits {
            max_input_bytes: 8192,
            max_structured_depth: 32,
            max_structured_nodes: 2048,
            ..Limits::default()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut spooled = Spooler::spool_reader(Cursor::new(data), Some("fuzz.bin"), None, &lim, &cancel, None).unwrap();
        let det = Detector::detect(&mut spooled, &lim).unwrap();
        let budget = Budget::new(lim, cancel);
        let mut ids = IdGenerator::new();
        let reg = AdapterRegistry::default();
        let ext = reg.extract(&mut spooled, &det, &ExtractOptions { mode: PolicyMode::BestEffort, ..Default::default() }, &budget, &mut ids).unwrap();
        prop_assert!(ext.validate().is_ok());
    }
}
