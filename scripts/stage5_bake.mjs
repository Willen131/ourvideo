import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";

const port = 47585;
const endpoint = "http://127.0.0.1:" + port;
const child = spawn(process.execPath, ["src/server.ts"], {
  cwd: new URL("../packages/baker-pool/", import.meta.url),
  env: { ...process.env, OURVIDEO_BAKER_PORT: String(port), OURVIDEO_CDP_PORT: "47586" },
  stdio: ["ignore", "pipe", "inherit"],
});
const done = once(child, "exit");
async function post(route, data = {}) {
  const response = await fetch(endpoint + "/v1/" + route, {
    method: "POST", body: JSON.stringify(data), signal: AbortSignal.timeout(120000),
  });
  const result = await response.json();
  assert.ok(response.ok, JSON.stringify(result));
  return result;
}
// Only issue shutdown after this child confirms it owns the listening socket.
const start = await Promise.race([once(child.stdout, "data"), done]);
assert.match(String(start[0]), /listening on 127\.0\.0\.1:47585/);
const results = [];
try {
  for (const [engine, templateId] of [["remotion", "vector-badge"], ["hyperframes", "signal-chart"]]) {
    const job = {
      engine, templateId, props: { accent: "#83ECD9", label: "SIGNAL   /   05" },
      width: 320, height: 180, fpsNum: 60, fpsDen: 1, durationFrames: 132,
      handleBefore: 3, handleAfter: 3, rawRgba: true, qualityTier: "master",
      contentHash: randomUUID(),
    };
    const r = await post("bake", job);
    assert.equal(r.cacheHit, false);
    assert.equal(r.alphaMode, "premultiplied");
    assert.deepEqual([r.handleBefore, r.handleAfter, r.totalFrames], [3, 3, 138]);
    const pixels = readFileSync(r.rawPath);
    assert.equal(pixels.length, 320 * 180 * 4 * 138);
    let transparent = false, visible = false;
    for (let i = 0; i < pixels.length; i += 4) {
      const a = pixels[i + 3];
      transparent ||= a === 0;
      visible ||= a > 0;
      if (Math.max(pixels[i], pixels[i + 1], pixels[i + 2]) > a) throw Error("invalid premultiplication");
    }
    assert.ok(visible && transparent);
    results.push({ ...r, job });
  }
} finally {
  await post("shutdown");
  const [code] = await Promise.race([done, delay(15000, [-1], {ref:false})]);
  assert.equal(code, 0);
  const check = String.raw`
    $ErrorActionPreference = 'Stop'
    $profileDir = Join-Path $env:OURVIDEO_CACHE_DIR 'baker\47585\browser-'
    $remaining = Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" |
      Where-Object { $_.CommandLine -and $_.CommandLine.Replace('/', '\').Contains($profileDir) }
    if ($remaining) { throw "Baker Edge still running: $($remaining.ProcessId)" }
  `;
  execFileSync("powershell.exe", ["-NoProfile", "-Command", check], {stdio:"inherit"});
}
console.log(JSON.stringify(results));
