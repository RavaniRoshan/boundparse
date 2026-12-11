use crate::OfficeError;
use boundparse_model::{Diagnostic, MetadataEntry, Severity};
use boundparse_policy::{Budget, BudgetKind};
use boundparse_source::SpooledInput;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use zip::ZipArchive;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlRelationship {
    pub id: String,
    pub rel_type: String,
    pub target: String,
}

/// Hardened OOXML ZIP package reader enforcing duplicate rejection, traversal blocks, and streaming budgets.
pub struct OoxmlPackage {
    archive: ZipArchive<File>,
    entries: HashMap<String, usize>,
}

impl OoxmlPackage {
    pub fn open(spooled: &mut SpooledInput, budget: &Budget) -> Result<Self, OfficeError> {
        budget.consume(BudgetKind::InputBytes, spooled.size_bytes())?;
        let handle = spooled.open_handle()?;
        let mut archive = ZipArchive::new(handle)
            .map_err(|e| OfficeError::Parse(format!("invalid OOXML ZIP archive: {e}")))?;

        let mut entries = HashMap::new();
        let len = archive.len();
        for idx in 0..len {
            budget.checkpoint()?;
            budget.consume(BudgetKind::ArchiveEntries, 1)?;
            let entry = archive.by_index_raw(idx).map_err(|e| {
                OfficeError::Parse(format!("failed reading OOXML entry {idx}: {e}"))
            })?;
            let raw_name = entry
                .name()
                .map_err(|e| OfficeError::Parse(format!("non-UTF8 OOXML entry name: {e}")))?
                .into_owned();
            let normalized = normalize_archive_entry_path(&raw_name)?;
            if entries.insert(normalized.clone(), idx).is_some() {
                let diag = Diagnostic {
                    code: "zip_duplicate_entry".to_string(),
                    severity: Severity::Error,
                    stage: "parse".to_string(),
                    message: format!("duplicate OOXML archive entry rejected: '{normalized}'"),
                    locator: None,
                    retriable: false,
                };
                return Err(OfficeError::SecurityPolicy {
                    code: "zip_duplicate_entry".to_string(),
                    message: diag.message.clone(),
                    diagnostics: vec![diag],
                });
            }
        }

        Ok(Self { archive, entries })
    }

    pub fn contains_part(&self, part: &str) -> bool {
        let key = part.trim_start_matches('/').to_string();
        self.entries.contains_key(&key)
    }

    pub fn read_part_bytes(
        &mut self,
        part_path: &str,
        budget: &Budget,
    ) -> Result<Option<Vec<u8>>, OfficeError> {
        let key = part_path.trim_start_matches('/');
        let Some(&idx) = self.entries.get(key) else {
            return Ok(None);
        };
        let mut entry = self
            .archive
            .by_index(idx)
            .map_err(|e| OfficeError::Parse(format!("failed opening OOXML part '{key}': {e}")))?;

        let mut out = Vec::new();
        let mut buf = [0u8; 32 * 1024];
        loop {
            budget.checkpoint()?;
            let n = entry.read(&mut buf).map_err(|e| {
                OfficeError::Parse(format!("corrupt deflate stream in '{key}': {e}"))
            })?;
            if n == 0 {
                break;
            }
            budget.consume(BudgetKind::DecompressedBytes, n as u64)?;
            out.extend_from_slice(&buf[..n]);
        }
        Ok(Some(out))
    }

    pub fn read_part_utf8(
        &mut self,
        part_path: &str,
        budget: &Budget,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Option<String>, OfficeError> {
        let Some(bytes) = self.read_part_bytes(part_path, budget)? else {
            return Ok(None);
        };
        let clean = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        match std::str::from_utf8(clean) {
            Ok(s) => Ok(Some(s.to_string())),
            Err(_) => {
                diagnostics.push(Diagnostic {
                    code: "lossy_encoding_replacement".to_string(),
                    severity: Severity::Warning,
                    stage: "decode".to_string(),
                    message: format!("invalid UTF-8 bytes replaced in OOXML part '{part_path}'"),
                    locator: None,
                    retriable: false,
                });
                Ok(Some(String::from_utf8_lossy(clean).into_owned()))
            }
        }
    }

    pub fn read_relationships(
        &mut self,
        base_part: Option<&str>,
        rels_part: &str,
        budget: &Budget,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Vec<OoxmlRelationship>, OfficeError> {
        let Some(xml) = self.read_part_utf8(rels_part, budget, diagnostics)? else {
            return Ok(Vec::new());
        };

        let mut reader = Reader::from_str(&xml);
        reader.config_mut().trim_text(true);
        reader.config_mut().expand_empty_elements = true;

        let mut rels = Vec::new();
        let mut depth: u32 = 0;

        loop {
            budget.checkpoint()?;
            match reader.read_event() {
                Ok(Event::DocType(_)) => return Err(xxe_forbidden(rels_part)),
                Ok(Event::Start(e)) => {
                    depth = depth.saturating_add(1);
                    budget.check_structured_depth(depth)?;
                    budget.consume(BudgetKind::StructuredNodes, 1)?;
                    if e.name().as_ref().ends_with("Relationship") {
                        collect_rel_tag(&e, base_part, diagnostics, &mut rels)?;
                    }
                }
                Ok(Event::Empty(e)) => {
                    budget.check_structured_depth(depth.saturating_add(1))?;
                    budget.consume(BudgetKind::StructuredNodes, 1)?;
                    if e.name().as_ref().ends_with("Relationship") {
                        collect_rel_tag(&e, base_part, diagnostics, &mut rels)?;
                    }
                }
                Ok(Event::End(_)) => depth = depth.saturating_sub(1),
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => {
                    return Err(OfficeError::Parse(format!(
                        "malformed XML in relationship part '{rels_part}': {e}"
                    )));
                }
            }
        }
        Ok(rels)
    }

    pub fn read_core_properties(
        &mut self,
        root_rels: &[OoxmlRelationship],
        budget: &Budget,
        metadata: &mut Vec<MetadataEntry>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<(), OfficeError> {
        let core_part = root_rels
            .iter()
            .find(|r| r.rel_type.ends_with("/metadata/core-properties"))
            .map(|r| r.target.as_str())
            .unwrap_or("docProps/core.xml");

        let Some(xml) = self.read_part_utf8(core_part, budget, diagnostics)? else {
            return Ok(());
        };

        let mut reader = Reader::from_str(&xml);
        reader.config_mut().trim_text(true);
        let mut depth: u32 = 0;
        let mut current_tag: Option<String> = None;

        loop {
            budget.checkpoint()?;
            match reader.read_event() {
                Ok(Event::DocType(_)) => return Err(xxe_forbidden(core_part)),
                Ok(Event::Start(e)) => {
                    depth = depth.saturating_add(1);
                    budget.check_structured_depth(depth)?;
                    budget.consume(BudgetKind::StructuredNodes, 1)?;
                    let name = e.name().as_ref().to_string();
                    current_tag = Some(name);
                }
                Ok(Event::Text(t)) => {
                    if let Some(tag) = &current_tag {
                        let val = t.as_ref().trim().to_string();
                        if !val.is_empty() && tag != "cp:coreProperties" && tag != "coreProperties"
                        {
                            let (namespace, key) = match tag.split_once(':') {
                                Some((ns, k)) => (ns.to_string(), k.to_string()),
                                None => ("ooxml".to_string(), tag.clone()),
                            };
                            metadata.push(MetadataEntry {
                                namespace,
                                key,
                                value: val,
                                unit: None,
                                raw: None,
                            });
                        }
                    }
                }
                Ok(Event::End(_)) => {
                    depth = depth.saturating_sub(1);
                    current_tag = None;
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => {
                    diagnostics.push(Diagnostic {
                        code: "ooxml_core_props_malformed".to_string(),
                        severity: Severity::Warning,
                        stage: "parse".to_string(),
                        message: format!("malformed metadata in '{core_part}': {e}"),
                        locator: None,
                        retriable: false,
                    });
                    break;
                }
            }
        }
        Ok(())
    }
}

pub fn xxe_forbidden(part: &str) -> OfficeError {
    let diag = Diagnostic {
        code: "xxe_dtd_forbidden".to_string(),
        severity: Severity::Error,
        stage: "parse".to_string(),
        message: format!("XML DOCTYPE / entity declaration forbidden in OOXML part '{part}'"),
        locator: None,
        retriable: false,
    };
    OfficeError::SecurityPolicy {
        code: "xxe_dtd_forbidden".to_string(),
        message: diag.message.clone(),
        diagnostics: vec![diag],
    }
}

fn normalize_archive_entry_path(raw: &str) -> Result<String, OfficeError> {
    if raw.contains('\0') {
        let diag = Diagnostic {
            code: "ooxml_traversal_rejected".to_string(),
            severity: Severity::Error,
            stage: "parse".to_string(),
            message: "null byte in OOXML ZIP entry path".to_string(),
            locator: None,
            retriable: false,
        };
        return Err(OfficeError::SecurityPolicy {
            code: "ooxml_traversal_rejected".to_string(),
            message: diag.message.clone(),
            diagnostics: vec![diag],
        });
    }
    let replaced = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            let diag = Diagnostic {
                code: "ooxml_traversal_rejected".to_string(),
                severity: Severity::Error,
                stage: "parse".to_string(),
                message: format!("unsafe traversal segment in OOXML ZIP entry: '{raw}'"),
                locator: None,
                retriable: false,
            };
            return Err(OfficeError::SecurityPolicy {
                code: "ooxml_traversal_rejected".to_string(),
                message: diag.message.clone(),
                diagnostics: vec![diag],
            });
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

fn collect_rel_tag(
    e: &quick_xml::events::BytesStart<'_>,
    base_part: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    rels: &mut Vec<OoxmlRelationship>,
) -> Result<(), OfficeError> {
    let mut id = String::new();
    let mut rel_type = String::new();
    let mut target = String::new();
    let mut target_mode = String::new();

    for attr in e.attributes().flatten() {
        let val = attr.value.as_ref().to_string();
        match attr.key.as_ref() {
            "Id" => id = val,
            "Type" => rel_type = val,
            "Target" => target = val,
            "TargetMode" => target_mode = val,
            _ => {}
        }
    }

    if target_mode.eq_ignore_ascii_case("External")
        || target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("file:")
        || target.starts_with("ftp://")
    {
        diagnostics.push(Diagnostic {
            code: "ooxml_external_relationship_ignored".to_string(),
            severity: Severity::Info,
            stage: "parse".to_string(),
            message: "ignored external OOXML relationship target (remote fetches forbidden)"
                .to_string(),
            locator: None,
            retriable: false,
        });
        return Ok(());
    }

    if !target.is_empty() {
        let resolved = resolve_package_target(base_part, &target)?;
        rels.push(OoxmlRelationship {
            id,
            rel_type,
            target: resolved,
        });
    }
    Ok(())
}

pub fn resolve_package_target(
    base_part: Option<&str>,
    target: &str,
) -> Result<String, OfficeError> {
    let cleaned = target.replace('\\', "/");
    if cleaned.contains('\0') {
        let diag = Diagnostic {
            code: "ooxml_traversal_rejected".to_string(),
            severity: Severity::Error,
            stage: "parse".to_string(),
            message: "null byte in OOXML relationship target".to_string(),
            locator: None,
            retriable: false,
        };
        return Err(OfficeError::SecurityPolicy {
            code: "ooxml_traversal_rejected".to_string(),
            message: diag.message.clone(),
            diagnostics: vec![diag],
        });
    }

    let mut stack: Vec<String> = if cleaned.starts_with('/') {
        Vec::new()
    } else if let Some(base) = base_part {
        let mut dir_parts: Vec<String> = base
            .trim_start_matches('/')
            .split('/')
            .map(ToOwned::to_owned)
            .collect();
        dir_parts.pop();
        dir_parts
    } else {
        Vec::new()
    };

    for seg in cleaned.trim_start_matches('/').split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if stack.pop().is_none() {
                let diag = Diagnostic {
                    code: "ooxml_traversal_rejected".to_string(),
                    severity: Severity::Error,
                    stage: "parse".to_string(),
                    message: format!(
                        "OOXML relationship target '{target}' escapes package root boundary"
                    ),
                    locator: None,
                    retriable: false,
                };
                return Err(OfficeError::SecurityPolicy {
                    code: "ooxml_traversal_rejected".to_string(),
                    message: diag.message.clone(),
                    diagnostics: vec![diag],
                });
            }
            continue;
        }
        stack.push(seg.to_string());
    }

    Ok(stack.join("/"))
}
