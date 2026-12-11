use boundparse_model::{EmbeddedState, PolicyMode};
use boundparse_parser_archive::{
    ArchiveContext, ArchiveError, ArchiveKind, ChildOutcome, parse_archive,
};
use boundparse_policy::{Budget, BudgetError, Limits};
use boundparse_source::Spooler;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

fn dummy_child(
    bytes: &[u8],
    name: Option<&str>,
    _depth: u32,
    _path: &[String],
    _b: &Budget,
    ids: &mut boundparse_model::IdGenerator,
) -> Result<ChildOutcome, ArchiveError> {
    let doc = boundparse_model::Document {
        id: ids.next_doc(),
        sha256: "0".repeat(64),
        media_type: "text/plain".to_string(),
        metadata: Vec::new(),
        blocks: vec![boundparse_model::Block {
            id: ids.next_block(),
            kind: boundparse_model::BlockKind::Paragraph,
            text: Some(String::from_utf8_lossy(bytes).into_owned()),
            table: None,
            children: Vec::new(),
            source: Vec::new(),
        }],
    };
    Ok(ChildOutcome {
        sha256: "0".repeat(64),
        media_type: Some("text/plain".to_string()),
        state: EmbeddedState::Extracted,
        reason: None,
        document: Some(doc),
        nested: Vec::new(),
        diagnostics: Vec::new(),
        override_name: name.map(ToOwned::to_owned),
    })
}

#[test]
fn enumerates_and_extracts_zip_and_targz_fixtures_safely() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (rel, kind, expected_first) in [
        (
            "fixtures/legal/16_evidence_bundle.zip",
            ArchiveKind::Zip,
            "memo.txt",
        ),
        (
            "fixtures/legal/17_audit_archive.tar.gz",
            ArchiveKind::Gzip,
            "manifest.txt",
        ),
    ] {
        let bytes = std::fs::read(root.join(rel)).unwrap();
        let lim = Limits::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut spooled =
            Spooler::spool_reader(Cursor::new(bytes), Some(rel), None, &lim, &cancel, None)
                .unwrap();
        let budget = Budget::new(lim, cancel);
        let mut ids = boundparse_model::IdGenerator::new();
        let ctx = ArchiveContext {
            kind,
            mode: PolicyMode::Strict,
            recursive: true,
            embedded_depth: 0,
            parent_doc_id: "d0",
            container_path: &[],
        };

        let out = parse_archive(&mut spooled, &ctx, &budget, &mut ids, &mut dummy_child)
            .unwrap_or_else(|e| panic!("failed on {rel}: {e}"));
        assert_eq!(out.embedded.len(), 2);
        assert!(
            out.embedded
                .iter()
                .any(|e| e.sanitized_name.contains(expected_first))
        );
        assert!(
            out.embedded
                .iter()
                .all(|e| e.state == EmbeddedState::Extracted)
        );
    }
}

#[test]
fn rejects_zip_bomb_path_traversal_and_tar_symlinks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = [
        (
            "fixtures/adversarial/zip_bomb_ratio.zip",
            ArchiveKind::Zip,
            "bomb",
        ),
        (
            "fixtures/adversarial/zip_traversal.zip",
            ArchiveKind::Zip,
            "traversal",
        ),
        (
            "fixtures/adversarial/tar_symlink.tar",
            ArchiveKind::Tar,
            "symlink",
        ),
    ];

    for (rel, kind, label) in cases {
        let bytes = std::fs::read(root.join(rel)).unwrap();
        let lim = Limits::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut spooled =
            Spooler::spool_reader(Cursor::new(bytes), Some(rel), None, &lim, &cancel, None)
                .unwrap();
        let budget = Budget::new(lim, cancel);
        let mut ids = boundparse_model::IdGenerator::new();
        let ctx = ArchiveContext {
            kind,
            mode: PolicyMode::BestEffort,
            recursive: true,
            embedded_depth: 0,
            parent_doc_id: "d0",
            container_path: &[],
        };

        let err = parse_archive(&mut spooled, &ctx, &budget, &mut ids, &mut dummy_child)
            .expect_err(&format!("adversarial archive {rel} ({label}) must fail"));

        match label {
            "bomb" => assert!(
                matches!(
                    err,
                    ArchiveError::Budget(BudgetError::ExpansionRatioExceeded { .. })
                        | ArchiveError::Budget(BudgetError::LimitExceeded { .. })
                ),
                "unexpected bomb err: {err:?}"
            ),
            "traversal" | "symlink" => assert!(
                matches!(err, ArchiveError::SecurityPolicy { .. }),
                "unexpected security err: {err:?}"
            ),
            _ => unreachable!(),
        }
    }
}
