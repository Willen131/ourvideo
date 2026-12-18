import { test } from "node:test";
import assert from "node:assert/strict";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { DiskCache, type BakeResult } from "../src/cache.ts";

test("disk LRU, replacement, hash eviction and restart limits", (t) => {
  const root = mkdtempSync(join(import.meta.dirname, "cache-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [a, b, c] = ["a", "b", "c"].map((n) => n.repeat(64));
  function entry(key: string, contentHash: string) {
    const frameDir = join(root, key);
    const manifestPath = join(frameDir, "manifest.json");
    const result: BakeResult = {
      ok: true,
      contentHash,
      cacheHit: false,
      alphaMode: "premultiplied",
      format: "png_premult_seq",
      totalFrames: 1,
      handleBefore: 0,
      handleAfter: 0,
      width: 1,
      height: 1,
      manifestPath,
      frameDir,
      lottiePath: null,
      renderMs: 1,
      rawPath: null,
    };
    mkdirSync(frameDir, { recursive: true });
    const data = JSON.stringify(result);
    writeFileSync(manifestPath, data);
    return { key, result, size: Buffer.byteLength(data) };
  }
  const first = entry(a, "one");
  const cache = new DiskCache(root, first.size * 2);
  cache.add(entry(b, "two"));
  assert.equal(cache.get(a)?.cacheHit, true);
  cache.add(entry(c, "one"));
  assert.equal(existsSync(join(root, b)), false);
  cache.add(entry(a, "two"));
  assert.equal(cache.bytes, cache.max);
  cache.evictHash("one");
  assert.equal(cache.entries.size, 1);
  assert.equal(cache.get(a)?.contentHash, "two");
  cache.add(entry(b, "two"));
  cache.evictHash("two");
  assert.equal(cache.bytes, 0);
  cache.add(entry(c, "one"));
  assert.equal(new DiskCache(root, first.size - 1).bytes, 0);
  assert.equal(existsSync(join(root, c)), false);
  assert.throws(() => new DiskCache(root, NaN));
});
