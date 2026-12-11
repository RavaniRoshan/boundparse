import "./styles.css";
import type {
  Block,
  CapabilitiesPayload,
  DiagnosticEntry,
  DocumentNode,
  EmbeddedNode,
  ExtractionResult,
  FormatDescriptor,
  JobRecord,
  PolicyMode,
} from "./types";

type Route = "jobs" | "inspect" | "formats" | "policy" | "about";
type InspectTab = "content" | "metadata" | "embedded" | "diagnostics" | "json";
type ThemeChoice = "system" | "light" | "dark";

interface AppState {
  route: Route;
  inspectTab: InspectTab;
  theme: ThemeChoice;
  bearerToken: string;
  jobs: JobRecord[];
  selectedJobId: string | null;
  selectedEmbeddedId: string | null;
  selectedBlockId: string | null;
  locatorFilter: string | null;
  activeController: AbortController | null;
  formats: FormatDescriptor[] | null;
  formatsError: string | null;
  capabilities: CapabilitiesPayload | null;
  capabilitiesError: string | null;
  statusAnnouncement: string;
}

function loadInitialTheme(): ThemeChoice {
  try {
    const saved = window.localStorage.getItem("bp-theme");
    if (saved === "light" || saved === "dark" || saved === "system") {
      return saved;
    }
  } catch {
    // Ignore storage denial under restricted origins.
  }
  return "system";
}

function parseRouteFromPath(pathname: string): Route {
  if (pathname.startsWith("/console/inspect")) return "inspect";
  if (pathname.startsWith("/console/formats")) return "formats";
  if (pathname.startsWith("/console/policy")) return "policy";
  if (pathname.startsWith("/console/about")) return "about";
  return "jobs";
}

const state: AppState = {
  route: parseRouteFromPath(window.location.pathname),
  inspectTab: "content",
  theme: loadInitialTheme(),
  bearerToken: "",
  jobs: [],
  selectedJobId: null,
  selectedEmbeddedId: null,
  selectedBlockId: null,
  locatorFilter: null,
  activeController: null,
  formats: null,
  formatsError: null,
  capabilities: null,
  capabilitiesError: null,
  statusAnnouncement: "",
};

function applyTheme(choice: ThemeChoice): void {
  state.theme = choice;
  if (choice === "system") {
    document.documentElement.removeAttribute("data-theme");
  } else {
    document.documentElement.setAttribute("data-theme", choice);
  }
  try {
    window.localStorage.setItem("bp-theme", choice);
  } catch {
    // Ignore storage restriction.
  }
}

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function navigate(route: Route): void {
  state.route = route;
  const target = route === "jobs" ? "/console/" : `/console/${route}`;
  if (window.location.pathname !== target) {
    window.history.pushState({}, "", target);
  }
  if (route === "formats" && !state.formats && !state.formatsError) {
    void fetchFormats();
  }
  if ((route === "policy" || route === "inspect") && !state.capabilities && !state.capabilitiesError) {
    void fetchCapabilities();
  }
  render();
}

window.addEventListener("popstate", () => {
  state.route = parseRouteFromPath(window.location.pathname);
  render();
});

function authHeaders(): HeadersInit {
  const h: Record<string, string> = {};
  if (state.bearerToken.trim().length > 0) {
    h["Authorization"] = `Bearer ${state.bearerToken.trim()}`;
  }
  return h;
}

async function fetchFormats(): Promise<void> {
  try {
    const resp = await fetch("/v1/formats", { headers: authHeaders() });
    if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    const data = (await resp.json()) as { formats?: FormatDescriptor[] } | FormatDescriptor[];
    state.formats = Array.isArray(data) ? data : (data.formats ?? []);
    state.formatsError = null;
  } catch (err) {
    state.formatsError = `Offline or server unavailable (${err instanceof Error ? err.message : String(err)})`;
  }
  render();
}

async function fetchCapabilities(): Promise<void> {
  try {
    const resp = await fetch("/v1/capabilities", { headers: authHeaders() });
    if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    state.capabilities = (await resp.json()) as CapabilitiesPayload;
    state.capabilitiesError = null;
  } catch (err) {
    state.capabilitiesError = `Capabilities unavailable (${err instanceof Error ? err.message : String(err)})`;
  }
  render();
}

function makeStatusBadge(status: string): HTMLElement {
  const lower = status.toLowerCase();
  let cls = "badge badge-info";
  let glyph = "i";
  if (lower === "complete" || lower === "extracted" || lower === "enforced") {
    cls = "badge badge-ok";
    glyph = "OK";
  } else if (lower === "partial" || lower === "cooperative" || lower === "skipped") {
    cls = "badge badge-warn";
    glyph = "!";
  } else if (lower === "failed" || lower === "unsupported" || lower === "unavailable" || lower === "error") {
    cls = "badge badge-err";
    glyph = "X";
  }
  const badge = el("span", cls);
  const icon = el("span", undefined, `[${glyph}]`);
  icon.setAttribute("aria-hidden", "true");
  const label = el("span", undefined, status);
  badge.append(icon, label);
  return badge;
}

async function submitExtraction(file: File, mode: PolicyMode, recursive: boolean): Promise<void> {
  if (state.activeController) {
    state.activeController.abort();
  }
  const controller = new AbortController();
  state.activeController = controller;

  const jobId = `ui-${Date.now()}`;
  const record: JobRecord = {
    id: jobId,
    filename: file.name,
    startedAt: new Date().toISOString(),
    status: "queued",
    mode,
    recursive,
  };
  state.jobs.unshift(record);
  state.selectedJobId = jobId;
  state.selectedEmbeddedId = null;
  state.selectedBlockId = null;
  state.locatorFilter = null;
  state.statusAnnouncement = `Queued ${file.name} for extraction.`;
  render();

  try {
    record.status = "running";
    render();
    const headers: Record<string, string> = {
      "Content-Type": "application/octet-stream",
      "X-BoundParse-Filename": file.name,
      "X-BoundParse-Mode": mode,
      "X-BoundParse-Recursive": recursive ? "true" : "false",
    };
    if (state.bearerToken.trim()) {
      headers["Authorization"] = `Bearer ${state.bearerToken.trim()}`;
    }

    const buf = await file.arrayBuffer();
    const resp = await fetch("/v1/extract", {
      method: "POST",
      headers,
      body: buf,
      signal: controller.signal,
    });
    const payload = await resp.json();
    if (!resp.ok && !payload.schema_version) {
      record.status = "failed";
      record.error = payload.message ?? `Server rejected request (${resp.status})`;
      state.statusAnnouncement = `Extraction failed: ${record.error}`;
    } else {
      const ext = payload as ExtractionResult;
      record.extraction = ext;
      record.status = ext.completeness.status;
      state.route = "inspect";
      window.history.pushState({}, "", "/console/inspect");
      state.statusAnnouncement = `Extraction ${ext.completeness.status} for ${file.name}.`;
    }
  } catch (err) {
    if (err instanceof DOMException && err.name === "AbortError") {
      record.status = "failed";
      record.error = "Cancelled by operator";
      state.statusAnnouncement = "Extraction cancelled.";
    } else {
      record.status = "failed";
      record.error = err instanceof Error ? err.message : String(err);
      state.statusAnnouncement = `Extraction error: ${record.error}`;
    }
  } finally {
    state.activeController = null;
    if (!state.capabilities && !state.capabilitiesError) {
      void fetchCapabilities();
    }
    render();
  }
}

function loadOfflineSample(ext: ExtractionResult, filename: string): void {
  const jobId = ext.operational?.job_id ?? `sample-${Date.now()}`;
  const rec: JobRecord = {
    id: jobId,
    filename,
    startedAt: new Date().toISOString(),
    status: ext.completeness.status,
    mode: "best_effort",
    recursive: ext.embedded.length > 0,
    extraction: ext,
  };
  state.jobs.unshift(rec);
  state.selectedJobId = jobId;
  state.selectedEmbeddedId = null;
  state.selectedBlockId = ext.document.blocks[0]?.id ?? null;
  state.locatorFilter = null;
  state.route = "inspect";
  window.history.pushState({}, "", "/console/inspect");
  render();
}

function formatLocatorLabel(loc: Record<string, unknown>): string {
  const t = String(loc.type ?? "unknown");
  if (t === "pdf_page") return `Page ${String(loc.page ?? "?")}`;
  if (t === "xml_part") return `${String(loc.part ?? "?")} ${String(loc.element_path ?? "")}`.trim();
  if (t === "spreadsheet_cell_range") {
    return `${String(loc.sheet ?? "?")} R${String(loc.start_row ?? 0)}C${String(loc.start_col ?? 0)}`;
  }
  if (t === "slide_index") return `Slide ${String(loc.slide ?? "?")}`;
  if (t === "mail_part") return `Mail ${String(loc.part_id ?? "?")}`;
  if (t === "byte_range") return `${String(loc.projection ?? "bytes")} [${String(loc.start ?? 0)}..${String(loc.end ?? 0)})`;
  return t;
}

function renderLocalTextExport(ext: ExtractionResult): string {
  const lines: string[] = [];
  for (const b of ext.document.blocks) {
    if (b.text) lines.push(b.text);
  }
  for (const emb of ext.embedded) {
    if (emb.document) {
      lines.push(`\n[embedded: ${emb.sanitized_name}]`);
      for (const b of emb.document.blocks) {
        if (b.text) lines.push(b.text);
      }
    }
  }
  return lines.join("\n") + "\n";
}

function escapeMd(text: string): string {
  return text.replace(/[\\`*_{}[\]()#+\-!|<>]/g, "\\$&");
}

function renderLocalMarkdownExport(ext: ExtractionResult): string {
  const parts: string[] = [];
  for (const b of ext.document.blocks) {
    if (!b.text) continue;
    const k = b.kind as Record<string, unknown> | string;
    if (typeof k === "object" && k && "heading" in k) {
      const h = (k as { heading: { level?: number } }).heading;
      parts.push(`${"#".repeat(Math.min(Math.max(h.level ?? 1, 1), 6))} ${escapeMd(b.text)}`);
    } else if (k === "list_item") {
      parts.push(`- ${escapeMd(b.text)}`);
    } else {
      parts.push(escapeMd(b.text));
    }
  }
  return parts.join("\n\n") + "\n";
}

function triggerDownload(filename: string, content: string, mime: string): void {
  const safeBase = filename.replace(/[^a-zA-Z0-9._-]/g, "_");
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = safeBase;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

function renderHeader(): HTMLElement {
  const header = el("header", "app-header");
  const inner = el("div", "header-inner");

  const left = el("div", "brand-group");
  const mark = el("span", "brand-mark", "BoundParse");
  const sub = el("span", "meta-text", "Extraction Console");
  left.append(mark, sub);

  const nav = el("nav", "nav-links");
  nav.setAttribute("aria-label", "Console sections");
  const routes: Array<[Route, string]> = [
    ["jobs", "Jobs"],
    ["inspect", "Inspect"],
    ["formats", "Formats"],
    ["policy", "Policy"],
    ["about", "About"],
  ];
  for (const [r, label] of routes) {
    const b = el("button", "nav-btn", label);
    b.type = "button";
    if (state.route === r) b.setAttribute("aria-current", "page");
    b.addEventListener("click", () => navigate(r));
    nav.appendChild(b);
  }

  const controls = el("div", "header-controls");
  const themeLbl = el("label", "meta-text", "Theme:");
  themeLbl.htmlFor = "theme-select";
  const sel = el("select");
  sel.id = "theme-select";
  for (const [val, txt] of [
    ["system", "OS Default"],
    ["light", "Light"],
    ["dark", "Dark"],
  ] as const) {
    const opt = el("option", undefined, txt);
    opt.value = val;
    opt.selected = state.theme === val;
    sel.appendChild(opt);
  }
  sel.addEventListener("change", () => {
    applyTheme(sel.value as ThemeChoice);
  });
  controls.append(themeLbl, sel);

  inner.append(left, nav, controls);
  header.appendChild(inner);
  return header;
}

function renderUploadCard(): HTMLElement {
  const card = el("section", "dropzone");
  card.setAttribute("aria-label", "Document upload and extraction");

  const title = el("h2", undefined, "Extract local document");
  const row = el("div", "controls-row");

  const fileInput = el("input");
  fileInput.type = "file";
  fileInput.id = "file-upload-input";
  fileInput.setAttribute("aria-label", "Choose file to extract");

  const modeLbl = el("label", "meta-text", "Policy mode:");
  modeLbl.htmlFor = "policy-mode-select";
  const modeSel = el("select");
  modeSel.id = "policy-mode-select";
  for (const [val, txt] of [
    ["best_effort", "Best effort"],
    ["strict", "Strict"],
    ["metadata_only", "Metadata only"],
  ] as const) {
    const opt = el("option", undefined, txt);
    opt.value = val;
    modeSel.appendChild(opt);
  }

  const recWrap = el("label", "controls-row");
  const recChk = el("input");
  recChk.type = "checkbox";
  recChk.checked = false;
  recWrap.append(recChk, el("span", undefined, "Recursive embedded"));

  const extractBtn = el("button", "btn btn-primary", "Extract");
  extractBtn.type = "button";
  extractBtn.disabled = !fileInput.files || fileInput.files.length === 0;
  fileInput.addEventListener("change", () => {
    extractBtn.disabled = !fileInput.files || fileInput.files.length === 0;
  });
  extractBtn.addEventListener("click", () => {
    const f = fileInput.files?.[0];
    if (f) {
      void submitExtraction(f, modeSel.value as PolicyMode, recChk.checked);
    }
  });

  const cancelBtn = el("button", "btn", "Cancel");
  cancelBtn.type = "button";
  cancelBtn.disabled = state.activeController === null;
  cancelBtn.addEventListener("click", () => {
    state.activeController?.abort();
  });

  row.append(fileInput, modeLbl, modeSel, recWrap, extractBtn, cancelBtn);

  card.addEventListener("dragover", (e) => {
    e.preventDefault();
    card.classList.add("drag-active");
  });
  card.addEventListener("dragleave", () => {
    card.classList.remove("drag-active");
  });
  card.addEventListener("drop", (e) => {
    e.preventDefault();
    card.classList.remove("drag-active");
    const f = e.dataTransfer?.files?.[0];
    if (f) {
      void submitExtraction(f, modeSel.value as PolicyMode, recChk.checked);
    }
  });

  const hint = el(
    "p",
    "meta-text",
    "Files are spooled locally with SHA-256 verification inside the BoundParse server worker. Never executes macros, scripts, or external links.",
  );

  card.append(title, row, hint);
  if (state.activeController) {
    const bar = el("div", "progress-indeterminate");
    bar.setAttribute("role", "progressbar");
    bar.setAttribute("aria-label", "Extraction in progress");
    card.appendChild(bar);
  }
  return card;
}

function renderJobsView(): HTMLElement {
  const wrap = el("div", "stack");
  const hdr = el("div");
  hdr.append(
    el("h1", undefined, "Extraction Jobs"),
    el("p", "meta-text", "Upload a local file or inspect recent session extractions."),
  );
  wrap.append(hdr, renderUploadCard());

  const listPanel = el("section", "panel");
  listPanel.appendChild(el("h2", undefined, "Recent Jobs"));
  if (state.jobs.length === 0) {
    listPanel.appendChild(
      el(
        "p",
        "meta-text",
        "No jobs run in this session yet. Select a file above and click Extract to begin.",
      ),
    );
  } else {
    const tableWrap = el("div", "data-grid-wrap");
    const table = el("table", "data-table");
    const thead = el("thead");
    const hr = el("tr");
    for (const h of ["Document", "Status", "Mode", "Media Type", "Action"]) {
      hr.appendChild(el("th", undefined, h));
    }
    thead.appendChild(hr);
    const tbody = el("tbody");
    for (const j of state.jobs) {
      const tr = el("tr");
      tr.append(
        el("td", undefined, j.filename),
        (() => {
          const td = el("td");
          td.appendChild(makeStatusBadge(j.status));
          return td;
        })(),
        el("td", undefined, j.mode),
        el("td", "mono", j.extraction?.document.media_type ?? "-"),
        (() => {
          const td = el("td");
          const btn = el("button", "btn", "Inspect");
          btn.type = "button";
          btn.addEventListener("click", () => {
            state.selectedJobId = j.id;
            state.selectedEmbeddedId = null;
            state.selectedBlockId = j.extraction?.document.blocks[0]?.id ?? null;
            state.locatorFilter = null;
            navigate("inspect");
          });
          td.appendChild(btn);
          return td;
        })(),
      );
      tbody.appendChild(tr);
    }
    table.append(thead, tbody);
    tableWrap.appendChild(table);
    listPanel.appendChild(tableWrap);
  }
  wrap.appendChild(listPanel);
  return wrap;
}

function getActiveDocument(ext: ExtractionResult): { doc: DocumentNode; embeddedName?: string } {
  if (state.selectedEmbeddedId) {
    const emb = ext.embedded.find((e) => e.id === state.selectedEmbeddedId);
    if (emb?.document) {
      return { doc: emb.document, embeddedName: emb.sanitized_name };
    }
  }
  return { doc: ext.document };
}

function renderInspectView(): HTMLElement {
  const wrap = el("div", "stack");
  const job =
    state.jobs.find((j) => j.id === state.selectedJobId) ?? state.jobs[0] ?? null;

  if (!job || !job.extraction) {
    const empty = el("section", "panel stack");
    empty.append(
      el("h1", undefined, "Document Inspector"),
      el("p", "meta-text", job?.error ? `Last job failed: ${job.error}` : "No completed extraction selected."),
      renderUploadCard(),
    );
    wrap.appendChild(empty);
    return wrap;
  }

  const ext = job.extraction;
  const active = getActiveDocument(ext);
  const blocks = active.doc.blocks;
  const filteredBlocks = state.locatorFilter
    ? blocks.filter((b) =>
        b.source.some((s) => formatLocatorLabel(s.locator) === state.locatorFilter),
      )
    : blocks;
  const selectedBlock: Block | undefined =
    blocks.find((b) => b.id === state.selectedBlockId) ?? filteredBlocks[0];

  const topBar = el("div", "panel controls-row");
  const heading = el("h1", undefined, `Inspect: ${job.filename}`);
  heading.style.margin = "0 auto 0 0";
  const expJson = el("button", "btn", "Export JSON");
  expJson.type = "button";
  expJson.addEventListener("click", () => {
    triggerDownload(`${job.filename}.json`, JSON.stringify(ext, null, 2), "application/json");
  });
  const expTxt = el("button", "btn", "Export Text");
  expTxt.type = "button";
  expTxt.addEventListener("click", () => {
    triggerDownload(`${job.filename}.txt`, renderLocalTextExport(ext), "text/plain");
  });
  const expMd = el("button", "btn", "Export Markdown");
  expMd.type = "button";
  expMd.addEventListener("click", () => {
    triggerDownload(`${job.filename}.md`, renderLocalMarkdownExport(ext), "text/markdown");
  });
  topBar.append(heading, makeStatusBadge(ext.completeness.status), expJson, expTxt, expMd);
  wrap.appendChild(topBar);

  const grid = el("div", "inspect-grid");

  // Left pane: Document Tree / Pages / Locators
  const leftPane = el("aside", "panel stack");
  leftPane.setAttribute("aria-label", "Document structure and pages");
  leftPane.appendChild(el("h2", undefined, "Document Tree"));

  const treeList = el("div", "tree-list");
  const rootBtn = el("button", "tree-item", `Root (${ext.document.media_type})`);
  rootBtn.type = "button";
  rootBtn.setAttribute("aria-selected", String(!state.selectedEmbeddedId && !state.locatorFilter));
  rootBtn.addEventListener("click", () => {
    state.selectedEmbeddedId = null;
    state.locatorFilter = null;
    render();
  });
  treeList.appendChild(rootBtn);

  const locSet = new Set<string>();
  for (const b of active.doc.blocks) {
    for (const s of b.source) {
      locSet.add(formatLocatorLabel(s.locator));
    }
  }
  for (const locLabel of locSet) {
    const lb = el("button", "tree-item meta-text", locLabel);
    lb.type = "button";
    lb.setAttribute("aria-selected", String(state.locatorFilter === locLabel));
    lb.addEventListener("click", () => {
      state.locatorFilter = state.locatorFilter === locLabel ? null : locLabel;
      render();
    });
    treeList.appendChild(lb);
  }
  if (ext.embedded.length > 0) {
    leftPane.appendChild(el("h3", undefined, `Embedded (${ext.embedded.length})`));
    for (const emb of ext.embedded) {
      const eb = el("button", "tree-item");
      eb.type = "button";
      eb.setAttribute("aria-selected", String(state.selectedEmbeddedId === emb.id));
      const nm = el("div", undefined, emb.sanitized_name);
      const st = makeStatusBadge(emb.state);
      eb.append(nm, st);
      eb.addEventListener("click", () => {
        if (emb.document) {
          state.selectedEmbeddedId = emb.id;
          state.selectedBlockId = emb.document.blocks[0]?.id ?? null;
          state.locatorFilter = null;
        } else {
          state.inspectTab = "embedded";
        }
        render();
      });
      treeList.appendChild(eb);
    }
  }
  leftPane.appendChild(treeList);

  // Center pane: Tabs (Content, Metadata, Embedded, Diagnostics, JSON)
  const centerPane = el("section", "panel");
  centerPane.setAttribute("aria-label", "Document content and details");
  const tabList = el("div", "tablist");
  tabList.setAttribute("role", "tablist");
  const tabs: Array<[InspectTab, string]> = [
    ["content", `Content (${filteredBlocks.length})`],
    ["metadata", `Metadata (${active.doc.metadata.length})`],
    ["embedded", `Embedded (${ext.embedded.length})`],
    ["diagnostics", `Diagnostics (${ext.diagnostics.length})`],
    ["json", "JSON"],
  ];

  tabs.forEach(([tKey, tLabel], idx) => {
    const tb = el("button", "tab-btn", tLabel);
    tb.type = "button";
    tb.id = `tab-${tKey}`;
    tb.setAttribute("role", "tab");
    tb.setAttribute("aria-selected", String(state.inspectTab === tKey));
    tb.tabIndex = state.inspectTab === tKey ? 0 : -1;
    tb.addEventListener("click", () => {
      state.inspectTab = tKey;
      render();
    });
    tb.addEventListener("keydown", (ev) => {
      let nextIdx: number | null = null;
      if (ev.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
      if (ev.key === "ArrowLeft") nextIdx = (idx + tabs.length - 1) % tabs.length;
      if (ev.key === "Home") nextIdx = 0;
      if (ev.key === "End") nextIdx = tabs.length - 1;
      if (nextIdx !== null) {
        ev.preventDefault();
        const nextTuple = tabs[nextIdx];
        if (nextTuple) {
          state.inspectTab = nextTuple[0];
          render();
          document.getElementById(`tab-${nextTuple[0]}`)?.focus();
        }
      }
    });
    tabList.appendChild(tb);
  });

  const tabPanel = el("div");
  tabPanel.setAttribute("role", "tabpanel");
  tabPanel.setAttribute("aria-labelledby", `tab-${state.inspectTab}`);
  if (state.inspectTab === "content") {
    const blist = el("div", "block-list");
    if (filteredBlocks.length === 0) {
      blist.appendChild(el("p", "meta-text", "No extracted text blocks for current view."));
    }
    for (const b of filteredBlocks) {
      const card = el("button", "block-card");
      card.type = "button";
      card.setAttribute("aria-selected", String(selectedBlock?.id === b.id));
      const kindStr = typeof b.kind === "string" ? b.kind : JSON.stringify(b.kind);
      const header = el("div", "controls-row");
      header.append(
        el("span", "mono", `${b.id} (${kindStr})`),
        el("span", "meta-text", b.source[0] ? formatLocatorLabel(b.source[0].locator) : ""),
      );
      card.appendChild(header);
      if (b.text) {
        card.appendChild(el("div", undefined, b.text));
      } else if (b.table) {
        const extra = b.table.formula ? ` =${b.table.formula}` : "";
        card.appendChild(el("div", undefined, `${b.table.raw_display}${extra}`));
      }
      card.addEventListener("click", () => {
        state.selectedBlockId = b.id;
        render();
      });
      blist.appendChild(card);
    }
    tabPanel.appendChild(blist);
  } else if (state.inspectTab === "metadata") {
    const tw = el("div", "data-grid-wrap");
    const t = el("table", "data-table");
    const th = el("thead");
    const hr = el("tr");
    for (const h of ["Namespace", "Key", "Value", "Unit"]) {
      hr.appendChild(el("th", undefined, h));
    }
    th.appendChild(hr);
    const tb = el("tbody");
    for (const m of active.doc.metadata) {
      const r = el("tr");
      r.append(
        el("td", "mono", m.namespace),
        el("td", "mono", m.key),
        el("td", undefined, m.value),
        el("td", "meta-text", m.unit ?? "-"),
      );
      tb.appendChild(r);
    }
    t.append(th, tb);
    tw.appendChild(t);
    tabPanel.appendChild(tw);
  } else if (state.inspectTab === "embedded") {
    tabPanel.appendChild(renderEmbeddedTab(ext.embedded));
  } else if (state.inspectTab === "diagnostics") {
    tabPanel.appendChild(renderDiagnosticsTab(ext.diagnostics));
  } else {
    tabPanel.appendChild(el("pre", "code-view", JSON.stringify(ext, null, 2)));
  }

  centerPane.append(tabList, tabPanel);

  // Right pane: Evidence & Limits
  const rightPane = el("aside", "panel stack");
  rightPane.setAttribute("aria-label", "Evidence and enforced limits");
  rightPane.appendChild(el("h2", undefined, "Evidence & Limits"));

  const compBox = el("div", "panel-subtle stack");
  compBox.append(el("h3", undefined, "Completeness"), makeStatusBadge(ext.completeness.status));
  if (ext.completeness.status === "partial") {
    for (const r of ext.completeness.reasons) {
      compBox.appendChild(el("div", "meta-text", `Reason: ${r}`));
    }
  } else if (
    ext.completeness.status === "failed" ||
    ext.completeness.status === "unsupported"
  ) {
    compBox.appendChild(el("div", "meta-text", ext.completeness.reason));
  }
  rightPane.appendChild(compBox);

  const shaBox = el("div", "panel-subtle stack");
  shaBox.append(
    el("h3", undefined, "Document Identity"),
    el("div", "mono", `SHA-256: ${active.doc.sha256}`),
    el("div", "mono", `Media type: ${active.doc.media_type}`),
  );
  if (ext.operational) {
    shaBox.append(
      el("div", "meta-text", `Isolation: ${ext.operational.isolation_level}`),
      el("div", "meta-text", `Bytes read: ${ext.operational.bytes_read} | Decompressed: ${ext.operational.decompressed_bytes}`),
      el("div", "meta-text", `Elapsed: ${ext.operational.elapsed_ms} ms`),
      el("div", "mono", `Policy hash: ${ext.operational.policy_hash}`),
    );
  }
  rightPane.appendChild(shaBox);

  const spanBox = el("div", "panel-subtle stack");
  spanBox.appendChild(el("h3", undefined, "Selected Block Locator"));
  if (selectedBlock && selectedBlock.source.length > 0) {
    for (const span of selectedBlock.source) {
      spanBox.append(
        el("div", "meta-text", `Quality: ${span.quality}`),
        el("div", "mono", `Container: ${span.container_path.join(" / ") || "(root)"}`),
        el("pre", "code-view", JSON.stringify(span.locator, null, 2)),
      );
    }
  } else {
    spanBox.appendChild(el("div", "meta-text", "Select a block in Content view to inspect provenance."));
  }
  rightPane.appendChild(spanBox);

  grid.append(leftPane, centerPane, rightPane);
  wrap.appendChild(grid);
  return wrap;
}

function renderEmbeddedTab(items: EmbeddedNode[]): HTMLElement {
  if (items.length === 0) {
    return el("p", "meta-text", "No embedded children detected.");
  }
  const tw = el("div", "data-grid-wrap");
  const t = el("table", "data-table");
  const th = el("thead");
  const hr = el("tr");
  for (const h of ["ID", "Name", "Media Type", "State", "Reason"]) {
    hr.appendChild(el("th", undefined, h));
  }
  th.appendChild(hr);
  const tb = el("tbody");
  for (const e of items) {
    const r = el("tr");
    const stTd = el("td");
    stTd.appendChild(makeStatusBadge(e.state));
    r.append(
      el("td", "mono", e.id),
      el("td", undefined, e.sanitized_name),
      el("td", "mono", e.media_type ?? "-"),
      stTd,
      el("td", "meta-text", e.reason ?? "-"),
    );
    tb.appendChild(r);
  }
  t.append(th, tb);
  tw.appendChild(t);
  return tw;
}

function renderDiagnosticsTab(diags: DiagnosticEntry[]): HTMLElement {
  if (diags.length === 0) {
    return el("p", "meta-text", "Zero diagnostics emitted.");
  }
  const tw = el("div", "data-grid-wrap");
  const t = el("table", "data-table");
  const th = el("thead");
  const hr = el("tr");
  for (const h of ["Code", "Severity", "Stage", "Message"]) {
    hr.appendChild(el("th", undefined, h));
  }
  th.appendChild(hr);
  const tb = el("tbody");
  for (const d of diags) {
    const r = el("tr");
    const sevTd = el("td");
    sevTd.appendChild(makeStatusBadge(d.severity));
    r.append(
      el("td", "mono", d.code),
      sevTd,
      el("td", "meta-text", d.stage),
      el("td", undefined, d.message),
    );
    tb.appendChild(r);
  }
  t.append(th, tb);
  tw.appendChild(t);
  return tw;
}

function renderFormatsView(): HTMLElement {
  const wrap = el("div", "stack");
  wrap.append(
    el("h1", undefined, "Supported Formats"),
    el("p", "meta-text", "Compiled offline adapters, 1.0 extraction contracts, and enforced safety boundaries."),
  );
  if (state.formatsError) {
    const err = el("section", "panel stack");
    err.append(makeStatusBadge("Unavailable"), el("p", undefined, state.formatsError));
    const retry = el("button", "btn", "Retry /v1/formats");
    retry.type = "button";
    retry.addEventListener("click", () => void fetchFormats());
    err.appendChild(retry);
    wrap.appendChild(err);
    return wrap;
  }
  if (!state.formats) {
    wrap.appendChild(el("p", "meta-text", "Loading adapter descriptors..."));
    return wrap;
  }
  const tw = el("div", "data-grid-wrap");
  const t = el("table", "data-table");
  const th = el("thead");
  const hr = el("tr");
  for (const h of ["Adapter", "Media Types", "Tier", "Contract", "Limits"]) {
    hr.appendChild(el("th", undefined, h));
  }
  th.appendChild(hr);
  const tb = el("tbody");
  for (const f of state.formats) {
    const r = el("tr");
    r.append(
      el("td", "mono", f.id),
      el("td", "mono", f.media_types.join(", ")),
      el("td", undefined, f.tier),
      el("td", undefined, f.contract_summary),
      el("td", "meta-text", f.limits_summary),
    );
    tb.appendChild(r);
  }
  t.append(th, tb);
  tw.appendChild(t);
  wrap.appendChild(tw);
  return wrap;
}

function renderPolicyView(): HTMLElement {
  const wrap = el("div", "stack");
  wrap.append(
    el("h1", undefined, "Host Policy & Isolation Capabilities"),
    el("p", "meta-text", "Actual host control enforcement matrix probed from the running supervisor."),
  );

  const tokenCard = el("section", "panel stack");
  tokenCard.appendChild(el("h2", undefined, "Session Bearer Token (memory-only, never persisted)"));
  const row = el("div", "controls-row");
  const tokInput = el("input");
  tokInput.type = "password";
  tokInput.placeholder = "Optional bearer token for authenticated server";
  tokInput.value = state.bearerToken;
  tokInput.setAttribute("aria-label", "Session bearer token");
  tokInput.addEventListener("input", () => {
    state.bearerToken = tokInput.value;
  });
  const refresh = el("button", "btn", "Refresh capabilities");
  refresh.type = "button";
  refresh.addEventListener("click", () => void fetchCapabilities());
  row.append(tokInput, refresh);
  tokenCard.appendChild(row);
  wrap.appendChild(tokenCard);

  if (state.capabilitiesError) {
    const box = el("section", "panel stack");
    box.append(makeStatusBadge("Unavailable"), el("p", undefined, state.capabilitiesError));
    wrap.appendChild(box);
  } else if (state.capabilities) {
    const c = state.capabilities;
    const tw = el("div", "data-grid-wrap");
    const t = el("table", "data-table");
    const th = el("thead");
    const hr = el("tr");
    hr.append(el("th", undefined, "Control"), el("th", undefined, "Status"));
    th.appendChild(hr);
    const tb = el("tbody");
    const rows: Array<[string, string]> = [
      ["Platform", c.platform],
      ["Supports Hardened", String(c.supports_hardened)],
      ["Scrubbed Environment", c.scrubbed_env],
      ["Watchdog Tree Kill", c.watchdog_tree_kill],
      ["RLIMIT Memory Cap", c.rlimit_memory_cap],
      ["cgroup v2 Memory Cap", c.cgroup_v2_memory_cap],
      ["Network Namespace", c.network_namespace],
      ["Filesystem Jail (Landlock)", c.filesystem_jail],
      ["Syscall Filter (seccomp)", c.syscall_filter],
      ["Cooperative Budgets", c.cooperative_budget],
    ];
    for (const [k, v] of rows) {
      const tr = el("tr");
      const vTd = el("td");
      if (v === "enforced" || v === "cooperative" || v === "unavailable") {
        vTd.appendChild(makeStatusBadge(v));
      } else {
        vTd.textContent = v;
      }
      tr.append(el("td", undefined, k), vTd);
      tb.appendChild(tr);
    }
    t.append(th, tb);
    tw.appendChild(t);
    wrap.appendChild(tw);
  }
  return wrap;
}

function renderAboutView(): HTMLElement {
  const wrap = el("div", "stack");
  const card = el("section", "panel stack");
  card.append(
    el("h1", undefined, "About BoundParse"),
    el("p", undefined, "Independent Rust-native document detection, extraction, and ingestion engine with zero JVM dependencies."),
    el("ul", undefined, undefined),
  );
  const ul = card.querySelector("ul");
  if (ul) {
    for (const item of [
      "Schema version: 1.0 (versioned provenance, completeness, and diagnostics)",
      "Offline-first: all assets embedded; zero CDN, telemetry, or external AI network calls",
      "Security model: strict CSP, zero unsafe DOM HTML injection, disposable isolated child workers",
      "Migration adapter: independent implementation under /compat/tika; not affiliated with Apache Tika",
    ]) {
      ul.appendChild(el("li", undefined, item));
    }
  }
  wrap.appendChild(card);
  return wrap;
}

function render(): void {
  const app = document.getElementById("app");
  if (!app) return;
  app.textContent = "";

  const live = el("div", "meta-text");
  live.setAttribute("aria-live", "polite");
  live.style.position = "absolute";
  live.style.left = "-9999px";
  live.textContent = state.statusAnnouncement;

  const main = el("main", "main-container");
  main.id = "main-content";
  if (state.route === "jobs") {
    main.appendChild(renderJobsView());
  } else if (state.route === "inspect") {
    main.appendChild(renderInspectView());
  } else if (state.route === "formats") {
    main.appendChild(renderFormatsView());
  } else if (state.route === "policy") {
    main.appendChild(renderPolicyView());
  } else {
    main.appendChild(renderAboutView());
  }

  app.append(renderHeader(), live, main);
}

// Expose safe offline inspection loader for E2E & local fixture testing (strictly typed data path).
declare global {
  interface Window {
    __boundparseLoadSample?: (ext: ExtractionResult, filename: string) => void;
  }
}
window.__boundparseLoadSample = loadOfflineSample;

applyTheme(state.theme);
render();
