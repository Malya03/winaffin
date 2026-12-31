#!/bin/sh
# Rebuild winaffin.ico from winaffin.aseprite, whose layers "16", "24" and "32"
# are drawn for those sizes; 48 and 256 are whole-number upscales of them.
# Needs Aseprite (set ASEPRITE if it is not on PATH) and ImageMagick 7.
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

while read -r size layer scale; do
    "${ASEPRITE:-aseprite}" -b --layer "$layer" winaffin.aseprite \
        --scale "$scale" --crop "0,0,$size,$size" --save-as "$tmp/$size.png"
done <<EOF
16 16 1
24 24 1
32 32 1
48 24 2
256 32 8
EOF
magick "$tmp/16.png" "$tmp/24.png" "$tmp/32.png" "$tmp/48.png" "$tmp/256.png" \
    -type TrueColorAlpha -define icon:png-compression-size=256 winaffin.ico
