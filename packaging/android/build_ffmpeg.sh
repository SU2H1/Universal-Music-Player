#!/usr/bin/env bash
# FFmpeg for the Android version (issue #13 item 9): the ffmpeg and ffprobe programs for
# arm64 Android 8.0 (API 26) and newer, built with the NDK from FFmpeg's own source, LGPL
# (no --enable-gpl, no outside libraries), static FFmpeg libraries in PIE programs.
#
#   bash packaging/android/build_ffmpeg.sh OUT_DIR
#
# Needs ANDROID_NDK_HOME (GitHub's Ubuntu runners have it). Writes OUT_DIR/ffmpeg,
# OUT_DIR/ffprobe and OUT_DIR/FFMPEG-NOTICE.txt. CI caches OUT_DIR by this file's hash.
set -euo pipefail
OUT=$(realpath -m "${1:?usage: build_ffmpeg.sh OUT_DIR}")
VERSION=${FFMPEG_VERSION:-7.1.1}
API=${ANDROID_API:-26}
NDK=${ANDROID_NDK_HOME:?ANDROID_NDK_HOME is not set}
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

echo "FFmpeg $VERSION for aarch64 Android API $API"
curl -fsSL --retry 4 "https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz" -o "$WORK/ffmpeg.tar.xz"
tar -xJf "$WORK/ffmpeg.tar.xz" -C "$WORK"
cd "$WORK/ffmpeg-$VERSION"
./configure \
  --prefix="$WORK/install" \
  --target-os=android --arch=aarch64 --cpu=armv8-a --enable-cross-compile \
  --cc="$TC/bin/aarch64-linux-android$API-clang" \
  --cxx="$TC/bin/aarch64-linux-android$API-clang++" \
  --nm="$TC/bin/llvm-nm" --ar="$TC/bin/llvm-ar" --ranlib="$TC/bin/llvm-ranlib" --strip="$TC/bin/llvm-strip" \
  --sysroot="$TC/sysroot" \
  --enable-pic --enable-static --disable-shared \
  --disable-doc --disable-debug --disable-ffplay --disable-avdevice \
  --disable-indevs --disable-outdevs \
  --enable-ffmpeg --enable-ffprobe \
  --extra-ldflags="-Wl,-z,max-page-size=16384"
make -j"$(nproc)"
make install
mkdir -p "$OUT"
"$TC/bin/llvm-strip" -o "$OUT/ffmpeg" "$WORK/install/bin/ffmpeg"
"$TC/bin/llvm-strip" -o "$OUT/ffprobe" "$WORK/install/bin/ffprobe"
cat > "$OUT/FFMPEG-NOTICE.txt" <<NOTICE
This app runs FFmpeg $VERSION (https://ffmpeg.org), built from its unchanged source for Android
arm64 under the GNU Lesser General Public License version 2.1 or later, with no outside libraries.
Its source is at https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz, and the way it was built is in
packaging/android/build_ffmpeg.sh of https://github.com/SU2H1/Universal-Music-Player.
NOTICE
ls -la "$OUT"
