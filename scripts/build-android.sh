#!/usr/bin/env bash
# Builds the Android APK, plus the app bundle (AAB) for Google Play in release builds.
#
#   scripts/build-android.sh            # preview APK (debug-signed, installs next to the store app)
#   scripts/build-android.sh release    # store build, signed with PARASYNC_KEYSTORE*
#
# Needs: ANDROID_HOME, ANDROID_NDK_HOME, `rustup target add aarch64-linux-android`
# and `cargo install cargo-ndk`.
set -euo pipefail

variant="${1:-preview}"
root="$(cd "$(dirname "$0")/.." && pwd)"
jni="$root/android/app/src/main/jniLibs"

cd "$root"
rm -rf "$jni"
cargo ndk -t arm64-v8a -P 26 -o "$jni" build -p parasync --lib --release
# Only the app library is loaded; dependency cdylibs are statically linked into it.
find "$jni" -name '*.so' ! -name 'libparasync.so' -delete

cd "$root/android"
task="assemble$(tr '[:lower:]' '[:upper:]' <<<"${variant:0:1}")${variant:1}"
tasks=("$task")
# Google Play only takes app bundles.
[ "$variant" = release ] && tasks+=(bundleRelease)
./gradlew "${tasks[@]}" --no-daemon

find "$root/android/app/build/outputs/apk/$variant" -name '*.apk' -print
if [ "$variant" = release ]; then
  find "$root/android/app/build/outputs/bundle/release" -name '*.aab' -print
fi
