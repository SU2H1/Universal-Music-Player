#!/usr/bin/env bash
# Builds the Android version (issue #13 item 9) as an APK, without Gradle:
#   1. the app's code for aarch64-linux-android (rust/crates/android, a NativeActivity library),
#   2. FFmpeg for Android (build_ffmpeg.sh, or FFMPEG_DIR when it is already built),
#   3. the APK: javac and d8 compile the activity (java/, UmpActivity: NativeActivity plus the
#      view the keyboard types into) into classes.dex, aapt2 links the manifest and the icon, the
#      libraries go into lib/arm64-v8a, then zipalign and apksigner.
#
#   ASSET=UniversalMusicPlayer-android-arm64 bash packaging/android/build_apk.sh
#
# Needs ANDROID_HOME (build-tools and a platform) and ANDROID_NDK_HOME, which GitHub's Ubuntu
# runners have. The APK is signed with the key in ANDROID_KEYSTORE_B64 (base64 of a keystore;
# ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS), or else with a new throwaway key (fine for
# trying it; an installed copy then cannot be updated by a copy signed with another key).
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
ASSET=${ASSET:-UniversalMusicPlayer-android-arm64}
API=${ANDROID_API:-26}
# 34: an app that targets Android 15 (35) is drawn under the status and navigation bars on Android 15
# and later, and the NativeActivity window does not tell egui where those bars are
TARGET_SDK=${ANDROID_TARGET_SDK:-34}
SDK=${ANDROID_HOME:?ANDROID_HOME is not set}
NDK=${ANDROID_NDK_HOME:?ANDROID_NDK_HOME is not set}
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64"
BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
PLATFORM=$(ls -d "$SDK"/platforms/android-* | sort -V | tail -1)
# the Android version's own version line (1.0.0 and on, rust/crates/android/Cargo.toml)
VERSION=$(sed -n '/^\[package\]/,/^\[/s/^version = "\(.*\)"/\1/p' rust/crates/android/Cargo.toml)
[ -n "$VERSION" ] || { echo "rust/crates/android/Cargo.toml has no version" >&2; exit 1; }
# versionCode: 1.0.0 -> 10010000, 1.2.3 -> 10010203 (it must grow with every release, and stay
# above the preview builds' 2.x codes such as 2033000, so 1.0 installs over a preview)
IFS=. read -r MAJ MIN PAT <<< "$VERSION"
CODE=$((10000000 + MAJ * 10000 + MIN * 100 + PAT))
echo "Universal Music Player $VERSION ($CODE) for Android, build-tools $(basename "$BT"), $(basename "$PLATFORM"), NDK $(basename "$NDK")"

# 1. the app
rustup target add aarch64-linux-android
export CC_aarch64_linux_android="$TC/bin/aarch64-linux-android$API-clang"
export CXX_aarch64_linux_android="$TC/bin/aarch64-linux-android$API-clang++"
export AR_aarch64_linux_android="$TC/bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
# 16 KB pages (Android 15 devices may use them)
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
(cd rust && cargo build --release --locked -p universal-music-player-android --target aarch64-linux-android)
LIB=rust/target/aarch64-linux-android/release/libuniversal_music_player.so
# APK 1.1: the add-on check's own program (crates/android/src/addonprobe.rs)
PROBE=rust/target/aarch64-linux-android/release/addon-probe

# 2. FFmpeg
FFMPEG_DIR=${FFMPEG_DIR:-build/android-ffmpeg}
if [ ! -x "$FFMPEG_DIR/ffmpeg" ] || [ ! -x "$FFMPEG_DIR/ffprobe" ]; then
  bash packaging/android/build_ffmpeg.sh "$FFMPEG_DIR"
fi

# 3. the APK
STAGE=build/android-apk
rm -rf "$STAGE"
mkdir -p "$STAGE/res/mipmap" "$STAGE/apk/lib/arm64-v8a" "$STAGE/apk/assets"
cp assets/icon.png "$STAGE/res/mipmap/ic_launcher.png"
# APK 1.1: Android Auto's note that this is a media app (res/xml/automotive_app_desc.xml)
cp -r packaging/android/res/. "$STAGE/res/"
"$BT/aapt2" compile --dir "$STAGE/res" -o "$STAGE/res.zip"
"$BT/aapt2" link -o "$STAGE/base.apk" -I "$PLATFORM/android.jar" \
  --manifest packaging/android/AndroidManifest.xml \
  --min-sdk-version "$API" --target-sdk-version "$TARGET_SDK" \
  --version-code "$CODE" --version-name "$VERSION" \
  "$STAGE/res.zip"
cp "$LIB" "$STAGE/apk/lib/arm64-v8a/"
cp "$PROBE" "$STAGE/apk/lib/arm64-v8a/libaddonprobe.so"
cp "$FFMPEG_DIR/ffmpeg" "$STAGE/apk/lib/arm64-v8a/libffmpeg.so"
cp "$FFMPEG_DIR/ffprobe" "$STAGE/apk/lib/arm64-v8a/libffprobe.so"
chmod 755 "$STAGE"/apk/lib/arm64-v8a/*.so
cp "$FFMPEG_DIR/FFMPEG-NOTICE.txt" LICENSE "$STAGE/apk/assets/"
# the activity: Java 8 class files (what d8 reads for every minSdk), then classes.dex
mapfile -t JAVA_SRC < <(find packaging/android/java -name '*.java' | sort)
javac --release 8 -Xlint:-options -classpath "$PLATFORM/android.jar" -d "$STAGE/classes" "${JAVA_SRC[@]}"
mkdir -p "$STAGE/dex"
mapfile -t CLASSES < <(find "$STAGE/classes" -name '*.class' | sort)
"$BT/d8" --release --min-api "$API" --lib "$PLATFORM/android.jar" --output "$STAGE/dex" "${CLASSES[@]}"
cp "$STAGE/dex/classes.dex" "$STAGE/apk/"
(cd "$STAGE/apk" && zip -q -r ../base.apk classes.dex lib assets)
"$BT/zipalign" -P 16 -f 4 "$STAGE/base.apk" "$STAGE/aligned.apk"

KS="$STAGE/sign.keystore"
if [ -n "${ANDROID_KEYSTORE_B64:-}" ]; then
  echo "$ANDROID_KEYSTORE_B64" | base64 -d > "$KS"
  PASS=${ANDROID_KEYSTORE_PASSWORD:?ANDROID_KEYSTORE_PASSWORD is not set}
  ALIAS=${ANDROID_KEY_ALIAS:-upload}
else
  echo "::warning::No ANDROID_KEYSTORE_B64: the APK is signed with a throwaway key"
  PASS=throwaway-$RANDOM$RANDOM
  ALIAS=throwaway
  keytool -genkeypair -keystore "$KS" -storepass "$PASS" -keypass "$PASS" -alias "$ALIAS" \
    -keyalg RSA -keysize 3072 -validity 10000 -dname "CN=Universal Music Player test build" >/dev/null
fi
mkdir -p out
APK="out/${ASSET/UniversalMusicPlayer/UniversalMusicPlayer-$VERSION}.apk"
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:$PASS" --key-pass "pass:$PASS" --ks-key-alias "$ALIAS" --out "$APK" "$STAGE/aligned.apk"
rm -f "$KS"
"$BT/apksigner" verify --print-certs "$APK"
"$BT/aapt2" dump badging "$APK" | head -5
unzip -l "$APK" | grep -E 'lib/|assets/|classes.dex'
sha256sum "$APK"
