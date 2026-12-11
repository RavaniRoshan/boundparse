use boundparse_model::{ControlStatus, LimitsOverride, PolicyMode};
use boundparse_policy::{
    BoundParseConfig, Budget, BudgetError, BudgetKind, CapabilityMatrix, IsolationProfile, Limits,
    PolicyError, PolicySnapshot,
};
use proptest::prelude::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[test]
fn section7_default_limits_match_spec() {
    let lim = Limits::default();
    assert_eq!(lim.max_input_bytes, 64 * 1024 * 1024);
    assert_eq!(lim.max_decompressed_bytes, 256 * 1024 * 1024);
    assert_eq!(lim.max_expansion_ratio, 100);
    assert_eq!(lim.min_expansion_sample_bytes, 1024 * 1024);
    assert_eq!(lim.max_embedded_depth, 5);
    assert_eq!(lim.max_embedded_children, 256);
    assert_eq!(lim.max_output_bytes, 16 * 1024 * 1024);
    assert_eq!(lim.max_blocks, 100_000);
    assert_eq!(lim.max_structured_depth, 128);
    assert_eq!(lim.max_structured_nodes, 1_000_000);
    assert_eq!(lim.max_archive_entries, 10_000);
    assert_eq!(lim.max_pdf_pages, 500);
    assert_eq!(lim.max_pdf_objects, 250_000);
    assert_eq!(lim.max_image_pixels, 40_000_000);
    assert_eq!(lim.max_spreadsheet_cells, 1_000_000);
    assert_eq!(lim.wall_time_ms, 30_000);
    assert_eq!(lim.ocr_wall_time_ms, 120_000);
    assert_eq!(lim.worker_memory_bytes, 512 * 1024 * 1024);
    assert_eq!(lim.worker_scratch_bytes, 128 * 1024 * 1024);
    assert_eq!(lim.max_queue_depth, 64);
    assert_eq!(lim.max_ipc_frame_bytes, 1024 * 1024);
    assert_eq!(lim.max_ipc_stream_bytes, 20 * 1024 * 1024);
}

#[test]
fn limits_cannot_be_raised_above_operator_policy() {
    let ceiling = Limits::default();
    let ok = ceiling
        .apply_override(&LimitsOverride {
            max_input_bytes: Some(1024),
            wall_time_ms: Some(5000),
            ..Default::default()
        })
        .expect("narrowing downward allowed");
    assert_eq!(ok.max_input_bytes, 1024);
    assert_eq!(ok.wall_time_ms, 5000);

    let err = ceiling
        .apply_override(&LimitsOverride {
            max_input_bytes: Some(ceiling.max_input_bytes + 1),
            ..Default::default()
        })
        .expect_err("raising above ceiling must fail");
    assert!(matches!(err, PolicyError::OverrideExceedsCeiling { .. }));
}

#[test]
fn budget_enforces_expansion_ratio_after_1mib_and_prevents_overflow() {
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let budget = Budget::new(lim.clone(), cancel.clone());

    budget.consume(BudgetKind::InputBytes, 10_000).unwrap();
    // 500 KiB (< 1 MiB threshold): ratio 50:1 -> allowed even if > 100:1 below 1 MiB
    let small_lim = Limits {
        max_input_bytes: 10_000,
        ..lim
    };
    let b2 = Budget::new(small_lim, cancel.clone());
    b2.consume(BudgetKind::InputBytes, 1_000).unwrap();
    b2.consume(BudgetKind::DecompressedBytes, 512 * 1024)
        .expect("512:1 under 1 MiB threshold is allowed");

    // Crossing 1 MiB decompressed with 1 KiB input (> 100:1) MUST fail
    let err = b2
        .consume(BudgetKind::DecompressedBytes, 600 * 1024)
        .expect_err("ratio > 100:1 after 1 MiB must fail");
    assert!(matches!(err, BudgetError::ExpansionRatioExceeded { .. }));

    // u64::MAX overflow protection
    let ovf = budget
        .consume(BudgetKind::OutputBytes, u64::MAX)
        .expect_err("overflow must fail");
    assert!(matches!(
        ovf,
        BudgetError::Overflow(_) | BudgetError::LimitExceeded { .. }
    ));

    // Cancellation checkpoint
    cancel.store(true, Ordering::SeqCst);
    assert!(matches!(budget.checkpoint(), Err(BudgetError::Cancelled)));
}

#[test]
fn embedded_depth_and_shared_child_cap_never_reset() {
    let lim = Limits {
        max_embedded_depth: 2,
        max_embedded_children: 3,
        ..Limits::default()
    };
    let budget = Budget::new(lim, Arc::new(AtomicBool::new(false)));

    let g1 = budget.enter_embedded().unwrap();
    assert_eq!(g1.depth(), 1);
    let g2 = budget.enter_embedded_at(g1.depth()).unwrap();
    assert_eq!(g2.depth(), 2);
    assert!(matches!(
        budget.enter_embedded_at(g2.depth()),
        Err(BudgetError::LimitExceeded {
            kind: BudgetKind::EmbeddedDepth,
            ..
        })
    ));
    // 4th child overall exceeds max_embedded_children=3 even at depth 1
    let g3 = budget.enter_embedded().unwrap();
    assert_eq!(g3.depth(), 1);
    assert!(matches!(
        budget.enter_embedded(),
        Err(BudgetError::LimitExceeded {
            kind: BudgetKind::EmbeddedChildren,
            ..
        })
    ));
}

#[test]
fn config_rejects_unknown_keys_and_policy_hash_is_deterministic() {
    let valid_toml = r#"
mode = "strict"
isolation = "standard"

[limits]
max_input_bytes = 1048576
"#;
    let cfg = BoundParseConfig::from_toml_str(valid_toml).expect("valid config");
    assert_eq!(cfg.mode, PolicyMode::Strict);
    assert_eq!(cfg.isolation, IsolationProfile::Standard);
    assert_eq!(cfg.limits.max_input_bytes, 1_048_576);

    let snap1 = PolicySnapshot::new(cfg.mode, cfg.isolation, cfg.limits.clone());
    let snap2 = PolicySnapshot::new(cfg.mode, cfg.isolation, cfg.limits);
    assert_eq!(snap1.policy_hash.len(), 64);
    assert_eq!(snap1.policy_hash, snap2.policy_hash);

    let bad_toml = r#"
mode = "strict"
unknown_setting = true
"#;
    assert!(BoundParseConfig::from_toml_str(bad_toml).is_err());

    let caps = CapabilityMatrix::probe_current_host();
    assert_eq!(caps.scrubbed_env, ControlStatus::Enforced);
}

proptest! {
    #[test]
    fn budget_counters_are_monotonic_and_bounded(chunks in prop::collection::vec(0u64..200_000, 1..40)) {
        let lim = Limits {
            max_output_bytes: 500_000,
            ..Limits::default()
        };
        let budget = Budget::new(lim.clone(), Arc::new(AtomicBool::new(false)));
        let mut prev = 0u64;
        for c in chunks {
            let res = budget.consume(BudgetKind::OutputBytes, c);
            let cur = budget.snapshot().output_bytes;
            prop_assert!(cur >= prev);
            prop_assert!(cur <= lim.max_output_bytes);
            if res.is_err() {
                prop_assert_eq!(cur, prev);
            }
            prev = cur;
        }
    }
}
