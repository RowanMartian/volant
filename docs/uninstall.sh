#!/bin/sh
# Takes Volant off this computer. It asks before it deletes what's yours.
#   --keep-data    leaves your settings, history, Mail, Notes and Vault, without asking
#   --delete-data  deletes them too, without asking
# Once Volant is installed it's `volant-uninstall`. Without it:
#   curl -fsSL https://rowanmartian.github.io/volant/uninstall.sh | sh
set -eu

say() { printf '%s\n' "$*"; }
stop() { printf '%s\n' "$*" >&2; exit 1; }

main() {
  data_too=ask
  case "${1:-}" in
    --keep-data) data_too=no ;;
    --delete-data) data_too=yes ;;
    "") ;;
    *) stop "Use --keep-data or --delete-data, or neither to be asked." ;;
  esac
  [ "$(uname -s)" = Linux ] || stop "This is for Linux. On a Mac, drag Volant to the Trash."
  [ "$(id -u)" != 0 ] || [ -n "${PREFIX:-}" ] || stop "Run this as yourself, without sudo: Volant is installed for you alone."
  here=$(dirname "$0")
  if [ -z "${PREFIX:-}" ] && [ "$(basename "$0")" = volant-uninstall ] && [ -x "$here/volant" ]; then
    PREFIX=$(cd "$here/.." && pwd)
  fi
  to="${PREFIX:-$HOME/.local}"
  data="${XDG_DATA_HOME:-$HOME/.local/share}/volant"
  cache="${XDG_CACHE_HOME:-$HOME/.cache}/volant"
  if pgrep -u "$(id -u)" -x volant >/dev/null 2>&1; then
    stop "Volant is open. Close it first, then run this again."
  fi

  if [ "$data_too" = ask ]; then
    data_too=no
    # (The script itself may be what's coming in, so the answer is read from the terminal.)
    if [ -d "$data" ] && (: </dev/tty) 2>/dev/null; then
      say "Delete your data too? That's settings, tabs, history, bookmarks, and everything in Mail, Notes and the Vault."
      say "It can't be brought back. Files in the Vault may be nowhere else."
      printf 'Type "delete" to delete it, or press Enter to keep it: '
      read -r answer </dev/tty || answer=
      [ "$answer" != delete ] || data_too=yes
    fi
  fi

  rm -f "$to/bin/volant" "$to/bin/volant-update" "$to/bin/volant-uninstall" \
    "$to/share/applications/app.volant.Volant.desktop" \
    "$to/share/icons/hicolor/scalable/apps/app.volant.Volant.svg" \
    "$to/share/icons/hicolor/symbolic/apps/app.volant.Volant-symbolic.svg" \
    "$to/share/metainfo/app.volant.Volant.metainfo.xml"
  update-desktop-database "$to/share/applications" 2>/dev/null || true
  # Copies of pages and pictures: nothing that's only there.
  rm -rf "$cache"
  say "Volant is gone."
  if [ "$data_too" = yes ]; then
    rm -rf "$data"
    say "So are your settings, history, Mail, Notes and Vault."
    if command -v secret-tool >/dev/null 2>&1 && secret-tool clear xdg:schema app.volant.Password 2>/dev/null; then
      say "So are the passwords it kept in your keyring."
    else
      say "Passwords it saved may still be in your keyring. The Passwords and Keys app lists them: their names end in (Volant)."
    fi
  elif [ -d "$data" ]; then
    say "Your data is still in $data, for if you come back."
  fi
}
main "$@"
