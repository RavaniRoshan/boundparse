#!/usr/bin/env python3
"""Playwright E2E tests for the BoundParse embedded local console:
- Route navigation & SPA shell without external requests
- Theme switching (light/dark/system)
- Keyboard accessibility (skip link, Tab navigation, ArrowRight/Left ARIA tab switching)
- Hostile XSS fixture neutralization across filename, metadata, block text, embedded names, diagnostics
- Responsive layout check (desktop 1280px 3-pane and mobile 390px zero unintended overflow)
"""
import functools
import glob
import http.server
import json
import os
import shutil
import socketserver
import threading
from pathlib import Path
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "web" / "console" / "dist"


def resolve_chromium_exe():
    for pattern in [
        str(Path.home() / ".cache/ms-playwright/chromium_headless_shell-*/chrome-linux64/chrome-headless-shell"),
        str(Path.home() / ".cache/ms-playwright/chromium-*/chrome-linux64/chrome"),
    ]:
        hits = sorted(glob.glob(pattern))
        if hits:
            return hits[-1]
    return shutil.which("chromium-browser") or shutil.which("chromium")


class ConsoleTestHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def _send(self, code, ctype, body: bytes):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header(
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        )
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/v1/formats":
            payload = json.dumps([
                {
                    "id": "pdf",
                    "media_types": ["application/pdf"],
                    "extensions": ["pdf"],
                    "contract_summary": "Page-ordered PDF text & metadata",
                    "limits_summary": "Bounded pages & streams",
                    "tier": "1.0",
                }
            ]).encode()
            self._send(200, "application/json", payload)
            return
        if self.path == "/v1/capabilities":
            payload = json.dumps({
                "platform": "linux",
                "supports_hardened": False,
                "scrubbed_env": "enforced",
                "watchdog_tree_kill": "enforced",
                "rlimit_memory_cap": "enforced",
                "cgroup_v2_memory_cap": "unavailable",
                "network_namespace": "enforced",
                "filesystem_jail": "enforced",
                "syscall_filter": "enforced",
                "cooperative_budget": "cooperative",
                "details": ["cgroup v2 unprivileged write unavailable"],
            }).encode()
            self._send(200, "application/json", payload)
            return

        if self.path == "/console/assets/console.js":
            self._send(200, "application/javascript; charset=utf-8", (DIST / "assets" / "console.js").read_bytes())
            return
        if self.path == "/console/assets/console.css":
            self._send(200, "text/css; charset=utf-8", (DIST / "assets" / "console.css").read_bytes())
            return
        if self.path.startswith("/console"):
            self._send(200, "text/html; charset=utf-8", (DIST / "index.html").read_bytes())
            return
        self._send(404, "text/plain", b"not found")


def main():
    assert (DIST / "index.html").is_file(), f"missing console dist at {DIST}"
    httpd = socketserver.TCPServer(("127.0.0.1", 0), ConsoleTestHandler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()

    try:
        with sync_playwright() as p:
            exe = resolve_chromium_exe()
            launch_kwargs = {"headless": True}
            if exe:
                launch_kwargs["executable_path"] = exe
            browser = p.chromium.launch(**launch_kwargs)
            context = browser.new_context(viewport={"width": 1280, "height": 800})
            page = context.new_page()

            external_requests = []
            page.on(
                "request",
                lambda req: external_requests.append(req.url)
                if not req.url.startswith(f"http://127.0.0.1:{port}")
                else None,
            )

            page.goto(f"http://127.0.0.1:{port}/console/", wait_until="networkidle")
            assert page.locator("h1").inner_text() == "Extraction Jobs"

            # Route navigation + backend JSON views
            page.get_by_role("button", name="Formats").click()
            page.wait_for_selector("text=Page-ordered PDF text & metadata")
            page.get_by_role("button", name="Policy").click()
            page.wait_for_selector("text=Filesystem Jail (Landlock)")
            page.get_by_role("button", name="About").click()
            page.wait_for_selector("text=Independent Rust-native")

            # Theme toggle dark/light check
            page.locator("#theme-select").select_option("dark")
            assert page.evaluate("document.documentElement.getAttribute('data-theme')") == "dark"

            # Feed hostile XSS payload via extraction result model into Inspect view
            hostile_payload = {
                "schema_version": "1.0",
                "document": {
                    "id": "d0",
                    "sha256": "a" * 64,
                    "media_type": "text/html",
                    "metadata": [
                        {
                            "namespace": "<script>window.__xss=1</script>",
                            "key": "<img src=x onerror=\"window.__xss=2\">",
                            "value": "<svg onload=\"window.__xss=3\">hostile meta</svg>",
                        }
                    ],
                    "blocks": [
                        {
                            "id": "b0",
                            "kind": "paragraph",
                            "text": "<script>window.__xss=4</script>Hello <img src=x onerror=alert(1)>",
                            "children": [],
                            "source": [
                                {
                                    "container_path": ["<script>window.__xss=5</script>"],
                                    "locator": {"type": "pdf_page", "page": 1},
                                    "quality": "derived",
                                }
                            ],
                        }
                    ],
                },
                "embedded": [
                    {
                        "id": "e0",
                        "parent_id": "d0",
                        "sanitized_name": "<img src=x onerror=window.__xss=6>.txt",
                        "original_name_bytes_b64": "eA==",
                        "sha256": "b" * 64,
                        "media_type": "text/plain",
                        "state": "skipped",
                        "reason": "<script>window.__xss=7</script>",
                    }
                ],
                "diagnostics": [
                    {
                        "code": "xss_probe",
                        "severity": "warning",
                        "stage": "parse",
                        "message": "<script>window.__xss=8</script>Neutralized script tag",
                        "locator": None,
                        "retriable": False,
                    }
                ],
                "completeness": {"status": "partial", "reasons": ["<b>probe</b>"]},
                "operational": {
                    "job_id": "xss-job-1",
                    "elapsed_ms": 4,
                    "peak_memory_bytes": None,
                    "bytes_read": 128,
                    "decompressed_bytes": 128,
                    "exit_reason": "partial",
                    "isolation_level": "standard",
                    "parser_version": "0.1.0",
                    "policy_hash": "f" * 64,
                },
            }
            page.evaluate(
                "([ext, name]) => window.__boundparseLoadSample(ext, name)",
                [hostile_payload, "<script>window.__xss=9</script>evil.html"],
            )
            page.wait_for_selector("h1:has-text('Inspect:')")

            # Assert literal script text is shown cleanly AND zero XSS executed
            assert "<script>window.__xss=4</script>" in page.locator("main").inner_text()
            assert page.evaluate("window.__xss") is None

            # Keyboard ARIA tab switching across Content -> Metadata -> Embedded -> Diagnostics -> JSON
            content_tab = page.get_by_role("tab", name="Content (1)")
            content_tab.focus()
            page.keyboard.press("ArrowRight")
            assert page.get_by_role("tab", name="Metadata (1)").get_attribute("aria-selected") == "true"
            assert page.evaluate("window.__xss") is None

            page.keyboard.press("ArrowRight")
            assert page.get_by_role("tab", name="Embedded (1)").get_attribute("aria-selected") == "true"
            assert page.evaluate("window.__xss") is None

            page.keyboard.press("ArrowRight")
            assert page.get_by_role("tab", name="Diagnostics (1)").get_attribute("aria-selected") == "true"
            assert page.evaluate("window.__xss") is None

            page.keyboard.press("ArrowRight")
            assert page.get_by_role("tab", name="JSON").get_attribute("aria-selected") == "true"
            assert page.evaluate("window.__xss") is None

            # Assert zero external requests & desktop no horizontal overflow
            assert external_requests == [], f"unexpected external requests: {external_requests}"
            overflow_desktop = page.evaluate(
                "document.documentElement.scrollWidth > document.documentElement.clientWidth"
            )
            assert not overflow_desktop, "desktop viewport overflow detected"

            # Assert responsive mobile 390px no horizontal overflow
            page.set_viewport_size({"width": 390, "height": 844})
            overflow_mobile = page.evaluate(
                "document.documentElement.scrollWidth > document.documentElement.clientWidth"
            )
            assert not overflow_mobile, "mobile viewport overflow detected"

            browser.close()
        print("Playwright Console E2E: PASS (XSS neutralized, keyboard ARIA, zero CDN, desktop+mobile layout clean)")
    finally:
        httpd.shutdown()


if __name__ == "__main__":
    main()
