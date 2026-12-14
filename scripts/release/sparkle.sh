#!/usr/bin/env bash
# Prints the directory of the pinned Sparkle distribution (Sparkle.framework,
# bin/sign_update, bin/generate_appcast), downloading and checking it once.
# Usage: dir="$(scripts/release/sparkle.sh)"
set -euo pipefail

version=2.10.1
sha256=1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27

root="$(cd "$(dirname "$0")/../.." && pwd)"
dir="${CARGO_TARGET_DIR:-$root/target}/sparkle/$version"
if [[ ! -f "$dir/.verified" ]]; then
  rm -rf "$dir"
  mkdir -p "$dir"
  archive="$dir.tar.xz"
  curl -fsSL --retry 3 -o "$archive" \
    "https://github.com/sparkle-project/Sparkle/releases/download/$version/Sparkle-$version.tar.xz"
  if [[ "$(shasum -a 256 "$archive" | cut -d ' ' -f 1)" != "$sha256" ]]; then
    echo "sparkle.sh: Sparkle-$version.tar.xz does not match its pinned sha256" >&2
    rm -f "$archive"
    exit 1
  fi
  tar -xf "$archive" -C "$dir"
  rm -f "$archive"
  touch "$dir/.verified"
fi
echo "$dir"
