#!/usr/bin/env bash
# Prints CFBundleVersion for a Margin version, the number Sparkle compares: it
# grows with the version. MAJOR.MINOR.PATCH → MAJOR*10^6 + MINOR*10^4 +
# PATCH*100 + 99, and a MAJOR.MINOR.PATCH-beta.N pre-release ends in N
# instead of 99. Anything else is rejected.
# Usage: scripts/release/build-number.sh 0.4.0-beta.2   → 40002
set -euo pipefail

version="${1:?usage: build-number.sh <version>}"
re='^([0-9]+)\.([0-9]+)\.([0-9]+)(-beta\.([0-9]+))?$'
if [[ ! "$version" =~ $re ]] || ((10#${BASH_REMATCH[2]} > 99 || 10#${BASH_REMATCH[3]} > 99)) \
  || { [[ -n "${BASH_REMATCH[4]}" ]] && ((10#${BASH_REMATCH[5]} < 1 || 10#${BASH_REMATCH[5]} > 98)); }; then
  echo "build-number.sh: version $version must be X.Y.Z or X.Y.Z-beta.N (Y, Z ≤ 99, 1 ≤ N ≤ 98)" >&2
  exit 1
fi
echo $((10#${BASH_REMATCH[1]} * 1000000 + 10#${BASH_REMATCH[2]} * 10000 + 10#${BASH_REMATCH[3]} * 100 + 10#${BASH_REMATCH[5]:-99}))
