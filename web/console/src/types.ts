export type PolicyMode = "strict" | "best_effort" | "metadata_only";

export type ControlStatus = "enforced" | "cooperative" | "unavailable";

export interface CapabilitiesPayload {
  platform: string;
  supports_hardened: boolean;
  scrubbed_env: ControlStatus;
  watchdog_tree_kill: ControlStatus;
  rlimit_memory_cap: ControlStatus;
  cgroup_v2_memory_cap: ControlStatus;
  network_namespace: ControlStatus;
  filesystem_jail: ControlStatus;
  syscall_filter: ControlStatus;
  cooperative_budget: ControlStatus;
  details: string[];
  isolation?: string;
}

export interface FormatDescriptor {
  id: string;
  media_types: string[];
  extensions: string[];
  contract_summary: string;
  limits_summary: string;
  tier: string;
}

export interface SourceSpan {
  container_path: string[];
  locator: Record<string, unknown>;
  quality: string;
}

export interface TableCellData {
  row: number;
  col: number;
  row_span: number;
  col_span: number;
  raw_display: string;
  typed_value?: string;
  formula?: string;
  cached_value?: string;
}

export interface Block {
  id: string;
  kind: unknown;
  text?: string;
  table?: TableCellData;
  children: string[];
  source: SourceSpan[];
}

export interface MetadataEntry {
  namespace: string;
  key: string;
  value: string;
  unit?: string;
  raw?: string;
}

export interface DocumentNode {
  id: string;
  sha256: string;
  media_type: string;
  metadata: MetadataEntry[];
  blocks: Block[];
}

export interface EmbeddedNode {
  id: string;
  parent_id: string;
  sanitized_name: string;
  original_name_bytes_b64: string;
  sha256?: string | null;
  media_type?: string | null;
  state: "extracted" | "partial" | "unsupported" | "failed" | "skipped";
  reason?: string;
  document?: DocumentNode;
}

export interface DiagnosticEntry {
  code: string;
  severity: "info" | "warning" | "error";
  stage: string;
  message: string;
  locator?: Record<string, unknown> | null;
  retriable: boolean;
}

export interface OperationalEnvelope {
  job_id: string;
  elapsed_ms: number;
  peak_memory_bytes?: number | null;
  bytes_read: number;
  decompressed_bytes: number;
  exit_reason: string;
  isolation_level: string;
  parser_version: string;
  policy_hash: string;
}

export type Completeness =
  | { status: "complete" }
  | { status: "partial"; reasons: string[] }
  | { status: "unsupported"; reason: string }
  | { status: "failed"; reason: string };

export interface ExtractionResult {
  schema_version: string;
  document: DocumentNode;
  embedded: EmbeddedNode[];
  diagnostics: DiagnosticEntry[];
  completeness: Completeness;
  operational?: OperationalEnvelope;
}

export interface JobRecord {
  id: string;
  filename: string;
  startedAt: string;
  status: "queued" | "running" | "complete" | "partial" | "unsupported" | "failed";
  mode: PolicyMode;
  recursive: boolean;
  error?: string;
  extraction?: ExtractionResult;
}
