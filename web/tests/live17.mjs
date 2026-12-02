// 1.7.0 D3: how fast a change from elsewhere (the API, a desk) shows in the web UI. A console-sized show
// (24 more strips, each sent to two buses), two browsers on the console; the fader of one strip is moved
// by PATCH (as a desk bridge does) and the time until the other browser's fader shows the new value is
// measured, next to the time the mix event reached its WebSocket. Before 1.7.0 every status push redrew
// every strip: 0.5–2 s here.
//
// node web/tests/live17.mjs <http base> <out dir> [rounds]
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";

const [base, out, roundsArg = "20"] = process.argv.slice(2);
const strip = "d3-1";
const EXTRA = 24;
mkdirSync(out, { recursive: true });
const rounds = Number(roundsArg);
const executablePath = process.env.CHROME || "/usr/bin/google-chrome";
const LIMIT_MS = Number(process.env.LIVE_LIMIT_MS || 250); // p95 from the PATCH to the fader drawn
const pass = (what) => console.log(`[live17.mjs] PASS: ${what}`);
const call = (method, path, body) =>
  fetch(base + path, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) }).then((r) => {
    if (!r.ok) throw new Error(`${method} ${path}: HTTP ${r.status}`);
  });
const patch = (path, body) => call("PATCH", path, body);

// Every mix event's arrival time (performance.now) and the strip's fader in it.
const hook = (id) => {
  // Every strip on one bank, so all of them are drawn.
  localStorage.setItem("mxl-audio-mixer.console.bank", "64");
  localStorage.setItem("mxl-audio-mixer.console.page", "0");
  localStorage.setItem("mxl-audio-mixer.console.view", "all");
  const Real = window.WebSocket;
  window.__mixes = [];
  window.WebSocket = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        const m = JSON.parse(ev.data);
        if (m.type !== "mix") return;
        const s = m.mix.strips.find((x) => x.id === id);
        window.__mixes.push({ t: performance.now(), fader: s?.fader_db });
      });
    }
  };
};

for (const b of ["d3-a", "d3-b"]) await call("POST", "/api/v1/buses", { id: b, name: b, format: "stereo" });
for (let i = 1; i <= EXTRA; i++) {
  await call("POST", "/api/v1/strips", { id: `d3-${i}`, name: `D3 ${i}`, format: "mono" });
  for (const b of ["d3-a", "d3-b"]) await call("PUT", `/api/v1/sends/d3-${i}/${b}`, {});
}
const browser = await chromium.launch({ executablePath, args: ["--no-sandbox"] });
try {
  const pages = [];
  for (const w of [1600, 1280]) {
    const p = await (await browser.newContext({ viewport: { width: w, height: 1000 } })).newPage();
    await p.addInitScript(hook, strip);
    await p.goto(`${base}/#console`);
    await p.locator(`[data-signal="${strip}"]`).waitFor();
    pages.push(p);
  }
  const watcher = pages[1];
  const fader = watcher.locator(`[data-signal="${strip}"] .vtrack[role=slider]`).first();
  await fader.waitFor();
  await watcher.waitForTimeout(1000);
  const shown = [];
  const ws = [];
  for (let i = 0; i < rounds; i++) {
    const db = -10 - (i % 2) * 5 - i / 10;
    const want = String(Math.round(db * 10) / 10);
    const t0 = await watcher.evaluate(() => performance.now());
    await patch(`/api/v1/strips/${encodeURIComponent(strip)}`, { fader_db: Math.round(db * 10) / 10 });
    // Polled every frame in the page: the time the new value is in the DOM.
    const t1 = await watcher.evaluate(
      ([want]) =>
        new Promise((resolve, reject) => {
          const el = document.querySelector(`[data-signal] .vtrack[role=slider][aria-valuenow="${want}"]`);
          if (el) return resolve(performance.now());
          const end = performance.now() + 5000;
          const tick = () => {
            if (document.querySelector(`[data-signal] .vtrack[role=slider][aria-valuenow="${want}"]`)) resolve(performance.now());
            else if (performance.now() > end) reject(new Error(`fader ${want} not shown after 5 s`));
            else requestAnimationFrame(tick);
          };
          requestAnimationFrame(tick);
        }),
      [want],
    );
    const arrived = await watcher.evaluate((want) => window.__mixes.find((m) => String(m.fader) === want)?.t, want);
    shown.push(t1 - t0);
    if (arrived !== undefined) ws.push(arrived - t0);
    await watcher.waitForTimeout(150 + (i % 3) * 70);
  }
  const stat = (a) => {
    const s = [...a].sort((x, y) => x - y);
    const q = (p) => s[Math.min(s.length - 1, Math.floor(p * s.length))];
    return { median: Math.round(q(0.5)), p95: Math.round(q(0.95)), max: Math.round(s[s.length - 1]) };
  };
  const result = { rounds, ws_event_ms: stat(ws), fader_shown_ms: stat(shown) };
  console.log(`[live17.mjs] ${JSON.stringify(result)}`);
  await watcher.screenshot({ path: `${out}/live17-watcher.png` });
  if (result.fader_shown_ms.p95 > LIMIT_MS) throw new Error(`the other browser shows an API change after ${result.fader_shown_ms.p95} ms (p95), limit ${LIMIT_MS} ms`);
  pass(`an API fader change shows in the other browser within ${result.fader_shown_ms.p95} ms (p95, limit ${LIMIT_MS} ms)`);
} finally {
  await browser.close();
  for (let i = 1; i <= EXTRA; i++) await call("DELETE", `/api/v1/strips/d3-${i}`);
  for (const b of ["d3-a", "d3-b"]) await call("DELETE", `/api/v1/buses/${b}`);
}
