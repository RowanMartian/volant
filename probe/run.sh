#!/bin/bash
exec 2>&1
mkdir -p out; sw_vers -productVersion
swiftc -O probe/glass.swift -o g || exit 1
for v in 0 1; do defaults write -g NSGlassTintAmount -float $v; echo "slider $v"; ./g out "s$v" | grep "regular:"; done
echo "== by hand"
defaults write -g NSGlassTintAmount -float 0
./g out live live & G=$!; sleep 9
open "x-apple.systempreferences:com.apple.Appearance-Settings.extension"; sleep 6
cat > ui.scpt <<'A'
tell application "System Events" to tell process "System Settings"
  repeat with e in (entire contents of window 1)
    try
      if role of e is "AXSlider" then
        set value of e to 1
        return "now " & (value of e as text)
      end if
    end try
  end repeat
end tell
A
osascript ui.scpt & A=$!; ( sleep 14; kill $A 2>/dev/null ) &
wait $A; echo "kept: $(defaults read -g NSGlassTintAmount)"; sleep 2
osascript -e 'quit app "System Settings"'
wait $G
echo "== other browsers"
open -a Safari https://example.com; sleep 10; screencapture -x out/safari.png
open -na "Google Chrome" --args --no-first-run --new-window https://example.com; sleep 8; screencapture -x out/chrome.png
ls ~/Library/Logs/DiagnosticReports /Library/Logs/DiagnosticReports | head -20
( log show --last 90s --style compact --predicate 'process CONTAINS "com.apple.WebKit" AND messageType >= 16' > out/webkit.txt 2>&1 ) & L=$!; ( sleep 40; kill $L 2>/dev/null ) & wait $L
cut -c1-260 out/webkit.txt | sort -k5 -u | head -40
exit 0
