// 1.7.0 D3: how fast a change from elsewhere (the API, a desk) shows in the web UI. A console-sized show
// (24 more strips, each sent to two buses), two browsers on the console; the fader of one strip is moved
// by PATCH (as a desk bridge does) and the time until the other browser's fader shows the new value is
// measured, next to the time the mix event reached its WebSocket. Before 1.7.0 every status push redrew
// every strip: 0.5–2 s here. Then a desk-like stream of changes (50 a second): the last one must show soon
// (1.7.1: the strips no longer redraw at the meter rate).
//
// Then the other 1.7.0 D items in the browser: the shared selection (D4), empty bank places (D5), the
// bus type (D1), an EQ band off (D2) and the mic preamp (D6), with screenshots.
//
// node web/tests/live17.mjs <http base> <out dir> [rounds]
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";

const [base, out, roundsArg = "20"] = process.argv.slice(2);
const strip = "d3-1";
const EXTRA = 24;
const DESK = 48; // the strips of the desk-like stream at the end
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
const get = (path) => fetch(base + path).then((r) => r.json());
async function until(what, fn, ms = 3000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    last = await fn();
    if (last) return last;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out: ${what} (last: ${JSON.stringify(last)})`);
}

// Every mix event's arrival time (performance.now) and the strip's fader in it.
const hook = (id) => {
  // Every strip on one bank, so all of them are drawn (once: a reload keeps what the test chose).
  if (!sessionStorage.getItem("live17")) {
    sessionStorage.setItem("live17", "1");
    localStorage.setItem("mxl-audio-mixer.console.bank", "64");
    localStorage.setItem("mxl-audio-mixer.console.page", "0");
    localStorage.setItem("mxl-audio-mixer.console.view", "all");
  }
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

  // D4: one selection for every client and the desk; "Web UI follows hardware" off keeps its own.
  const [a, b] = pages;
  const sel = (p, id) => p.locator(`[data-signal="${id}"] .btn.sel`);
  await sel(a, "d3-2").click();
  await until("d3-2 shared", async () => (await get("/api/v1/selection")).signal === "d3-2");
  await sel(b, "d3-2").and(b.locator('[aria-pressed="true"]')).waitFor({ timeout: 3000 });
  await call("PUT", "/api/v1/selection", { signal: "d3-3" });
  await sel(a, "d3-3").and(a.locator('[aria-pressed="true"]')).waitFor({ timeout: 3000 });
  await b.locator("[data-follow-hardware] input").uncheck();
  await sel(b, "d3-5").click();
  await call("PUT", "/api/v1/selection", { signal: "d3-4" });
  await sel(a, "d3-4").and(a.locator('[aria-pressed="true"]')).waitFor({ timeout: 3000 });
  await b.waitForTimeout(300);
  if ((await sel(b, "d3-5").getAttribute("aria-pressed")) !== "true") throw new Error("not following, b lost its own selection");
  if ((await get("/api/v1/selection")).signal !== "d3-4") throw new Error("not following, b changed the shared selection");
  await a.locator("[data-selection] button", { hasText: "Clear" }).click();
  await until("nothing selected", async () => (await get("/api/v1/selection")).signal === null);
  if ((await a.locator(".btn.sel[aria-pressed=true]").count()) !== 0) throw new Error("Clear left a strip selected");
  await a.screenshot({ path: `${out}/amx17-D4-follow.png` });
  pass("D4: a pick is shared (API and other browser), an API selection shows, follow off keeps its own, Clear selects nothing");

  // D5: empty places in a view's bank stay gaps; a deleted strip leaves its place empty.
  await call("PUT", "/api/v1/layouts", [{ name: "Desk", pages: [{ name: "1", signals: ["d3-1", null, ":blank", "d3-6", "d3-7"] }] }]);
  await a.evaluate(() => localStorage.setItem("mxl-audio-mixer.console.view", "Desk"));
  await a.reload();
  await a.locator('[data-signal="d3-7"]').waitFor();
  if ((await a.locator(".slot [data-gap]").count()) !== 2) throw new Error("not 2 gaps in the bank");
  await call("DELETE", "/api/v1/strips/d3-6");
  await until("d3-6 gone, 3 gaps", async () => (await a.locator(".slot [data-gap]").count()) === 3);
  const slots = await a.locator(".strips .slot").evaluateAll((els) => els.map((e) => e.dataset.slot));
  if (slots[4] !== "d3-7") throw new Error(`d3-7 moved: ${slots}`);
  await a.screenshot({ path: `${out}/amx17-D5-gaps.png` });
  await a.locator("[data-edit-views]").click();
  await a.locator(".viewitem.k-empty").first().waitFor();
  await a.locator("[data-put=':empty']").waitFor();
  await a.screenshot({ path: `${out}/amx17-D5-views.png` });
  await a.locator(".modal .btn", { hasText: "Cancel" }).click();
  pass("D5: null and ':blank' are gaps on the console, a deleted strip leaves a gap (the next strip stays), Empty in the view editor");
  await a.evaluate(() => localStorage.setItem("mxl-audio-mixer.console.view", "all"));
  await call("PUT", "/api/v1/layouts", []);
  await call("POST", "/api/v1/strips", { id: "d3-6", name: "D3 6", format: "mono" });

  // D6: the mic preamp at the top of the strip (stored only); D1: the bus type; D2: a band off.
  await a.reload();
  await a.locator('[data-signal="d3-1"]').waitFor();
  await a.locator('[aria-label="D3 1 +48V"]').click();
  await until("phantom on", async () => (await get("/api/v1/strips/d3-1")).preamp?.phantom === true);
  await a.locator('[aria-label="D3 1 +48V"].on').waitFor();
  await patch("/api/v1/strips/d3-1", { preamp: { gain_db: 42 } });
  await until("preamp 42 dB, phantom kept", async () => {
    const p = (await get("/api/v1/strips/d3-1")).preamp;
    return p?.gain_db === 42 && p.phantom;
  });
  await a.locator('[data-signal="d3-1"] .shead').screenshot({ path: `${out}/amx17-D6-preamp-head.png` });
  await a.locator('[data-signal="d3-1"]').screenshot({ path: `${out}/amx17-D6-preamp.png` });
  pass("D6: +48V lights and is stored, the gain set by API keeps it");
  await a.locator('[data-signal="d3-a"] .sicon.gear').click();
  await a.locator('select[aria-label="Bus type"]').selectOption("aux");
  await until("d3-a type aux", async () => (await get("/api/v1/buses/d3-a")).type === "aux");
  await a.screenshot({ path: `${out}/amx17-D1-type.png` });
  await a.evaluate(() => (location.hash = "console"));
  await a.locator('[data-signal="d3-a"] .sfmt .sub', { hasText: "AUX" }).waitFor();
  await a.locator('[data-signal="d3-a"]').screenshot({ path: `${out}/amx17-D1-type-strip.png` });
  pass("D1: the bus type set in its settings, AUX on the strip");
  await patch("/api/v1/strips/d3-1", { chain: [{ id: "eq", type: "eq", bands: [{ type: "bell", freq_hz: 1000, q: 1, gain_db: 6 }, { type: "high-pass", freq_hz: 80, q: 0.7, gain_db: 0, slope_db_per_oct: 12 }] }] });
  await a.locator('[data-signal="d3-1"] .sicon.gear').click();
  await a.locator('[aria-label="band 1 on"]').click();
  await until("band 1 off", async () => (await get("/api/v1/strips/d3-1")).chain[0].bands[0].enabled === false);
  await a.locator(".bandtabs .bandoff").waitFor();
  await a.screenshot({ path: `${out}/amx17-D2-band-off.png` });
  pass("D2: a band switched off in the editor (enabled false on the API), shown off");
  // A desk moving a fader on a desk-sized console (48 strips): 50 changes a second for 2 s, sent without
  // waiting for the answers. The last value must show soon after the last change (1.7.0 kept the browser
  // busy redrawing every strip at the meter rate, so the pushes queued: about 1 s here).
  for (let i = EXTRA + 1; i <= DESK; i++) {
    await call("POST", "/api/v1/strips", { id: `d3s-${i}`, name: `D3 ${i}`, format: "mono" });
    for (const b of ["d3-a", "d3-b"]) await call("PUT", `/api/v1/sends/d3s-${i}/${b}`, {});
  }
  await watcher.locator(`[data-signal="d3s-${DESK}"]`).waitFor();
  await watcher.waitForTimeout(1000);
  // In the full UI suite (more strips, audio on them): 1.7.0 2.4–3.0 s, 1.7.2 about 1 s; alone 0.85 against 0.17 s.
  const STREAM_LIMIT_MS = Number(process.env.LIVE_STREAM_LIMIT_MS || 1500);
  const sends = [];
  let last = "";
  const begin = Date.now();
  for (let i = 0; i < 100; i++) {
    const wait = begin + i * 20 - Date.now();
    if (wait > 0) await new Promise((r) => setTimeout(r, wait));
    const db = Math.round((-40 + i * 0.3) * 10) / 10;
    last = String(db);
    sends.push(patch(`/api/v1/strips/${encodeURIComponent(strip)}`, { fader_db: db }));
  }
  const t0 = Date.now(); // wall clock: asking the page would wait while it is busy
  await Promise.all(sends);
  const t1 = await watcher.evaluate(
    ([want]) =>
      new Promise((resolve, reject) => {
        const end = performance.now() + 5000;
        const tick = () => {
          if (document.querySelector(`[data-signal] .vtrack[role=slider][aria-valuenow="${want}"]`)) resolve(performance.timeOrigin + performance.now());
          else if (performance.now() > end) reject(new Error(`fader ${want} not shown 5 s after a desk-like stream`));
          else requestAnimationFrame(tick);
        };
        tick();
      }),
    [last],
  );
  const streamMs = Math.round(t1 - t0);
  console.log(`[live17.mjs] ${JSON.stringify({ stream: { changes: 100, per_s: 50, last_shown_ms: streamMs } })}`);
  if (streamMs > STREAM_LIMIT_MS) throw new Error(`after a desk-like stream the last value showed after ${streamMs} ms, limit ${STREAM_LIMIT_MS} ms`);
  pass(`a desk-like stream (50 changes/s for 2 s): the last value shows ${streamMs} ms after the last change (limit ${STREAM_LIMIT_MS} ms)`);
  await call("PUT", "/api/v1/selection", { signal: null });
} finally {
  await browser.close();
  for (let i = 1; i <= EXTRA; i++) await call("DELETE", `/api/v1/strips/d3-${i}`);
  for (let i = EXTRA + 1; i <= DESK; i++) await call("DELETE", `/api/v1/strips/d3s-${i}`).catch(() => {});
  for (const b of ["d3-a", "d3-b"]) await call("DELETE", `/api/v1/buses/${b}`);
}
