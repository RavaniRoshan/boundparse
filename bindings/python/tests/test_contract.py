from __future__ import annotations

import asyncio
import json
import urllib.parse
from pathlib import Path

import pytest

from boundparse import (
    AsyncBoundParseClient,
    BoundParseClient,
    BoundParseError,
    ExtractOptions,
)

REPO_ROOT = Path(__file__).resolve().parents[3]
BIN = REPO_ROOT / "target" / "debug" / "boundparse"


def test_rejects_missing_or_unverified_binary(tmp_path: Path) -> None:
    with pytest.raises(BoundParseError):
        BoundParseClient(binary_path=None)

    fake = tmp_path / "fake_bin"
    fake.write_text("#!/bin/sh\necho fake\n")
    fake.chmod(0o755)
    with pytest.raises(BoundParseError):
        BoundParseClient(binary_path=fake)


def test_python_sdk_corpus_equivalence_and_hostile_handling() -> None:
    assert BIN.is_file(), f"build boundparse binary first at {BIN}"
    client = BoundParseClient(binary_path=BIN)

    docx = client.extract_file(REPO_ROOT / "fixtures/legal/09_master_service_agreement.docx")
    assert docx.schema_version == "1.0"
    assert docx.completeness.status == "complete"
    assert docx.operational is not None
    assert docx.operational.isolation_level == "standard"
    assert "Scope of Services" in docx.text()

    det, _ = client.detect_bytes(b"{\"a\": 1}", filename_hint="data.json")
    assert det.mime == "application/json"

    eml = client.extract_file(
        REPO_ROOT / "fixtures/legal/15_counsel_correspondence.eml",
        ExtractOptions(recursive=True),
    )
    assert len(eml.embedded) == 1
    assert eml.embedded[0].state == "extracted"
    assert "Attached evidence item 42" in eml.text()

    # Adversarial encrypted PDF returns explicit unsupported state without crashing Python
    enc = client.extract_file(REPO_ROOT / "fixtures/adversarial/encrypted.pdf")
    assert enc.completeness.status == "unsupported"


def test_python_async_client_concurrency() -> None:
    aclient = AsyncBoundParseClient(binary_path=BIN)

    async def run_both() -> list[str]:
        res = await asyncio.gather(
            aclient.extract_file(REPO_ROOT / "fixtures/legal/12_compliance_memo.pdf"),
            aclient.extract_file(REPO_ROOT / "fixtures/legal/10_damages_schedule.xlsx"),
        )
        return [r.document.media_type for r in res]

    mimes = asyncio.run(run_both())
    assert mimes[0] == "application/pdf"
    assert mimes[1] == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
