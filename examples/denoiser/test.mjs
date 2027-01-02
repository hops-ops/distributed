#!/usr/bin/env node
// Headless Chrome checks: quality vs the many-ray reference, stability, adapter name.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";

const root = new URL(".", import.meta.url).pathname;
const mime = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".wasm": "application/wasm",
  ".css": "text/css",
};

function serve() {
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      const url = new URL(req.url, "http://127.0.0.1");
      let path = join(root, url.pathname === "/" ? "web/index.html" : url.pathname.slice(1));
      if (!existsSync(path)) {
        res.writeHead(404);
        res.end("missing");
        return;
      }
      res.writeHead(200, { "content-type": mime[extname(path)] ?? "application/octet-stream" });
      res.end(readFileSync(path));
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function chromeEval(url) {
  const chrome = process.env.CHROME ?? "/usr/local/bin/chrome";
  // Chrome requires a non-default profile for remote debugging. Give each
  // check its own profile and let Chrome choose an available loopback port.
  const profile = mkdtempSync(join(tmpdir(), "denoiser-chrome-"));
  const endpoint = join(profile, "DevToolsActivePort");
  const child = spawn(
    chrome,
    [
      "--headless=new",
      "--no-sandbox",
      "--enable-unsafe-webgpu",
      "--use-angle=swiftshader",
      `--user-data-dir=${profile}`,
      "--remote-debugging-port=0",
      "about:blank",
    ],
    { stdio: "ignore" },
  );
  const closed = new Promise((resolve) => child.once("close", resolve));
  let ws;
  try {
    let version;
    for (let i = 0; i < 40; i++) {
      try {
        const [port] = readFileSync(endpoint, "utf8").split("\n");
        version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
        break;
      } catch {
        await sleep(250);
      }
    }
    if (!version) throw new Error("Chrome DevTools did not start");
    ws = new WebSocket(version.webSocketDebuggerUrl);
    await new Promise((res, rej) => {
      ws.addEventListener("open", res);
      ws.addEventListener("error", rej);
    });
    let id = 0;
    const pending = new Map();
    ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data);
      const p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      msg.error ? p.reject(new Error(msg.error.message)) : p.resolve(msg.result);
    });
    const failPending = (why) => {
      for (const p of pending.values()) p.reject(new Error(why));
      pending.clear();
    };
    ws.addEventListener("close", () => failPending("Chrome DevTools closed"));
    ws.addEventListener("error", () => failPending("Chrome DevTools error"));
    const send = (method, params = {}, sessionId) =>
      new Promise((resolve, reject) => {
        const n = ++id;
        const timer = setTimeout(() => {
          pending.delete(n);
          reject(new Error(`Chrome DevTools timed out: ${method}`));
        }, 30000);
        pending.set(n, {
          resolve: (value) => {
            clearTimeout(timer);
            resolve(value);
          },
          reject: (err) => {
            clearTimeout(timer);
            reject(err);
          },
        });
        if (ws.readyState !== WebSocket.OPEN) {
          failPending("Chrome DevTools is not open");
          return;
        }
        ws.send(JSON.stringify({ id: n, method, params, sessionId }));
      });
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    await send("Runtime.enable", {}, sessionId);
    await send("Page.enable", {}, sessionId);
    await send("Page.navigate", { url }, sessionId);
    const deadline = Date.now() + 90000;
    while (Date.now() < deadline) {
      const err = await send(
        "Runtime.evaluate",
        {
          expression: "document.getElementById('status') && document.getElementById('status').textContent",
          returnByValue: true,
        },
        sessionId,
      );
      const r = await send(
        "Runtime.evaluate",
        { expression: "(window.__denoiser && window.__denoiser.results) || window.__parity", returnByValue: true },
        sessionId,
      );
      if (r.result?.value) {
        ws.close();
        return r.result.value;
      }
      if (err.result?.value && String(err.result.value).startsWith("{")) {
        // status already holds JSON if evaluate finished before __denoiser.results
      }
      await sleep(500);
    }
    const status = await send(
      "Runtime.evaluate",
      { expression: "document.body ? document.body.innerText : 'no body'", returnByValue: true },
      sessionId,
    );
    throw new Error("timed out waiting for eval results: " + (status.result?.value ?? ""));
  } finally {
    ws?.close();
    child.kill("SIGKILL");
    await closed;
    rmSync(profile, { recursive: true, force: true, maxRetries: 3 });
  }
}

function check(name, results) {
  const fail = [];
  if (!(results.denoisedPsnr > results.noisyPsnr + 2)) {
    fail.push(`${name}: denoised PSNR ${results.denoisedPsnr} did not beat noisy ${results.noisyPsnr} by 2 dB`);
  }
  if (!(results.denoisedFlicker < results.noisyFlicker)) {
    fail.push(`${name}: denoised flicker ${results.denoisedFlicker} is not below noisy ${results.noisyFlicker}`);
  }
  if (!results.adapter || results.adapter.trim() === "") fail.push(`${name}: adapter name missing`);
  if (results.software) {
    console.log(`${name}: adapter ${results.adapter} is software; GPU ms ${results.denoiseMs} is not a real-GPU number`);
  } else {
    console.log(`${name}: adapter ${results.adapter} denoise ${results.denoiseMs} ms`);
  }
  console.log(
    `${name}: noisy ${results.noisyPsnr.toFixed(2)} dB, denoised ${results.denoisedPsnr.toFixed(2)} dB, flicker ${results.noisyFlicker.toFixed(4)} -> ${results.denoisedFlicker.toFixed(4)}`,
  );
  return fail;
}

const server = await serve();
const { port } = server.address();
const fails = [];
try {
  for (const signal of ["shadows", "reflections"]) {
    const url = `http://127.0.0.1:${port}/web/index.html?mode=eval&signal=${signal}&w=320&h=180&frames=16&spp=16`;
    const results = await chromeEval(url);
    fails.push(...check(signal, results));
  }
  const parity = await chromeEval(`http://127.0.0.1:${port}/web/parity.html`);
  if (parity.error) fails.push("parity: " + parity.error);
  else {
    console.log(`parity: shadow max abs ${parity.shadowMaxAbs}, reflection max abs ${parity.reflectionMaxAbs}`);
    if (!Number.isFinite(parity.shadowMaxAbs) || !(parity.shadowMaxAbs <= 0.002)) {
      fails.push(`shadow parity ${parity.shadowMaxAbs} exceeds 0.002`);
    }
    if (!Number.isFinite(parity.reflectionMaxAbs) || !(parity.reflectionMaxAbs <= 0.01)) {
      fails.push(`reflection parity ${parity.reflectionMaxAbs} exceeds 0.01`);
    }
  }
} finally {
  server.close();
}
if (fails.length) {
  console.error(fails.join("\n"));
  process.exit(1);
}
console.log("denoiser browser checks passed");
