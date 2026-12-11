#!/usr/bin/env python3
"""Deterministic fixture generator for BoundParse (M0-M11).

Creates 20 clean, legal, synthetic fixtures in fixtures/legal/ and adversarial
containment fixtures in fixtures/adversarial/, plus fixtures/manifest.json.
"""

import hashlib
import io
import json
import os
import struct
import tarfile
import zipfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEGAL_DIR = ROOT / "fixtures" / "legal"
ADV_DIR = ROOT / "fixtures" / "adversarial"
MANIFEST_PATH = ROOT / "fixtures" / "manifest.json"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build_pdf(pages_text_ops: list[bytes], metadata: dict[str, str], extra_objects: list[bytes] | None = None, encrypt: bool = False) -> bytes:
    """Build a valid deterministic PDF 1.4 byte stream with exact xref offsets."""
    objs: list[bytes] = []
    # 1: Catalog
    objs.append(b"<< /Type /Catalog /Pages 2 0 R >>")
    # 2: Pages placeholder (will fill after knowing page obj ids)
    objs.append(b"")
    # 3: Font Helvetica
    objs.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    # 4: Info dict
    info_parts = []
    for k, v in metadata.items():
        esc = v.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
        info_parts.append(f"/{k} ({esc})".encode("ascii"))
    objs.append(b"<< " + b" ".join(info_parts) + b" >>")

    page_refs = []
    next_id = 5
    for content_bytes in pages_text_ops:
        page_id = next_id
        content_id = next_id + 1
        next_id += 2
        page_refs.append(f"{page_id} 0 R".encode("ascii"))
        xobj_ref = b""
        if extra_objects and page_id == 5:
            xobj_ref = f" /XObject << /Im1 {next_id + (len(pages_text_ops) - 1) * 2} 0 R >>".encode("ascii")
        objs.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >>".encode("ascii")
            + xobj_ref
            + f" >> /Contents {content_id} 0 R >>".encode("ascii")
        )
        objs.append(
            f"<< /Length {len(content_bytes)} >>\nstream\n".encode("ascii")
            + content_bytes
            + b"\nendstream"
        )

    if extra_objects:
        objs.extend(extra_objects)

    if encrypt:
        enc_id = len(objs) + 1
        objs.append(b"<< /Filter /Standard /V 2 /R 3 /Length 128 /O <00112233445566778899AABBCCDDEEFF00112233445566778899AABBCCDDEEFF> /U <00112233445566778899AABBCCDDEEFF00112233445566778899AABBCCDDEEFF> /P -4 >>")
    else:
        enc_id = None

    objs[1] = b"<< /Type /Pages /Kids [ " + b" ".join(page_refs) + f" ] /Count {len(page_refs)} >>".encode("ascii")

    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = [0]
    for idx, body in enumerate(objs, start=1):
        offsets.append(len(out))
        out.extend(f"{idx} 0 obj\n".encode("ascii"))
        out.extend(body)
        out.extend(b"\nendobj\n")

    xref_pos = len(out)
    out.extend(f"xref\n0 {len(objs) + 1}\n".encode("ascii"))
    out.extend(b"0000000000 65535 f \n")
    for off in offsets[1:]:
        out.extend(f"{off:010d} 00000 n \n".encode("ascii"))

    enc_entry = f" /Encrypt {enc_id} 0 R" if enc_id else ""
    out.extend(
        f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R /Info 4 0 R{enc_entry} >>\nstartxref\n{xref_pos}\n%%EOF\n".encode("ascii")
    )
    return bytes(out)


def build_compressed_pdf(stream_text: bytes, metadata: dict[str, str]) -> bytes:
    compressed = zlib.compress(stream_text)
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [ 5 0 R ] /Count 1 >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ("<< " + " ".join(f"/{k} ({v})" for k, v in metadata.items()) + " >>").encode("ascii"),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents 6 0 R >>",
        f"<< /Length {len(compressed)} /Filter /FlateDecode >>\nstream\n".encode("ascii") + compressed + b"\nendstream",
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = [0]
    for idx, body in enumerate(objs, start=1):
        offsets.append(len(out))
        out.extend(f"{idx} 0 obj\n".encode("ascii") + body + b"\nendobj\n")
    xref_pos = len(out)
    out.extend(f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode("ascii"))
    for off in offsets[1:]:
        out.extend(f"{off:010d} 00000 n \n".encode("ascii"))
    out.extend(f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R /Info 4 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n".encode("ascii"))
    return bytes(out)


def build_zip_bytes(entries: list[tuple[str, bytes]], compress_type=zipfile.ZIP_DEFLATED) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=compress_type) as zf:
        for name, data in entries:
            zi = zipfile.ZipInfo(filename=name, date_time=(2026, 1, 1, 0, 0, 0))
            zi.compress_type = compress_type
            zf.writestr(zi, data)
    return buf.getvalue()


def build_docx() -> bytes:
    content_types = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
</Types>"""
    root_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"""
    doc_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
</Relationships>"""
    core_xml = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"
                   xmlns:dc="http://purl.org/dc/elements/1.1/"
                   xmlns:dcterms="http://purl.org/dc/terms/">
  <dc:title>Master Service Agreement</dc:title>
  <dc:creator>BoundParse Legal Fixtures</dc:creator>
  <dc:subject>Commercial Services</dc:subject>
</cp:coreProperties>"""
    header1 = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:r><w:t>CONFIDENTIAL LEGAL AGREEMENT</w:t></w:r></w:p>
</w:hdr>"""
    document = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:body>
    <w:p>
      <w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
      <w:r><w:t>1. Scope of Services</w:t></w:r>
    </w:p>
    <w:p>
      <w:r><w:t>Provider shall deliver document ingestion software subject to explicit resource limits.</w:t></w:r>
    </w:p>
    <w:p>
      <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
      <w:r><w:t>All archives remain isolated inside ephemeral scratch space.</w:t></w:r>
    </w:p>
    <w:tbl>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Milestone</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Fee</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Delivery</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>25000</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    <w:sectPr><w:headerReference w:type="default" r:id="rId1"/></w:sectPr>
  </w:body>
</w:document>"""
    return build_zip_bytes([
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("docProps/core.xml", core_xml),
        ("word/_rels/document.xml.rels", doc_rels),
        ("word/header1.xml", header1),
        ("word/document.xml", document),
    ])


def build_xlsx(sparse: bool = False) -> bytes:
    content_types = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-officedocument.core-properties+xml"/>
</Types>"""
    root_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"""
    wb_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"""
    core = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>Damages Schedule</dc:title>
  <dc:creator>BoundParse Legal Fixtures</dc:creator>
</cp:coreProperties>"""
    wb = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <workbookPr date1904="0"/>
  <sheets>
    <sheet name="Damages" sheetId="1" r:id="rId1"/>
    <sheet name="Summary" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"""
    shared = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="5" uniqueCount="5">
  <si><t>Category</t></si>
  <si><t>Amount</t></si>
  <si><t>Direct Loss</t></si>
  <si><t>Mitigation</t></si>
  <si><t>Total Claimed</t></si>
</sst>"""
    extra_row = '<row r="1048576"><c r="XFD1048576" t="n"><v>99</v></c></row>' if sparse else ''
    sheet1 = f"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
    <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2" t="n"><v>1200</v></c></row>
    <row r="3"><c r="A3" t="s"><v>3</v></c><c r="B3" t="n"><v>300</v></c></row>
    <row r="4"><c r="A4" t="s"><v>4</v></c><c r="B4"><f>SUM(B2:B3)</f><v>1500</v></c></row>
    {extra_row}
  </sheetData>
  <mergeCells count="1"><mergeCell ref="A4:A4"/></mergeCells>
</worksheet>""".encode("utf-8")
    sheet2 = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Reviewed By</t></is></c><c r="B1" t="inlineStr"><is><t>Audit Counsel</t></is></c></row>
  </sheetData>
</worksheet>"""
    return build_zip_bytes([
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("docProps/core.xml", core),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/workbook.xml", wb),
        ("xl/sharedStrings.xml", shared),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/sheet2.xml", sheet2),
    ])


def build_pptx() -> bytes:
    content_types = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>
  <Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>
  <Override PartName="/ppt/slides/slide2.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>
  <Override PartName="/ppt/notesSlides/notesSlide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-officedocument.core-properties+xml"/>
</Types>"""
    root_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"""
    pres_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide2.xml"/>
</Relationships>"""
    slide1_rels = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide" Target="../notesSlides/notesSlide1.xml"/>
</Relationships>"""
    core = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>Board Compliance Briefing</dc:title>
  <dc:creator>BoundParse Legal Fixtures</dc:creator>
</cp:coreProperties>"""
    pres = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <p:sldIdLst>
    <p:sldId id="256" r:id="rId1"/>
    <p:sldId id="257" r:id="rId2"/>
  </p:sldIdLst>
</p:presentation>"""
    slide1 = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <p:cSld><p:spTree>
    <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Q4 Governance Review</a:t></a:r></a:p></p:txBody></p:sp>
    <p:sp><p:nvSpPr><p:cNvPr id="3" name="Subtitle 2"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Bounded ingestion preserves chain of custody.</a:t></a:r></a:p></p:txBody></p:sp>
  </p:spTree></p:cSld>
</p:sld>"""
    slide2 = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <p:cSld><p:spTree>
    <p:sp><p:nvSpPr><p:cNvPr id="4" name="Body 1"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Risk Controls Verified</a:t></a:r></a:p></p:txBody></p:sp>
  </p:spTree></p:cSld>
</p:sld>"""
    notes1 = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <p:cSld><p:spTree>
    <p:sp><p:nvSpPr><p:cNvPr id="10" name="Notes Placeholder"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Speaker note: highlight per-job isolation.</a:t></a:r></a:p></p:txBody></p:sp>
  </p:spTree></p:cSld>
</p:notes>"""
    return build_zip_bytes([
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("docProps/core.xml", core),
        ("ppt/_rels/presentation.xml.rels", pres_rels),
        ("ppt/presentation.xml", pres),
        ("ppt/slides/_rels/slide1.xml.rels", slide1_rels),
        ("ppt/slides/slide1.xml", slide1),
        ("ppt/slides/slide2.xml", slide2),
        ("ppt/notesSlides/notesSlide1.xml", notes1),
    ])


def build_png(width: int = 8, height: int = 8) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raw = b"".join(b"\x00" + (b"\x20\x40\x80" * width) for _ in range(height))
    idat = zlib.compress(raw)
    text_chunk = chunk(b"tEXt", b"Title\x00Exhibit Diagram")
    author_chunk = chunk(b"tEXt", b"Author\x00BoundParse")
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + text_chunk + author_chunk + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def build_minimal_jpeg(width: int = 8, height: int = 8) -> bytes:
    from PIL import Image
    img = Image.new("RGB", (width, height), color=(32, 64, 128))
    buf = io.BytesIO()
    exif = img.getexif()
    exif[0x010E] = "Exhibit Scan"
    exif[0x013B] = "BoundParse Fixtures"
    img.save(buf, format="JPEG", quality=90, exif=exif.tobytes())
    return buf.getvalue()


def build_tar_gz(entries: list[tuple[str, bytes]]) -> bytes:
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tf:
        for name, data in entries:
            ti = tarfile.TarInfo(name=name)
            ti.size = len(data)
            ti.mtime = 1765400000
            ti.mode = 0o644
            tf.addfile(ti, io.BytesIO(data))
    return buf.getvalue()


def main():
    LEGAL_DIR.mkdir(parents=True, exist_ok=True)
    ADV_DIR.mkdir(parents=True, exist_ok=True)

    legal_specs = [
        (
            "01_contract_summary.txt",
            "text/plain",
            b"MUTUAL NON-DISCLOSURE AGREEMENT\n\nSection 1. Confidential Information.\nRecipient agrees to keep disclosed technical specifications confidential.\n\nSigned: Authorized Representative\n",
            ["MUTUAL", "NON-DISCLOSURE", "Confidential", "Representative"],
            {"line_count": 6},
        ),
        (
            "02_policy_utf16le.txt",
            "text/plain",
            b"\xff\xfe" + "COMPLIANCE POLICY\nRetain audit logs for seven years.\n".encode("utf-16-le"),
            ["COMPLIANCE", "POLICY", "Retain", "seven"],
            {"encoding": "utf-16le"},
        ),
        (
            "03_clause_notes.md",
            "text/markdown",
            b"# Retention Standard\n\n## Storage Rules\n\n- Encrypt archives at rest\n- Verify SHA-256 checksums\n\n```text\npolicy=strict\n```\n",
            ["Retention", "Standard", "Encrypt", "SHA-256"],
            {"heading_count": 2},
        ),
        (
            "04_ledger_records.csv",
            "text/csv",
            b'Item,Description,Formula,Amount\n1,"Escrow, Phase 1","=SUM(D2:D3)",1500\n2,"Audit Fee","=100+50",150\n',
            ["Item", "Escrow, Phase 1", "=SUM(D2:D3)", "1500"],
            {"rows": 3, "cols": 4},
        ),
        (
            "05_docket_export.tsv",
            "text/tab-separated-values",
            b"CaseID\tTitle\tStatus\nD-2026-01\tEstate Notice\tFiled\nD-2026-02\tRegulatory Filing\tClosed\n",
            ["CaseID", "D-2026-01", "Regulatory", "Closed"],
            {"rows": 3, "cols": 3},
        ),
        (
            "06_filing_metadata.json",
            "application/json",
            b'{\n  "docket": "2026-BP-001",\n  "parties": ["Alpha Corp", "Beta LLC"],\n  "jurisdiction": "Delaware",\n  "sealed": false\n}\n',
            ["2026-BP-001", "Alpha Corp", "Delaware"],
            {"keys": ["docket", "parties", "jurisdiction", "sealed"]},
        ),
        (
            "07_statutory_notice.xml",
            "application/xml",
            b'<?xml version="1.0" encoding="UTF-8"?>\n<notice id="N-42"><heading>Statutory Notice</heading><body>Pursuant to Section 9, records must remain verifiable.</body></notice>\n',
            ["Statutory Notice", "Section 9", "verifiable"],
            {},
        ),
        (
            "08_terms_of_service.html",
            "text/html",
            b'<!DOCTYPE html><html><head><title>Service Terms</title><meta name="author" content="Legal Ops"><script>window.pwned=1;</script><style>body{color:red}</style></head><body><h1>Terms of Service</h1><p>Read <a href="https://example.org/policy">retention policy</a> carefully.</p><table><tr><th>Tier</th><th>Limit</th></tr><tr><td>Standard</td><td>64 MiB</td></tr></table></body></html>',
            ["Service Terms", "Terms of Service", "retention policy", "64 MiB"],
            {"title": "Service Terms"},
        ),
        (
            "09_master_service_agreement.docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            build_docx(),
            ["CONFIDENTIAL", "Scope of Services", "explicit resource limits", "Delivery", "25000"],
            {"dc:title": "Master Service Agreement", "dc:creator": "BoundParse Legal Fixtures"},
        ),
        (
            "10_damages_schedule.xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            build_xlsx(sparse=False),
            ["Damages", "Direct Loss", "1200", "SUM(B2:B3)", "1500", "Audit Counsel"],
            {"dc:title": "Damages Schedule", "sheets": ["Damages", "Summary"]},
        ),
        (
            "11_board_briefing.pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            build_pptx(),
            ["Q4 Governance Review", "chain of custody", "Risk Controls Verified", "Speaker note"],
            {"dc:title": "Board Compliance Briefing", "slides": 2},
        ),
        (
            "12_compliance_memo.pdf",
            "application/pdf",
            build_pdf(
                [b"BT /F1 12 Tf 72 720 Td (Compliance Memorandum) Tj 0 -20 Td (Every extracted block requires source provenance.) Tj ET"],
                {"Title": "Compliance Memo", "Author": "Legal Compliance"},
            ),
            ["Compliance Memorandum", "source provenance"],
            {"pages": 1, "Title": "Compliance Memo"},
        ),
        (
            "13_hearing_transcript.pdf",
            "application/pdf",
            build_pdf(
                [
                    b"BT /F1 12 Tf 72 720 Td (Page One Opening Statement) Tj ET",
                    b"BT /F1 12 Tf 72 720 Td (Page Two Witness Testimony) Tj ET",
                    b"BT /F1 12 Tf 72 720 Td (Page Three Closing Argument) Tj ET",
                ],
                {"Title": "Hearing Transcript", "Author": "Court Reporter"},
            ),
            ["Page One", "Opening Statement", "Page Two", "Witness Testimony", "Page Three", "Closing Argument"],
            {"pages": 3, "Title": "Hearing Transcript"},
        ),
        (
            "14_compressed_filing.pdf",
            "application/pdf",
            build_compressed_pdf(
                b"BT /F1 11 Tf 72 720 Td (Compressed FlateDecode Stream Filing) Tj 0 -18 Td (Docket reference BP-2026-14.) Tj ET",
                {"Title": "Compressed Filing", "Producer": "BoundParse Fixture Gen"},
            ),
            ["Compressed FlateDecode", "BP-2026-14"],
            {"pages": 1},
        ),
        (
            "15_counsel_correspondence.eml",
            "message/rfc822",
            (
                b"From: counsel@example.org\r\n"
                b"To: compliance@example.org\r\n"
                b"Subject: Exhibit Submission\r\n"
                b"Date: Fri, 11 Dec 2026 10:00:00 +0000\r\n"
                b"Message-ID: <msg-01@example.org>\r\n"
                b"MIME-Version: 1.0\r\n"
                b"Content-Type: multipart/mixed; boundary=\"MIXEDBOUND\"\r\n\r\n"
                b"--MIXEDBOUND\r\n"
                b"Content-Type: multipart/alternative; boundary=\"ALTBOUND\"\r\n\r\n"
                b"--ALTBOUND\r\n"
                b"Content-Type: text/plain; charset=utf-8\r\n\r\n"
                b"Please find the enclosed plain text exhibit notice.\r\n"
                b"--ALTBOUND\r\n"
                b"Content-Type: text/html; charset=utf-8\r\n\r\n"
                b"<html><body><p>Please find the enclosed <b>HTML</b> exhibit notice.</p><script>alert(1)</script></body></html>\r\n"
                b"--ALTBOUND--\r\n"
                b"--MIXEDBOUND\r\n"
                b"Content-Type: text/plain; name=\"exhibit.txt\"\r\n"
                b"Content-Disposition: attachment; filename=\"exhibit.txt\"\r\n\r\n"
                b"Attached evidence item 42.\r\n"
                b"--MIXEDBOUND--\r\n"
            ),
            ["Exhibit Submission", "enclosed plain text exhibit notice", "Attached evidence item 42"],
            {"subject": "Exhibit Submission", "attachments": 1},
        ),
        (
            "16_evidence_bundle.zip",
            "application/zip",
            build_zip_bytes([
                ("memo.txt", b"Bundle root memorandum.\n"),
                ("sub/clause.json", b'{"clause":"7.2","enforceable":true}'),
            ]),
            ["memo.txt", "Bundle root memorandum", "sub/clause.json", "7.2"],
            {"entries": 2},
        ),
        (
            "17_audit_archive.tar.gz",
            "application/gzip",
            build_tar_gz([
                ("manifest.txt", b"Audit package line one.\n"),
                ("notes.md", b"# Audit Notes\nVerified tar.gz child.\n"),
            ]),
            ["manifest.txt", "Audit package line one", "notes.md", "Verified tar.gz child"],
            {"entries": 2},
        ),
        (
            "18_exhibit_diagram.png",
            "image/png",
            build_png(8, 8),
            [],
            {"width": 8, "height": 8, "Title": "Exhibit Diagram"},
        ),
        (
            "19_scan_exhibit.jpg",
            "image/jpeg",
            build_minimal_jpeg(8, 8),
            [],
            {"width": 8, "height": 8},
        ),
        (
            "20_scanned_affidavit.pdf",
            "application/pdf",
            build_pdf(
                [b"q 100 0 0 100 72 600 cm /Im1 Do Q"],
                {"Title": "Scanned Affidavit"},
                extra_objects=[b"<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\nstream\n\x00\xff\xff\x00\nendstream"],
            ),
            [],
            {"pages": 1, "ocr_required": True},
        ),
    ]

    manifest_items = []
    for fname, mime, raw, tokens, meta in legal_specs:
        path = LEGAL_DIR / fname
        path.write_bytes(raw)
        manifest_items.append({
            "id": fname.split(".")[0],
            "path": f"fixtures/legal/{fname}",
            "category": "legal_baseline",
            "size_bytes": len(raw),
            "sha256": sha256_bytes(raw),
            "origin": "synthetic_generated_by_scripts/generate_fixtures.py",
            "license": "Apache-2.0 OR MIT",
            "expected_media_type": mime,
            "expected_tokens": tokens,
            "expected_metadata": meta,
            "known_limitations": ["scan_image_only_requires_optional_ocr"] if meta.get("ocr_required") else [],
        })

    # Adversarial fixtures (only processed under isolation / containment tests)
    adv_specs = [
        ("encrypted.pdf", "application/pdf", build_pdf([b"BT /F1 12 Tf 72 720 Td (Secret) Tj ET"], {"Title": "Encrypted"}, encrypt=True), "encrypted_unsupported"),
        ("truncated.pdf", "application/pdf", b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog", "parse_failure_or_partial"),
        ("zip_bomb_ratio.zip", "application/zip", build_zip_bytes([("zeros.txt", b"\x00" * (2 * 1024 * 1024))]), "expansion_ratio_limit"),
        ("zip_traversal.zip", "application/zip", build_zip_bytes([("../../etc/passwd", b"root:x:0:0:root:/root:/bin/bash\n")]), "path_traversal_rejected"),
        ("xxe_entity.xml", "application/xml", b'<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><doc>&xxe;</doc>', "dtd_entity_forbidden"),
        ("script_xss.html", "text/html", b'<html><head><title>XSS</title></head><body><p>Safe text</p><script>fetch("http://evil.invalid")</script><a href="javascript:alert(1)">click</a></body></html>', "html_neutralized"),
        ("formula_injection.csv", "text/csv", b'Name,Note\nAlice,"=cmd|\'/C calc\'!A0"\nBob,"+1+1"\n', "csv_formula_neutralized"),
        ("deep_json.json", "application/json", (b"[" * 160) + b"1" + (b"]" * 160), "depth_limit_exceeded"),
        ("sparse_sheet.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", build_xlsx(sparse=True), "sparse_coordinate_capped"),
    ]

    # Add tar_symlink.tar
    tar_buf = io.BytesIO()
    with tarfile.open(fileobj=tar_buf, mode="w") as tf:
        ti = tarfile.TarInfo(name="escape_link")
        ti.type = tarfile.SYMTYPE
        ti.linkname = "/etc/passwd"
        tf.addfile(ti)
    adv_specs.append(("tar_symlink.tar", "application/x-tar", tar_buf.getvalue(), "symlink_rejected"))

    # Add polyglot_zip_pdf.bin (PDF header followed by a zip archive)
    poly = build_pdf([b"BT /F1 12 Tf 72 720 Td (Polyglot) Tj ET"], {"Title": "Polyglot"}) + build_zip_bytes([("hidden.txt", b"poly")])
    adv_specs.append(("polyglot_zip_pdf.bin", "application/pdf", poly, "polyglot_ambiguity_diagnostic"))

    for fname, mime, raw, expected_gate in adv_specs:
        path = ADV_DIR / fname
        path.write_bytes(raw)
        manifest_items.append({
            "id": f"adv_{fname.split('.')[0]}",
            "path": f"fixtures/adversarial/{fname}",
            "category": "adversarial",
            "size_bytes": len(raw),
            "sha256": sha256_bytes(raw),
            "origin": "synthetic_generated_by_scripts/generate_fixtures.py",
            "license": "Apache-2.0 OR MIT",
            "expected_media_type": mime,
            "expected_tokens": [],
            "expected_metadata": {"expected_gate": expected_gate},
            "known_limitations": ["hostile_test_fixture_run_isolated_only"],
        })

    manifest = {
        "schema_version": "1.0",
        "generated_by": "scripts/generate_fixtures.py",
        "fixture_count": len(manifest_items),
        "legal_baseline_count": len(legal_specs),
        "adversarial_count": len(adv_specs),
        "items": manifest_items,
    }
    MANIFEST_PATH.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Generated {len(legal_specs)} legal fixtures and {len(adv_specs)} adversarial fixtures -> {MANIFEST_PATH}")


if __name__ == "__main__":
    main()
