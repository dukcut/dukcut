# dukcut
Blazing-fast, AI-native programmatic video rendering engine.

## Build

Requires Rust (stable) and, on Debian/Ubuntu:

```bash
apt-get install -y pkg-config clang libclang-dev nasm mesa-vulkan-drivers \
  libavcodec-dev libavformat-dev libavutil-dev libavfilter-dev libavdevice-dev \
  libswscale-dev libswresample-dev
```

```bash
cargo build --release
cargo test
```

## Phase 0 benchmark

Decode → composite → encode one clip, with per-stage timings:

```bash
./target/release/dukcut spike input.mp4 output.mp4 --backend cpu   # or gpu
cargo run --release -p dukcut-render --example bench               # compositor only
```
