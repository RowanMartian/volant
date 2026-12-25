#!/bin/sh
# Installs Volant for you alone, in ~/.local, and with it volant-update and volant-uninstall.
set -eu
cd "$(dirname "$0")"
to="${PREFIX:-$HOME/.local}"
bin="$to/bin/volant"
desktop="$to/share/applications/app.volant.Volant.desktop"
icon="$to/share/icons/hicolor/scalable/apps/app.volant.Volant.svg"
symbolic="$to/share/icons/hicolor/symbolic/apps/app.volant.Volant-symbolic.svg"
info="$to/share/metainfo/app.volant.Volant.metainfo.xml"

if [ "${1:-}" = "--remove" ]; then
  exec sh ./uninstall.sh --keep-data
fi

[ "$(uname -m)" = "$(cat machine)" ] || { echo "This is Volant for $(cat machine) processors, and yours is $(uname -m). Get the other download."; exit 1; }
if ldd ./volant | grep -q "not found"; then
  echo "Volant uses your system's WebKitGTK 6.0 and libadwaita 1.5, and something of theirs is missing. Get them with one of:"
  echo "  sudo apt install libwebkitgtk-6.0-4 libadwaita-1-0     (Debian 13, Ubuntu 24.04 and later)"
  echo "  sudo dnf install webkitgtk6.0 libadwaita          (Fedora)"
  echo "  sudo pacman -S webkitgtk-6.0 libadwaita                 (Arch)"
  exit 1
fi
for f in "$bin" "$desktop" "$icon" "$symbolic" "$info"; do mkdir -p "$(dirname "$f")"; done
install -m 755 volant "$bin"
install -m 755 update.sh "$bin-update"
install -m 755 uninstall.sh "$bin-uninstall"
install -m 644 volant.svg "$icon"
install -m 644 app.volant.Volant-symbolic.svg "$symbolic"
install -m 644 app.volant.Volant.metainfo.xml "$info"
# The full path, as ~/.local/bin isn't on every desktop's path.
sed "s|^Exec=volant|Exec=\"$bin\"|" app.volant.Volant.desktop > "$desktop"
update-desktop-database "$to/share/applications" 2>/dev/null || true
echo "Installed. Volant is in your applications, and at $bin."
echo "To update it later, run $bin-update. To take it away, $bin-uninstall."
