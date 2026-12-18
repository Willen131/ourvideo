# OurVideo 0.1.0 for Windows x64

OurVideo is a desktop motion compositor with a shared scene model for local editing, command-line rendering and authenticated editor control.

## Start the portable build

Extract the complete folder to a writable location. Double-click `launch-ourvideo.bat` to open the starter composition. The launcher resolves the native filters, media root and local cache from the package directory. Keep the `ofx` directory beside the executables. Install FFmpeg and ffprobe on PATH for MP4 output and media inspection.

For a command-line session, open PowerShell in the package directory and run the following commands. The example assumes a saved project named `demo.ovproj` with at least 120 frames and its media inside the package directory.

```powershell
$env:OURVIDEO_ROOT = $PWD.Path
$env:OURVIDEO_CACHE_DIR = Join-Path $PWD '_cache'
$env:OURVIDEO_MEDIA_ROOTS = $PWD.Path
$env:OURVIDEO_OFX_PATH = Join-Path $PWD 'ofx'
.\ourvideo-cli.exe preview --project demo.ovproj --frames 0,30,60,90 --out sheet.png
.\ourvideo-cli.exe render --project demo.ovproj --end 120 --out demo.mp4
.\ourvideo-mcp.exe --control-port 47010
```

The render end frame is exclusive. Set `OURVIDEO_MEDIA_ROOTS` to a semicolon-separated list of trusted local directories for external media and exports. The desktop and live MCP server must share the control token directory. For standalone MCP, use `--project demo.ovproj` instead of the control port.

## Smart Pre-comps

Baked assets can play without a browser. Live baking needs Node.js 22.18 or later and Edge or Chromium. In a separate PowerShell session in the portable folder, start the service before editing generator controls.

```powershell
$env:OURVIDEO_CACHE_DIR = Join-Path $PWD '_cache'
Set-Location baker-pool
npm install
npm start
```

The service uses loopback port 47030. To close it, run `Invoke-RestMethod -Method Post -Uri http://127.0.0.1:47030/v1/shutdown` from another shell. Only load trusted browser sources and native plugins. The portable package includes Baker source and manifests. The repository also includes the dependency lockfile and tests.

## Architecture

| Component | Responsibility |
| --- | --- |
| Desktop | egui editor, timeline, frame-boundary updates and preview |
| Core | Scene IR, animation tracks, ownership and command contracts |
| Engine | wgpu compositing, CPU fallback, OpenFX, rasterization and FFmpeg output |
| Sync | Atomic batches, human locks, undo and redo, journals, autosaves and loopback authentication |
| Interchange | Project I/O, timeline and Lottie conversions, Baker client |
| CLI and MCP | Headless rendering, inspection and live editor control |
| Baker Pool | Remotion and HyperFrames rendering with premultiplied alpha and frame handles |

## Build and verify from source

The workspace toolchain targets `F:/ourvideo` with Git Bash, MinGW-w64, CMake, Rust GNU, Python, Node.js, Edge and FFmpeg. Release acceptance needs an interactive Windows desktop and a GPU supporting wgpu encoder timestamps. In Git Bash at the repository root run

```bash
source F:/ourvideo/scripts/env.sh
bash scripts/build_release.sh
```

The script builds the native filters and Rust workspace, runs standalone stress and workspace tests plus Baker checks, stages a clean distribution and exercises its binaries. It reserves test ports in the 47580–47599 range. The package is written to `dist/OurVideo-v0.1.0-win64`. Inspect `_work/logs/stage5-metrics.json` for test totals, both render trials, memory samples, cold-start timing and artifact locations.

The stress scene uses 55 active top-level layers at 1920×1080. Each trial scrubs 120 unique frames after warm-up. GPU timestamps cover the encoded commands before readback. End-to-end measurements include CPU preparation, synchronization, readback, preview caching and any native plugin work. The 16.6 ms GPU budget applies to the pure GPU trial. RSS samples at 0, 60 and 120 frames measure this run only. The showcase project references generated assets in the Baker cache.
