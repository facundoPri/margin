#!/usr/bin/env bash
# Renders every icon file from the drawn sources (macOS only). assets/icon.svg
# is the app icon; assets/icon-small.svg is its 16 and 32 px simplification;
# assets/menubar.svg is the menu bar template glyph.
#   assets/AppIcon.icns                   the app icon
#   assets/MenuBarTemplate.png, @2x       menu bar glyph at 18 and 36 px
#   site/public/favicon.svg               a copy of the small version
#   site/public/favicon-32.png            browser tab fallback
#   site/public/apple-touch-icon.png      180 px, iOS home screen
#   site/public/og.png                    1280x640 social image, scripts/og.html
#                                         screenshotted with headless Chrome
# Needs Xcode command line tools (swiftc, iconutil) and Google Chrome; set
# CHROME to another Chrome or Chromium binary if it lives elsewhere.
# Usage: scripts/make-icon.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
svg="$root/assets/icon.svg"
small="$root/assets/icon-small.svg"
out="$root/assets/AppIcon.icns"
public="$root/site/public"
chrome="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if [[ ! -x "$chrome" ]]; then
  echo "Chrome not found at $chrome; set CHROME to a Chrome or Chromium binary" >&2
  exit 1
fi

swiftc -O -o "$work/render-svg" "$root/scripts/render-svg.swift"

iconset="$work/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    pixels=$((size * scale))
    name="icon_${size}x${size}"
    [[ $scale == 2 ]] && name="${name}@2x"
    src="$svg"
    ((pixels <= 32)) && src="$small"
    "$work/render-svg" "$src" "$iconset/$name.png" "$pixels"
  done
done
iconutil -c icns -o "$out" "$iconset"
echo "wrote $out"

"$work/render-svg" "$root/assets/menubar.svg" "$root/assets/MenuBarTemplate.png" 18
"$work/render-svg" "$root/assets/menubar.svg" "$root/assets/MenuBarTemplate@2x.png" 36
echo "wrote $root/assets/MenuBarTemplate.png, MenuBarTemplate@2x.png"

mkdir -p "$public"
cp "$small" "$public/favicon.svg"
"$work/render-svg" "$small" "$public/favicon-32.png" 32
"$work/render-svg" "$svg" "$public/apple-touch-icon.png" 180
echo "wrote $public/favicon.svg, favicon-32.png, apple-touch-icon.png"

mkdir -p "$work/og"
cp "$root/scripts/og.html" "$work/og/og.html"
cp "$svg" "$work/og/icon.svg"
"$chrome" --headless=new --disable-gpu --hide-scrollbars --no-first-run \
  --user-data-dir="$work/chrome" --force-device-scale-factor=1 \
  --window-size=1280,640 --screenshot="$public/og.png" \
  "file://$work/og/og.html" >/dev/null 2>&1
echo "wrote $public/og.png"
