//! Embedded first-party static assets for the local inspection console.
#![forbid(unsafe_code)]

/// Strict Content-Security-Policy applied to every embedded console response.
pub const CONSOLE_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub const INDEX_HTML: &str = include_str!("../../../web/console/dist/index.html");
pub const CONSOLE_CSS: &str = include_str!("../../../web/console/dist/assets/console.css");
pub const CONSOLE_JS: &str = include_str!("../../../web/console/dist/assets/console.js");

/// Embedded static asset descriptor.
#[derive(Debug, Clone, Copy)]
pub struct ConsoleAsset {
    pub content_type: &'static str,
    pub body: &'static [u8],
}

/// Resolve a request path under `/console` or `/console/...` to a first-party static asset.
///
/// SPA sub-routes (`/console/`, `/console/inspect`, `/console/formats`, `/console/policy`, `/console/about`)
/// intentionally serve `index.html`.
pub fn resolve_console_asset(subpath: &str) -> Option<ConsoleAsset> {
    let clean = subpath.trim_start_matches('/');
    match clean {
        "" | "index.html" | "inspect" | "formats" | "policy" | "about" => Some(ConsoleAsset {
            content_type: "text/html; charset=utf-8",
            body: INDEX_HTML.as_bytes(),
        }),
        "assets/console.css" => Some(ConsoleAsset {
            content_type: "text/css; charset=utf-8",
            body: CONSOLE_CSS.as_bytes(),
        }),
        "assets/console.js" => Some(ConsoleAsset {
            content_type: "application/javascript; charset=utf-8",
            body: CONSOLE_JS.as_bytes(),
        }),
        _ => None,
    }
}
