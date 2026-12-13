# ParaSync 🥁

**ParaSync** is a _Guitar Hero_-style rhythm app for drums.

It plays songs made for the VR drumming app [Paradiddle](https://paradiddleapp.com) (`.rlrr` charts).

<img width="1336" height="1115" alt="ParaSync" src="https://github.com/user-attachments/assets/a349cd02-548a-45e6-9751-6e2af3dad0e5" />

## 🎮 Download

Download the latest version [here](https://github.com/androettop/parasync/releases).

The Android version is available in the [Google Play Store](https://play.google.com/store/apps/details?id=com.androettop.parasync).

## 🧩 Features

- ⚡ Drum-focused highway with a 3D perspective, beat lines and hit effects.
- 🥁 Every instrument Paradiddle charts can use: kick, snare, hi-hat, toms, crashes, chinas, splashes, rides, cowbell, tambourine, triangle, bongos, timpani, gong and mallet percussion.
- ↔️ Lanes can be rearranged, from Settings or right from the player.
- 🎹 MIDI kits over USB or Bluetooth: hits are scored and each difficulty keeps its best score. Every pad can be mapped to an instrument.
- 🐢 Practice panel while playing (`S`): difficulty, playback speed without changing the pitch, timing and lane order.
- ⏱️ Latency calibration for the screen and the kit.
- 🌍 English and Spanish.
- 🎧 Song and drum stems are mixed natively; mute the drums to play along.
- 📂 Library with search, `.zip` import and covers.
- 🌐 Browse and download songs from a song server. Use any server that implements the standard song API by typing its domain (for example `sampleapi.com`), or write your own [YAML configuration](https://gist.github.com/androettop/14209d11f2c3f0d16d19774c0c16f90e).

## 🛠️ Building

ParaSync is written in Rust with [GPUI](https://www.gpui.rs).

```
crates/
  parasync-core/   charts, library, song servers, downloads and the audio engine (no UI)
  parasync/        the GPUI app: screens, widgets, player
android/           Gradle project that packages the native library
```

Desktop (Linux needs `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libasound2-dev libfontconfig-dev libfreetype-dev`):

```
cargo run --release
cargo test -p parasync-core
```

Android (needs the Android SDK and NDK, `rustup target add aarch64-linux-android` and `cargo install cargo-ndk`):

```
scripts/build-android.sh            # preview APK, installs next to the store version
scripts/build-android.sh release    # signed with PARASYNC_KEYSTORE, PARASYNC_KEYSTORE_PASSWORD, PARASYNC_KEY_ALIAS, PARASYNC_KEY_PASSWORD
```

Translations live in `crates/parasync/locales`; `cargo test -p parasync` checks that every language has the same keys.

Releases: add the version to `CHANGELOG.md` and push a tag such as `app-v0.5.0`; the release workflow publishes it with the builds of every platform.

## 📢 Disclaimer

This project is **not affiliated with Paradiddle** in any way.

This app only uses a song format compatible with Paradiddle.
