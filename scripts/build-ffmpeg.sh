#!/bin/sh
# Builds FFmpeg and x264 as static libraries, so a dukcut binary built against
# them needs no FFmpeg installed where it runs.
#
#   scripts/build-ffmpeg.sh PREFIX
#   ARCH=x86_64 scripts/build-ffmpeg.sh PREFIX   # cross-compile on Apple silicon
#   PKG_CONFIG_PATH=PREFIX/lib/pkgconfig cargo build --release --features static-ffmpeg
#
# Needs a C compiler, make, nasm (on x86_64), pkg-config, git, curl, xz and
# zlib headers. Runs on Linux and macOS; on macOS, MACOSX_DEPLOYMENT_TARGET
# sets the oldest macOS the libraries support, and ARCH overrides uname -m.
# FFmpeg is built with every native decoder, demuxer and muxer, and only the
# encoders dukcut writes (libx264, ProRes, GIF, AAC, FLAC, PCM) plus the
# hardware encoders that need no library: VideoToolbox on macOS, and on Linux
# NVENC, whose headers (nv-codec-headers, MIT) load NVIDIA's driver at run
# time. FFmpeg is configured with --enable-gpl --enable-version3 (GPLv3) and
# x264 is GPLv2+, compatible with dukcut's AGPL-3.0 license.
set -eu

FFMPEG_VERSION=8.1.3
FFMPEG_SHA256=7138d28c96d9d3e3af4ee3d8cad72741f8ffb40da90c1112235dea3ecd3178a3
X264_COMMIT=b35605ace3ddf7c1a5d67a2eb553f034aef41d55 # head of x264's stable branch
# The oldest headers FFmpeg 8.1 takes with AV1; they need NVIDIA driver 530 or later.
NV_CODEC_HEADERS=n12.1.14.0

[ $# -eq 1 ] || {
  sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}
mkdir -p "$1"
prefix=$(cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
jobs=$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)
os=$(uname -s)
host_arch=$(uname -m)
arch=${ARCH:-$host_arch}
cross_darwin=0
if [ "$os" = Darwin ] && [ "$arch" != "$host_arch" ]; then
  cross_darwin=1
fi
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
  set -- --prefix="$prefix" --enable-static --enable-pic --bit-depth=8 --disable-cli --disable-opencl
  if [ "$cross_darwin" = 1 ]; then
    set -- "$@" --host="$arch-apple-darwin" \
      --extra-cflags="-arch $arch" --extra-ldflags="-arch $arch"
    CC="clang -arch $arch" ./configure "$@"
  else
    ./configure "$@"
  fi
  make -j"$jobs"
  make install
)

# Hardware encoders, each only where it is free to have.
encoders=libx264,prores_ks,gif,aac,flac,pcm_s24le,pcm_s16le
case $os in
  Darwin)
    encoders=$encoders,h264_videotoolbox,hevc_videotoolbox,prores_videotoolbox
    ;;
  Linux)
    echo "== nv-codec-headers $NV_CODEC_HEADERS"
    git init -q "$work/nv-codec-headers"
    git -C "$work/nv-codec-headers" fetch -q --depth 1 https://github.com/FFmpeg/nv-codec-headers.git "$NV_CODEC_HEADERS"
    git -C "$work/nv-codec-headers" checkout -q FETCH_HEAD
    make -C "$work/nv-codec-headers" install PREFIX="$prefix"
    encoders=$encoders,h264_nvenc,hevc_nvenc,av1_nvenc
    ;;
esac

echo "== FFmpeg $FFMPEG_VERSION"
curl -fsSL "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz" -o "$work/ffmpeg.tar.xz"
echo "$FFMPEG_SHA256  $work/ffmpeg.tar.xz" | sha256_check
tar -xJf "$work/ffmpeg.tar.xz" -C "$work"
(
  cd "$work/ffmpeg-$FFMPEG_VERSION"
  set -- \
    --prefix="$prefix" \
    --pkg-config-flags=--static \
    --enable-static --disable-shared --enable-pic \
    --disable-autodetect --enable-zlib \
    --enable-gpl --enable-version3 --enable-libx264 \
    --disable-encoders --enable-encoder="$encoders" \
    --disable-hwaccels \
    --disable-protocols --enable-protocol=file \
    --disable-programs --disable-doc --disable-network --disable-debug \
    --disable-avdevice --disable-avfilter
  case $os in
    Darwin) set -- "$@" --enable-videotoolbox ;;
    Linux) set -- "$@" --enable-ffnvcodec --enable-nvenc ;;
  esac
  if [ "$cross_darwin" = 1 ]; then
    set -- "$@" --enable-cross-compile --arch="$arch" --target-os=darwin \
      --cc="clang -arch $arch" \
      --extra-cflags="-arch $arch" --extra-ldflags="-arch $arch"
  fi
  PKG_CONFIG_PATH="$prefix/lib/pkgconfig" ./configure "$@"
  make -j"$jobs"
  make install
)

# What a binary distribution has to carry along: the licenses and the sources.
licenses="$prefix/share/licenses"
mkdir -p "$licenses"
cp "$work/ffmpeg-$FFMPEG_VERSION/COPYING.GPLv3" "$licenses/FFmpeg-COPYING.GPLv3"
cp "$work/ffmpeg-$FFMPEG_VERSION/LICENSE.md" "$licenses/FFmpeg-LICENSE.md"
cp "$work/x264/COPYING" "$licenses/x264-COPYING"
cat >"$licenses/README" <<EOF
dukcut is licensed under the GNU Affero General Public License v3.0
(see dukcut-LICENSE).

This binary statically links FFmpeg (built under the GNU GPL version 3, see
FFmpeg-COPYING.GPLv3 and FFmpeg-LICENSE.md) and x264 (GNU GPL version 2 or
later, see x264-COPYING), and is distributed under the GNU AGPLv3 and GNU
GPLv3 terms.

FFmpeg $FFMPEG_VERSION  https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz
x264 $X264_COMMIT  https://code.videolan.org/videolan/x264/-/tree/$X264_COMMIT
EOF
if [ -d "$work/nv-codec-headers" ]; then
  # The headers carry their license, MIT, at the top.
  sed -n '1,/\*\//p' "$work/nv-codec-headers/include/ffnvcodec/nvEncodeAPI.h" \
    >"$licenses/nv-codec-headers-LICENSE"
  cat >>"$licenses/README" <<EOF

FFmpeg's NVENC encoders are compiled with NVIDIA's nv-codec-headers
$NV_CODEC_HEADERS (MIT, see nv-codec-headers-LICENSE), which load the NVIDIA
driver when one is installed; nothing of NVIDIA's is linked.
https://github.com/FFmpeg/nv-codec-headers/tree/$NV_CODEC_HEADERS
EOF
fi
echo "== installed into $prefix"
