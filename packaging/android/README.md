# Android arm64-v8a packaging

This directory contains the clean-room Gradle packaging and standalone APK
layout for the Android `arm64-v8a` `NativeActivity` shell. The APK contains
**only** the compiled Rust library (`libtr_app.so`) plus original packaging
resources. It contains **zero game assets**: no `Content/`, XNB, world, player,
or save files are copied into the source tree or APK.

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
- Android SDK with **Platform 35** and **Build-Tools 35+**, exposed through
  `ANDROID_HOME` (or `ANDROID_SDK_ROOT`).
- **Android NDK r27 or newer**, exposed through `ANDROID_NDK_HOME` (or
  installed under `$ANDROID_HOME/ndk/<version>`). The NDK supplies the
  `aarch64-linux-android26-clang` linker for `minSdk = 26` and 16 KB page
  alignment.
- JDK 17+ (`java` and `keytool` on `PATH`) and `zip`.
- For the Gradle path only: Gradle 8.9+ on `PATH` (or a local `./gradlew`
  wrapper; Android Gradle Plugin 8.7.3 requires Gradle 8.9+).
- A physical or emulated `arm64-v8a` Android 8.0+ (API 26+) device with
  Vulkan/GLES 3 support.

## Building

### Fast 100% offline APK build (no Gradle or Maven downloads)

This mode packages and signs the APK directly with the SDK's `aapt2`,
`zip -0`, `zipalign -P 16`, and `apksigner`, using a cached local debug
keystore at `.local/android-apk/debug.keystore`. It never contacts Maven
Central, so it is unaffected by HTTP 429 rate limits or network outages.

```sh
# Required for the Vulkan/GPU shell; omit --gpu for the non-GPU library.
./tools/build_android.sh --gpu --offline-apk
```

It compiles `libtr_app.so` for `aarch64-linux-android`:

```sh
cargo build -p tr-app --lib --target aarch64-linux-android --release --features gpu
```

and writes the 16 KB page-aligned, v2 + v3 signed debug APK to:

```text
.local/android-apk/terraria-rust-arm64-debug.apk
```

The temporary manifest copy injects `package="org.terrariarust.app"` without
modifying the tracked AGP 8+ `AndroidManifest.xml`. The library is stored
uncompressed (`zip -0`) and aligned with `zipalign -f -P 16 4`. The output is
verified with `apksigner verify`.

### Gradle build (debug or release)

```sh
# Build Rust release cdylib, stage it, and assemble the debug APK.
./tools/build_android.sh --gpu

# Assemble the release APK (unsigned unless signing is configured separately).
./tools/build_android.sh --gpu --release

# Validate SDK/NDK/Rust setup and type-check tr-app for Android without Gradle.
./tools/build_android.sh --check-only
```

Gradle output paths:

- Debug (debug-signed, directly installable):
  `packaging/android/app/build/outputs/apk/debug/app-debug.apk`
- Release (unsigned by default):
  `packaging/android/app/build/outputs/apk/release/app-release-unsigned.apk`

If Gradle fails (for example, Maven Central returns HTTP 429), the script
prints an offline-build hint. You can also retry with automatic fallback:

```sh
./tools/build_android.sh --gpu --auto-fallback
```

For a distributable release, sign the release APK with your own keystore
(for example using `apksigner`) or add a release signing config in your local
environment. Never commit keystores or passwords.

## Installing on an arm64 Android phone

Enable USB debugging and connect the device, then install the offline APK:

```sh
adb install -r .local/android-apk/terraria-rust-arm64-debug.apk
```

For the Gradle debug build, use:

```sh
adb install -r packaging/android/app/build/outputs/apk/debug/app-debug.apk
```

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

The shell library must provide the Android `NativeActivity` entry point and
Vulkan surface wiring through `tr-app`'s platform integration. This scaffold
builds and packages `tr-app` as a `cdylib` and does not add Rust code or
dependencies to the workspace.
