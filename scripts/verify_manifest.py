#!/usr/bin/env python3
"""Verify fixtures/manifest.json SHA-256 digests and sizes."""
import hashlib, json, pathlib, sys

root = pathlib.Path(__file__).resolve().parent.parent
manifest = json.loads((root / "fixtures" / "manifest.json").read_text(encoding="utf-8"))
errors = 0
for item in manifest["items"]:
    p = root / item["path"]
    if not p.is_file():
        print(f"MISSING: {item['path']}", file=sys.stderr)
        errors += 1
        continue
    data = p.read_bytes()
    if len(data) != item["size_bytes"]:
        print(f"SIZE MISMATCH: {item['path']}", file=sys.stderr)
        errors += 1
    digest = hashlib.sha256(data).hexdigest()
    if digest != item["sha256"]:
        print(f"SHA256 MISMATCH: {item['path']}", file=sys.stderr)
        errors += 1
if errors:
    sys.exit(1)
print(f"Verified {len(manifest['items'])} fixtures ({manifest['legal_baseline_count']} legal, {manifest['adversarial_count']} adversarial) OK.")
