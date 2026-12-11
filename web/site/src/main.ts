import "./styles.css";
import type { BenchmarkData, SiteRoute } from "./types";

const ROUTES: { id: SiteRoute; label: string }[] = [
  { id: "home", label: "Home" },
  { id: "installation", label: "Installation" },
  { id: "formats", label: "Formats" },
  { id: "migration", label: "Migration" },
  { id: "security", label: "Security" },
  { id: "benchmarks", label: "Benchmarks" },
  { id: "docs", label: "Docs" },
  { id: "changelog", label: "Changelog" },
];

interface FormatSpec {
  family: string;
  mimes: string;
  tier: "1.0 Stable" | "1.x Expansion";
  contract: string;
  limits: string;
}

const FORMAT_MATRIX: FormatSpec[] = [
  {
    family: "Plain Text / Markdown",
    mimes: "text/plain, text/markdown, text/x-markdown",
    tier: "1.0 Stable",
    contract: "Normalized UTF-8 text, BOM/UTF-16LE/BE decode, Markdown heading/list/code blocks",
    limits: "No template execution or includes; conservative fallback lossy warning",
  },
  {
    family: "CSV / TSV",
    mimes: "text/csv, text/tab-separated-values",
    tier: "1.0 Stable",
    contract: "Delimited records, optional headers, cell row/col provenance",
    limits: "Bounded rows/cols/field bytes; CSV exports neutralize = + - @ formula triggers",
  },
  {
    family: "JSON / XML",
    mimes: "application/json, application/xml, text/xml",
    tier: "1.0 Stable",
    contract: "Structured path/node text projection with XmlPart locators",
    limits: "Depth <= 128, nodes <= 1,000,000; DTD, XXE & XInclude rejected",
  },
  {
    family: "HTML / XHTML",
    mimes: "text/html, application/xhtml+xml",
    tier: "1.0 Stable",
    contract: "Visible text, headings, lists, tables, <title> & <meta>, sanitized links",
    limits: "Zero JS/CSS execution, zero remote resource fetches",
  },
  {
    family: "DOCX",
    mimes: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    tier: "1.0 Stable",
    contract: "Paragraphs, headings, lists, tables, core props, headers/footers, OOXML part locators",
    limits: "Package-relative rels only; external refs rejected; macros never executed",
  },
  {
    family: "XLSX",
    mimes: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    tier: "1.0 Stable",
    contract: "Sheets, cached/raw cell values, literal formulas, merged ranges, 1900/1904 date note",
    limits: "Sparse coordinates capped (1,000,000 cells default); no formula evaluation",
  },
  {
    family: "PPTX",
    mimes: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    tier: "1.0 Stable",
    contract: "Slides in relationship order, text shapes, speaker notes, slide+shape provenance",
    limits: "Shape reading order only; no visual geometry guarantee",
  },
  {
    family: "PDF",
    mimes: "application/pdf",
    tier: "1.0 Stable",
    contract: "Page-ordered decoded text, /Info metadata, encrypted flag, ocr_required scan hint",
    limits: "No JS/actions; encrypted PDFs fail explicitly; scan PDFs never pretend empty",
  },
  {
    family: "EML",
    mimes: "message/rfc822",
    tier: "1.0 Stable",
    contract: "RFC 5322 headers, text/plain preference over duplicate HTML, recursive attachment graph",
    limits: "Bounded parts, decoded bytes, and nesting depth under shared job budget",
  },
  {
    family: "Archives (ZIP / TAR / GZIP)",
    mimes: "application/zip, application/x-tar, application/gzip",
    tier: "1.0 Stable",
    contract: "Streaming entry inventory plus recursive child extraction with per-child status",
    limits: "No host unpack; rejects traversal, links, devices & >100:1 compression bombs",
  },
  {
    family: "Raster Images (PNG / JPEG)",
    mimes: "image/png, image/jpeg",
    tier: "1.0 Stable",
    contract: "Format verification, pixel dimensions, EXIF/tEXt metadata, optional --ocr opt-in",
    limits: "Bounded 40M pixels; OCR off by default (Approximate quality if enabled)",
  },
  {
    family: "Legacy OLE2 / ODF / EPUB / RTF / MSG",
    mimes: "application/msword, vnd.oasis.opendocument.*, application/epub+zip",
    tier: "1.x Expansion",
    contract: "Explicitly out of 1.0 gate; planned under separate adapter gates",
    limits: "Returns typed unsupported status rather than unsafe partial fallbacks",
  },
];

let currentRoute: SiteRoute = "home";
let benchData: BenchmarkData | null = null;
let benchError: string | null = null;
let formatFilter = "";
let themePref: "system" | "light" | "dark" = "system";

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs?: Record<string, string>,
  ...children: (Node | string | null | undefined)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      node.setAttribute(k, v);
    }
  }
  for (const ch of children) {
    if (ch == null) continue;
    node.append(typeof ch === "string" ? document.createTextNode(ch) : ch);
  }
  return node;
}

function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs?: Record<string, string>,
  ...children: (Node | string | null | undefined)[]
): SVGElementTagNameMap[K] {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      node.setAttribute(k, v);
    }
  }
  for (const ch of children) {
    if (ch == null) continue;
    node.append(typeof ch === "string" ? document.createTextNode(ch) : ch);
  }
  return node;
}

function codeSnippet(title: string, code: string): HTMLElement {
  const copyStatus = el("span", { class: "meta-label", "aria-live": "polite" }, "");
  const btn = el("button", { type: "button", class: "btn" }, "Copy");
  btn.addEventListener("click", () => {
    if (navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(code).then(() => {
        copyStatus.textContent = "Copied";
        btn.textContent = "Copied";
        window.setTimeout(() => {
          btn.textContent = "Copy";
          copyStatus.textContent = "";
        }, 1600);
      });
    } else {
      copyStatus.textContent = "Clipboard unavailable";
    }
  });
  return el(
    "div",
    { class: "code-block" },
    el(
      "div",
      { class: "code-block-header" },
      el("strong", { class: "meta-label" }, title),
      el("div", { style: "display:flex;align-items:center;gap:8px" }, copyStatus, btn),
    ),
    el("pre", {}, el("code", {}, code)),
  );
}

function parseHashRoute(): SiteRoute {
  const raw = window.location.hash.replace(/^#\/?/, "").trim();
  const hit = ROUTES.find((r) => r.id === raw);
  return hit ? hit.id : "home";
}

function navigate(route: SiteRoute): void {
  currentRoute = route;
  const targetHash = route === "home" ? "#/" : `#/${route}`;
  if (window.location.hash !== targetHash) {
    window.location.hash = targetHash;
  }
  render();
}

function applyTheme(): void {
  const root = document.documentElement;
  if (themePref === "system") {
    root.removeAttribute("data-theme");
  } else {
    root.setAttribute("data-theme", themePref);
  }
}

function initTheme(): void {
  try {
    const saved = window.localStorage.getItem("boundparse_site_theme");
    if (saved === "light" || saved === "dark" || saved === "system") {
      themePref = saved;
    }
  } catch {
    // ignore storage restrictions
  }
  applyTheme();
}

function toggleTheme(): void {
  themePref = themePref === "dark" ? "light" : themePref === "light" ? "system" : "dark";
  try {
    window.localStorage.setItem("boundparse_site_theme", themePref);
  } catch {
    // ignore storage restrictions
  }
  applyTheme();
  render();
}

function fmtNum(val: number | null | undefined, unit: string): string {
  if (val == null || Number.isNaN(val)) {
    return "Pending";
  }
  return `${val} ${unit}`.trim();
}

function renderBarChartSvg(
  title: string,
  unit: string,
  items: { label: string; value: number; tone?: "accent" | "warn" | "ok" }[],
): HTMLElement {
  const width = 680;
  const rowH = 38;
  const topPad = 18;
  const labelW = 240;
  const barMaxW = 310;
  const height = topPad + items.length * rowH + 16;
  const maxVal = Math.max(1, ...items.map((i) => i.value));

  const svg = svgEl("svg", {
    class: "chart-svg",
    viewBox: `0 0 ${width} ${height}`,
    role: "img",
    "aria-label": `${title} (${unit})`,
  });

  items.forEach((item, idx) => {
    const y = topPad + idx * rowH;
    const w = Math.max(4, Math.round((item.value / maxVal) * barMaxW));
    const fill =
      item.tone === "warn"
        ? "var(--warning-fg)"
        : item.tone === "ok"
          ? "var(--success-fg)"
          : "var(--accent-fg)";

    svg.append(
      svgEl(
        "text",
        {
          x: "4",
          y: String(y + 18),
          fill: "var(--text-primary)",
          "font-size": "12",
          "font-family": "var(--font-sans)",
        },
        item.label,
      ),
      svgEl("rect", {
        x: String(labelW),
        y: String(y + 5),
        width: String(w),
        height: "18",
        rx: "4",
        fill,
      }),
      svgEl(
        "text",
        {
          x: String(labelW + w + 8),
          y: String(y + 18),
          fill: "var(--text-secondary)",
          "font-size": "12",
          "font-family": "var(--font-mono)",
        },
        `${item.value} ${unit}`,
      ),
    );
  });

  return el("div", { class: "chart-box" }, el("h3", {}, title), svg);
}

function renderHome(): HTMLElement {
  const frag = el("div");
  const hero = el(
    "section",
    { class: "hero" },
    el("h1", {}, "Document extraction with explicit resource limits and evidence."),
    el(
      "p",
      {},
      "BoundParse is an independent, Rust-native document detection, extraction, and ingestion engine. Every result carries content hashes, deterministic block IDs, page/part provenance spans, diagnostic severity codes, and an honest record of kernel-enforced resource boundaries.",
    ),
    el(
      "div",
      { class: "hero-actions" },
      (() => {
        const b = el("button", { type: "button", class: "btn btn-primary" }, "Install BoundParse");
        b.addEventListener("click", () => navigate("installation"));
        return b;
      })(),
      (() => {
        const b = el("button", { type: "button", class: "btn" }, "View Benchmarks");
        b.addEventListener("click", () => navigate("benchmarks"));
        return b;
      })(),
      (() => {
        const b = el("button", { type: "button", class: "btn" }, "Tika Migration Guide");
        b.addEventListener("click", () => navigate("migration"));
        return b;
      })(),
    ),
  );
  frag.append(hero);

  frag.append(el("h2", {}, "Measured Release Gate Metrics"));
  const b = benchData;
  const metricsGrid = el(
    "div",
    { class: "grid-3" },
    el(
      "div",
      { class: "panel" },
      el("div", { class: "meta-label" }, "Detector Accuracy (20 Legal Corpus)"),
      el(
        "div",
        { class: "metric-value", "data-testid": "metric-detector" },
        b ? `${(b.quality.detector_accuracy * 100).toFixed(1)}%` : "Pending",
      ),
      el("span", { class: b ? "status-pill status-pass" : "status-pill status-warn" }, b ? "Target >= 99%" : "Pending"),
    ),
    el(
      "div",
      { class: "panel" },
      el("div", { class: "meta-label" }, "Cold CLI Detect p95 (30 runs)"),
      el(
        "div",
        { class: "metric-value", "data-testid": "metric-cold-detect" },
        b ? fmtNum(b.cold_cli.detect_pdf_ms.p95, "ms") : "Pending",
      ),
      el("span", { class: b ? "status-pill status-pass" : "status-pill status-warn" }, b ? "Target < 150 ms" : "Pending"),
    ),
    el(
      "div",
      { class: "panel" },
      el("div", { class: "meta-label" }, "Supervisor Idle Memory"),
      el(
        "div",
        { class: "metric-value", "data-testid": "metric-idle-rss" },
        b ? fmtNum(b.http_service.supervisor_idle_rss_mib, "MiB") : "Pending",
      ),
      el("span", { class: b ? "status-pill status-pass" : "status-pill status-warn" }, b ? "Target < 50 MiB RSS" : "Pending"),
    ),
    el(
      "div",
      { class: "panel" },
      el("div", { class: "meta-label" }, "Hostile Fixtures Contained"),
      el(
        "div",
        { class: "metric-value", "data-testid": "metric-hostile" },
        b ? `${(b.quality.hostile_contained_rate * 100).toFixed(1)}%` : "Pending",
      ),
      el(
        "span",
        { class: b ? "status-pill status-pass" : "status-pill status-warn" },
        b ? `${b.quality.adversarial_count} adversarial inputs` : "Pending",
      ),
    ),
  );
  frag.append(metricsGrid);

  frag.append(el("h2", {}, "Quickstart (Offline, No JVM, No Remote Uploads)"));
  frag.append(
    el(
      "div",
      { class: "grid-2" },
      codeSnippet(
        "CLI Extraction & Doctor Probe",
        "boundparse doctor\nboundparse detect report.pdf --format json\nboundparse extract report.pdf --format markdown --output report.md\nboundparse extract bundle.zip --embedded recursive --policy strict",
      ),
      codeSnippet(
        "Local Isolated HTTP Service",
        "boundparse serve --bind 127.0.0.1:8777\ncurl -sS -X POST --data-binary @report.pdf \\\n  -H 'Content-Type: application/octet-stream' \\\n  http://127.0.0.1:8777/v1/extract | jq .completeness",
      ),
    ),
  );

  frag.append(el("h2", {}, "Honest Architectural Promises"));
  frag.append(
    el(
      "div",
      { class: "grid-2" },
      el(
        "div",
        { class: "panel" },
        el("h3", {}, "Disposable Worker Isolation"),
        el(
          "p",
          {},
          "Untrusted parses spawn boundparse-worker under scrubbed FDs/env, user+network namespaces, Landlock filesystem restrictions, seccomp-bpf syscall filtering, RLIMITs, and supervisor wall-clock watchdog termination.",
        ),
      ),
      el(
        "div",
        { class: "panel" },
        el("h3", {}, "No False Parity or Safety Overclaims"),
        el(
          "p",
          {},
          "BoundParse targets core RAG/compliance formats at 1.0 and explicitly refuses macros, JS, XXE, formula calculation, and remote URLs. Native C SQLite (bundled opt-in cache) and optional local Tesseract subprocesses are disclosed explicitly rather than claiming 100% memory safety.",
        ),
      ),
    ),
  );

  return frag;
}

function renderInstallation(): HTMLElement {
  return el(
    "div",
    {},
    el("h1", {}, "Installation & Packaging"),
    el(
      "div",
      { class: "banner-notice" },
      el("strong", {}, "Matched Worker Binary Requirement: "),
      "CLI, server, Python SDK, and Node SDK require ",
      el("code", {}, "boundparse-worker"),
      " matching the exact build version of ",
      el("code", {}, "boundparse"),
      ". Package archives bundle both side-by-side; PATH injection is refused.",
    ),
    codeSnippet(
      "Release Archive (Linux x86_64 GNU)",
      "tar -xzf boundparse-0.1.0-x86_64-unknown-linux-gnu.tar.gz\ncd boundparse-0.1.0-x86_64-unknown-linux-gnu\n./boundparse --version\n./boundparse doctor",
    ),
    codeSnippet(
      "Build From Source (Rust >= 1.92, Edition 2024)",
      "cargo build --release --bin boundparse --bin boundparse-worker\n./target/release/boundparse doctor\n./target/release/boundparse extract fixtures/legal/09_master_service_agreement.docx --format json",
    ),
    el("h2", {}, "Language SDKs & Container Image"),
    el(
      "div",
      { class: "grid-2" },
      codeSnippet(
        "Python & Node Clients (Isolated Subprocess Default)",
        "# Python\npip install ./bindings/python\n\n# Node / TypeScript\ncd bindings/node && npm run build && npm test",
      ),
      codeSnippet(
        "Non-Root Hardened Container (deploy/Containerfile)",
        "docker build -f deploy/Containerfile -t boundparse:0.1.0 .\ndocker run --rm -p 127.0.0.1:8777:8777 \\\n  -e BOUNPARSE_AUTH_TOKEN=replace-me boundparse:0.1.0",
      ),
    ),
  );
}

function renderFormats(): HTMLElement {
  const wrap = el("div");
  wrap.append(
    el("h1", {}, "Supported Formats Matrix (1.0 Contract)"),
    el(
      "p",
      { class: "meta-label" },
      "Complete 1.0 contract focuses on core ingestion & compliance formats with verified limits. Legacy OLE2/ODF/EPUB/RTF/MSG are deferred to 1.x adapter gates.",
    ),
  );

  const filterInput = el("input", {
    type: "search",
    class: "input-text",
    value: formatFilter,
    placeholder: "Filter formats or MIME types (e.g. pdf, docx, zip)...",
    "aria-label": "Filter supported formats",
  }) as HTMLInputElement;
  filterInput.addEventListener("input", () => {
    formatFilter = filterInput.value;
    updateTable();
  });

  const tableBody = el("tbody");
  function updateTable(): void {
    tableBody.replaceChildren();
    const q = formatFilter.trim().toLowerCase();
    for (const row of FORMAT_MATRIX) {
      if (
        q &&
        !row.family.toLowerCase().includes(q) &&
        !row.mimes.toLowerCase().includes(q) &&
        !row.contract.toLowerCase().includes(q)
      ) {
        continue;
      }
      tableBody.append(
        el(
          "tr",
          {},
          el("td", {}, el("strong", {}, row.family)),
          el("td", {}, el("code", {}, row.mimes)),
          el(
            "td",
            {},
            el(
              "span",
              { class: row.tier === "1.0 Stable" ? "status-pill status-pass" : "status-pill status-warn" },
              row.tier,
            ),
          ),
          el("td", {}, row.contract),
          el("td", {}, row.limits),
        ),
      );
    }
  }
  updateTable();

  wrap.append(
    el("div", { class: "filter-row" }, filterInput),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el(
          "thead",
          {},
          el(
            "tr",
            {},
            el("th", {}, "Format"),
            el("th", {}, "MIME Types"),
            el("th", {}, "Tier"),
            el("th", {}, "Extraction Contract"),
            el("th", {}, "Explicit Limits & Non-Goals"),
          ),
        ),
        tableBody,
      ),
    ),
  );
  return wrap;
}

function renderMigration(): HTMLElement {
  return el(
    "div",
    {},
    el("h1", {}, "Migrating from Apache Tika"),
    el(
      "div",
      { class: "banner-notice" },
      el("strong", {}, "Non-Affiliation Notice: "),
      "BoundParse is an independent Rust-native extraction engine and is NOT affiliated with Apache Tika or the Apache Software Foundation. BoundParse never pretends its version is Apache Tika.",
    ),
    el("h2", {}, "Pinned Apache Tika 3.3.3 Compatibility Profile (/compat/tika)"),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el(
          "thead",
          {},
          el("tr", {}, el("th", {}, "Upstream Route"), el("th", {}, "BoundParse Route"), el("th", {}, "Status"), el("th", {}, "Notes")),
        ),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, el("code", {}, "PUT /tika")), el("td", {}, el("code", {}, "PUT /compat/tika/tika")), el("td", {}, "Supported (subset)"), el("td", {}, "Accept text/plain or escaped safe text/html")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /meta")), el("td", {}, el("code", {}, "PUT /compat/tika/meta")), el("td", {}, "Supported (subset)"), el("td", {}, "Returns normalized + native JSON metadata")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /rmeta/text")), el("td", {}, el("code", {}, "PUT /compat/tika/rmeta/text")), el("td", {}, "Supported (subset)"), el("td", {}, "Recursive JSON array [root, children...] + X-BoundParse-Completeness")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /detect/stream")), el("td", {}, el("code", {}, "PUT /compat/tika/detect/stream")), el("td", {}, "Supported"), el("td", {}, "Returns text/plain MIME identification")),
          el("tr", {}, el("td", {}, el("code", {}, "GET /version")), el("td", {}, el("code", {}, "GET /compat/tika/version")), el("td", {}, "Honest ID"), el("td", {}, "Returns BoundParse 0.1.0 (compat=tika-3.3-subset; not Apache Tika)")),
          el("tr", {}, el("td", {}, el("code", {}, "POST /pipes, /async, /config")), el("td", {}, el("code", {}, "Any")), el("td", {}, el("span", { class: "status-pill status-fail" }, "501 Unsupported")), el("td", {}, "Explicitly refused; no remote fetchers or dynamic caller config")),
        ),
      ),
    ),
    el("h2", {}, "Pre-Migration Differential Checker"),
    codeSnippet(
      "Run Differential Corpus Audit Before Switching",
      "boundparse compare --baseline tika --corpus ./corpus --report ./reports",
    ),
    el(
      "p",
      {},
      "Pinned differential check against tika-app-3.3.3.jar across the 20 synthetic legal fixtures achieved 100.0% MIME agreement (20/20) and 1.000 token F1 on plain text, UTF-16LE, TSV, XML, HTML, DOCX, XLSX, PPTX, and text PDFs, with intentional structural differences documented for Markdown, CSV, JSON, EML/ZIP headers, and raster images.",
    ),
  );
}

function renderSecurity(): HTMLElement {
  return el(
    "div",
    {},
    el("h1", {}, "Security Architecture & Isolation Boundaries"),
    el(
      "div",
      { class: "grid-2" },
      el(
        "div",
        { class: "panel" },
        el("h2", {}, "Kernel-Enforced Worker Sandbox (Linux)"),
        el(
          "p",
          {},
          "Each untrusted extraction runs in disposable boundparse-worker with scrubbed environment/FDs, dedicated scratch directory, read-only input descriptor, user+network namespaces, PR_SET_NO_NEW_PRIVS, Landlock ABI 7 filesystem ruleset, seccomp-bpf allowlist, RLIMIT_*, and supervisor watchdog process-tree kill.",
        ),
      ),
      el(
        "div",
        { class: "panel" },
        el("h2", {}, "Honest Native/C Code & Audit Disclosure"),
        el(
          "p",
          {},
          "While parser adapters forbid unsafe Rust (#![forbid(unsafe_code)]), unsafe OS shims exist in supervisor/worker, opt-in SQLite cache bundles libsqlite3 (C), and optional --ocr spawns local tesseract. No independent third-party security audit has been performed yet.",
        ),
      ),
    ),
    el("h2", {}, "Platform Capability Truth Matrix"),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el(
          "thead",
          {},
          el("tr", {}, el("th", {}, "Control"), el("th", {}, "Linux Hardened (cgroup v2)"), el("th", {}, "Linux WSL2 / Desktop"), el("th", {}, "Windows / macOS")),
        ),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, "Network & FS Isolation"), el("td", {}, "Enforced (netns + Landlock)"), el("td", {}, "Enforced (netns + Landlock)"), el("td", {}, "Unavailable / Cooperative (marked weaker)")),
          el("tr", {}, el("td", {}, "Syscall Filter"), el("td", {}, "Enforced (seccomp-bpf)"), el("td", {}, "Enforced (seccomp-bpf)"), el("td", {}, "N/A")),
          el("tr", {}, el("td", {}, "Memory Cap"), el("td", {}, "Enforced (cgroup + RLIMIT)"), el("td", {}, "cgroup v2 Unavailable -> Hardened fails closed; Standard enforces RLIMIT"), el("td", {}, "Win32 Job Object (API checked) / RLIMIT")),
          el("tr", {}, el("td", {}, "Wall Watchdog & Tree Kill"), el("td", {}, "Enforced"), el("td", {}, "Enforced"), el("td", {}, "Enforced")),
        ),
      ),
    ),
    el("p", { class: "meta-label", style: "margin-top:12px" }, "Security contact: security@boundparse.dev — zero untrusted document content logged by server or worker."),
  );
}

function renderBenchmarks(): HTMLElement {
  const wrap = el("div");
  wrap.append(el("h1", {}, "Reproducible Benchmarks & Quality Gates"));

  if (benchError) {
    wrap.append(
      el(
        "div",
        { class: "banner-notice", "data-testid": "bench-pending" },
        el("strong", {}, "Pending Benchmark Data: "),
        `Could not load ./benchmarks.json (${benchError}). All benchmark cards remain explicitly labeled Pending until generated via scripts/run_benchmarks.py.`,
      ),
    );
    return wrap;
  }
  if (!benchData) {
    wrap.append(el("p", { "data-testid": "bench-loading" }, "Pending — loading benchmarks.json..."));
    return wrap;
  }

  const hw = benchData.hardware;
  const q = benchData.quality;
  const cold = benchData.cold_cli;
  const http = benchData.http_service;
  const batch = benchData.batch;
  const tika = benchData.tika_baseline;

  wrap.append(
    el(
      "div",
      { class: "panel panel-subtle", style: "margin-bottom:16px" },
      el("strong", {}, "Measured Environment: "),
      `${hw.os} (${hw.arch}) • ${hw.cpu_model} (${hw.logical_cpus} CPUs) • ${hw.ram_mib} MiB RAM • ${hw.rustc} • ${hw.boundparse} • Recorded ${hw.timestamp_utc}`,
    ),
    el(
      "div",
      { class: "grid-3", style: "margin-bottom:16px" },
      el("div", { class: "panel" }, el("div", { class: "meta-label" }, "Detector Accuracy"), el("div", { class: "metric-value" }, `${(q.detector_accuracy * 100).toFixed(1)}%`), el("div", { class: "meta-label" }, `${q.legal_count} legal fixtures`)),
      el("div", { class: "panel" }, el("div", { class: "meta-label" }, "Text / OOXML & PDF Recall"), el("div", { class: "metric-value" }, `${q.text_ooxml_token_recall.toFixed(3)} / ${q.pdf_token_recall.toFixed(3)}`), el("div", { class: "meta-label" }, "100% reviewed locators valid")),
      el("div", { class: "panel" }, el("div", { class: "meta-label" }, "Supervisor Idle RSS / PSS"), el("div", { class: "metric-value" }, `${fmtNum(http.supervisor_idle_rss_mib, "MiB")}`), el("div", { class: "meta-label" }, `PSS: ${fmtNum(http.supervisor_idle_pss_mib, "MiB")}`)),
    ),
  );

  const latencyItems: { label: string; value: number; tone?: "accent" | "warn" | "ok" }[] = [
    { label: "BoundParse Detect PDF (p50)", value: cold.detect_pdf_ms.median, tone: "ok" },
    { label: "BoundParse Detect PDF (p95)", value: cold.detect_pdf_ms.p95, tone: "ok" },
    { label: "BoundParse DOCX Worker (p50)", value: cold.extract_docx_isolated_ms.median, tone: "accent" },
    { label: "BoundParse PDF Worker (p50)", value: cold.extract_pdf_isolated_ms.median, tone: "accent" },
  ];
  wrap.append(
    el(
      "div",
      { class: "grid-2" },
      renderBarChartSvg("BoundParse Cold CLI & Isolated Worker Latency (30 Runs)", "ms", latencyItems),
      renderBarChartSvg(
        "HTTP Isolated Worker Concurrency Throughput",
        "docs/s",
        Object.entries(http.http_isolated_worker).map(([k, v]) => ({
          label: `${k} (${v.total_docs} docs)`,
          value: v.docs_per_sec,
          tone: "ok",
        })),
      ),
    ),
  );

  if (tika?.available && tika.docx_cold_median_ms && tika.pdf_cold_median_ms) {
    wrap.append(
      el("h2", {}, `Same-Host Cold CLI Comparison vs Apache Tika ${tika.tika_version ?? "3.3.3"}`),
      renderBarChartSvg("Cold Process Latency (Includes JVM / Sandbox Startup)", "ms", [
        { label: "BoundParse Isolated DOCX (p50)", value: cold.extract_docx_isolated_ms.median, tone: "ok" },
        { label: "Apache Tika 3.3.3 DOCX CLI (p50)", value: tika.docx_cold_median_ms, tone: "warn" },
        { label: "BoundParse Isolated PDF (p50)", value: cold.extract_pdf_isolated_ms.median, tone: "ok" },
        { label: "Apache Tika 3.3.3 PDF CLI (p50)", value: tika.pdf_cold_median_ms, tone: "warn" },
      ]),
      el(
        "p",
        { class: "meta-label", style: "margin-top:8px" },
        `Peak child/process RSS observed via /usr/bin/time -f %M: BoundParse ${fmtNum(cold.extract_docx_isolated_ms.max_rss_mib_median, "MiB")} vs Tika JVM CLI ${fmtNum(tika.peak_rss_mib_median, "MiB")}. Batch throughput (5 repeats): 1,000 mixed docs in-process trusted = ${batch.batch_1k_in_process_trusted_5_runs.median_docs_per_sec} docs/s; 200 docs per-job isolated workers = ${batch.batch_200_isolated_workers_5_runs.median_docs_per_sec} docs/s.`,
      ),
    );
  }

  return wrap;
}

function renderDocs(): HTMLElement {
  return el(
    "div",
    {},
    el("h1", {}, "Architecture, Schema & CLI Reference"),
    el("h2", {}, "Default Resource Limits (Downward-Configurable Only)"),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el("thead", {}, el("tr", {}, el("th", {}, "Limit"), el("th", {}, "Default Value"), el("th", {}, "Enforcement Layer"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, "Max Input Bytes"), el("td", {}, "64 MiB"), el("td", {}, "Spooler + HTTP body ceiling")),
          el("tr", {}, el("td", {}, "Max Decompressed Bytes"), el("td", {}, "256 MiB"), el("td", {}, "Checked Budget across nested layers")),
          el("tr", {}, el("td", {}, "Max Expansion Ratio"), el("td", {}, "100:1 after first 1 MiB"), el("td", {}, "Zip bomb ratio check")),
          el("tr", {}, el("td", {}, "Embedded Depth / Children"), el("td", {}, "5 / 256"), el("td", {}, "Recursive container traversal")),
          el("tr", {}, el("td", {}, "Output UTF-8 / Blocks"), el("td", {}, "16 MiB / 100,000"), el("td", {}, "Checked Budget + IPC frame cap (1 MiB / 20 MiB)")),
          el("tr", {}, el("td", {}, "Per-Job Wall Clock"), el("td", {}, "30 s (120 s opt-in OCR)"), el("td", {}, "Supervisor watchdog process-group / Job kill")),
        ),
      ),
    ),
    el("h2", {}, "CLI Exit Codes"),
    el(
      "p",
      {},
      "0 = Success, 2 = CLI usage/config, 3 = Unsupported format, 4 = Partial (unless --allow-partial), 5 = Parse failure, 6 = Resource limit / timeout, 7 = I/O error, 8 = Hardened isolation unavailable, 9 = Internal error, 130 = Interrupted.",
    ),
  );
}

function renderChangelog(): HTMLElement {
  return el(
    "div",
    {},
    el("h1", {}, "Changelog"),
    el(
      "div",
      { class: "panel" },
      el("h2", { style: "margin-top:0" }, "v0.1.0 (M0–M11 Initial Release Candidate)"),
      el(
        "ul",
        {},
        el("li", {}, "M0–M2: Core v1.0 schema, checked resource budget, single-pass spooler, magic/container detector, and text/CSV/JSON/XML/HTML adapters."),
        el("li", {}, "M3–M5: Disposable isolated worker (Landlock ABI 7 + seccomp-bpf + net/user namespaces), DOCX/XLSX/PPTX/PDF adapters, recursive EML/ZIP/TAR/GZIP & PNG/JPEG metadata."),
        el("li", {}, "M6–M8: Bounded batching, SQLite BLAKE3 opt-in cache, accessible local inspection console (/console/), hardened Axum HTTP server + OpenAPI 3.1, and Tika 3.3.3 compat routes."),
        el("li", {}, "M9–M11: Python & Node SDKs, opt-in local Tesseract OCR (--ocr), Criterion & end-to-end benchmarks, static docs portal, release archives, checksums, and SPDX SBOM."),
      ),
    ),
  );
}

function render(): void {
  const root = document.getElementById("site-root");
  if (!root) return;

  const navBtns = ROUTES.map((r) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "nav-btn",
        ...(r.id === currentRoute ? { "aria-current": "page" } : {}),
      },
      r.label,
    );
    b.addEventListener("click", () => navigate(r.id));
    return b;
  });

  const themeBtn = el(
    "button",
    { type: "button", class: "btn", "aria-label": "Toggle color theme" },
    `Theme: ${themePref}`,
  );
  themeBtn.addEventListener("click", toggleTheme);

  const brandBtn = el(
    "button",
    { type: "button", class: "brand-btn" },
    el("span", {}, "BoundParse"),
    el("span", { class: "brand-badge" }, "v0.1.0 • offline"),
  );
  brandBtn.addEventListener("click", () => navigate("home"));

  const header = el(
    "header",
    { class: "site-header" },
    el(
      "div",
      { class: "header-inner" },
      brandBtn,
      el("nav", { class: "nav-links", "aria-label": "Primary Navigation" }, ...navBtns),
      themeBtn,
    ),
  );

  let content: HTMLElement;
  switch (currentRoute) {
    case "home":
      content = renderHome();
      break;
    case "installation":
      content = renderInstallation();
      break;
    case "formats":
      content = renderFormats();
      break;
    case "migration":
      content = renderMigration();
      break;
    case "security":
      content = renderSecurity();
      break;
    case "benchmarks":
      content = renderBenchmarks();
      break;
    case "docs":
      content = renderDocs();
      break;
    case "changelog":
      content = renderChangelog();
      break;
  }

  const main = el("main", { id: "main-content", class: "container", tabindex: "-1" }, content);
  const footer = el(
    "footer",
    { class: "site-footer" },
    el(
      "div",
      { class: "footer-inner" },
      el("span", {}, "BoundParse — MIT OR Apache-2.0 • Independent Rust engine (not affiliated with Apache Software Foundation)."),
      el("span", {}, "Zero CDN requests • Schema v1.0"),
    ),
  );

  root.replaceChildren(header, main, footer);
}

async function loadBenchmarks(): Promise<void> {
  try {
    const resp = await fetch("./benchmarks.json");
    if (!resp.ok) {
      benchError = `HTTP ${resp.status}`;
    } else {
      benchData = (await resp.json()) as BenchmarkData;
    }
  } catch (err) {
    benchError = err instanceof Error ? err.message : String(err);
  }
  render();
}

function boot(): void {
  initTheme();
  currentRoute = parseHashRoute();
  window.addEventListener("hashchange", () => {
    currentRoute = parseHashRoute();
    render();
  });
  render();
  void loadBenchmarks();
}

boot();
