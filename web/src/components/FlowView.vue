<script setup>
// The flow view (B4) at the bottom of the processing view: the signal flow of one strip or bus from left to
// right (input, trim, the chain's nodes, fader, pan, out). Since 1.6.0 the fader, the automixer and inserts
// are blocks of the flow (C3–C6); without a fader node the fader stands after the chain, and an automixed
// signal without an automixer node shows it just before the fader (a strip made since 1.7.0: just after it).
// 1.7.0 (C2, C4–C7): everything taken from the flow is a tap, an arrow down from the gap where it is taken
// to a row of its own: the direct outs (each with its own path: units dropped into that row run only for
// it; one in the gap before the trim reads the patched input), the sends (bus outs), the published output,
// keys other nodes take from here (sidechain out) and the meter (C7; where the console's meter reads).
// Drag a block onto a gap to move it, also past the fader (a fader node is made when there is none); drag
// a unit into a direct out's row to put it on that path, back into the flow to take it off; drag a tap
// onto a gap to take it there. Moves of blocks are one change of the chain (PATCH of the signal).
import { computed, ref, watch } from "vue";
import { FLOW_TYPES, NODE_TYPES, tapLabel } from "../nodes.js";
import { api } from "../api.js";
import { act, automixes, autolevels, buses, ducks, flush, isBus, live, patchNode, patchSend, signalOf, signalPath, signals } from "../store.js";

const props = defineProps({ signal: { type: Object, required: true } });

const bus = computed(() => isBus(props.signal.id));
const chain = computed(() => props.signal.chain || []);
const CATEGORY = { eq: "eq", filter: "eq", "dynamic-eq": "eq", delay: "other", oscillator: "other", auto: "other", width: "other", "surround-pan": "other", fader: "other", "direct-out": "other", insert: "other" };
const category = (n) => CATEGORY[n.type] || "dynamics";
const virtualAuto = computed(() => {
  const id = props.signal.id;
  const auto = automixes.value.some((a) => a.members.some((m) => m.signal === id)) || ducks.value.some((d) => d.targets.includes(id)) || autolevels.value.some((l) => l.signal === id);
  return auto && !chain.value.some((n) => n.type === "auto");
});
// A strip made since 1.7.0 has its default auto gain after the fader (`auto_after_fader`).
const autoAfter = computed(() => !bus.value && !!props.signal.auto_after_fader);
// The "pre" gap (between a virtual automixer and the fader) exists only when the auto gain is before the fader.
const autoBefore = computed(() => virtualAuto.value && !autoAfter.value);

// The blocks of the flow (no direct outs, no units on a direct out's path) with their chain index. Gap k
// (0 … M) is before main block k (M: the chain's end); its chain position is where a block dropped there
// goes. A direct out sits in the gap of its chain position (it passes the signal on).
const isMain = (n) => !n.branch && n.type !== "direct-out";
const mains = computed(() => chain.value.map((n, idx) => ({ n, idx })).filter((x) => isMain(x.n)));
const M = computed(() => mains.value.length);
const gapOfPos = (pos) => mains.value.filter((x) => x.idx < pos).length;
const posOfGap = (k) => (k < M.value ? mains.value[k].idx : chain.value.length);
const faderK = computed(() => mains.value.findIndex((x) => x.n.type === "fader"));
function span(cat) {
  const ks = mains.value.map((x, k) => (category(x.n) === cat ? k : -1)).filter((k) => k >= 0);
  return ks.length ? [ks[0], ks[ks.length - 1] + 1] : [0, 0];
}

// Gaps: "in" (before the trim, strips), 0 … M, "pre" (between a virtual automixer and the fader), "fader"
// (after the fader when it follows the chain), "pan" (post-pan, strips).
const gapOf = (tap) => {
  if (typeof tap === "object" && tap?.after) {
    const i = chain.value.findIndex((n) => n.id === tap.after);
    return i < 0 ? 0 : gapOfPos(i + 1);
  }
  const [fe, le] = span("eq");
  const [fd, ld] = span("dynamics");
  const marked = faderK.value >= 0;
  const pre = autoBefore.value ? "pre" : marked ? faderK.value : M.value;
  return { input: "in", "pre-eq": fe, "post-eq": le, "pre-dynamics": fd, "post-dynamics": ld, "pre-fader": pre, "post-fader": marked ? M.value : "fader", "post-pan": "pan" }[tap] ?? "fader";
};
/** The tap that a drop on gap `g` sets (null: none there). */
function tapAt(g) {
  if (g === "in") return "input";
  if (g === "fader") return "post-fader";
  if (g === "pan") return "post-pan";
  if (g === "pre") return "pre-fader";
  if (faderK.value >= 0 && g === M.value) return "post-fader";
  if (!autoBefore.value && g === (faderK.value >= 0 ? faderK.value : M.value)) return "pre-fader";
  if (g > 0) return { after: mains.value[g - 1].n.id };
  if (span("eq")[0] === 0) return "pre-eq";
  if (span("dynamics")[0] === 0) return "pre-dynamics";
  return null;
}
const sameTap = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// The taps of this signal, by gap: direct outs (with their path), sends, a published output (a bus out, or
// a pre-1.6 direct out at the input or post-pan tap), keys, the meter.
const output = computed(() => (live.mix?.outputs || []).find((o) => o.signal === props.signal.id) || null);
const douts = computed(() =>
  chain.value
    .map((n, idx) => ({ n, idx }))
    .filter((x) => x.n.type === "direct-out")
    .map((x) => ({ ...x, gap: x.n.pre_trim ? "in" : gapOfPos(x.idx), path: chain.value.map((b, idx) => ({ n: b, idx })).filter((b) => b.n.branch === x.n.id) })),
);
// The console's meter: its own tap, else after the fader and before the mute (a bus: its output).
const meterDefault = computed(() => (faderK.value < 0 ? "fader" : bus.value ? M.value : faderK.value + 1));
const endpoints = computed(() => {
  const id = props.signal.id;
  const out = [];
  for (const s of live.mix?.sends || []) if (s.from === id) out.push({ kind: "send", key: `send:${s.to}`, label: `${signalOf(s.to)?.name || s.to}`, title: `Send to ${signalOf(s.to)?.name || s.to} (bus out), ${tapLabel(s.tap)}`, tap: s.tap, to: s.to });
  if (output.value) {
    const tap = output.value.tap || "post-fader";
    out.push({ kind: "output", key: "output", label: bus.value ? "Bus out" : "Direct out", title: `Published (MXL flow), ${tapLabel(tap)}`, tap });
  }
  for (const s of signals.value)
    for (const n of s.chain || [])
      if (n.key?.signal === id) out.push({ kind: "key", key: `key:${s.id}:${n.id}`, label: `key → ${s.name}`, title: `Sidechain out: the key of ${s.name} / ${n.id}, ${tapLabel(n.key.tap)}`, tap: n.key.tap, owner: s.id, node: n.id });
  const mt = props.signal.meter_tap;
  out.push({ kind: "meter", key: "meter", label: mt ? "Meter" : "Meter (default)", title: mt ? `The console's meter reads here (${tapLabel(mt)})` : bus.value ? "The console's meter reads the bus's output" : "The console's meter reads after the fader, before the mute", tap: mt, gap: mt ? undefined : meterDefault.value });
  return out;
});
const at = (g) => endpoints.value.filter((e) => (e.gap !== undefined ? e.gap : gapOf(e.tap)) === g);
const doutsAt = (g) => douts.value.filter((d) => d.gap === g);

// The flow, left to right: stages (fixed ones and the blocks) with a gap between each two.
const stages = computed(() => {
  const st = bus.value ? [{ label: "Sum" }] : [{ label: "Input" }, { gap: "in" }, { label: "Trim" }];
  // Without an automixer node the auto gain acts before the fader, on a strip made since 1.7.0 after it.
  const before = autoBefore.value;
  const after = virtualAuto.value && autoAfter.value;
  mains.value.forEach(({ n, idx }, k) => {
    if (before && k === faderK.value) st.push({ gap: k }, { label: "Automixer", virtual: "auto" }, { gap: "pre" }, { node: n, i: idx });
    else if (after && k === faderK.value) st.push({ gap: k }, { node: n, i: idx }, { label: "Automixer", virtual: "auto" });
    else st.push({ gap: k }, { node: n, i: idx });
  });
  st.push({ gap: M.value });
  if (faderK.value < 0) {
    if (before) st.push({ label: "Automixer", virtual: "auto" }, { gap: "pre" });
    st.push({ label: "Fader", virtual: "fader" });
    if (after) st.push({ label: "Automixer", virtual: "auto" });
    st.push({ gap: "fader" });
  }
  if (!bus.value) st.push({ label: "Pan" }, { gap: "pan" });
  st.push({ label: "Out" });
  return st;
});
/** The gap's data-gap: a chain position for the gaps in the chain, else its name. */
const gapAttr = (g) => (typeof g === "number" ? posOfGap(g) : g);

// Dragging (HTML drag and drop): "node:<id>" (a block or a unit on a path), "virt:fader" / "virt:auto",
// "dout:<id>" (a direct out) or "ep:<key>" (a send, output, key or the meter).
const dragging = ref("");
const over = ref(null);
function start(ev, what) {
  dragging.value = what;
  ev.dataTransfer.setData("text/plain", what);
  ev.dataTransfer.effectAllowed = "move";
}
function end() {
  dragging.value = "";
  over.value = null;
}
const dragged = () => (dragging.value.startsWith("node:") ? chain.value.find((n) => n.id === dragging.value.slice(5)) : null);
// Where a drag can go. `g` is a gap of the flow, or { out, j } for gap j of a direct out's path.
function accepts(g) {
  const d = dragging.value;
  if (typeof g === "object" && g) {
    const n = dragged();
    return !!n && !FLOW_TYPES.has(n.type);
  }
  if (d.startsWith("node:")) {
    const n = dragged();
    return typeof g === "number" || (g === "fader" && n?.type !== "fader");
  }
  if (d.startsWith("virt:")) return typeof g === "number";
  if (d.startsWith("dout:")) return typeof g === "number" || g === "in" || g === "fader";
  if (d === "ep:meter") return g !== "pan" && tapAt(g) !== null;
  return d.startsWith("ep:") && tapAt(g) !== null;
}
const key = (g) => (typeof g === "object" && g ? `${g.out}:${g.j}` : String(g));
function enter(ev, g) {
  if (!accepts(g)) return;
  ev.preventDefault();
  ev.stopPropagation();
  over.value = key(g);
}

// The chain with node `id` moved to chain position `pos` (counted before it is taken out), with `changes`.
function moved(id, pos, changes = {}) {
  const c = chain.value.map((n) => ({ ...n }));
  const from = c.findIndex((n) => n.id === id);
  if (from < 0) return null;
  const [n] = c.splice(from, 1);
  for (const [k, v] of Object.entries(changes)) {
    if (v === null || v === false) delete n[k];
    else n[k] = v;
  }
  c.splice(from < pos ? pos - 1 : pos, 0, n);
  return c;
}
const FADER = { id: "fader", type: "fader", bypass: false };
async function putChain(c) {
  if (!c || JSON.stringify(c) === JSON.stringify(chain.value)) return;
  flush();
  await act(() => api.patch(signalPath(props.signal.id), { chain: c }));
}
/** The chain position of gap j of direct out `out`'s path. */
function pathPos(out, j) {
  const d = douts.value.find((x) => x.n.id === out);
  if (!d) return chain.value.length;
  return j < d.path.length ? d.path[j].idx : d.path.length ? d.path[d.path.length - 1].idx + 1 : d.idx + 1;
}
async function drop(ev, g) {
  const what = dragging.value || ev.dataTransfer.getData("text/plain");
  end();
  if (!accepts_(what, g)) return;
  const path = `${signalPath(props.signal.id)}/chain`;
  if (what.startsWith("node:") || what.startsWith("dout:")) {
    const id = what.slice(5);
    const dout = what.startsWith("dout:");
    if (typeof g === "object") return putChain(moved(id, pathPos(g.out, g.j), { branch: g.out }));
    const change = dout ? { pre_trim: g === "in" } : { branch: null };
    if (g === "in") return putChain(moved(id, 0, change));
    if (g === "fader") {
      // After the fader: a fader node first, then the block at the end.
      const c = moved(id, chain.value.length, change);
      return putChain(c && [...c.slice(0, -1), FADER, c[c.length - 1]]);
    }
    return putChain(moved(id, posOfGap(g), change));
  }
  if (what.startsWith("virt:")) {
    flush();
    await act(() => api.post(path, { type: what.slice(5), position: posOfGap(g) }));
    return;
  }
  const e = endpoints.value.find((x) => `ep:${x.key}` === what);
  const tap = tapAt(g);
  if (!e || tap === null || sameTap(e.tap, tap)) return;
  if (e.kind === "send") patchSend(props.signal.id, e.to, { tap });
  else if (e.kind === "key") patchNode(e.owner, e.node, { key: { signal: props.signal.id, tap } });
  else if (e.kind === "meter") await act(() => api.patch(signalPath(props.signal.id), { meter_tap: tap }));
  else if (e.kind === "output") {
    const o = output.value;
    await act(() => api.put(`/api/v1/outputs/${encodeURIComponent(props.signal.id)}`, { tap, format: o.format ?? null, commit_samples: o.commit_samples ?? null }));
  }
}
// accepts() for a drop that arrives without a dragstart in this view (dragging is set by start()).
function accepts_(what, g) {
  const keep = dragging.value;
  dragging.value = what;
  const ok = accepts(g);
  dragging.value = keep;
  return ok;
}
const resetMeter = () => act(() => api.patch(signalPath(props.signal.id), { meter_tap: null }));

// Adding: a send to a bus, the published output (a bus), a direct out (strips; after the fader, as before
// 1.6), or a unit on a direct out's path (at its end).
const adding = ref("");
const free = computed(() => buses.value.filter((b) => b.id !== props.signal.id && !(live.mix?.sends || []).some((s) => s.from === props.signal.id && s.to === b.id)));
async function add(v) {
  adding.value = "";
  const path = `${signalPath(props.signal.id)}/chain`;
  if (v === "direct-out") {
    if (faderK.value < 0 && !(await act(() => api.post(path, { type: "fader" })))) return;
    await act(() => api.post(path, { type: "direct-out" }), `${props.signal.name}: direct out added.`);
  } else if (v === "output") await act(() => api.put(`/api/v1/outputs/${encodeURIComponent(props.signal.id)}`), `${props.signal.name} published.`);
  else if (v) await act(() => api.put(`/api/v1/sends/${encodeURIComponent(props.signal.id)}/${encodeURIComponent(v)}`));
}
const UNITS = Object.entries(NODE_TYPES).filter(([t, n]) => !FLOW_TYPES.has(t) && t !== "surround-pan" && !n.hidden);
async function addOnPath(out, type, el) {
  el.value = "";
  if (!type) return;
  const body = NODE_TYPES[type].make(signals.value.filter((s) => s.id !== props.signal.id).map((s) => s.id));
  flush();
  await act(() => api.post(`${signalPath(props.signal.id)}/chain`, { ...body, branch: out, position: pathPos(out, Infinity) }));
}
watch(() => props.signal.id, end);

// A click on a block shows its tile above.
function reveal(i) {
  document.querySelector(`.nodecard[data-drop="${i}"]`)?.scrollIntoView({ behavior: "smooth", block: "center" });
}
const keyOf = (n) => (n.key ? `${signalOf(n.key.signal)?.name || n.key.signal} · ${tapLabel(n.key.tap)}` : "");
const doutTitle = (d) => `${d.n.id}: ${d.n.pre_trim ? "before the trim" : "taken here"}${d.n.format ? `, ${d.n.format}` : ""}. Drag it onto a gap to take it elsewhere; drop units into its row to process its path only.`;
</script>

<template>
  <div class="panel flowview" data-flow-view>
    <h3>
      Signal flow
      <span class="spacer"></span>
      <select :value="adding" class="addep" aria-label="Add an endpoint" @change="add($event.target.value)">
        <option value="">+ tap…</option>
        <option v-if="bus && !output" value="output">Bus out (publish)</option>
        <option v-if="!bus" value="direct-out">Direct out (after the fader)</option>
        <option v-for="b in free" :key="b.id" :value="b.id">Send to {{ b.name }}</option>
      </select>
    </h3>
    <div class="flow" @dragend="end">
      <template v-for="(s, k) in stages" :key="k">
        <div v-if="s.gap !== undefined" class="gap" :class="{ over: over === key(s.gap), can: dragging && accepts(s.gap) }" :data-gap="gapAttr(s.gap)" @dragenter="enter($event, s.gap)" @dragover="enter($event, s.gap)" @dragleave="over === key(s.gap) && (over = null)" @drop.prevent="drop($event, s.gap)">
          <span class="wire"></span>
          <div v-for="d in doutsAt(s.gap)" :key="d.n.id" class="tap dout" :class="{ bypassed: d.n.bypass }" :data-dout="d.n.id" draggable="true" :title="doutTitle(d)" @dragstart="start($event, `dout:${d.n.id}`)">
            <span class="arrow" aria-hidden="true"></span>
            <div class="trow">
              <template v-for="(b, j) in d.path" :key="b.n.id">
                <div class="pgap" :class="{ over: over === key({ out: d.n.id, j }), can: dragging && accepts({ out: d.n.id, j }) }" :data-path-gap="`${d.n.id}:${j}`" @dragenter="enter($event, { out: d.n.id, j })" @dragover="enter($event, { out: d.n.id, j })" @drop.prevent.stop="drop($event, { out: d.n.id, j })"></div>
                <div class="stage node small" :class="{ bypassed: b.n.bypass }" draggable="true" :data-flow-node="b.n.id" :title="`${b.n.id} on the path of ${d.n.id}: drag it elsewhere, click to show it`" @dragstart.stop="start($event, `node:${b.n.id}`)" @click.stop="reveal(b.idx)">
                  <span>{{ NODE_TYPES[b.n.type]?.label || b.n.type }}</span>
                  <code>{{ b.n.id }}</code>
                </div>
              </template>
              <div class="pgap" :class="{ over: over === key({ out: d.n.id, j: d.path.length }), can: dragging && accepts({ out: d.n.id, j: d.path.length }) }" :data-path-gap="`${d.n.id}:${d.path.length}`" @dragenter="enter($event, { out: d.n.id, j: d.path.length })" @dragover="enter($event, { out: d.n.id, j: d.path.length })" @drop.prevent.stop="drop($event, { out: d.n.id, j: d.path.length })"></div>
              <select class="addunit" :aria-label="`Add a unit on the path of ${d.n.id}`" @change="addOnPath(d.n.id, $event.target.value, $event.target)" @click.stop @dragstart.stop.prevent>
                <option value="">+</option>
                <option v-for="[t, u] in UNITS" :key="t" :value="t">{{ u.label }}</option>
              </select>
              <div class="stage out" @click.stop="reveal(d.idx)">
                <span>Direct out</span>
                <code>{{ d.n.id }}</code>
                <span v-if="d.n.format" class="muted small">{{ d.n.format }}</span>
              </div>
            </div>
          </div>
          <div v-for="e in at(s.gap)" :key="e.key" class="tap ep" :class="e.kind" draggable="true" :title="`${e.title}: drag to take it elsewhere`" :data-endpoint="e.key" @dragstart="start($event, `ep:${e.key}`)">
            <span class="arrow" aria-hidden="true"></span>
            <span class="label">{{ e.kind === "send" ? `→ ${e.label}` : e.label }}</span>
            <button v-if="e.kind === 'meter' && e.tap" class="reset" title="Back to the default point" aria-label="Meter at its default point" @click.stop="resetMeter">↺</button>
          </div>
        </div>
        <div v-if="s.node" class="stage node" :class="{ bypassed: s.node.bypass }" draggable="true" :data-flow-node="s.node.id" :title="`${s.node.id}: drag onto a gap to move it, click to show it`" @dragstart="start($event, `node:${s.node.id}`)" @click="reveal(s.i)">
          <span>{{ NODE_TYPES[s.node.type]?.label || s.node.type }}</span>
          <code>{{ s.node.id }}</code>
          <span v-if="s.node.key" class="keyin" :title="`Sidechain in: the key from ${keyOf(s.node)}`">key ← {{ keyOf(s.node) }}</span>
        </div>
        <div v-else-if="s.label" class="stage fixed" :class="{ virtual: s.virtual }" :draggable="!!s.virtual" :data-virtual-stage="s.virtual || null" :title="s.virtual === 'auto' ? 'The automixer acts here (no automixer node): drag it onto a gap to place it' : s.virtual === 'fader' ? 'The fader follows the chain: drag it onto a gap to place it' : ''" @dragstart="s.virtual && start($event, `virt:${s.virtual}`)">{{ s.label }}</div>
      </template>
    </div>
    <p class="note">Drag a block onto a gap to move it (also past the fader); drag a unit into a direct out's row to process only that path. Drag a tap (direct out, send, {{ bus ? "bus out" : "output" }}, key, meter) onto a gap to take it there; the gap before the trim reads the patched input.</p>
  </div>
</template>

<style scoped>
.addep {
  width: auto;
}
.flow {
  display: flex;
  align-items: flex-start;
  overflow-x: auto;
  padding: 0.3rem 0 0.5rem;
}
.stage {
  flex: none;
  display: flex;
  flex-direction: column;
  justify-content: center;
  align-items: center;
  gap: 0.15rem;
  min-width: 4.5rem;
  min-height: 3.2rem;
  padding: 0.35rem 0.5rem;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--panel2);
  font-size: 0.85rem;
  box-sizing: border-box;
}
.stage.small {
  min-width: 3.6rem;
  height: 2.6rem;
  font-size: 0.78rem;
}
.stage.node {
  cursor: grab;
  border-color: var(--accent);
}
.stage.node.bypassed,
.tap.bypassed .stage.out {
  opacity: 0.5;
  border-style: dashed;
}
.stage.fixed {
  color: var(--muted);
}
.stage.virtual {
  border-style: dashed;
  cursor: grab;
}
.stage.out {
  border-color: var(--ok);
  height: 2.6rem;
  font-size: 0.78rem;
}
.stage code {
  font-size: 0.7rem;
}
.keyin {
  font-size: 0.7rem;
  color: var(--warn);
}
.gap {
  flex: none;
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 0.3rem;
  min-width: 1.6rem;
  padding: 3.4rem 0.3rem 0.2rem;
  border-radius: 4px;
}
.gap .wire {
  position: absolute;
  top: 1.6rem;
  left: 0;
  right: 0;
  height: 2px;
  background: var(--border);
}
.gap.can,
.pgap.can {
  background: color-mix(in srgb, var(--accent) 10%, transparent);
}
.gap.over,
.pgap.over {
  background: color-mix(in srgb, var(--accent) 30%, transparent);
}
/* A tap: an arrow down from the wire (through the taps above it), then its row. */
.tap {
  position: relative;
  display: flex;
  align-items: center;
  gap: 0.25rem;
  cursor: grab;
  padding-left: 0.9rem;
}
.tap .arrow {
  position: absolute;
  left: 0.25rem;
  top: -0.3rem;
  bottom: 0;
  border-left: 2px solid var(--muted);
}
.wire + .tap .arrow {
  top: -1.8rem;
}
.tap:last-child .arrow {
  bottom: 50%;
}
.tap::before {
  content: "";
  position: absolute;
  left: 0.25rem;
  top: 50%;
  width: 0.55rem;
  border-bottom: 2px solid var(--muted);
}
.tap.ep .label {
  white-space: nowrap;
  font-size: 0.72rem;
  padding: 0.05rem 0.4rem;
  border-radius: 999px;
  border: 1px solid var(--border);
  background: var(--panel);
}
.tap.send .label {
  border-color: var(--accent);
}
.tap.output .label {
  border-color: var(--ok);
}
.tap.key .label {
  border-color: var(--warn);
}
.tap.meter .label {
  border-style: dashed;
}
.tap .reset {
  font-size: 0.7rem;
  padding: 0 0.3rem;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--panel);
  color: var(--text);
  cursor: pointer;
}
.trow {
  display: flex;
  align-items: center;
  gap: 0.15rem;
  padding: 0.2rem 0.3rem;
  border: 1px dashed var(--ok);
  border-radius: 6px;
}
.pgap {
  flex: none;
  align-self: stretch;
  min-width: 1rem;
  border-radius: 4px;
  background: linear-gradient(var(--border), var(--border)) center / 100% 2px no-repeat;
}
.addunit {
  width: 2.2rem;
  padding: 0.05rem;
  font-size: 0.75rem;
}
</style>
