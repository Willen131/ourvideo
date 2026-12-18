import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  utimesSync,
} from "node:fs";
import { join } from "node:path";

export type BakeResult = {
  ok: true;
  contentHash: string;
  cacheHit: boolean;
  alphaMode: "premultiplied";
  format: "png_premult_seq";
  totalFrames: number;
  handleBefore: number;
  handleAfter: number;
  width: number;
  height: number;
  manifestPath: string;
  frameDir: string;
  lottiePath: string | null;
  renderMs: number;
  rawPath: string | null;
};
type Entry = {
  key: string;
  size: number;
  result: BakeResult;
};

export class DiskCache {
  readonly entries = new Map<string, Entry>();
  private readonly byHash = new Map<string, Set<Entry>>();
  bytes = 0;
  readonly root: string;
  readonly max: number;
  constructor(root: string, max: number) {
    if (!Number.isSafeInteger(max) || max < 0)
      throw Error("invalid cache byte limit");
    this.root = root;
    this.max = max;
    mkdirSync(root, { recursive: true });
    const records = [];
    for (const dir of readdirSync(root, { withFileTypes: true })) {
      if (!dir.isDirectory() || !/^([a-f0-9]{64})$/.test(dir.name)) continue;
      const dest = join(root, dir.name);
      try {
        const manifest = join(dest, "manifest.json");
        const result = JSON.parse(readFileSync(manifest, "utf8")) as BakeResult;
        if (
          result.frameDir !== dest ||
          result.manifestPath !== manifest ||
          result.alphaMode !== "premultiplied"
        )
          throw Error("invalid manifest");
        const size = readdirSync(dest).reduce(
          (n, name) => n + statSync(join(dest, name)).size,
          0,
        );
        if (size > max) {
          rmSync(dest, { recursive: true, force: true });
          continue;
        }
        records.push({
          key: dir.name,
          result,
          size,
          time: statSync(manifest).mtimeMs,
        });
      } catch {
        rmSync(dest, { recursive: true, force: true });
      }
    }
    // Only startup reconstructs recency from manifest timestamps.
    for (const entry of records.sort((a, b) => a.time - b.time))
      this.add(entry);
  }
  private unlink(e: Entry) {
    this.entries.delete(e.key);
    this.bytes -= e.size;
    const group = this.byHash.get(e.result.contentHash)!;
    group.delete(e);
    if (!group.size) this.byHash.delete(e.result.contentHash);
  }
  add(e: Entry, staging?: string) {
    if (!Number.isSafeInteger(e.size) || e.size < 0 || e.size > this.max)
      throw Error("invalid cache entry size");
    const old = this.entries.get(e.key);
    if (old) {
      if (staging) this.evict(old);
      else this.unlink(old);
    }
    // Make room before publishing the staged directory.
    this.trim(this.max - e.size);
    if (staging) {
      const dest = join(this.root, e.key);
      rmSync(dest, { recursive: true, force: true });
      renameSync(staging, dest);
    }
    this.entries.set(e.key, e);
    this.bytes += e.size;
    let group = this.byHash.get(e.result.contentHash);
    if (!group) this.byHash.set(e.result.contentHash, (group = new Set()));
    group.add(e);
  }
  get(key: string) {
    const e = this.entries.get(key);
    if (!e) return;
    if (!existsSync(e.result.manifestPath)) {
      this.evict(e);
      return;
    }
    this.entries.delete(key);
    this.entries.set(key, e);
    const now = new Date();
    utimesSync(e.result.manifestPath, now, now);
    return { ...e.result, cacheHit: true };
  }
  private evict(e: Entry) {
    rmSync(join(this.root, e.key), { recursive: true, force: true });
    this.unlink(e);
  }
  evictHash(hash: string) {
    const group = this.byHash.get(hash);
    if (group) for (const entry of group) this.evict(entry);
  }
  trim(limit: number) {
    if (!Number.isSafeInteger(limit) || limit < 0)
      throw Error("invalid cache limit");
    while (this.bytes > limit)
      this.evict(this.entries.values().next().value!);
  }
}
