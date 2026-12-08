#!/bin/sh
# Installs a dukcut release on Linux (x86_64, arm64; glibc 2.28 or newer) or
# macOS 11 or newer (Apple silicon, Intel).
#
#   curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh -s -- --version v0.1.0
#
#   --version TAG   or DUKCUT_VERSION: a release tag, the latest release by default
#   --dir DIR       or DUKCUT_INSTALL_DIR: where to put dukcut, ~/.local/bin by default
#
# Run again to update: it replaces dukcut in DIR, and does nothing when that
# is already the release asked for. `dukcut update` runs this script, built
# into the binary, with --dir set to where that dukcut is.
#
# Optional: pass GITHUB_TOKEN (or GH_TOKEN) to fetch via the GitHub API
# instead of direct release URLs (for example to avoid rate limits).
set -eu

repo=dukcut/dukcut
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

os=$(uname -s)
arch=$(uname -m)
case $os in
  Linux)
    case $arch in
      x86_64 | amd64) target=x86_64-unknown-linux-gnu ;;
      aarch64 | arm64) target=aarch64-unknown-linux-gnu ;;
      *) fail "there are Linux builds for x86_64 and arm64 (aarch64), not $arch; see the README to build from source" ;;
    esac
    # A 64-bit kernel can run a 32-bit system (Raspberry Pi OS, for one).
    [ "$(getconf LONG_BIT 2>/dev/null || echo 64)" = 64 ] ||
      fail "this is a 32-bit system on a 64-bit $arch kernel; the Linux builds need a 64-bit one"
    # The Linux builds need glibc 2.28 or newer, which getconf reports.
    if libc=$(getconf GNU_LIBC_VERSION 2>/dev/null); then
      libc=${libc#glibc }
      major=${libc%%.*}
      minor=${libc#*.}
      minor=${minor%%.*}
      case $major.$minor in
        *[!0-9.]* | .* | *.) ;; # not a version we can compare; let the binary tell
        *)
          if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 28 ]; }; then
            fail "the Linux builds need glibc 2.28 or newer, this system has $libc; see the README to build from source"
          fi
          ;;
      esac
    elif ls /lib/ld-musl-* >/dev/null 2>&1; then
      fail "the Linux builds need glibc, and this system uses musl (Alpine?); see the README to build from source"
    fi
    ;;
  Darwin)
    # A shell running under Rosetta reports x86_64 on Apple silicon; take the
    # native build there.
    if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
      arch=arm64
    fi
    case $arch in
      arm64 | aarch64) target=aarch64-apple-darwin ;;
      x86_64) target=x86_64-apple-darwin ;;
      *) fail "there are macOS builds for Apple silicon (arm64) and Intel (x86_64), not $arch" ;;
    esac
    macos=$(sw_vers -productVersion 2>/dev/null || echo 0)
    case ${macos%%.*} in
      *[!0-9]* | '') ;;
      *) [ "${macos%%.*}" -ge 11 ] || fail "the macOS builds need macOS 11 or newer, this is $macos" ;;
    esac
    ;;
  MINGW* | MSYS* | CYGWIN*)
    fail "on Windows, install in PowerShell with: irm https://raw.githubusercontent.com/$repo/main/install.ps1 | iex (or run this script under WSL for the Linux build)"
    ;;
  *) fail "there are builds for Linux and macOS, not $os; see the README to build from source" ;;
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

# Stops here, before downloading, when the dukcut in $dir is release $1.
stop_if_installed() {
  [ -n "$1" ] && [ -x "$dir/dukcut" ] || return 0
  [ "$("$dir/dukcut" --version 2>/dev/null)" = "dukcut ${1#v}" ] || return 0
  echo "dukcut ${1#v} is already installed in $dir/dukcut"
  exit 0
}

if [ -z "$token" ]; then
  # Public repository: plain release download links.
  case $version in
    latest)
      base=https://github.com/$repo/releases/latest/download
      # The latest release's page redirects to its tag's; if it cannot be
      # read, the download below says why.
      tag=$(curl -fsSLI --retry 3 -o /dev/null -w '%{url_effective}' \
        "https://github.com/$repo/releases/latest" 2>/dev/null) || tag=
      case $tag in
        */releases/tag/*) stop_if_installed "${tag##*/}" ;;
      esac
      ;;
    *)
      base=https://github.com/$repo/releases/download/$version
      stop_if_installed "$version"
      ;;
  esac
  for file in "$archive.tar.gz" "$archive.tar.gz.sha256"; do
    curl -fsSL --retry 3 -o "$work/$file" "$base/$file" ||
      fail "could not download $base/$file (no such release?)"
  done
else
  # Authenticated download: find the assets through the API, then fetch each one.
  api=https://api.github.com/repos/$repo
  case $version in
    latest) release_url=$api/releases/latest ;;
    *) release_url=$api/releases/tags/$version ;;
  esac
  release=$(curl -fsSL --retry 3 -H "Authorization: Bearer $token" \
    -H "Accept: application/vnd.github+json" "$release_url") ||
    fail "could not read $release_url (no such release, or the token cannot read $repo)"
  stop_if_installed "$(printf '%s\n' "$release" | tr ',' '\n' |
    sed -n 's/^[{ ]*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)"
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

case $os in
  Darwin) needs="macOS 11 or newer" ;;
  *) needs="glibc 2.28 or newer" ;;
esac
installed=$("$dir/dukcut" --version) ||
  fail "$dir/dukcut was installed but does not run here (it needs $needs)"
echo "$installed installed to $dir/dukcut"

case :$PATH: in
  *:"$dir":*) ;;
  *)
    echo
    echo "$dir is not on your PATH. Add it, for example in ~/.profile:"
    echo "  export PATH=\"$dir:\$PATH\""
    ;;
esac
