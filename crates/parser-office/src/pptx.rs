use crate::ooxml::{OoxmlPackage, xxe_forbidden};
use crate::{OfficeError, OfficeOutput};
use boundparse_model::{
    Block, BlockKind, EvidenceQuality, IdGenerator, Locator, MetadataEntry, PolicyMode, SourceSpan,
};
use boundparse_policy::{Budget, BudgetKind};
use boundparse_source::SpooledInput;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;

pub fn parse_pptx(
    spooled: &mut SpooledInput,
    mode: PolicyMode,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
) -> Result<OfficeOutput, OfficeError> {
    let mut pkg = OoxmlPackage::open(spooled, budget)?;
    let mut diagnostics = Vec::new();
    let mut metadata = Vec::new();
    let mut blocks = Vec::new();
    let mut partial_reasons = Vec::new();

    let root_rels = pkg.read_relationships(None, "_rels/.rels", budget, &mut diagnostics)?;
    pkg.read_core_properties(&root_rels, budget, &mut metadata, &mut diagnostics)?;

    let pres_part = root_rels
        .iter()
        .find(|r| r.rel_type.ends_with("/officeDocument"))
        .map(|r| r.target.clone())
        .filter(|t| pkg.contains_part(t))
        .unwrap_or_else(|| "ppt/presentation.xml".to_string());

    let pres_xml = pkg
        .read_part_utf8(&pres_part, budget, &mut diagnostics)?
        .ok_or_else(|| OfficeError::Parse(format!("missing presentation part '{pres_part}'")))?;

    let pres_rels_part = match pres_part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{pres_part}.rels"),
    };
    let pres_rels =
        pkg.read_relationships(Some(&pres_part), &pres_rels_part, budget, &mut diagnostics)?;
    let rel_map: HashMap<&str, &str> = pres_rels
        .iter()
        .map(|r| (r.id.as_str(), r.target.as_str()))
        .collect();

    let slide_rids = parse_slide_ids(&pres_xml, &pres_part, budget)?;
    metadata.push(MetadataEntry {
        namespace: "pptx".to_string(),
        key: "slide_count".to_string(),
        value: slide_rids.len().to_string(),
        unit: None,
        raw: None,
    });

    if mode == PolicyMode::MetadataOnly {
        return Ok(OfficeOutput {
            metadata,
            blocks,
            diagnostics,
            partial_reasons,
        });
    }

    for (idx, rid) in slide_rids.into_iter().enumerate() {
        let slide_num = (idx + 1) as u32;
        let Some(&slide_part) = rel_map.get(rid.as_str()) else {
            partial_reasons.push(format!("missing_slide_relationship:{rid}"));
            continue;
        };
        let Some(slide_xml) = pkg.read_part_utf8(slide_part, budget, &mut diagnostics)? else {
            partial_reasons.push(format!("missing_slide_part:{slide_part}"));
            continue;
        };
        parse_slide_or_notes_xml(
            &slide_xml,
            slide_part,
            slide_num,
            false,
            container_path,
            budget,
            ids,
            &mut blocks,
            &mut partial_reasons,
        )?;

        let slide_rels_part = match slide_part.rsplit_once('/') {
            Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
            None => format!("_rels/{slide_part}.rels"),
        };
        let slide_rels =
            pkg.read_relationships(Some(slide_part), &slide_rels_part, budget, &mut diagnostics)?;
        for rel in slide_rels {
            if rel.rel_type.ends_with("/notesSlide")
                && let Some(notes_xml) =
                    pkg.read_part_utf8(&rel.target, budget, &mut diagnostics)?
            {
                parse_slide_or_notes_xml(
                    &notes_xml,
                    &rel.target,
                    slide_num,
                    true,
                    container_path,
                    budget,
                    ids,
                    &mut blocks,
                    &mut partial_reasons,
                )?;
            }
        }
    }

    Ok(OfficeOutput {
        metadata,
        blocks,
        diagnostics,
        partial_reasons,
    })
}

fn parse_slide_ids(
    xml: &str,
    part_name: &str,
    budget: &Budget,
) -> Result<Vec<String>, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut rids = Vec::new();
    let mut depth: u32 = 0;

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                if local == "sldId" {
                    for a in e.attributes().flatten() {
                        if matches!(a.key.as_ref(), "r:id" | "id") && a.key.as_ref() != "id" {
                            rids.push(a.value.as_ref().to_string());
                        }
                    }
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed PPTX presentation XML '{part_name}': {e}"
                )));
            }
        }
    }
    Ok(rids)
}

#[derive(Default)]
struct SlideState {
    in_sp: bool,
    shape_id: String,
    shape_name: String,
    in_p: bool,
    para_text: String,
    in_t: bool,
}

#[allow(clippy::too_many_arguments)]
fn parse_slide_or_notes_xml(
    xml: &str,
    part_name: &str,
    slide_num: u32,
    is_notes: bool,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut depth: u32 = 0;
    let mut st = SlideState::default();

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Empty(e)) => {
                budget.check_structured_depth(depth.saturating_add(1))?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                if local == "cNvPr" && st.in_sp {
                    read_cnvpr(&e, &mut st);
                } else if local == "br" && st.in_p {
                    st.para_text.push('\n');
                }
            }
            Ok(Event::Start(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "sp" => {
                        st.in_sp = true;
                        st.shape_id.clear();
                        st.shape_name.clear();
                    }
                    "cNvPr" if st.in_sp => read_cnvpr(&e, &mut st),
                    "p" if st.in_sp => {
                        st.in_p = true;
                        st.para_text.clear();
                    }
                    "t" if st.in_p => st.in_t = true,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if st.in_t {
                    st.para_text.push_str(t.as_ref());
                }
            }
            Ok(Event::End(e)) => {
                depth = depth.saturating_sub(1);
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "t" => st.in_t = false,
                    "p" if st.in_p => {
                        st.in_p = false;
                        let text = st.para_text.trim().to_string();
                        st.para_text.clear();
                        if !text.is_empty() {
                            if budget.consume(BudgetKind::Blocks, 1).is_err()
                                || budget
                                    .consume(BudgetKind::OutputBytes, text.len() as u64)
                                    .is_err()
                            {
                                partial_reasons.push("pptx_output_budget_exceeded".to_string());
                                break;
                            }
                            let lower_name = st.shape_name.to_ascii_lowercase();
                            let kind = if is_notes {
                                BlockKind::Quote
                            } else if lower_name.contains("title") && !lower_name.contains("sub") {
                                BlockKind::Heading { level: 2 }
                            } else {
                                BlockKind::Paragraph
                            };
                            let shape_ref = if is_notes {
                                Some(format!("notes:{}", st.shape_id))
                            } else if !st.shape_id.is_empty() {
                                Some(st.shape_id.clone())
                            } else {
                                None
                            };
                            blocks.push(Block {
                                id: ids.next_block(),
                                kind,
                                text: Some(text),
                                table: None,
                                children: Vec::new(),
                                source: vec![SourceSpan {
                                    container_path: container_path.to_vec(),
                                    locator: Locator::SlideIndex {
                                        slide: slide_num,
                                        shape_id: shape_ref,
                                    },
                                    quality: EvidenceQuality::Exact,
                                }],
                            });
                        }
                    }
                    "sp" => st.in_sp = false,
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed PPTX slide XML '{part_name}': {e}"
                )));
            }
        }
    }
    Ok(())
}

fn read_cnvpr(e: &quick_xml::events::BytesStart<'_>, st: &mut SlideState) {
    for a in e.attributes().flatten() {
        match a.key.as_ref() {
            "id" => st.shape_id = a.value.as_ref().to_string(),
            "name" => st.shape_name = a.value.as_ref().to_string(),
            _ => {}
        }
    }
}
