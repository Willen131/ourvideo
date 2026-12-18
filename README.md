# OurVideo

OurVideo is a source-first desktop motion compositor and programmatic video engine featuring an After Effects–aligned dark studio UI, a shared Scene IR, zero-readback `wgpu` GPU compositing, an OpenFX 1.4 C++ plugin bridge, headless CLI rendering, an authenticated MCP server for live/source-driven automation, and a Remotion/HyperFrames Smart Pre-comp baker service.

## Architecture

| Path | Component | Responsibility |
| --- | --- | --- |
| `apps/ourvideo-desktop` | Desktop Studio (`ourvideo`) | `egui` + zero-readback `wgpu` AE-style editor, inline twirl-down timeline, in-place Graph Editor, Pick-Whip, and live Comp Viewer |
| `crates/ourvideo-core` | Core IR | Scene IR, keyframe tracks, ownership/human-lock metadata, and command/protocol contracts |
| `crates/ourvideo-engine` | Render Engine | Shared-device `wgpu` compositing, CPU fallback, OpenFX host bridge, text/shape/Lottie rasterization, and FFmpeg output |
| `crates/ourvideo-sync` | Sync Engine | Atomic batch mutations, `lockedBy: "human"` protection, undo/redo, batch-indexed `.jsonl` journal, and HMAC-SHA256 loopback control |
| `crates/ourvideo-interchange` | Interchange | `.ovproj` I/O, OpenTimelineIO / Lottie conversion, and Baker HTTP client |
| `crates/ourvideo-cli` | Headless CLI (`ourvideo-cli`) | Frame preview sheets, FFmpeg MP4/PNG rendering, and project inspection |
| `crates/ourvideo-mcp` | MCP Server (`ourvideo-mcp`) | Programmatic & AI-driven scene editing over stdio (live-attached to Desktop or standalone on `.ovproj`) |
| `crates/ourvideo-ofx-cpp` | OpenFX C++ | OpenFX 1.4 bridge DLL and bundled native filters (`ov_film_grain`, `ov_chromatic_aberration`) |
| `packages/baker-pool` | Alpha Baker | Persistent Edge/Chromium CDP worker pool for Remotion & HyperFrames alpha pre-comps |
| `contracts/` | Contracts | JSON schemas (`scene.ir.schema.json`, `baker-ipc.schema.json`, `mcp-tools.json`) and C ABI header (`ofx_bridge.h`) |
| `skills/` | Agent Skills | `ourvideo-motion-director` motion-design rulepack |

## Prerequisites

- **Rust** toolchain (`cargo` / `rustc`, 2021 edition; Windows x64 primary target)
- **GPU** with Vulkan / DX12 support (CPU fallback is built in)
- **FFmpeg & ffprobe** on `PATH` (optional; required for MP4 export and media inspection)
- **CMake + C++17 compiler** (`g++` / MinGW-w64) — optional, for building the native OpenFX C++ bridge & filters
- **Node.js 22.18+** and local **Edge or Chromium** — optional, for live Smart Pre-comp baking (`packages/baker-pool`)

## Build & Run from Source

```bash
git clone https://github.com/Willen131/ourvideo.git
cd ourvideo

# Build the Rust workspace
cargo build --release --workspace

# Launch the Desktop Studio directly from source
cargo run --release -p ourvideo-desktop
```

## Source-Driven Workflows (CLI, MCP & Smart Pre-comps)

### Headless CLI Preview & Render

```bash
# Render a contact sheet of frames from a project
cargo run --release -p ourvideo-cli -- preview --project demo.ovproj --frames 0,30,60,90 --out sheet.png

# Render frames [0, 120) to MP4 (end frame is exclusive)
cargo run --release -p ourvideo-cli -- render --project demo.ovproj --end 120 --out demo.mp4
```

Set `OURVIDEO_MEDIA_ROOTS` to a path-separator-delimited list of trusted local directories when referencing external media or exporting outside the working directory.

### MCP Control (Live Studio or Standalone)

```bash
# Attach to a running Desktop Studio over loopback control port
cargo run --release -p ourvideo-mcp -- --control-port 47010

# Or drive a project file headlessly without launching the GUI
cargo run --release -p ourvideo-mcp -- --project demo.ovproj
```

### Optional: Native OpenFX C++ Filters

```bash
bash crates/ourvideo-ofx-cpp/build.sh
```

Outputs `ourvideo_ofx_bridge.dll`, `ov_film_grain.ofx`, and `ov_chromatic_aberration.ofx` under `_cache/ofx/` (set `OURVIDEO_OFX_PATH` to override).

### Optional: Smart Pre-comp Baker Pool (Remotion / HyperFrames)

```bash
cd packages/baker-pool
npm install
npm start
```

The service listens on `127.0.0.1:47030` (override with `OURVIDEO_BAKER_PORT`). Shut it down via `POST http://127.0.0.1:47030/v1/shutdown`. Only load trusted browser sources when setting `OURVIDEO_BAKER_SOURCE_DIR`.

## Running Tests

```bash
# Rust workspace test suite
cargo test --workspace

# Baker Pool TypeScript typecheck & test suite
cd packages/baker-pool && npm run check && npm test
```

If using an isolated workspace toolchain under `_toolchain/`, run `source scripts/env.sh` in Git Bash before invoking Cargo or build scripts.
