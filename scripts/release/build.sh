#!/usr/bin/env bash
# Builds the release for tag v<version> without any secret: dist/release/ gets
# the zip. scripts/release/sign.sh signs it in a separate job, so no build
# script or dependency ever runs next to the key.
# Usage: scripts/release/build.sh v0.4.0
set -euo pipefail

tag="${1:?usage: build.sh <tag>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
unset MARGIN_FEED_URL MARGIN_SPARKLE_PUBLIC_KEY

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ "$tag" != "v$version" ]]; then
  echo "build.sh: tag $tag does not match the Cargo.toml version $version" >&2
  exit 1
fi
notes="docs/releases/$version.md"
if [[ ! -s "$notes" ]]; then
  echo "build.sh: missing release notes $notes" >&2
  exit 1
fi

scripts/bundle.sh
scripts/release/check-bundle.sh dist/Margin.app

out=dist/release
rm -rf "$out"
mkdir -p "$out"
cp dist/Margin-"$version"-macos-*.zip "$out/"
echo "built $out for $tag"
