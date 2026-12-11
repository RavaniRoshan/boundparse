use boundparse_model::{BlockKind, Locator, PolicyMode, TableCellData};
use boundparse_parser_office::{parse_pptx, parse_xlsx};
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

#[test]
fn extracts_xlsx_fixture_with_sheets_formulas_cached_values_merged_cells_and_date_system() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = std::fs::read(root.join("fixtures/legal/10_damages_schedule.xlsx")).unwrap();
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("10_damages_schedule.xlsx"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();

    let out = parse_xlsx(&mut spooled, PolicyMode::Strict, &[], &budget, &mut ids)
        .expect("xlsx parses cleanly");

    assert!(out.partial_reasons.is_empty());
    assert!(
        out.metadata
            .iter()
            .any(|m| { m.namespace == "dc" && m.key == "title" && m.value == "Damages Schedule" })
    );
    assert!(
        out.metadata
            .iter()
            .any(|m| { m.namespace == "xlsx" && m.key == "date_system" && m.value == "1900" })
    );
    let sheets: Vec<&str> = out
        .metadata
        .iter()
        .filter(|m| m.namespace == "xlsx" && m.key == "sheet")
        .map(|m| m.value.as_str())
        .collect();
    assert_eq!(sheets, vec!["Damages", "Summary"]);

    assert!(out.blocks.iter().any(|b| {
        b.kind == BlockKind::Cell
            && matches!(
                b.table,
                Some(TableCellData {
                    ref formula,
                    ref cached_value,
                    ref raw_display,
                    ..
                }) if formula.as_deref() == Some("SUM(B2:B3)")
                    && cached_value.as_deref() == Some("1500")
                    && raw_display == "1500"
            )
            && matches!(
                b.source.first().map(|s| &s.locator),
                Some(Locator::SpreadsheetCellRange { sheet, start_row: 3, start_col: 1, .. }) if sheet == "Damages"
            )
    }));

    assert!(out.blocks.iter().any(|b| {
        b.kind == BlockKind::Cell
            && b.table
                .as_ref()
                .is_some_and(|t| t.raw_display == "Audit Counsel")
    }));
}

#[test]
fn caps_sparse_extreme_xlsx_coordinates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = std::fs::read(root.join("fixtures/adversarial/sparse_sheet.xlsx")).unwrap();
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("sparse_sheet.xlsx"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();

    let out = parse_xlsx(&mut spooled, PolicyMode::BestEffort, &[], &budget, &mut ids)
        .expect("sparse sheet returns partial instead of OOM");
    assert!(
        out.partial_reasons
            .iter()
            .any(|r| r.contains("sparse_coordinate_capped"))
    );
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "sparse_coordinate_capped")
    );
    assert!(out.blocks.iter().any(|b| {
        b.table
            .as_ref()
            .is_some_and(|t| t.raw_display == "Direct Loss")
    }));
}

#[test]
fn extracts_pptx_fixture_in_slide_order_with_shapes_and_speaker_notes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = std::fs::read(root.join("fixtures/legal/11_board_briefing.pptx")).unwrap();
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("11_board_briefing.pptx"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();

    let out = parse_pptx(&mut spooled, PolicyMode::Strict, &[], &budget, &mut ids)
        .expect("pptx parses cleanly");

    assert!(out.partial_reasons.is_empty());
    assert!(out.metadata.iter().any(|m| {
        m.namespace == "dc" && m.key == "title" && m.value == "Board Compliance Briefing"
    }));
    assert!(
        out.metadata
            .iter()
            .any(|m| { m.namespace == "pptx" && m.key == "slide_count" && m.value == "2" })
    );

    let pos_slide1 = out
        .blocks
        .iter()
        .position(|b| {
            b.text
                .as_deref()
                .is_some_and(|t| t.contains("Q4 Governance Review"))
        })
        .expect("slide 1 text present");
    let pos_slide2 = out
        .blocks
        .iter()
        .position(|b| {
            b.text
                .as_deref()
                .is_some_and(|t| t.contains("Risk Controls Verified"))
        })
        .expect("slide 2 text present");
    assert!(pos_slide1 < pos_slide2);

    assert!(out.blocks.iter().any(|b| {
        b.text
            .as_deref()
            .is_some_and(|t| t.contains("Speaker note: highlight per-job isolation."))
            && matches!(
                b.source.first().map(|s| &s.locator),
                Some(Locator::SlideIndex { slide: 1, .. })
            )
    }));
}
