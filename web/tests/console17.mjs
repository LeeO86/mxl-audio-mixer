// Browser check of the console's 1.7.0 items A1–A16 against a running mixer (tests/integration/ui.sh): the
// menu beside its ⋮ button, the strips' rows in line, the pan or the surround button, the dotted grip, the
// tick dialogs (Send to BUS, Receive from, Assign VCA, Assign mute group, a VCA's channels, Copy settings),
// Add auto-mix at once, no toolbar buttons for VCAs and MIDI, the selection beside the view, the input's
// NMOS name. Every action through the UI, checked on the API. Screenshots go to <out dir> (amx17-A<n>-*.png).
//
// node web/tests/console17.mjs <http base> <out dir>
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
const send = (method, path, body) => api(path, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body ?? {}) });
const del = (path) => fetch(base + path, { method: "DELETE" });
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
const pass = (what) => console.log(`[console17.mjs] PASS: ${what}`);
const hasSend = async (from, to) => (await api("/api/v1/sends")).some((x) => x.from === from && x.to === to);

const browser = await chromium.launch({ executablePath, args: ["--no-sandbox"] });
const made = { strips: ["a17-m", "a17-st", "a17-51", "a17-x"], buses: ["a17-main", "a17-sur", "a17-aux"], vcas: [], groups: [], automixes: [] };
const p = (n) => Array.from({ length: n }, (_, c) => ({ input: 1, channel: c + 1 }));
try {
  await send("POST", "/api/v1/buses", { id: "a17-main", name: "Main17", format: "stereo" });
  await send("POST", "/api/v1/buses", { id: "a17-sur", name: "Sur17", format: "5.1" });
  await send("POST", "/api/v1/buses", { id: "a17-aux", name: "Aux17", format: "mono" });
  await send("POST", "/api/v1/strips", { id: "a17-m", name: "Mic17", format: "mono", patch: p(1) });
  await send("POST", "/api/v1/strips", { id: "a17-st", name: "St17", format: "stereo", patch: p(2) });
  await send("POST", "/api/v1/strips", { id: "a17-51", name: "Bed17", format: "5.1", patch: p(6) });
  await send("POST", "/api/v1/strips", { id: "a17-x", name: "X17", format: "mono", patch: p(1) });
  await send("PUT", "/api/v1/sends/a17-m/a17-main");
  await send("PUT", "/api/v1/sends/a17-51/a17-sur");
  await send("POST", "/api/v1/vcas", { id: "a17-vca", name: "V17", members: ["a17-st"] });
  made.vcas.push("a17-vca");

  const ctx = await browser.newContext({ viewport: { width: 1900, height: 1000 }, colorScheme: "dark" });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`${base}/#console`);
  await page.locator("header .pill", { hasText: /^live$/ }).waitFor();
  const strip = (id) => page.locator(`[data-signal="${id}"]`);
  await strip("a17-51").waitFor();
  await page.locator('[data-vca="a17-vca"]').waitFor();
  const menu = async (id, item) => {
    await strip(id).getByRole("button", { name: /menu$/ }).click();
    if (item) await page.getByRole("menuitem", { name: item, exact: true }).click();
  };

  // A3, A4: every strip, bus and VCA has its fader, PFL/AFL and Mute/Sel at the same height; a strip
  // shows the pan or the surround button, never both.
  const rows = await page.evaluate(() =>
    [...document.querySelectorAll(".console .strip:not(.placeholder)")]
      .filter((s) => !s.closest(".remotedesk"))
      .map((s) => {
        const y = (sel) => {
          const e = s.querySelector(sel);
          if (!e) return null;
          const b = e.getBoundingClientRect();
          return `${Math.round(b.top)}/${Math.round(b.height)}`;
        };
        return { id: s.dataset.signal || s.dataset.vca, fader: y(".vtrack"), mute: y(".btn.mute"), solo: y(".solo .btn"), unfolded: s.classList.contains("unfolded") };
      })
      .filter((r) => !r.unfolded),
  );
  for (const k of ["fader", "mute", "solo"]) {
    const set = new Set(rows.map((r) => r[k]));
    if (set.size !== 1) throw new Error(`${k} not in line: ${JSON.stringify(rows.map((r) => [r.id, r[k]]))}`);
  }
  const both = await page.locator(".strippan").evaluateAll((els) => els.filter((e) => e.querySelector(".surbtn") && e.querySelector(".minipot")).length);
  if (both) throw new Error(`${both} strips show the pan and the surround button`);
  if (!(await strip("a17-51").locator(".surbtn").count()) || (await strip("a17-51").locator(".strippan .minipot").count())) throw new Error("Bed17: not the surround button alone");
  if (!(await strip("a17-m").locator(".strippan .minipot").count())) throw new Error("Mic17: no pan");
  await page.screenshot({ path: `${out}/amx17-A3-rows.png` });
  pass(`A3, A4: ${rows.length} strips, buses and VCAs with faders, PFL/AFL and Mute in line; the pan or the surround button`);

  // A2: no auto-mix mark beside the gear.
  if (await page.locator(".ammark").count()) throw new Error("an auto-mix mark");
  pass("A2: no auto-mix mark beside the gear");

  // A5: the grip is a field of dots, not a dashed bar.
  const grip = await page.locator('[data-slot="a17-m"] .grip').evaluate((el) => ({ bar: getComputedStyle(el).backgroundImage, dots: getComputedStyle(el, "::before").backgroundImage }));
  if (grip.bar.includes("repeating-linear") || !grip.dots.includes("radial-gradient")) throw new Error(`grip ${JSON.stringify(grip)}`);
  await page.locator('[data-slot="a17-m"]').screenshot({ path: `${out}/amx17-A5-grip.png` });
  pass("A5: the grip is dotted");

  // A1: the menu opens beside its ⋮ button: on its left where there is room, else on its right; inside
  // the window. A9: no Processing item. A13: MIDI devices in it.
  const btnBox = async (id) => strip(id).getByRole("button", { name: /menu$/ }).boundingBox();
  await menu("a17-sur");
  let mb = await page.locator("[data-popmenu]").boundingBox();
  let bb = await btnBox("a17-sur");
  if (!(mb.x + mb.width <= bb.x + 1 && Math.abs(mb.y - bb.y) < 2)) throw new Error(`bus menu at ${JSON.stringify(mb)}, button ${JSON.stringify(bb)}`);
  if (await page.locator("[data-popmenu]").getByRole("menuitem", { name: "Processing…" }).count()) throw new Error("a Processing item");
  if (await page.locator(".modal-back").count()) throw new Error("the menu is a dialog");
  await page.screenshot({ path: `${out}/amx17-A1-menu-left.png` });
  await page.keyboard.press("Escape");
  await page.locator("[data-popmenu]").waitFor({ state: "detached" });
  const firstId = await page.locator(".strips [data-signal]").first().getAttribute("data-signal");
  await menu(firstId);
  mb = await page.locator("[data-popmenu]").boundingBox();
  bb = await btnBox(firstId);
  if (!(mb.x >= bb.x + bb.width - 1 && mb.x >= 0 && mb.x + mb.width <= 1900)) throw new Error(`first strip's menu at ${JSON.stringify(mb)}, button ${JSON.stringify(bb)}`);
  await page.screenshot({ path: `${out}/amx17-A1-menu-right.png`, clip: { x: 0, y: 0, width: 700, height: 700 } });
  await page.keyboard.press("Escape");
  // A short window: the menu moves up to stay inside it.
  await page.setViewportSize({ width: 1900, height: 520 });
  await menu("a17-x");
  mb = await page.locator("[data-popmenu]").boundingBox();
  const scrollH = await page.locator("[data-popmenu]").evaluate((el) => el.clientHeight);
  if (mb.y < 0 || mb.y + mb.height > 520 + 1 || scrollH > 520) throw new Error(`menu outside a 520 px window: ${JSON.stringify(mb)}`);
  await page.getByRole("menuitem", { name: "MIDI devices…" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Connect MIDI" }).waitFor();
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 1900, height: 1000 });
  pass("A1, A9, A13: the menu beside its ⋮ (left, or right at the left edge, inside a short window), no Processing item; MIDI devices from it");

  // A10, A13: no toolbar buttons for VCAs and groups or MIDI.
  for (const name of ["VCAs & groups", "MIDI"]) if (await page.getByRole("button", { name, exact: true }).count()) throw new Error(`a ${name} button`);
  pass("A10, A13: no VCAs & groups or MIDI button");

  // A6: Send to BUS: Main17 ticked (routed); untick it and tick Aux17 and Sur17, OK.
  await menu("a17-m", "Send to BUS…");
  const st = page.getByRole("dialog", { name: "Send to", exact: true });
  if (!(await st.locator('[data-pick="a17-main"] input').isChecked())) throw new Error("Main17 not ticked");
  if (await st.locator("p.note").count()) throw new Error("an explanation in the dialog");
  await st.locator('[data-pick="a17-main"] input').uncheck();
  await st.locator('[data-pick="a17-aux"] input').check();
  await st.locator('[data-pick="a17-sur"] input').check();
  await st.screenshot({ path: `${out}/amx17-A6-send-to.png` });
  await st.getByRole("button", { name: "OK" }).click();
  await until("Mic17 → Aux17 and Sur17, not Main17", async () => (await hasSend("a17-m", "a17-aux")) && (await hasSend("a17-m", "a17-sur")) && !(await hasSend("a17-m", "a17-main")));
  pass("A6: Send to BUS: the routed bus ticked; unticked removed, two ticked added with one OK");

  // A7: Receive from on a bus: X17 ticked in, Mic17 (routed) unticked.
  await menu("a17-aux", "Receive from…");
  const rf = page.getByRole("dialog", { name: "Receive from" });
  if (!(await rf.locator('[data-pick="a17-m"] input').isChecked())) throw new Error("Mic17 not ticked");
  await rf.locator('[data-pick="a17-m"] input').uncheck();
  await rf.locator('[data-pick="a17-x"] input').check();
  await rf.screenshot({ path: `${out}/amx17-A7-receive-from.png` });
  await rf.getByRole("button", { name: "OK" }).click();
  await until("X17 → Aux17, Mic17 not", async () => (await hasSend("a17-x", "a17-aux")) && !(await hasSend("a17-m", "a17-aux")));
  pass("A7: Receive from on a bus: the routed source ticked; one added, one removed");

  // A8: Add auto-mix makes one with the strip at once (no overview).
  const amBefore = (await api("/api/v1/automixes")).map((a) => a.id);
  await menu("a17-x", "Auto-mix…");
  await page.screenshot({ path: `${out}/amx17-A8-automix.png` });
  await page.getByRole("button", { name: "Add auto-mix" }).click();
  const am = await until("a new auto-mix with X17", async () => (await api("/api/v1/automixes")).find((a) => !amBefore.includes(a.id) && a.members.some((m) => m.signal === "a17-x")));
  made.automixes.push(am.id);
  if (await page.getByRole("dialog", { name: "Auto-mixes (gain sharing)" }).count()) throw new Error("the overview opened");
  pass(`A8: Add auto-mix makes ${am.id} with X17 at once`);

  // A10: Assign VCA: V17 ticked for Mic17; a new VCA with it.
  await menu("a17-m", "Assign VCA…");
  let d = page.getByRole("dialog", { name: "Assign VCA" });
  await d.locator('[data-pick="a17-vca"] input').check();
  await d.getByRole("button", { name: "OK" }).click();
  await until("Mic17 in V17", async () => (await api("/api/v1/vcas/a17-vca")).members.includes("a17-m"));
  const vBefore = (await api("/api/v1/vcas")).map((v) => v.id);
  await menu("a17-m", "Assign VCA…");
  d = page.getByRole("dialog", { name: "Assign VCA" });
  if (!(await d.locator('[data-pick="a17-vca"] input').isChecked())) throw new Error("V17 not ticked");
  await d.getByLabel("New VCA name").fill("Talk17");
  await d.screenshot({ path: `${out}/amx17-A10-assign-vca.png` });
  await d.getByRole("button", { name: "New VCA" }).click();
  const nv = await until("VCA Talk17 with Mic17", async () => (await api("/api/v1/vcas")).find((v) => !vBefore.includes(v.id) && v.name === "Talk17" && v.members.join() === "a17-m"));
  made.vcas.push(nv.id);
  pass(`A10: Assign VCA ticks Mic17 into V17; New VCA makes ${nv.id} with it`);

  // A11: Assign mute group: a new group with Mic17, then out again.
  const gBefore = (await api("/api/v1/mute-groups")).map((g) => g.id);
  await menu("a17-m", "Assign mute group…");
  d = page.getByRole("dialog", { name: "Assign mute group" });
  await d.getByLabel("New mute group name").fill("Mute17");
  await d.getByRole("button", { name: "New group" }).click();
  const ng = await until("group Mute17 with Mic17", async () => (await api("/api/v1/mute-groups")).find((g) => !gBefore.includes(g.id) && g.members.join() === "a17-m"));
  made.groups.push(ng.id);
  await menu("a17-m", "Assign mute group…");
  d = page.getByRole("dialog", { name: "Assign mute group" });
  await d.locator(`[data-pick="${ng.id}"] input`).uncheck();
  await d.screenshot({ path: `${out}/amx17-A11-assign-group.png` });
  await d.getByRole("button", { name: "OK" }).click();
  await until("Mic17 out of Mute17", async () => (await api(`/api/v1/mute-groups/${ng.id}`)).members.length === 0);
  pass(`A11: Assign mute group: New group makes ${ng.id} with Mic17; unticked takes it out`);

  // A12: the VCA's menu assigns channels.
  await page.locator('[data-vca="a17-vca"]').getByRole("button", { name: "V17 menu" }).click();
  await page.locator("[data-vca-menu]").getByRole("menuitem", { name: "Assign channels…" }).click();
  d = page.getByRole("dialog", { name: "Assign channels to V17" });
  await d.locator('[data-pick="a17-x"] input').check();
  await d.locator('[data-pick="a17-st"] input').uncheck();
  await d.screenshot({ path: `${out}/amx17-A12-vca-channels.png` });
  await d.getByRole("button", { name: "OK" }).click();
  await until("V17: Mic17 and X17", async () => (await api("/api/v1/vcas/a17-vca")).members.sort().join() === "a17-m,a17-x");
  pass("A12: a VCA's menu assigns channels (one in, one out)");

  // A15: Copy settings: tick two, OK; then "To selected" from a source outside the selection.
  await send("PATCH", "/api/v1/strips/a17-m", { trim_db: 7 });
  await menu("a17-m", "Copy settings…");
  d = page.getByRole("dialog", { name: "Copy settings of Mic17" });
  await d.locator('[data-pick="a17-x"] input').check();
  await d.locator('[data-pick="a17-st"] input').check();
  for (const b of ["OK", "Cancel"]) await d.getByRole("button", { name: b, exact: true }).waitFor();
  await d.screenshot({ path: `${out}/amx17-A15-copy.png` });
  await d.getByRole("button", { name: "OK" }).click();
  await until("trim 7 on X17 and St17", async () => (await api("/api/v1/strips/a17-x")).trim_db === 7 && (await api("/api/v1/strips/a17-st")).trim_db === 7);
  // Select X17 and Bed17; copy from Mic17 (not selected) to them.
  await send("PATCH", "/api/v1/strips/a17-m", { trim_db: -3 });
  await strip("a17-x").locator(".sfoot").click();
  await strip("a17-51").locator(".sfoot").click({ modifiers: ["Control"] });
  // A14: the selection beside the view, plain to see.
  const sel = page.locator("nav #tabtools [data-selection]", { hasText: "2 selected" });
  await sel.waitFor();
  const selBox = await sel.boundingBox();
  const viewBox = await page.locator("nav #tabtools").getByRole("group", { name: "Console view" }).boundingBox();
  if (!(selBox.x + selBox.width <= viewBox.x)) throw new Error(`selection at ${JSON.stringify(selBox)}, view at ${JSON.stringify(viewBox)}`);
  const selBg = await sel.evaluate((el) => getComputedStyle(el).backgroundColor);
  if (!selBg || selBg === "rgba(0, 0, 0, 0)") throw new Error("the selection has no background");
  await page.screenshot({ path: `${out}/amx17-A14-selection.png`, clip: { x: 900, y: 0, width: 1000, height: 120 } });
  pass("A14: n selected and Clear left of the view, on a coloured background");
  await menu("a17-m", "Copy settings…");
  d = page.getByRole("dialog", { name: "Copy settings of Mic17" });
  await d.getByRole("button", { name: "To selected (2)" }).click();
  await until("trim −3 on X17 and Bed17", async () => (await api("/api/v1/strips/a17-x")).trim_db === -3 && (await api("/api/v1/strips/a17-51")).trim_db === -3);
  if ((await api("/api/v1/strips/a17-st")).trim_db !== 7) throw new Error("St17 (not selected) changed");
  await page.locator("nav #tabtools [data-selection]").getByRole("button", { name: "Clear" }).click();
  pass("A15: Copy settings to two ticked strips (OK), and To selected from a source outside the selection");

  // A16: the input shows its NMOS name, as the graph does.
  const i1 = (await api("/api/v1/status")).inputs.find((i) => i.input === 1);
  const name = i1.label && i1.label !== "Input 1" ? i1.label : i1.connected_label || "Input 1";
  const opt = await strip("a17-m").getByLabel("Mic17 input", { exact: true }).evaluate((el) => [...el.options].find((o) => o.value === "1:1")?.text);
  if (opt !== `${name}·1`) throw new Error(`input 1 channel 1 shown as "${opt}", want "${name}·1"`);
  const wide = await strip("a17-st").getByLabel("St17 input", { exact: true }).textContent();
  if (!wide.includes(`${name}·1`)) throw new Error(`the stereo strip's input button: "${wide}"`);
  await strip("a17-m").screenshot({ path: `${out}/amx17-A16-input.png` });
  pass(`A16: inputs named as in the graph ("${opt}")`);

  if (errors.length) throw new Error(`page errors: ${errors.join("; ")}`);
  await ctx.close();
} finally {
  await browser.close();
  for (const id of made.automixes) await del(`/api/v1/automixes/${id}`);
  for (const id of made.groups) await del(`/api/v1/mute-groups/${id}`);
  for (const id of made.vcas) await del(`/api/v1/vcas/${id}`);
  for (const id of made.strips) await del(`/api/v1/strips/${id}`);
  for (const id of made.buses) await del(`/api/v1/buses/${id}`);
}
