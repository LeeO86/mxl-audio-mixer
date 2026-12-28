// Pushes that were overtaken by this browser's own clicks (tests/integration/ui.sh, strips vox and gtr).
// The test holds the events WebSocket back, so that pushes from before a click arrive after it, as on a
// busy machine: PFL pressed twice is on and off, and a pick is not undone by the event of the one before.
// It also delays every request, as on a slow link: interlock leaves the last solo, "Clear solos" wins.
//
// node web/tests/races.mjs <http base>
import { chromium } from "playwright-core";

const [base] = process.argv.slice(2);
const executablePath = process.env.CHROME || "/usr/bin/google-chrome";
const api = async (path, init) => {
  const r = await fetch(base + path, init);
  if (!r.ok) throw new Error(`${path}: HTTP ${r.status} ${await r.text()}`);
  return r.json();
};
async function until(what, fn, ms = 5000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await fn()) return;
    await new Promise((r) => setTimeout(r, 20));
  }
  throw new Error(`timed out: ${what}`);
}
const pass = (what) => console.log(`[races.mjs] PASS: ${what}`);

const browser = await chromium.launch({ executablePath, args: ["--no-sandbox"] });
try {
  const page = await (await browser.newContext({ viewport: { width: 1600, height: 1000 } })).newPage();
  let held = null; // the pushes held back, or null: pass them on
  let forward = null;
  await page.routeWebSocket(/\/api\/v1\/events$/, (ws) => {
    const server = ws.connectToServer();
    forward = (m) => ws.send(m);
    server.onMessage((m) => (held ? held.push(m) : forward(m)));
  });
  const release = () => {
    const all = held;
    held = null;
    all.forEach((m) => forward(m));
  };
  const solo = async () => (await api("/api/v1/solo")).vox;
  await page.goto(`${base}/#console`);
  await page.locator("header .pill", { hasText: /^live$/ }).waitFor();
  const strip = (id) => page.locator(`[data-signal="${id}"]`);
  await strip("vox").locator(".sfoot").click();
  await page.locator('[data-signal="vox"].selected').waitFor();
  const pfl = strip("vox").getByRole("button", { name: "PFL Vox" });
  const pressed = async (v) => (await pfl.getAttribute("aria-pressed")) === String(v);

  // PFL on; then a status from before the click comes in; PFL again must end it.
  held = [];
  await until("a status held back", async () => held.some((m) => JSON.parse(m).type === "status"));
  const old = held.find((m) => JSON.parse(m).type === "status");
  await pfl.click();
  await until("vox on PFL", async () => (await solo()) === "pfl");
  forward(old);
  await page.waitForTimeout(100);
  if (!(await pressed(true))) throw new Error("a status from before the click shows the PFL off again");
  await pfl.click();
  await until("PFL off", async () => !(await solo()));
  release();
  await until("PFL shown off", () => pressed(false));
  await page.waitForTimeout(500);
  if ((await solo()) || !(await pressed(false))) throw new Error("the PFL came back");
  pass("PFL pressed twice is off, also when an older status arrives in between");

  // Another client's solo is still shown.
  await api("/api/v1/solo/vox", { method: "PUT", headers: { "content-type": "application/json" }, body: '{"kind": "pfl"}' });
  await until("another client's PFL shown", () => pressed(true));
  await api("/api/v1/solo/vox", { method: "DELETE" });
  await until("another client's PFL off shown", () => pressed(false));
  pass("a solo from another client is shown");

  // Two picks; the event of the first arrives after the second.
  const shared = async () => (await api("/api/v1/selection")).signal;
  held = [];
  await strip("gtr").locator(".sfoot").click();
  await until("gtr shared", async () => (await shared()) === "gtr");
  await strip("vox").locator(".sfoot").click();
  await until("vox shared", async () => (await shared()) === "vox");
  const picks = held.filter((m) => JSON.parse(m).type === "selection");
  if (picks.length < 1) await until("the first event", async () => held.some((m) => JSON.parse(m).type === "selection"));
  forward(held.find((m) => JSON.parse(m).type === "selection"));
  await page.waitForTimeout(100);
  if (!(await page.locator('[data-signal="vox"].selected').count())) throw new Error("the event of an older pick undid the newer one");
  release();
  await page.waitForTimeout(300);
  if (!(await page.locator('[data-signal="vox"].selected').count())) throw new Error("vox is not selected at the end");
  await api("/api/v1/selection", { method: "PUT", headers: { "content-type": "application/json" }, body: '{"signal": "gtr"}' });
  await page.locator('[data-signal="gtr"].selected').waitFor({ timeout: 3000 });
  pass("a pick stays when the event of the one before arrives late; a desk's pick is followed");

  // A slow link: every change is late by the same time.
  let delay = 0;
  await page.route("**/api/v1/**", async (r) => {
    if (r.request().method() !== "GET") await page.waitForTimeout(delay);
    await r.continue();
  });
  const send = (path, method, body) => api(path, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const mode = (m) => send("/api/v1/control-room", "PATCH", { solo: { mode: m } });
  await page.goto(`${base}/#console`);
  await page.locator("header .pill", { hasText: /^live$/ }).waitFor();
  const press = (id) => strip(id).getByRole("button", { name: /^PFL / }).evaluate((e) => e.click());
  const shown = () => page.locator('[data-signal] button[aria-label^="PFL "][aria-pressed="true"]').evaluateAll((e) => e.map((x) => x.closest("[data-signal]").dataset.signal).sort().join());
  const settled = async (what, want) => {
    await page.waitForTimeout(6 * delay + 700);
    const has = Object.keys(await api("/api/v1/solo")).sort().join();
    if (has !== want || (await shown()) !== want) throw new Error(`${what}, link ${delay} ms: the mixer has "${has}", shown is "${await shown()}", not "${want}"`);
  };
  const clearAtOnce = async () => {
    await page.evaluate(() => (location.hash = "control-room"));
    await page.getByRole("button", { name: "Clear solos" }).evaluate((e) => e.click());
    await page.evaluate(() => (location.hash = "console"));
    await strip("vox").waitFor();
  };
  // Only one strip selected: the solos are not linked.
  await strip("vox").locator(".sfoot").click();

  await mode("interlock");
  await until("interlock shown", async () => (await api("/api/v1/mix")).control_room.solo.mode === "interlock");
  await page.waitForTimeout(300);
  for (delay of [20, 60, 150]) {
    for (const id of ["vox", "gtr", "main"]) await press(id);
    await settled("interlock, three PFL at once", "main");
    await press("main");
    await settled("interlock, the last one off", "");
  }
  pass("interlock: of three PFL pressed at once only the last one stays");

  delay = 0;
  await mode("additive");
  await page.waitForTimeout(300);
  for (delay of [20, 60, 150]) {
    await press("vox");
    await press("gtr");
    await clearAtOnce();
    await settled("PFL twice, then Clear solos", "");
    await press("vox");
    await clearAtOnce();
    await press("gtr");
    await settled("Clear solos, then a PFL", "gtr");
    await press("gtr");
    await settled("off", "");
  }
  pass("Clear solos ends the PFLs pressed just before it, not the one after it");

  // Two linked faders in motion keep a request on its way all the time.
  delay = 60;
  await strip("vox").locator(".sfoot").click();
  await strip("gtr").locator(".sfoot").click({ modifiers: ["Control"] });
  let moves = 0;
  page.on("request", (r) => r.url().endsWith("/api/v1/signals") && r.postData()?.includes("fader_db") && moves++);
  await page.evaluate(() => {
    let n = 0;
    window.motion = setInterval(() => document.querySelector('[data-signal="vox"] .vtrack')?.dispatchEvent(new KeyboardEvent("keydown", { key: n++ % 20 < 10 ? "ArrowUp" : "ArrowDown", bubbles: true })), 15);
  });
  await until("the faders move", async () => moves > 5);
  await press("main");
  await settled("linked faders in motion, PFL", "main");
  await send("/api/v1/solo", "DELETE");
  await settled("linked faders in motion, another client ends the PFL", "");
  for (let i = 0; i < 3; i++) await press("main");
  await settled("linked faders in motion, PFL three times", "main");
  await press("aux");
  await clearAtOnce();
  await settled("linked faders in motion, Clear solos", "");
  const before = moves;
  await until("the faders still move", async () => moves > before + 3);
  await page.evaluate(() => clearInterval(window.motion));
  await page.unrouteAll({ behavior: "ignoreErrors" });
  pass("linked faders in motion: PFL, another client's change and Clear solos are right");
} finally {
  await browser.close();
}
