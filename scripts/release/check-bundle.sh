#!/usr/bin/env bash
# Checks a built Margin.app before it ships: valid signatures, Sparkle
# embedded, updates only on request with signed feeds and archives, a numeric
# build, and no path from the builder's home directory in the binary.
# Usage: scripts/release/check-bundle.sh dist/Margin.app
set -euo pipefail

app="${1:?usage: check-bundle.sh <Margin.app>}"
plist="$app/Contents/Info.plist"
fail() { echo "check-bundle.sh: $*" >&2; exit 1; }
value() { /usr/libexec/PlistBuddy -c "Print :$1" "$2" 2>/dev/null || true; }

codesign --verify --deep --strict "$app" || fail "invalid code signature"
framework="$app/Contents/Frameworks/Sparkle.framework"
[[ "$(value CFBundleShortVersionString "$framework/Resources/Info.plist")" == 2.10.1 ]] \
  || fail "Sparkle.framework 2.10.1 is not embedded"
[[ -L "$framework/Sparkle" ]] || fail "Sparkle.framework lost its symlinks"

expect() { [[ "$(value "$1" "$plist")" == "$2" ]] || fail "$1 must be $2"; }
expect SUEnableAutomaticChecks false
expect SUAllowsAutomaticUpdates false
expect SUAutomaticallyUpdate false
expect SUEnableSystemProfiling false
expect SUVerifyUpdateBeforeExtraction true
expect SURequireSignedFeed true
expect SUSignedFeedFailureExpirationInterval 0
[[ "$(value SUFeedURL "$plist")" == https://* ]] || fail "SUFeedURL must be https"
[[ -n "$(value SUPublicEDKey "$plist")" ]] || fail "SUPublicEDKey is missing"
[[ "$(value CFBundleVersion "$plist")" =~ ^[0-9]+$ ]] || fail "CFBundleVersion must be a number"

if grep -aqF "$HOME/" "$app/Contents/MacOS/margin"; then
  fail "the binary contains paths under $HOME"
fi
echo "bundle ok: $app"
