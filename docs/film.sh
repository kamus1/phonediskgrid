#!/bin/sh
# Makes again the films of the README, with the window as it is now. It needs FFmpeg.
set -e
cd "$(dirname "$0")/.."
shots=$(mktemp -d)
SHOTS=$shots cargo test the_film_of_the_readme
for end in "" -es; do
  # The last picture is named again, or its time is not counted.
  tail -2 "$shots/film$end.txt" | head -1 >> "$shots/film$end.txt"
  ffmpeg -v error -y -f concat -i "$shots/film$end.txt" -fps_mode vfr -vf "scale=${WIDE:-1200}:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" "docs/img/demo$end.gif" &
done
wait
rm -r "$shots"
ls -l docs/img
