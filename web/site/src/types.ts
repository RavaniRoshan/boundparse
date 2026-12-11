export type SiteRoute =
  | "home"
  | "installation"
  | "formats"
  | "migration"
  | "security"
  | "benchmarks"
  | "docs"
  | "changelog";

export interface BenchmarkData {
  hardware: {
    os: string;
    arch: string;
    cpu_model: string;
    logical_cpus: number;
    ram_mib: number;
    rustc: string;
    boundparse: string;
    timestamp_utc: string;
  };
  quality: {
    legal_count: number;
    detector_accuracy: number;
    text_ooxml_token_recall: number;
    pdf_token_recall: number;
    table_cell_structure_rate: number;
    locator_validity_rate: number;
    hostile_contained_rate: number;
    adversarial_count: number;
  };
  cold_cli: {
    cold_runs: number;
    detect_pdf_ms: {
      median: number;
      p95: number;
      p99: number;
      max_rss_mib_median: number | null;
    };
    extract_docx_isolated_ms: {
      median: number;
      p95: number;
      p99: number;
      max_rss_mib_median: number | null;
    };
    extract_pdf_isolated_ms: {
      median: number;
      p95: number;
      p99: number;
      max_rss_mib_median?: number | null;
    };
  };
  http_service: {
    supervisor_idle_rss_mib: number | null;
    supervisor_idle_pss_mib: number | null;
    http_isolated_worker: Record<
      string,
      {
        total_docs: number;
        wall_seconds: number;
        docs_per_sec: number;
        median_ms: number;
        p95_ms: number;
      }
    >;
  };
  batch: {
    batch_1k_in_process_trusted_5_runs: {
      median_seconds: number;
      median_docs_per_sec: number;
      peak_rss_mib: number | null;
    };
    batch_200_isolated_workers_5_runs: {
      median_seconds: number;
      median_docs_per_sec: number;
    };
  };
  tika_baseline?: {
    available: boolean;
    tika_version?: string;
    cold_runs_per_file?: number;
    docx_cold_median_ms?: number;
    pdf_cold_median_ms?: number;
    peak_rss_mib_median?: number | null;
  };
}

export interface SpecimenCase {
  id: string;
  label: string;
  filename: string;
  detectedMime: string;
  sha256Prefix: string;
  isolation: string;
  completeness: "complete" | "partial" | "failed";
  statusTone: "pass" | "warn" | "fail";
  budgetUsed: string;
  locatorJson: string;
  diagnosticNote: string;
  outputPreview: string;
}

export interface FormatSpec {
  family: string;
  mimes: string;
  tier: "1.0 Stable" | "1.x Expansion";
  contract: string;
  limits: string;
}
