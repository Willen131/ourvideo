# OurVideo Autonomous Execution Decision & Governance Log

**Session Date**: 2026-12-18  
**Mode**: Unattended Full-Autonomous Chief Architect Execution (`F:\ourvideo`)  
**Final Gate Result**: **PASS** (Stage 0 → Stage 5 all gates verified; 100/100 Rust Release tests + 7/7 Baker Pool Node tests + 3/3 Release visual audits + 0 warnings + 0 residual processes)

---

## 1. Key Autonomous Architectural Decisions & Rationale

1. **Workspace-Isolated Rust GNU Toolchain (`F:/ourvideo/_toolchain/`)**
   - *Context*: Environment had MinGW-W64 `g++ 15.2.0` + `windres` + `cmake` + `ninja`, `Node v26.13`, `Python 3.14` (Pillow 12.3), `FFmpeg 9.1`, `msedge.exe`, and `RTX 4070 Laptop GPU`, with no pre-installed Rust/MSVC.
   - *Decision*: Installed portable `rustc 1.100.1` / `cargo 1.100.1` (`x86_64-pc-windows-gnu`) strictly inside `F:/ourvideo/_toolchain/` and locked `CARGO_TARGET_DIR`, `NPM_CONFIG_CACHE`, `PNPM_STORE_DIR`, and `OURVIDEO_CACHE_DIR` under `F:/ourvideo/_cache/` via `.cargo/config.toml` and `scripts/env.sh`.
   - *Rationale*: Zero writes to `C:\Users\...`, seamless C++17 OpenFX DLL + `windres` `.ico` COFF linking without requiring a multi-GB Visual Studio installation.

2. **Frozen Stage 0 Shared Contract Crate (`crates/ourvideo-core`) + Two-Wave Parallel Lane Schedule**
   - *Decision*: Froze all 6 contract documents (`contracts/*`) AND implemented/tested `crates/ourvideo-core` before dispatching Stage 1. Scheduled Stage 1 as **Wave 1** (4 independent lanes: Engine+OFX, Baker+Interchange, Sync Daemon, Branding/Icons) followed immediately by **Wave 2** (Desktop GUI + MCP/CLI/Reverse-Diff) compiling against real finished Wave 1 APIs.
   - *Rationale*: Eliminated cross-lane compilation races and API mismatch rework while preserving full physical disjoint write boundaries and dedicated test port ranges (`47100–47599`).

3. **Native Rust `eframe`/`egui` + `wgpu` Desktop Studio + Embedded `windres` PE Icons**
   - *Decision*: Built `ourvideo.exe` in pure Rust (`eframe 0.31` / `egui 0.31` / `wgpu 24`) with `build.rs` compiling `assets/branding/ourvideo.rc` via `windres` and linking the COFF `.o` via `cargo:rustc-link-arg` (preventing `--gc-sections` stripping of `.rsrc`).
   - *Rationale*: Guaranteed hot/cold rendering isolation (zero Chromium/JS on the real-time preview thread) and verified both `RT_GROUP_ICON` groups (`101` app icon, `102` `.ovproj` icon, all 7 layers `16–256px`) + `VERSIONINFO` (`ProductName=OurVideo`) directly inside the Release PE binary.

4. **Zero-Download Persistent Edge CDP Baker Pool (`packages/baker-pool`)**
   - *Decision*: Drove local system `msedge.exe` over raw CDP WebSockets with pre-warmed tabs, deterministic frame stepping, straight-to-premultiplied RGBA conversion, `handleFrames` pre/post padding, and process-tree cleanup on both graceful shutdown and fatal signals.
   - *Rationale*: Avoided downloading a 300MB+ duplicate Playwright browser binary while providing genuine Chromium/WebGL2/Canvas alpha baking for both Remotion and HyperFrames blocks.

5. **Scoped Cross-Boundary API Extension (`SyncEngine::edit_gui_layer`) during Stage 2 Rework**
   - *Context*: Stage 2 Rework Order 4 flagged that toggling layer switches/locks via `RemoveLayer`+`AddLayer` caused sticky `H` locks and spurious Smart Pre-comp rebakes, while respecting its strict write boundary not to edit `crates/ourvideo-sync`.
   - *Decision*: Chief Architect added `SyncEngine::edit_gui_layer(&mut self, cid: &str, id: &str, edit: impl FnOnce(&mut Layer)) -> Result<()>` directly in `crates/ourvideo-sync/src/engine.rs` (enforcing non-generator invariants, undo history, and monotonic epoch) and steered Order 4 to integrate it.

---

## 2. Sub-Session Approval, Rejection & Rework Ledger

| Stage | Sub-Session | Model / Preset | Outcome | Action / Disposition |
|---|---|---|---|---|
| Stage 0 | 3× GitHub Research Scouts | `scout` (`minimax-m4`) | Completed | Approved; synthesized Clean-Room architecture & frozen contracts. |
| Stage 1 | Wave 1 — Lane A (Engine + C++ OFX) | `Codex GPT 6.3 Astra` (High) | 13/13 PASS | Approved; RTX 4070 1080p 12.35ms avg, 3 C++ DLL/OFX built. |
| Stage 1 | Wave 1 — Lane B1 (Branding & Icons) | `Codex GPT 6.3 Astra` (High) | 19 files + COFF | Approved after `vision` PASS (16px `ovproj.ico` micro-text noted for Stage 2). |
| Stage 1 | Wave 1 — Lane C (Baker + Interchange) | `Codex GPT 6.3 Astra` (High) | Rust 11/11 + OTIO 0.18.1 + Node PASS | Approved; 16 dual-engine blocks, 0 lingering Edge. |
| Stage 1 | Wave 1 — Lane D (Sync Daemon) | `Codex GPT 6.3 Astra` (High) | 15/15 PASS | Approved. |
| Stage 1 | Wave 2 — Lane B2 (Desktop GUI + PE) | `Codex GPT 6.3 Astra` (High) | 16/16 PASS + PE verified | Approved; `vision` audit PASS with 5 pure-styling polish notes. |
| Stage 1 | Wave 2 — Lane E (MCP + CLI + Reverse) | `Codex GPT 6.3 Astra` (High) | 10/10 PASS + diff converged | Approved after `vision` PASS on `reverse-diff-sheet.png`. |
| Stage 1 | UI Styling Polish | `ui-aesthetic` (`minimax-m4`) | 16/16 PASS | Approved after `vision` verified 5/5 polish fixes with 0 logic changes. |
| Stage 2 | Independent Code & Security Audits (2×) | `reviewer` (`glm-5.4`) | **18 verified defects** (2 CRITICAL, 7 HIGH, 7 MEDIUM, 2 LOW) | **Rejected Stage 2 gate**; issued 4 parallel Rework Orders + 3 `ourvideo-core` fixes. |
| Stage 2 | Rework Orders 1–4 (Parallel) | `Codex GPT 6.3 Astra` (High) | 85/85 Rust + 6/6 Node PASS | Re-audited by fresh `reviewer` + `vision`. |
| Stage 2 | Re-Verification Audit | `reviewer` (`glm-5.4`) + `vision` | 16/18 clean + **2 remaining MEDIUM** (`confine_path` dangling symlink, `validate_hot_swap` prop-level lock) | Fixed both edge cases directly in `protocol.rs` & `hotswap.rs`, re-verified green -> **Stage 2 PASS**. |
| Stage 3 | Deep Optimization Orders 1–3 (Parallel) | `Codex GPT 6.3 Astra` (High) | 50-layer 1080p P50 **16.72ms → 5.22ms** (-68.8%), 98/98 Rust + 7/7 Node PASS | Approved -> sent to Stage 4 regression gate. |
| Stage 4 | Post-Optimization Regression Audit | `reviewer` (`glm-5.4`, relayed once) + `vision` | **PASS (0 regressions)** | Approved -> advanced to Stage 5. |
| Stage 5 | Heavy-Load + Chaos Stress + Release Build | `Codex GPT 6.3 Astra` (High) | **100/100 Rust + 7/7 Baker PASS**, Release cold-start 1530.7ms | Final 3 Release PNGs audited **PASS** by `vision` -> **ALL GATES PASSED**. |

---

## 3. Skipped Tasks, Known Boundaries & Notes

- **Skipped tasks**: **None.** Every Stage 0–5 gate was completed and empirically verified without skipping or bypassing any step.
- **Documented technical boundaries (transparently reported)**:
  - On 55 concurrent heterogeneous 1080p layers (including baked Remotion/HyperFrames alpha frames, Lottie, nested precomp, Adjustment, and 6 GPU effects), pure GPU command execution runs at **P50 2.28 ms / P95 2.86 ms / P99 4.75 ms**, while full end-to-end frames including CPU prep + synchronous 8 MiB GPU→CPU readback run at **P50 10.30 ms / P95 17.91 ms / P99 19.87 ms** (and **16.09 ms P50** when CPU-bound C++ OpenFX plugins execute per-frame). True zero-readback GPU swapchain presentation in the desktop viewport avoids the 8 MiB readback cost during playback, while full-res headless CPU readback can spike slightly above 16.6 ms at P95 on 55-layer heavy comps.
  - OpenFX plugins run in-process via standard C ABI (`ov_ofx_*`) for float premultiplied RGBA image filters; full OS-level plugin process sandboxing is intentionally out of scope for v0.1.0.
  - `rustfmt` and `clippy` components were omitted from the `--profile minimal` portable Rust install; manual formatting and zero-warning `cargo check --all-targets` / `cargo build --release` were enforced throughout.
