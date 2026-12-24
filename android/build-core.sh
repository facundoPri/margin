#!/usr/bin/env bash
# Builds the Rust core for Android (arm64) and copies it where Gradle packs it.
# Usage: build-core.sh <jniLibs folder>
#
# The linker is the NDK's clang, found under $ANDROID_HOME/ndk (the newest);
# set CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER to use another one.
set -euo pipefail
out="$1/arm64-v8a"
cd "$(dirname "$0")/.."

if [ -z "${CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER:-}" ]; then
  linker=$(ls -d "${ANDROID_HOME:?set ANDROID_HOME}"/ndk/*/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android29-clang 2>/dev/null | sort -V | tail -1)
  [ -n "$linker" ] || { echo "build-core: no NDK under $ANDROID_HOME/ndk" >&2; exit 1; }
  export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$linker"
fi

target="${CARGO_TARGET_DIR:-target}"
RUSTFLAGS="-C strip=symbols -C link-arg=-Wl,-z,max-page-size=16384" \
  cargo build -p margin-android --release --target aarch64-linux-android
mkdir -p "$out"
cp "$target/aarch64-linux-android/release/libmargin_core.so" "$out/"
