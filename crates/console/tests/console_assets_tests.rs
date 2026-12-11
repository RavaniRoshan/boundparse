use boundparse_console::{CONSOLE_CSP, INDEX_HTML, resolve_console_asset};

#[test]
fn console_assets_embedded_offline_with_strict_csp() {
    assert!(!INDEX_HTML.contains("http://"));
    assert!(!INDEX_HTML.contains("https://"));
    assert!(CONSOLE_CSP.contains("default-src 'none'"));
    assert!(CONSOLE_CSP.contains("script-src 'self'"));

    for route in ["", "inspect", "formats", "policy", "about"] {
        let asset = resolve_console_asset(route).expect("spa route resolves");
        assert_eq!(asset.content_type, "text/html; charset=utf-8");
        assert!(!asset.body.is_empty());
    }

    let js = resolve_console_asset("assets/console.js").expect("js present");
    assert_eq!(js.content_type, "application/javascript; charset=utf-8");
    let js_str = std::str::from_utf8(js.body).unwrap();
    assert!(!js_str.contains("innerHTML"));

    let css = resolve_console_asset("assets/console.css").expect("css present");
    assert_eq!(css.content_type, "text/css; charset=utf-8");
    assert!(!css.body.is_empty());

    assert!(resolve_console_asset("../../etc/passwd").is_none());
}
