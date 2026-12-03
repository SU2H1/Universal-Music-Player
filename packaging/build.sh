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
#   SKIP_TESTS=1   skip cargo test
# Output: out/<ASSET>.{zip,dmg,tar.gz}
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
