---
name: ourvideo-motion-director
description: Direct OurVideo motion design, edit SceneIr through MCP, or calibrate a render against local reference footage. Use for animation timing, Smart Pre-comp baking, motion linting and frame-diff review in OurVideo.
---

# OurVideo motion director

Start ourvideo-mcp with `--project <file.ovproj>` for persisted headless edits or `--control-port <port>` for the running desktop. Use the desktop token directory via OURVIDEO_TOKEN_DIR. Inspect project_info and layer_inspect before editing. Read [rules.json](rules.json) for machine-readable limits.

## Choose where the work runs

- For complex typography, data graphics or code cards, query baker_registry. Choose a Remotion or HyperFrames template and edit smartPrecomp.props. Bake via baker_bake_layer with enough handleBefore and handleAfter frames to cover the intended trim. Verify the new asset after the frame boundary. Preserve premultiplied alpha. Keep browser work off the preview thread.
- For choreography, beat sync, camera moves, lighting and effects, use native ourvideo-mcp commands. Plan timing in milliseconds and round absolute times to integer frames with `round(ms * fps.num / (1000 * fps.den))`. Trim within available handles before rebaking. Use scene_build to add layers to an existing composition in one undo group. Use scene_update for incremental ops.

## Protect human work

Sample the reference with curve_sample_human. Inspect frame spacing, incoming and outgoing tangents. Pass sourceLayerId, targetLayerIds and propertyPaths to curve_generalize. Confirm skippedHumanLocks and re-inspect locked keys. Never unlock or replace human edits. When a plan would require more than five editing calls, combine its CommandOps in a single atomic command_batch. Use snake_case fields inside ops, camelCase in the envelope. Retain batchId for batch_rollback.

Ease hero position, scale and rotation with cubic (0.22, 0, 0.25, 1). Start at most two heroes at frame zero. Space related entrances by 40–150 ms, or 3–9 frames at 60 fps. Avoid wiggle and random jitter unless requested. Run motion_lint, review autoFixBatch and submit it to command_batch only when ops is nonempty and still matches the inspected scene. Check timing and expression findings manually.

## Calibrate against a local reference

1. Run reverse_analyze_video with videoPath. Match width, height, rational fps and duration. Inspect cutFrames and beatFrames around each transition. Treat textInk as high-contrast candidates. Match actual ink bounds, cap height, stroke ratio and colors before refining the estimated font size.
2. Preview integer frames at cuts, immediately before and after cuts, at beat accents and during holds. Keep render_preview to 1–64 frames. Export a full sequence starting at zero for indexing, or use the saved project directly.
3. Give reverse_diff_loop reference, rendered, sampleFrames and a PNG outputPath. Keep the same sample set across iterations. Inspect worstFrames, the 6 by 8 regionMae grid and the amplified difference column. Broad shifted edges suggest timing or position error. Halos call for checking alpha and rasterization.
4. Adjust one cause per batch, then repeat the comparison. Track falling MAE and RMSE with rising PSNR and SSIM. Identical RGB samples report 120 dB. Check additional frames before claiming parity. Report remaining errors and the sample coverage with the audit sheet.
