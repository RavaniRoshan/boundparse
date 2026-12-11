from __future__ import annotations

import asyncio
import json
import os
import subprocess
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

from .errors import BoundParseError, raise_for_exit_code
from .models import Detection, Diagnostic, Extraction, ExtractOptions


def _resolve_verified_binary(binary_path: str | os.PathLike[str] | None) -> Path:
    if binary_path is not None:
        candidate = Path(binary_path).expanduser().resolve()
    else:
        env_bin = os.environ.get("BOUNDPARSE_BINARY")
        if env_bin:
            candidate = Path(env_bin).expanduser().resolve()
        else:
            sibling = Path(__file__).resolve().parent / ("boundparse.exe" if os.name == "nt" else "boundparse")
            if sibling.is_file():
                candidate = sibling
            else:
                raise BoundParseError(
                    "explicit boundparse binary_path (or BOUNDPARSE_BINARY env var) is required; unsanitized PATH lookup disabled"
                )

    if not candidate.is_file():
        raise BoundParseError(f"boundparse binary not found at '{candidate}'")

    worker_name = "boundparse-worker.exe" if os.name == "nt" else "boundparse-worker"
    worker_sibling = candidate.parent / worker_name
    if not worker_sibling.is_file():
        raise BoundParseError(
            f"isolated worker binary '{worker_name}' missing beside '{candidate}'"
        )

    ver_proc = subprocess.run(
        [str(candidate), "--version"],
        capture_output=True,
        text=True,
        timeout=5,
        check=False,
    )
    if ver_proc.returncode != 0 or "boundparse " not in ver_proc.stdout or "schema=1.0" not in ver_proc.stdout:
        raise BoundParseError(
            f"binary at '{candidate}' failed BoundParse v1.0 version verification: {ver_proc.stdout.strip()} {ver_proc.stderr.strip()}"
        )
    return candidate


def _build_extract_args(
    binary: Path,
    source_arg: str,
    filename_hint: str | None,
    options: ExtractOptions,
) -> list[str]:
    args = [str(binary)]
    if options.config_path:
        args.extend(["--config", options.config_path])
    args.extend(["extract", "--format", "json"])
    if filename_hint:
        args.extend(["--filename", filename_hint])
    args.extend(["--policy", options.mode.replace("_", "-")])
    args.extend(["--embedded", "recursive" if options.recursive else "off"])
    if options.allow_partial:
        args.append("--allow-partial")
    if options.include_raw_text:
        args.append("--raw")
    if options.ocr:
        args.append("--ocr")
    args.append("--")
    args.append(source_arg)
    return args


class BoundParseClient:
    """Isolated Python client executing extraction inside verified BoundParse worker child processes."""

    def __init__(self, binary_path: str | os.PathLike[str] | None = None, timeout_seconds: float = 35.0) -> None:
        self.binary_path = _resolve_verified_binary(binary_path)
        self.timeout_seconds = timeout_seconds

    def detect_bytes(self, data: bytes, filename_hint: str | None = None) -> tuple[Detection, list[Diagnostic]]:
        args = [str(self.binary_path), "detect", "-", "--format", "json"]
        if filename_hint:
            args.extend(["--filename", filename_hint])
        proc = subprocess.run(
            args,
            input=data,
            capture_output=True,
            timeout=self.timeout_seconds,
            check=False,
        )
        if proc.returncode != 0:
            raise_for_exit_code(proc.returncode, proc.stderr.decode("utf-8", "replace"))
        payload = json.loads(proc.stdout.decode("utf-8"))
        return (
            Detection.from_dict(payload["detection"]),
            [Diagnostic.from_dict(d) for d in payload.get("diagnostics", [])],
        )

    def extract_file(
        self,
        path: str | os.PathLike[str],
        options: ExtractOptions | None = None,
    ) -> Extraction:
        opts = options or ExtractOptions()
        target = Path(path)
        args = _build_extract_args(self.binary_path, str(target), target.name, opts)
        return self._run_extract(args, stdin_bytes=None)

    def extract_bytes(
        self,
        data: bytes,
        filename_hint: str | None = None,
        options: ExtractOptions | None = None,
    ) -> Extraction:
        opts = options or ExtractOptions()
        args = _build_extract_args(self.binary_path, "-", filename_hint, opts)
        return self._run_extract(args, stdin_bytes=data)

    def _run_extract(self, args: list[str], stdin_bytes: bytes | None) -> Extraction:
        proc = subprocess.run(
            args,
            input=stdin_bytes,
            capture_output=True,
            timeout=self.timeout_seconds,
            check=False,
        )
        stdout = proc.stdout.strip()
        if stdout:
            try:
                data = json.loads(stdout.decode("utf-8"))
                if "schema_version" in data:
                    ext = Extraction.from_dict(data)
                    if proc.returncode in (0, 3, 4, 5):
                        return ext
            except json.JSONDecodeError:
                pass
        if proc.returncode != 0:
            raise_for_exit_code(proc.returncode, proc.stderr.decode("utf-8", "replace"))
        raise BoundParseError("empty output from boundparse")


class AsyncBoundParseClient:
    """Asyncio wrapper invoking BoundParse cleanly outside Python's GIL and event loop."""

    def __init__(self, binary_path: str | os.PathLike[str] | None = None, timeout_seconds: float = 35.0) -> None:
        self._sync = BoundParseClient(binary_path=binary_path, timeout_seconds=timeout_seconds)

    async def detect_bytes(
        self, data: bytes, filename_hint: str | None = None
    ) -> tuple[Detection, list[Diagnostic]]:
        return await asyncio.to_thread(self._sync.detect_bytes, data, filename_hint)

    async def extract_file(
        self, path: str | os.PathLike[str], options: ExtractOptions | None = None
    ) -> Extraction:
        return await asyncio.to_thread(self._sync.extract_file, path, options)

    async def extract_bytes(
        self,
        data: bytes,
        filename_hint: str | None = None,
        options: ExtractOptions | None = None,
    ) -> Extraction:
        return await asyncio.to_thread(self._sync.extract_bytes, data, filename_hint, options)


class BoundParseHttpClient:
    """HTTP client communicating with a running `boundparse serve` instance."""

    def __init__(
        self,
        base_url: str = "http://127.0.0.1:8777",
        bearer_token: str | None = None,
        timeout_seconds: float = 35.0,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.bearer_token = bearer_token
        self.timeout_seconds = timeout_seconds

    def extract_bytes(
        self,
        data: bytes,
        filename_hint: str | None = None,
        options: ExtractOptions | None = None,
    ) -> Extraction:
        opts = options or ExtractOptions()
        headers: dict[str, str] = {
            "Content-Type": "application/octet-stream",
            "X-BoundParse-Mode": opts.mode,
            "X-BoundParse-Recursive": "true" if opts.recursive else "false",
            "X-BoundParse-Raw": "true" if opts.include_raw_text else "false",
            "X-BoundParse-Ocr": "true" if opts.ocr else "false",
        }
        if filename_hint:
            headers["X-BoundParse-Filename"] = filename_hint
        if self.bearer_token:
            headers["Authorization"] = f"Bearer {self.bearer_token}"
        req = urllib.request.Request(
            f"{self.base_url}/v1/extract",
            data=data,
            headers=headers,
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=self.timeout_seconds) as resp:
                payload = json.loads(resp.read().decode("utf-8"))
                return Extraction.from_dict(payload)
        except urllib.error.HTTPError as e:
            body: dict[str, Any] = {}
            try:
                body = json.loads(e.read().decode("utf-8"))
            except Exception:
                pass
            raise BoundParseError(
                body.get("message", f"HTTP {e.code}"),
                exit_code=e.code,
                code=body.get("code"),
            ) from e
