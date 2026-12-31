#!/bin/bash
exec 2>&1
mkdir -p out; sw_vers -productVersion
swiftc -O probe/glass.swift -o g || exit 1
defaults read -g NSGlassTintAmount; defaults read-type -g NSGlassTintAmount
./g out t-default; ./g out t-dark
for v in 0 1; do defaults write -g NSGlassTintAmount -float $v; ./g out t$v; ./g out t$v-dark; done
defaults write -g NSGlassTintAmount -float 0
./g out t0to1 live & sleep 8; defaults write -g NSGlassTintAmount -float 1; wait
python3 - <<'P' || true
import glob
print([p for p in glob.glob('out/*')])
P
