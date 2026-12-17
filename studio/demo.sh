#!/bin/sh
set -eu
cd "$(dirname "$0")"
dir=$(mktemp -d)
trap 'rm -rf -- "${dir:?}"' EXIT
ffmpeg -loglevel error -f lavfi -i testsrc2=s=1920x1080:r=30 \
    -f lavfi -i sine=frequency=440 -t 6 -preset ultrafast -c:a aac "$dir/clip.mp4"
cat > "$dir/project.json" <<'JSON'
{
  "version": 1,
  "output": {"width":1920,"height":1080,"fps":30},
  "assets": {"sample":{"path":"clip.mp4"}},
  "tracks": [{"id":"V1","kind":"video","clips":[
    {"id":"opening","asset":"sample","start":0,"duration":3},
    {"id":"end","asset":"sample","start":3,"in":3,"duration":3}
  ]}]
}
JSON
cargo run --locked -- "$dir/project.json"
