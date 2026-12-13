# ParaSync 🥁

A _Guitar Hero_-style drum game for charts made for [Paradiddle](https://paradiddleapp.com) (`.rlrr`).

![ParaSync](docs/screenshot.png)

## Download

- [Releases](https://github.com/androettop/parasync/releases) for Linux, Windows, macOS and Android
- [Google Play](https://play.google.com/store/apps/details?id=com.androettop.parasync)

## Features

- 3D or flat highway with every Paradiddle instrument and lanes you can reorder
- MIDI kits (USB or Bluetooth) with scoring and a best score per difficulty
- Practice panel (`S`): difficulty, playback speed without changing the pitch, timing
- Latency calibration for the screen and the kit
- Song servers: type the domain of a compatible server or use a [YAML config](https://gist.github.com/androettop/14209d11f2c3f0d16d19774c0c16f90e)
- English and Spanish

## Development

Written in Rust with [GPUI](https://www.gpui.rs).

```sh
cargo run --release                  # desktop
cargo test                           # tests
scripts/build-android.sh             # Android APK (needs the Android SDK/NDK and cargo-ndk)
```

On Linux install `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libasound2-dev libfontconfig-dev libfreetype-dev`.

Commits follow [Conventional Commits](https://www.conventionalcommits.org). Every push to `master` publishes a release with [semantic-release](https://semantic-release.gitbook.io): `feat` bumps the minor version, `fix` the patch.

## Disclaimer

Not affiliated with Paradiddle. ParaSync only reads a compatible song format.
