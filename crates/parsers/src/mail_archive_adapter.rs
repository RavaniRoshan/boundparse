use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext};
use boundparse_model::FormatDescriptor;
use boundparse_parser_archive::{
    ArchiveContext, ArchiveError, ArchiveKind, ChildOutcome as ArchiveChildOutcome, parse_archive,
};
use boundparse_parser_mail::{ChildOutcome as MailChildOutcome, MailContext, MailError, parse_eml};

pub struct EmlAdapter;

impl FormatAdapter for EmlAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "eml".to_string(),
            media_types: vec!["message/rfc822".to_string()],
            extensions: vec!["eml".to_string()],
            contract_summary:
                "RFC headers, multipart/alternative preference, sanitized HTML fallback, attachment graph"
                    .to_string(),
            limits_summary:
                "Shared embedded depth/children budget; external HTML resources ignored; recursive opt-in"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "message/rfc822"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let mail_ctx = MailContext {
            mode: ctx.mode,
            recursive: ctx.recursive,
            embedded_depth: ctx.embedded_depth,
            parent_doc_id: &ctx.parent_doc_id,
            container_path: &ctx.container_path,
        };
        let registry = ctx.registry;
        let opts = &ctx.child_options;
        let mut dispatch = |bytes: &[u8],
                            filename: Option<&str>,
                            mime_hint: Option<&str>,
                            depth: u32,
                            path: &[String],
                            budget: &boundparse_policy::Budget,
                            ids: &mut boundparse_model::IdGenerator|
         -> Result<MailChildOutcome, MailError> {
            let child = registry
                .extract_child_bytes(bytes, filename, mime_hint, opts, depth, path, budget, ids)
                .map_err(|e| match e {
                    AdapterError::Budget(b) => MailError::Budget(b),
                    AdapterError::Source(s) => MailError::Source(s),
                    other => MailError::Parse(other.to_string()),
                })?;
            Ok(MailChildOutcome {
                sha256: child.sha256,
                media_type: child.media_type,
                state: child.state,
                reason: child.reason,
                document: child.document,
                nested: child.nested,
                diagnostics: child.diagnostics,
                name_hint: filename.map(ToOwned::to_owned),
            })
        };

        let out =
            parse_eml(ctx.spooled, &mail_ctx, ctx.budget, ctx.ids, &mut dispatch).map_err(|e| {
                match e {
                    MailError::Budget(b) => AdapterError::Budget(b),
                    MailError::Source(s) => AdapterError::Source(s),
                    MailError::Parse(m) => AdapterError::Parse(m),
                }
            })?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: out.embedded,
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}

pub struct ArchiveAdapter;

impl FormatAdapter for ArchiveAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "archive".to_string(),
            media_types: vec![
                "application/zip".to_string(),
                "application/x-tar".to_string(),
                "application/gzip".to_string(),
            ],
            extensions: vec!["zip".to_string(), "tar".to_string(), "gz".to_string()],
            contract_summary:
                "Streaming ZIP/TAR/GZIP archive inventory and recursive child extraction without host unpacking"
                    .to_string(),
            limits_summary:
                "Rejects traversal, duplicate ZIP entries, TAR symlinks/devices; shared expansion ratio & entry caps"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(
            mime,
            "application/zip" | "application/x-tar" | "application/gzip"
        )
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let kind = match ctx.media_type.as_str() {
            "application/zip" => ArchiveKind::Zip,
            "application/x-tar" => ArchiveKind::Tar,
            _ => ArchiveKind::Gzip,
        };
        let arch_ctx = ArchiveContext {
            kind,
            mode: ctx.mode,
            recursive: ctx.recursive,
            embedded_depth: ctx.embedded_depth,
            parent_doc_id: &ctx.parent_doc_id,
            container_path: &ctx.container_path,
        };
        let registry = ctx.registry;
        let opts = &ctx.child_options;
        let mut dispatch = |bytes: &[u8],
                            filename: Option<&str>,
                            depth: u32,
                            path: &[String],
                            budget: &boundparse_policy::Budget,
                            ids: &mut boundparse_model::IdGenerator|
         -> Result<ArchiveChildOutcome, ArchiveError> {
            let child = registry
                .extract_child_bytes(bytes, filename, None, opts, depth, path, budget, ids)
                .map_err(|e| match e {
                    AdapterError::Budget(b) => ArchiveError::Budget(b),
                    AdapterError::Source(s) => ArchiveError::Source(s),
                    AdapterError::SecurityPolicy {
                        code,
                        message,
                        diagnostics,
                    } => ArchiveError::SecurityPolicy {
                        code,
                        message,
                        diagnostics,
                    },
                    other => ArchiveError::Parse(other.to_string()),
                })?;
            Ok(ArchiveChildOutcome {
                sha256: child.sha256,
                media_type: child.media_type,
                state: child.state,
                reason: child.reason,
                document: child.document,
                nested: child.nested,
                diagnostics: child.diagnostics,
                override_name: filename.map(ToOwned::to_owned),
            })
        };

        let out = parse_archive(ctx.spooled, &arch_ctx, ctx.budget, ctx.ids, &mut dispatch)
            .map_err(|e| match e {
                ArchiveError::Budget(b) => AdapterError::Budget(b),
                ArchiveError::Source(s) => AdapterError::Source(s),
                ArchiveError::SecurityPolicy {
                    code,
                    message,
                    diagnostics,
                } => AdapterError::SecurityPolicy {
                    code,
                    message,
                    diagnostics,
                },
                ArchiveError::Parse(m) => AdapterError::Parse(m),
            })?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: out.embedded,
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}
