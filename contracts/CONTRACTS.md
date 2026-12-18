# OurVideo Global Frozen Contracts (Stage 0)

> **STATUS: FROZEN BY CHIEF ARCHITECT**
> No Stage 1 lane may modify files in `contracts/`, root `Cargo.toml`, or `crates/ourvideo-core/`.
> All modules MUST strictly conform to these contracts, naming rules, port allocations, and write boundaries.

## 1. Brand & Naming Rules (100% Pure `OurVideo`)
- **Product Name**: `OurVideo`
- **Project Identifier**: `ourvideo`
- **Desktop Binary**: `ourvideo.exe` (crate `ourvideo-desktop`)
- **CLI Binary**: `ourvideo-cli.exe` (crate `ourvideo-cli`)
- **MCP Server Binary**: `ourvideo-mcp.exe` (crate `ourvideo-mcp`)
- **Native Project Extension**: `.ovproj` (lossless import/export with `.otio`, `.ecproj`, `.ectemplate`, `.lottie`)
- **Environment Prefix**: `OURVIDEO_*`
  - `OURVIDEO_CACHE_DIR` (default: `<workspace>/_cache`)
  - `OURVIDEO_CONTROL_PORT` (default: `47010`)
  - `OURVIDEO_SYNC_PORT` (default: `47020`)
  - `OURVIDEO_BAKER_PORT` (default: `47030`)
  - `OURVIDEO_TOKEN_DIR` (default: `<workspace>/_cache/control`)
  - `OURVIDEO_OFX_PATH` (semicolon-separated plugin search dirs)
  - `OURVIDEO_LOG_DIR` (default: `<workspace>/_work/logs`)
- **ZERO third-party leftover names**: No reference project names, placeholder titles, or sample brand strings anywhere in UI, metadata, binaries, or docs (only format compat labels like `.otio` / `.ecproj` / OpenFX / Remotion / HyperFrames / Lottie where technically required).

## 2. Disjoint Parallel Write Scopes & Port Allocation
| Lane | Exclusive Write Paths | Dedicated Test Ports |
|---|---|---|
| **Lane A** (Core Engine + C++ OFX) | `crates/ourvideo-engine/**`, `crates/ourvideo-ofx-cpp/**` | `47100–47199` |
| **Lane B** (Desktop GUI + Branding/Icons) | `apps/ourvideo-desktop/**`, `assets/branding/**` | `47200–47299` |
| **Lane C** (Baker Pool + Interchange) | `crates/ourvideo-interchange/**`, `packages/baker-pool/**` | `47300–47399` |
| **Lane D** (Sync Daemon + Undo Journal) | `crates/ourvideo-sync/**` | `47400–47499` |
| **Lane E** (MCP + CLI + 1:1 Reverse + Skill) | `crates/ourvideo-mcp/**`, `crates/ourvideo-cli/**`, `skills/ourvideo-motion-director/**` | `47500–47599` |

## 3. Core Architectural Invariants
1. **Hot / Cold Path Hard Isolation**:
   - Real-time preview & playback MUST run 100% in Rust + wgpu GPU shaders + C++ OFX FFI + native audio mixer (< 16.6ms/frame budget at 60fps). Chromium/Node/JS MUST NEVER execute on the real-time preview thread.
   - Code-driven layers (Remotion / HyperFrames) are pre-baked asynchronously into premultiplied RGBA8/RGBA16F textures (`contentHash`-keyed with `handleFrames` pre/post padding) and swapped at UI frame gaps.
2. **Alpha Convention**:
   - All internal GPU textures, RAM Preview frames, Baker Pool frames, and C++ OFX buffers use **premultiplied linear/sRGB RGBA** consistently (with explicit `AlphaMode::Premultiplied` conversion on ingest/export) so zero dark/white halos occur on transparent edges.
3. **Integer-Frame Timebase & Ownership**:
   - Every timeline time in `SceneIr` is an integer frame (`i64`) with rational `FrameRate { num: u32, den: u32 }`.
   - `comp_frame_to_layer_frame(comp_frame, layer)` = `(comp_frame - layer.start_frame) + layer.media_in_frame`.
   - `handleFrames` (`handle_before`, `handle_after`) allows zero-rebake interactive trim sliding within `[-handle_before, +handle_after]`.
   - **Compositor domain**: `transform` (anchor, position, scale, rotation, opacity), `masks`, `track_matte`, `blend_mode`, `effects`, `parent_id`, `in_frame`, `out_frame`, `start_frame`. GUI edits set `locked_by = Some(LockOwner::Human)`.
   - **Generator domain**: `smart_precomp.props`, `smart_precomp.engine`, `smart_precomp.template_id`, `text.content`, `text.style`.
   - AI/Agent mutations MUST NEVER overwrite any property with `locked_by == Some(LockOwner::Human)` unless explicitly overridden by a human-originated unlock command.
4. **Echo-Loop Prevention & Atomic Undo**:
   - `SceneIr.mutation_epoch` monotonically increments on every committed mutation; `last_origin` (`Gui` | `Agent` | `Baker` | `System`) prevents sync ping-pong loops.
   - Every AI `command_batch` executes as ONE atomic undo group (`BatchReceipt` logged in `.jsonl` journal) so a single `Ctrl+Z` rolls back the entire AI batch cleanly.
5. **OTIO Schema Safety**:
   - When compiling `SceneIr` to `.otio`, all OurVideo bindings MUST live inside `metadata.symbiosis` (and never mutate or inject keys conflicting with `OTIO_SCHEMA` reserved semantics).
6. **Storage Hygiene**:
   - All caches, targets, temp renders, and logs MUST live under `F:/ourvideo/_cache` and `F:/ourvideo/_work/logs`. Never pollute `C:\Users\...`.

## 4. Frozen Cross-Crate Rust Public Facades
Every crate exposes its public entrypoints cleanly via `lib.rs` on top of `ourvideo-core`:
- `ourvideo_engine::RenderEngine`: `new(EngineConfig) -> Result<Self>`, `render_frame(&self, &SceneIr, &str, i64) -> Result<FrameBuffer>`, `render_contact_sheet(&self, &SceneIr, &str, &[i64], u32) -> Result<ContactSheetOutput>`, `eval_layer_transform(&SceneIr, &Layer, i64) -> EvaluatedTransform`, `load_ofx_plugin(&mut self, &Path) -> Result<OfxPluginInfo>`, `mix_audio_frame(&self, &SceneIr, &str, i64, u32) -> Vec<f32>`, `export_mp4(...)`.
- `ourvideo_sync::SyncEngine`: `new(SceneIr, SyncConfig) -> Result<Self>`, `apply_command(&mut self, CommandOrigin, CommandOp) -> Result<MutationReceipt>`, `apply_batch(&mut self, CommandOrigin, CommandBatch) -> Result<BatchReceipt>`, `undo(&mut self) -> Result<UndoResult>`, `redo(&mut self) -> Result<UndoResult>`, `rollback_batch(&mut self, &str) -> Result<UndoResult>`, `hot_swap_layer_media(&mut self, &str, &str, HotSwapMedia) -> Result<MutationReceipt>`, `sample_human_curves(&self, &str, &str) -> Vec<CurveSample>`, `generalize_curve_to_unlocked(...)`, `save_checkpoint(&self) -> Result<PathBuf>`, `recover_latest_checkpoint(&Path) -> Result<Option<SceneIr>>`.
- `ourvideo_interchange`: `save_ovproj`, `load_ovproj`, `export_otio`, `import_otio`, `import_ecproj`, `export_ectemplate`, `import_ectemplate`, `import_lottie`, `export_lottie`, `BakerClient`.
