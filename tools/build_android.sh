#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: tools/build_android.sh [OPTIONS]

Build the clean-room Android arm64-v8a NativeActivity APK.

Options:
  --check-only    Validate the Android/Rust environment and run
                  `cargo check -p tr-app --lib --target aarch64-linux-android`
                  without building an APK or running Gradle.
  --gpu           Forward `--features gpu` to Cargo (the `gpu` feature must be
                  declared by tr-app).
  --debug         Package the debug variant (default).
  --release       Package the release variant. Gradle builds unsigned release
                  APKs unless a signing config is added; offline mode signs
                  the release APK with the local debug keystore for sideloading.
  --offline-apk   Skip Gradle/Maven entirely and package the APK offline with
                  aapt2 + zip -0 + zipalign -P 16 + apksigner (v2 + v3).
                  Outputs `.local/android-apk/terraria-rust-arm64-debug.apk`.
  --auto-fallback Try Gradle first; if Gradle is missing or fails (for example
                  Maven Central returns HTTP 429), automatically fall back to
                  offline APK packaging.
  -h, --help      Show this help and exit.

Environment:
  ANDROID_HOME                  Android SDK root (falls back to ANDROID_SDK_ROOT).
  ANDROID_NDK_HOME              Android NDK r27+ root (falls back to
                                ANDROID_NDK_ROOT, then $ANDROID_HOME/ndk/*).
  CARGO_TARGET_DIR              Optional Cargo target directory (default: target).
  CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
                                Optional linker override; otherwise the NDK
                                aarch64-linux-android26-clang is used.

Offline packaging additionally requires `zip`, `keytool` (JDK 17+), and the
SDK build-tools aapt2/zipalign/apksigner plus platforms/android-35/android.jar.
EOF
}

CHECK_ONLY=0
USE_GPU=0
BUILD_VARIANT="debug"
OFFLINE_APK=0
AUTO_FALLBACK=0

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
        --offline-apk)
            OFFLINE_APK=1
            ;;
        --auto-fallback)
            AUTO_FALLBACK=1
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

ANDROID_PACKAGE="org.terrariarust.app"
ANDROID_MIN_SDK=26
ANDROID_TARGET_SDK=35
APP_VERSION_CODE=1
APP_VERSION_NAME="0.1.0"
OFFLINE_APK_DIR="$ROOT/.local/android-apk"
DEBUG_KEYSTORE="$OFFLINE_APK_DIR/debug.keystore"
OFFLINE_WORK_DIR=""
ZIP_BIN=""
KEYTOOL_BIN=""

cleanup_offline_work() {
    if [[ -n "$OFFLINE_WORK_DIR" && -d "$OFFLINE_WORK_DIR" ]]; then
        rm -rf -- "$OFFLINE_WORK_DIR"
    fi
}
trap cleanup_offline_work EXIT

latest_named_entry() {
    local root="$1" best="" candidate name
    for candidate in "$root"/*; do
        [[ -d "$candidate" ]] || continue
        name="$(basename "$candidate")"
        if [[ -z "$best" ]] || [[ "$(printf '%s\n%s\n' "$best" "$name" | LC_ALL=C sort -t. -k1,1n -k2,2n -k3,3n -k4,4n | tail -n 1)" == "$name" ]]; then
            best="$name"
        fi
    done
    printf '%s\n' "$best"
}

offline_hint_command() {
    local cmd="tools/build_android.sh"
    if [[ "$USE_GPU" -eq 1 ]]; then
        cmd+=" --gpu"
    fi
    if [[ "$BUILD_VARIANT" == "release" ]]; then
        cmd+=" --release"
    fi
    cmd+=" --offline-apk"
    printf '%s\n' "$cmd"
}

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

PLATFORM_DIR="$SDK_HOME/platforms/android-$ANDROID_TARGET_SDK"
ANDROID_JAR="$PLATFORM_DIR/android.jar"
if [[ ! -d "$PLATFORM_DIR" || ! -f "$ANDROID_JAR" ]]; then
    echo "error: Android SDK platform $ANDROID_TARGET_SDK not found under $PLATFORM_DIR" >&2
    echo "       Install it with: sdkmanager 'platforms;android-$ANDROID_TARGET_SDK'" >&2
    exit 1
fi

BUILD_TOOLS_VERSION="$(latest_named_entry "$SDK_HOME/build-tools")"
BUILD_TOOLS_DIR=""
if [[ -n "$BUILD_TOOLS_VERSION" ]]; then
    BUILD_TOOLS_DIR="$SDK_HOME/build-tools/$BUILD_TOOLS_VERSION"
fi
if [[ -z "$BUILD_TOOLS_DIR" || ! -d "$BUILD_TOOLS_DIR" ]]; then
    echo "error: Android SDK Build-Tools 35+ not found under $SDK_HOME/build-tools" >&2
    echo "       Install it with: sdkmanager 'build-tools;35.0.0'" >&2
    exit 1
fi
BUILD_TOOLS_MAJOR="${BUILD_TOOLS_VERSION%%.*}"
if [[ "$BUILD_TOOLS_MAJOR" =~ ^[0-9]+$ && "$BUILD_TOOLS_MAJOR" -lt 35 ]]; then
    echo "error: Android SDK Build-Tools 35+ is required (found $BUILD_TOOLS_VERSION)." >&2
    echo "       Install it with: sdkmanager 'build-tools;35.0.0'" >&2
    exit 1
fi

AAPT2="$BUILD_TOOLS_DIR/aapt2"
ZIPALIGN="$BUILD_TOOLS_DIR/zipalign"
APKSIGNER="$BUILD_TOOLS_DIR/apksigner"
for required_tool in "$AAPT2" "$ZIPALIGN" "$APKSIGNER"; do
    if [[ ! -x "$required_tool" ]]; then
        echo "error: required Android build-tool is missing or not executable: $required_tool" >&2
        exit 1
    fi
done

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
    NDK_VERSION="$(latest_named_entry "$SDK_HOME/ndk")"
    if [[ -n "$NDK_VERSION" ]]; then
        NDK_HOME="$SDK_HOME/ndk/$NDK_VERSION"
    fi
fi

NDK_REVISION=""
NDK_BIN=""
if [[ -z "$NDK_HOME" ]]; then
    if [[ "$CHECK_ONLY" -eq 1 ]]; then
        echo "note: Android NDK not configured; cargo check needs no linker." >&2
        echo "      Set ANDROID_NDK_HOME (NDK r27+) before building an APK." >&2
    else
        echo "error: Android NDK not found. Install NDK r27+ and set ANDROID_NDK_HOME," >&2
        echo "       or place it under $SDK_HOME/ndk/." >&2
        exit 1
    fi
else
    if [[ -f "$NDK_HOME/source.properties" ]]; then
        NDK_REVISION="$(awk -F= '/^Pkg[.]Revision/{gsub(/[ \r]/, "", $2); print $2; exit}' "$NDK_HOME/source.properties" 2>/dev/null || true)"
    fi
    if [[ -n "$NDK_REVISION" ]]; then
        NDK_MAJOR="${NDK_REVISION%%.*}"
        if [[ "$NDK_MAJOR" =~ ^[0-9]+$ && "$NDK_MAJOR" -lt 27 ]]; then
            echo "error: Android NDK r$NDK_REVISION is too old; NDK r27 or newer is required for 16 KB page support." >&2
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
    # Android 15+ supports 16 KB pages; make the ELF LOAD segments 16 KB-aligned
    # as well as aligning the uncompressed .so in the APK with zipalign -P 16.
    PAGE_ALIGN_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:+$CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS }$PAGE_ALIGN_RUSTFLAGS"
fi

echo "Android SDK: $SDK_HOME (platform android-$ANDROID_TARGET_SDK, build-tools $BUILD_TOOLS_VERSION)"
if [[ -n "$NDK_HOME" ]]; then
    echo "Android NDK: $NDK_HOME${NDK_REVISION:+ (r$NDK_REVISION)}"
else
    echo "Android NDK: not configured (check-only)"
fi

resolve_offline_tools() {
    if ! command -v zip >/dev/null 2>&1; then
        echo "error: 'zip' is required for offline APK packaging but was not found on PATH." >&2
        exit 1
    fi
    ZIP_BIN="$(command -v zip)"

    if command -v keytool >/dev/null 2>&1; then
        KEYTOOL_BIN="$(command -v keytool)"
    elif [[ -n "${JAVA_HOME:-}" && -x "$JAVA_HOME/bin/keytool" ]]; then
        KEYTOOL_BIN="$JAVA_HOME/bin/keytool"
    else
        echo "error: 'keytool' is required for offline APK signing but was not found (install JDK 17+)." >&2
        exit 1
    fi

    for required_tool in "$AAPT2" "$ZIPALIGN" "$APKSIGNER" "$ANDROID_JAR"; do
        if [[ ! -f "$required_tool" && ! -x "$required_tool" ]]; then
            echo "error: required offline packaging file is missing: $required_tool" >&2
            exit 1
        fi
    done
    for required_tool in "$AAPT2" "$ZIPALIGN" "$APKSIGNER"; do
        if [[ ! -x "$required_tool" ]]; then
            echo "error: required offline packaging tool is not executable: $required_tool" >&2
            exit 1
        fi
    done
}

build_offline_apk_from_lib() {
    local rust_lib="$1"
    local manifest_src="$ROOT/packaging/android/app/src/main/AndroidManifest.xml"
    local res_dir="$ROOT/packaging/android/app/src/main/res"
    local work_dir output_name final_apk link_args verify_output

    resolve_offline_tools

    if [[ ! -f "$manifest_src" ]]; then
        echo "error: AndroidManifest.xml not found: $manifest_src" >&2
        exit 1
    fi
    if [[ ! -d "$res_dir" ]]; then
        echo "error: Android resources directory not found: $res_dir" >&2
        exit 1
    fi

    mkdir -p "$OFFLINE_APK_DIR"
    work_dir="$(mktemp -d "$OFFLINE_APK_DIR/work.XXXXXX")"
    OFFLINE_WORK_DIR="$work_dir"

    echo "Packaging APK offline with aapt2 + zip -0 + zipalign -P 16 + apksigner"

    # Inject package="org.terrariarust.app" into a temporary copy only; the
    # tracked Gradle/AGP 8+ manifest intentionally omits the package attribute.
    awk -v pkg="$ANDROID_PACKAGE" '
        BEGIN { injected = 0 }
        {
            if (!injected && $0 ~ /<manifest([[:space:]]|>)/) {
                if ($0 ~ /package[[:space:]]*=/) {
                    injected = 1
                } else {
                    sub(/<manifest/, "<manifest package=\"" pkg "\"")
                    injected = 1
                }
            }
            print
        }
    ' "$manifest_src" > "$work_dir/AndroidManifest.xml"
    if ! grep -Fq "package=\"$ANDROID_PACKAGE\"" "$work_dir/AndroidManifest.xml"; then
        echo "error: failed to inject package=\"$ANDROID_PACKAGE\" into temporary AndroidManifest.xml" >&2
        exit 1
    fi

    echo "Compiling Android resources with aapt2..."
    "$AAPT2" compile --dir "$res_dir" -o "$work_dir/compiled-res.zip"

    link_args=(
        link
        -o "$work_dir/base.apk"
        -I "$ANDROID_JAR"
        --manifest "$work_dir/AndroidManifest.xml"
        --min-sdk-version "$ANDROID_MIN_SDK"
        --target-sdk-version "$ANDROID_TARGET_SDK"
        --version-code "$APP_VERSION_CODE"
        --version-name "$APP_VERSION_NAME"
    )
    if [[ "$BUILD_VARIANT" == "debug" ]]; then
        link_args+=(--debug-mode)
    fi
    link_args+=("$work_dir/compiled-res.zip")
    "$AAPT2" "${link_args[@]}"

    echo "Adding lib/arm64-v8a/libtr_app.so uncompressed (zip -0)..."
    mkdir -p "$work_dir/stage/lib/arm64-v8a"
    cp -f "$rust_lib" "$work_dir/stage/lib/arm64-v8a/libtr_app.so"
    cp -f "$work_dir/base.apk" "$work_dir/unaligned.apk"
    (
        cd "$work_dir/stage"
        "$ZIP_BIN" -0 -q "$work_dir/unaligned.apk" "lib/arm64-v8a/libtr_app.so"
    )

    echo "Aligning APK to 16 KB pages with zipalign -f -P 16 4..."
    "$ZIPALIGN" -f -P 16 4 "$work_dir/unaligned.apk" "$work_dir/aligned.apk"
    "$ZIPALIGN" -c -P 16 4 "$work_dir/aligned.apk"

    if [[ ! -s "$DEBUG_KEYSTORE" ]]; then
        echo "Generating local debug keystore: $DEBUG_KEYSTORE"
        "$KEYTOOL_BIN" -genkeypair \
            -keystore "$DEBUG_KEYSTORE" \
            -storetype PKCS12 \
            -storepass android \
            -keypass android \
            -alias androiddebugkey \
            -keyalg RSA \
            -keysize 2048 \
            -validity 10000 \
            -dname "CN=Android Debug,O=Android,C=US" \
            -noprompt >/dev/null
    fi

    if [[ "$BUILD_VARIANT" == "release" ]]; then
        output_name="terraria-rust-arm64-release.apk"
    else
        output_name="terraria-rust-arm64-debug.apk"
    fi
    final_apk="$OFFLINE_APK_DIR/$output_name"
    rm -f "$final_apk" "$final_apk.idsig"

    echo "Signing APK with cached debug keystore (v2 + v3)..."
    "$APKSIGNER" sign \
        --ks "$DEBUG_KEYSTORE" \
        --ks-key-alias androiddebugkey \
        --ks-pass pass:android \
        --key-pass pass:android \
        --v1-signing-enabled false \
        --v2-signing-enabled true \
        --v3-signing-enabled true \
        --v4-signing-enabled false \
        --out "$final_apk" \
        "$work_dir/aligned.apk"

    echo "Verifying APK signature with apksigner verify..."
    if ! verify_output="$("$APKSIGNER" verify --verbose "$final_apk" 2>&1)"; then
        printf '%s\n' "$verify_output" >&2
        echo "error: apksigner verify failed for $final_apk" >&2
        rm -f "$final_apk"
        exit 1
    fi
    printf '%s\n' "$verify_output"
    if ! grep -Fq "APK Signature Scheme v2): true" <<<"$verify_output" ||
        ! grep -Fq "APK Signature Scheme v3): true" <<<"$verify_output"; then
        echo "error: APK is missing required v2/v3 signature verification." >&2
        rm -f "$final_apk"
        exit 1
    fi

    echo "Offline APK ready: $final_apk"
    if [[ "$BUILD_VARIANT" == "release" ]]; then
        echo "note: release APK is signed with the local debug keystore; use your own key for distribution."
    fi
}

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

if [[ "$OFFLINE_APK" -eq 1 ]]; then
    resolve_offline_tools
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

if [[ "$OFFLINE_APK" -eq 1 ]]; then
    build_offline_apk_from_lib "$RUST_LIB"
    exit 0
fi

# --- Assemble APK with Gradle ---------------------------------------------
ANDROID_PROJECT="$ROOT/packaging/android"
if [[ "$BUILD_VARIANT" == "release" ]]; then
    GRADLE_TASK="assembleRelease"
    APK_DIR="app/build/outputs/apk/release"
else
    GRADLE_TASK="assembleDebug"
    APK_DIR="app/build/outputs/apk/debug"
fi

GRADLE_CMD=()
if [[ -x "$ANDROID_PROJECT/gradlew" ]]; then
    GRADLE_CMD=("$ANDROID_PROJECT/gradlew")
elif command -v gradle >/dev/null 2>&1; then
    GRADLE_CMD=(gradle)
fi

if [[ "${#GRADLE_CMD[@]}" -eq 0 ]]; then
    if [[ "$AUTO_FALLBACK" -eq 1 ]]; then
        echo "warning: Gradle not found; falling back to offline APK packaging." >&2
        build_offline_apk_from_lib "$RUST_LIB"
        exit 0
    fi
    echo "error: Gradle not found. Install Gradle 8.9+ (required by AGP 8.7.3)." >&2
    echo "hint: Build the APK offline instead with: $(offline_hint_command)" >&2
    exit 1
fi

JNI_LIB_DIR="$ANDROID_PROJECT/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$JNI_LIB_DIR"
cp -f "$RUST_LIB" "$JNI_LIB_DIR/libtr_app.so"
echo "Copied $RUST_LIB"
echo "    to $JNI_LIB_DIR/libtr_app.so"

echo "Running ${GRADLE_CMD[*]} $GRADLE_TASK in $ANDROID_PROJECT"
GRADLE_RC=0
(cd "$ANDROID_PROJECT" && "${GRADLE_CMD[@]}" --console=plain "$GRADLE_TASK") || GRADLE_RC=$?
if [[ "$GRADLE_RC" -ne 0 ]]; then
    echo "warning: Gradle failed with exit code $GRADLE_RC." >&2
    if [[ "$AUTO_FALLBACK" -eq 1 ]]; then
        echo "Falling back to offline APK packaging (no Gradle/Maven download required)..." >&2
        build_offline_apk_from_lib "$RUST_LIB"
        exit 0
    fi
    echo "hint: Gradle may be offline or rate-limited (HTTP 429)." >&2
    echo "      Build the APK offline with: $(offline_hint_command)" >&2
    echo "      Or retry with --auto-fallback to fall back automatically." >&2
    exit "$GRADLE_RC"
fi

echo "APK output directory: $ANDROID_PROJECT/$APK_DIR"
if [[ "$BUILD_VARIANT" == "release" ]]; then
    echo "Release APKs are unsigned unless a signing config is added."
fi
