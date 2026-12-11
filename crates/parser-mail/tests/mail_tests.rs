use boundparse_model::{EmbeddedState, PolicyMode};
use boundparse_parser_mail::{ChildOutcome, MailContext, MailError, parse_eml};
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

#[test]
fn parses_eml_prefers_plain_over_duplicate_html_and_extracts_attachments() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = std::fs::read(root.join("fixtures/legal/15_counsel_correspondence.eml")).unwrap();
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("15_counsel_correspondence.eml"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();
    let ctx = MailContext {
        mode: PolicyMode::Strict,
        recursive: true,
        embedded_depth: 0,
        parent_doc_id: "d0",
        container_path: &[],
    };

    let out = parse_eml(
        &mut spooled,
        &ctx,
        &budget,
        &mut ids,
        &mut |child_bytes, name, _mime, _depth, _path, _b, child_ids| {
            let txt = String::from_utf8_lossy(child_bytes).into_owned();
            Ok(ChildOutcome {
                sha256: "0".repeat(64),
                media_type: Some("text/plain".to_string()),
                state: EmbeddedState::Extracted,
                reason: None,
                document: Some(boundparse_model::Document {
                    id: child_ids.next_doc(),
                    sha256: "0".repeat(64),
                    media_type: "text/plain".to_string(),
                    metadata: Vec::new(),
                    blocks: vec![boundparse_model::Block {
                        id: child_ids.next_block(),
                        kind: boundparse_model::BlockKind::Paragraph,
                        text: Some(txt),
                        table: None,
                        children: Vec::new(),
                        source: Vec::new(),
                    }],
                }),
                nested: Vec::new(),
                diagnostics: Vec::new(),
                name_hint: name.map(ToOwned::to_owned),
            })
        },
    )
    .expect("eml parses cleanly");

    assert!(
        out.metadata.iter().any(|m| m.namespace == "mail"
            && m.key == "subject"
            && m.value == "Exhibit Submission")
    );
    let body_text: String = out
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(body_text.contains("enclosed plain text exhibit notice"));
    assert!(!body_text.contains("HTML exhibit notice"));
    assert!(!body_text.contains("alert(1)"));
    assert_eq!(out.embedded.len(), 1);
    assert_eq!(out.embedded[0].sanitized_name, "exhibit.txt");
    assert_eq!(out.embedded[0].state, EmbeddedState::Extracted);
}

#[test]
fn falls_back_to_sanitized_html_when_no_plain_part_exists() {
    let raw = b"From: a@example.org\r\nSubject: HtmlOnly\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>Clean body</p><script>evil()</script></body></html>";
    let lim = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled =
        Spooler::spool_reader(Cursor::new(raw), Some("m.eml"), None, &lim, &cancel, None).unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();
    let ctx = MailContext {
        mode: PolicyMode::Strict,
        recursive: false,
        embedded_depth: 0,
        parent_doc_id: "d0",
        container_path: &[],
    };

    let out = parse_eml(&mut spooled, &ctx, &budget, &mut ids, &mut |_,
                                                                     _,
                                                                     _,
                                                                     _,
                                                                     _,
                                                                     _,
                                                                     _|
     -> Result<
        ChildOutcome,
        MailError,
    > {
        unreachable!()
    })
    .unwrap();
    let txt: String = out
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(txt.contains("Clean body"));
    assert!(!txt.contains("evil()"));
}
