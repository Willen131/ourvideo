# OurVideo engine

Build the native Windows filters first. Run these commands in Git Bash at the workspace root.

```bash
source F:/ourvideo/scripts/env.sh
bash crates/ourvideo-ofx-cpp/build.sh
cargo test --locked -p ourvideo-engine -- --nocapture > _work/logs/lane-a-test.log 2>&1
```

The Windows integration suite requires a compute-capable adapter and FFmpeg on PATH. The engine falls back to CPU compositing when adapter initialization fails or the texture budget cannot hold the active surfaces. The default preview and raster budgets share 256 MiB. The texture pool holds up to 512 MiB. CPU readback, the staging buffer and the 128 MiB decoded audio cache are separate.

Use `EngineConfig::default()` for preview. Set `use_gpu` to false for a CPU reference render. Layers are listed front to back. Layer origins are centered. Positions and rotations are in pixels and degrees. Scale and opacity use percentages. Masks use local image coordinates from the top left. Shape path vertices use the layer origin. Parent matrices transform child positions. A matte source is hidden from ordinary composition.

## Effect parameters

| Kind | Scene parameters |
| --- | --- |
| GaussianBlur | `radius` in pixels, limited to 128 |
| DirectionalBlur | `radius` or `length`, `angle` in degrees |
| Glow | `radius`, `threshold`, `intensity` |
| ColorCurves | Normalized ordered point pairs for `points` or `rgb`, `red`, `green`, `blue`. Optional `gamma`, `contrast`, `brightness` |
| LutCube | `path`, `assetId` or inline `cube`. Red varies fastest. Supports 2 through 128 samples per axis and DOMAIN_MIN/MAX |
| Displacement | `assetId` for a same-size map, or the source image by default. `amount` or `amountX` and `amountY` |
| ChromaKey | `color` as normalized RGB, `tolerance`, `softness` |
| OfxPlugin | Load a trusted filter and assign the returned `plugin_id` to the effect. Both bundled filters expose `amount`, in normalized intensity or pixels |

The bridge implements the OpenFX 1.4 float RGBA filter subset. It calls native code in process. ABI and slice validation cannot isolate faults in an arbitrary DLL. The included C++ plugins use the V1 image, property and parameter suites.

JSON Lottie rendering supports grouped shape paths, ellipses, rounded rectangles, fill, stroke and animated transforms. Import compressed dotLottie through the interchange crate. Text uses Windows GDI. Baked PNG sequences are premultiplied and indexed from the first handle. Update the asset content hash or scene epoch when replacing media at the same path. FFmpeg handles cold audio decode, video frame extraction and encoding. Audio samples are interleaved stereo. Export ranges are half open. PNG preserves straight alpha and H.264 flattens onto black.
