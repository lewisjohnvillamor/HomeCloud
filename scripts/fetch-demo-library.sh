#!/usr/bin/env bash
# Fills a folder with a small demo library: 19 NASA photographs (public
# domain), a few documents and a short video, laid out the way the README
# screenshots were taken. Point HOMECLOUD_LIBRARY or HOMECLOUD_STORAGE_ROOT at
# it to try HomeCloud with something to look at.
#
#   scripts/fetch-demo-library.sh ./data/demo-library
#
# Needs curl. FFmpeg is optional: without it there is no demo video.
set -euo pipefail

target="${1:-./data/demo-library}"
mkdir -p "$target"
cd "$target"

# folder|file name|NASA image id. Photographs from the NASA Image and Video
# Library, which are not subject to copyright in the United States.
photos=(
  "Photos/Space|Dumbbell Nebula.jpg|PIA14417"
  "Photos/Space|Ant Nebula.jpg|PIA04216"
  "Photos/Space|Skylab over Earth.jpg|sl4-143-4707"
  "Photos/Space|Skylab over Earth 2.jpg|sl4-143-4706"
  "Photos/Space|Sunset on Saturn's rings.jpg|PIA01270"
  "Photos/Space|Sunset on Eros.jpg|PIA02493"
  "Photos/Launches|PREFIRE-1 launch.jpg|KSC-20240525-PH-RKL01_0003"
  "Photos/Launches|PREFIRE-1 liftoff.jpg|KSC-20240525-PH-RKL01_0001"
  "Photos/Aircraft|Oblique wing in flight.jpg|EC76-6048"
  "Photos/Aircraft|DC-8 final flight.jpg|AFRC2024-0075-23"
  "Photos/Aircraft|ER-2 moonlight mission.jpg|AFRC2026-0012-420"
  "Photos/Kennedy Space Center|Young Astronaut Day.jpg|GRC-2015-C-07332"
  "Photos/Kennedy Space Center|Wreath laying.jpg|KSC-20190418-PH_KLS01_0012"
  "Photos/Kennedy Space Center|Wreath laying 2.jpg|KSC-20190418-PH_KLS01_0022"
  "Photos/Kennedy Space Center|Skylab 3 recovery ship.jpg|S73-36423"
  "Photos/Kennedy Space Center|Recovery ship at the pad.jpg|KSC-20180328-PH_KLS01_0037"
  "Photos/Kennedy Space Center|Working dogs.jpg|KSC-20190710-PH_KLS02_0051"
  "Photos/Kennedy Space Center|Tour de KSC.jpg|KSC-20190330-PH_JBS01_0063"
  "Photos/Kennedy Space Center|Electric cars.jpg|MSFC-1701311"
)

for entry in "${photos[@]}"; do
  IFS='|' read -r folder name id <<< "$entry"
  mkdir -p "$folder"
  [ -s "$folder/$name" ] && continue
  for size in medium orig; do
    if curl -fsSL -o "$folder/$name" "https://images-assets.nasa.gov/image/$id/$id~$size.jpg" 2>/dev/null; then
      break
    fi
  done
  [ -s "$folder/$name" ] || { echo "could not fetch $id" >&2; rm -f "$folder/$name"; }
done

mkdir -p Documents/Receipts Videos
printf 'Invoice 4021\nOne standby generator, delivered to the workshop.\nTotal 1,240.00\n' > "Documents/Receipts/Generator invoice.txt"
printf 'Dog licence renewal for Biscuit, due in March.\n' > "Documents/Dog licence.txt"
printf 'Launch day checklist\n- charge camera batteries\n- pack the long lens\n- arrive at the causeway two hours early\n' > "Documents/Launch day checklist.txt"

if command -v ffmpeg >/dev/null && [ ! -s "Videos/Launch day.mp4" ]; then
  ffmpeg -loglevel error -y -framerate 1/2 -pattern_type glob -i "Photos/Launches/*.jpg" \
    -vf "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,format=yuv420p" \
    -r 25 "Videos/Launch day.mp4"
fi

echo "demo library ready in $(pwd): $(find . -type f | wc -l) files"
