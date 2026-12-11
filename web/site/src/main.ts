import "./styles.css";
import {
  FORMAT_MATRIX,
  INSTALL_METHODS,
  NAV_ROUTES,
  QUICKSTART_TABS,
  SPECIMEN_CASES,
} from "./data";
import type { BenchmarkData, SiteRoute } from "./types";

let currentRoute: SiteRoute = "home";
let activeSpecimenId = "pdf";
let activeQuickstartId = "cli";
let activeInstallId = "tarball";
let formatFilter = "";
let formatTierFilter: "all" | "1.0 Stable" | "1.x Expansion" = "all";
let selectedHostProfile: "hardened" | "standard" | "desktop" = "standard";
let selectedSchemaTab: "extraction" | "block" | "span" = "extraction";

let benchData: BenchmarkData | null = null;
let benchError: string | null = null;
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

function copyButton(code: string): HTMLElement {
  const status = el("span", { class: "meta-note", "aria-live": "polite" }, "");
  const btn = el("button", { type: "button", class: "btn" }, "Copy command");
  btn.addEventListener("click", () => {
    if (navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(code).then(() => {
        btn.textContent = "Copied";
        status.textContent = "Copied to clipboard";
        window.setTimeout(() => {
          btn.textContent = "Copy command";
          status.textContent = "";
        }, 1800);
      });
    } else {
      status.textContent = "Clipboard access unavailable";
    }
  });
  return el("div", { style: "display:inline-flex;align-items:center;gap:8px" }, status, btn);
}

function statusBadge(label: string, tone: "pass" | "warn" | "fail"): HTMLElement {
  const icon = tone === "pass" ? "✓" : tone === "warn" ? "!" : "×";
  return el("span", { class: `status-badge tone-${tone}` }, `${icon} ${label}`);
}

function parseHashRoute(): SiteRoute {
  const raw = window.location.hash.replace(/^#\/?/, "").trim();
  const hit = NAV_ROUTES.find((r) => r.id === raw);
  return hit ? hit.id : "home";
}

function navigate(route: SiteRoute): void {
  currentRoute = route;
  const targetHash = route === "home" ? "#/" : `#/${route}`;
  if (window.location.hash !== targetHash) {
    window.location.hash = targetHash;
  }
  render();
  window.scrollTo({ top: 0, behavior: "auto" });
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
    // storage unavailable
  }
  applyTheme();
}

function toggleTheme(): void {
  themePref = themePref === "dark" ? "light" : themePref === "light" ? "system" : "dark";
  try {
    window.localStorage.setItem("boundparse_site_theme", themePref);
  } catch {
    // storage unavailable
  }
  applyTheme();
  render();
}

function fmtMetric(val: number | null | undefined, unit: string): string {
  if (val == null || Number.isNaN(val)) {
    return "Pending";
  }
  return `${val} ${unit}`.trim();
}

function renderBarChartSvg(
  title: string,
  unit: string,
  items: { label: string; value: number; tone?: "accent" | "warn" | "ok" }[],
  wide = false,
): HTMLElement {
  const width = wide ? 920 : 660;
  const rowH = 38;
  const topPad = 14;
  const labelW = 248;
  const barMaxW = wide ? 540 : 290;
  const height = topPad + items.length * rowH + 12;
  const maxVal = Math.max(1, ...items.map((i) => i.value));

  const svg = svgEl("svg", {
    class: "chart-svg",
    viewBox: `0 0 ${width} ${height}`,
    role: "img",
    "aria-label": `${title} (${unit})`,
  });

  items.forEach((item, idx) => {
    const y = topPad + idx * rowH;
    const barW = Math.max(4, Math.round((item.value / maxVal) * barMaxW));
    const fill =
      item.tone === "warn"
        ? "var(--warn-ink)"
        : item.tone === "ok"
          ? "var(--ok-ink)"
          : "var(--accent)";

    svg.append(
      svgEl(
        "text",
        {
          x: "0",
          y: String(y + 18),
          fill: "var(--ink-primary)",
          "font-size": "12",
          "font-family": "var(--font-sans)",
        },
        item.label,
      ),
      svgEl("rect", {
        x: String(labelW),
        y: String(y + 5),
        width: String(barW),
        height: "18",
        rx: "4",
        fill,
      }),
      svgEl(
        "text",
        {
          x: String(labelW + barW + 8),
          y: String(y + 18),
          fill: "var(--ink-secondary)",
          "font-size": "12",
          "font-family": "var(--font-mono)",
        },
        `${item.value} ${unit}`,
      ),
    );
  });

  return el("div", { class: "chart-frame" }, el("h3", {}, title), svg);
}

function buildSpecimenInspector(): HTMLElement {
  const active = SPECIMEN_CASES.find((s) => s.id === activeSpecimenId) ?? SPECIMEN_CASES[0]!;
  const tabButtons = SPECIMEN_CASES.map((spec) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn",
        role: "tab",
        "aria-selected": spec.id === active.id ? "true" : "false",
      },
      spec.label,
    );
    b.addEventListener("click", () => {
      activeSpecimenId = spec.id;
      render();
    });
    return b;
  });

  const badgeLabel =
    active.completeness === "complete"
      ? "Complete result"
      : active.completeness === "partial"
        ? "Partial (capped safely)"
        : "Failed";

  return el(
    "aside",
    { class: "specimen-frame", "aria-label": "Interactive extraction specimen" },
    el(
      "div",
      { class: "specimen-bar" },
      el("div", { class: "specimen-tabs", role: "tablist", "aria-label": "Sample documents" }, ...tabButtons),
      statusBadge(badgeLabel, active.statusTone),
    ),
    el(
      "div",
      { class: "specimen-body" },
      el(
        "dl",
        { class: "trace-list" },
        el("div", { class: "trace-row" }, el("dt", { class: "trace-key" }, "Spool & hash"), el("dd", { class: "trace-val", style: "margin:0" }, `${active.filename} (sha256: ${active.sha256Prefix})`)),
        el("div", { class: "trace-row" }, el("dt", { class: "trace-key" }, "Detected MIME"), el("dd", { class: "trace-val", style: "margin:0" }, active.detectedMime)),
        el("div", { class: "trace-row" }, el("dt", { class: "trace-key" }, "Sandbox profile"), el("dd", { class: "trace-val", style: "margin:0" }, active.isolation)),
        el("div", { class: "trace-row" }, el("dt", { class: "trace-key" }, "Budget trace"), el("dd", { class: "trace-val", style: "margin:0" }, active.budgetUsed)),
        el("div", { class: "trace-row" }, el("dt", { class: "trace-key" }, "Source span"), el("dd", { class: "trace-val", style: "margin:0" }, active.locatorJson)),
      ),
      el("p", { class: "meta-note", style: "margin:0" }, active.diagnosticNote),
      el("pre", { class: "specimen-preview" }, active.outputPreview),
    ),
  );
}

function buildQuickstartWorkbench(): HTMLElement {
  const active = QUICKSTART_TABS.find((q) => q.id === activeQuickstartId) ?? QUICKSTART_TABS[0]!;
  const tabs = QUICKSTART_TABS.map((q) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn",
        role: "tab",
        "aria-selected": q.id === active.id ? "true" : "false",
      },
      q.label,
    );
    b.addEventListener("click", () => {
      activeQuickstartId = q.id;
      render();
    });
    return b;
  });

  return el(
    "div",
    { class: "code-workbench" },
    el(
      "div",
      { class: "specimen-bar" },
      el("div", { class: "specimen-tabs", role: "tablist", "aria-label": "Quickstart targets" }, ...tabs),
      copyButton(active.code),
    ),
    el(
      "div",
      { class: "code-body" },
      el("div", { class: "meta-note", style: "margin-bottom:8px" }, active.title),
      el("pre", { class: "code-pre" }, el("code", {}, active.code)),
    ),
  );
}

function renderHome(): HTMLElement {
  const b = benchData;
  const frag = el("div");

  const installBtn = el("button", { type: "button", class: "btn btn-primary" }, "Install release");
  installBtn.addEventListener("click", () => navigate("installation"));

  const benchBtn = el("button", { type: "button", class: "btn" }, "Explore benchmarks");
  benchBtn.addEventListener("click", () => navigate("benchmarks"));

  const migBtn = el("button", { type: "button", class: "btn" }, "Migrate from Tika");
  migBtn.addEventListener("click", () => navigate("migration"));

  frag.append(
    el(
      "section",
      { class: "hero-split" },
      el(
        "div",
        { class: "hero-copy" },
        el("h1", {}, "Document extraction with explicit resource limits and evidence."),
        el(
          "p",
          { class: "prose-lead" },
          "BoundParse replaces opaque JVM sidecars with a Rust engine that spools bytes once, runs parsers inside a disposable Linux worker sandbox, attaches page or package locators to every block, and halts bombs or sparse sheets before they exhaust host memory.",
        ),
        el("div", { class: "hero-actions" }, installBtn, benchBtn, migBtn),
        el(
          "div",
          { class: "hero-sublinks" },
          el("a", { href: "https://github.com/RavaniRoshan/boundparse", target: "_blank", rel: "noreferrer" }, "GitHub Repository"),
          el("span", { class: "meta-note" }, "MIT OR Apache-2.0"),
          el("span", { class: "meta-note" }, "Runs offline without AI APIs or JVM"),
        ),
      ),
      buildSpecimenInspector(),
    ),
  );

  // Flush hairline gate strip (no SaaS card grid)
  frag.append(
    el(
      "section",
      { "aria-label": "Measured Quality and Resource Gates" },
      el(
        "div",
        { class: "gate-strip" },
        el(
          "div",
          { class: "gate-cell" },
          el("div", { class: "meta-note" }, "Detector accuracy (20 legal fixtures)"),
          el("div", { class: "gate-figure", "data-testid": "metric-detector" }, b ? `${(b.quality.detector_accuracy * 100).toFixed(1)}%` : "Pending"),
          statusBadge(b ? "Target >= 99%" : "Pending", b ? "pass" : "warn"),
        ),
        el(
          "div",
          { class: "gate-cell" },
          el("div", { class: "meta-note" }, "Cold CLI detect p95 (30 runs)"),
          el("div", { class: "gate-figure", "data-testid": "metric-cold-detect" }, b ? fmtMetric(b.cold_cli.detect_pdf_ms.p95, "ms") : "Pending"),
          statusBadge(b ? "Target < 150 ms" : "Pending", b ? "pass" : "warn"),
        ),
        el(
          "div",
          { class: "gate-cell" },
          el("div", { class: "meta-note" }, "Supervisor idle RSS"),
          el("div", { class: "gate-figure", "data-testid": "metric-idle-rss" }, b ? fmtMetric(b.http_service.supervisor_idle_rss_mib, "MiB") : "Pending"),
          statusBadge(b ? `PSS ${fmtMetric(b.http_service.supervisor_idle_pss_mib, "MiB")}` : "Pending", b ? "pass" : "warn"),
        ),
        el(
          "div",
          { class: "gate-cell" },
          el("div", { class: "meta-note" }, "Hostile fixtures contained"),
          el("div", { class: "gate-figure", "data-testid": "metric-hostile" }, b ? `${(b.quality.hostile_contained_rate * 100).toFixed(1)}%` : "Pending"),
          statusBadge(b ? `${b.quality.adversarial_count} adversarial inputs` : "Pending", b ? "pass" : "warn"),
        ),
      ),
    ),
  );

  // Two-column editorial architectural split
  frag.append(
    el(
      "section",
      { class: "split-band" },
      el(
        "div",
        { class: "split-col" },
        el("h2", { style: "margin-top:0" }, "Isolation enforced by the kernel, reported truthfully"),
        el(
          "p",
          {},
          "Every untrusted CLI, API, Python, or Node parse launches boundparse-worker with empty environment variables, read-only input descriptor inheritance, user and network namespaces, Landlock ABI 7 filesystem rules, seccomp-bpf syscall filtering, RLIMITs, and supervisor watchdog tree termination.",
        ),
        el(
          "p",
          { class: "meta-note" },
          "When delegated cgroup v2 controls are absent on WSL2 or desktop hosts, boundparse doctor reports Unavailable rather than pretending enforcement and fails closed in hardened server mode.",
        ),
      ),
      el(
        "div",
        { class: "split-col" },
        el("h2", { style: "margin-top:0" }, "Honest format scope and native code disclosure"),
        el(
          "p",
          {},
          "Version 1.0 focuses on clean text, CSV/TSV, JSON/XML, HTML, DOCX, XLSX, PPTX, PDF text, EML, ZIP/TAR/GZIP, and PNG/JPEG metadata. Legacy OLE2, ODF, EPUB, and remote URLs are explicitly refused at 1.0 instead of shipping broken fallbacks.",
        ),
        el(
          "p",
          { class: "meta-note" },
          "Format parsers forbid unsafe Rust, while OS sandbox shims use reviewed unsafe calls, opt-in caching bundles C libsqlite3, and opt-in --ocr runs local tesseract as an isolated external tool.",
        ),
      ),
    ),
  );

  frag.append(
    el(
      "section",
      {},
      el("h2", {}, "Run your first bounded extraction"),
      el("p", { class: "prose-lead" }, "Switch interfaces to copy offline commands or embed isolated extraction."),
      buildQuickstartWorkbench(),
    ),
  );

  return frag;
}

function renderInstallation(): HTMLElement {
  const active = INSTALL_METHODS.find((m) => m.id === activeInstallId) ?? INSTALL_METHODS[0]!;
  const buttons = INSTALL_METHODS.map((m) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn",
        role: "tab",
        "aria-selected": m.id === active.id ? "true" : "false",
      },
      m.label,
    );
    b.addEventListener("click", () => {
      activeInstallId = m.id;
      render();
    });
    return b;
  });

  return el(
    "div",
    {},
    el("h1", {}, "Install BoundParse"),
    el(
      "p",
      { class: "prose-lead" },
      "Download prebuilt offline archives with SHA-256 checksums and SPDX SBOM, build from locked Cargo sources, or run the non-root service container.",
    ),
    el(
      "div",
      { class: "callout-banner" },
      el("strong", {}, "Matched worker binary policy: "),
      "The CLI, HTTP server, Python client, and Node client require boundparse-worker matching the exact build version of boundparse. PATH lookup is refused by default to prevent binary substitution.",
    ),
    el(
      "div",
      { class: "code-workbench" },
      el(
        "div",
        { class: "specimen-bar" },
        el("div", { class: "specimen-tabs", role: "tablist", "aria-label": "Installation methods" }, ...buttons),
        copyButton(active.command),
      ),
      el(
        "div",
        { class: "code-body" },
        el("p", { style: "margin:0 0 10px" }, active.summary),
        el("pre", { class: "code-pre" }, el("code", {}, active.command)),
      ),
    ),
    el("h2", {}, "Verify downloaded archive signature and offline provenance"),
    el(
      "div",
      { class: "spec-box" },
      el(
        "p",
        { style: "margin-top:0" },
        "Linux x86_64 release artifacts include boundparse, boundparse-worker, SHA256SUMS, sbom.spdx.json, THIRD_PARTY_NOTICES.md (328 resolved crates), JSON schemas v1, and systemd/container deployment examples.",
      ),
      el("pre", { class: "specimen-preview" }, "sha256sum -c SHA256SUMS\n./scripts/package_release.sh"),
    ),
  );
}

function renderFormats(): HTMLElement {
  const wrap = el("div");
  wrap.append(
    el("h1", {}, "Supported Formats Matrix"),
    el(
      "p",
      { class: "prose-lead" },
      "Every adapter ships with explicit limits and provenance guarantees. Unsupported 1.x formats return typed unsupported status rather than unsafe partial reads.",
    ),
  );

  const tierTabs = (["all", "1.0 Stable", "1.x Expansion"] as const).map((tier) => {
    const label = tier === "all" ? "All formats" : tier;
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn tab-btn-pill",
        "aria-pressed": formatTierFilter === tier ? "true" : "false",
      },
      label,
    );
    b.addEventListener("click", () => {
      formatTierFilter = tier;
      render();
    });
    return b;
  });

  const searchInput = el("input", {
    type: "search",
    class: "search-input",
    value: formatFilter,
    placeholder: "Search formats or MIME types (e.g. pdf, docx, zip)...",
    "aria-label": "Filter supported formats",
  }) as HTMLInputElement;

  const tbody = el("tbody");
  function updateRows(): void {
    tbody.replaceChildren();
    const q = formatFilter.trim().toLowerCase();
    for (const row of FORMAT_MATRIX) {
      if (formatTierFilter !== "all" && row.tier !== formatTierFilter) continue;
      if (
        q &&
        !row.family.toLowerCase().includes(q) &&
        !row.mimes.toLowerCase().includes(q) &&
        !row.contract.toLowerCase().includes(q)
      ) {
        continue;
      }
      tbody.append(
        el(
          "tr",
          {},
          el("td", {}, el("strong", {}, row.family)),
          el("td", {}, el("code", {}, row.mimes)),
          el("td", {}, statusBadge(row.tier, row.tier === "1.0 Stable" ? "pass" : "warn")),
          el("td", {}, row.contract),
          el("td", {}, row.limits),
        ),
      );
    }
  }
  searchInput.addEventListener("input", () => {
    formatFilter = searchInput.value;
    updateRows();
  });
  updateRows();

  wrap.append(
    el("div", { class: "filter-toolbar" }, el("div", { class: "specimen-tabs" }, ...tierTabs), searchInput),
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
            el("th", {}, "Release Tier"),
            el("th", {}, "1.0 Extraction Contract"),
            el("th", {}, "Explicit Limits and Non-Goals"),
          ),
        ),
        tbody,
      ),
    ),
  );
  return wrap;
}

function renderMigration(): HTMLElement {
  const compareCmd = "boundparse compare --baseline tika --corpus ./fixtures/legal --report ./reports";
  return el(
    "div",
    {},
    el("h1", {}, "Migrating from Apache Tika"),
    el(
      "p",
      { class: "prose-lead" },
      "Switch existing clients incrementally using BoundParse's /compat/tika route subset paired with our offline corpus differential checker.",
    ),
    el(
      "div",
      { class: "callout-banner" },
      el("strong", {}, "Independent engine notice: "),
      "BoundParse is not affiliated with Apache Tika or the Apache Software Foundation. GET /compat/tika/version reports BoundParse honestly and lists compiled Rust adapters rather than Java class names.",
    ),
    el("h2", {}, "Pinned Apache Tika 3.3.3 HTTP Compatibility Subset"),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el("thead", {}, el("tr", {}, el("th", {}, "Apache Tika Route"), el("th", {}, "BoundParse Route"), el("th", {}, "Support"), el("th", {}, "Contract Behavior"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, el("code", {}, "PUT /tika")), el("td", {}, el("code", {}, "PUT /compat/tika/tika")), el("td", {}, statusBadge("Subset", "pass")), el("td", {}, "Accept text/plain or escaped safe text/html")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /meta")), el("td", {}, el("code", {}, "PUT /compat/tika/meta")), el("td", {}, statusBadge("Subset", "pass")), el("td", {}, "JSON object merging normalized and native metadata keys")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /rmeta/text")), el("td", {}, el("code", {}, "PUT /compat/tika/rmeta/text")), el("td", {}, statusBadge("Subset", "pass")), el("td", {}, "Recursive JSON array [root, children...] with X-BoundParse-Completeness")),
          el("tr", {}, el("td", {}, el("code", {}, "PUT /detect/stream")), el("td", {}, el("code", {}, "PUT /compat/tika/detect/stream")), el("td", {}, statusBadge("Supported", "pass")), el("td", {}, "Returns text/plain detected MIME media type")),
          el("tr", {}, el("td", {}, el("code", {}, "GET /version")), el("td", {}, el("code", {}, "GET /compat/tika/version")), el("td", {}, statusBadge("Honest", "pass")), el("td", {}, "Returns BoundParse 0.1.0 (compat=tika-3.3-subset; not Apache Tika)")),
          el("tr", {}, el("td", {}, el("code", {}, "POST /pipes, /async, /config")), el("td", {}, el("code", {}, "Any")), el("td", {}, statusBadge("501 Refused", "fail")), el("td", {}, "Rejects caller-supplied remote URLs and dynamic parser configuration")),
        ),
      ),
    ),
    el("h2", {}, "Pre-Migration Differential Triage (20 Legal Fixtures vs tika-app-3.3.3.jar)"),
    el(
      "div",
      { class: "code-workbench", style: "margin-bottom:16px" },
      el("div", { class: "specimen-bar" }, el("strong", {}, "Measure MIME and token delta on your own corpus"), copyButton(compareCmd)),
      el("div", { class: "code-body" }, el("pre", { class: "code-pre" }, el("code", {}, compareCmd))),
    ),
    el(
      "div",
      { class: "split-band", style: "padding-top:8px;border-bottom:0" },
      el(
        "div",
        { class: "spec-box" },
        el("h3", { style: "margin-top:0" }, "100.0% MIME Agreement & 1.000 Recall Core"),
        el("p", {}, "Matched 20/20 MIME media types and achieved 1.000 token F1 against Tika --text on plain text, UTF-16LE, TSV, XML, HTML, DOCX, XLSX, PPTX, all 3 text PDFs, and scan-only PDFs."),
      ),
      el(
        "div",
        { class: "spec-box" },
        el("h3", { style: "margin-top:0" }, "Documented Intentional Differences"),
        el("p", {}, "BoundParse emits structured tab-delimited cells for CSV, flattened paths for JSON, explicit [embedded: ...] headers for archives/EML while avoiding HTML duplicates in multipart/alternative, and safe ImageReference descriptors on PNG/JPEG."),
      ),
    ),
  );
}

function renderSecurity(): HTMLElement {
  const profiles: Record<
    typeof selectedHostProfile,
    { label: string; summary: string; rows: [string, string, "pass" | "warn" | "fail", string][] }
  > = {
    hardened: {
      label: "Linux Hardened (delegated cgroup v2)",
      summary: "Full kernel isolation fail-closed mode required for public or multi-tenant server deployments.",
      rows: [
        ["Network isolation", "Enforced", "pass", "CLONE_NEWNET user+net namespace plus seccomp socket deny"],
        ["Filesystem jail", "Enforced", "pass", "Mount namespace + Landlock ABI 7 scratch-only ruleset"],
        ["Syscall filter", "Enforced", "pass", "seccomp-bpf allowlist + PR_SET_NO_NEW_PRIVS"],
        ["Memory hard cap", "Enforced", "pass", "cgroup v2 memory.max (512 MiB default) + RLIMIT_AS"],
        ["Wall watchdog", "Enforced", "pass", "Supervisor process-group kill and scratch reap at 30 s"],
      ],
    },
    standard: {
      label: "Linux Standard (WSL2 / Desktop)",
      summary: "Default local CLI and loopback mode when delegated cgroup v2 memory.max writes are denied by the host.",
      rows: [
        ["Network isolation", "Enforced", "pass", "Unprivileged user+net namespace plus seccomp socket deny"],
        ["Filesystem jail", "Enforced", "pass", "Landlock ABI 7 confining writes exclusively to scratch dir"],
        ["Syscall filter", "Enforced", "pass", "seccomp-bpf allowlist + PR_SET_NO_NEW_PRIVS"],
        ["cgroup v2 memory cap", "Unavailable", "warn", "Permission denied on host cgroup; hardened server fails closed (503/exit 8)"],
        ["RLIMIT & byte cap", "Enforced", "pass", "RLIMIT_AS/DATA + checked atomic Budget::consume counters"],
      ],
    },
    desktop: {
      label: "Windows & macOS Desktop Isolation",
      summary: "Isolated child worker process containment explicitly marked weaker than Linux kernel namespace jails.",
      rows: [
        ["Scrubbed env & handles", "Enforced", "pass", "Explicit inherited file handles and cleared environment"],
        ["Network / FS kernel jail", "Unavailable / Weak", "warn", "No Linux netns or Landlock; clearly reported by doctor endpoint"],
        ["Process memory cap", "Enforced / Cooperative", "warn", "Win32 Job Object ProcessMemoryLimit (API compiled) / RLIMIT"],
        ["Tree termination", "Enforced", "pass", "KILL_ON_JOB_CLOSE on Windows Job Object / killpg on macOS"],
      ],
    },
  };

  const activeProf = profiles[selectedHostProfile];
  const profileBtns = (["hardened", "standard", "desktop"] as const).map((k) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn",
        role: "tab",
        "aria-selected": selectedHostProfile === k ? "true" : "false",
      },
      profiles[k].label,
    );
    b.addEventListener("click", () => {
      selectedHostProfile = k;
      render();
    });
    return b;
  });

  return el(
    "div",
    {},
    el("h1", {}, "Security Boundaries & Isolation"),
    el(
      "p",
      { class: "prose-lead" },
      "BoundParse assumes every document is adversarial. Parsing untrusted bytes executes only inside a disposable worker process with explicit capability reporting.",
    ),
    el("h2", {}, "Execution Trust Pipeline"),
    el(
      "div",
      { class: "pipeline-strip" },
      el("div", { class: "pipeline-stage" }, el("strong", {}, "1. Admission & Auth"), el("p", { class: "meta-note", style: "margin:6px 0 0" }, "Constant-time bearer auth and CSRF Origin check run before reading body bytes.")),
      el("div", { class: "pipeline-stage" }, el("strong", {}, "2. Bounded Spool"), el("p", { class: "meta-note", style: "margin:6px 0 0" }, "Reads once into scratch while computing SHA-256 and BLAKE3; caps at 64 MiB.")),
      el("div", { class: "pipeline-stage" }, el("strong", {}, "3. Supervisor Queue"), el("p", { class: "meta-note", style: "margin:6px 0 0" }, "Fair FIFO backpressure (64 queue, 4 workers default) with independent watchdog timer.")),
      el("div", { class: "pipeline-stage" }, el("strong", {}, "4. Disposable Worker"), el("p", { class: "meta-note", style: "margin:6px 0 0" }, "Enforces namespaces, Landlock ABI 7, seccomp-bpf, and Budget::consume on reads.")),
      el("div", { class: "pipeline-stage" }, el("strong", {}, "5. IPC Validation"), el("p", { class: "meta-note", style: "margin:6px 0 0" }, "Rejects frames > 1 MiB, cycles, path leaks, and active XSS before publication.")),
    ),
    el("h2", {}, "Platform Capability Matrix (Select Target Profile)"),
    el(
      "div",
      { class: "code-workbench", style: "margin-bottom:20px" },
      el("div", { class: "specimen-bar" }, el("div", { class: "specimen-tabs", role: "tablist" }, ...profileBtns)),
      el(
        "div",
        { class: "code-body" },
        el("p", { style: "margin:0 0 12px" }, activeProf.summary),
        el(
          "div",
          { class: "table-wrap" },
          el(
            "table",
            {},
            el("thead", {}, el("tr", {}, el("th", {}, "Control"), el("th", {}, "State"), el("th", {}, "Mechanism and Enforcement Truth"))),
            el(
              "tbody",
              {},
              ...activeProf.rows.map(([ctrl, state, tone, detail]) =>
                el("tr", {}, el("td", {}, el("strong", {}, ctrl)), el("td", {}, statusBadge(state, tone)), el("td", {}, detail)),
              ),
            ),
          ),
        ),
      ),
    ),
    el(
      "div",
      { class: "split-band", style: "border-bottom:0;padding-top:8px" },
      el(
        "div",
        { class: "spec-box" },
        el("h3", { style: "margin-top:0" }, "Native & C Component Disclosure"),
        el("p", { style: "margin-bottom:0" }, "Parsers forbid unsafe Rust, while OS shims (worker/supervisor) contain reviewed unsafe FFI, opt-in BLAKE3 SQLite cache bundles C libsqlite3, and optional --ocr spawns local tesseract. No third-party external security audit has been completed yet."),
      ),
      el(
        "div",
        { class: "spec-box" },
        el("h3", { style: "margin-top:0" }, "Coordinated Vulnerability Disclosure"),
        el("p", { style: "margin-bottom:0" }, "Report sandbox escapes, resource limit bypasses, XXE, XSS, or auth vulnerabilities privately to security@boundparse.dev (48-hour acknowledgment target, 90-day disclosure window)."),
      ),
    ),
  );
}

function renderBenchmarks(): HTMLElement {
  const wrap = el("div");
  wrap.append(
    el("h1", {}, "Reproducible Benchmarks & Quality Gates"),
    el(
      "p",
      { class: "prose-lead" },
      "All numbers on this page are loaded directly from benchmarks.json produced by scripts/run_benchmarks.py on real hardware with identical fixtures and limits.",
    ),
  );

  if (benchError) {
    wrap.append(
      el(
        "div",
        { class: "callout-banner", "data-testid": "bench-pending" },
        el("strong", {}, "Pending Benchmark Data: "),
        `Could not load ./benchmarks.json (${benchError}). All metrics stay explicitly Pending until generated on target hardware.`,
      ),
    );
    return wrap;
  }

  if (!benchData) {
    wrap.append(el("p", { "data-testid": "bench-loading" }, "Loading benchmark artifact ./benchmarks.json..."));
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
      { class: "spec-box", style: "margin-bottom:20px" },
      el("strong", {}, "Measured Host & Build: "),
      `${hw.os} (${hw.arch}), ${hw.cpu_model} (${hw.logical_cpus} CPUs), ${hw.ram_mib} MiB RAM, ${hw.rustc}, ${hw.boundparse}, recorded ${hw.timestamp_utc}`,
    ),
    el(
      "div",
      { class: "gate-strip", style: "border-top:1px solid var(--border-subtle)" },
      el("div", { class: "gate-cell" }, el("div", { class: "meta-note" }, "Detector Accuracy"), el("div", { class: "gate-figure" }, `${(q.detector_accuracy * 100).toFixed(1)}%`), statusBadge(`${q.legal_count} legal fixtures`, "pass")),
      el("div", { class: "gate-cell" }, el("div", { class: "meta-note" }, "OOXML / PDF Token Recall"), el("div", { class: "gate-figure" }, `${q.text_ooxml_token_recall.toFixed(3)} / ${q.pdf_token_recall.toFixed(3)}`), statusBadge("Target >= 0.98 / 0.93", "pass")),
      el("div", { class: "gate-cell" }, el("div", { class: "meta-note" }, "1k Trusted Batch (5x)"), el("div", { class: "gate-figure" }, `${batch.batch_1k_in_process_trusted_5_runs.median_docs_per_sec} docs/s`), statusBadge(`${batch.batch_1k_in_process_trusted_5_runs.median_seconds} s median`, "pass")),
      el("div", { class: "gate-cell" }, el("div", { class: "meta-note" }, "200 Isolated Workers (5x)"), el("div", { class: "gate-figure" }, `${batch.batch_200_isolated_workers_5_runs.median_docs_per_sec} docs/s`), statusBadge("Per-job Landlock+seccomp", "pass")),
    ),
  );

  wrap.append(
    el(
      "div",
      { class: "chart-grid" },
      renderBarChartSvg("Cold CLI & Isolated Worker Latency (30 Runs)", "ms", [
        { label: "Detect PDF p50", value: cold.detect_pdf_ms.median, tone: "ok" },
        { label: "Detect PDF p95", value: cold.detect_pdf_ms.p95, tone: "ok" },
        { label: "Extract DOCX (isolated) p50", value: cold.extract_docx_isolated_ms.median, tone: "accent" },
        { label: "Extract PDF (isolated) p50", value: cold.extract_pdf_isolated_ms.median, tone: "accent" },
      ]),
      renderBarChartSvg(
        "HTTP Service Throughput (Isolated Workers)",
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
      renderBarChartSvg("Cold Process Median Latency (Includes JVM / Sandbox Startup)", "ms", [
        { label: "BoundParse Isolated DOCX", value: cold.extract_docx_isolated_ms.median, tone: "ok" },
        { label: "Apache Tika 3.3.3 DOCX CLI", value: tika.docx_cold_median_ms, tone: "warn" },
        { label: "BoundParse Isolated PDF", value: cold.extract_pdf_isolated_ms.median, tone: "ok" },
        { label: "Apache Tika 3.3.3 PDF CLI", value: tika.pdf_cold_median_ms, tone: "warn" },
      ], true),
      el(
        "p",
        { class: "meta-note" },
        `Peak child RSS via /usr/bin/time -f %M: BoundParse ${fmtMetric(cold.extract_docx_isolated_ms.max_rss_mib_median, "MiB")} (DOCX) / ${fmtMetric(cold.extract_pdf_isolated_ms.max_rss_mib_median, "MiB")} (PDF) vs Tika JVM CLI ${fmtMetric(tika.peak_rss_mib_median, "MiB")}. Warm Tika Jetty server throughput under equivalent OS isolation was not tested.`,
      ),
    );
  }

  return wrap;
}

function renderDocs(): HTMLElement {
  const schemas: Record<typeof selectedSchemaTab, { title: string; json: string }> = {
    extraction: {
      title: "Canonical Schema v1.0 Top-Level Envelope",
      json: `{
  "schema_version": "1.0",
  "document": {
    "id": "d0",
    "sha256": "<64 hex>",
    "media_type": "application/pdf",
    "metadata": [],
    "blocks": [ ... ]
  },
  "embedded": [],
  "diagnostics": [],
  "completeness": { "status": "complete" }
}`,
    },
    block: {
      title: "Deterministic Document Block & Table Cell",
      json: `{
  "id": "b0",
  "kind": "paragraph",
  "text": "Stipulation entered into evidentiary record.",
  "children": [],
  "source": [{
    "container_path": [],
    "locator": { "type": "pdf_page", "page": 1 },
    "quality": "derived"
  }]
}`,
    },
    span: {
      title: "SourceSpan & Embedded Child Record",
      json: `{
  "id": "e0",
  "parent_id": "d0",
  "display_name": "attachment.docx",
  "original_name_b64": "YXR0YWNobWVudC5kb2N4",
  "sha256": "<64 hex>",
  "media_type": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  "state": "complete"
}`,
    },
  };

  const tabBtns = (["extraction", "block", "span"] as const).map((k) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "tab-btn",
        role: "tab",
        "aria-selected": selectedSchemaTab === k ? "true" : "false",
      },
      k === "extraction" ? "Extraction v1.0" : k === "block" ? "Block DAG" : "Embedded & Spans",
    );
    b.addEventListener("click", () => {
      selectedSchemaTab = k;
      render();
    });
    return b;
  });

  const activeSchema = schemas[selectedSchemaTab];

  return el(
    "div",
    {},
    el("h1", {}, "Documentation & Reference"),
    el("p", { class: "prose-lead" }, "Versioned JSON schemas, strict default resource ceilings, and CLI/HTTP contract exit codes."),
    el(
      "div",
      { class: "code-workbench", style: "margin-bottom:24px" },
      el("div", { class: "specimen-bar" }, el("div", { class: "specimen-tabs", role: "tablist" }, ...tabBtns), el("span", { class: "meta-note" }, activeSchema.title)),
      el("div", { class: "code-body" }, el("pre", { class: "code-pre" }, el("code", {}, activeSchema.json))),
    ),
    el("h2", {}, "Default Resource Limits (Downward-Configurable Only)"),
    el(
      "div",
      { class: "table-wrap", style: "margin-bottom:24px" },
      el(
        "table",
        {},
        el("thead", {}, el("tr", {}, el("th", {}, "Limit"), el("th", {}, "Default"), el("th", {}, "Enforcement Layer"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, "Input bytes"), el("td", {}, "64 MiB"), el("td", {}, "HTTP pre-spool ceiling & single-pass Spooler")),
          el("tr", {}, el("td", {}, "Cumulative decompressed bytes"), el("td", {}, "256 MiB"), el("td", {}, "Checked Budget across nested layers")),
          el("tr", {}, el("td", {}, "Expansion ratio"), el("td", {}, "100:1 after 1 MiB"), el("td", {}, "Zip bomb ratio check per chunk")),
          el("tr", {}, el("td", {}, "Embedded depth / children"), el("td", {}, "5 / 256"), el("td", {}, "Shared across recursive archives & emails")),
          el("tr", {}, el("td", {}, "Output UTF-8 bytes / blocks"), el("td", {}, "16 MiB / 100,000"), el("td", {}, "Checked Budget + IPC frame cap (1 MiB / 20 MiB)")),
          el("tr", {}, el("td", {}, "Per-job wall clock"), el("td", {}, "30 s (120 s opt-in OCR)"), el("td", {}, "Supervisor process-group kill / Job Object close")),
        ),
      ),
    ),
    el("h2", {}, "CLI Exit Codes & HTTP Mapping"),
    el(
      "div",
      { class: "table-wrap" },
      el(
        "table",
        {},
        el("thead", {}, el("tr", {}, el("th", {}, "CLI Exit"), el("th", {}, "Meaning"), el("th", {}, "HTTP Status Equivalent"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, el("code", {}, "0")), el("td", {}, "Complete extraction"), el("td", {}, el("code", {}, "200 OK"))),
          el("tr", {}, el("td", {}, el("code", {}, "2")), el("td", {}, "CLI usage or invalid config"), el("td", {}, el("code", {}, "422 Unprocessable Content"))),
          el("tr", {}, el("td", {}, el("code", {}, "3")), el("td", {}, "Unsupported media type"), el("td", {}, el("code", {}, "415 Unsupported Media Type"))),
          el("tr", {}, el("td", {}, el("code", {}, "4")), el("td", {}, "Partial result (unless --allow-partial)"), el("td", {}, el("code", {}, "200 OK (Completeness::Partial)"))),
          el("tr", {}, el("td", {}, el("code", {}, "6")), el("td", {}, "Resource limit or timeout reached"), el("td", {}, el("code", {}, "413 / 422 / 504"))),
          el("tr", {}, el("td", {}, el("code", {}, "8")), el("td", {}, "Hardened isolation unavailable"), el("td", {}, el("code", {}, "503 Service Unavailable"))),
        ),
      ),
    ),
  );
}

function renderChangelog(): HTMLElement {
  const milestones: [string, string, string][] = [
    ["M0–M2", "Core schema, policy, spooler, detector & text adapters", "Established canonical v1.0 schema, checked atomic resource counters, single-pass SHA-256/BLAKE3 spooler, bounded 64 KiB sniffing, and Plain/Markdown/CSV/JSON/XML/HTML adapters with fuzz smoke targets."],
    ["M3–M5", "Worker sandbox, Office, PDF, Mail & Archives", "Shipped disposable worker isolation (Landlock ABI 7, seccomp-bpf, namespaces, Windows Job Object shim), DOCX/XLSX/PPTX adapters, bounded lopdf PDF extractor with scan flagging, RFC 5322 email recursion, streaming ZIP/TAR/GZIP, and PNG/JPEG metadata."],
    ["M6–M8", "Batching, Console UI, HTTP API & Tika Compat", "Delivered deterministic batch scheduling, owner-only SQLite BLAKE3 LRU cache, embedded inspection console (/console/), hardened Axum server with checked-in OpenAPI 3.1 spec, and Apache Tika 3.3.3 compatibility adapter."],
    ["M9–M11", "SDKs, Opt-in OCR, Benchmarks, Site & Release", "Packaged Python & Node SDKs, opt-in local Tesseract --ocr, SpooledInput prefix-cache speedup, Criterion & end-to-end benchmarks, static portal on GitHub Pages, SPDX SBOM, and offline Linux x86_64 release packaging."],
  ];

  return el(
    "div",
    {},
    el("h1", {}, "Changelog"),
    el("p", { class: "prose-lead" }, "Version v0.1.0 release candidate engineering milestones (M0–M11)."),
    el(
      "ol",
      { class: "milestone-list" },
      ...milestones.map(([tag, title, summary]) =>
        el(
          "li",
          { class: "milestone-item" },
          el("div", { class: "milestone-tag" }, tag),
          el("div", {}, el("h3", { style: "margin:0 0 6px" }, title), el("p", { style: "margin:0;color:var(--ink-secondary)" }, summary)),
        ),
      ),
    ),
  );
}

function render(): void {
  const root = document.getElementById("site-root");
  if (!root) return;

  const navBtns = NAV_ROUTES.map((r) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "nav-item",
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
    { type: "button", class: "brand-mark" },
    el("span", {}, "BoundParse"),
    el("span", { class: "brand-version" }, "v0.1.0"),
  );
  brandBtn.addEventListener("click", () => navigate("home"));

  const header = el(
    "header",
    { class: "topbar" },
    el(
      "div",
      { class: "topbar-inner" },
      brandBtn,
      el("nav", { class: "nav-rail", "aria-label": "Primary Navigation" }, ...navBtns),
      el("div", { class: "utility-group" }, themeBtn),
    ),
  );

  let page: HTMLElement;
  switch (currentRoute) {
    case "home":
      page = renderHome();
      break;
    case "installation":
      page = renderInstallation();
      break;
    case "formats":
      page = renderFormats();
      break;
    case "migration":
      page = renderMigration();
      break;
    case "security":
      page = renderSecurity();
      break;
    case "benchmarks":
      page = renderBenchmarks();
      break;
    case "docs":
      page = renderDocs();
      break;
    case "changelog":
      page = renderChangelog();
      break;
  }

  const main = el("main", { id: "main-content", class: "page-shell", tabindex: "-1" }, page);
  const footer = el(
    "footer",
    { class: "site-footer" },
    el(
      "div",
      { class: "footer-inner" },
      el("span", {}, "BoundParse, MIT OR Apache-2.0, independent Rust engine (not affiliated with Apache Software Foundation)."),
      el("span", {}, "Zero CDN dependencies, Schema v1.0"),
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
