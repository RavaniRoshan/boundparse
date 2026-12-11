from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Literal

PolicyMode = Literal["strict", "best_effort", "metadata_only"]


@dataclass(frozen=True)
class ExtractOptions:
    mode: PolicyMode = "best_effort"
    recursive: bool = False
    include_raw_text: bool = False
    ocr: bool = False
    allow_partial: bool = True
    config_path: str | None = None


@dataclass(frozen=True)
class Detection:
    mime: str
    confidence: str
    evidence: list[dict[str, Any]]
    alternatives: list[str]

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Detection:
        return cls(
            mime=str(data["mime"]),
            confidence=str(data["confidence"]),
            evidence=list(data.get("evidence", [])),
            alternatives=list(data.get("alternatives", [])),
        )


@dataclass(frozen=True)
class TableCellData:
    row: int
    col: int
    row_span: int
    col_span: int
    raw_display: str
    typed_value: str | None = None
    formula: str | None = None
    cached_value: str | None = None

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> TableCellData:
        return cls(
            row=int(data["row"]),
            col=int(data["col"]),
            row_span=int(data["row_span"]),
            col_span=int(data["col_span"]),
            raw_display=str(data["raw_display"]),
            typed_value=data.get("typed_value"),
            formula=data.get("formula"),
            cached_value=data.get("cached_value"),
        )


@dataclass(frozen=True)
class SourceSpan:
    container_path: list[str]
    locator: dict[str, Any]
    quality: str

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> SourceSpan:
        return cls(
            container_path=[str(x) for x in data.get("container_path", [])],
            locator=dict(data["locator"]),
            quality=str(data["quality"]),
        )


@dataclass(frozen=True)
class Block:
    id: str
    kind: Any
    text: str | None
    table: TableCellData | None
    children: list[str]
    source: list[SourceSpan]

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Block:
        raw_tbl = data.get("table")
        return cls(
            id=str(data["id"]),
            kind=data["kind"],
            text=data.get("text"),
            table=TableCellData.from_dict(raw_tbl) if raw_tbl is not None else None,
            children=[str(c) for c in data.get("children", [])],
            source=[SourceSpan.from_dict(s) for s in data.get("source", [])],
        )


@dataclass(frozen=True)
class MetadataEntry:
    namespace: str
    key: str
    value: str
    unit: str | None = None
    raw: str | None = None

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> MetadataEntry:
        return cls(
            namespace=str(data["namespace"]),
            key=str(data["key"]),
            value=str(data["value"]),
            unit=data.get("unit"),
            raw=data.get("raw"),
        )


@dataclass(frozen=True)
class Document:
    id: str
    sha256: str
    media_type: str
    metadata: list[MetadataEntry]
    blocks: list[Block]

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Document:
        return cls(
            id=str(data["id"]),
            sha256=str(data["sha256"]),
            media_type=str(data["media_type"]),
            metadata=[MetadataEntry.from_dict(m) for m in data.get("metadata", [])],
            blocks=[Block.from_dict(b) for b in data.get("blocks", [])],
        )


@dataclass(frozen=True)
class Embedded:
    id: str
    parent_id: str
    sanitized_name: str
    original_name_bytes_b64: str
    sha256: str | None
    media_type: str | None
    state: str
    reason: str | None = None
    document: Document | None = None

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Embedded:
        raw_doc = data.get("document")
        return cls(
            id=str(data["id"]),
            parent_id=str(data["parent_id"]),
            sanitized_name=str(data["sanitized_name"]),
            original_name_bytes_b64=str(data["original_name_bytes_b64"]),
            sha256=data.get("sha256"),
            media_type=data.get("media_type"),
            state=str(data["state"]),
            reason=data.get("reason"),
            document=Document.from_dict(raw_doc) if raw_doc is not None else None,
        )


@dataclass(frozen=True)
class Diagnostic:
    code: str
    severity: str
    stage: str
    message: str
    locator: dict[str, Any] | None
    retriable: bool

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Diagnostic:
        return cls(
            code=str(data["code"]),
            severity=str(data["severity"]),
            stage=str(data["stage"]),
            message=str(data["message"]),
            locator=data.get("locator"),
            retriable=bool(data["retriable"]),
        )


@dataclass(frozen=True)
class Completeness:
    status: str
    reasons: list[str] = field(default_factory=list)
    reason: str | None = None

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Completeness:
        return cls(
            status=str(data["status"]),
            reasons=[str(r) for r in data.get("reasons", [])],
            reason=data.get("reason"),
        )


@dataclass(frozen=True)
class OperationalEnvelope:
    job_id: str
    elapsed_ms: int
    peak_memory_bytes: int | None
    bytes_read: int
    decompressed_bytes: int
    exit_reason: str
    isolation_level: str
    parser_version: str
    policy_hash: str

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> OperationalEnvelope:
        return cls(
            job_id=str(data["job_id"]),
            elapsed_ms=int(data["elapsed_ms"]),
            peak_memory_bytes=data.get("peak_memory_bytes"),
            bytes_read=int(data["bytes_read"]),
            decompressed_bytes=int(data["decompressed_bytes"]),
            exit_reason=str(data["exit_reason"]),
            isolation_level=str(data["isolation_level"]),
            parser_version=str(data["parser_version"]),
            policy_hash=str(data["policy_hash"]),
        )


@dataclass(frozen=True)
class Extraction:
    schema_version: str
    document: Document
    embedded: list[Embedded]
    diagnostics: list[Diagnostic]
    completeness: Completeness
    operational: OperationalEnvelope | None = None
    raw: dict[str, Any] = field(default_factory=dict, repr=False)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> Extraction:
        op = data.get("operational")
        return cls(
            schema_version=str(data["schema_version"]),
            document=Document.from_dict(data["document"]),
            embedded=[Embedded.from_dict(e) for e in data.get("embedded", [])],
            diagnostics=[Diagnostic.from_dict(d) for d in data.get("diagnostics", [])],
            completeness=Completeness.from_dict(data["completeness"]),
            operational=OperationalEnvelope.from_dict(op) if op is not None else None,
            raw=data,
        )

    def text(self) -> str:
        parts: list[str] = []
        for b in self.document.blocks:
            if b.text:
                parts.append(b.text)
        for e in self.embedded:
            if e.document is not None:
                for b in e.document.blocks:
                    if b.text:
                        parts.append(b.text)
        return "\n".join(parts)
