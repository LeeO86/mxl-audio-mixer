<script setup>
// The processing chain editor (§12.2): pick a strip or bus (◀ ▶ or the [ and ] keys step through them);
// drag a node type from the palette into the chain (or click it to append), drag nodes by their header to
// reorder them (or use ← →), bypass, delete (press twice), and edit each node. The nodes are tiles of one
// size in a grid, in chain order (left to right, then down); a click on a tile's header opens or closes
// it. Dragging uses pointer events, so the wheel scrolls meanwhile; near the window's top or bottom
// edge it scrolls by itself. The palette stays in view. The chain's response is drawn on top.
// Copy puts a unit on the clipboard (this browser, B1); on any chain the clipboard bar pastes all of it,
// or one unit (appended), and a unit's Paste takes the last copied unit of its type (parameters only).
// The flow view at the bottom shows the signal flow with its endpoints (B4).
import { computed, onMounted, onUnmounted, reactive, ref } from "vue";
import ChainCurve from "./ChainCurve.vue";
import SignalSettings from "./SignalSettings.vue";
import ConfirmButton from "./ConfirmButton.vue";
import NodeEditor from "./NodeEditor.vue";
import FormatSelect from "./FormatSelect.vue";
import FlowView from "./FlowView.vue";
import { clear, clipboard, copy, forget, latestOf, replacePatch } from "../clipboard.js";
import { NODE_TYPES, DYNAMICS, FLOW_TYPES, unsupported } from "../nodes.js";
import { api } from "../api.js";
import { act, automixes, autolevels, ducks, flush, isBus, linkedWith, live, patchBatch, patchNode, select, signalOf, signalPath, signals } from "../store.js";
import { matchNode } from "../link.js";

const sig = computed(() => signalOf(live.selected) || signals.value[0] || null);
const chain = computed(() => sig.value?.chain || []);
const open = ref({});
const isOpen = (id) => open.value[id] !== false;
const meters = computed(() => live.meters[sig.value?.id]?.nodes || {});
const groups = computed(() => {
  const out = {};
  for (const [type, t] of Object.entries(NODE_TYPES)) (out[t.group] ||= []).push({ type, label: t.label, help: t.help || "" });
  return out;
});

// The flow (C3, C6): the fader node, or a virtual fader tile at the end; an automixed (or ducked,
// auto-levelled) signal without an automixer node shows a virtual one just before the fader (a strip made since
// 1.7.0: just after it). Dragging a
// virtual tile (or a unit onto "after the fader") makes the node.
const faderAt = computed(() => chain.value.findIndex((n) => n.type === "fader"));
const isAuto = computed(() => {
  const id = sig.value?.id;
  return automixes.value.some((a) => a.members.some((m) => m.signal === id)) || ducks.value.some((d) => d.targets.includes(id)) || autolevels.value.some((l) => l.signal === id);
});
const virtualAuto = computed(() => isAuto.value && !chain.value.some((n) => n.type === "auto"));
// A strip made since 1.7.0 has its default auto gain after the fader (`auto_after_fader`).
const autoAfter = computed(() => !isBus(sig.value?.id) && !!sig.value?.auto_after_fader);
const paletteDisabled = (type) => chain.value.length >= 32 || ((type === "auto" || type === "fader") && chain.value.some((n) => n.type === type));
const forBus = (type) => !(NODE_TYPES[type].strip && isBus(sig.value?.id));

// The previous and next strip or bus (strips first, then buses, as in the signal list).
const at = computed(() => signals.value.findIndex((s) => s.id === sig.value?.id));
const prev = computed(() => (at.value > 0 ? signals.value[at.value - 1] : null));
const next = computed(() => (at.value >= 0 && at.value < signals.value.length - 1 ? signals.value[at.value + 1] : null));
const step = (s) => s && select(s.id);
// [ and ] step too, unless a text field, number or list has the keyboard.
function onKey(ev) {
  if (ev.ctrlKey || ev.metaKey || ev.altKey || (ev.key !== "[" && ev.key !== "]")) return;
  const t = ev.target;
  if (t?.closest?.('textarea, select, [contenteditable="true"], input:not([type="range"]):not([type="checkbox"]):not([type="radio"])')) return;
  ev.preventDefault();
  step(ev.key === "[" ? prev.value : next.value);
}
onMounted(() => window.addEventListener("keydown", onKey));
onUnmounted(() => {
  window.removeEventListener("keydown", onKey);
  endDrag();
});

// With several selected in the console (1.6.0 B1) a new node, a move and a delete go to each of them: the
// matching node (the same id, else the same place among its type); a move and a delete in one request.
const group = computed(() => (sig.value ? linkedWith(sig.value.id) : []));
async function add(type, position) {
  if (!sig.value) return;
  // "post": after the fader, making the fader node first when there is none.
  if (position === "post") {
    if (faderAt.value < 0 && !(await ensureFader())) return;
    position = undefined;
  }
  const node = (id) => {
    const body = NODE_TYPES[type].make(signals.value.filter((s) => s.id !== id).map((s) => s.id));
    if (position !== undefined) body.position = position;
    return body;
  };
  if (group.value.length > 1) {
    // On every selected one, all or none (one request).
    await act(() => api.patch("/api/v1/signals", { add: Object.fromEntries(group.value.map((id) => [id, [node(id)]])) }));
    return;
  }
  await act(() => api.post(`${signalPath(sig.value.id)}/chain`, node(sig.value.id)));
}
// The new chains of the selected others after `change(chain, node)` of their matching node.
function linkedChains(node, change) {
  const signals = {};
  for (const id of group.value) {
    const o = id !== sig.value.id && signalOf(id);
    const n = o && matchNode(sig.value, node, o);
    if (n) signals[id] = { chain: change([...o.chain], n) };
  }
  return signals;
}
const ensureFader = () => act(() => api.post(`${signalPath(sig.value.id)}/chain`, { type: "fader" }));
// A click on a palette chip: a unit goes before the fader (pre-fader, as before 1.6); a direct out after it.
function clickAdd(type) {
  if (type === "direct-out") return add(type, "post");
  if (type !== "fader" && faderAt.value >= 0) return add(type, faderAt.value);
  return add(type);
}
async function move(node, position) {
  flush();
  const others = linkedChains(node, (c, n) => {
    c.splice(c.indexOf(n), 1);
    c.splice(Math.min(position, c.length), 0, n);
    return c;
  });
  if (Object.keys(others).length) {
    const mine = [...chain.value];
    const n = mine.find((x) => x.id === node);
    mine.splice(mine.indexOf(n), 1);
    mine.splice(Math.min(position, mine.length), 0, n);
    patchBatch({ signals: { ...others, [sig.value.id]: { chain: mine } } });
    return;
  }
  await act(() => api.post(`${signalPath(sig.value.id)}/chain/${encodeURIComponent(node)}/move`, { position }));
}
async function remove(node) {
  const others = linkedChains(node, (c, n) => c.filter((x) => x !== n));
  if (Object.keys(others).length) return patchBatch({ signals: { ...others, [sig.value.id]: { chain: chain.value.filter((x) => x.id !== node) } } });
  await act(() => api.del(`${signalPath(sig.value.id)}/chain/${encodeURIComponent(node)}`));
}
const bypass = (n) => patchNode(sig.value.id, n.id, { bypass: !n.bypass });

// Copy and paste (B1).
const copied = ref("");
function copyNode(n) {
  copy(n, sig.value.id);
  copied.value = n.id;
  setTimeout(() => copied.value === n.id && (copied.value = ""), 1200);
}
const nameOf = (id) => signals.value.find((s) => s.id === id)?.name || id;
const unitLabel = (u) => NODE_TYPES[u.unit.type]?.label || u.unit.type;
// All or nothing: when the server refuses a unit (a limit, a key to itself …), the units this paste
// added are removed again and its message stays.
async function pasteUnits(units) {
  const path = `${signalPath(sig.value.id)}/chain`;
  const added = [];
  for (const u of units) {
    try {
      added.push((await api.post(path, JSON.parse(JSON.stringify(u.unit)))).id);
    } catch (e) {
      for (const id of added.reverse()) await api.del(`${path}/${encodeURIComponent(id)}`).catch(() => {});
      live.actionError = `Paste: ${e.message}${added.length ? " (nothing pasted)" : ""}`;
      return;
    }
  }
  live.actionError = "";
}
const pasteAll = () => pasteUnits(clipboard.units);
async function pasteOnto(n) {
  const u = latestOf(n.type);
  if (!u) return;
  flush();
  await act(() => api.patch(`${signalPath(sig.value.id)}/chain/${encodeURIComponent(n.id)}`, replacePatch(n, u.unit)));
}

// Dragging with pointer events: a palette chip carries "type:<t>", a tile's header "node:<id>". It
// starts after 6 px of movement; less is a click. The drop target is the tile under the pointer (insert
// before it) or the drop zone at the end (append), found again when the page scrolls under the pointer.
const drag = reactive({ what: "", label: "", active: false, x: 0, y: 0, over: -1 });
let start = null; // { x, y }
let justDragged = false;
let scroller = 0;
const INTERACTIVE = "button, input, select, textarea, a, label";

function pointerDown(ev, what, label) {
  if (ev.button !== 0 || ev.currentTarget.disabled || (what.startsWith("node:") && ev.target.closest(INTERACTIVE))) return;
  Object.assign(drag, { what, label, active: false, x: ev.clientX, y: ev.clientY, over: -1 });
  start = { x: ev.clientX, y: ev.clientY };
  window.addEventListener("pointermove", pointerMove);
  window.addEventListener("pointerup", pointerUp);
  window.addEventListener("pointercancel", endDrag);
  window.addEventListener("keydown", escape, true);
  window.addEventListener("scroll", findOver, true);
}
// Escape cancels a drag; the release after it is no click either.
function escape(ev) {
  if (ev.key !== "Escape") return;
  if (drag.active) {
    ev.preventDefault();
    window.addEventListener(
      "pointerup",
      () => {
        justDragged = true;
        setTimeout(() => (justDragged = false), 0);
      },
      { once: true, capture: true },
    );
  }
  endDrag();
}
function pointerMove(ev) {
  drag.x = ev.clientX;
  drag.y = ev.clientY;
  if (!drag.active) {
    if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
    drag.active = true;
    document.body.classList.add("dragging-node");
    scroller = requestAnimationFrame(autoScroll);
  }
  findOver();
}
function findOver() {
  if (!drag.active) return;
  const el = document.elementFromPoint(drag.x, drag.y)?.closest("[data-drop]");
  drag.over = el ? (el.dataset.drop === "post" ? "post" : Number(el.dataset.drop)) : -1;
}
// Near the top or bottom edge of the window, scroll (faster closer to the edge).
function autoScroll() {
  if (!drag.active) return;
  const edge = 60;
  const h = window.innerHeight;
  const dy = drag.y < edge ? -(edge - drag.y) / 3 : drag.y > h - edge ? (drag.y - (h - edge)) / 3 : 0;
  if (dy) window.scrollBy(0, dy);
  scroller = requestAnimationFrame(autoScroll);
}
function pointerUp() {
  const { what, active, over } = drag;
  endDrag();
  if (!active) return;
  justDragged = true;
  setTimeout(() => (justDragged = false), 0);
  if (over === "post" || over >= 0) drop(what, over);
}
function endDrag() {
  window.removeEventListener("pointermove", pointerMove);
  window.removeEventListener("pointerup", pointerUp);
  window.removeEventListener("pointercancel", endDrag);
  window.removeEventListener("keydown", escape, true);
  window.removeEventListener("scroll", findOver, true);
  cancelAnimationFrame(scroller);
  document.body.classList.remove("dragging-node");
  Object.assign(drag, { what: "", label: "", active: false, over: -1 });
}
async function drop(what, i) {
  if (what.startsWith("type:")) add(what.slice(5), i);
  else if (what.startsWith("virt:")) add(what.slice(5), i === "post" ? undefined : i);
  else if (what.startsWith("node:")) {
    const id = what.slice(5);
    if (i === "post") {
      if (!(await ensureFader())) return;
      i = chain.value.length;
    }
    const from = chain.value.findIndex((n) => n.id === id);
    if (from < 0) return;
    const to = i > from ? i - 1 : i;
    if (to !== from) move(id, to);
  }
}
// A click (not the end of a drag) on a palette chip appends; on a tile's header (not on its buttons)
// opens or closes the tile.
function chipClick(type) {
  if (!justDragged) clickAdd(type);
}
function headClick(ev, id) {
  if (justDragged || ev.target.closest(INTERACTIVE)) return;
  open.value[id] = !isOpen(id);
}
const chainCurve = computed(() => chain.value.filter((n) => !n.bypass && ["eq", "filter", "dynamic-eq"].includes(n.type)));
// "2 of 12": where the signal is in the list (C1).
const position = computed(() => `${at.value + 1} of ${signals.value.length}`);
</script>

<template>
  <div v-if="!signals.length" class="empty">No strips or buses yet.</div>
  <div v-if="group.length > 1" class="banner info" data-linked>{{ group.length }} selected in the console: every change here goes to all of them (relative; on/off the same).</div>
  <div v-if="signals.length" class="chainlayout">
    <div class="chainside">
      <div class="panel palette">
        <h3>Add</h3>
        <p class="note" style="margin-top: 0">Drag into the chain, or click to append.</p>
        <template v-for="(items, g) in groups" :key="g">
          <div class="group-caption">{{ g }}</div>
          <button v-for="t in items.filter((x) => forBus(x.type))" :key="t.type" class="pchip" :title="t.help" :disabled="paletteDisabled(t.type)" @pointerdown="pointerDown($event, `type:${t.type}`, t.label)" @click="chipClick(t.type)">
            {{ t.label }} <span class="muted">+</span>
          </button>
        </template>
      </div>
    </div>

    <div>
      <div class="panel chainhead">
        <div class="pick">
          <div class="row tight">
            <button class="btn secondary" :disabled="!prev" :title="prev ? `${prev.name} ( [ )` : ''" aria-label="Previous strip or bus" @click="step(prev)">◀</button>
            <select :value="sig?.id" aria-label="Signal" @change="select($event.target.value)">
              <optgroup label="Strips">
                <option v-for="s in live.mix.strips" :key="s.id" :value="s.id">{{ s.name }}</option>
              </optgroup>
              <optgroup label="Buses">
                <option v-for="b in live.mix.buses" :key="b.id" :value="b.id">{{ b.name }}</option>
              </optgroup>
            </select>
            <button class="btn secondary" :disabled="!next" :title="next ? `${next.name} ( ] )` : ''" aria-label="Next strip or bus" @click="step(next)">▶</button>
          </div>
          <span class="note" data-chain-info>{{ position }} · {{ chain.length }} of 32 nodes · latency {{ (live.latency[sig?.id] || 0).toFixed(2) }} ms</span>
        </div>
        <FormatSelect v-if="sig" :signal="sig" :ids="group" class="headformat" />
      </div>
      <div v-if="clipboard.units.length" class="panel clipbar" role="group" aria-label="Clipboard">
        <span class="muted small">Clipboard</span>
        <span v-for="(u, i) in clipboard.units" :key="i" class="clipchip">
          <button class="btn small secondary" :title="`Paste ${unitLabel(u)} (copied from ${nameOf(u.from)}, ${u.label}) at the end of this chain`" @click="pasteUnits([u])">{{ unitLabel(u) }} <span class="muted">· {{ nameOf(u.from) }}</span></button>
          <button class="btn small secondary" :aria-label="`Remove ${unitLabel(u)} from the clipboard`" @click="forget(i)">✕</button>
        </span>
        <span class="spacer"></span>
        <button class="btn small" :disabled="chain.length + clipboard.units.length > 32" @click="pasteAll">Paste all</button>
        <button class="btn small secondary" @click="clear">Clear</button>
      </div>
      <div class="chaintop">
        <SignalSettings v-if="sig" :signal="sig" />
        <div v-if="chainCurve.length" class="panel">
          <h3>{{ sig.name }}: chain response</h3>
          <ChainCurve :chain="chainCurve" />
        </div>
      </div>
      <div class="nodes">
        <div v-for="(n, i) in chain" :key="n.id" :data-drop="i" class="nodecard" :class="{ bypassed: n.bypass, over: drag.active && drag.over === i, dragging: drag.active && drag.what === `node:${n.id}`, closed: !isOpen(n.id) }">
          <div class="nhead" :title="isOpen(n.id) ? 'click to close, drag to move' : 'click to open, drag to move'" @pointerdown="pointerDown($event, `node:${n.id}`, NODE_TYPES[n.type]?.label || n.type)" @click="headClick($event, n.id)">
            <span class="ntitle">{{ NODE_TYPES[n.type]?.label || n.type }}</span>
            <code>{{ n.id }}</code>
            <span v-if="n.branch" class="state-tag" :title="`Runs only on the path of the direct out ${n.branch} (C4); drag it in the signal flow below to change that`" data-on-path>→ {{ n.branch }}</span>
            <span v-if="n.type === 'direct-out' && n.pre_trim" class="state-tag" title="Reads the strip before its trim (C5)">before the trim</span>
            <span v-if="unsupported(n, sig.format, !isBus(sig.id))" class="state-tag bypass" :title="unsupported(n, sig.format, !isBus(sig.id))">⚠ not on {{ sig.format }}</span>
            <span v-if="DYNAMICS.has(n.type)" class="grbar"><span class="gr"><span :style="{ width: `${Math.min(100, ((meters[n.id]?.gain_reduction_db || 0) / 20) * 100)}%` }"></span></span></span>
            <span class="spacer"></span>
            <button v-if="n.type !== 'fader'" class="btn small secondary" :title="`Copy ${n.id} to the clipboard`" :aria-label="`Copy ${n.id}`" @click="copyNode(n)">{{ copied === n.id ? "✓" : "⧉" }}</button>
            <button v-if="latestOf(n.type) && !FLOW_TYPES.has(n.type)" class="btn small secondary" :title="`Paste the copied ${NODE_TYPES[n.type]?.label || n.type} (from ${nameOf(latestOf(n.type).from)}) onto ${n.id}: its parameters`" :aria-label="`Paste onto ${n.id}`" @click="pasteOnto(n)">⇩</button>
            <button v-if="n.type !== 'fader'" class="btn small bypass" :class="{ secondary: !n.bypass }" :aria-pressed="n.bypass" @click="bypass(n)">Bypass</button>
            <button class="btn small secondary" :disabled="i === 0" :aria-label="`Move ${n.id} earlier`" @click="move(n.id, i - 1)">←</button>
            <button class="btn small secondary" :disabled="i === chain.length - 1" :aria-label="`Move ${n.id} later`" @click="move(n.id, i + 1)">→</button>
            <button class="btn small secondary" :aria-label="isOpen(n.id) ? `Collapse ${n.id}` : `Expand ${n.id}`" @click="open[n.id] = !isOpen(n.id)">{{ isOpen(n.id) ? "▾" : "▸" }}</button>
            <ConfirmButton label="Delete" small @confirm="remove(n.id)" />
          </div>
          <div v-if="isOpen(n.id)" class="nbody">
            <NodeEditor :signal="sig.id" :node="n" />
          </div>
        </div>
        <div v-if="virtualAuto && !autoAfter" class="nodecard virtual closed" :data-drop="faderAt >= 0 ? faderAt : chain.length" :class="{ over: drag.active && drag.over === (faderAt >= 0 ? faderAt : chain.length) }" data-virtual="auto">
          <div class="nhead" title="The automixer acts here, just before the fader: drag it elsewhere in the flow" @pointerdown="pointerDown($event, 'virt:auto', 'Automixer')">
            <span class="ntitle">Automixer</span><span class="muted small">before the fader · drag to place</span>
          </div>
        </div>
        <div v-if="faderAt < 0" class="nodecard virtual closed" :data-drop="chain.length" :class="{ over: drag.active && drag.over === chain.length }" data-virtual="fader">
          <div class="nhead" title="The fader follows the chain: drag it into the chain to run units after it (post-fader)" @pointerdown="pointerDown($event, 'virt:fader', 'Fader')">
            <span class="ntitle">Fader</span><span class="muted small">after the chain · drag to place</span>
          </div>
        </div>
        <div v-if="virtualAuto && autoAfter" class="nodecard virtual closed" :data-drop="faderAt < 0 ? 'post' : chain.length" data-virtual="auto">
          <div class="nhead" title="The automixer acts here, just after the fader: drag it elsewhere in the flow" @pointerdown="pointerDown($event, 'virt:auto', 'Automixer')">
            <span class="ntitle">Automixer</span><span class="muted small">after the fader · drag to place</span>
          </div>
        </div>
        <div class="dropzone" :data-drop="faderAt < 0 ? 'post' : chain.length" :class="{ over: drag.active && drag.over === (faderAt < 0 ? 'post' : chain.length) }">
          {{ chain.length ? "Drop here to append (after the fader: post-fader)" : "No processing yet: drag a node type here, or click one in the palette." }}
        </div>
      </div>
      <FlowView v-if="sig" :signal="sig" />
    </div>
    <div v-if="drag.active" class="dragghost" :style="{ left: `${drag.x + 12}px`, top: `${drag.y + 8}px` }">{{ drag.label }}</div>
  </div>
</template>

<style scoped>
.chainhead {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 1.5rem;
}
.chainhead .pick {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
}
/* C1: "Format" left of its dropdown, without touching FormatSelect (the console uses it too). */
.chainhead :deep(.headformat) {
  display: flex;
  align-items: center;
  gap: 0.5rem;
}
.chainhead :deep(.headformat > label) {
  margin: 0;
}
.nodecard.virtual {
  border-style: dashed;
  opacity: 0.8;
}
.nodecard.virtual .nhead {
  cursor: grab;
}
.clipbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.35rem;
}
.clipchip {
  display: inline-flex;
  gap: 1px;
}
</style>
