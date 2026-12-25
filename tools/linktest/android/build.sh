#!/usr/bin/env bash
# Builds the phone's side of the connection test as out/ump-connection-test.apk, signed with a
# throwaway key (packaging/android/build_apk.sh, cut down to what this needs).
set -euo pipefail
cd "$(dirname "$0")/.."
API=26
SDK=${ANDROID_HOME:?} NDK=${ANDROID_NDK_HOME:?}
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
PLATFORM=$(ls -d "$SDK"/platforms/android-* | sort -V | tail -1)
rustup target add aarch64-linux-android
export CC_aarch64_linux_android="$TC/aarch64-linux-android$API-clang" AR_aarch64_linux_android="$TC/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
cargo build --release --locked --lib --target aarch64-linux-android
rm -rf build && mkdir -p build/apk/lib/arm64-v8a build/classes out
"$BT/aapt2" link -o build/base.apk -I "$PLATFORM/android.jar" --manifest android/AndroidManifest.xml \
  --min-sdk-version $API --target-sdk-version 34 --version-code 1 --version-name 1
cp "${CARGO_TARGET_DIR:-target}/aarch64-linux-android/release/liblinktest.so" build/apk/lib/arm64-v8a/
javac --release 8 -Xlint:-options -classpath "$PLATFORM/android.jar" -d build/classes $(find android/java -name '*.java')
"$BT/d8" --release --min-api $API --lib "$PLATFORM/android.jar" --output build/apk $(find build/classes -name '*.class')
(cd build/apk && zip -q -r ../base.apk classes.dex lib)
"$BT/zipalign" -P 16 -f 4 build/base.apk build/aligned.apk
keytool -genkeypair -keystore build/key -storepass throwaway -keypass throwaway -alias k -keyalg RSA -keysize 3072 \
  -validity 1000 -dname "CN=Connection test" 2>/dev/null
"$BT/apksigner" sign --ks build/key --ks-pass pass:throwaway --key-pass pass:throwaway --out out/ump-connection-test.apk build/aligned.apk
"$BT/apksigner" verify --print-certs out/ump-connection-test.apk
sha256sum out/ump-connection-test.apk
