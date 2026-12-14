#!/usr/bin/env bash
# Fails when tracked files could expose personal material in this public
# repository: images or media outside the places product art lives, product
# captures without a version label, or absolute home-directory paths.
# Feedback captures and recordings belong outside the repository; product
# captures are retaken with invented content (see docs/screenshots).
# Usage: scripts/check-tree.sh
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
media='\.(png|jpe?g|gif|webp|avif|heic|tiff?|bmp|pdf|mov|mp4|m4v|webm|mkv|avi)$'
while IFS= read -r file; do
  case "$file" in
    assets/* | site/public/*) ;;
    docs/screenshots/v[0-9]*/margin-[0-9]*-*.png) ;;
    *)
      echo "check-tree: $file: images and media go in assets/, site/public/ or docs/screenshots/v<version>/margin-<version>-<shot>.png" >&2
      fail=1
      ;;
  esac
done < <(git ls-files | grep -iE "$media" || true)

if git grep -nIE '/Users/[A-Za-z0-9._-]+|/home/[a-z_][a-z0-9_-]*/' -- . ':!scripts/check-tree.sh'; then
  echo "check-tree: absolute home-directory paths above; use ~ or a placeholder" >&2
  fail=1
fi

exit "$fail"
