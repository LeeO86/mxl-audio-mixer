// Browser check of 1.7.0 B1–B5 against a running mixer (tests/integration/ui.sh): input sets A/B on a strip
// (the dialog, the strip's A/B button, the graph view, the logic's set-input; a switch keeps the plan), the
// surround panner's free position (spread), its height slider and "LFE only". B1 (link across inputs) is
// checked without a browser (web/tests/patch17.mjs). Screenshots go to <out dir>.
//
// node web/tests/inputs17.mjs <http base> <out dir>
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";

const [base, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const executablePath = process.env.CHROME || "/usr/bin/google-chrome";
const send = async (method, path, body) => {
  const r = await fetch(base + path, { method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await r.text();
  if (r.status >= 400) throw new Error(`${method} ${path}: HTTP ${r.status} ${text}`);
  return text ? JSON.parse(text) : null;
};
const api = (path) => send("GET", path);
async function until(what, fn, ms = 5000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    last = await fn().catch((e) => e.message);
    if (last) return last;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out: ${what} (last: ${JSON.stringify(last)})`);
}
const pass = (what) => console.log(`[inputs17.mjs] PASS: ${what}`);
const strip = () => api("/api/v1/strips/ab17");
const swaps = async () => (await api("/api/v1/status")).dsp.plan_swaps;

await send("POST", "/api/v1/strips", { id: "ab17", name: "AB17", format: "stereo", patch: [{ input: 1, channel: 1 }, { input: 1, channel: 2 }] });
await send("POST", "/api/v1/buses", { id: "imm17", name: "Imm17", format: "7.1.4" });
await send("PUT", "/api/v1/sends/ab17/imm17", { tap: "post-pan" });
const browser = await chromium.launch({ executablePath, args: ["--no-sandbox"] });
try {
  const page = await (await browser.newContext({ viewport: { width: 1600, height: 1000 }, colorScheme: "dark" })).newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`${base}/#console`);
  await page.locator("header .pill", { hasText: /^live$/ }).waitFor();
  const card = page.locator('[data-signal="ab17"]');

  // B5: the input dialog adds a B set; B swaps L and R (link off for B).
  await card.getByLabel("AB17 input", { exact: true }).click();
  const d = page.getByRole("dialog", { name: "Input: AB17" });
  await d.getByRole("button", { name: "Add B input set" }).click();
  await until("a B set", async () => (await strip()).patch_b?.length === 2);
  await d.getByLabel("AB17 link channels B").uncheck();
  await d.getByLabel("AB17 channel 1 input B").selectOption("1:2");
  await d.getByLabel("AB17 channel 2 input B").selectOption("1:1");
  await until("B = 1·2, 1·1", async () => {
    const b = (await strip()).patch_b;
    return b[0]?.channel === 2 && b[1]?.channel === 1;
  });
  if ((await strip()).input_set) throw new Error("adding B changed the heard set");
  await d.screenshot({ path: `${out}/amx17-B5-dialog.png` });
  pass("B5: the input dialog adds and patches a B set; A stays heard");

  // The switch only moves values: no plan swap.
  await page.waitForTimeout(300);
  const before = await swaps();
  await d.getByRole("button", { name: "B", exact: true }).click();
  await until("B heard", async () => (await strip()).input_set === "b");
  await page.keyboard.press("Escape");
  await card.locator('[data-input-set="b"]').waitFor();
  await page.waitForTimeout(300);
  if ((await swaps()) !== before) throw new Error(`the A/B switch swapped the plan (${before} → ${await swaps()})`);
  if (!(await api("/api/v1/status")).readiness.engine_running) throw new Error("the DSP stopped");
  await card.screenshot({ path: `${out}/amx17-B5-strip.png` });
  // The strip's A/B button switches back.
  await card.getByLabel("AB17 input set").click();
  await until("A heard", async () => !(await strip()).input_set);
  pass("B5: switching A/B (dialog, strip button) keeps the plan: a crossfade of two gains");

  // The graph view: click the strip for its input sets.
  await page.locator("nav button", { hasText: "Graph" }).click();
  await page.getByRole("button", { name: "Fit" }).click();
  await page.locator('[data-gnode="ab17"]').click();
  const panel = page.locator("[data-strip-inputs]");
  await panel.waitFor();
  await panel.getByLabel("AB17 input B").waitFor();
  await page.locator('.vue-flow__edge[data-id="patchb:ab17:0"]').waitFor({ state: "attached" });
  await panel.getByRole("button", { name: "B", exact: true }).click();
  await until("B heard (graph)", async () => (await strip()).input_set === "b");
  await page.screenshot({ path: `${out}/amx17-B5-graph.png` });
  await panel.getByRole("button", { name: "A", exact: true }).click();
  await until("A heard (graph)", async () => !(await strip()).input_set);
  pass("B5: the graph view draws both sets and switches A/B");

  // The logic: a soft key on set-input.
  await send("PUT", "/api/v1/logic/ab17", {
    name: "AB17",
    enabled: true,
    dry_run: false,
    blocks: [
      { id: "soft", type: "button" },
      { id: "in", type: "set-input", signal: "ab17", x: 200 },
    ],
    wires: [{ from_block: "soft", from_port: "out", to_block: "in", to_port: "in" }],
  });
  await send("PUT", "/api/v1/logic/ab17/buttons/soft", { pressed: true });
  await until("B by the logic", async () => (await strip()).input_set === "b");
  await send("PUT", "/api/v1/logic/ab17/buttons/soft", { pressed: false });
  await until("A by the logic", async () => !(await strip()).input_set);
  await send("DELETE", "/api/v1/logic/ab17");
  pass("B5: the logic's set-input picks A or B");

  // B2–B4: the surround panner into 7.1.4.
  await page.locator("nav button", { hasText: "Console" }).click();
  await card.getByLabel("AB17 surround pan").click();
  const sd = page.getByRole("dialog", { name: "Surround pan: AB17 into 7.1.4" });
  const pad = sd.locator("svg.surroundpad");
  const box = await pad.boundingBox();
  // B3: half way between the centre and the circle on the right: 90°, spread about 50 %.
  await pad.click({ position: { x: box.width * (0.5 + (0.5 * 58) / 160), y: box.height * 0.5 } });
  await until("inside the circle", async () => {
    const p = (await strip()).surround?.[0];
    return p && Math.abs(p.azimuth_deg - 90) <= 2 && Math.abs(p.spread_pct - 50) <= 3;
  });
  if (await sd.getByRole("slider", { name: "Spread" }).count()) throw new Error("a spread control besides the pad");
  // B4: no inner ring; the height is a vertical slider beside the pad.
  if ((await pad.locator("circle.ring").count()) !== 1) throw new Error("an inner ring");
  if ((await pad.locator(".spk.top circle").count()) !== 4) throw new Error("not 4 top speakers");
  await sd.getByRole("slider", { name: "Height" }).fill("30");
  await until("30° up", async () => (await strip()).surround[0].elevation_deg === 30);
  // B2: LFE only.
  await sd.getByLabel("AB17 LFE only").check();
  await until("LFE only", async () => (await strip()).surround[0].lfe_only === true);
  await sd.screenshot({ path: `${out}/amx17-B2-B4-panner.png` });
  await sd.getByLabel("AB17 LFE only").uncheck();
  await until("LFE only off", async () => !(await strip()).surround[0].lfe_only);
  await page.keyboard.press("Escape");
  pass("B2–B4: free position = spread, a height slider (no inner ring), LFE only");

  if (errors.length) throw new Error(`page errors: ${errors.join("; ")}`);
} finally {
  await browser.close();
}
await send("DELETE", "/api/v1/strips/ab17");
await send("DELETE", "/api/v1/buses/imm17");
