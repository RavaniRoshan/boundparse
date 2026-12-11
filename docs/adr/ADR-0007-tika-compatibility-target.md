# ADR-0007: Apache Tika Compatibility Target and Route Mapping

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 8 specifies a separate `/compat/tika` migration profile (with optional explicit root aliases) implementing `PUT /tika`, `PUT /meta`, `PUT /rmeta/text`, `PUT /detect/stream`, `GET /version`, and `GET /parsers/details` against a pinned upstream version. M0 inspection of Apache Tika documentation and Maven Central releases (2026-12-11) confirmed two active upstream lines: **3.x (`3.3.3` / `3.4.0`)** and **4.x (`4.3.0`)**.

## Upstream Findings
- **Tika 3.x (`3.3.3` verified in local harness):** Exposes `PUT /tika` (Accept-header negotiated `text/plain` / `text/html`), `PUT /meta` (JSON metadata), `PUT /rmeta/text` (recursive metadata + `X-TIKA:content` JSON array), `PUT /detect/stream`, `GET /version`, and `GET /parsers/details`.
- **Tika 4.x (`4.0.x`–`4.3.0` documented):** Removed Accept-header routing on `/tika`, switched default `PUT /tika` to Markdown, moved text to `PUT /tika/text`, and renamed `PUT /detect/stream` to `PUT /detect`.

## Decision
1. Pin compatibility baseline to **Apache Tika 3.3.3** (dominant production `tika-server` REST contract matching the spec's exact route signatures: `PUT /tika`, `PUT /meta`, `PUT /rmeta/text`, `PUT /detect/stream`, `GET /version`, `GET /parsers/details`).
2. Mount routes under `/compat/tika/*` by default, with optional operator opt-in root aliases (`compat_root_aliases = true` in server config, off by default).
3. Return honest `BoundParse` identity in `GET /version` (`BoundParse <ver> (Tika-3.x-compat subset; not Apache Tika)`) and `X-BoundParse-Compat: tika-3.3-subset` headers.
4. Reject unsupported upstream endpoints (`/pipes`, `/async`, `/config`, caller-supplied `tika-config.xml` parser overrides) explicitly with HTTP `501 Not Implemented` / `422` structured errors.
5. Publish an explicit support/differences matrix (`docs/compatibility/tika-migration.md`) covering 3.3.3 vs 4.3.0 route differences and metadata key mappings.

## Consequences
- Existing Tika 3.x HTTP clients can run migration checks via `boundparse compare` and switch base URLs to `/compat/tika` after reviewing the compatibility report.
- Zero false representation of Apache Tika affiliation or unsupported feature parity.
