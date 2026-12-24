#!/bin/bash
# render.sh OUTDIR [WIDTH]: the whole film as near-lossless pieces, four at a time.
# Pieces that are done are kept, so it can be stopped and started again.
cd "$(dirname "$0")"; O=$1; W=${2:-2560}; H=$((W * 9 / 16)); mkdir -p "$O"; export O W H
piece() {
  f=$(printf '%s/%05d.mkv' "$O" "$1"); [ -s "$f" ] && return
  set -o pipefail
  node render.js raw "$1" $(($1 + 165)) "$W" 60 | nice ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s ${W}x$H -r 60 -i - -vf 'scale=out_color_matrix=bt709:out_range=tv,format=yuv444p' -c:v libx264 -preset veryfast -crf 6 -threads 1 -color_primaries bt709 -color_trc bt709 -colorspace bt709 "$f.part.mkv" && mv "$f.part.mkv" "$f"
}
export -f piece
seq 0 165 5279 | xargs -P 4 -I{} bash -c 'piece {}'
