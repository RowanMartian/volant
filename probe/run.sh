#!/bin/bash
mkdir -p out; sw_vers; xcodebuild -version
exec 2>&1
{ echo "== defaults"; defaults read -g | grep -i -E "glass|diffus|transluc|tint"
echo "== settings"; for f in /System/Library/ExtensionKit/Extensions/*ppearance*.appex/Contents/MacOS/*; do echo "$f"; strings -a "$f" | grep -i -E "glass|diffus|opacity|tinted" | sort -u | head -80; done
echo "== cache"; ls /System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/ | head -20
for f in /System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/dyld_shared_cache_arm64e*; do case $f in *.map|*.symbols|*.atlas) ;; *) LC_ALL=C grep -a -o -E "[A-Za-z._]*(NSGlass|GlassDiffusion|GlassOpacity|GlassTint|GlassTranspar|GlassLevel|GlassAmount|glassDiffusion|LiquidGlass)[A-Za-z._]*(Setting|Changed|Notification|Preference|Level|Amount|Value|Slider|Key|Default)[A-Za-z._]*" "$f" & esac; done; wait; } | sort -u > out/names.txt
H=$(xcrun --show-sdk-path)/System/Library/Frameworks/AppKit.framework/Headers; cp $H/NSGlassEffectView.h out/
grep -rl -i glass $H $H/../../SwiftUI.framework $H/../../SwiftUICore.framework 2>/dev/null | head > out/headers.txt
swiftc -O probe/glass.swift -o g || exit 1
./g out light; ./g out dark
defaults write -g NSGlassDiffusionSetting -int 1; ./g out light-diff1; defaults delete -g NSGlassDiffusionSetting
ls -la out
