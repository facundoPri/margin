#!/usr/bin/env bash
# Builds dist/Margin.app (ad-hoc signed, with Sparkle for "Check for
# Updates…") and dist/Margin-<version>-macos-<arch>.zip.
# Usage: scripts/bundle.sh
set -euo pipefail

# Updates: the public feed and the EdDSA key that signs every update and the
# feed itself (scripts/release/sign.sh). Not secrets. QA builds may point
# at a test feed and key; release builds never take the overrides.
feed_url="${MARGIN_FEED_URL:-https://raw.githubusercontent.com/facundoPri/margin-releases/main/appcast.xml}"
public_ed_key="${MARGIN_SPARKLE_PUBLIC_KEY:-Omb0pZ3bvvoadFvWopvZcOv8oGVsI227AGMc4TMNjus=}"

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# The app version is the workspace version (first `version = "..."` in Cargo.toml).
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$version" ]]; then
  echo "bundle.sh: cannot read the version from Cargo.toml" >&2
  exit 1
fi
build="$("$root/scripts/release/build-number.sh" "$version")"

case "$(uname -m)" in
  arm64) arch=arm64 ;;
  x86_64) arch=x86_64 ;;
  *) arch="$(uname -m)" ;;
esac

# Keep the builder's home directory and checkout path out of the binary.
RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home --remap-path-prefix=$root=/margin" \
  cargo build --release --locked -p margin
sparkle="$("$root/scripts/release/sparkle.sh")"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
binary="$target_dir/release/margin"

dist="$root/dist"
app="$dist/Margin.app"
zip="$dist/Margin-$version-macos-$arch.zip"
rm -rf "$app" "$zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"

cp "$binary" "$app/Contents/MacOS/margin"
cp "$root/assets/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# ditto keeps the framework's symlinks and Sparkle's own signatures.
ditto "$sparkle/Sparkle.framework" "$app/Contents/Frameworks/Sparkle.framework"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Margin</string>
  <key>CFBundleExecutable</key>
  <string>margin</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>dev.margin.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Margin</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$build</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
  <key>SUFeedURL</key>
  <string>$feed_url</string>
  <key>SUPublicEDKey</key>
  <string>$public_ed_key</string>
  <key>SUEnableAutomaticChecks</key>
  <false/>
  <key>SUAllowsAutomaticUpdates</key>
  <false/>
  <key>SUAutomaticallyUpdate</key>
  <false/>
  <key>SUEnableSystemProfiling</key>
  <false/>
  <key>SUVerifyUpdateBeforeExtraction</key>
  <true/>
  <key>SURequireSignedFeed</key>
  <true/>
  <key>SUSignedFeedFailureExpirationInterval</key>
  <integer>0</integer>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist" >/dev/null

# Sparkle's helpers keep their own signatures (no --deep, per Sparkle's docs).
codesign --force -s - "$app"
codesign --verify --deep --strict "$app"

ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
echo "built $app"
echo "built $zip"
