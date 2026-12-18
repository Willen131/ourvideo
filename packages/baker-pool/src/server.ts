import { createServer, type IncomingMessage } from "node:http";
import {
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
  appendFileSync,
  mkdtempSync,
} from "node:fs";
import { resolve, join, relative, isAbsolute } from "node:path";
import { createHash } from "node:crypto";
import { PNG } from "pngjs";
import { BrowserPool } from "./browser-pool.ts";
import { DiskCache, type BakeResult } from "./cache.ts";
import { registry, type Request } from "./registry.ts";
import { compileBadge } from "./lottie-compiler.ts";

const port = Number(process.env.OURVIDEO_BAKER_PORT || 47030);
const root = resolve(
  process.env.OURVIDEO_CACHE_DIR ||
    join(import.meta.dirname, "../../../_cache"),
  "baker",
  String(port),
);
const max = Number(process.env.OURVIDEO_BAKER_MAX_CACHE_BYTES ?? 2 ** 31);
const cache = new DiskCache(join(root, "frames"), max);
const pool = new BrowserPool(root);
const ongoing = new Map<string, Promise<BakeResult>>();
class InputError extends Error {}
async function body(msg: IncomingMessage) {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of msg) {
    size += chunk.length;
    if (size > 4 * 1024 * 1024) throw new InputError("request too large");
    chunks.push(chunk);
  }
  try {
    return JSON.parse(Buffer.concat(chunks).toString() || "{}");
  } catch {
    throw new InputError("invalid JSON");
  }
}
function validate(q: Request) {
  if (
    !q ||
    !["remotion", "hyperframes"].includes(q.engine) ||
    !["master", "proxy"].includes(q.qualityTier) ||
    typeof q.templateId !== "string" ||
    !q.props ||
    typeof q.props !== "object" ||
    Array.isArray(q.props)
  )
    throw new InputError("invalid bake request");
  for (const [v, min, limit] of [
    [q.width, 16, 7680],
    [q.height, 16, 4320],
    [q.fpsNum, 1, 4294967295],
    [q.fpsDen, 1, 4294967295],
    [q.durationFrames, 1, 4294967295],
    [q.handleBefore, 0, 4294967295],
    [q.handleAfter, 0, 4294967295],
  ]) {
    if (!Number.isInteger(v) || v < min || v > limit)
      throw new InputError("invalid frame parameters");
  }
  if (
    q.durationFrames + q.handleBefore + q.handleAfter > 4294967295 ||
    (q.contentHash !== undefined && typeof q.contentHash !== "string") ||
    (q.rawRgba !== undefined && typeof q.rawRgba !== "boolean")
  )
    throw new InputError("invalid output options");
  if (q.sourcePath != null) {
    if (
      typeof q.sourcePath !== "string" ||
      !process.env.OURVIDEO_BAKER_SOURCE_DIR
    )
      throw new InputError("custom sources require OURVIDEO_BAKER_SOURCE_DIR");
    const base = realpathSync(process.env.OURVIDEO_BAKER_SOURCE_DIR);
    const path = realpathSync(resolve(base, q.sourcePath));
    const rel = relative(base, path);
    if (
      isAbsolute(rel) ||
      rel.startsWith("..") ||
      !(q.engine === "remotion" ? /\.[jt]sx?$/ : /\.html?$/).test(path)
    )
      throw new InputError("invalid source path");
    q.sourcePath = path;
  } else {
    const block = registry.find(
      (b) => b.engine === q.engine && b.templateId === q.templateId,
    );
    if (!block) throw new InputError("unknown template");
    q.props = { ...block.defaultProps, ...q.props };
    for (const [key, schema] of Object.entries(block.schema.properties)) {
      const v = q.props[key];
      if (
        schema.type === "array"
          ? !Array.isArray(v) || v.some((n) => typeof n !== "number")
          : typeof v !== schema.type
      )
        throw new InputError("invalid prop " + key);
    }
  }
}
function canonical(x: unknown): unknown {
  if (Array.isArray(x)) return x.map(canonical);
  if (x && typeof x === "object")
    return Object.fromEntries(
      Object.entries(x)
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([k, v]) => [k, canonical(v)]),
    );
  return x;
}
async function bake(q: Request) {
  validate(q);
  const fingerprint = createHash("sha256")
    .update("ourvideo-baker-v1")
    .update(JSON.stringify(canonical(q)));
  if (q.sourcePath) fingerprint.update(readFileSync(q.sourcePath));
  const key = fingerprint.digest("hex");
  const hit = cache.get(key);
  if (hit) return hit;
  const pending = ongoing.get(key);
  if (pending) return { ...(await pending), cacheHit: true };
  const task = pool.run(async (tab) => {
    const start = performance.now();
    const frameDir = join(cache.root, key);
    const staging = mkdtempSync(join(root, "render-"));
    const totalFrames = q.handleBefore + q.durationFrames + q.handleAfter;
    const rawPath = q.rawRgba ? join(frameDir, "frames.rgba") : null;
    const lottiePath =
      q.templateId === "vector-badge" && !q.sourcePath
        ? join(frameDir, "badge.json")
        : null;
    let bytes = 0,
      width = 0,
      height = 0;
    function store(name: string, buf: Buffer | string, append = false) {
      bytes += Buffer.byteLength(buf);
      if (bytes > max) throw new InputError("bake exceeds cache limit");
      if (append) appendFileSync(join(staging, name), buf);
      else writeFileSync(join(staging, name), buf);
    }
    try {
      await tab.start(q, q.sourcePath ?? undefined);
      for (let i = 0; i < totalFrames; i++) {
        const png = await tab.frame(i - q.handleBefore);
        width = png.width;
        height = png.height;
        store(
          String(i).padStart(6, "0") + ".png",
          PNG.sync.write(png, {
            deflateLevel: q.qualityTier === "proxy" ? 1 : 6,
          }),
        );
        if (rawPath) store("frames.rgba", png.data, true);
      }
      if (lottiePath) store("badge.json", JSON.stringify(compileBadge(q)));
      const result: BakeResult = {
        ok: true,
        contentHash: q.contentHash || key,
        cacheHit: false,
        alphaMode: "premultiplied",
        format: "png_premult_seq",
        totalFrames,
        handleBefore: q.handleBefore,
        handleAfter: q.handleAfter,
        width,
        height,
        manifestPath: join(frameDir, "manifest.json"),
        frameDir,
        lottiePath,
        rawPath,
        renderMs: performance.now() - start,
      };
      store(
        "manifest.json",
        JSON.stringify({
          ...result,
          fpsNum: q.fpsNum,
          fpsDen: q.fpsDen,
          qualityTier: q.qualityTier,
          framePattern: "%06d.png",
          firstFrame: -q.handleBefore,
          engine: q.engine,
          templateId: q.templateId,
        }),
      );
      cache.add({ key, result, size: bytes }, staging);
      return result;
    } finally {
      rmSync(staging, { recursive: true, force: true });
    }
  });
  ongoing.set(key, task);
  try {
    return await task;
  } finally {
    ongoing.delete(key);
  }
}
let stopping: Promise<void> | undefined;
function shutdown() {
  if (!stopping) {
    server.close();
    stopping = pool.close().finally(() => server.closeIdleConnections());
  }
  return stopping;
}
function health() {
  return {
    status: "ok",
    warmedWorkers: pool.tabs.length,
    browserReady: pool.ready,
    cacheBytes: cache.bytes,
    cacheEntries: cache.entries.size,
  };
}
const server = createServer(async (req, res) => {
  res.setHeader("Content-Type", "application/json");
  const send = (data: unknown) => res.end(JSON.stringify(data));
  try {
    if (
      req.headers.origin ||
      !["127.0.0.1:" + port, "localhost:" + port].includes(
        req.headers.host ?? "",
      )
    ) {
      res.statusCode = 403;
      send({ error: "loopback only" });
      return;
    }
    switch (req.method + " " + req.url) {
      case "GET /v1/health":
        send(health());
        break;
      case "GET /v1/registry":
        send({ blocks: registry });
        break;
      case "POST /v1/prewarm":
        await pool.warm();
        send(health());
        break;
      case "POST /v1/bake":
        send(await bake(await body(req)));
        break;
      case "DELETE /v1/cache": {
        const params = await body(req);
        if (typeof params?.contentHash === "string") {
          cache.evictHash(params.contentHash);
        } else {
          const limit = params?.maxBytes ?? 0;
          if (!Number.isSafeInteger(limit) || limit < 0)
            throw new InputError("invalid cache limit");
          cache.trim(limit);
        }
        send({ ok: true, ...health() });
        break;
      }
      case "POST /v1/shutdown":
        res.setHeader("Connection", "close");
        await shutdown();
        send({ ok: true });
        break;
      default:
        res.statusCode = 404;
        send({ error: "unknown endpoint" });
    }
  } catch (e) {
    res.statusCode = e instanceof InputError ? 400 : 500;
    send({ ok: false, error: String(e) });
  }
});
for (const signal of ["SIGINT", "SIGTERM"])
  process.on(signal, () => void shutdown());
function fatal(error: unknown) {
  console.error(error);
  process.exit(1); // Runs the synchronous exit handler even on unhandled rejections.
}
process.once("uncaughtException", fatal);
process.once("unhandledRejection", fatal);
process.once("exit", () => pool.cleanupSync());
server.listen(port, "127.0.0.1", () =>
  console.log("OurVideo baker listening on 127.0.0.1:" + port),
);
