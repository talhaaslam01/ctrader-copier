#!/usr/bin/env bash
# Packages the portable Linux build: target/release/copier-desktop + README
# into dist-portable/cTrader-Copier-<version>-portable-linux-x64.tar.gz with a
# SHA-256 checksum file. Run after `npx tauri build` (bundling is off).
set -euo pipefail
version="${1:?usage: scripts/package-portable-linux.sh <version>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
name="cTrader-Copier-$version-portable-linux-x64"
out="$root/dist-portable"
stage="$out/$name"

rm -rf "$stage" "$out/$name.tar.gz" "$out/$name.tar.gz.sha256"
mkdir -p "$stage"
install -m 755 "$root/target/release/copier-desktop" "$stage/ctrader-copier"
install -m 644 "$root/packaging/linux/README.txt" "$stage/README.txt"
tar -C "$out" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "Packaged $out/$name.tar.gz ($(cut -d' ' -f1 < "$out/$name.tar.gz.sha256"))"
