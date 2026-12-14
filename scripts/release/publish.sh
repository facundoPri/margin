#!/usr/bin/env bash
# Publishes a directory signed by scripts/release/sign.sh to the public
# margin-releases repository: a GitHub release with the zip (a pre-release,
# never marked latest, for X.Y.Z-beta.N), then the signed appcast.xml, which
# only replaces the feed blob sign.sh extended. Re-running this script (or the
# publish job) finishes a partial publish; it never replaces a public asset.
#
# gh must be allowed to write contents on margin-releases (GH_TOKEN in CI, the
# signed-in user locally). The release notes come from this checkout.
# Usage: scripts/release/publish.sh v0.4.0 dist/release
set -euo pipefail

tag="${1:?usage: publish.sh <tag> <signed dir>}"
dir="${2:?usage: publish.sh <tag> <signed dir>}"
repo=facundoPri/margin-releases
version="${tag#v}"
notes="$(cd "$(dirname "$0")/../.." && pwd)/docs/releases/$version.md"
zip="$(cd "$dir" && ls Margin-"$version"-macos-*.zip)"
base_sha="$(cat "$dir/base-sha")"

sha_of() { shasum -a 256 "$1" | cut -d ' ' -f 1; }

if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
  assets="$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')"
  if grep -qxF "$zip" <<<"$assets"; then
    echo "release $tag already has $zip"
  else
    gh release upload "$tag" "$dir/$zip" --repo "$repo"
  fi
else
  flags=()
  [[ "$version" == *-* ]] && flags=(--prerelease --latest=false)
  gh release create "$tag" "$dir/$zip" --repo "$repo" --target main \
    --title "Margin $version" --notes-file "$notes" ${flags[@]+"${flags[@]}"}
fi

# The feed points at the public download URL: it must serve these exact bytes
# without signing in.
url="https://github.com/$repo/releases/download/$tag/$zip"
check="$(mktemp)"
trap 'rm -f "$check"' EXIT
curl -fsSL --retry 5 --retry-all-errors -o "$check" "$url"
if [[ "$(sha_of "$check")" != "$(sha_of "$dir/$zip")" ]]; then
  echo "publish.sh: $url does not serve the prepared zip" >&2
  exit 1
fi

errors="$(mktemp)"
trap 'rm -f "$check" "$errors"' EXIT
if ! current="$(gh api "repos/$repo/contents/appcast.xml?ref=main" --jq .sha 2>"$errors")"; then
  grep -q 'HTTP 404' "$errors" || { cat "$errors" >&2; exit 1; }
  current=""
fi
new_sha="$(git hash-object "$dir/appcast.xml")"
if [[ "$current" == "$new_sha" ]]; then
  echo "appcast.xml already published"
  exit 0
fi
if [[ "$current" != "$base_sha" ]]; then
  echo "publish.sh: the feed changed since sign.sh read it; run the release again" >&2
  exit 1
fi
args=(-X PUT "repos/$repo/contents/appcast.xml" -f "message=Margin $version" -f branch=main
  -f "content=$(base64 < "$dir/appcast.xml" | tr -d '\n')")
[[ -n "$base_sha" ]] && args+=(-f "sha=$base_sha")
gh api "${args[@]}" --jq .commit.html_url
echo "published $tag: $url"
