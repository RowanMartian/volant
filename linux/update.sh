#!/bin/sh
# Brings Volant on Linux up to date, or installs it if it isn't there yet.
# Once Volant is installed it's `volant-update`. Without it:
#   curl -fsSL https://rowanmartian.github.io/volant/update.sh | sh
set -eu

say() { printf '%s\n' "$*"; }
stop() { printf '%s\n' "$*" >&2; exit 1; }

get() { # get ADDRESS FILE
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -t 3 -O "$2" "$1"
  else
    stop "This needs curl or wget."
  fi
}

# What SHA256SUMS says a file's sum is.
listed() { awk -v n="$1" '$2 == n { print $1; exit }' "$tmp/SHA256SUMS"; }
sum() { sha256sum "$1" | cut -d ' ' -f 1; }

# All of it is in here, so that half a download does nothing.
main() {
  [ "$(uname -s)" = Linux ] || stop "This is for Linux. On a Mac, Volant updates itself."
  [ "$(id -u)" != 0 ] || [ -n "${PREFIX:-}" ] || stop "Run this as yourself, without sudo: Volant is installed for you alone."
  case "$(uname -m)" in
    x86_64 | amd64) machine=x86_64 ;;
    aarch64 | arm64) machine=aarch64 ;;
    *) stop "There's no build of Volant for this processor ($(uname -m)). It can be built from its source: https://github.com/RowanMartian/volant" ;;
  esac
  # The copy this script is installed beside, or the usual place.
  here=$(dirname "$0")
  if [ -z "${PREFIX:-}" ] && [ "$(basename "$0")" = volant-update ] && [ -x "$here/volant" ]; then
    PREFIX=$(cd "$here/.." && pwd)
  fi
  to="${PREFIX:-$HOME/.local}"
  from="${VOLANT_FROM:-https://github.com/RowanMartian/volant/releases/download/latest}"
  name="Volant-linux-$machine"

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM
  get "$from/SHA256SUMS" "$tmp/SHA256SUMS" || stop "Couldn't reach the newest build. A new one may be going up this minute: try again shortly."
  new=$(listed "$name/volant")
  [ -n "$new" ] || stop "The newest build isn't there for this processor ($machine)."
  if [ -x "$to/bin/volant" ] && [ -x "$to/bin/volant-update" ] && [ "$(sum "$to/bin/volant")" = "$new" ]; then
    say "Volant is up to date."
    exit 0
  fi

  say "Getting the newest Volant…"
  get "$from/$name.tar.gz" "$tmp/$name.tar.gz" || stop "The download didn't work. Nothing was changed."
  [ "$(sum "$tmp/$name.tar.gz")" = "$(listed "$name.tar.gz")" ] || stop "The download didn't arrive whole. Nothing was changed: try again."
  tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
  PREFIX="$to" sh "$tmp/$name/install.sh"
  if pgrep -u "$(id -u)" -x volant >/dev/null 2>&1; then
    say "Volant is open: close it and open it again for the new build."
  fi
}
main "$@"
