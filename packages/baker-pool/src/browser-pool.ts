import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import {
  mkdtempSync,
  existsSync,
  readFileSync,
  rmSync,
  mkdirSync,
} from "node:fs";
import { join } from "node:path";
import { once } from "node:events";
import { createServer } from "node:net";
import { setTimeout as sleep } from "node:timers/promises";
import { build } from "esbuild";
import { PNG } from "pngjs";
import type { Request } from "./registry.ts";

type Resolver = { resolve: (v: any) => void; reject: (reason: Error) => void };
class Session {
  socket: WebSocket;
  pending = new Map<number, Resolver>();
  next = 0;
  constructor(url: string) {
    this.socket = new WebSocket(url);
    this.socket.onmessage = (event) => {
      const msg = JSON.parse(event.data);
      const waiter = this.pending.get(msg.id);
      if (!waiter) return;
      if (msg.error) waiter.reject(Error(msg.error.message));
      else waiter.resolve(msg.result);
      this.pending.delete(msg.id);
    };
    this.socket.onclose = () => {
      for (const p of this.pending.values()) p.reject(Error("CDP closed"));
      this.pending.clear();
    };
  }
  static async connect(url: string) {
    const s = new Session(url);
    await once(s.socket, "open", { signal: AbortSignal.timeout(6000) });
    return s;
  }
  async send(method: string, params: object = {}): Promise<any> {
    if (this.socket.readyState !== WebSocket.OPEN) throw Error("CDP closed");
    const id = ++this.next;
    const timer = setTimeout(() => {
      this.pending.get(id)?.reject(Error("CDP timeout: " + method));
      this.pending.delete(id);
    }, 30000);
    try {
      return await new Promise((resolve, reject) => {
        this.pending.set(id, { resolve, reject });
        this.socket.send(JSON.stringify({ id, method, params }));
      });
    } finally {
      clearTimeout(timer);
      this.pending.delete(id);
    }
  }
  async eval(expression: string) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (result.exceptionDetails)
      throw Error(
        result.exceptionDetails.exception?.description ??
          result.exceptionDetails.text,
      );
  }
}

async function bundle(sourcePath?: string) {
  const base = join(import.meta.dirname, "browser-entry.ts");
  const result = await build({
    stdin: {
      contents: `import {boot} from ${JSON.stringify(base)};${sourcePath ? "import Component from " + JSON.stringify(sourcePath) + ";" : ""}window.__boot=(req,source)=>boot(req,source,${sourcePath ? "Component" : "undefined"})`,
      resolveDir: import.meta.dirname,
      loader: "tsx",
    },
    nodePaths: [join(import.meta.dirname, "../node_modules")],
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    jsx: "automatic",
    bundle: true,
    write: false,
    minify: true,
    platform: "browser",
    logLevel: "silent",
  });
  return result.outputFiles[0].text;
}
export class Tab {
  session: Session;
  script: string;
  constructor(s: Session, script: string) {
    this.session = s;
    this.script = script;
  }
  async start(req: Request, sourcePath?: string) {
    const s = this.session;
    // Replace the JS world between jobs, retaining the warm renderer process.
    await Promise.all([
      onceNavigated(s),
      s.send("Page.navigate", {
        url: "data:text/html,<html><body></body></html>",
      }),
    ]);
    const scale = req.qualityTier === "proxy" ? 0.5 : 1;
    await s.send("Emulation.setDeviceMetricsOverride", {
      mobile: false,
      width: req.width,
      height: req.height,
      deviceScaleFactor: scale,
    });
    await s.send("Emulation.setDefaultBackgroundColorOverride", {
      color: { r: 0, g: 0, b: 0, a: 0 },
    });
    const js =
      sourcePath && req.engine === "remotion"
        ? await bundle(sourcePath)
        : this.script;
    const html =
      sourcePath && req.engine === "hyperframes"
        ? readFileSync(sourcePath, "utf8")
        : null;
    await s.eval(
      js +
        ";window.__boot(" +
        JSON.stringify(req) +
        "," +
        JSON.stringify(html) +
        ");void 0",
    );
  }
  async frame(index: number) {
    await this.session.eval("window.__ourvideoSeek(" + index + ")");
    const { data } = await this.session.send("Page.captureScreenshot", {
      format: "png",
      fromSurface: true,
      captureBeyondViewport: false,
    });
    const png = PNG.sync.read(Buffer.from(data, "base64"));
    for (let i = 0; i < png.data.length; i += 4) {
      const a = png.data[i + 3] / 255;
      for (let j = i; j < i + 3; j++) png.data[j] = Math.round(png.data[j] * a);
    }
    return png;
  }
}
function onceNavigated(s: Session) {
  return new Promise<void>((resolve, reject) => {
    const listener = (e: MessageEvent) => {
      if (JSON.parse(e.data).method === "Page.loadEventFired") {
        clearTimeout(timer);
        s.socket.removeEventListener("message", listener);
        resolve();
      }
    };
    const timer = setTimeout(() => {
      s.socket.removeEventListener("message", listener);
      reject(Error("navigation timeout"));
    }, 8000);
    s.socket.addEventListener("message", listener);
  });
}
export class BrowserPool {
  root: string;
  browser?: ChildProcess;
  control?: Session;
  profile?: string;
  tabs: Tab[] = [];
  idle: Tab[] = [];
  waiting: { resolve: (t: Tab) => void; reject: (e: Error) => void }[] = [];
  starting?: Promise<void>;
  closing = false;
  constructor(root: string) {
    this.root = root;
  }
  get ready() {
    return (
      !!this.tabs.length &&
      this.control?.socket.readyState === WebSocket.OPEN &&
      this.tabs.every((t) => t.session.socket.readyState === WebSocket.OPEN) &&
      this.browser?.exitCode === null &&
      this.browser.signalCode === null &&
      !this.closing &&
      !this.starting
    );
  }
  async warm() {
    if (this.closing) throw Error("shutting down");
    if (this.starting) return this.starting;
    if (this.ready) return;
    this.starting = this.launch()
      .catch(async (err) => {
        await this.stopBrowser();
        throw err;
      })
      .finally(() => {
        this.starting = undefined;
      });
    return this.starting;
  }
  async launch() {
    await this.stopBrowser();
    if (this.closing) throw Error("shutting down");
    const exe = [
      process.env.OURVIDEO_BROWSER_PATH,
      process.env.OURVIDEO_EDGE_PATH,
      process.env.OURVIDEO_CHROMIUM_PATH,
      "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
      "C:/Program Files/Google/Chrome/Application/chrome.exe",
      "/usr/bin/chromium",
      "/usr/bin/google-chrome",
    ].find((p) => p && existsSync(p));
    if (!exe) throw Error("Set OURVIDEO_BROWSER_PATH to a Chromium executable");
    mkdirSync(this.root, { recursive: true });
    const profile = (this.profile = mkdtempSync(join(this.root, "browser-")));
    const port = Number(process.env.OURVIDEO_CDP_PORT || 0);
    if (port) {
      const probe = createServer();
      await new Promise<void>((resolve, reject) => {
        probe.once("error", reject);
        probe.listen(port, "127.0.0.1", () => probe.close(() => resolve()));
      });
    }
    const child = (this.browser = spawn(
      exe,
      [
        "--headless=new",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-background-networking",
        "--disable-extensions",
        "--disable-sync",
        "--disable-component-update",
        "--disable-background-timer-throttling",
        "--disable-renderer-backgrounding",
        "--disable-backgrounding-occluded-windows",
        "--disable-features=msEdgeSidebarV2,msEdgeStartupBoost",
        "--disable-breakpad",
        "--disable-crash-reporter",
        "--disable-gpu",
        "--force-color-profile=srgb",
        "--user-data-dir=" + profile,
        "--remote-debugging-address=127.0.0.1",
        "--remote-debugging-port=" + port,
        "about:blank",
      ],
      {
        windowsHide: true,
        detached: process.platform !== "win32",
        stdio: "ignore",
        env: { ...process.env, TMP: profile, TEMP: profile },
      },
    ));
    let failed: Error | undefined;
    child.once("error", (e) => {
      failed = e;
    });
    let endpoint = "";
    for (let i = 0; i < 150; i++) {
      if (
        failed ||
        this.closing ||
        child.exitCode !== null ||
        child.signalCode !== null
      )
        throw failed ?? Error("browser exited during startup");
      try {
        const active =
          port ||
          Number(
            readFileSync(join(profile, "DevToolsActivePort"), "utf8").split(
              "\n",
            )[0],
          );
        const base = "http://127.0.0.1:" + active;
        const version = (await (
          await fetch(base + "/json/version", {
            signal: AbortSignal.timeout(500),
          })
        ).json()) as { webSocketDebuggerUrl: string };
        if (version.webSocketDebuggerUrl) {
          this.control = await Session.connect(version.webSocketDebuggerUrl);
          endpoint = base;
          break;
        }
      } catch {}
      await sleep(100);
    }
    if (!endpoint) throw Error("browser startup timeout");
    const script = await bundle();
    const count = Math.max(
      1,
      Math.min(8, Number(process.env.OURVIDEO_BAKER_WORKERS) || 2),
    );
    for (let i = 0; i < count; i++) {
      // Background tabs suspend requestAnimationFrame even when timers are
      // unthrottled. Give each worker a foreground tab in its own window.
      const { targetId } = await this.control!.send("Target.createTarget", {
        url: "about:blank",
        newWindow: true,
      });
      const s = await Session.connect(
        endpoint.replace("http:", "ws:") + "/devtools/page/" + targetId,
      );
      this.tabs.push(new Tab(s, script));
      await s.send("Page.enable");
      await s.eval(script);
    }
    this.idle = [...this.tabs];
  }
  async run<T>(fn: (tab: Tab) => Promise<T>) {
    await this.warm();
    if (!this.ready) throw Error("browser unavailable");
    const tab =
      this.idle.pop() ??
      (await new Promise<Tab>((resolve, reject) =>
        this.waiting.push({ resolve, reject }),
      ));
    try {
      return await fn(tab);
    } finally {
      // A previous browser's job may finish after a replacement has launched.
      if (this.tabs.includes(tab)) {
        if (this.ready) {
          const waiter = this.waiting.shift();
          if (waiter) waiter.resolve(tab);
          else this.idle.push(tab);
        } else {
          this.clearTabs();
        }
      }
    }
  }
  private clearTabs() {
    for (const task of this.waiting.splice(0))
      task.reject(Error("browser unavailable"));
    this.idle = [];
    for (const tab of this.tabs.splice(0)) tab.session.socket.close();
  }
  private killTreeSync() {
    const child = this.browser;
    if (!child?.pid) return;
    if (process.platform === "win32") {
      if (child.exitCode === null && child.signalCode === null)
        spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], {
          windowsHide: true,
        });
    } else {
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch (err) {
        if ((err as NodeJS.ErrnoException).code !== "ESRCH") throw err;
      }
    }
  }
  private removeProfileSync() {
    if (!this.profile) return;
    rmSync(this.profile, {
      force: true,
      recursive: true,
      maxRetries: 8,
      retryDelay: 100,
    });
    this.profile = undefined;
  }
  cleanupSync() {
    try {
      this.killTreeSync();
    } finally {
      this.removeProfileSync();
    }
  }
  async stopBrowser() {
    this.clearTabs();
    const child = this.browser;
    if (child?.pid && child.exitCode === null && child.signalCode === null) {
      const done = once(child, "exit").catch(() => {});
      const s = this.control;
      if (s?.socket.readyState === WebSocket.OPEN) {
        s.socket.send(JSON.stringify({ id: 0, method: "Browser.close" }));
        await Promise.race([done, sleep(3500, undefined, { ref: false })]);
      }
      if (child.exitCode === null && child.signalCode === null) {
        this.killTreeSync();
        await Promise.race([done, sleep(3000, undefined, { ref: false })]);
      }
    }
    this.control?.socket.close();
    this.control = undefined;
    this.cleanupSync();
    this.browser = undefined;
  }
  async close() {
    this.closing = true;
    for (const task of this.waiting.splice(0))
      task.reject(Error("shutting down"));
    await this.starting?.catch(() => {});
    await this.stopBrowser();
  }
}
