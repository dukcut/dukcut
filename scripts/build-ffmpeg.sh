#!/bin/sh
# Builds FFmpeg and x264 as static libraries, so a dukcut binary built against
# them needs no FFmpeg installed where it runs.
#
#   scripts/build-ffmpeg.sh PREFIX
#   PKG_CONFIG_PATH=PREFIX/lib/pkgconfig cargo build --release --features static-ffmpeg
#
# Needs a C compiler, make, nasm (on x86_64), pkg-config, git, curl, xz and
# zlib headers. Runs on Linux and macOS; on macOS, MACOSX_DEPLOYMENT_TARGET
# sets the oldest macOS the libraries support.
# FFmpeg is built with every native decoder, demuxer and muxer, plus libx264
# for H.264 and its own AAC encoder; nothing else is detected or linked.
# x264 is GPL, so a binary linking it is distributed under the GPL.
set -eu

FFMPEG_VERSION=8.1.3
FFMPEG_SHA256=7138d28c96d9d3e3af4ee3d8cad72741f8ffb40da90c1112235dea3ecd3178a3
X264_COMMIT=b35605ace3ddf7c1a5d67a2eb553f034aef41d55 # head of x264's stable branch

[ $# -eq 1 ] || {
  sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}
mkdir -p "$1"
prefix=$(cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
jobs=$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)
if command -v sha256sum >/dev/null 2>&1; then
  sha256_check() { sha256sum -c -; }
else
  sha256_check() { shasum -a 256 -c -; } # macOS
fi

echo "== x264 $X264_COMMIT"
git init -q "$work/x264"
git -C "$work/x264" fetch -q --depth 1 https://code.videolan.org/videolan/x264.git "$X264_COMMIT"
git -C "$work/x264" checkout -q FETCH_HEAD
(
  cd "$work/x264"
  ./configure --prefix="$prefix" --enable-static --enable-pic --disable-cli --disable-opencl
  make -j"$jobs"
  make install
)

echo "== FFmpeg $FFMPEG_VERSION"
curl -fsSL "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz" -o "$work/ffmpeg.tar.xz"
echo "$FFMPEG_SHA256  $work/ffmpeg.tar.xz" | sha256_check
tar -xJf "$work/ffmpeg.tar.xz" -C "$work"
(
  cd "$work/ffmpeg-$FFMPEG_VERSION"
  PKG_CONFIG_PATH="$prefix/lib/pkgconfig" ./configure \
    --prefix="$prefix" \
    --pkg-config-flags=--static \
    --enable-static --disable-shared --enable-pic \
    --disable-autodetect --enable-zlib \
    --enable-gpl --enable-libx264 \
    --disable-programs --disable-doc --disable-network --disable-debug \
    --disable-avdevice --disable-avfilter
  make -j"$jobs"
  make install
)

# What a binary distribution has to carry along: the licenses and the sources.
licenses="$prefix/share/licenses"
mkdir -p "$licenses"
cp "$work/ffmpeg-$FFMPEG_VERSION/COPYING.GPLv2" "$licenses/FFmpeg-COPYING.GPLv2"
cp "$work/ffmpeg-$FFMPEG_VERSION/LICENSE.md" "$licenses/FFmpeg-LICENSE.md"
cp "$work/x264/COPYING" "$licenses/x264-COPYING"
cat >"$licenses/README" <<EOF
dukcut links these libraries statically. Both are licensed under the GNU GPL
version 2 or later, so this binary is distributed under the same terms.

FFmpeg $FFMPEG_VERSION  https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz
x264 $X264_COMMIT  https://code.videolan.org/videolan/x264/-/tree/$X264_COMMIT
EOF
echo "== installed into $prefix"
