# Building from source

For contributors, and for systems without a prebuilt release (musl systems
such as Alpine, 32-bit systems, Windows ARM64). Also how releases are
made.

## Build

Requires Rust (stable) and, on Debian/Ubuntu:

```bash
apt-get install -y pkg-config clang libclang-dev nasm mesa-vulkan-drivers \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev
```

That is enough on a clean Ubuntu 24.04 image: `clang` is also the C compiler
and linker cargo calls (`cc`). Fetching Rust with rustup needs `curl` and
`ca-certificates` as well, and the text tests of `cargo test` need a font
(`fonts-dejavu-core`).

```bash
cargo build --release
cargo test
```

Speech recognition for `dukcut transcribe` is an optional feature: it
builds [whisper.cpp](https://github.com/ggml-org/whisper.cpp) from source
through the `whisper-rs` crate, which needs `cmake`, `make` and a C++
compiler (`apt-get install -y cmake make g++`). With rustup's `minimal`
profile its build prints "rustfmt is not installed"; that is harmless, it
only leaves the generated bindings unformatted. Without the feature, `transcribe` still converts
transcripts made elsewhere (see [Transcripts](transcripts.md)).

```bash
cargo build --release --features whisper
```

A build that does not depend on the system's FFmpeg, like the released one:

```bash
scripts/build-ffmpeg.sh ~/ffmpeg-static     # static FFmpeg and codec libraries
PKG_CONFIG_PATH=~/ffmpeg-static/lib/pkgconfig \
  cargo build --release -p dukcut-cli --features static-ffmpeg
```

On macOS, `brew install pkgconf cmake nasm` provides the tools that script needs
(nasm only on Intel). On Linux, `cmake`, `g++` and `nasm` (on x86_64) are also
needed for the static codec libraries. The static link on macOS also needs
`RUSTFLAGS='-C link-arg=-Wl,-dead_strip_dylibs'`, so the binary does not ask
for the frameworks `ffmpeg-sys-next` names but nothing uses, such as QTKit,
which recent macOS no longer has. If the link stops at a framework the SDK
lacks, see the "Set up linking" step of the release workflow.

The script also turns on the hardware encoders that need no library of
their own (see [Hardware encoders](rendering.md#hardware-encoders)):
VideoToolbox on macOS, which keeps the VideoToolbox, CoreMedia and
CoreVideo frameworks in the binary, and NVENC on Linux, from NVIDIA's
[nv-codec-headers](https://github.com/FFmpeg/nv-codec-headers) (headers
only, MIT; the tag is `NV_CODEC_HEADERS` in the script), which load the
driver with `dlopen` when an NVENC encoder is opened. Quick Sync needs
Intel's libvpl linked in and is left out. A build against the system's
FFmpeg has whichever of them that FFmpeg was built with; `dukcut
encoders` lists them, and whether each works on the machine. The tests of
a hardware encode run only where one opens and say `SKIPPED` elsewhere,
so CI, which has no GPU, never runs one.

## Running the checks

What CI runs (in parallel jobs); all of it must pass:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
scripts/smoke-test.sh target/debug/dukcut
shellcheck install.sh skills/install.sh scripts/*.sh
```

The TypeScript SDK's tests need a built binary:

```bash
cd sdk/typescript && bun install --frozen-lockfile
bun run build && bun run typecheck
DUKCUT_BIN=$PWD/../../target/debug/dukcut bun test
DUKCUT_BIN=$PWD/../../target/debug/dukcut node --test test/node.mjs
```

## Releases

Set the new `version` in `Cargo.toml` (`[workspace.package]`) and in
`sdk/typescript/package.json`, merge it to `main`, then tag that commit:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

The [Release workflow](../.github/workflows/release.yml) builds dukcut against
static FFmpeg and its codec libraries (x264, x265, libvpx, SVT-AV1, Opus,
Vorbis, LAME) for each system in the [table of supported systems](installation.md#install): on
Linux in a glibc 2.28 (manylinux_2_28) container, on Blacksmith's x86_64 and arm64
runners; on macOS on Apple silicon (`blacksmith-6vcpu-macos-15`, cross-compiling x86_64), for
macOS 11 (`MACOSX_DEPLOYMENT_TARGET=11.0`), checking that the binary links
nothing outside macOS itself; and on Windows (`windows-2025`, `x86_64-pc-windows-gnu`
under MSYS2 MINGW64), linking MinGW runtimes statically and checking that
`dukcut.exe` links only standard Windows system DLLs. It renders a test project
with each binary on several distributions, native Apple silicon and Intel
(`macos-26-intel`) macOS runners and a clean Windows runner, then publishes the
release with the five archives and their checksums, and installs it with
`install.sh` / `install.ps1` on each kind of runner as a last check. If any
build or check fails, nothing is published.
A tag with a suffix (`v0.2.0-rc.1`) makes a prerelease, which `install.sh`
only takes when named (and npm publishes under the `next` dist-tag). The
`publish-npm` job runs on GitHub's `ubuntu-24.04` runner so it can publish
`sdk/typescript` via npm Trusted Publishing (OIDC) with provenance, using no
stored `NPM_TOKEN`. Running the workflow by hand from
the Actions tab builds and checks without publishing. It builds with the `dist`
profile, which is `release` without line tables or symbols.

See [License](../README.md#license) for the AGPL-3.0 and GPLv3 licensing of
the source and released binaries.
They are built without the `whisper` feature, so their `transcribe` only
converts transcripts (`--import`); build from source with `--features
whisper` for speech recognition.

## Compositor benchmark

```bash
cargo run --release -p dukcut-render --example bench
```

It times each compositing primitive on its own. For a whole render, with
decoding, encoding and sound, use `dukcut bench` (see
[Benchmarking](rendering.md#benchmarking)).

<!-- nav -->

---

[← Commands](commands.md) · [Contents](README.md)
