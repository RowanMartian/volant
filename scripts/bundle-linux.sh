#!/bin/bash
# Builds dist/Volant-linux-<machine>.tar.gz. Needs the headers of WebKitGTK and libadwaita
# (libwebkitgtk-6.0-dev and libadwaita-1-dev on Debian and Ubuntu).
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked -p volant
OUT="dist/Volant-linux-$(uname -m)"
rm -rf "$OUT" "$OUT.tar.gz" && mkdir -p "$OUT"
cp "${CARGO_TARGET_DIR:-target}/release/volant" "$OUT/volant"
cp assets/icon.svg "$OUT/volant.svg"
cp linux/app.volant.Volant* linux/install.sh LICENSE "$OUT/"
tar -C dist --owner=0 --group=0 -czf "$OUT.tar.gz" "$(basename "$OUT")"
rm -rf "$OUT"
ls -l "$OUT.tar.gz"
