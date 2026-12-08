#!/bin/sh
# Builds FFmpeg and its codec libraries as static libraries, so a dukcut binary
# built against them needs no FFmpeg installed where it runs.
#
#   scripts/build-ffmpeg.sh PREFIX
#   ARCH=x86_64 scripts/build-ffmpeg.sh PREFIX   # cross-compile on Apple silicon
#   PKG_CONFIG_PATH=PREFIX/lib/pkgconfig cargo build --release --features static-ffmpeg
#
# Needs C and C++ compilers, cmake, make, nasm (on x86_64), pkg-config, git,
# curl, xz and zlib headers. Runs on Linux, macOS and Windows (MSYS2 MINGW64);
# on macOS, MACOSX_DEPLOYMENT_TARGET sets the oldest macOS the libraries
# support, and ARCH overrides uname -m.
# FFmpeg is built with every native decoder (plus libvpx for VP8/VP9 alpha),
# demuxer and muxer, and every encoder dukcut writes (libx264, libx265,
# libvpx-vp9, libsvtav1, ProRes, GIF, AAC, libopus, libvorbis, libmp3lame,
# FLAC, PCM) plus the hardware encoders that need no linked library:
# VideoToolbox on macOS, and NVENC on Linux and Windows via nv-codec-headers
# (MIT), which load NVIDIA's driver at run time. FFmpeg is configured with
# --enable-gpl --enable-version3 (GPLv3), compatible with dukcut's AGPL-3.0.
set -eu

FFMPEG_VERSION=8.1.3
FFMPEG_SHA256=7138d28c96d9d3e3af4ee3d8cad72741f8ffb40da90c1112235dea3ecd3178a3
X264_COMMIT=b35605ace3ddf7c1a5d67a2eb553f034aef41d55 # head of x264's stable branch
X265_TAG=4.2
LIBVPX_TAG=v1.15.2
SVT_AV1_TAG=v3.1.2
OPUS_VERSION=1.6.1
OPUS_SHA256=6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1
OGG_VERSION=1.3.6
OGG_SHA256=5c8253428e181840cd20d41f3ca16557a9cc04bad4a3d04cce84808677fa1061
VORBIS_VERSION=1.3.7
VORBIS_SHA256=b33cc4934322bcbf6efcbacf49e3ca01aadbea4114ec9589d1b1e9d20f72954b
LAME_VERSION=3.100
LAME_SHA256=ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
# The oldest headers FFmpeg 8.1 takes with AV1; they need NVIDIA driver 530 or later.
NV_CODEC_HEADERS=n12.1.14.0

[ $# -eq 1 ] || {
  sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}
mkdir -p "$1"
prefix=$(cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
jobs=$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)
raw_os=$(uname -s)
case $raw_os in
  MINGW* | MSYS*) os=Windows ;;
  *) os=$raw_os ;;
esac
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

fetch_git() {
  dir=$1
  url=$2
  ref=$3
  git init -q "$dir"
  case $ref in
    refs/tags/*) git -C "$dir" fetch -q --depth 1 "$url" "$ref:$ref" ;;
    *) git -C "$dir" fetch -q --depth 1 "$url" "$ref" ;;
  esac
  git -C "$dir" checkout -q FETCH_HEAD
}

fetch_tar() {
  url=$1
  sha=$2
  file=$3
  curl -fsSL --retry 3 "$url" -o "$file"
  echo "$sha  $file" | sha256_check
}

# Common flags for autotools and CMake builds.
auto_cflags="-O2"
if [ "$os" != Windows ]; then
  auto_cflags="$auto_cflags -fPIC"
fi
auto_ldflags=""
auto_host=""
if [ "$os" = Darwin ]; then
  auto_cflags="$auto_cflags -arch $arch"
  auto_ldflags="-arch $arch"
  if [ -n "${MACOSX_DEPLOYMENT_TARGET:-}" ]; then
    auto_cflags="$auto_cflags -mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET"
    auto_ldflags="$auto_ldflags -mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET"
  fi
  if [ "$cross_darwin" = 1 ]; then
    auto_host="$arch-apple-darwin"
  fi
fi

# Runs cmake with common static-library and cross-compilation flags.
run_cmake() {
  src=$1
  bld=$2
  shift 2
  set -- -S "$src" -B "$bld" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$prefix" \
    -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    "$@"
  if [ "$os" = Windows ]; then
    set -- -G "Unix Makefiles" "$@"
  fi
  if [ "$os" = Darwin ]; then
    set -- "$@" "-DCMAKE_OSX_ARCHITECTURES=$arch"
    if [ -n "${MACOSX_DEPLOYMENT_TARGET:-}" ]; then
      set -- "$@" "-DCMAKE_OSX_DEPLOYMENT_TARGET=$MACOSX_DEPLOYMENT_TARGET"
    fi
    if [ "$cross_darwin" = 1 ]; then
      set -- "$@" -DCMAKE_SYSTEM_NAME=Darwin "-DCMAKE_SYSTEM_PROCESSOR=$arch"
    fi
  fi
  cmake "$@"
  cmake --build "$bld" -j"$jobs"
  cmake --install "$bld"
}

export PKG_CONFIG_PATH="$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"

echo "== x264 $X264_COMMIT"
fetch_git "$work/x264" https://code.videolan.org/videolan/x264.git "$X264_COMMIT"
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

echo "== x265 $X265_TAG"
fetch_git "$work/x265" https://bitbucket.org/multicoreware/x265_git.git "refs/tags/$X265_TAG"
run_cmake "$work/x265/source" "$work/x265-build" \
  -DLIB_INSTALL_DIR=lib \
  -DENABLE_SHARED=OFF \
  -DENABLE_CLI=OFF
# x265's CMake strips -lpthread from x265.pc, which breaks static linking on
# glibc < 2.34 (such as manylinux_2_28) and Windows MinGW where pthreads is a
# separate library.
case $os in
  Linux | Windows)
    if [ -f "$prefix/lib/pkgconfig/x265.pc" ] && ! grep -q -- '-lpthread' "$prefix/lib/pkgconfig/x265.pc"; then
      sed 's/^Libs\.private:.*/& -lpthread/' "$prefix/lib/pkgconfig/x265.pc" >"$prefix/lib/pkgconfig/x265.pc.new"
      mv "$prefix/lib/pkgconfig/x265.pc.new" "$prefix/lib/pkgconfig/x265.pc"
    fi
    ;;
esac

echo "== libvpx $LIBVPX_TAG"
fetch_git "$work/libvpx" https://github.com/webmproject/libvpx.git "refs/tags/$LIBVPX_TAG"
(
  cd "$work/libvpx"
  set -- --prefix="$prefix" --enable-static --disable-shared --enable-pic \
    --disable-examples --disable-tools --disable-docs --disable-unit-tests \
    --enable-vp8 --enable-vp9 --enable-vp9-highbitdepth
  case $os in
    Darwin)
      case $arch in
        arm64 | aarch64) set -- "$@" --target=arm64-darwin20-gcc ;;
        x86_64) set -- "$@" --target=x86_64-darwin20-gcc ;;
      esac
      ;;
    Windows)
      set -- "$@" --target=x86_64-win64-gcc
      ;;
  esac
  ./configure "$@"
  make -j"$jobs"
  make install
)

echo "== SVT-AV1 $SVT_AV1_TAG"
fetch_git "$work/svt-av1" https://gitlab.com/AOMediaCodec/SVT-AV1.git "refs/tags/$SVT_AV1_TAG"
run_cmake "$work/svt-av1" "$work/svt-av1-build" \
  -DBUILD_SHARED_LIBS=OFF \
  -DBUILD_APPS=OFF \
  -DBUILD_DEC=OFF \
  -DBUILD_TESTING=OFF \
  -DSVT_AV1_LTO=OFF

echo "== opus $OPUS_VERSION"
fetch_tar "https://downloads.xiph.org/releases/opus/opus-$OPUS_VERSION.tar.gz" \
  "$OPUS_SHA256" "$work/opus.tar.gz"
tar -xzf "$work/opus.tar.gz" -C "$work"
(
  cd "$work/opus-$OPUS_VERSION"
  set -- --prefix="$prefix" --enable-static --disable-shared --with-pic \
    --disable-doc --disable-extra-programs
  if [ -n "$auto_host" ]; then
    set -- "$@" --host="$auto_host"
  fi
  CFLAGS="$auto_cflags" LDFLAGS="$auto_ldflags" ./configure "$@"
  make -j"$jobs"
  make install
)

echo "== libogg $OGG_VERSION"
fetch_tar "https://downloads.xiph.org/releases/ogg/libogg-$OGG_VERSION.tar.xz" \
  "$OGG_SHA256" "$work/libogg.tar.xz"
tar -xJf "$work/libogg.tar.xz" -C "$work"
(
  cd "$work/libogg-$OGG_VERSION"
  set -- --prefix="$prefix" --enable-static --disable-shared --with-pic
  if [ -n "$auto_host" ]; then
    set -- "$@" --host="$auto_host"
  fi
  CFLAGS="$auto_cflags" LDFLAGS="$auto_ldflags" ./configure "$@"
  make -j"$jobs"
  make install
)

echo "== libvorbis $VORBIS_VERSION"
fetch_tar "https://downloads.xiph.org/releases/vorbis/libvorbis-$VORBIS_VERSION.tar.xz" \
  "$VORBIS_SHA256" "$work/libvorbis.tar.xz"
tar -xJf "$work/libvorbis.tar.xz" -C "$work"
(
  cd "$work/libvorbis-$VORBIS_VERSION"
  # Modern macOS clang rejects the obsolete -force_cpusubtype_ALL flag.
  sed 's/ -force_cpusubtype_ALL//g' configure >configure.new
  mv configure.new configure
  chmod +x configure
  set -- --prefix="$prefix" --enable-static --disable-shared --with-pic \
    --with-ogg="$prefix" --disable-oggtest
  if [ -n "$auto_host" ]; then
    set -- "$@" --host="$auto_host"
  fi
  CFLAGS="$auto_cflags" LDFLAGS="$auto_ldflags" ./configure "$@"
  make -j"$jobs"
  make install
)

echo "== lame $LAME_VERSION"
fetch_tar "https://downloads.sourceforge.net/project/lame/lame/$LAME_VERSION/lame-$LAME_VERSION.tar.gz" \
  "$LAME_SHA256" "$work/lame.tar.gz"
tar -xzf "$work/lame.tar.gz" -C "$work"
(
  cd "$work/lame-$LAME_VERSION"
  set -- --prefix="$prefix" --enable-static --disable-shared --with-pic \
    --disable-frontend --disable-decoder
  # LAME 3.100's config.guess predates Apple silicon; name the host explicitly on macOS.
  if [ "$os" = Darwin ]; then
    case $arch in
      arm64 | aarch64) set -- "$@" --host=aarch64-apple-darwin ;;
      *) set -- "$@" --host="$arch-apple-darwin" ;;
    esac
  fi
  CFLAGS="$auto_cflags" LDFLAGS="$auto_ldflags" ./configure "$@"
  make -j"$jobs"
  make install
)

# Hardware encoders, each only where it is free to have.
encoders=libx264,libx265,libvpx_vp9,libsvtav1,prores_ks,gif,aac,libopus,libvorbis,libmp3lame,flac,pcm_s24le,pcm_s16le
case $os in
  Darwin)
    encoders=$encoders,h264_videotoolbox,hevc_videotoolbox,prores_videotoolbox
    ;;
  Linux | Windows)
    echo "== nv-codec-headers $NV_CODEC_HEADERS"
    fetch_git "$work/nv-codec-headers" https://github.com/FFmpeg/nv-codec-headers.git "$NV_CODEC_HEADERS"
    make -C "$work/nv-codec-headers" install PREFIX="$prefix"
    encoders=$encoders,h264_nvenc,hevc_nvenc,av1_nvenc
    ;;
esac

echo "== FFmpeg $FFMPEG_VERSION"
fetch_tar "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz" \
  "$FFMPEG_SHA256" "$work/ffmpeg.tar.xz"
tar -xJf "$work/ffmpeg.tar.xz" -C "$work"
(
  cd "$work/ffmpeg-$FFMPEG_VERSION"
  extra_cflags="-I$prefix/include"
  extra_ldflags="-L$prefix/lib"
  set -- \
    --prefix="$prefix" \
    --pkg-config-flags=--static \
    --enable-static --disable-shared --enable-pic \
    --disable-autodetect --enable-zlib \
    --enable-gpl --enable-version3 \
    --enable-libx264 --enable-libx265 --enable-libvpx --enable-libsvtav1 \
    --enable-libopus --enable-libvorbis --enable-libmp3lame \
    --disable-encoders --enable-encoder="$encoders" \
    --disable-hwaccels \
    --disable-protocols --enable-protocol=file \
    --disable-programs --disable-doc --disable-network --disable-debug \
    --disable-avdevice --disable-avfilter
  case $os in
    Darwin) set -- "$@" --enable-videotoolbox ;;
    Linux | Windows) set -- "$@" --enable-ffnvcodec --enable-nvenc ;;
  esac
  if [ "$cross_darwin" = 1 ]; then
    extra_cflags="$extra_cflags -arch $arch"
    extra_ldflags="$extra_ldflags -arch $arch"
    set -- "$@" --enable-cross-compile --arch="$arch" --target-os=darwin \
      --cc="clang -arch $arch" --cxx="clang++ -arch $arch"
  fi
  set -- "$@" --extra-cflags="$extra_cflags" --extra-ldflags="$extra_ldflags"
  if ! PKG_CONFIG_PATH="$prefix/lib/pkgconfig" ./configure "$@"; then
    tail -n 60 ffbuild/config.log >&2 || true
    exit 1
  fi
  make -j"$jobs"
  make install
)

# What a binary distribution has to carry along: the licenses and the sources.
licenses="$prefix/share/licenses"
mkdir -p "$licenses"
cp "$work/ffmpeg-$FFMPEG_VERSION/COPYING.GPLv3" "$licenses/FFmpeg-COPYING.GPLv3"
cp "$work/ffmpeg-$FFMPEG_VERSION/LICENSE.md" "$licenses/FFmpeg-LICENSE.md"
cp "$work/x264/COPYING" "$licenses/x264-COPYING"
cp "$work/x265/COPYING" "$licenses/x265-COPYING"
cp "$work/libvpx/LICENSE" "$licenses/libvpx-LICENSE"
cp "$work/libvpx/PATENTS" "$licenses/libvpx-PATENTS"
cp "$work/svt-av1/LICENSE.md" "$licenses/SVT-AV1-LICENSE.md"
cp "$work/svt-av1/PATENTS.md" "$licenses/SVT-AV1-PATENTS.md"
cp "$work/opus-$OPUS_VERSION/COPYING" "$licenses/opus-COPYING"
cp "$work/libogg-$OGG_VERSION/COPYING" "$licenses/libogg-COPYING"
cp "$work/libvorbis-$VORBIS_VERSION/COPYING" "$licenses/libvorbis-COPYING"
cp "$work/lame-$LAME_VERSION/COPYING" "$licenses/lame-COPYING"
cp "$work/lame-$LAME_VERSION/LICENSE" "$licenses/lame-LICENSE"
cat >"$licenses/README" <<EOF
dukcut is licensed under the GNU Affero General Public License v3.0
(see dukcut-LICENSE).

This binary statically links FFmpeg (built under the GNU GPL version 3, see
FFmpeg-COPYING.GPLv3 and FFmpeg-LICENSE.md), x264 (GPLv2+, x264-COPYING),
x265 (GPLv2+, x265-COPYING), libvpx (BSD-3-Clause, libvpx-LICENSE and
libvpx-PATENTS), SVT-AV1 (BSD-3-Clause-Clear, SVT-AV1-LICENSE.md and
SVT-AV1-PATENTS.md), Opus (BSD-3-Clause, opus-COPYING), libogg (BSD-3-Clause,
libogg-COPYING), libvorbis (BSD-3-Clause, libvorbis-COPYING) and LAME
(LGPLv2+, lame-COPYING and lame-LICENSE), and is distributed under the GNU
AGPLv3 and GPLv3 terms.

FFmpeg $FFMPEG_VERSION  https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz
x264 $X264_COMMIT  https://code.videolan.org/videolan/x264/-/tree/$X264_COMMIT
x265 $X265_TAG  https://bitbucket.org/multicoreware/x265_git/src/$X265_TAG/
libvpx $LIBVPX_TAG  https://github.com/webmproject/libvpx/tree/$LIBVPX_TAG
SVT-AV1 $SVT_AV1_TAG  https://gitlab.com/AOMediaCodec/SVT-AV1/-/tree/$SVT_AV1_TAG
Opus $OPUS_VERSION  https://downloads.xiph.org/releases/opus/opus-$OPUS_VERSION.tar.gz
libogg $OGG_VERSION  https://downloads.xiph.org/releases/ogg/libogg-$OGG_VERSION.tar.xz
libvorbis $VORBIS_VERSION  https://downloads.xiph.org/releases/vorbis/libvorbis-$VORBIS_VERSION.tar.xz
LAME $LAME_VERSION  https://downloads.sourceforge.net/project/lame/lame/$LAME_VERSION/lame-$LAME_VERSION.tar.gz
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
