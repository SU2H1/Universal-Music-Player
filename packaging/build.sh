#!/usr/bin/env bash
# Build, test, verify and package one release asset of Universal Music Player.
# Used by the package jobs of build.yml (Windows via Git Bash, macOS, Linux
# inside an AlmaLinux 8 container) and usable locally.  Since 2026-12-03 the
# app is built from Rust only (rust/); the Python version is frozen at 2.5.1.
#
#   ASSET=UniversalMusicPlayer-linux-x64 bash packaging/build.sh
#
# Environment:
#   ASSET          name of the archive (required); the version from rust/Cargo.toml
#                  ([workspace.package] version) is inserted after "UniversalMusicPlayer-",
#                  so UniversalMusicPlayer-windows-x64 becomes UniversalMusicPlayer-2.6.0-windows-x64
#   PYTHON         python with numpy, for the build scripts and the smoke test
#                  (default: python)
#   MACOS_MIN      macOS only: minimum macOS the package must support (default 12.0)
#   MAX_GLIBC      Linux only: newest glibc the package may require (default 2.28)
#   SKIP_FETCH=1   use an FFmpeg already in build/ffmpeg
#   SKIP_TESTS=1   skip cargo test (and on Windows the installer's test)
#   SKIP_INSTALLER=1  Windows: no installer
#   ISCC_EXE       Windows: Inno Setup's ISCC.exe (default: its usual place; installed with
#                  Chocolatey when missing)
# Output: out/<ASSET>.{zip,dmg,tar.gz}; on Windows also out/<ASSET>-setup.exe
set -euo pipefail
: "${ASSET:?set ASSET}"
PY="${PYTHON:-python}"
VERSION="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' rust/Cargo.toml)"
[ -n "$VERSION" ] || { echo "ERROR: no version in rust/Cargo.toml" >&2; exit 1; }
case "$ASSET" in
  UniversalMusicPlayer-"$VERSION"-*) ;;
  UniversalMusicPlayer-*) ASSET="UniversalMusicPlayer-$VERSION-${ASSET#UniversalMusicPlayer-}" ;;
  *) echo "ERROR: ASSET must start with UniversalMusicPlayer-" >&2; exit 1 ;;
esac
echo "Building $ASSET (version $VERSION)"
OS="$(uname -s)"
MACOS_MIN="${MACOS_MIN:-12.0}"
MAX_GLIBC="${MAX_GLIBC:-2.28}"
[ "$OS" != Darwin ] || export MACOSX_DEPLOYMENT_TARGET="$MACOS_MIN"
EXE=""
case "$OS" in Linux|Darwin) ;; *) EXE=".exe" ;; esac
mkdir -p out

echo "::group::FFmpeg"
[ "${SKIP_FETCH:-0}" = 1 ] || "$PY" packaging/fetch_ffmpeg.py
export PATH="$PWD/build/ffmpeg:$PATH"
ffmpeg -hide_banner -version | sed -n 1p || true
echo "::endgroup::"

if [ -n "$EXE" ]; then
  # Windows (2.38): the ASIO outputs need Steinberg's ASIO SDK (GPLv3 since October 2025) and
  # LLVM's libclang, which asio-sys uses to compile and bind it.  CPAL_ASIO_DIR set: that SDK.
  echo "::group::ASIO SDK"
  if [ -z "${CPAL_ASIO_DIR:-}" ]; then
    rm -rf build/asiosdk && mkdir -p build/asiosdk
    for i in 1 2 3; do
      curl -fsSL -o build/asiosdk.zip https://www.steinberg.net/asiosdk && break
      echo "download failed, retrying ($i)"; sleep $((i * 10))
    done
    (cd build/asiosdk && 7z x -y ../asiosdk.zip > /dev/null)
    SDK_HEADER="$(find build/asiosdk -path '*common/asio.h' | head -n 1)"
    [ -n "$SDK_HEADER" ] || { echo "ERROR: the ASIO SDK has no common/asio.h" >&2; exit 1; }
    CPAL_ASIO_DIR="$(cygpath -w "$PWD/$(dirname "$(dirname "$SDK_HEADER")")")"
    export CPAL_ASIO_DIR
  fi
  # the SDK of October 2025 (2.3.4) includes "host/pc/asiolist.h" relative to its root, which asio-sys
  # 0.4.0 does not put on the include path of its C++ build (cc) or of its bindings (bindgen)
  export CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }-I$CPAL_ASIO_DIR"
  # (bindgen splits these like a shell, so the path has forward slashes; and the runner's LLVM may be
  # older than the Clang the MSVC headers ask for, which bindgen does not need)
  export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:+$BINDGEN_EXTRA_CLANG_ARGS }-I$(cygpath -m "$CPAL_ASIO_DIR") -D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH"
  echo "CPAL_ASIO_DIR=$CPAL_ASIO_DIR"
  echo "CXXFLAGS=$CXXFLAGS"
  echo "BINDGEN_EXTRA_CLANG_ARGS=$BINDGEN_EXTRA_CLANG_ARGS"
  ls "$(cygpath -u "$CPAL_ASIO_DIR")" "$(cygpath -u "$CPAL_ASIO_DIR")/host" "$(cygpath -u "$CPAL_ASIO_DIR")/host/pc" || true
  if [ -z "${LIBCLANG_PATH:-}" ] && [ -f "/c/Program Files/LLVM/bin/libclang.dll" ]; then
    export LIBCLANG_PATH='C:\Program Files\LLVM\bin'
  fi
  echo "LIBCLANG_PATH=${LIBCLANG_PATH:-}"
  echo "::endgroup::"
fi

echo "::group::Build"
(cd rust && cargo build --release --locked)
BIN="rust/target/release"
echo "::endgroup::"

if [ "${SKIP_TESTS:-0}" != 1 ]; then
  echo "::group::Tests"
  # the core's unit and detection tests, the CLI's and the desktop app's headless tests
  (cd rust && cargo test --release --locked)
  echo "::endgroup::"
fi

echo "::group::Package"
rm -rf pkg && mkdir -p pkg
case "$OS" in
  Darwin)
    APP="pkg/UniversalMusicPlayer/UniversalMusicPlayer.app"
    MACOS="$APP/Contents/MacOS"
    mkdir -p "$MACOS" "$APP/Contents/Resources"
    cp "$BIN/universal-music-player" "$BIN/realhires" "$MACOS/"
    # FFmpeg next to the programs, where they look for it first
    cp build/ffmpeg/ffmpeg build/ffmpeg/ffprobe "$MACOS/"
    cp build/ffmpeg/FFMPEG-*.txt "$APP/Contents/Resources/"
    # the player's font on Windows and Linux is built in; its licence goes along (SIL OFL)
    cp assets/fonts/LICENSE-Inter.txt "$APP/Contents/Resources/"
    # the network of the mood analysis is built in too (Apache-2.0)
    cp assets/moodnet/LICENSE-YAMNet.txt "$APP/Contents/Resources/"
    ICONSET=build/UniversalMusicPlayer.iconset
    rm -rf "$ICONSET" && mkdir -p "$ICONSET"
    for s in 16 32 128 256 512; do
      sips -z "$s" "$s" assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" > /dev/null
      sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" > /dev/null
    done
    iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/UniversalMusicPlayer.icns"
    cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>Universal Music Player</string>
  <key>CFBundleExecutable</key><string>universal-music-player</string>
  <key>CFBundleIconFile</key><string>UniversalMusicPlayer.icns</string>
  <key>CFBundleIdentifier</key><string>io.github.su2h1.universalmusicplayer</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Universal Music Player</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>$MACOS_MIN</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>An add-on you installed, such as Karaoke, listens to your singing. The sound stays on this computer.</string>
</dict>
</plist>
EOF
    # Ad-hoc signature: Apple Silicon refuses to run unsigned code.  The
    # helpers first, then the bundle, which seals them.
    codesign --force --sign - "$MACOS/ffmpeg" "$MACOS/ffprobe" "$MACOS/realhires"
    codesign --force --sign - "$APP"
    codesign --verify --deep --strict "$APP"
    "$PY" packaging/check_compat.py "$APP" --max-macos "$MACOS_MIN" --arch "$(uname -m)"
    CLI="$MACOS/realhires"
    ;;
  Linux)
    DIR=pkg/UniversalMusicPlayer
    mkdir -p "$DIR/ffmpeg"
    cp "$BIN/universal-music-player" "$BIN/realhires" "$DIR/"
    cp build/ffmpeg/ffmpeg build/ffmpeg/ffprobe build/ffmpeg/FFMPEG-*.txt "$DIR/ffmpeg/"
    cp assets/icon.png "$DIR/realhires.png"
    cp assets/fonts/LICENSE-Inter.txt "$DIR/"
    cp assets/moodnet/LICENSE-YAMNet.txt "$DIR/"
    cp packaging/linux/install.sh "$DIR/install.sh"
    cp packaging/linux/uninstall.sh "$DIR/uninstall.sh"
    chmod +x "$DIR/install.sh" "$DIR/uninstall.sh"
    "$PY" packaging/check_compat.py "$DIR" --max-glibc "$MAX_GLIBC"
    CLI="$DIR/realhires"
    ;;
  *)
    DIR=pkg/UniversalMusicPlayer
    mkdir -p "$DIR/ffmpeg"
    cp "$BIN/universal-music-player.exe" "$BIN/realhires.exe" "$DIR/"
    cp build/ffmpeg/ffmpeg.exe build/ffmpeg/ffprobe.exe build/ffmpeg/FFMPEG-*.txt "$DIR/ffmpeg/"
    cp assets/fonts/LICENSE-Inter.txt "$DIR/"
    cp assets/moodnet/LICENSE-YAMNet.txt "$DIR/"
    # 2.38: the ASIO SDK built into the app, under the GPLv3 the app is under too
    if [ -d build/asiosdk ]; then
      mkdir -p "$DIR/ASIO-SDK-licence"
      find build/asiosdk -maxdepth 3 -type f \( -iname 'license*' -o -iname 'copying*' \) \
        -exec cp {} "$DIR/ASIO-SDK-licence/" \;
      ls "$DIR/ASIO-SDK-licence"
    fi
    CLI="$DIR/realhires.exe"
    for f in "$DIR/universal-music-player.exe" "$DIR/realhires.exe"; do
      echo "$(basename "$f"): $(wc -c < "$f") bytes, sha256 $(sha256sum "$f" | cut -d' ' -f1)"
    done
    ;;
esac
cp packaging/README-RELEASE.txt pkg/UniversalMusicPlayer/README.txt
echo "::endgroup::"

echo "::group::Smoke test"
"$PY" packaging/smoke_test.py "$CLI"
echo "::endgroup::"

echo "::group::Archive"
case "$OS" in
  Darwin)
    ditto -c -k --keepParent pkg/UniversalMusicPlayer "out/$ASSET.zip"
    ln -s /Applications pkg/UniversalMusicPlayer/Applications
    for i in 1 2 3 4 5; do  # hdiutil is occasionally "Resource busy" on CI
      hdiutil create -volname "Universal Music Player" -srcfolder pkg/UniversalMusicPlayer -ov -format UDZO \
        "out/$ASSET.dmg" && break
      echo "hdiutil failed, retrying ($i)"; sleep $((i * 5))
    done
    [ -f "out/$ASSET.dmg" ]
    ;;
  Linux)
    tar -C pkg -czf "out/$ASSET.tar.gz" UniversalMusicPlayer
    ;;
  *)
    (cd pkg && 7z a -tzip "../out/$ASSET.zip" UniversalMusicPlayer > /dev/null)
    ;;
esac
ls -la out
echo "::endgroup::"

if [ -z "$EXE" ] || [ "${SKIP_INSTALLER:-0}" = 1 ]; then exit 0; fi

# Windows (2.37.0): also the installer, out/<ASSET>-setup.exe (Inno Setup 6,
# packaging/windows/installer.iss), with the same files as the zip.  Git Bash turns
# arguments that start with "/" into paths, which MSYS2_ARG_CONV_EXCL stops.
echo "::group::Installer"
ISCC=""
for c in "${ISCC_EXE:-}" "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" "/c/Program Files/Inno Setup 6/ISCC.exe"; do
  [ -n "$c" ] && [ -f "$c" ] && { ISCC="$c"; break; }
done
if [ -z "$ISCC" ]; then
  choco install innosetup -y --no-progress > /dev/null
  ISCC="/c/Program Files (x86)/Inno Setup 6/ISCC.exe"
fi
ICO="$(ls rust/target/release/build/*/out/realhires.ico 2>/dev/null | head -n 1 || true)"
ICON_ARG=()
[ -z "$ICO" ] || ICON_ARG=("/DIconFile=$(cygpath -w "$PWD/$ICO")")
MSYS2_ARG_CONV_EXCL='*' "$ISCC" /Q "/DAppVersion=$VERSION" \
  "/DSourceDir=$(cygpath -w "$PWD/pkg/UniversalMusicPlayer")" "/DOutputDir=$(cygpath -w "$PWD/out")" \
  "/DOutputName=$ASSET-setup" "${ICON_ARG[@]}" "$(cygpath -w "$PWD/packaging/windows/installer.iss")"
SETUP="out/$ASSET-setup.exe"
[ -f "$SETUP" ] || { echo "ERROR: no $SETUP" >&2; exit 1; }
echo "$(basename "$SETUP"): $(wc -c < "$SETUP") bytes, sha256 $(sha256sum "$SETUP" | cut -d' ' -f1)"
echo "::endgroup::"

if [ "${SKIP_TESTS:-0}" != 1 ]; then
  # Install silently into a temporary folder, smoke-test the installed CLI, check the files the
  # in-app update relies on (unins000.exe marks an installed copy), then uninstall and check
  # that a file in the data folder was left alone.
  echo "::group::Installer test"
  T="$(mktemp -d)"
  DEST="$T/Universal Music Player"
  DATA="$(cygpath -u "$LOCALAPPDATA")/RealHiRes"
  KEEP="$DATA/installer-test-$$.json"
  mkdir -p "$DATA" && echo '{}' > "$KEEP"
  MSYS2_ARG_CONV_EXCL='*' "./$SETUP" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART \
    "/DIR=$(cygpath -w "$DEST")" "/LOG=$(cygpath -w "$T/setup.log")" || { cat "$T/setup.log"; exit 1; }
  # the [Run] entry starts the app after a silent install too (that is how an update brings
  # it back): close it again
  for i in 1 2 3 4 5; do
    sleep 2
    taskkill //F //IM universal-music-player.exe > /dev/null 2>&1 || true
  done
  for f in universal-music-player.exe realhires.exe ffmpeg/ffmpeg.exe ffmpeg/ffprobe.exe README.txt unins000.exe; do
    [ -f "$DEST/$f" ] || { echo "ERROR: the installer did not install $f" >&2; ls -laR "$DEST"; exit 1; }
  done
  "$PY" packaging/smoke_test.py "$DEST/realhires.exe"
  MSYS2_ARG_CONV_EXCL='*' "$DEST/unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
  # the uninstaller runs from a copy in the temp folder and returns at once: wait for it
  for i in $(seq 1 60); do [ -f "$DEST/universal-music-player.exe" ] || break; sleep 1; done
  if [ -f "$DEST/universal-music-player.exe" ] || [ -f "$DEST/ffmpeg/ffmpeg.exe" ]; then
    echo "ERROR: the uninstaller left the app's files" >&2; ls -laR "$DEST"; exit 1
  fi
  [ -f "$KEEP" ] || { echo "ERROR: the uninstaller touched the data folder" >&2; exit 1; }
  rm -f "$KEEP"
  rm -rf "$T"
  echo "::endgroup::"
fi
ls -la out
