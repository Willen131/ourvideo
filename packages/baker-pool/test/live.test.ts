import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { join, resolve } from "node:path";
import {
  readFileSync,
  readdirSync,
  existsSync,
  writeFileSync,
  mkdirSync,
} from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { PNG } from "pngjs";

const port = process.env.OURVIDEO_NODE_TEST_PORT || "47352";
const base = "http://127.0.0.1:" + port + "/v1/";
const root = resolve(process.env.OURVIDEO_CACHE_DIR!, "baker", port);
function browsers() {
  if (process.platform !== "win32") return [];
  const command =
    "Get-CimInstance Win32_Process -Filter \"Name = 'msedge.exe' OR Name = 'chrome.exe'\" | Where-Object { $_.CommandLine -like '*" +
    root +
    "\\browser-*' } | Select-Object -ExpandProperty ProcessId";
  return execFileSync("powershell.exe", ["-NoProfile", "-Command", command], {
    encoding: "utf8",
    windowsHide: true,
  })
    .trim()
    .split(/\s+/)
    .filter(Boolean);
}
async function call(path: string, method = "GET", data?: unknown) {
  const r = await fetch(base + path, {
    method,
    body: data ? JSON.stringify(data) : undefined,
    signal: AbortSignal.timeout(60000),
  });
  const result: any = await r.json();
  assert.ok(r.ok, JSON.stringify(result));
  return result;
}
async function waitForServer(server: ReturnType<typeof spawn>) {
  for (let i = 0; i < 100; i++) {
    if (server.exitCode !== null) assert.fail("server startup");
    try {
      await call("health");
      return;
    } catch {
      await sleep(100);
    }
  }
  assert.fail("server startup timeout");
}
function browserPid(parent: number) {
  const pid =
    process.platform === "win32"
      ? execFileSync(
          "powershell.exe",
          [
            "-NoProfile",
            "-Command",
            `Get-CimInstance Win32_Process -Filter "ParentProcessId = ${parent}" | Where-Object { $_.CommandLine -like '*--user-data-dir=*' } | Select-Object -ExpandProperty ProcessId`,
          ],
          { windowsHide: true, encoding: "utf8" },
        )
      : execFileSync("ps", ["-eo", "ppid=,pid=,args="], { encoding: "utf8" })
          .split("\n")
          .map((line) => line.trim().split(/\s+/))
          .find(
            ([ppid, , ...args]) =>
              Number(ppid) === parent &&
              args.some((arg) => arg.startsWith("--user-data-dir=")),
          )?.[1];
  assert.ok(Number.isSafeInteger(Number(pid)) && Number(pid) > 0);
  return Number(pid);
}
function profiles() {
  return readdirSync(root).filter((name) => name.startsWith("browser-"));
}
test(
  "live Edge rendering, disk hit, handles, premultiplied PNG/raw and shutdown",
  { timeout: 120000 },
  async (t) => {
    const originalProfiles = existsSync(root) ? profiles() : [];
    const sources = join(root, "test-sources");
    mkdirSync(sources, { recursive: true });
    writeFileSync(
      join(sources, "clock.html"),
      `<body style="margin:0"><div style="width:20px;height:20px;background:#ff0000"></div><script>window.__ourvideoSeek=frame=>{document.querySelector('div').style.opacity=frame===0?'0.5':'1'}</script></body>`,
    );
    writeFileSync(
      join(sources, "clock.tsx"),
      `import {useCurrentFrame} from 'remotion'
      export default function Clock(){return <div style={{width:20,height:20,background:'red',opacity:useCurrentFrame()===0?0.5:1}}/>}`,
    );
    const server = spawn(process.execPath, ["src/server.ts"], {
      windowsHide: true,
      stdio: "inherit",
      env: {
        ...process.env,
        OURVIDEO_BAKER_PORT: port,
        OURVIDEO_CDP_PORT: String(Number(port) + 1),
        OURVIDEO_BAKER_SOURCE_DIR: sources,
        OURVIDEO_BAKER_MAX_CACHE_BYTES: "16777216",
      },
    });
    const exited = once(server, "exit");
    try {
      await waitForServer(server);
      await call("cache", "DELETE");
      const health = await call("prewarm", "POST");
      assert.equal(health.browserReady, true);
      assert.equal(health.warmedWorkers, 2);
      const ids = browsers();
      if (process.platform === "win32") assert.ok(ids.length > 0);
      const { blocks } = await call("registry");
      assert.equal(blocks.length, 16);
      const q = {
        width: 320,
        height: 180,
        fpsNum: 30000,
        fpsDen: 1001,
        durationFrames: 4,
        handleBefore: 1,
        handleAfter: 1,
        rawRgba: true,
        props: {},
        qualityTier: "master",
      };
      const results = await Promise.all(
        ["remotion", "hyperframes"].map(async (engine, i) => {
          const request = {
            ...q,
            engine,
            templateId: i ? "lower-third" : "vector-badge",
            qualityTier: i ? "proxy" : "master",
          };
          const result = await call("bake", "POST", request);
          assert.equal(result.cacheHit, false);
          assert.equal(result.totalFrames, 6);
          assert.equal(result.width, i ? 160 : 320);
          assert.equal(result.height, i ? 90 : 180);
          assert.equal(result.alphaMode, "premultiplied");
          assert.equal(
            readdirSync(result.frameDir).filter((f) => f.endsWith(".png"))
              .length,
            6,
          );
          assert.equal(
            JSON.parse(readFileSync(result.manifestPath, "utf8")).firstFrame,
            -1,
          );
          const raw = readFileSync(result.rawPath);
          assert.equal(raw.length, result.width * result.height * 6 * 4);
          const png = PNG.sync.read(
            readFileSync(join(result.frameDir, "000002.png")),
          );
          assert.deepEqual(
            png.data,
            raw.subarray(png.data.length * 2, png.data.length * 3),
          );
          let empty = 0,
            partial = 0,
            painted = 0;
          for (let j = 0; j < raw.length; j += 4) {
            const a = raw[j + 3];
            if (!a) empty++;
            else if (a < 255) partial++;
            else painted++;
            assert.ok(Math.max(raw[j], raw[j + 1], raw[j + 2]) <= a);
          }
          console.log({
            engine,
            empty,
            partial,
            painted,
            renderMs: result.renderMs,
          });
          assert.ok(empty && partial && painted);
          assert.notDeepEqual(
            raw.subarray(0, png.data.length),
            raw.subarray(-png.data.length),
          );
          const hit = await call("bake", "POST", request);
          assert.equal(hit.cacheHit, true);
          assert.equal(result.frameDir, hit.frameDir);
          if (!i)
            assert.equal(
              JSON.parse(readFileSync(result.lottiePath, "utf8")).layers.length,
              2,
            );
          return result;
        }),
      );
      assert.equal((await call("health")).cacheEntries, 2);
      const trim = await call("cache", "DELETE", {
        contentHash: results[1].contentHash,
      });
      assert.equal(trim.cacheEntries, 1);
      assert.equal(existsSync(results[1].frameDir), false);
      await t.test("replace a nonempty unindexed frame directory", async () => {
        const dir = results[1].frameDir;
        mkdirSync(dir);
        writeFileSync(join(dir, "stale"), "incomplete");
        const fresh = await call("bake", "POST", {
          ...q,
          engine: "hyperframes",
          templateId: "lower-third",
          qualityTier: "proxy",
        });
        assert.equal(fresh.frameDir, dir);
        assert.equal(fresh.cacheHit, false);
        assert.ok(existsSync(fresh.manifestPath));
        assert.ok(!existsSync(join(dir, "stale")));
      });
      assert.equal((await call("cache", "DELETE")).cacheBytes, 0);
      // Bake every published preset on a reused worker, then move the first
      // entry to MRU and verify that byte trimming removes the second one.
      const requests = blocks.map(
        ({ engine, templateId }: { engine: string; templateId: string }) => ({
          ...q,
          engine,
          templateId,
          durationFrames: 3,
          handleBefore: 0,
          handleAfter: 0,
          rawRgba: false,
        }),
      );
      const samples = [];
      for (const req of requests) {
        const sample = await call("bake", "POST", req);
        const frame = PNG.sync.read(
          readFileSync(join(sample.frameDir, "000001.png")),
        );
        assert.ok(
          frame.data.some((v, i) => i % 4 === 3 && v > 0),
          req.templateId,
        );
        samples.push(sample);
      }
      const before = await call("health");
      assert.equal(before.cacheEntries, 16);
      assert.equal((await call("bake", "POST", requests[0])).cacheHit, true);
      const after = await call("cache", "DELETE", {
        maxBytes: before.cacheBytes - 1,
      });
      assert.equal(after.cacheEntries, 15);
      assert.ok(
        existsSync(samples[0].frameDir) && !existsSync(samples[1].frameDir),
      );
      await call("cache", "DELETE");
      console.log("verified registry entries", samples.length);
      for (const engine of ["hyperframes", "remotion"]) {
        const request = {
          ...q,
          engine,
          templateId: "clock",
          sourcePath: engine === "hyperframes" ? "clock.html" : "clock.tsx",
          durationFrames: 2,
          handleBefore: 0,
          handleAfter: 0,
        };
        const first = await call("bake", "POST", request);
        const data = readFileSync(first.rawPath);
        assert.ok(data[3] >= 127 && data[3] <= 128 && data[0] === data[3]);
        assert.equal(data[q.width * q.height * 4 + 3], 255);
        await call("cache", "DELETE");
        const again = await call("bake", "POST", request);
        assert.deepEqual(readFileSync(again.rawPath), data);
      }
      await call("cache", "DELETE");
      await t.test(
        "kill the browser mid-bake and recover all workers",
        async () => {
          const oldPid = browserPid(server.pid!);
          const before = new Set(readdirSync(root));
          const interrupted = assert.rejects(
            call("bake", "POST", {
              ...requests[0],
              durationFrames: 300,
            }),
            /CDP closed|browser unavailable|navigation timeout/,
          );
          // Wait for actual pixels, so the crash interrupts an active worker.
          for (let i = 0; i < 500; i++) {
            if (
              readdirSync(root).some(
                (name) =>
                  !before.has(name) &&
                  name.startsWith("render-") &&
                  existsSync(join(root, name, "000000.png")),
              )
            )
              break;
            if (i === 499) assert.fail("render never started");
            await sleep(20);
          }
          process.kill(oldPid, "SIGKILL");
          await interrupted;
          const fresh = await Promise.all(
            requests
              .slice(0, 2)
              .map((req: unknown) => call("bake", "POST", req)),
          );
          for (const result of fresh) {
            assert.equal(result.cacheHit, false);
            assert.ok(existsSync(join(result.frameDir, "000000.png")));
          }
          const recovered = await call("health");
          assert.equal(recovered.browserReady, true);
          assert.equal(recovered.warmedWorkers, 2);
          assert.notEqual(browserPid(server.pid!), oldPid);
        },
      );
      await call("cache", "DELETE");
      console.log("browser processes during render", ids.length);
    } finally {
      if (server.exitCode === null) await call("shutdown", "POST");
      const status = await Promise.race([
        exited,
        sleep(8000, null, { ref: false }),
      ]);
      assert.equal(status?.[0], 0);
      const remaining = browsers();
      console.log("remaining browser processes", remaining);
      assert.deepEqual(remaining, []);
      assert.deepEqual(profiles(), originalProfiles);
    }
  },
);

for (const failure of ["uncaughtException", "unhandledRejection", "exit"]) {
  test(
    `browser and profile cleanup on ${failure}`,
    { timeout: 60000 },
    async () => {
      const originalProfiles = existsSync(root) ? profiles() : [];
      // Inject the failure into a separate process after the real server has warmed.
      const server = spawn(
        process.execPath,
        [
          "--input-type=module",
          "-e",
          `
      import "./src/server.ts";
      process.once("message", kind => {
        if (kind === "exit") process.exit(23);
        if (kind === "uncaughtException") throw Error("test exception");
        Promise.reject(Error("test rejection"));
      });
    `,
        ],
        {
          windowsHide: true,
          stdio: ["ignore", "inherit", "inherit", "ipc"],
          env: {
            ...process.env,
            OURVIDEO_BAKER_PORT: port,
            OURVIDEO_CDP_PORT: "0",
          },
        },
      );
      const exited = once(server, "exit");
      try {
        await waitForServer(server);
        assert.equal((await call("prewarm", "POST")).browserReady, true);
        const pid = browserPid(server.pid!);
        server.send(failure);
        const status = await Promise.race([
          exited,
          sleep(12000, null, { ref: false }),
        ]);
        assert.equal(status?.[0], failure === "exit" ? 23 : 1);
        assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
        assert.deepEqual(browsers(), []);
        assert.deepEqual(profiles(), originalProfiles);
      } finally {
        if (server.exitCode === null) {
          server.disconnect();
          await call("shutdown", "POST");
          await exited;
        }
      }
    },
  );
}
