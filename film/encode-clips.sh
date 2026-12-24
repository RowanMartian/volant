#!/bin/bash
# encode-clips.sh OUT: each loop in clips.js, and its first frame as a picture.
cd "$(dirname "$0")"; O=$1
clip() {
  C=(-vf 'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p' -g 240 -color_primaries bt709 -color_trc bt709 -colorspace bt709 -an)
  node render.js clipraw "$1" 1572 30 | nice ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s 1572x1020 -r 30 -i - "${C[@]}" -c:v libx264 -preset slow -crf 20 -movflags +faststart "$O/clip-$1.mp4" "${C[@]}" -c:v libsvtav1 -preset 5 -crf 33 "$O/clip-$1.webm"
  ffmpeg -v error -y -i "$O/clip-$1.mp4" -frames:v 1 -c:v libwebp -quality 82 "$O/clip-$1.webp"
}
for n in blocking reader command spaces; do clip $n & done; wait
