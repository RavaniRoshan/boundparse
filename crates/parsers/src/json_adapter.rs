use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, IdGenerator, Locator,
    PolicyMode, Severity, SourceSpan,
};
use boundparse_policy::{Budget, BudgetError, BudgetKind};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::fmt;

use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext, decode_text_bytes};

pub struct JsonAdapter;

impl FormatAdapter for JsonAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "json".to_string(),
            media_types: vec!["application/json".to_string()],
            extensions: vec!["json".to_string()],
            contract_summary: "Streaming depth- and node-bounded JSON path extraction".to_string(),
            limits_summary:
                "Bounded depth (128 default), node count (1M default), and output bytes".to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "application/json"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let (decoded, _enc) = decode_text_bytes(&raw, &mut diagnostics);

        let mut blocks = Vec::new();
        let mut de = serde_json::Deserializer::from_str(&decoded);
        let seed = JsonWalkSeed {
            depth: 0,
            path: String::new(),
            budget: ctx.budget,
            ids: ctx.ids,
            container_path: &ctx.container_path,
            blocks: &mut blocks,
            emit_blocks: ctx.mode != PolicyMode::MetadataOnly,
        };

        if let Err(e) = seed.deserialize(&mut de) {
            let msg = e.to_string();
            if msg.contains("budget_limit:") || msg.contains("recursion limit exceeded") {
                return Err(AdapterError::Budget(BudgetError::LimitExceeded {
                    kind: BudgetKind::StructuredNodes,
                    attempted: 1,
                    limit: u64::from(ctx.budget.limits().max_structured_depth),
                }));
            }
            diagnostics.push(Diagnostic {
                code: "json_parse_error".to_string(),
                severity: Severity::Error,
                stage: "parse".to_string(),
                message: msg.clone(),
                locator: None,
                retriable: false,
            });
            return Err(AdapterError::Parse(msg));
        }

        if de.end().is_err() {
            diagnostics.push(Diagnostic {
                code: "json_trailing_tokens".to_string(),
                severity: Severity::Warning,
                stage: "parse".to_string(),
                message: "trailing non-whitespace bytes after root JSON value".to_string(),
                locator: None,
                retriable: false,
            });
        }

        Ok(AdapterOutput {
            metadata: Vec::new(),
            blocks,
            embedded: Vec::new(),
            diagnostics,
            partial_reasons: Vec::new(),
        })
    }
}

struct JsonWalkSeed<'a> {
    depth: u32,
    path: String,
    budget: &'a Budget,
    ids: &'a mut IdGenerator,
    container_path: &'a [String],
    blocks: &'a mut Vec<Block>,
    emit_blocks: bool,
}

impl<'de, 'a> DeserializeSeed<'de> for JsonWalkSeed<'a> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        self.budget
            .check_structured_depth(self.depth)
            .map_err(|e| de::Error::custom(format!("budget_limit:{e}")))?;
        self.budget
            .consume(BudgetKind::StructuredNodes, 1)
            .map_err(|e| de::Error::custom(format!("budget_limit:{e}")))?;
        deserializer.deserialize_any(self)
    }
}

impl<'a> JsonWalkSeed<'a> {
    fn record_leaf<E: de::Error>(&mut self, val: &str) -> Result<(), E> {
        if !self.emit_blocks {
            return Ok(());
        }
        let line = if self.path.is_empty() {
            val.to_string()
        } else {
            format!("{}: {}", self.path, val)
        };
        self.budget
            .consume(BudgetKind::Blocks, 1)
            .map_err(|e| E::custom(format!("budget_limit:{e}")))?;
        self.budget
            .consume(BudgetKind::OutputBytes, line.len() as u64)
            .map_err(|e| E::custom(format!("budget_limit:{e}")))?;
        let pointer = if self.path.is_empty() {
            "/".to_string()
        } else {
            self.path.clone()
        };
        self.blocks.push(Block {
            id: self.ids.next_block(),
            kind: BlockKind::Paragraph,
            text: Some(line),
            table: None,
            children: Vec::new(),
            source: vec![SourceSpan {
                container_path: self.container_path.to_vec(),
                locator: Locator::XmlPart {
                    part: "json".to_string(),
                    element_path: pointer,
                },
                quality: EvidenceQuality::Exact,
            }],
        });
        Ok(())
    }
}

impl<'de, 'a> Visitor<'de> for JsonWalkSeed<'a> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_bool<E: de::Error>(mut self, v: bool) -> Result<(), E> {
        self.record_leaf(if v { "true" } else { "false" })
    }

    fn visit_i64<E: de::Error>(mut self, v: i64) -> Result<(), E> {
        self.record_leaf(&v.to_string())
    }

    fn visit_u64<E: de::Error>(mut self, v: u64) -> Result<(), E> {
        self.record_leaf(&v.to_string())
    }

    fn visit_f64<E: de::Error>(mut self, v: f64) -> Result<(), E> {
        self.record_leaf(&v.to_string())
    }

    fn visit_str<E: de::Error>(mut self, v: &str) -> Result<(), E> {
        self.record_leaf(v)
    }

    fn visit_unit<E: de::Error>(mut self) -> Result<(), E> {
        self.record_leaf("null")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut idx = 0usize;
        let next_depth = self.depth.saturating_add(1);
        loop {
            let child_path = format!("{}/{}", self.path, idx);
            let child_seed = JsonWalkSeed {
                depth: next_depth,
                path: child_path,
                budget: self.budget,
                ids: self.ids,
                container_path: self.container_path,
                blocks: self.blocks,
                emit_blocks: self.emit_blocks,
            };
            if seq.next_element_seed(child_seed)?.is_none() {
                break;
            }
            idx += 1;
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let next_depth = self.depth.saturating_add(1);
        while let Some(key) = map.next_key::<String>()? {
            let child_path = format!("{}/{}", self.path, key);
            let child_seed = JsonWalkSeed {
                depth: next_depth,
                path: child_path,
                budget: self.budget,
                ids: self.ids,
                container_path: self.container_path,
                blocks: self.blocks,
                emit_blocks: self.emit_blocks,
            };
            map.next_value_seed(child_seed)?;
        }
        Ok(())
    }
}
