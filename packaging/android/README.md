# Android arm64-v8a packaging scaffold

This directory contains the clean-room Gradle packaging for the Android
`arm64-v8a` `NativeActivity` shell. The APK contains **only** the compiled
Rust library (`libtr_app.so`) plus original packaging resources. It contains
**zero game assets**: no `Content/`, XNB, world, player, or save files are
copied into the source tree or APK.

The packaged activity is `android.app.NativeActivity` with
`android.app.lib_name=tr_app`. It requests landscape orientation, handles
orientation/size/ui-mode configuration changes in place, declares Vulkan as
an optional feature (`android.hardware.vulkan.level` 1), requires OpenGL ES
3.0, and requests `android.permission.INTERNET` for multiplayer.

## Prerequisites

- Rust toolchain with the Android target:
  ```sh
  rustup target add aarch64-linux-android
  ```
- Android SDK with **Platform 35** and **Build-Tools 35.x**, exposed through
  `ANDROID_HOME` (or `ANDROID_SDK_ROOT`).
- **Android NDK r26 or newer**, exposed through `ANDROID_NDK_HOME` (or
  installed under `$ANDROID_HOME/ndk/<version>`). The NDK supplies the
  `aarch64-linux-android26-clang` linker for `minSdk = 26`.
- JDK 17+ and **Gradle 8.9+** on `PATH` (or a local `./gradlew` wrapper;
  Android Gradle Plugin 8.7.3 requires Gradle 8.9+).
- A physical or emulated `arm64-v8a` Android 8.0+ (API 26+) device with
  Vulkan/GLES 3 support.

## Building

From the repository root:

```sh
# Validate SDK/NDK/Rust setup and type-check tr-app for Android without Gradle.
tools/build_android.sh --check-only

# Build Rust release cdylib, stage it, and assemble the debug APK.
tools/build_android.sh

# Assemble the release APK (unsigned unless signing is configured separately).
tools/build_android.sh --release

# Forward --features gpu to Cargo once tr-app defines that feature.
tools/build_android.sh --gpu
```

The script runs:

```sh
cargo build -p tr-app --lib --target aarch64-linux-android --release
```

and copies `${CARGO_TARGET_DIR:-target}/aarch64-linux-android/release/libtr_app.so`
to `packaging/android/app/src/main/jniLibs/arm64-v8a/libtr_app.so` before
invoking Gradle `assembleDebug` or `assembleRelease`.

Output paths:

- Debug (debug-signed, directly installable):
  `packaging/android/app/build/outputs/apk/debug/app-debug.apk`
- Release (unsigned by default):
  `packaging/android/app/build/outputs/apk/release/app-release-unsigned.apk`

```sh
adb install -r packaging/android/app/build/outputs/apk/debug/app-debug.apk
```

For a distributable release, sign the release APK with your own keystore
(for example using `apksigner`) or add a release signing config in your local
environment. Never commit keystores or passwords.

The shell library must provide the Android `NativeActivity` entry point and
Vulkan surface wiring through `tr-app`'s platform integration. This scaffold
builds and packages `tr-app` as a `cdylib` and does not add Rust code or
dependencies to the workspace.

## Importing your own `Content/` on-device

Users must supply their own legally owned Terraria **v1.4.6.2** (`curRelease =
329`) desktop installation's `Content/` directory. Do not commit it, bundle
it into the APK, or check it into source control. Only import it locally to
your device, for example into app-private external storage (no storage
permission needed, removed when the app is uninstalled):

```sh
adb shell mkdir -p /sdcard/Android/data/org.terrariarust.app/files
adb push /path/to/your/Content /sdcard/Android/data/org.terrariarust.app/files/
```

This places the files in the app-private external directory:
`/sdcard/Android/data/org.terrariarust.app/files/Content`.

For debuggable builds, you can instead import into the internal app-private
directory (`/data/user/0/org.terrariarust.app/files/Content`) using
`run-as`:

```sh
adb push /path/to/your/Content /data/local/tmp/Content
adb shell run-as org.terrariarust.app mkdir -p files
adb shell run-as org.terrariarust.app rm -rf files/Content
adb shell run-as org.terrariarust.app cp -R /data/local/tmp/Content files/Content
adb shell rm -rf /data/local/tmp/Content
```

A future in-app first-run importer should use the Android Storage Access
Framework to copy a user-selected `Content/` tree into the same app-private
location. Build and tests never read `Content/` or any reference installation
path by default.
