# OurVideo Authenticated Local Control Protocol (TCP JSON-Lines v1)

## 1. Transport & Security
- **Bind Address**: `127.0.0.1:<port>` ONLY (never `0.0.0.0`).
  - Desktop live control default port: `47010` (`OURVIDEO_CONTROL_PORT`)
  - Sync daemon default port: `47020` (`OURVIDEO_SYNC_PORT`)
- **Framing**: UTF-8 newline-delimited JSON (`\n`). Max line length: `4_194_304` bytes (4 MiB). Max concurrent connections: `16`. Auth handshake timeout: `10s`. Idle timeout: `60s`.
- **Per-Launch Authentication Token**:
  - Server generates 32 random bytes (256-bit hex) on startup and writes it to `<OURVIDEO_TOKEN_DIR>/<port>.token` with owner-only permissions.
  - Every connection MUST complete HMAC-SHA256 challenge-response BEFORE invoking any other method:
    1. Client -> Server: `{"id":"1","method":"auth.challenge","params":{"clientNonce":"<hex32>"}}`
    2. Server -> Client: `{"id":"1","ok":true,"result":{"serverNonce":"<hex32>","serverProof":"<hmac_sha256(token, 'server:'+clientNonce+':'+serverNonce)>"}}`
    3. Client -> Server: `{"id":"2","method":"auth.verify","params":{"clientProof":"<hmac_sha256(token, 'client:'+serverNonce+':'+clientNonce)>"}}`
    4. Server -> Client: `{"id":"2","ok":true,"result":{"authenticated":true,"protocol":"ourvideo.control.v1"}}`
  - Unauthenticated calls to any other method MUST immediately return `{"id":"...","ok":false,"error":{"code":"UNAUTHORIZED","message":"Authenticate via auth.challenge/auth.verify first"}}`.

## 2. Envelope Format
- Request: `{"id":"<string>","method":"<string>","params":{...}}`
- Success: `{"id":"<string>","ok":true,"result":{...}}`
- Failure: `{"id":"<string>","ok":false,"error":{"code":"<ERR_CODE>","message":"<string>","details":{...}}}`

## 3. Canonical Methods
- `auth.challenge`, `auth.verify`, `ping`
- `state.snapshot` — returns `{ mutationEpoch, lastOrigin, scene }`
- `command.apply` — `{ origin, op }` -> applies single command with `lockedBy:"human"` enforcement
- `command.batch` — `{ origin, batchId, label, atomic: true, ops: [...] }` -> single atomic undo transaction + `.jsonl` journal receipt
- `batch.rollback` — `{ batchId }` -> atomic rollback to pre-batch state
- `batch.recover` — `{ batchId }` -> inspects `.jsonl` journal & returns recovery/rollback status
- `history.undo`, `history.redo`
- `layer.hot_swap_media` — `{ compId, layerId, asset, contentHash, handleBefore, handleAfter, expectedEpoch? }` -> queued into Desktop UI frame-gap mailbox so media texture swaps with zero curve/effect loss and zero render tear
- `curve.sample_human` — `{ compId, layerId }` -> exports Bezier curve descriptors for human-locked properties
- `curve.generalize` — `{ compId, sourceLayerId, targetLayerIds, propertyPaths }` -> copies sampled curve shape onto unlocked targets only (respects `lockedBy:"human"`)
- `render.preview` — `{ compId, frames: [0, 15, 30, ...], cellSize?: 320, outputPath?: "..." }` -> renders deterministic Contact Sheet PNG (1..=64 frames) with vector frame/timecode labels
- `render.export` — `{ compId, outputPath, format: "mp4"|"png_seq", quality: "proxy"|"master" }`
- `gui.state` — `{ playheadFrame, selectedLayerIds, activeTool, viewportZoom }` (Desktop live inspection)
