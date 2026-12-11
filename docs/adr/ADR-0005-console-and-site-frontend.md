# ADR-0005: Local Inspection Console and Static Documentation Site Architecture

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** The local console (`crates/console`, `web/console/`) must be embedded directly in the `boundparse` server binary with zero network/CDN dependencies, strict CSP, light/dark OS + override theme, keyboard & screen reader accessibility (WCAG 2.2 AA), and no unsafe inline HTML/JS rendering of untrusted documents. The marketing/docs site (`web/site/`) must deploy as plain static files.

## Decision
1. Use **TypeScript + Vite + plain semantic CSS** (no heavy runtime frameworks or CDN fonts/scripts) compiled ahead of time into static assets under `web/console/dist/` and `web/site/dist/`.
2. Embed `web/console/dist/` at compile time into `crates/console` using `include_bytes!` / generated static asset table (`build.rs` or explicit asset embedding) so `boundparse serve` requires zero runtime `npm`/`node` installation.
3. Enforce Primer-inspired developer-tool design tokens: neutral slate/canvas surfaces, border-based 3-pane layout (`>1100px`), responsive drawers on small screens, `4px` spacing grid, `8px` control radius, `14px` body / `12px` metadata / `20–28px` headings, max `1280px` content, WCAG 2.2 AA contrast, `>=24px` target sizing, `prefers-color-scheme` + persistent explicit toggle, and `prefers-reduced-motion`.
4. Never inject extracted HTML/Markdown/metadata via `innerHTML` or unescaped templates; render text/JSON/trees strictly via `textContent` / DOM text nodes and enforce `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`.

## Consequences
- Zero runtime Node/npm dependency for end users.
- Minimal embedded binary size (<150 KiB assets) and deterministic Playwright XSS + keyboard navigation testing.
