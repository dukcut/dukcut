#!/bin/sh
# Installs a dukcut release (Linux x86_64 for now).
#
#   curl -fsSL https://raw.githubusercontent.com/duke3fx/dukcut/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/duke3fx/dukcut/main/install.sh | sh -s -- --version v0.1.0
#
#   --version TAG   or DUKCUT_VERSION: a release tag, the latest release by default
#   --dir DIR       or DUKCUT_INSTALL_DIR: where to put dukcut, ~/.local/bin by default
#
# While the repository is private, pass a GitHub token that can read it:
#   GITHUB_TOKEN=$(gh auth token) sh install.sh
set -eu

repo=duke3fx/dukcut
version=${DUKCUT_VERSION:-latest}
dir=${DUKCUT_INSTALL_DIR:-$HOME/.local/bin}
token=${GITHUB_TOKEN:-${GH_TOKEN:-}}

fail() {
  echo "dukcut install: $*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case $1 in
    --version) [ $# -ge 2 ] || fail "--version needs a tag"; version=$2; shift 2 ;;
    --dir) [ $# -ge 2 ] || fail "--dir needs a directory"; dir=$2; shift 2 ;;
    -h | --help)
      echo "Installs a dukcut release. See https://github.com/$repo#install"
      echo "  install.sh [--version TAG] [--dir DIR]"
      exit 0
      ;;
    *) fail "unknown argument: $1 (try --help)" ;;
  esac
done

case $(uname -s) in
  Linux) ;;
  *) fail "there are only Linux builds for now, not $(uname -s); see the README to build from source" ;;
esac
case $(uname -m) in
  x86_64 | amd64) target=x86_64-unknown-linux-gnu ;;
  *) fail "there are only x86_64 builds for now, not $(uname -m); see the README to build from source" ;;
esac
command -v curl >/dev/null 2>&1 || fail "curl is required"
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$@"; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$@"; }
else
  fail "sha256sum or shasum is required to check the download"
fi

archive=dukcut-$target
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -z "$token" ]; then
  # Public repository: plain release download links.
  case $version in
    latest) base=https://github.com/$repo/releases/latest/download ;;
    *) base=https://github.com/$repo/releases/download/$version ;;
  esac
  for file in "$archive.tar.gz" "$archive.tar.gz.sha256"; do
    curl -fsSL --retry 3 -o "$work/$file" "$base/$file" ||
      fail "could not download $base/$file (no such release? a private repository needs GITHUB_TOKEN)"
  done
else
  # Private repository: find the assets through the API, then fetch each one.
  api=https://api.github.com/repos/$repo
  case $version in
    latest) release_url=$api/releases/latest ;;
    *) release_url=$api/releases/tags/$version ;;
  esac
  release=$(curl -fsSL --retry 3 -H "Authorization: Bearer $token" \
    -H "Accept: application/vnd.github+json" "$release_url") ||
    fail "could not read $release_url (no such release, or the token cannot read $repo)"
  for file in "$archive.tar.gz" "$archive.tar.gz.sha256"; do
    # Each asset's API url comes just before its name in the release JSON.
    url=$(printf '%s\n' "$release" | tr ',' '\n' | awk -v name="\"$file\"" '
      /"url": *"https:\/\/api\.github\.com\/.*\/releases\/assets\/[0-9]+"/ {
        url = $0; sub(/.*"url": *"/, "", url); sub(/".*/, "", url)
      }
      /"name": *"/ {
        value = $0; sub(/.*"name": */, "", value); sub(/[ }]*$/, "", value)
        if (value == name && url != "") { print url; exit }
      }')
    [ -n "$url" ] || fail "the release has no $file"
    curl -fsSL --retry 3 -H "Authorization: Bearer $token" \
      -H "Accept: application/octet-stream" -o "$work/$file" "$url" ||
      fail "could not download $file"
  done
fi

(cd "$work" && sha256 -c "$archive.tar.gz.sha256" >/dev/null) ||
  fail "the download does not match its checksum"
tar -xzf "$work/$archive.tar.gz" -C "$work"

if ! mkdir -p "$dir" 2>/dev/null || [ ! -w "$dir" ]; then
  fail "cannot write to $dir; pick another place with --dir, or run as a user who can"
fi
# Copy then rename, so a dukcut that is running keeps working.
cp "$work/$archive/dukcut" "$dir/.dukcut.new"
chmod 755 "$dir/.dukcut.new"
mv -f "$dir/.dukcut.new" "$dir/dukcut"

installed=$("$dir/dukcut" --version) ||
  fail "$dir/dukcut was installed but does not run here (it needs glibc 2.28 or newer)"
echo "$installed installed to $dir/dukcut"

case :$PATH: in
  *:"$dir":*) ;;
  *)
    echo
    echo "$dir is not on your PATH. Add it, for example in ~/.profile:"
    echo "  export PATH=\"$dir:\$PATH\""
    ;;
esac
