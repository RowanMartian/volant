#!/bin/bash
exec 2>&1
mkdir -p out; sw_vers; xcodebuild -version
python3 probe/names.py out/names.txt & N=$!; ( sleep 150; kill $N 2>/dev/null ) &
echo "== defaults"; defaults read -g | grep -i -E "glass|diffus|transluc|tint"
echo "== settings"; for f in /System/Library/ExtensionKit/Extensions/*ppearance*.appex/Contents/MacOS/*; do echo "$f"; strings -a "$f" | grep -i -E "glass|diffus|tinted" | sort -u | head -80; done
H=$(xcrun --show-sdk-path)/System/Library/Frameworks/AppKit.framework/Headers; cp $H/NSGlassEffectView.h out/; ls $H/.. | head
swiftc -O probe/glass.swift -o g || exit 1
./g out light; ./g out dark
defaults write -g NSGlassDiffusionSetting -int 1; ./g out light-diff1; defaults delete -g NSGlassDiffusionSetting
wait $N; ls -la out
