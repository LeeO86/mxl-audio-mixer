// Pushes that were overtaken by this browser's own clicks (tests/integration/ui.sh, strips vox and gtr).
// The test holds the events WebSocket back, so that pushes from before a click arrive after it, as on a
// busy machine: PFL pressed twice is on and off, and a pick is not undone by the event of the one before.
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
} finally {
  await browser.close();
}
