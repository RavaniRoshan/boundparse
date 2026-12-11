#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-0.1.0}"
ARCH="$(uname -m)"
TARGET="${ARCH}-unknown-linux-gnu"
PKG="boundparse-${VERSION}-${TARGET}"
OUT_DIR="$ROOT/dist/artifacts"
STAGE="$OUT_DIR/$PKG"

echo "[1/5] Building release binaries (--locked)..."
cargo build --release --locked --bin boundparse --bin boundparse-worker

echo "[2/5] Regenerating SPDX SBOM & third-party license notices..."
python3 "$ROOT/scripts/generate_sbom_and_notices.py"

echo "[3/5] Staging offline release package $PKG..."
rm -rf "$STAGE"
mkdir -p "$STAGE/schemas/v1" "$STAGE/docs" "$STAGE/deploy"
cp "$ROOT/target/release/boundparse" "$STAGE/"
cp "$ROOT/target/release/boundparse-worker" "$STAGE/"
strip "$STAGE/boundparse" "$STAGE/boundparse-worker" || true
cp "$ROOT/README.md" "$ROOT/CHANGELOG.md" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE/"
cp "$ROOT/schemas/v1/"*.json "$STAGE/schemas/v1/"
cp "$ROOT/docs/compatibility/"*.md "$STAGE/docs/"
cp "$ROOT/docs/security/"*.md "$STAGE/docs/"
cp "$ROOT/deploy/"* "$STAGE/deploy/"
cp "$ROOT/dist/sbom.spdx.json" "$STAGE/sbom.spdx.json"

TARBALL="$OUT_DIR/${PKG}.tar.gz"
tar -C "$OUT_DIR" --sort=name --mtime="@1765411200" --owner=0 --group=0 --numeric-owner -czf "$TARBALL" "$PKG"
rm -rf "$STAGE"

echo "[4/5] Computing SHA256SUMS..."
(cd "$OUT_DIR" && sha256sum "${PKG}.tar.gz" > SHA256SUMS)
cat "$OUT_DIR/SHA256SUMS"

echo "[5/5] Offline tarball unpack & execution smoke test..."
SMOKE_DIR="$(mktemp -d)"
trap 'rm -rf "$SMOKE_DIR"' EXIT
tar -C "$SMOKE_DIR" -xzf "$TARBALL"
(
  cd "$SMOKE_DIR/$PKG"
  env -i PATH="/usr/bin:/bin" ./boundparse --version
  env -i PATH="/usr/bin:/bin" ./boundparse doctor || true
  env -i PATH="/usr/bin:/bin" ./boundparse extract "$ROOT/fixtures/legal/09_master_service_agreement.docx" --format json | grep -Eq '"status":[[:space:]]*"complete"'
)
echo "PACKAGING_SMOKE_PASS: $TARBALL"
