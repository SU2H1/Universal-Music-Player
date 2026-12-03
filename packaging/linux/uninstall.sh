#!/bin/sh
# Remove what install.sh added (menu entry, icon, the realhires and
# realhires-cli links).  This folder itself is left alone; delete it yourself
# if you no longer want it.  Settings, the library and saved results stay.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f "$DATA/applications/realhires.desktop" \
      "$DATA/icons/hicolor/512x512/apps/realhires.png"
for link in realhires realhires-cli; do
  if [ -L "$HOME/.local/bin/$link" ]; then
    rm -f "$HOME/.local/bin/$link"
  fi
done
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
echo "Universal Music Player menu entry and command links removed."
