#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Package the Linux x64 build into dist/glintova-linux-x64(.tar.gz).
#
# libmpv is NOT bundled: install the distribution package at runtime
# (Ubuntu 24.04+: `sudo apt install libmpv2`, which provides libmpv.so.2).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$repo_root/target/release/glintova"
out="$repo_root/dist/glintova-linux-x64"

if [[ ! -x "$bin" ]]; then
    echo "error: $bin not found; run 'cargo build --release' first" >&2
    exit 1
fi

rm -rf "$out"
mkdir -p "$out"
cp "$bin" "$out/glintova"
for f in README.md LICENSE THIRD_PARTY_NOTICES.md CONTRIBUTING.md SECURITY.md; do
    if [[ -f "$repo_root/$f" ]]; then cp "$repo_root/$f" "$out/"; fi
done
# README logo (the app icon itself is embedded in the binary).
mkdir -p "$out/assets"
cp "$repo_root/assets/logo.png" "$out/assets/"
# README screenshots (keeps README image links valid in the archive).
if [[ -d "$repo_root/docs/screenshots" ]]; then
    mkdir -p "$out/docs/screenshots"
    cp "$repo_root"/docs/screenshots/*.png "$out/docs/screenshots/"
fi
chmod +x "$out/glintova"
tar -C "$repo_root/dist" -czf "$repo_root/dist/glintova-linux-x64.tar.gz" glintova-linux-x64

echo "Packaged: $out"
echo "Archive:  $repo_root/dist/glintova-linux-x64.tar.gz"
