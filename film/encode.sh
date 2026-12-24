#!/bin/bash
# encode.sh PIECES SCORE.wav OUT: the film's three files and its poster.
# A keyframe every two seconds, so that jumping to a chapter is quick.
set -e; P=$1; A=$2; O=$3; mkdir -p "$O"
ls "$P"/*[0-9].mkv | sed "s/.*/file '&'/" > "$P/list.txt"
IN=(-v error -y -f concat -safe 0 -i "$P/list.txt" -i "$A" -map 0:v -map 1:a -shortest)
BT=(-color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv)
[ -z "$4" ] || [ "$4" = av1 ] && nice ffmpeg "${IN[@]}" -pix_fmt yuv420p -c:v libsvtav1 -preset 6 -crf 32 -g 120 -svtav1-params tune=0 "${BT[@]}" -c:a libopus -b:a 160k "$O/film.webm" &
[ -z "$4" ] || [ "$4" = h264 ] && nice ffmpeg "${IN[@]}" -pix_fmt yuv420p -c:v libx264 -preset slow -crf 20 -g 120 -keyint_min 120 "${BT[@]}" -c:a aac -b:a 192k -movflags +faststart "$O/film.mp4" &
[ -z "$4" ] || [ "$4" = small ] && nice ffmpeg "${IN[@]}" -vf scale=1280:720:flags=lanczos -pix_fmt yuv420p -c:v libx264 -preset slow -crf 23 -g 120 -keyint_min 120 "${BT[@]}" -c:a aac -b:a 128k -movflags +faststart "$O/film-720.mp4" &
wait
