#!/bin/sh
# Installs Volant for you alone, in ~/.local. Run with --remove to take it away again.
set -eu
cd "$(dirname "$0")"
to="${PREFIX:-$HOME/.local}"
bin="$to/bin/volant"
desktop="$to/share/applications/app.volant.Volant.desktop"
icon="$to/share/icons/hicolor/scalable/apps/app.volant.Volant.svg"

if [ "${1:-}" = "--remove" ]; then
  rm -f "$bin" "$desktop" "$icon"
  echo "Volant is gone. Your settings and history are still in ~/.local/share/volant."
  exit 0
fi

if ldd ./volant | grep -q "not found"; then
  echo "Volant uses your system's WebKitGTK 6.0, which isn't installed. Get it with one of:"
  echo "  sudo apt install libwebkitgtk-6.0-4     (Debian 13, Ubuntu 24.04 and later)"
  echo "  sudo dnf install webkitgtk6.0           (Fedora)"
  echo "  sudo pacman -S webkitgtk-6.0            (Arch)"
  exit 1
fi
mkdir -p "$(dirname "$bin")" "$(dirname "$desktop")" "$(dirname "$icon")"
install -m 755 volant "$bin"
install -m 644 volant.svg "$icon"
# The full path, as ~/.local/bin isn't on every desktop's path.
sed "s|^Exec=volant|Exec=\"$bin\"|" app.volant.Volant.desktop > "$desktop"
update-desktop-database "$to/share/applications" 2>/dev/null || true
echo "Installed. Volant is in your applications, and at $bin."
