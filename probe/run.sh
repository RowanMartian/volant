#!/bin/bash
exec 2>&1
mkdir -p out; sw_vers -productVersion
swiftc -O probe/follow.swift -o f || exit 1
for v in 0 1 0.5; do defaults write -g NSGlassTintAmount -float $v; ./f start$v | grep LOOK; done
defaults write -g NSGlassTintAmount -float 0.5
( ./f | tee out/follow.txt ) & sleep 7
echo "      defaults: 0"; defaults write -g NSGlassTintAmount -float 0; sleep 6
echo "      defaults: 1"; defaults write -g NSGlassTintAmount -float 1; sleep 4
echo "      System Settings opened"
open "x-apple.systempreferences:com.apple.Appearance-Settings.extension"; sleep 3
cat > ui.scpt <<'A'
tell application "System Events" to tell process "System Settings"
  repeat with e in (entire contents of window 1)
    try
      if role of e is "AXSlider" then
        set value of e to 0
        return "      slider moved to " & (value of e as text)
      end if
    end try
  end repeat
end tell
A
osascript ui.scpt & A=$!; ( sleep 12; kill $A 2>/dev/null ) &
wait $A; sleep 8; echo "      kept: $(defaults read -g NSGlassTintAmount)"
osascript -e 'quit app "System Settings"' & sleep 2
exit 0
