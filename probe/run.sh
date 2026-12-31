#!/bin/bash
exec 2>&1
mkdir -p out; sw_vers -productVersion
swiftc -O probe/glass.swift -o g || exit 1
for f in SkyLight; do xcrun dyld_info -exports /System/Library/PrivateFrameworks/$f.framework/$f | grep -i glass; done
xcrun dyld_info -exports /System/Library/Frameworks/AppKit.framework/AppKit | grep -i "glass.*\(tint\|diffus\|setting\)"
for v in 0 1 0.5 0.25 0.75 0.5 0; do defaults write -g NSGlassTintAmount -float $v; echo "slider $v"; ./g out "s$v" | grep "regular:"; done
echo "== by hand"
defaults write -g NSGlassTintAmount -float 0
./g out live live & sleep 9
open "x-apple.systempreferences:com.apple.Appearance-Settings.extension"; sleep 6
cat > ui.scpt <<'A'
tell application "System Events" to tell process "System Settings"
  set found to {}
  repeat with e in (entire contents of window 1)
    try
      if role of e is "AXSlider" then
        set end of found to (value of e as text) & " " & (description of e as text)
        set value of e to 1
        set end of found to "now " & (value of e as text)
      end if
    end try
  end repeat
  return found
end tell
A
( osascript ui.scpt; echo "asked: $?" ) & A=$!; ( sleep 40; kill $A 2>/dev/null ) &
sleep 4; screencapture -x out/settings.png
wait %1; sleep 1; defaults read -g NSGlassTintAmount; screencapture -x out/settings2.png
kill $A 2>/dev/null
