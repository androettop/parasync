# Changelog

## [0.7.1](https://github.com/androettop/parasync/compare/app-v0.7.0...app-v0.7.1) (2026-12-28)

### Bug Fixes

* **android:** target Android 16 and build the Google Play bundle ([8c46e37](https://github.com/androettop/parasync/commit/8c46e3775194405115ec0921e4041989d16e3e35))

## [0.7.0](https://github.com/androettop/parasync/compare/app-v0.6.0...app-v0.7.0) (2026-12-13)

### Features

* **player:** light up the lane of every pad hit on the kit ([914d2ca](https://github.com/androettop/parasync/commit/914d2ca25e3e8b1141cd9e1234bf344cf40fe4aa))

## [0.6.0](https://github.com/androettop/parasync/compare/app-v0.5.2...app-v0.6.0) (2026-12-13)

### Features

* **player:** add a debug overlay with the frame rate and timings ([f6b0b0d](https://github.com/androettop/parasync/commit/f6b0b0d78817ad44eb8c19e25a85922f9e412f49))

### Performance Improvements

* **app:** stop drawing the screens hidden behind the player ([423215b](https://github.com/androettop/parasync/commit/423215bbc023b04cf3786b4f2af5928ef0b7e11b))
* **player:** draw the highway with sprites instead of paths ([7de30f1](https://github.com/androettop/parasync/commit/7de30f1d4c0be78fc3b798ad621bf6b700097abe))

## [0.5.2](https://github.com/androettop/parasync/compare/app-v0.5.1...app-v0.5.2) (2026-12-13)

### Bug Fixes

* **android:** open in full screen and keep the screen awake only while playing ([afb45fb](https://github.com/androettop/parasync/commit/afb45fba63ec09bdabb261201976e6b1e3f41cfb))
* **audio:** keep the notes in place when pausing ([8ed1b7f](https://github.com/androettop/parasync/commit/8ed1b7f2ae1554472ef51e75d4808b39b215c524))
* **chart:** find the instrument of each note through the kit of the chart ([2f7b471](https://github.com/androettop/parasync/commit/2f7b4711a6d837bb90c329f8d132ef3dd9858c92))
* **player:** show more of the cover behind the highway ([3d75657](https://github.com/androettop/parasync/commit/3d75657384803b81b83168f01dff3de6fe6d2af4))
* **player:** start the chart at its calibration offset in the audio ([60ec605](https://github.com/androettop/parasync/commit/60ec605fb4d5c9166d4388eac5b39e93a3526128))

### Performance Improvements

* **player:** draw the highway in a single GPU pass ([d42ebe0](https://github.com/androettop/parasync/commit/d42ebe0f29baed4fdda74a313b2b97aadf86d493))

## [0.5.1](https://github.com/androettop/parasync/compare/app-v0.5.0...app-v0.5.1) (2026-12-13)

### Bug Fixes

* **audio:** build on macOS, where the output stream can not change threads ([1e5cfc0](https://github.com/androettop/parasync/commit/1e5cfc08c1efa7e94567206e438d4f238ae7568c))

## [0.5.0](https://github.com/androettop/parasync/compare/app-v0.4.9...app-v0.5.0) (2026-12-13)

### Features

* **calibration:** add latency calibration ([989b0f3](https://github.com/androettop/parasync/commit/989b0f3d9989b8d1fa1483ad1ad1256102d94d04))
* **calibration:** offer the calibration before the first song ([4a6f087](https://github.com/androettop/parasync/commit/4a6f087746f0db6e9895e8c96697688feb5875be))
* **core:** add chart format, library, song servers, downloads and audio engine ([d38a4b0](https://github.com/androettop/parasync/commit/d38a4b01c11f3cbd8367ffa3a56aabde8c864d09))
* **i18n:** translate the app to Spanish ([77ebd5e](https://github.com/androettop/parasync/commit/77ebd5ea6fd9a5b863ba9d496b37a061e100be72))
* **midi:** add MIDI kits, local scores and practice controls ([3e010c6](https://github.com/androettop/parasync/commit/3e010c6e446dc69595c35bd7138fc4cb29d2c395))
* **player:** draw notes in perspective and clip them at the far edge ([b261966](https://github.com/androettop/parasync/commit/b26196644c1e2a66367dfae9213c2a6b27f769f3))
* **player:** draw the receptors in perspective ([e3ef7e8](https://github.com/androettop/parasync/commit/e3ef7e88caacc08bcbaa82ae97012e1a9b2b0267))
* rewrite the app in native Rust with GPUI ([03ea8d2](https://github.com/androettop/parasync/commit/03ea8d28509f1dcd75acff0b1ecd542a71a47828))

### Bug Fixes

* **android:** let the system handle the volume keys ([b75a415](https://github.com/androettop/parasync/commit/b75a415629da5ed98d8b9d8cc9660e4606692fba))
* **android:** stop the YAML editor from crashing ([a5aae51](https://github.com/androettop/parasync/commit/a5aae519103e98cab71aab0c82bd0294dc5a12a9))
* **player:** stop taps from reaching the library and fit narrow screens ([f94f354](https://github.com/androettop/parasync/commit/f94f354baccdc03847686120afc304da72f67b1f))
* remove the msgpackr serializer from responses ([d8ea580](https://github.com/androettop/parasync/commit/d8ea5804083d17883f4eb76c4946d0947b35183e))
