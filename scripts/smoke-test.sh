#!/bin/sh
# Checks that a dukcut binary works on this machine: renders a short project,
# reads the result back as a source and takes a frame from it. Needs no media
# and no fonts, so it runs on a bare system. With --all-codecs, also checks
# every optional video and audio codec (HEVC, VP9 + alpha, AV1, MP3, Opus,
# Vorbis, FLAC, WAV, M4A), as shipped in release binaries.
#
#   scripts/smoke-test.sh [--all-codecs] path/to/dukcut
set -eu

all_codecs=0
if [ "${1:-}" = --all-codecs ]; then
  all_codecs=1
  shift
fi

[ $# -eq 1 ] || {
  sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}
dukcut=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

"$dukcut" --version
for schema in --ops --answers --transcript; do
  "$dukcut" schema "$schema" > schema.json
  test -s schema.json
done

cat >cards.json <<'EOF'
{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
 "tracks": [{"id": "v", "kind": "video", "clips": [
   {"id": "red", "start": 0, "duration": 1, "shape": {"size": [1, 1], "color": "#ff0000"}},
   {"id": "dot", "start": 1, "duration": 1, "fade_in": 0.5,
    "shape": {"kind": "ellipse", "size": [0.3, 0.5], "color": "#ffffff"},
    "grade": {"temperature": 0.3}, "effects": {"blur": 0.02}}]}]}
EOF
"$dukcut" validate cards.json
"$dukcut" render cards.json -o cards.mp4
"$dukcut" probe cards.mp4
# Formats that need only FFmpeg's own encoders.
"$dukcut" render cards.json -o cards.mov --codec prores
"$dukcut" render cards.json -o cards.gif --width 160
if [ "$all_codecs" = 1 ]; then
  # Every optional video codec, plus VP9 with alpha round-tripped through probe.
  "$dukcut" render cards.json -o cards-hevc.mp4 --codec hevc
  "$dukcut" probe cards-hevc.mp4
  "$dukcut" render cards.json -o cards-av1.mp4 --codec av1
  "$dukcut" probe cards-av1.mp4
  "$dukcut" render cards.json -o cards.webm
  "$dukcut" probe cards.webm
  cat >overlay.json <<'EOF'
{"version": 1, "output": {"width": 160, "height": 90, "fps": 15, "background": "transparent"},
 "tracks": [{"id": "v", "kind": "video", "clips": [
   {"id": "dot", "start": 0, "duration": 0.5,
    "shape": {"kind": "ellipse", "size": [0.5, 0.5], "color": "#00ff00"}}]}]}
EOF
  "$dukcut" render overlay.json -o overlay.webm
  "$dukcut" --json probe overlay.webm | grep -q '"alpha":true'
  if "$dukcut" --json probe overlay.webm | grep -q '"alpha_undecodable":true'; then
    echo "VP9 alpha could not be decoded back" >&2
    exit 1
  fi
  # A 1-second silent 48 kHz 16-bit mono WAV made with POSIX tools alone, to
  # exercise every audio encoder without external media.
  {
    printf 'RIFF\044\167\001\000WAVEfmt \020\000\000\000\001\000\001\000\200\273\000\000\000\167\001\000\002\000\020\000data\000\167\001\000'
    dd if=/dev/zero bs=96000 count=1 2>/dev/null
  } >silence.wav
  cat >audio.json <<'EOF'
{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
 "assets": {"s": {"path": "silence.wav"}},
 "tracks": [{"id": "a", "kind": "audio", "clips": [
   {"id": "c", "asset": "s", "start": 0, "duration": 0.5}]}]}
EOF
  for ext in wav flac m4a mp3 opus ogg; do
    "$dukcut" render audio.json -o "out.$ext"
    "$dukcut" probe "out.$ext"
  done
fi
"$dukcut" analyze cards.mp4
# Where the time of a render goes.
"$dukcut" bench cards.json
# The hardware encoders this machine has, and a render that uses the first
# that opens or, with none, falls back to software.
"$dukcut" encoders
"$dukcut" render cards.json -o cards-auto.mp4 --encoder auto
"$dukcut" probe cards-auto.mp4

# A vertical variant of the same project, rendered for a platform beside
# the main render (variant.vertical.mp4), and the platform's limits.
cat >variant.json <<'EOF'
{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
 "tracks": [{"id": "v", "kind": "video", "clips": [
   {"id": "red", "start": 0, "duration": 1, "shape": {"size": [1, 1], "color": "#ff0000"}}]}],
 "variants": {"vertical": {"width": 180, "height": 320, "fit": "contain"}}}
EOF
"$dukcut" render variant.json --variant vertical --for tiktok
[ -s variant.vertical.mp4 ]
"$dukcut" --json check variant.json --for tiktok --no-pictures | grep -q preset_aspect
"$dukcut" --json presets | grep -q '"tiktok"'

# The rendered file as a source: decoding, stream copy and a still.
cat >reuse.json <<'EOF'
{"version": 1, "output": {"width": 320, "height": 180, "fps": 30},
 "assets": {"cards": {"path": "cards.mp4"}},
 "tracks": [{"id": "v", "kind": "video", "clips": [
   {"id": "c", "asset": "cards", "start": 0, "in": 0.5, "duration": 1.5}]}]}
EOF
"$dukcut" render reuse.json -o reuse.mp4
"$dukcut" frame reuse.json --at 1 -o frame.png
[ -s frame.png ]
# A punch-in: scale keys on the clip, and a frame pushed in.
"$dukcut" edit reuse.json '{"op": "punch_in", "track": "v", "range": [0.5, 1], "scale": 1.2, "to": [0.5, 0]}'
grep -q '"v": 1.2' reuse.json
"$dukcut" frame reuse.json --at 0.75 -o punched.png
[ -s punched.png ]

# A transcript converted from subtitles, linked to an asset and read back.
printf '1\n00:00:00,500 --> 00:00:01,000\nHello there\n' >cards.srt
"$dukcut" transcribe cards.mp4 --import cards.srt
[ -s cards.mp4.transcript.json ]
"$dukcut" edit reuse.json '{"op": "set_asset", "id": "cards", "fields": {"transcript": "cards.mp4.transcript.json"}}'
"$dukcut" words reuse.json
# A word corrected in the transcript, which still reads.
"$dukcut" correct cards.mp4 --replace 'there=world'
grep -q '"text": "Hello world"' cards.mp4.transcript.json
"$dukcut" validate reuse.json
# Subtitles added as text clips, then exported from their track to files
# beside the video; the project is left as it is. Text needs a font, which
# a bare system has none of: there this part is left out.
if "$dukcut" subtitles reuse.json cards.srt >subtitles.out 2>&1; then
  cat subtitles.out
  cp reuse.json reuse.before.json
  "$dukcut" subtitles reuse.json --export reuse.srt --from subs
  "$dukcut" subtitles reuse.json --export reuse.vtt --from subs
  cmp reuse.json reuse.before.json
  grep -q '^00:00:00,500 --> 00:00:01,000$' reuse.srt && grep -q 'Hello there' reuse.srt
  [ "$(head -n 1 reuse.vtt)" = WEBVTT ]
  if "$dukcut" subtitles reuse.json --export styled.srt --font any.ttf 2>/dev/null; then
    echo "--export took a styling flag" >&2
    exit 1
  fi

  # A text style: captions that use it, restyled in one edit; it cannot be
  # removed while they use it, and an unknown one is refused.
  "$dukcut" edit reuse.json '{"op": "add_style", "id": "cap", "fields": {"size": 0.08, "outline": 0.1}}'
  "$dukcut" subtitles reuse.json cards.srt --track styled --use cap
  grep -q '"style": "cap"' reuse.json
  "$dukcut" edit reuse.json '{"op": "set_style", "style": "cap", "fields": {"color": "#ffd400"}}'
  if "$dukcut" edit reuse.json '{"op": "remove_style", "id": "cap"}' 2>/dev/null; then
    echo "a style in use was removed" >&2
    exit 1
  fi
  if "$dukcut" subtitles reuse.json cards.srt --track other --use nope 2>/dev/null; then
    echo "subtitles took an unknown style" >&2
    exit 1
  fi
  "$dukcut" validate reuse.json
elif grep -q no_font subtitles.out; then
  echo "no font installed: leaving out subtitles and text styles"
else
  cat subtitles.out >&2
  exit 1
fi

# The agent skill built in, installed in a home of its own and updated.
home_dir=$work
if command -v cygpath >/dev/null 2>&1; then
  home_dir=$(cygpath -w "$work")
fi
HOME=$home_dir USERPROFILE=$home_dir XDG_CONFIG_HOME='' "$dukcut" skills install
[ -s .claude/skills/dukcut/SKILL.md ] && [ -s .config/opencode/skills/dukcut/SKILL.md ]
HOME=$home_dir USERPROFILE=$home_dir XDG_CONFIG_HOME='' "$dukcut" skills update

# A directory laid out for an agent, whose first project is valid: it has
# a title, so on a system with no font that is the one thing wrong with it.
"$dukcut" init channel
[ -s channel/AGENTS.md ] && [ -s channel/STYLE.md ]
if ! "$dukcut" validate channel/videos/main/project.json >init.out 2>&1 &&
  ! grep -q no_font init.out; then
  cat init.out >&2
  exit 1
fi

echo "smoke test passed"
