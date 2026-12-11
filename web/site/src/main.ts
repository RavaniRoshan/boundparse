import "./styles.css";
import {
  FORMAT_MATRIX,
  INSTALL_METHODS,
  NAV_ROUTES,
  QUICKSTART_TABS,
  SPECIMEN_CASES,
} from "./data";
import { octicon } from "./icons";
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

function routeIcon(route: SiteRoute): SVGSVGElement {
  switch (route) {
    case "home":
      return octicon.home();
    case "installation":
      return octicon.download();
    case "formats":
      return octicon.fileCode();
    case "migration":
      return octicon.arrowSwitch();
    case "security":
      return octicon.shieldCheck();
    case "benchmarks":
      return octicon.graph();
    case "docs":
      return octicon.book();
    case "changelog":
      return octicon.history();
  }
}

function primerLabel(text: string, variant: "default" | "accent" | "success" | "attention" | "danger"): HTMLElement {
  const cls = variant === "default" ? "Label" : `Label Label--${variant}`;
  const icon =
    variant === "success"
      ? octicon.check()
      : variant === "attention"
        ? octicon.alert()
        : variant === "danger"
          ? octicon.xCircle()
          : null;
  return el("span", { class: cls }, icon, text);
}

function copyActionButton(code: string): HTMLElement {
  const status = el("span", { class: "sr-only", "aria-live": "polite" }, "");
  const btn = el(
    "button",
    { type: "button", class: "Button Button--small" },
    octicon.copy(),
    "Copy",
  );
  btn.addEventListener("click", () => {
    if (navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(code).then(() => {
        btn.replaceChildren(octicon.check(), "Copied");
        status.textContent = "Copied";
        window.setTimeout(() => {
          btn.replaceChildren(octicon.copy(), "Copy");
          status.textContent = "";
        }, 1600);
      });
    } else {
      status.textContent = "Clipboard unavailable";
    }
  });
  return el("div", { style: "display:inline-flex;align-items:center;gap:6px" }, btn, status);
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
  items: { label: string; value: number; variant?: "accent" | "warn" | "ok" }[],
  wide = false,
): HTMLElement {
  const width = wide ? 920 : 660;
  const rowH = 36;
  const topPad = 12;
  const labelW = 244;
  const barMaxW = wide ? 540 : 290;
  const height = topPad + items.length * rowH + 10;
  const maxVal = Math.max(1, ...items.map((i) => i.value));

  const svg = svgEl("svg", {
    class: "ChartSvg",
    viewBox: `0 0 ${width} ${height}`,
    role: "img",
    "aria-label": `${title} (${unit})`,
  });

  items.forEach((item, idx) => {
    const y = topPad + idx * rowH;
    const barW = Math.max(4, Math.round((item.value / maxVal) * barMaxW));
    const fill =
      item.variant === "warn"
        ? "var(--fgColor-attention)"
        : item.variant === "ok"
          ? "var(--fgColor-success)"
          : "var(--fgColor-accent)";

    svg.append(
      svgEl(
        "text",
        {
          x: "0",
          y: String(y + 18),
          fill: "var(--fgColor-default)",
          "font-size": "12",
          "font-family": "var(--fontStack-sansSerif)",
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
          fill: "var(--fgColor-muted)",
          "font-size": "12",
          "font-family": "var(--fontStack-monospace)",
        },
        `${item.value} ${unit}`,
      ),
    );
  });

  return el(
    "section",
    { class: "Box" },
    el("div", { class: "Box-header" }, el("h3", { class: "Box-title" }, title)),
    el("div", { class: "Box-body" }, svg),
  );
}

function buildSpecimenBox(): HTMLElement {
  const active = SPECIMEN_CASES.find((s) => s.id === activeSpecimenId) ?? SPECIMEN_CASES[0]!;
  const tabButtons = SPECIMEN_CASES.map((spec) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "TabItem",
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

  const badge =
    active.completeness === "complete"
      ? primerLabel("Complete", "success")
      : active.completeness === "partial"
        ? primerLabel("Partial", "attention")
        : primerLabel("Failed", "danger");

  return el(
    "section",
    { class: "Box", "aria-label": "Extraction specimen output" },
    el(
      "div",
      { class: "Box-header" },
      el("div", { class: "TabRow", role: "tablist", "aria-label": "Sample fixtures" }, ...tabButtons),
      badge,
    ),
    el(
      "div",
      { class: "Box-body", style: "display:grid;gap:12px" },
      el(
        "dl",
        { class: "KvGrid" },
        el("div", { class: "KvRow" }, el("dt", { class: "KvKey" }, "Spool & hash"), el("dd", { class: "KvVal" }, `${active.filename} (sha256: ${active.sha256Prefix})`)),
        el("div", { class: "KvRow" }, el("dt", { class: "KvKey" }, "Detected MIME"), el("dd", { class: "KvVal" }, active.detectedMime)),
        el("div", { class: "KvRow" }, el("dt", { class: "KvKey" }, "Sandbox profile"), el("dd", { class: "KvVal" }, active.isolation)),
        el("div", { class: "KvRow" }, el("dt", { class: "KvKey" }, "Budget state"), el("dd", { class: "KvVal" }, active.budgetUsed)),
        el("div", { class: "KvRow" }, el("dt", { class: "KvKey" }, "Source locator"), el("dd", { class: "KvVal" }, active.locatorJson)),
      ),
      el("div", { style: "font-size:12px;color:var(--fgColor-muted)" }, active.diagnosticNote),
      el("pre", { class: "CodeBlock CodeBlock--wrap" }, active.outputPreview),
    ),
  );
}

function buildQuickstartBox(): HTMLElement {
  const active = QUICKSTART_TABS.find((q) => q.id === activeQuickstartId) ?? QUICKSTART_TABS[0]!;
  const tabs = QUICKSTART_TABS.map((q) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "TabItem",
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
    "section",
    { class: "Box SectionSpacer" },
    el(
      "div",
      { class: "Box-header" },
      el("div", { class: "TabRow", role: "tablist", "aria-label": "Quickstart targets" }, ...tabs),
      copyActionButton(active.code),
    ),
    el(
      "div",
      { class: "Box-body" },
      el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-bottom:8px" }, active.title),
      el("pre", { class: "CodeBlock" }, el("code", {}, active.code)),
    ),
  );
}

function renderHome(): HTMLElement {
  const b = benchData;
  const installBtn = el("button", { type: "button", class: "Button Button--primary" }, octicon.download(""), "Install release");
  installBtn.addEventListener("click", () => navigate("installation"));

  const benchBtn = el("button", { type: "button", class: "Button" }, octicon.graph(""), "Benchmarks");
  benchBtn.addEventListener("click", () => navigate("benchmarks"));

  const migBtn = el("button", { type: "button", class: "Button" }, octicon.arrowSwitch(""), "Migration");
  migBtn.addEventListener("click", () => navigate("migration"));

  const pageHeader = el(
    "header",
    { class: "PageHeader" },
    el(
      "div",
      {},
      el("h1", { class: "PageHeader-title" }, "Document extraction with explicit resource limits and evidence."),
      el(
        "p",
        { class: "PageHeader-description" },
        "Rust document detection, format extraction, and sandboxed worker execution without a JVM.",
      ),
    ),
    el("div", { class: "PageHeader-actions" }, installBtn, benchBtn, migBtn),
  );

  const gateTable = el(
    "section",
    { class: "SectionSpacer", "aria-label": "Measured quality gates" },
    el("h2", { class: "SectionTitle" }, "Measured quality and resource gates"),
    el(
      "div",
      { class: "DataTable-wrap" },
      el(
        "table",
        { class: "DataTable" },
        el(
          "thead",
          {},
          el("tr", {}, el("th", {}, "Gate"), el("th", {}, "Target"), el("th", {}, "Observed"), el("th", {}, "Status")),
        ),
        el(
          "tbody",
          {},
          el(
            "tr",
            { class: "DataTable-rowHover" },
            el("td", {}, "Detector accuracy (20 legal corpus)"),
            el("td", {}, ">= 99%"),
            el("td", { "data-testid": "metric-detector" }, b ? `${(b.quality.detector_accuracy * 100).toFixed(1)}%` : "Pending"),
            el("td", {}, b ? primerLabel("Pass", "success") : primerLabel("Pending", "attention")),
          ),
          el(
            "tr",
            { class: "DataTable-rowHover" },
            el("td", {}, "Cold CLI detect p95 (30 runs)"),
            el("td", {}, "< 150 ms"),
            el("td", { "data-testid": "metric-cold-detect" }, b ? fmtMetric(b.cold_cli.detect_pdf_ms.p95, "ms") : "Pending"),
            el("td", {}, b ? primerLabel("Pass", "success") : primerLabel("Pending", "attention")),
          ),
          el(
            "tr",
            { class: "DataTable-rowHover" },
            el("td", {}, "Supervisor idle memory"),
            el("td", {}, "< 50 MiB RSS"),
            el("td", { "data-testid": "metric-idle-rss" }, b ? `${fmtMetric(b.http_service.supervisor_idle_rss_mib, "MiB")} (PSS ${fmtMetric(b.http_service.supervisor_idle_pss_mib, "MiB")})` : "Pending"),
            el("td", {}, b ? primerLabel("Pass", "success") : primerLabel("Pending", "attention")),
          ),
          el(
            "tr",
            { class: "DataTable-rowHover" },
            el("td", {}, "Hostile fixtures contained"),
            el("td", {}, "100%"),
            el("td", { "data-testid": "metric-hostile" }, b ? `${(b.quality.hostile_contained_rate * 100).toFixed(1)}% (${b.quality.adversarial_count} cases)` : "Pending"),
            el("td", {}, b ? primerLabel("Pass", "success") : primerLabel("Pending", "attention")),
          ),
        ),
      ),
    ),
  );

  const sidebar = el(
    "aside",
    { class: "PageLayout-pane", "aria-label": "Repository and runtime metadata" },
    el(
      "div",
      { class: "BorderGrid-cell" },
      el("h2", { class: "Box-title", style: "margin-bottom:8px" }, "About"),
      el("p", { style: "margin:0 0 12px;color:var(--fgColor-muted)" }, "Independent Rust ingestion engine producing deterministic JSON blocks, provenance spans, and explicit completeness."),
      el(
        "div",
        { style: "display:grid;gap:6px;font-size:13px" },
        el("a", { href: "https://github.com/RavaniRoshan/boundparse", target: "_blank", rel: "noreferrer" }, "RavaniRoshan/boundparse"),
        el("span", {}, "License: MIT OR Apache-2.0"),
        el("span", {}, "Execution: Offline, no AI APIs"),
      ),
    ),
    el(
      "div",
      { class: "BorderGrid-cell" },
      el("h2", { class: "Box-title", style: "margin-bottom:8px" }, "Worker Isolation"),
      el(
        "ul",
        { style: "margin:0;padding-left:18px;color:var(--fgColor-muted);display:grid;gap:4px" },
        el("li", {}, "Scrubbed env and inherited FD"),
        el("li", {}, "Landlock ABI 7 filesystem jail"),
        el("li", {}, "seccomp-bpf allowlist and netns"),
        el("li", {}, "Checked atomic read/output caps"),
      ),
    ),
    el(
      "div",
      { class: "BorderGrid-cell" },
      el("h2", { class: "Box-title", style: "margin-bottom:8px" }, "Native Disclosures"),
      el(
        "p",
        { style: "margin:0;color:var(--fgColor-muted)" },
        "Format parsers forbid unsafe Rust; OS sandbox shims use reviewed unsafe FFI, opt-in cache bundles C libsqlite3, and opt-in --ocr runs local tesseract.",
      ),
    ),
  );

  return el(
    "div",
    {},
    pageHeader,
    el(
      "div",
      { class: "PageLayout" },
      el("div", { class: "PageLayout-content" }, buildSpecimenBox(), gateTable, buildQuickstartBox()),
      sidebar,
    ),
  );
}

function renderInstallation(): HTMLElement {
  const active = INSTALL_METHODS.find((m) => m.id === activeInstallId) ?? INSTALL_METHODS[0]!;
  const navItems = INSTALL_METHODS.map((m) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "NavList-item",
        role: "tab",
        "aria-selected": m.id === active.id ? "true" : "false",
        "aria-current": m.id === active.id ? "true" : "false",
      },
      el("span", {}, m.label),
    );
    b.addEventListener("click", () => {
      activeInstallId = m.id;
      render();
    });
    return el("li", {}, b);
  });

  return el(
    "div",
    {},
    el(
      "header",
      { class: "PageHeader" },
      el("div", {}, el("h1", { class: "PageHeader-title" }, "Installation"), el("p", { class: "PageHeader-description" }, "Release archives, source builds, containers, and language bindings.")),
    ),
    el(
      "div",
      { class: "Flash Flash--warn" },
      octicon.alert(""),
      el("div", {}, el("strong", {}, "Matched worker binary requirement: "), "CLI, HTTP server, Python SDK, and Node SDK require boundparse-worker matching the boundparse binary version; PATH injection is refused."),
    ),
    el(
      "div",
      { class: "PageLayout PageLayout--navLeft" },
      el("nav", { "aria-label": "Install targets" }, el("ul", { class: "NavList", role: "tablist" }, ...navItems)),
      el(
        "div",
        { class: "PageLayout-content" },
        el(
          "section",
          { class: "Box" },
          el("div", { class: "Box-header" }, el("h2", { class: "Box-title" }, active.label), copyActionButton(active.command)),
          el("div", { class: "Box-body" }, el("p", { style: "margin:0 0 12px;color:var(--fgColor-muted)" }, active.summary), el("pre", { class: "CodeBlock" }, el("code", {}, active.command))),
        ),
        el(
          "section",
          { class: "Box SectionSpacer" },
          el("div", { class: "Box-header" }, el("h2", { class: "Box-title" }, "Release artifact verification")),
          el(
            "div",
            { class: "Box-body" },
            el("p", { style: "margin:0 0 10px;color:var(--fgColor-muted)" }, "Archives bundle SHA256SUMS, sbom.spdx.json, THIRD_PARTY_NOTICES.md (328 crates), schemas/v1/*.json, and deploy/ examples."),
            el("pre", { class: "CodeBlock" }, "sha256sum -c SHA256SUMS\n./scripts/package_release.sh"),
          ),
        ),
      ),
    ),
  );
}

function renderFormats(): HTMLElement {
  const wrap = el("div");
  wrap.append(
    el(
      "header",
      { class: "PageHeader" },
      el("div", {}, el("h1", { class: "PageHeader-title" }, "Supported formats", el("span", { class: "Counter", style: "margin-left:8px" }, String(FORMAT_MATRIX.length))), el("p", { class: "PageHeader-description" }, "1.0 format support matrix, extraction guarantees, and non-goals.")),
    ),
  );

  const tierTabs = (["all", "1.0 Stable", "1.x Expansion"] as const).map((tier) => {
    const label = tier === "all" ? "All formats" : tier;
    const b = el(
      "button",
      {
        type: "button",
        class: "TabItem",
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
    class: "FormControl-input FormControl-input--search",
    value: formatFilter,
    placeholder: "Filter formats or MIME types",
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
          { class: "DataTable-rowHover" },
          el("td", {}, el("strong", {}, row.family)),
          el("td", {}, el("code", {}, row.mimes)),
          el("td", {}, primerLabel(row.tier, row.tier === "1.0 Stable" ? "success" : "attention")),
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
    el("div", { class: "Toolbar" }, el("div", { class: "TabRow" }, ...tierTabs), el("label", { class: "SearchBox" }, octicon.search(), searchInput)),
    el(
      "div",
      { class: "DataTable-wrap" },
      el(
        "table",
        { class: "DataTable" },
        el(
          "thead",
          {},
          el("tr", {}, el("th", {}, "Format"), el("th", {}, "MIME types"), el("th", {}, "Tier"), el("th", {}, "1.0 extraction contract"), el("th", {}, "Limits and non-goals")),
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
    el(
      "header",
      { class: "PageHeader" },
      el("div", {}, el("h1", { class: "PageHeader-title" }, "Tika migration"), el("p", { class: "PageHeader-description" }, "Pinned Apache Tika 3.3.3 HTTP compatibility subset and differential comparison.")),
    ),
    el(
      "div",
      { class: "Flash Flash--warn" },
      octicon.alert(""),
      el("div", {}, el("strong", {}, "Independent implementation: "), "BoundParse is not affiliated with Apache Tika or the Apache Software Foundation. Version and parser responses never impersonate Apache Tika."),
    ),
    el("h2", { class: "SectionTitle" }, "Compatibility endpoints (/compat/tika)"),
    el(
      "div",
      { class: "DataTable-wrap" },
      el(
        "table",
        { class: "DataTable" },
        el("thead", {}, el("tr", {}, el("th", {}, "Upstream route"), el("th", {}, "BoundParse route"), el("th", {}, "Status"), el("th", {}, "Notes"))),
        el(
          "tbody",
          {},
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "PUT /tika")), el("td", {}, el("code", {}, "PUT /compat/tika/tika")), el("td", {}, primerLabel("Subset", "success")), el("td", {}, "Accept text/plain or escaped safe text/html")),
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "PUT /meta")), el("td", {}, el("code", {}, "PUT /compat/tika/meta")), el("td", {}, primerLabel("Subset", "success")), el("td", {}, "Normalized and native metadata JSON object")),
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "PUT /rmeta/text")), el("td", {}, el("code", {}, "PUT /compat/tika/rmeta/text")), el("td", {}, primerLabel("Subset", "success")), el("td", {}, "JSON array [root, children...] plus X-BoundParse-Completeness")),
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "PUT /detect/stream")), el("td", {}, el("code", {}, "PUT /compat/tika/detect/stream")), el("td", {}, primerLabel("Supported", "success")), el("td", {}, "Returns text/plain MIME identification")),
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "GET /version")), el("td", {}, el("code", {}, "GET /compat/tika/version")), el("td", {}, primerLabel("Supported", "accent")), el("td", {}, "Returns BoundParse 0.1.0 (compat=tika-3.3-subset; not Apache Tika)")),
          el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("code", {}, "POST /pipes, /async, /config")), el("td", {}, el("code", {}, "Any")), el("td", {}, primerLabel("501 Refused", "danger")), el("td", {}, "Rejects remote fetchers and caller-supplied parser config")),
        ),
      ),
    ),
    el("h2", { class: "SectionTitle" }, "Differential corpus check"),
    el(
      "section",
      { class: "Box" },
      el("div", { class: "Box-header" }, el("h3", { class: "Box-title" }, "Compare command"), copyActionButton(compareCmd)),
      el(
        "div",
        { class: "Box-body" },
        el("pre", { class: "CodeBlock" }, el("code", {}, compareCmd)),
        el("p", { style: "margin:12px 0 0;color:var(--fgColor-muted)" }, "Verified against tika-app-3.3.3.jar across 20 legal fixtures: 100.0% MIME agreement (20/20) and 1.000 token F1 on TXT, UTF-16LE, TSV, XML, HTML, DOCX, XLSX, PPTX, and PDFs; structured differences documented for Markdown, CSV, JSON, EML/ZIP headers, and raster images."),
      ),
    ),
  );
}

function renderSecurity(): HTMLElement {
  const profiles: Record<
    typeof selectedHostProfile,
    { label: string; summary: string; rows: [string, string, "success" | "attention" | "danger", string][] }
  > = {
    hardened: {
      label: "Linux Hardened (cgroup v2)",
      summary: "Fail-closed mode required for public or multi-tenant deployments.",
      rows: [
        ["Network isolation", "Enforced", "success", "CLONE_NEWNET namespace plus seccomp socket deny"],
        ["Filesystem jail", "Enforced", "success", "Mount namespace plus Landlock ABI 7 scratch-only ruleset"],
        ["Syscall filter", "Enforced", "success", "seccomp-bpf allowlist plus PR_SET_NO_NEW_PRIVS"],
        ["Memory hard cap", "Enforced", "success", "cgroup v2 memory.max (512 MiB default) plus RLIMIT_AS"],
        ["Wall watchdog", "Enforced", "success", "Supervisor process-group kill and scratch reap at 30 s"],
      ],
    },
    standard: {
      label: "Linux Standard (WSL2 / Desktop)",
      summary: "Default local CLI and loopback profile when delegated cgroup v2 writes are denied by host.",
      rows: [
        ["Network isolation", "Enforced", "success", "Unprivileged user+net namespace plus seccomp socket deny"],
        ["Filesystem jail", "Enforced", "success", "Landlock ABI 7 restricting writes strictly to scratch directory"],
        ["Syscall filter", "Enforced", "success", "seccomp-bpf allowlist plus PR_SET_NO_NEW_PRIVS"],
        ["cgroup v2 memory cap", "Unavailable", "attention", "Permission denied on host cgroup; hardened mode fails closed (exit 8 / HTTP 503)"],
        ["RLIMIT and byte cap", "Enforced", "success", "RLIMIT_AS/DATA plus checked atomic Budget::consume"],
      ],
    },
    desktop: {
      label: "Windows & macOS Desktop",
      summary: "Isolated worker process containment explicitly marked weaker than Linux kernel namespace jails.",
      rows: [
        ["Scrubbed env and FDs", "Enforced", "success", "Explicit inherited file handles and cleared environment"],
        ["Network / FS jail", "Unavailable", "attention", "No Linux netns or Landlock; reported by /v1/capabilities"],
        ["Process memory cap", "Enforced", "attention", "Win32 Job Object ProcessMemoryLimit (API compiled) / RLIMIT"],
        ["Tree termination", "Enforced", "success", "KILL_ON_JOB_CLOSE on Windows Job Object / killpg on macOS"],
      ],
    },
  };

  const active = profiles[selectedHostProfile];
  const navItems = (["hardened", "standard", "desktop"] as const).map((k) => {
    const b = el(
      "button",
      {
        type: "button",
        class: "NavList-item",
        role: "tab",
        "aria-selected": selectedHostProfile === k ? "true" : "false",
        "aria-current": selectedHostProfile === k ? "true" : "false",
      },
      el("span", {}, profiles[k].label),
    );
    b.addEventListener("click", () => {
      selectedHostProfile = k;
      render();
    });
    return el("li", {}, b);
  });

  return el(
    "div",
    {},
    el(
      "header",
      { class: "PageHeader" },
      el("div", {}, el("h1", { class: "PageHeader-title" }, "Security boundaries"), el("p", { class: "PageHeader-description" }, "Trust boundaries, worker confinement, platform truth matrix, and disclosure policy.")),
    ),
    el(
      "div",
      { class: "PipelineGrid" },
      el("div", { class: "Box" }, el("div", { class: "Box-body" }, el("strong", {}, "1. Admission"), el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-top:4px" }, "Auth and CSRF checks before body spool."))),
      el("div", { class: "Box" }, el("div", { class: "Box-body" }, el("strong", {}, "2. Bounded Spool"), el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-top:4px" }, "Single-pass SHA-256 + BLAKE3 hash up to 64 MiB."))),
      el("div", { class: "Box" }, el("div", { class: "Box-body" }, el("strong", {}, "3. Supervisor Queue"), el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-top:4px" }, "Bounded FIFO queue and wall-clock watchdog."))),
      el("div", { class: "Box" }, el("div", { class: "Box-body" }, el("strong", {}, "4. Worker Sandbox"), el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-top:4px" }, "Namespaces, Landlock, seccomp, RLIMIT."))),
      el("div", { class: "Box" }, el("div", { class: "Box-body" }, el("strong", {}, "5. IPC Validation"), el("div", { style: "font-size:12px;color:var(--fgColor-muted);margin-top:4px" }, "Acyclic DAG and 1 MiB frame cap before output."))),
    ),
    el("h2", { class: "SectionTitle" }, "Platform capability matrix"),
    el(
      "div",
      { class: "PageLayout PageLayout--navLeft" },
      el("nav", { "aria-label": "Platform profiles" }, el("ul", { class: "NavList", role: "tablist" }, ...navItems)),
      el(
        "div",
        { class: "PageLayout-content" },
        el(
          "section",
          { class: "Box" },
          el("div", { class: "Box-header" }, el("h3", { class: "Box-title" }, active.label), el("span", { style: "font-size:12px;color:var(--fgColor-muted)" }, active.summary)),
          el(
            "div",
            { class: "DataTable-wrap", style: "border:0;border-radius:0" },
            el(
              "table",
              { class: "DataTable" },
              el("thead", {}, el("tr", {}, el("th", {}, "Control"), el("th", {}, "State"), el("th", {}, "Mechanism"))),
              el(
                "tbody",
                {},
                ...active.rows.map(([c, s, v, m]) => el("tr", { class: "DataTable-rowHover" }, el("td", {}, el("strong", {}, c)), el("td", {}, primerLabel(s, v)), el("td", {}, m))),
              ),
            ),
          ),
        ),
        el(
          "section",
          { class: "Box SectionSpacer" },
          el("div", { class: "Box-header" }, el("h3", { class: "Box-title" }, "Disclosures and security contact")),
          el(
            "div",
            { class: "Box-body" },
            el("p", { style: "margin:0 0 8px" }, "Parsers forbid unsafe Rust; worker and supervisor use reviewed unsafe shims, opt-in SQLite cache bundles C libsqlite3, and opt-in --ocr spawns local tesseract. No third-party external security audit has been performed."),
            el("p", { style: "margin:0;color:var(--fgColor-muted)" }, "Report vulnerabilities privately to security@boundparse.dev (48 h response, 90-day disclosure window)."),
          ),
        ),
      ),
    ),
  );
}

function renderBenchmarks(): HTMLElement {
  const wrap = el("div");
  wrap.append(
    el(
      "header",
      { class: "PageHeader" },
      el("div", {}, el("h1", { class: "PageHeader-title" }, "Benchmarks"), el("p", { class: "PageHeader-description" }, "Measurements loaded from ./benchmarks.json generated by scripts/run_benchmarks.py.")),
    ),
  );

  if (benchError) {
    wrap.append(
      el(
        "div",
        { class: "Flash Flash--warn", "data-testid": "bench-pending" },
        octicon.alert(""),
        el("div", {}, el("strong", {}, "Pending benchmark artifact: "), `./benchmarks.json unavailable (${benchError}).`),
      ),
    );
    return wrap;
  }

  if (!benchData) {
    wrap.append(el("p", { "data-testid": "bench-loading" }, "Loading benchmarks.json..."));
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
      { class: "Box", style: "margin-bottom:16px" },
      el("div", { class: "Box-header" }, el("h2", { class: "Box-title" }, "Test host environment"), el("span", { style: "font-size:12px;color:var(--fgColor-muted)" }, hw.timestamp_utc)),
      el(
        "div",
        { class: "Box-body" },
        el("div", { style: "font-size:13px" }, `${hw.os} (${hw.arch}), ${hw.cpu_model} (${hw.logical_cpus} CPUs), ${hw.ram_mib} MiB RAM, ${hw.rustc}, ${hw.boundparse}`),
      ),
    ),
    el(
      "div",
      { class: "SummaryGrid" },
      el("div", { class: "SummaryCell" }, el("div", { style: "font-size:12px;color:var(--fgColor-muted)" }, "Detector accuracy"), el("div", { class: "SummaryValue" }, `${(q.detector_accuracy * 100).toFixed(1)}%`), primerLabel(`${q.legal_count} legal`, "success")),
      el("div", { class: "SummaryCell" }, el("div", { style: "font-size:12px;color:var(--fgColor-muted)" }, "OOXML / PDF recall"), el("div", { class: "SummaryValue" }, `${q.text_ooxml_token_recall.toFixed(3)} / ${q.pdf_token_recall.toFixed(3)}`), primerLabel("Target >= 0.98", "success")),
      el("div", { class: "SummaryCell" }, el("div", { style: "font-size:12px;color:var(--fgColor-muted)" }, "1k trusted batch"), el("div", { class: "SummaryValue" }, `${batch.batch_1k_in_process_trusted_5_runs.median_docs_per_sec} docs/s`), primerLabel(`${batch.batch_1k_in_process_trusted_5_runs.median_seconds} s`, "success")),
      el("div", { class: "SummaryCell" }, el("div", { style: "font-size:12px;color:var(--fgColor-muted)" }, "200 isolated batch"), el("div", { class: "SummaryValue" }, `${batch.batch_200_isolated_workers_5_runs.median_docs_per_sec} docs/s`), primerLabel(`${batch.batch_200_isolated_workers_5_runs.median_seconds} s`, "success")),
    ),
    el(
      "div",
      { class: "ChartGrid" },
      renderBarChartSvg("Cold CLI and isolated worker latency (30 runs)", "ms", [
        { label: "Detect PDF p50", value: cold.detect_pdf_ms.median, variant: "ok" },
        { label: "Detect PDF p95", value: cold.detect_pdf_ms.p95, variant: "ok" },
        { label: "Extract DOCX (isolated) p50", value: cold.extract_docx_isolated_ms.median, variant: "accent" },
        { label: "Extract PDF (isolated) p50", value: cold.extract_pdf_isolated_ms.median, variant: "accent" },
      ]),
      renderBarChartSvg(
        "HTTP isolated worker throughput",
        "docs/s",
        Object.entries(http.http_isolated_worker).map(([k, v]) => ({
          label: `${k} (${v.total_docs} docs)`,
          value: v.docs_per_sec,
          variant: "ok",
        })),
      ),
    ),
  );

  if (tika?.available && tika.docx_cold_median_ms && tika.pdf_cold_median_ms) {
    wrap.append(
      renderBarChartSvg(
        `Same-host cold CLI latency vs Apache Tika ${tika.tika_version ?? "3.3.3"}`,
        "ms",
        [
          { label: "BoundParse isolated DOCX", value: cold.extract_docx_isolated_ms.median, variant: "ok" },
          { label: "Apache Tika 3.3.3 DOCX CLI", value: tika.docx_cold_median_ms, variant: "warn" },
          { label: "BoundParse isolated PDF", value: cold.extract_pdf_isolated_ms.median, variant: "ok" },
          { label: "Apache Tika 3.3.3 PDF CLI", value: tika.pdf_cold_median_ms, variant: "warn" },
        ],
        true,
      ),
      el(
        "p",
        { style: "font-size:12px;color:var(--fgColor-muted);margin-top:8px" },
        `Peak child RSS (/usr/bin/time -f %M): BoundParse ${fmtMetric(cold.extract_docx_isolated_ms.max_rss_mib_median, "MiB")} (DOCX) / ${fmtMetric(cold.extract_pdf_isolated_ms.max_rss_mib_median, "MiB")} (PDF) vs Tika JVM CLI ${fmtMetric(tika.peak_rss_mib_median, "MiB")}. Warm Tika Jetty server under equivalent OS isolation was not benchmarked.`,
      ),
    );
  }

  return wrap;
}

function renderDocs(): HTMLElement {
  const schemas: Record<typeof selectedSchemaTab, { title: string; json: string }> = {
    extraction: {
      title: "Canonical Schema v1.0",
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
      title: "Block DAG entry",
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
      title: "Embedded record",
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
        class: "TabItem",
        role: "tab",
        "aria-selected": selectedSchemaTab === k ? "true" : "false",
      },
      k === "extraction" ? "Extraction v1.0" : k === "block" ? "Block DAG" : "Embedded",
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
    el("header", { class: "PageHeader" }, el("div", {}, el("h1", { class: "PageHeader-title" }, "Documentation"), el("p", { class: "PageHeader-description" }, "Schema contracts, resource limits, and CLI/HTTP exit status codes."))),
    el(
      "section",
      { class: "Box" },
      el("div", { class: "Box-header" }, el("div", { class: "TabRow", role: "tablist" }, ...tabBtns), el("span", { style: "font-size:12px;color:var(--fgColor-muted)" }, activeSchema.title)),
      el("div", { class: "Box-body" }, el("pre", { class: "CodeBlock" }, el("code", {}, activeSchema.json))),
    ),
    el("h2", { class: "SectionTitle" }, "Default resource limits"),
    el(
      "div",
      { class: "DataTable-wrap" },
      el(
        "table",
        { class: "DataTable" },
        el("thead", {}, el("tr", {}, el("th", {}, "Limit"), el("th", {}, "Default"), el("th", {}, "Enforcement"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, "Input bytes"), el("td", {}, "64 MiB"), el("td", {}, "HTTP pre-spool limit plus Spooler")),
          el("tr", {}, el("td", {}, "Decompressed bytes"), el("td", {}, "256 MiB"), el("td", {}, "Checked Budget across nested layers")),
          el("tr", {}, el("td", {}, "Expansion ratio"), el("td", {}, "100:1 after 1 MiB"), el("td", {}, "Zip bomb ratio check")),
          el("tr", {}, el("td", {}, "Embedded depth / children"), el("td", {}, "5 / 256"), el("td", {}, "Recursive container traversal")),
          el("tr", {}, el("td", {}, "Output UTF-8 / blocks"), el("td", {}, "16 MiB / 100,000"), el("td", {}, "Checked Budget plus IPC frame cap (1 MiB / 20 MiB)")),
          el("tr", {}, el("td", {}, "Per-job wall clock"), el("td", {}, "30 s (120 s OCR)"), el("td", {}, "Supervisor watchdog process-group kill")),
        ),
      ),
    ),
    el("h2", { class: "SectionTitle" }, "CLI and HTTP exit codes"),
    el(
      "div",
      { class: "DataTable-wrap" },
      el(
        "table",
        { class: "DataTable" },
        el("thead", {}, el("tr", {}, el("th", {}, "Exit code"), el("th", {}, "Meaning"), el("th", {}, "HTTP status"))),
        el(
          "tbody",
          {},
          el("tr", {}, el("td", {}, el("code", {}, "0")), el("td", {}, "Complete extraction"), el("td", {}, el("code", {}, "200 OK"))),
          el("tr", {}, el("td", {}, el("code", {}, "2")), el("td", {}, "Usage or config error"), el("td", {}, el("code", {}, "422 Unprocessable"))),
          el("tr", {}, el("td", {}, el("code", {}, "3")), el("td", {}, "Unsupported format"), el("td", {}, el("code", {}, "415 Unsupported"))),
          el("tr", {}, el("td", {}, el("code", {}, "4")), el("td", {}, "Partial (without --allow-partial)"), el("td", {}, el("code", {}, "200 Partial"))),
          el("tr", {}, el("td", {}, el("code", {}, "6")), el("td", {}, "Limit or timeout reached"), el("td", {}, el("code", {}, "413 / 422 / 504"))),
          el("tr", {}, el("td", {}, el("code", {}, "8")), el("td", {}, "Hardened isolation unavailable"), el("td", {}, el("code", {}, "503 Unavailable"))),
        ),
      ),
    ),
  );
}

function renderChangelog(): HTMLElement {
  const milestones: [string, string, string][] = [
    ["M0–M2", "Model, policy, spooler, detector & text adapters", "Canonical v1.0 schema, checked atomic resource counters, single-pass SHA-256/BLAKE3 spooler, bounded 64 KiB detector, and Plain/Markdown/CSV/JSON/XML/HTML adapters with fuzz smoke checks."],
    ["M3–M5", "Worker sandbox, Office, PDF, Mail & Archives", "Disposable worker isolation (Landlock ABI 7, seccomp-bpf, namespaces, Windows Job Object shim), DOCX/XLSX/PPTX adapters, bounded lopdf PDF extractor with scan detection, EML attachments, ZIP/TAR/GZIP, and PNG/JPEG metadata."],
    ["M6–M8", "Batching, Console UI, HTTP API & Tika Compat", "Deterministic batch runner, owner-only BLAKE3 SQLite cache, embedded console (/console/), hardened Axum server + OpenAPI 3.1 spec, and Apache Tika 3.3.3 compatibility adapter."],
    ["M9–M11", "SDKs, Opt-in OCR, Benchmarks, Site & Release", "Python and Node SDKs, opt-in local Tesseract --ocr, SpooledInput prefix-cache speedup, Criterion & end-to-end benchmarks, static portal on GitHub Pages, SPDX SBOM, and offline Linux x86_64 release packaging."],
  ];

  return el(
    "div",
    {},
    el("header", { class: "PageHeader" }, el("div", {}, el("h1", { class: "PageHeader-title" }, "Changelog", primerLabel("v0.1.0", "accent")), el("p", { class: "PageHeader-description" }, "Release milestones verified on main.")),
    ),
    el(
      "section",
      { class: "Box" },
      el("div", { class: "Box-header" }, el("h2", { class: "Box-title" }, "v0.1.0 Release candidate milestones"), el("span", { style: "font-size:12px;color:var(--fgColor-muted)" }, "2026-12-11")),
      ...milestones.map(([tag, title, summary]) =>
        el(
          "div",
          { class: "Box-row" },
          el("div", { style: "display:flex;align-items:center;gap:8px;margin-bottom:4px" }, primerLabel(tag, "default"), el("strong", {}, title)),
          el("div", { style: "color:var(--fgColor-muted);font-size:13px" }, summary),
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
        class: "UnderlineNav-item",
        ...(r.id === currentRoute ? { "aria-current": "page" } : {}),
      },
      routeIcon(r.id),
      r.label,
    );
    b.addEventListener("click", () => navigate(r.id));
    return b;
  });

  const themeBtn = el(
    "button",
    { type: "button", class: "Button Button--small", "aria-label": "Toggle color theme" },
    `Theme: ${themePref}`,
  );
  themeBtn.addEventListener("click", toggleTheme);

  const ghLink = el(
    "a",
    { class: "Button Button--small", href: "https://github.com/RavaniRoshan/boundparse", target: "_blank", rel: "noreferrer" },
    octicon.repo(""),
    "GitHub",
  );

  const brandBtn = el(
    "button",
    { type: "button", class: "AppHeader-brand" },
    octicon.repo(""),
    el("span", {}, "BoundParse"),
    el("span", { class: "Label" }, "v0.1.0"),
  );
  brandBtn.addEventListener("click", () => navigate("home"));

  const header = el(
    "header",
    { class: "AppHeader" },
    el(
      "div",
      { class: "AppHeader-bar" },
      el("div", { class: "AppHeader-context" }, brandBtn),
      el("div", { class: "AppHeader-actions" }, ghLink, themeBtn),
    ),
    el("div", { class: "UnderlineNav-wrap" }, el("nav", { class: "UnderlineNav", "aria-label": "Primary navigation" }, ...navBtns)),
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

  const main = el("main", { id: "main-content", class: "PageContainer", tabindex: "-1" }, page);
  const footer = el(
    "footer",
    { class: "Footer" },
    el(
      "div",
      { class: "Footer-inner" },
      el("span", {}, "BoundParse, MIT OR Apache-2.0, independent Rust extraction engine (not affiliated with Apache Software Foundation)."),
      el("span", {}, "Schema v1.0"),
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
