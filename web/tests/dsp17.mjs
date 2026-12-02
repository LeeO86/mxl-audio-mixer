// Browser check of the 1.7.0 processing items (C1–C8) against a running mixer (tests/integration/ui.sh
// sets up the show with the tone on input 1): the automixer block's assignment and gain reduction (C1), a
// unit dragged past the fader in the flow (C2), a direct out's narrower layout and its down-mix preset
// (C3), a unit on a direct out's own path (C4), a direct out before the trim and at the end (C5), a send
// and the meter as taps (C6, C7) and the down-mix presets in Settings (C8). Every action goes through the
// UI and is checked on the API. Screenshots go to <out dir>/dsp17-*.png.
//
// node web/tests/dsp17.mjs <http base> <out dir>
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";

const [base, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const executablePath = process.env.CHROME || "/usr/bin/google-chrome";
const api = async (path, init) => {
  const r = await fetch(base + path, init);
  if (!r.ok) throw new Error(`${path}: HTTP ${r.status} ${await r.text()}`);
  return r.status === 204 ? null : r.json();
};
const send = (method, path, body) => api(path, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
async function until(what, fn, ms = 5000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e.message;
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out: ${what} (last: ${JSON.stringify(last)})`);
}
const pass = (what) => console.log(`[dsp17.mjs] PASS: ${what}`);
const strip = async (id) => api(`/api/v1/strips/${id}`);
const node = async (id, n) => (await strip(id)).chain.find((x) => x.id === n);
const types = async (id) => (await strip(id)).chain.map((n) => n.type).join();

await send("POST", "/api/v1/strips", { id: "qx", name: "Qx", format: "5.1", patch: [{ input: 1, channel: 1 }, { input: 1, channel: 2 }, null, null, null, null] });
await send("POST", "/api/v1/buses", { id: "qmain", name: "QMain", format: "stereo" });
await send("PUT", "/api/v1/sends/qx/qmain", {});
await send("POST", "/api/v1/automixes", { id: "am17", name: "AM17", members: [{ signal: "qx" }] });
const settings = await api("/api/v1/mix/settings");
await send("PATCH", "/api/v1/mix/settings", { downmixes: [...settings.downmixes, { id: "p17", name: "P17" }] });

const browser = await chromium.launch({ executablePath, args: ["--no-sandbox"] });
try {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 1100 }, colorScheme: "dark" });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`${base}/#processing`);
  await page.locator("header .pill", { hasText: /^live$/ }).waitFor();
  await page.getByLabel("Signal", { exact: true }).selectOption("qx");
  const flow = page.locator("[data-flow-view]");

  // C1: the automixer block: out of the automix and back in its own select; its gain reduction shown.
  await page.locator(".palette .pchip", { hasText: /^Automixer/ }).click();
  await until("an automixer node", async () => (await types("qx")) === "auto");
  const auto = page.locator('.nodecard:has(code:text-is("auto-1"))');
  await auto.getByLabel("Automixer assignment").selectOption("");
  await until("qx out of AM17", async () => (await api("/api/v1/automixes/am17")).members.length === 0);
  await auto.getByLabel("Automixer assignment").selectOption("am17");
  await until("qx in AM17 again", async () => (await api("/api/v1/automixes/am17")).members.some((m) => m.signal === "qx"));
  await until("the gain reduction shown", async () => /dB$/.test((await auto.locator("[data-auto-reduction]").textContent()).trim()));
  await auto.screenshot({ path: `${out}/dsp17-C1-auto.png` });
  pass(`C1: the automixer block assigns Qx to AM17 (and none), reduction "${(await auto.locator("[data-auto-reduction]").textContent()).trim()}"`);

  // C2: an EQ dragged in the flow past the (virtual) fader: a fader node is made, the EQ runs after it.
  await page.locator(".palette .pchip", { hasText: /^EQ/ }).click();
  await until("an EQ", async () => (await types("qx")) === "auto,eq");
  await flow.scrollIntoViewIfNeeded();
  await flow.locator('[data-flow-node="eq-1"]').dragTo(flow.locator('[data-gap="fader"]'));
  await until("the EQ after the fader", async () => (await types("qx")) === "auto,fader,eq");
  await flow.screenshot({ path: `${out}/dsp17-C2-past-fader.png` });
  pass("C2: the EQ dragged past the fader in the flow (fader node made)");

  // C3: a direct out (after the fader); its layout only the strip's or narrower; stereo with preset P17.
  await page.locator(".palette .pchip", { hasText: /^Direct out/ }).click();
  await until("a direct out", async () => (await types("qx")) === "auto,fader,eq,direct-out");
  const dout = page.locator('.nodecard:has(code:text-is("out"))');
  const layouts = await dout.getByLabel("Direct out layout").locator("option").evaluateAll((o) => o.map((x) => x.value));
  if (layouts.some((f) => ["7.1", "5.1.4", "7.1.4"].includes(f))) throw new Error(`wider layouts offered: ${layouts}`);
  await dout.getByLabel("Direct out layout").selectOption("stereo");
  await until("stereo", async () => (await node("qx", "out")).format === "stereo");
  await dout.getByLabel("Direct out down-mix preset").selectOption("p17");
  await until("preset P17", async () => (await node("qx", "out")).downmix_set === "p17");
  await dout.locator(".flownode").screenshot({ path: `${out}/dsp17-C3-direct-out.png` });
  const wide = await fetch(`${base}/api/v1/strips/qx/chain/out`, { method: "PATCH", headers: { "content-type": "application/json" }, body: JSON.stringify({ format: "7.1" }) });
  if (wide.status !== 400) throw new Error(`a 7.1 direct out on a 5.1 strip answered ${wide.status}`);
  pass(`C3: layouts ${layouts.filter(Boolean).join(", ")} (none wider), stereo with preset P17; 7.1 refused`);

  // C4: the direct out is a tap with its own row: a limiter added on its path, the EQ dragged into the path
  // and back into the flow.
  const row = flow.locator('[data-dout="out"]');
  await row.waitFor();
  await row.getByLabel("Add a unit on the path of out").selectOption("limiter");
  const lim = await until("a limiter on the path", async () => (await strip("qx")).chain.find((n) => n.type === "limiter" && n.branch === "out"));
  await flow.locator('[data-flow-node="eq-1"]').dragTo(flow.locator('[data-path-gap="out:0"]'));
  await until("the EQ on the path", async () => (await node("qx", "eq-1")).branch === "out");
  const order = (await strip("qx")).chain.filter((n) => n.branch === "out").map((n) => n.id);
  if (order.join() !== `eq-1,${lim.id}`) throw new Error(`the path is ${order}`);
  await page.locator('.nodecard:has(code:text-is("eq-1")) [data-on-path]').waitFor();
  await flow.screenshot({ path: `${out}/dsp17-C4-path.png` });
  const outputs = await api("/api/v1/outputs");
  if (!outputs.some((o) => o.signal === "qx")) throw new Error("the direct out is not published");
  pass(`C4: the direct out's own path: ${order.join(" → ")} (the flow keeps auto, fader)`);

  // C5: the direct out before the trim, then at the very end again.
  await row.dragTo(flow.locator('[data-gap="in"]'), { sourcePosition: { x: 8, y: 8 } });
  await until("before the trim", async () => (await node("qx", "out")).pre_trim === true);
  await page.locator('.nodecard:has(code:text-is("out")) .state-tag', { hasText: "before the trim" }).waitFor();
  await flow.screenshot({ path: `${out}/dsp17-C5-pre-trim.png` });
  const end = (await strip("qx")).chain.length;
  await flow.locator('[data-dout="out"]').dragTo(flow.locator(`[data-gap="${end}"]`), { sourcePosition: { x: 8, y: 8 } });
  await until("at the end, after the trim", async () => {
    const c = (await strip("qx")).chain.filter((n) => !n.branch);
    return c[c.length - 1].id === "out" && !c[c.length - 1].pre_trim;
  });
  // The EQ back into the flow (before the fader).
  await flow.locator('[data-flow-node="eq-1"]').dragTo(flow.locator('[data-gap="1"]'));
  await until("the EQ in the flow again", async () => !(await node("qx", "eq-1")).branch);
  pass("C5: the direct out before the trim, then at the end after the fader; the EQ back in the flow");

  // C6: the send is a tap: dragged to right before the fader (pre-fader).
  const sendTap = flow.locator('.tap.send[data-endpoint="send:qmain"]');
  await sendTap.waitFor();
  const fader = (await strip("qx")).chain.findIndex((n) => n.type === "fader");
  await sendTap.dragTo(flow.locator(`[data-gap="${fader}"]`));
  await until("the send pre-fader", async () => (await api("/api/v1/sends/qx/qmain")).tap === "pre-fader");
  await flow.screenshot({ path: `${out}/dsp17-C6-send-tap.png` });
  pass("C6: the send shown as a tap and moved to pre-fader");

  // C7: the meter tap: dragged before the trim, then back to its default point.
  const meter = flow.locator('[data-endpoint="meter"]');
  await meter.dragTo(flow.locator('[data-gap="in"]'));
  await until("the meter reads the input", async () => (await strip("qx")).meter_tap === "input");
  await flow.screenshot({ path: `${out}/dsp17-C7-meter-tap.png` });
  await meter.getByLabel("Meter at its default point").click();
  await until("the meter at its default point", async () => (await strip("qx")).meter_tap === undefined);
  pass("C7: the meter tap set before the trim, then back to after the fader");

  // C8: the presets in Settings: named, one default (radio), no parametric levels, no rules or normalise.
  await page.goto(`${base}/#settings`);
  const table = page.locator(".downmixsets table.sets");
  await table.waitFor();
  for (const gone of ["Starts from", "Normalise", "+ Surrounds to sides", "The mix's down-mix"]) if (await page.getByText(gone, { exact: true }).count()) throw new Error(`${gone} is still there`);
  if (await page.getByLabel("Down-mix: centre value").count()) throw new Error("the parametric down-mix is still there");
  const names = await table.locator("tbody input:not([type])").evaluateAll((i) => i.map((x) => x.value));
  if (names.some((n) => n.endsWith(".json"))) throw new Error(`a preset named after a file: ${names}`);
  await page.getByLabel("P17 is the default").check();
  await until("P17 is the default", async () => (await api("/api/v1/mix/settings")).downmix_set === "p17");
  await page.locator(".downmixsets").screenshot({ path: `${out}/dsp17-C8-presets.png` });
  await page.getByLabel("Reference is the default").check();
  await until("the reference is the default", async () => (await api("/api/v1/mix/settings")).downmix_set === "reference");
  pass(`C8: presets ${names.join(", ")}, P17 made the default and back`);

  if (errors.length) throw new Error(`page errors: ${errors.join("; ")}`);
} finally {
  await browser.close();
  for (const p of ["/api/v1/strips/qx", "/api/v1/buses/qmain", "/api/v1/automixes/am17"]) await api(p, { method: "DELETE" }).catch(() => {});
  const s = await api("/api/v1/mix/settings").catch(() => null);
  if (s) await send("PATCH", "/api/v1/mix/settings", { downmixes: s.downmixes.filter((d) => d.id !== "p17") }).catch(() => {});
}
