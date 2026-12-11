# ADR-0009: Inspection Console & Static Site Stack

## Status
Accepted (2026-12-11)

## Context
Section 9 requires an offline-first inspection console embedded inside the BoundParse server binary with strict Content-Security-Policy, zero CDN/network fetches, WCAG 2.2 AA accessibility, light/dark OS-following theme, responsive 3-pane layout (>1100px desktop / drawer fallback), and zero unsafe HTML rendering of untrusted document data. Users must not need Node.js or `npm` at runtime.

## Decision
Use **TypeScript + Vite + plain semantic CSS** (zero framework runtime, zero CDN fonts/assets, strict DOM construction via `document.createElement` and `.textContent`).

Compile static assets via Vite ahead of Cargo builds into `web/console/dist/`, and embed the deterministic build artifacts directly inside `crates/console` (`include_str!` / `include_bytes!`).

## Consequences
- Zero runtime JavaScript dependencies or npm requirement for CLI/server users.
- Tiny single-bundle output (`< 30 KiB` gzipped), instant first paint, zero hydration overhead.
- XSS surface eliminated by structural ban on `innerHTML` for document/metadata/diagnostic content, paired with strict CSP (`default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'`).
- Alignment with GitHub Primer-style neutral slate surfaces (`#FFFFFF`, `#F6F8FA`, `#0D1117`, `#161B22`), hairline borders (`#D0D7DE`, `#30363D`), accessible focus rings (`#0969DA`), and explicit status text+icon pairs.
