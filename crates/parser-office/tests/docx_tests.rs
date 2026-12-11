use boundparse_model::{BlockKind, Locator, PolicyMode, TableCellData};
use boundparse_parser_office::{OfficeError, parse_docx};
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};
use zip::write::SimpleFileOptions;

fn run_docx(
    bytes: &[u8],
    mode: PolicyMode,
) -> Result<boundparse_parser_office::OfficeOutput, OfficeError> {
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("doc.docx"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();
    parse_docx(&mut spooled, mode, &[], &budget, &mut ids)
}

#[test]
fn extracts_docx_fixture_with_headings_list_table_headers_and_metadata() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes =
        std::fs::read(root.join("fixtures/legal/09_master_service_agreement.docx")).unwrap();
    let out = run_docx(&bytes, PolicyMode::Strict).expect("docx parses");

    assert!(out.partial_reasons.is_empty());
    assert!(out.metadata.iter().any(|m| {
        m.namespace == "dc" && m.key == "title" && m.value == "Master Service Agreement"
    }));
    assert!(out.metadata.iter().any(|m| {
        m.namespace == "dc" && m.key == "creator" && m.value == "BoundParse Legal Fixtures"
    }));

    assert!(out.blocks.iter().any(|b| {
        matches!(b.kind, BlockKind::Heading { level: 1 })
            && b.text
                .as_deref()
                .is_some_and(|t| t.contains("1. Scope of Services"))
            && matches!(
                b.source.first().map(|s| &s.locator),
                Some(Locator::XmlPart { part, .. }) if part == "word/document.xml"
            )
    }));

    assert!(out.blocks.iter().any(|b| {
        b.kind == BlockKind::ListItem
            && b.text
                .as_deref()
                .is_some_and(|t| t.contains("isolated inside ephemeral scratch space"))
    }));

    assert!(out.blocks.iter().any(|b| b.kind == BlockKind::Table));
    assert!(out.blocks.iter().any(|b| {
        b.kind == BlockKind::Cell
            && matches!(b.table, Some(TableCellData { ref raw_display, .. }) if raw_display == "25000")
    }));

    assert!(out.blocks.iter().any(|b| {
        b.text
            .as_deref()
            .is_some_and(|t| t.contains("CONFIDENTIAL LEGAL AGREEMENT"))
            && matches!(
                b.source.first().map(|s| &s.locator),
                Some(Locator::XmlPart { part, .. }) if part == "word/header1.xml"
            )
    }));
}

fn build_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cursor);
        for (name, body) in entries {
            zw.start_file(*name, SimpleFileOptions::default()).unwrap();
            zw.write_all(body.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn handles_tracked_changes_and_blocks_traversal_and_external_relationships() {
    let tracked_docx = build_zip(&[
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdExt" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://evil.example/payload" TargetMode="External"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Accepted </w:t></w:r><w:ins w:id="1"><w:r><w:t>inserted clause</w:t></w:r></w:ins><w:del w:id="2"><w:r><w:delText>removed clause</w:delText></w:r></w:del></w:p></w:body></w:document>"#,
        ),
    ]);
    let out = run_docx(&tracked_docx, PolicyMode::Strict).expect("tracked docx parses");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "docx_tracked_changes_present")
    );
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "ooxml_external_relationship_ignored")
    );
    let combined: String = out
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(combined.contains("inserted clause"));
    assert!(!combined.contains("removed clause"));

    // Hostile relationship traversal escaping package root must fail via SecurityPolicy
    let traversal_docx = build_zip(&[
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="../../etc/passwd"/></Relationships>"#,
        ),
    ]);
    let err = run_docx(&traversal_docx, PolicyMode::Strict).expect_err("traversal must fail");
    assert!(
        matches!(err, OfficeError::SecurityPolicy { ref code, .. } if code == "ooxml_traversal_rejected")
    );
}
