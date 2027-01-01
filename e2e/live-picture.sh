#!/usr/bin/env bash
# Makes live-picture.h264, live-program.h264, live-small.h264 and live-flash.h264 anew: one key picture each. The first is divided as `Part` in
# crates/st-api/src/view.rs says, each part in another colour, the second is what goes out, the third the same with few points, and the fourth that in white. Needs an ffmpeg with libx264.
# tests/live.spec.ts knows the colours.
set -euo pipefail
cd "$(dirname "$0")"

draw=""
part() { # colour left top width height
  draw+="${draw:+,}drawbox=x=$2:y=$3:w=$4:h=$5:color=$1:t=fill"
}
picture() { # file size level
  ffmpeg -v error -y -f lavfi -i "color=black:s=$2:r=30" -frames:v 1 \
    -vf "format=gbrp,$draw,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p" \
    -c:v libx264 -preset slow -crf 12 -refs 1 -level "$3" -bf 0 \
    -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv \
    -x264-params "scenecut=0:info=0" -bsf:v h264_metadata=aud=remove -f h264 "$1"
  draw=""
}

part 0x1d6b3c 0 0 1280 720     # the preview
part 0x274690 0 720 320 180    # PRE
part 0x7a4b9a 320 720 320 180  # PRO
part 0x9a7a1c 640 720 320 180  # POST
part 0x444444 960 720 320 180  # TEST
picture live-picture.h264 1280x900 4.0

part 0x8a1c26 0 0 1920 1080    # the program
picture live-program.h264 1920x1080 4.0

part 0x8a1c26 0 0 320 180
picture live-small.h264 320x180 4.0

part 0xffffff 0 0 320 180
picture live-flash.h264 320x180 4.0
