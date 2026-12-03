#!/bin/sh
# Add Universal Music Player to your desktop's application menu and put its
# command-line tool on your PATH as `realhires` (and `realhires-cli`, the name
# the Python version used until 2.5).  Installs for the current user only (no
# root needed); the app keeps running from this folder, so do not move or
# delete it afterwards (run uninstall.sh first, or simply run install.sh again
# after moving it).  It replaces the menu entries of the Python version and of
# the Rust preview ("Universal Music Player (Rust)"); settings, the library and
# saved results are shared files and stay as they are.
set -e
DIR=$(cd "$(dirname "$0")" && pwd)
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN="$HOME/.local/bin"
mkdir -p "$DATA/applications" "$DATA/icons/hicolor/512x512/apps" "$BIN"

# the Rust preview's entries (1.12 to 2.5)
rm -f "$DATA/applications/realhires-rust.desktop" "$DATA/icons/hicolor/512x512/apps/realhires-rust.png"
[ ! -L "$BIN/realhires-rust" ] || rm -f "$BIN/realhires-rust"

cp "$DIR/realhires.png" "$DATA/icons/hicolor/512x512/apps/realhires.png"
cat > "$DATA/applications/realhires.desktop" <<EOD
[Desktop Entry]
Type=Application
Name=Universal Music Player
GenericName=Music player
Comment=Play your music and find files that are not really high resolution
Exec="$DIR/universal-music-player" %F
Icon=realhires
Terminal=false
Categories=AudioVideo;Audio;Player;
Keywords=music;player;audio;hi-res;flac;lyrics;equalizer;upsampled;
EOD
chmod +x "$DATA/applications/realhires.desktop"
ln -sf "$DIR/realhires" "$BIN/realhires"
ln -sf "$DIR/realhires" "$BIN/realhires-cli"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$DATA/icons/hicolor" >/dev/null 2>&1 || true

echo "Universal Music Player is now in your application menu."
echo "Command line: realhires (linked in $BIN, also as realhires-cli)"
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) echo "Note: $BIN is not on your PATH; add it, or run $DIR/realhires directly." ;;
esac
