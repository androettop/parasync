# gpui-mobile

Copy of https://github.com/itsbalamurali/gpui-mobile at
`391d8b5bf9803020cf6eba09c5d0758d21fd17f5` (only `src/`, `Cargo.toml` and the
Apache-2.0 license), used through `[patch]` in the workspace `Cargo.toml`.

Changes:

- `src/android/jni.rs`: volume keys are reported as unhandled so Android adjusts
  the media volume instead of the app swallowing them.
