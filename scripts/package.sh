#!/bin/sh
# Packages a release build as dist/ARCHIVE.tar.gz, holding ARCHIVE/dukcut, the
# README, docs and licenses, with its checksum in dist/ARCHIVE.tar.gz.sha256.
#
#   scripts/package.sh BINARY FFMPEG_PREFIX ARCHIVE
#
# FFMPEG_PREFIX is where scripts/build-ffmpeg.sh put FFmpeg and its licenses.
set -eu

[ $# -eq 3 ] || {
  sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}
binary=$1
prefix=$2
archive=$3

mkdir -p "dist/$archive"
cp "$binary" README.md "dist/$archive/"
cp -R docs "dist/$archive/docs"
cp -R "$prefix/share/licenses" "dist/$archive/licenses"
cp LICENSE "dist/$archive/licenses/dukcut-LICENSE"
case $(uname -s) in
  Darwin)
    # Leave out extended attributes and AppleDouble (._*) files, which other
    # tars warn about and which have no use where the archive is unpacked.
    COPYFILE_DISABLE=1 tar --no-xattrs -C dist -czf "dist/$archive.tar.gz" "$archive"
    if tar -tzf "dist/$archive.tar.gz" | grep -q '/\._' ||
      gzip -dc "dist/$archive.tar.gz" | grep -aq -e 'LIBARCHIVE\.xattr\.' -e 'SCHILY\.xattr\.'; then
      echo "dist/$archive.tar.gz holds extended attributes or ._ files" >&2
      exit 1
    fi
    (cd dist && shasum -a 256 "$archive.tar.gz" >"$archive.tar.gz.sha256")
    ;;
  *)
    tar -C dist -czf "dist/$archive.tar.gz" "$archive"
    (cd dist && sha256sum "$archive.tar.gz" >"$archive.tar.gz.sha256")
    ;;
esac
ls -l dist
