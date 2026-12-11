#!/usr/bin/env python3
"""Playwright E2E tests & screenshot capture for the redesigned BoundParse static site (`web/site/dist/`):
- Exact hero copy & interactive live Specimen Inspector tabs (PDF, hostile zip bomb, XLSX)
- Hydrates real benchmark JSON into home gate ledger & SVG benchmark charts
- Route navigation across all 8 views + interactive controls (Quickstart tabs, Install tabs, Security profiles, Schema tabs, Format filter)
- Zero external/CDN network requests & zero console/page errors
- Desktop 1280px & mobile 390px zero horizontal overflow + screenshot capture for design review
"""
from __future__ import annotations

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
DIST = ROOT / "web" / "site" / "dist"
RESULTS_JSON = ROOT / "docs" / "benchmarks" / "results.json"
SHOT_DIR = Path(os.environ.get("SITE_SCREENSHOT_DIR", "")) if os.environ.get("SITE_SCREENSHOT_DIR") else None


def resolve_chromium_exe() -> str | None:
    for pattern in [
        str(Path.home() / ".cache/ms-playwright/chromium_headless_shell-*/chrome-linux64/chrome-headless-shell"),
        str(Path.home() / ".cache/ms-playwright/chromium-*/chrome-linux64/chrome"),
    ]:
        hits = sorted(glob.glob(pattern))
        if hits:
            return hits[-1]
    return shutil.which("chromium-browser") or shutil.which("chromium")


def main() -> None:
    assert (DIST / "index.html").is_file(), "Build web/site first via `npm run build`"
    expected_bench = json.loads(RESULTS_JSON.read_text())

    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=str(DIST), **kwargs)

        def log_message(self, format, *args):
            pass

    class ReusableTCP(socketserver.TCPServer):
        allow_reuse_address = True

    srv = ReusableTCP(("127.0.0.1", 0), QuietHandler)
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()

    try:
        exe = resolve_chromium_exe()
        assert exe, "Chromium headless executable not found"

        if SHOT_DIR:
            SHOT_DIR.mkdir(parents=True, exist_ok=True)

        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=exe, headless=True)
            context = browser.new_context(viewport={"width": 1280, "height": 800})
            page = context.new_page()

            external_requests: list[str] = []
            page_errors: list[str] = []
            console_errors: list[str] = []

            page.on(
                "request",
                lambda req: external_requests.append(req.url)
                if not req.url.startswith(f"http://127.0.0.1:{port}")
                and not req.url.startswith("data:")
                else None,
            )
            page.on("pageerror", lambda err: page_errors.append(str(err)))
            page.on("console", lambda msg: console_errors.append(msg.text) if msg.type == "error" else None)

            page.goto(f"http://127.0.0.1:{port}/", wait_until="networkidle")
            hero = page.locator("h1").inner_text()
            assert hero == "Document extraction with explicit resource limits and evidence.", hero

            # Verify benchmarks hydrated from benchmarks.json
            det_acc = page.locator('[data-testid="metric-detector"]').inner_text()
            expected_det = f"{expected_bench['quality']['detector_accuracy'] * 100:.1f}%"
            assert det_acc == expected_det, f"Expected {expected_det}, got {det_acc}"

            if SHOT_DIR:
                page.screenshot(path=str(SHOT_DIR / "home_desktop_light.png"), full_page=True)

            # Interactive specimen tabs
            page.get_by_role("tab", name="hostile_bomb.zip").click()
            assert "expansion_ratio_exceeded" in page.get_by_label("Extraction specimen output").inner_text()
            page.get_by_role("tab", name="ledger.xlsx").click()
            assert "SUM(B2:B3)" in page.get_by_label("Extraction specimen output").inner_text()

            # Interactive quickstart tabs
            page.get_by_role("tab", name="Rust SDK").click()
            assert "Engine::builder()" in page.locator(".PageLayout-content").inner_text()

            # Skip link & theme toggle
            page.goto(f"http://127.0.0.1:{port}/", wait_until="networkidle")
            page.keyboard.press("Tab")
            skip_text = page.evaluate("document.activeElement?.textContent")
            assert skip_text == "Skip to main content", skip_text

            page.get_by_role("button", name="Toggle color theme").click()
            assert page.evaluate("document.documentElement.getAttribute('data-theme')") == "dark"
            if SHOT_DIR:
                page.screenshot(path=str(SHOT_DIR / "home_desktop_dark.png"), full_page=True)

            # Back to light for crisp inspection shots on subpages
            page.get_by_role("button", name="Toggle color theme").click()

            # Route navigation + interactive tabs per page
            for route in ["Installation", "Formats", "Migration", "Security", "Benchmarks", "Docs", "Changelog"]:
                page.get_by_role("button", name=route, exact=True).click()
                if route == "Installation":
                    page.get_by_role("tab", name="Python & Node Clients").click()
                    assert "bindings/node" in page.locator(".PageLayout-content").inner_text()
                elif route == "Formats":
                    page.get_by_label("Filter supported formats").fill("pdf")
                    assert "application/pdf" in page.locator("table").inner_text()
                    page.get_by_label("Filter supported formats").fill("")
                elif route == "Security":
                    page.get_by_role("tab", name="Linux Hardened (cgroup v2)").click()
                    assert "memory.max" in page.locator("table").inner_text()
                elif route == "Benchmarks":
                    svg_count = page.locator("svg[role='img']").count()
                    assert svg_count >= 2, f"Expected benchmark SVG charts, got {svg_count}"
                    if SHOT_DIR:
                        page.screenshot(path=str(SHOT_DIR / "benchmarks_desktop.png"), full_page=True)
                elif route == "Docs":
                    page.get_by_role("tab", name="Block DAG").click()
                    assert '"pdf_page"' in page.locator("pre.CodeBlock").first.inner_text()

            overflow_desktop = page.evaluate("document.documentElement.scrollWidth > document.documentElement.clientWidth + 1")
            assert not overflow_desktop, "Unexpected horizontal overflow at desktop 1280px"

            # Mobile 390px check
            page.set_viewport_size({"width": 390, "height": 844})
            page.get_by_role("button", name="Home", exact=True).click()
            if SHOT_DIR:
                page.screenshot(path=str(SHOT_DIR / "home_mobile.png"), full_page=True)
            overflow_mobile = page.evaluate("document.documentElement.scrollWidth > document.documentElement.clientWidth + 1")
            assert not overflow_mobile, "Unexpected horizontal overflow at mobile 390px"

            assert not external_requests, f"Unexpected external requests: {external_requests}"
            assert not page_errors, f"Uncaught page errors: {page_errors}"
            assert not console_errors, f"Console errors: {console_errors}"
            browser.close()

        print("PLAYWRIGHT_SITE_E2E: PASS (0 external reqs, 8 routes, specimen+interactive tabs, SVG charts, light/dark, desktop+mobile)")
    finally:
        srv.shutdown()
        srv.server_close()


if __name__ == "__main__":
    main()
