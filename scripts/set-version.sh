#!/usr/bin/env bash
# Sets the app version everywhere it is stored. Used by the release workflow.
#
#   scripts/set-version.sh 1.2.3
set -euo pipefail

version="$1"
IFS=. read -r major minor patch <<<"$version"
root="$(cd "$(dirname "$0")/.." && pwd)"

# Workspace version, inherited by every crate.
sed -i "0,/^version = \".*\"/s//version = \"$version\"/" "$root/Cargo.toml"
cargo update --workspace --offline --manifest-path "$root/Cargo.toml" 2>/dev/null ||
  cargo update --workspace --manifest-path "$root/Cargo.toml"

# Android: versionCode must always grow.
gradle="$root/android/app/build.gradle.kts"
sed -i "s/versionName = \".*\"/versionName = \"$version\"/" "$gradle"
sed -i "s/versionCode = [0-9]*/versionCode = $((major * 100000 + minor * 1000 + patch))/" "$gradle"
