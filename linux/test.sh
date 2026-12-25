#!/bin/bash
# Tries install.sh, update.sh and uninstall.sh on the bundle in dist/, in a home of their own.
# With OLD=FILE, a bundle from before, it's updated from that one too.
set -euo pipefail
cd "$(dirname "$0")/.."
name="Volant-linux-$(uname -m)"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir -p "$t/home" "$t/site"
cp "dist/$name.tar.gz" "$t/site/"; cp "dist/$name.sums" "$t/site/SHA256SUMS"
export HOME="$t/home" VOLANT_FROM="file://$t/site"
unset PREFIX XDG_DATA_HOME XDG_CACHE_HOME || true
bin="$HOME/.local/bin"; data="$HOME/.local/share/volant"
n=0
ok() { n=$((n + 1)); echo "  $1"; }
bad() { echo "WENT WRONG: $1"; exit 1; }
says() { grep -q "$1" <<<"$2" || bad "it should say \"$1\", and said: $2"; }

if [ -n "${OLD:-}" ]; then
  mkdir "$t/old"; tar -xzf "$OLD" -C "$t/old"; sh "$t/old/$name/install.sh" >/dev/null
  mkdir -p "$data"; echo mine > "$data/settings.txt"
  sh < linux/update.sh >/dev/null
  cmp -s "$bin/volant" <(tar -xzOf "dist/$name.tar.gz" "$name/volant") && [ -x "$bin/volant-update" ] && [ -f "$data/settings.txt" ] || bad "updating an old one"
  ok "updated from an older build, and what's yours is untouched"
  sh linux/uninstall.sh --delete-data >/dev/null
  if [ -e "$bin/volant" ] || [ -e "$data" ]; then bad "removing it all"; fi
fi

out=$(sh < linux/update.sh); says "Installed" "$out"
[ -x "$bin/volant" ] && grep -q "Exec=\"$bin/volant\"" "$HOME/.local/share/applications/app.volant.Volant.desktop" || bad "installing through a pipe"
ok "installed through a pipe"
says "up to date" "$("$bin/volant-update")"; ok "knows it's up to date"
echo old > "$bin/volant"; chmod +x "$bin/volant"
cp "$t/site/$name.tar.gz" "$t/whole"; head -c 100000 "$t/whole" > "$t/site/$name.tar.gz"
if out=$("$bin/volant-update" 2>&1); then bad "it took a damaged download"; fi
says "Nothing was changed" "$out"; [ "$(cat "$bin/volant")" = old ] || bad "a damaged download changed something"
ok "refuses a damaged download, and changes nothing"
mv "$t/whole" "$t/site/$name.tar.gz"
"$bin/volant-update" >/dev/null; says "up to date" "$("$bin/volant-update")"; ok "updated"

mkdir -p "$data" "$HOME/.cache/volant"; echo mine > "$data/settings.txt"; echo else > "$HOME/.local/share/other"
says "Your data is still in" "$(setsid sh "$bin/volant-uninstall" </dev/null)"
if [ -e "$bin/volant" ] || [ -e "$bin/volant-update" ] || [ -e "$bin/volant-uninstall" ] || [ -e "$HOME/.cache/volant" ]; then bad "something was left"; fi
[ -f "$data/settings.txt" ] || bad "the data went without asking"
ok "removed, and with nobody to ask, the data's kept"
for answer in "" yes delete; do
  sh linux/update.sh >/dev/null
  script -qec "sh $bin/volant-uninstall" /dev/null >/dev/null <<<"$answer"
  [ ! -e "$bin/volant" ] || bad "removing it"
  if [ "$answer" = delete ]; then [ ! -e "$data" ] || bad "the data's still there"; else [ -f "$data/settings.txt" ] || bad "\"$answer\" deleted the data"; fi
done
[ -f "$HOME/.local/share/other" ] || bad "it deleted something else"
ok "the data goes only for \"delete\", and nothing else does"
[ -z "$(find "$HOME" -name '*olant*')" ] || bad "left behind: $(find "$HOME" -name '*olant*')"
echo "install, update and uninstall: $n of $n as they should be"
