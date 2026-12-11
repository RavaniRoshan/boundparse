use boundparse_model::{
    Block, BlockKind, Completeness, Confidence, Detection, Diagnostic, Document, Embedded,
    EmbeddedState, EvidenceQuality, Extraction, IdGenerator, Locator, MetadataEntry,
    OperationalEnvelope, SCHEMA_VERSION_V1, Severity, Signal, SourceSpan, TableCellData,
    sanitize_display_name,
};

#[test]
fn canonical_spec_json_roundtrip() {
    let extraction = Extraction {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        document: Document {
            id: "d0".to_string(),
            sha256: "a".repeat(64),
            media_type: "application/pdf".to_string(),
            metadata: vec![],
            blocks: vec![Block {
                id: "b0".to_string(),
                kind: BlockKind::Paragraph,
                text: Some("Example".to_string()),
                table: None,
                children: vec![],
                source: vec![SourceSpan {
                    container_path: vec![],
                    locator: Locator::PdfPage {
                        page: 1,
                        bbox: None,
                    },
                    quality: EvidenceQuality::Derived,
                }],
            }],
        },
        embedded: vec![],
        diagnostics: vec![],
        completeness: Completeness::Complete,
        operational: None,
    };

    extraction.validate().expect("valid canonical extraction");
    let json = serde_json::to_string(&extraction).expect("serialize");
    let expected = format!(
        r#"{{"schema_version":"1.0","document":{{"id":"d0","sha256":"{}","media_type":"application/pdf","metadata":[],"blocks":[{{"id":"b0","kind":"paragraph","text":"Example","children":[],"source":[{{"container_path":[],"locator":{{"type":"pdf_page","page":1}},"quality":"derived"}}]}}]}},"embedded":[],"diagnostics":[],"completeness":{{"status":"complete"}}}}"#,
        "a".repeat(64)
    );
    assert_eq!(json, expected);
    let parsed: Extraction = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(parsed, extraction);
}

#[test]
fn graph_validation_rejects_cycles_missing_children_and_non_finite_floats() {
    let valid_sha = "0123456789abcdef".repeat(4);

    // Cycle: b0 -> b1 -> b0
    let cyclic = Extraction {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        document: Document {
            id: "d0".to_string(),
            sha256: valid_sha.clone(),
            media_type: "text/plain".to_string(),
            metadata: vec![],
            blocks: vec![
                Block {
                    id: "b0".to_string(),
                    kind: BlockKind::Document,
                    text: None,
                    table: None,
                    children: vec!["b1".to_string()],
                    source: vec![],
                },
                Block {
                    id: "b1".to_string(),
                    kind: BlockKind::Paragraph,
                    text: Some("loop".to_string()),
                    table: None,
                    children: vec!["b0".to_string()],
                    source: vec![],
                },
            ],
        },
        embedded: vec![],
        diagnostics: vec![],
        completeness: Completeness::Complete,
        operational: None,
    };
    assert!(cyclic.validate().is_err(), "cyclic graph must fail");

    // Missing child ID
    let dangling = Extraction {
        document: Document {
            blocks: vec![Block {
                id: "b0".to_string(),
                kind: BlockKind::Document,
                text: None,
                table: None,
                children: vec!["missing".to_string()],
                source: vec![],
            }],
            ..cyclic.document.clone()
        },
        ..cyclic.clone()
    };
    assert!(dangling.validate().is_err(), "dangling child must fail");

    // Non-finite bbox float
    let nan_bbox = Extraction {
        document: Document {
            blocks: vec![Block {
                id: "b0".to_string(),
                kind: BlockKind::Paragraph,
                text: Some("bad".to_string()),
                table: None,
                children: vec![],
                source: vec![SourceSpan {
                    container_path: vec![],
                    locator: Locator::PdfPage {
                        page: 1,
                        bbox: Some([0.0, f64::NAN, 10.0, 10.0]),
                    },
                    quality: EvidenceQuality::Approximate,
                }],
            }],
            ..cyclic.document.clone()
        },
        ..cyclic
    };
    assert!(nan_bbox.validate().is_err(), "NaN bbox must fail");
}

#[test]
fn sanitize_display_name_strips_traversal_and_preserves_raw_b64() {
    let raw = b"../../secret\x00/\x1b[31mevil\nfile.txt";
    let (display, b64) = sanitize_display_name(raw);
    assert!(!display.contains(".."));
    assert!(!display.contains('/'));
    assert!(!display.contains('\0'));
    assert!(!display.contains('\x1b'));
    assert!(!display.contains('\n'));
    assert!(display.ends_with("file.txt"));
    assert_eq!(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &b64)
            .expect("valid b64"),
        raw
    );
}

#[test]
fn deterministic_ids_and_rich_types() {
    let mut ids = IdGenerator::new();
    assert_eq!(ids.next_doc(), "d0");
    assert_eq!(ids.next_block(), "b0");
    assert_eq!(ids.next_block(), "b1");
    assert_eq!(ids.next_embedded(), "e0");

    let cell = Block {
        id: "b0".to_string(),
        kind: BlockKind::Cell,
        text: Some("1500".to_string()),
        table: Some(TableCellData {
            row: 3,
            col: 1,
            row_span: 1,
            col_span: 1,
            raw_display: "1500".to_string(),
            typed_value: Some("number:1500".to_string()),
            formula: Some("SUM(B2:B3)".to_string()),
            cached_value: Some("1500".to_string()),
        }),
        children: vec![],
        source: vec![SourceSpan {
            container_path: vec!["xl/worksheets/sheet1.xml".to_string()],
            locator: Locator::SpreadsheetCellRange {
                sheet: "Damages".to_string(),
                start_row: 3,
                start_col: 1,
                end_row: 3,
                end_col: 1,
            },
            quality: EvidenceQuality::Exact,
        }],
    };
    let ext = Extraction {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        document: Document {
            id: "d0".to_string(),
            sha256: "b".repeat(64),
            media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                .to_string(),
            metadata: vec![MetadataEntry {
                namespace: "dc".to_string(),
                key: "title".to_string(),
                value: "Damages".to_string(),
                unit: None,
                raw: None,
            }],
            blocks: vec![cell],
        },
        embedded: vec![Embedded {
            id: "e0".to_string(),
            parent_id: "d0".to_string(),
            sanitized_name: "inner.txt".to_string(),
            original_name_bytes_b64: "aW5uZXIudHh0".to_string(),
            sha256: None,
            media_type: Some("text/plain".to_string()),
            state: EmbeddedState::Skipped,
            reason: Some("recursive=false".to_string()),
            document: None,
        }],
        diagnostics: vec![Diagnostic {
            code: "test_warn".to_string(),
            severity: Severity::Warning,
            stage: "parse".to_string(),
            message: "sample warning".to_string(),
            locator: None,
            retriable: false,
        }],
        completeness: Completeness::Partial {
            reasons: vec!["recursive_disabled".to_string()],
        },
        operational: Some(OperationalEnvelope {
            job_id: "job-1".to_string(),
            elapsed_ms: 4,
            peak_memory_bytes: None,
            bytes_read: 128,
            decompressed_bytes: 0,
            exit_reason: "ok".to_string(),
            isolation_level: "standard".to_string(),
            parser_version: "0.1.0".to_string(),
            policy_hash: "c".repeat(64),
        }),
    };
    ext.validate().expect("rich extraction valid");

    let det = Detection {
        mime: "application/pdf".to_string(),
        confidence: Confidence::High,
        evidence: vec![Signal::MagicBytes {
            description: "PDF %PDF-1.4 header".to_string(),
        }],
        alternatives: vec![],
    };
    assert_eq!(det.mime, "application/pdf");
}
