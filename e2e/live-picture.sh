#!/usr/bin/env bash
# Makes live-picture.h264 anew: one key picture, divided as `Part` in crates/st-api/src/view.rs says, each part in
# another colour. Needs an ffmpeg with libx264. tests/live.spec.ts knows the colours.
set -euo pipefail
cd "$(dirname "$0")"

draw=""
part() { # colour left top width height
  draw+="${draw:+,}drawbox=x=$2:y=$3:w=$4:h=$5:color=$1:t=fill"
}
part 0x8a1c26 0 0 1280 720      # the program
part 0x1d6b3c 0 720 1280 720    # the preview
part 0x274690 0 1440 320 180    # PRE
part 0x7a4b9a 320 1440 320 180  # PRO
part 0x9a7a1c 640 1440 320 180  # POST
part 0x444444 960 1440 320 180  # TEST

ffmpeg -v error -y -f lavfi -i color=black:s=1280x1620:r=30 -frames:v 1 \
  -vf "format=gbrp,$draw,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p" \
  -c:v libx264 -preset slow -crf 12 -refs 1 -level 4.0 -bf 0 \
  -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv \
  -x264-params "scenecut=0:info=0" -bsf:v h264_metadata=aud=remove -f h264 live-picture.h264
