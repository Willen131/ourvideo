# OurVideo alpha baker

Run from the workspace root in Git Bash with Node 22.18 or newer and local Edge or Chromium.

```bash
source F:/ourvideo/scripts/env.sh
cd packages/baker-pool
npm ci
npm start
```

The service listens on loopback. The default port is 47030. Set `OURVIDEO_BAKER_PORT` to change it. Call `POST /v1/prewarm` to launch the persistent workers before the first job. `POST /v1/shutdown` closes the isolated browser and exits. The default is two workers. Set `OURVIDEO_BAKER_WORKERS` to choose between one and eight. Set `OURVIDEO_BROWSER_PATH` for a custom browser executable.

`GET /v1/registry` returns a `blocks` array with the engine, template ID, defaults and prop schema for each entry. For example, to bake the vector badge from Git Bash:

```bash
curl -s http://127.0.0.1:47030/v1/bake -H 'Content-Type: application/json' --data '{"engine":"remotion","templateId":"vector-badge","props":{"accent":"#FF7043"},"width":640,"height":360,"fpsNum":30000,"fpsDen":1001,"durationFrames":30,"handleBefore":4,"handleAfter":4,"qualityTier":"master","rawRgba":true}'
```

Frame 000000 corresponds to logical frame `-handleBefore`. Each PNG stores premultiplied sRGB samples for direct upload. Avoid multiplying the RGB channels a second time on ingestion. The optional raw stream contains the same RGBA8 pixels in row-major order without headers. Proxy rendering uses half the device scale. Use the returned width and height for the actual pixel dimensions. The vector badge also emits a Lottie animation without padding.

The on-disk LRU uses a 2 GiB cap by default. Set `OURVIDEO_BAKER_MAX_CACHE_BYTES` to change it. Jobs larger than the cap are rejected. `DELETE /v1/cache` clears all frames or accepts a JSON object with `maxBytes` or `contentHash`. The request fingerprint includes props, dimensions, timing, output options and source bytes to prevent reused caller hashes from returning different renders. Update the supplied content hash when a custom source's dependencies change.

## Trusted local sources

Custom source loading is opt-in. Point `OURVIDEO_BAKER_SOURCE_DIR` only at trusted code. Entry paths must resolve inside that directory. The entry check does not sandbox imported dependencies or browser-side JavaScript.

- A Remotion source must default-export a React component. Its frame counter includes the padded frames, starting at zero. Remotion delay handles must clear before capture.
- A self-contained HyperFrames HTML source may implement an async `window.__ourvideoSeek(frame)` with a signed frame number. Props are exposed as `window.__ourvideoProps`. Otherwise the worker seeks registered timelines and Web Animations. Inline or bundle relative resources before submitting HTML.

## Verification

With the same environment and working directory, run `npm run check` and `npm test`. Live tests use ports 47352 and 47353. To exercise the Rust client against a separate live instance, start the service with `OURVIDEO_BAKER_PORT=47354 OURVIDEO_CDP_PORT=47355 npm start`. From a second Git Bash shell in the workspace root, run `source F:/ourvideo/scripts/env.sh && OURVIDEO_TEST_BAKER_PORT=47354 cargo test -p ourvideo-interchange`. The client test shuts down its server.
