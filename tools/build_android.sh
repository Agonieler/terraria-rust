#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: tools/build_android.sh [OPTIONS]

Build the clean-room Android arm64-v8a NativeActivity APK scaffold.

Options:
  --check-only  Validate the Android/Rust environment and run
                `cargo check -p tr-app --lib --target aarch64-linux-android`
                without building or running Gradle.
  --gpu         Forward `--features gpu` to Cargo (the `gpu` feature must be
                declared by tr-app).
  --debug       Assemble the debug APK with Gradle `assembleDebug` (default).
  --release     Assemble the release APK with Gradle `assembleRelease`.
  -h, --help    Show this help and exit.

Environment:
  ANDROID_HOME                  Android SDK root (falls back to ANDROID_SDK_ROOT).
  ANDROID_NDK_HOME              Android NDK r26+ root (falls back to
                                ANDROID_NDK_ROOT, then $ANDROID_HOME/ndk/*).
  CARGO_TARGET_DIR              Optional Cargo target directory (default: target).
  CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
                                Optional linker override; otherwise the NDK
                                aarch64-linux-android26-clang is used.
EOF
}

CHECK_ONLY=0
USE_GPU=0
BUILD_VARIANT="debug"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --check-only)
            CHECK_ONLY=1
            ;;
        --gpu)
            USE_GPU=1
            ;;
        --debug)
            BUILD_VARIANT="debug"
            ;;
        --release)
            BUILD_VARIANT="release"
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# --- Android SDK -----------------------------------------------------------
SDK_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$SDK_HOME" ]]; then
    echo "error: ANDROID_HOME (or ANDROID_SDK_ROOT) is not set." >&2
    exit 1
fi
if [[ ! -d "$SDK_HOME" ]]; then
    echo "error: Android SDK directory does not exist: $SDK_HOME" >&2
    exit 1
fi
SDK_HOME="$(cd -- "$SDK_HOME" && pwd)"
export ANDROID_HOME="$SDK_HOME"

if [[ ! -d "$SDK_HOME/platforms/android-35" ]]; then
    echo "error: Android SDK platform 35 not found under $SDK_HOME/platforms/android-35" >&2
    echo "       Install it with: sdkmanager 'platforms;android-35'" >&2
    exit 1
fi

BUILD_TOOLS_DIR=""
for candidate in "$SDK_HOME"/build-tools/35.*; do
    if [[ -d "$candidate" ]]; then
        BUILD_TOOLS_DIR="$candidate"
        break
    fi
done
if [[ -z "$BUILD_TOOLS_DIR" ]]; then
    echo "error: Android SDK Build-Tools 35.x not found under $SDK_HOME/build-tools" >&2
    echo "       Install it with: sdkmanager 'build-tools;35.0.0'" >&2
    exit 1
fi

# --- Rust toolchain and target --------------------------------------------
if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo was not found on PATH." >&2
    exit 1
fi
if ! command -v rustup >/dev/null 2>&1; then
    echo "error: rustup was not found on PATH." >&2
    exit 1
fi
if ! INSTALLED_TARGETS="$(rustup target list --installed 2>/dev/null)"; then
    echo "error: failed to query installed rustup targets." >&2
    exit 1
fi
if ! grep -Fxq "aarch64-linux-android" <<<"$INSTALLED_TARGETS"; then
    echo "error: Rust target aarch64-linux-android is not installed." >&2
    echo "       Install it with: rustup target add aarch64-linux-android" >&2
    exit 1
fi

# --- Android NDK -----------------------------------------------------------
NDK_HOME=""
if [[ -n "${ANDROID_NDK_HOME:-}" ]]; then
    if [[ ! -d "$ANDROID_NDK_HOME" ]]; then
        echo "error: ANDROID_NDK_HOME does not exist: $ANDROID_NDK_HOME" >&2
        exit 1
    fi
    NDK_HOME="$(cd -- "$ANDROID_NDK_HOME" && pwd)"
elif [[ -n "${ANDROID_NDK_ROOT:-}" ]]; then
    if [[ ! -d "$ANDROID_NDK_ROOT" ]]; then
        echo "error: ANDROID_NDK_ROOT does not exist: $ANDROID_NDK_ROOT" >&2
        exit 1
    fi
    NDK_HOME="$(cd -- "$ANDROID_NDK_ROOT" && pwd)"
elif [[ -d "$SDK_HOME/ndk" ]]; then
    NDK_CANDIDATE="$(find "$SDK_HOME/ndk" -mindepth 1 -maxdepth 1 -type d -print 2>/dev/null | LC_ALL=C sort | tail -n 1 || true)"
    if [[ -n "$NDK_CANDIDATE" ]]; then
        NDK_HOME="$NDK_CANDIDATE"
    fi
fi

NDK_REVISION=""
if [[ -z "$NDK_HOME" ]]; then
    if [[ "$CHECK_ONLY" -eq 1 ]]; then
        echo "note: Android NDK not configured; cargo check needs no linker." >&2
        echo "      Set ANDROID_NDK_HOME (NDK r26+) before building an APK." >&2
    else
        echo "error: Android NDK not found. Install NDK r26+ and set ANDROID_NDK_HOME," >&2
        echo "       or place it under $SDK_HOME/ndk/." >&2
        exit 1
    fi
else
    if [[ -f "$NDK_HOME/source.properties" ]]; then
        NDK_REVISION="$(awk -F= '/^Pkg[.]Revision/{gsub(/[ \r]/, "", $2); print $2; exit}' "$NDK_HOME/source.properties" 2>/dev/null || true)"
    fi
    if [[ -n "$NDK_REVISION" ]]; then
        NDK_MAJOR="${NDK_REVISION%%.*}"
        if [[ "$NDK_MAJOR" =~ ^[0-9]+$ && "$NDK_MAJOR" -lt 26 ]]; then
            echo "error: Android NDK r$NDK_REVISION is too old; NDK r26 or newer is required." >&2
            exit 1
        fi
    fi

    PREBUILT_ROOT="$NDK_HOME/toolchains/llvm/prebuilt"
    PREBUILT_TAG=""
    case "$(uname -s)" in
        Linux)
            if [[ -d "$PREBUILT_ROOT/linux-x86_64/bin" ]]; then
                PREBUILT_TAG="linux-x86_64"
            elif [[ -d "$PREBUILT_ROOT/linux-aarch64/bin" ]]; then
                PREBUILT_TAG="linux-aarch64"
            fi
            ;;
        Darwin)
            if [[ -d "$PREBUILT_ROOT/darwin-arm64/bin" ]]; then
                PREBUILT_TAG="darwin-arm64"
            elif [[ -d "$PREBUILT_ROOT/darwin-x86_64/bin" ]]; then
                PREBUILT_TAG="darwin-x86_64"
            fi
            ;;
        MINGW*|MSYS*|CYGWIN*|Windows_NT)
            if [[ -d "$PREBUILT_ROOT/windows-x86_64/bin" ]]; then
                PREBUILT_TAG="windows-x86_64"
            fi
            ;;
    esac
    if [[ -z "$PREBUILT_TAG" && -d "$PREBUILT_ROOT" ]]; then
        for prebuilt_bin in "$PREBUILT_ROOT"/*/bin; do
            if [[ -x "$prebuilt_bin/aarch64-linux-android26-clang" ]]; then
                PREBUILT_TAG="$(basename "$(dirname "$prebuilt_bin")")"
                break
            fi
        done
    fi

    if [[ -z "$PREBUILT_TAG" || ! -x "$PREBUILT_ROOT/$PREBUILT_TAG/bin/aarch64-linux-android26-clang" ]]; then
        echo "error: NDK toolchain aarch64-linux-android26-clang not found under $PREBUILT_ROOT" >&2
        exit 1
    fi

    NDK_BIN="$PREBUILT_ROOT/$PREBUILT_TAG/bin"
    export ANDROID_NDK_HOME="$NDK_HOME"
    export CC_aarch64_linux_android="$NDK_BIN/aarch64-linux-android26-clang"
    export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"
    export RANLIB_aarch64_linux_android="$NDK_BIN/llvm-ranlib"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="${CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER:-$NDK_BIN/aarch64-linux-android26-clang}"
fi

echo "Android SDK: $SDK_HOME (platform android-35, build-tools $(basename "$BUILD_TOOLS_DIR"))"
if [[ -n "$NDK_HOME" ]]; then
    echo "Android NDK: $NDK_HOME${NDK_REVISION:+ (r$NDK_REVISION)}"
else
    echo "Android NDK: not configured (check-only)"
fi

# --- Check-only mode -------------------------------------------------------
if [[ "$CHECK_ONLY" -eq 1 ]]; then
    CHECK_ARGS=(check -p tr-app --lib --target aarch64-linux-android)
    if [[ "$USE_GPU" -eq 1 ]]; then
        CHECK_ARGS+=(--features gpu)
    fi
    echo "Running cargo ${CHECK_ARGS[*]}"
    cargo "${CHECK_ARGS[@]}"
    echo "Environment validation and cargo check passed."
    exit 0
fi

# --- Build Rust cdylib for Android arm64 ----------------------------------
BUILD_ARGS=(build -p tr-app --lib --target aarch64-linux-android --release)
if [[ "$USE_GPU" -eq 1 ]]; then
    BUILD_ARGS+=(--features gpu)
fi
echo "Running cargo ${BUILD_ARGS[*]}"
cargo "${BUILD_ARGS[@]}"

if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    TARGET_DIR="$ROOT/target"
elif [[ "$CARGO_TARGET_DIR" = /* ]]; then
    TARGET_DIR="$CARGO_TARGET_DIR"
else
    TARGET_DIR="$ROOT/$CARGO_TARGET_DIR"
fi

RUST_LIB="$TARGET_DIR/aarch64-linux-android/release/libtr_app.so"
if [[ ! -f "$RUST_LIB" ]]; then
    echo "error: expected Rust cdylib not found: $RUST_LIB" >&2
    exit 1
fi

JNI_LIB_DIR="$ROOT/packaging/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$JNI_LIB_DIR"
cp -f "$RUST_LIB" "$JNI_LIB_DIR/libtr_app.so"
echo "Copied $RUST_LIB"
echo "    to $JNI_LIB_DIR/libtr_app.so"

# --- Assemble APK with Gradle ---------------------------------------------
ANDROID_PROJECT="$ROOT/packaging/android"
if [[ "$BUILD_VARIANT" == "release" ]]; then
    GRADLE_TASK="assembleRelease"
    APK_DIR="app/build/outputs/apk/release"
else
    GRADLE_TASK="assembleDebug"
    APK_DIR="app/build/outputs/apk/debug"
fi

if [[ -x "$ANDROID_PROJECT/gradlew" ]]; then
    GRADLE_CMD=("$ANDROID_PROJECT/gradlew")
elif command -v gradle >/dev/null 2>&1; then
    GRADLE_CMD=(gradle)
else
    echo "error: Gradle not found. Install Gradle 8.9+ (required by AGP 8.7.3)." >&2
    exit 1
fi

echo "Running ${GRADLE_CMD[*]} $GRADLE_TASK in $ANDROID_PROJECT"
(cd "$ANDROID_PROJECT" && "${GRADLE_CMD[@]}" --console=plain "$GRADLE_TASK")
echo "APK output directory: $ANDROID_PROJECT/$APK_DIR"
if [[ "$BUILD_VARIANT" == "release" ]]; then
    echo "Release APKs are unsigned unless a signing config is added."
fi
