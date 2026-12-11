#!/usr/bin/env python3
"""Generate SPDX 2.3 JSON SBOM (`dist/sbom.spdx.json`) and `THIRD_PARTY_NOTICES.md`
deterministically from `cargo metadata --format-version 1 --locked` without network calls.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SBOM_OUT = ROOT / "dist" / "sbom.spdx.json"
NOTICES_OUT = ROOT / "THIRD_PARTY_NOTICES.md"


def load_cargo_metadata() -> dict[str, object]:
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
        text=True,
    )
    return json.loads(out)


def build_artifacts() -> tuple[str, str]:
    meta = load_cargo_metadata()
    packages = sorted(meta["packages"], key=lambda p: (p["name"], p["version"]))

    first_party = []
    third_party = []
    spdx_packages = []
    relationships = [
        {
            "spdxElementId": "SPDXRef-DOCUMENT",
            "relationshipType": "DESCRIBES",
            "relatedSpdxElement": "SPDXRef-Root-BoundParse",
        }
    ]

    for pkg in packages:
        name = pkg["name"]
        version = pkg["version"]
        lic = pkg.get("license") or "NOASSERTION"
        manifest = pkg.get("manifest_path", "")
        is_local = str(ROOT) in manifest
        spdx_id = "SPDXRef-" + hashlib.sha256(f"{name}@{version}".encode()).hexdigest()[:16]

        entry = {
            "SPDXID": spdx_id,
            "name": name,
            "versionInfo": version,
            "downloadLocation": pkg.get("repository") or "NOASSERTION",
            "filesAnalyzed": False,
            "licenseConcluded": lic,
            "licenseDeclared": lic,
            "supplier": "Organization: BoundParse" if is_local else "NOASSERTION",
        }
        spdx_packages.append(entry)

        if is_local:
            first_party.append((name, version, lic))
            relationships.append(
                {
                    "spdxElementId": "SPDXRef-Root-BoundParse",
                    "relationshipType": "CONTAINS",
                    "relatedSpdxElement": spdx_id,
                }
            )
        else:
            third_party.append((name, version, lic, pkg.get("repository") or ""))
            relationships.append(
                {
                    "spdxElementId": "SPDXRef-Root-BoundParse",
                    "relationshipType": "DEPENDS_ON",
                    "relatedSpdxElement": spdx_id,
                }
            )

    spdx_doc = {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": "boundparse-0.1.0",
        "documentNamespace": "https://boundparse.dev/spdx/boundparse-0.1.0",
        "creationInfo": {
            "created": "2026-12-11T00:00:00Z",
            "creators": ["Tool: boundparse-generate-sbom-0.1.0"],
        },
        "packages": [
            {
                "SPDXID": "SPDXRef-Root-BoundParse",
                "name": "boundparse",
                "versionInfo": "0.1.0",
                "downloadLocation": "NOASSERTION",
                "filesAnalyzed": False,
                "licenseConcluded": "MIT OR Apache-2.0",
                "licenseDeclared": "MIT OR Apache-2.0",
            },
            *spdx_packages,
        ],
        "relationships": relationships,
    }

    sbom_str = json.dumps(spdx_doc, indent=2) + "\n"

    # Summarize unique licenses across third-party crates
    lic_counts: dict[str, int] = {}
    for _, _, lic, _ in third_party:
        lic_counts[lic] = lic_counts.get(lic, 0) + 1

    lines = [
        "# Third-Party Dependency & License Inventory",
        "",
        "Generated cleanly from `cargo metadata --format-version 1 --locked`.",
        "",
        f"- **First-party workspace crates:** {len(first_party)} (`MIT OR Apache-2.0`)",
        f"- **Resolved third-party crates:** {len(third_party)}",
        "",
        "## License Distribution",
        "",
        "| SPDX License Expression | Crate Count |",
        "| :--- | ---: |",
    ]
    for lic, count in sorted(lic_counts.items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"| `{lic}` | {count} |")

    lines.extend(
        [
            "",
            "## Full Resolved Crate List",
            "",
            "| Crate | Version | License | Source / Repository |",
            "| :--- | :--- | :--- | :--- |",
        ]
    )
    for name, version, lic, repo in third_party:
        lines.append(f"| `{name}` | `{version}` | `{lic}` | {repo or '-'} |")

    notices_str = "\n".join(lines) + "\n"
    return sbom_str, notices_str


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true", help="Fail if generated files differ on disk")
    args = parser.parse_args()

    sbom_str, notices_str = build_artifacts()
    if args.check:
        if not SBOM_OUT.is_file() or SBOM_OUT.read_text() != sbom_str:
            print(f"Mismatch in {SBOM_OUT}", file=sys.stderr)
            sys.exit(1)
        if not NOTICES_OUT.is_file() or NOTICES_OUT.read_text() != notices_str:
            print(f"Mismatch in {NOTICES_OUT}", file=sys.stderr)
            sys.exit(1)
        print("SBOM and THIRD_PARTY_NOTICES.md match locked Cargo metadata.")
        return

    SBOM_OUT.parent.mkdir(parents=True, exist_ok=True)
    SBOM_OUT.write_text(sbom_str)
    NOTICES_OUT.write_text(notices_str)
    print(f"Generated {SBOM_OUT} and {NOTICES_OUT}")


if __name__ == "__main__":
    main()
