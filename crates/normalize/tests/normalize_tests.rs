use boundparse_model::{
    Block, BlockKind, ChunkOptions, Completeness, Document, EvidenceQuality, Extraction, Locator,
    SCHEMA_VERSION_V1, SourceSpan, TableCellData,
};
use boundparse_normalize::{chunk_document, render_csv, render_html, render_markdown, render_text};

fn sample_extraction() -> Extraction {
    Extraction {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        document: Document {
            id: "d0".to_string(),
            sha256: "a".repeat(64),
            media_type: "text/html".to_string(),
            metadata: vec![],
            blocks: vec![
                Block {
                    id: "b0".to_string(),
                    kind: BlockKind::Heading { level: 1 },
                    text: Some("Terms <script>alert(1)</script>".to_string()),
                    table: None,
                    children: vec![],
                    source: vec![SourceSpan {
                        container_path: vec![],
                        locator: Locator::ByteRange {
                            projection: "normalized_text".to_string(),
                            start: 0,
                            end: 31,
                        },
                        quality: EvidenceQuality::Derived,
                    }],
                },
                Block {
                    id: "b1".to_string(),
                    kind: BlockKind::Paragraph,
                    text: Some("See [link](javascript:alert(1)) & *bold*".to_string()),
                    table: None,
                    children: vec![],
                    source: vec![SourceSpan {
                        container_path: vec![],
                        locator: Locator::ByteRange {
                            projection: "normalized_text".to_string(),
                            start: 32,
                            end: 70,
                        },
                        quality: EvidenceQuality::Derived,
                    }],
                },
                Block {
                    id: "b2".to_string(),
                    kind: BlockKind::Table,
                    text: None,
                    table: None,
                    children: vec!["b3".to_string()],
                    source: vec![],
                },
                Block {
                    id: "b3".to_string(),
                    kind: BlockKind::Row,
                    text: None,
                    table: None,
                    children: vec!["b4".to_string(), "b5".to_string()],
                    source: vec![],
                },
                Block {
                    id: "b4".to_string(),
                    kind: BlockKind::Cell,
                    text: Some("Alice".to_string()),
                    table: Some(TableCellData {
                        row: 0,
                        col: 0,
                        row_span: 1,
                        col_span: 1,
                        raw_display: "Alice".to_string(),
                        typed_value: None,
                        formula: None,
                        cached_value: None,
                    }),
                    children: vec![],
                    source: vec![],
                },
                Block {
                    id: "b5".to_string(),
                    kind: BlockKind::Cell,
                    text: Some("=cmd|'/C calc'!A0".to_string()),
                    table: Some(TableCellData {
                        row: 0,
                        col: 1,
                        row_span: 1,
                        col_span: 1,
                        raw_display: "=cmd|'/C calc'!A0".to_string(),
                        typed_value: None,
                        formula: Some("cmd|'/C calc'!A0".to_string()),
                        cached_value: None,
                    }),
                    children: vec![],
                    source: vec![],
                },
            ],
        },
        embedded: vec![],
        diagnostics: vec![],
        completeness: Completeness::Complete,
        operational: None,
    }
}

#[test]
fn renderers_neutralize_xss_markdown_and_csv_formula_injection() {
    let ext = sample_extraction();

    let text = render_text(&ext);
    assert!(text.contains("Terms <script>alert(1)</script>"));
    assert!(text.contains("Alice\t=cmd|'/C calc'!A0"));

    let md = render_markdown(&ext);
    assert!(!md.contains("<script>"));
    assert!(md.contains("&lt;script&gt;"));
    assert!(md.contains("\\[link\\]"));

    let html = render_html(&ext);
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

    let safe_csv = render_csv(&ext, false);
    assert!(safe_csv.contains("Alice,\"'=cmd|'/C calc'!A0\"") || safe_csv.contains("Alice,'=cmd"));
    assert!(!safe_csv.contains(",=cmd"));

    let raw_csv = render_csv(&ext, true);
    assert!(raw_csv.contains("=cmd|'/C calc'!A0"));
}

#[test]
fn deterministic_chunker_preserves_provenance() {
    let ext = sample_extraction();
    let chunks1 = chunk_document(
        &ext,
        &ChunkOptions {
            max_chars: 25,
            overlap_chars: 5,
        },
    );
    let chunks2 = chunk_document(
        &ext,
        &ChunkOptions {
            max_chars: 25,
            overlap_chars: 5,
        },
    );
    assert_eq!(chunks1, chunks2);
    assert!(chunks1.len() >= 2);
    assert!(!chunks1[0].source.is_empty());
}
