#!/bin/sh
# Makes again the pictures of the page, with the window as it is now. It needs ImageMagick.
set -e
cd "$(dirname "$0")/.."
shots=$(mktemp -d)
SHOTS=$shots cargo test the_pictures_of_the_page
cut() { magick "$shots/page-$1.png" -crop "$2" +repage -quality 86 "site/$1.webp"; }
cut grid 2360x1480+0+0
cut video 1560x1190+784+266
cut question 1040x960+650+266
cut list 1660x880+0+266
ls -l site/*.webp
