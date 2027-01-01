#!/bin/sh
# Makes again the pictures of the page, with the window as it is now. It needs ImageMagick.
set -e
cd "$(dirname "$0")/.."
shots=$(mktemp -d)
SHOTS=$shots cargo test the_pictures_of_the_page
cut() { magick "$shots/page-$1.png" -crop "$2" +repage -quality 86 "site/$1.webp"; }
# In English, and in Spanish.
for end in "" -es; do
  cut grid$end 2360x1480+0+0
  cut gallery$end 1560x1190+0+0
  cut question$end 1040x960+650+266
  cut list$end 1660x880+0+200
done
ls -l site/*.webp
