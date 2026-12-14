#!/usr/bin/env bash
# Signs a directory made by scripts/release/build.sh. The build job runs third
# party build scripts, so only the zip comes from it: the tag, version, build
# number and release notes come from this checkout. Checks the zip carries
# them and the app's SUPublicEDKey matches the key, extends the current public feed with the new build
# (versions only grow; X.Y.Z-beta.N goes to the beta channel), signs the zip
# and the feed with generate_appcast, then verifies both. Adds appcast.xml and
# base-sha (the feed blob it extends) for scripts/release/publish.sh.
#
# The EdDSA private key (base64 seed) comes from $SPARKLE_ED_PRIVATE_KEY and is
# only ever written to the stdin of the signing tools.
# Usage: SPARKLE_ED_PRIVATE_KEY=… scripts/release/sign.sh v0.4.0 <built dir>
set -euo pipefail

tag="${1:?usage: sign.sh <tag> <built dir>}"
dir="${2:?usage: sign.sh <tag> <built dir>}"
: "${SPARKLE_ED_PRIVATE_KEY:?SPARKLE_ED_PRIVATE_KEY is not set}"
releases_repo=facundoPri/margin-releases
export TZ=UTC

root="$(cd "$(dirname "$0")/../.." && pwd)"
sparkle="$("$root/scripts/release/sparkle.sh")"
ed25519() { swift "$root/scripts/release/ed25519.swift" "$@"; }
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)"
if [[ "$tag" != "v$version" ]]; then
  echo "sign.sh: tag $tag does not match the Cargo.toml version $version" >&2
  exit 1
fi
expected_build="$("$root/scripts/release/build-number.sh" "$version")"
notes="$root/docs/releases/$version.md"
[[ -s "$notes" ]] || { echo "sign.sh: missing release notes $notes" >&2; exit 1; }
zip_name="$(cd "$dir" && ls Margin-"$version"-macos-*.zip)"

plist="$(mktemp)"
work="$(mktemp -d)"
trap 'rm -rf "$plist" "$work"' EXIT
unzip -p "$dir/$zip_name" Margin.app/Contents/Info.plist > "$plist"
build="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$plist")"
public_key="$(/usr/libexec/PlistBuddy -c 'Print :SUPublicEDKey' "$plist")"
if [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")" != "$version" \
  || "$build" != "$expected_build" ]]; then
  echo "sign.sh: $zip_name is not version $version (build $expected_build)" >&2
  exit 1
fi
if [[ "$(printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | ed25519 public-key)" != "$public_key" ]]; then
  echo "sign.sh: SPARKLE_ED_PRIVATE_KEY does not match SUPublicEDKey in the app" >&2
  exit 1
fi

# The current feed and its blob sha (publish.sh replaces exactly that blob).
feed_api="https://api.github.com/repos/$releases_repo/contents/appcast.xml?ref=main"
auth=()
[[ -n "${GH_TOKEN:-}" ]] && auth=(-H @-)
status="$(printf 'Authorization: Bearer %s\n' "${GH_TOKEN:-}" \
  | curl -sS -o "$work/appcast.xml" -w '%{http_code}' -H 'Accept: application/vnd.github.raw' ${auth[@]+"${auth[@]}"} "$feed_api")"
case "$status" in
  200)
    git hash-object "$work/appcast.xml" > "$dir/base-sha"
    ;;
  404)
    rm -f "$work/appcast.xml"
    : > "$dir/base-sha"
    ;;
  *) echo "sign.sh: reading the current feed failed with HTTP $status" >&2; exit 1 ;;
esac

# Versions only grow: Sparkle offers the highest sparkle:version.
if [[ -f "$work/appcast.xml" ]]; then
  python3 - "$work/appcast.xml" "$build" <<'PY'
import sys, xml.etree.ElementTree as ET
ns = {"sparkle": "http://www.andymatuschak.org/xml-namespaces/sparkle"}
versions = [int(v.text) for v in ET.parse(sys.argv[1]).getroot().iterfind(".//item/sparkle:version", ns)]
build = int(sys.argv[2])
if versions and build <= max(versions):
    sys.exit(f"sign.sh: build {build} is not above the feed's highest build {max(versions)}")
PY
fi

cp "$dir/$zip_name" "$work/$zip_name"
cp "$notes" "$work/${zip_name%.zip}.md"
channel=()
[[ "$version" == *-* ]] && channel=(--channel beta)
printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | "$sparkle/bin/generate_appcast" \
  --ed-key-file - \
  --download-url-prefix "https://github.com/$releases_repo/releases/download/$tag/" \
  --embed-release-notes \
  --maximum-deltas 0 \
  ${channel[@]+"${channel[@]}"} \
  "$work"

# Check the new item and the feed, independently of generate_appcast.
signature="$(python3 - "$work/appcast.xml" "$zip_name" "$build" <<'PY'
import sys, xml.etree.ElementTree as ET
ns = {"sparkle": "http://www.andymatuschak.org/xml-namespaces/sparkle"}
attr = "{http://www.andymatuschak.org/xml-namespaces/sparkle}edSignature"
for item in ET.parse(sys.argv[1]).getroot().iterfind(".//item", ns):
    if item.findtext("sparkle:version", namespaces=ns) == sys.argv[3]:
        url = item.find("enclosure").get("url")
        assert url.endswith("/" + sys.argv[2]), url
        print(item.find("enclosure").get(attr))
        break
else:
    sys.exit("sign.sh: the new build is missing from the appcast")
PY
)"
ed25519 verify "$public_key" "$work/$zip_name" "$signature"
printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | "$sparkle/bin/sign_update" --verify --ed-key-file - "$work/appcast.xml"

cp "$work/appcast.xml" "$dir/appcast.xml"
echo "signed $dir for $tag (build $build${channel[*]+, ${channel[*]}})"
