// Shared UI state: the status, the mix and the meters from the WebSocket /api/v1/events (README "Live
// updates"), the configuration, and the actions every view uses. Every client sees every change: the
// mix comes back on the WebSocket after a change from any client.
import { computed, reactive, toRaw } from "vue";
import { api, exchange } from "./api.js";
import { linkNode, linkSignal, matchNode, pickIds } from "./link.js";

const PREFIX = "mxl-audio-mixer.";
export function stored(key, fallback) {
  try {
    return localStorage.getItem(PREFIX + key) ?? fallback;
  } catch {
    return fallback;
  }
}
export function store(key, value) {
  try {
    localStorage.setItem(PREFIX + key, String(value));
  } catch {
    /* kept for this tab only */
  }
}

export const live = reactive({
  status: null, // GET /api/v1/status
  mix: null, // GET /api/v1/mix
  revision: -1,
  latency: {}, // signal -> post-fader processing latency in ms
  meters: {}, // GET /api/v1/meters
  loudness: {}, // GET /api/v1/loudness
  vad: {}, // analysed signal -> { active, probability } (§8.1)
  autoDb: {}, // signal -> its auto node's gain in dB (its deepest channel), null for −∞ (§8)
  autolevels: {}, // signal -> { gain_db, level_lufs, target_lufs, frozen, speech } (§8.2)
  duckControl: {}, // ratio duck id -> { state, reduction_db, ratio_lu, target_lu, … } (§8.4)
  analysis: null, // the analyser's values while a view wants them
  config: null, // GET /api/v1/config
  connected: false,
  everConnected: false,
  error: "", // API unreachable
  actionError: "", // the last failed action (banner)
  notice: "", // the last action's result worth showing (banner)
  selected: stored("selected", ""), // the signal the processing view edits
});

// One empty list for every missing one: a new [] on each push would count as a change and redraw (D3).
const NONE = Object.freeze([]);
export const strips = computed(() => live.mix?.strips || NONE);
export const buses = computed(() => live.mix?.buses || NONE);
export const sends = computed(() => live.mix?.sends || NONE);
export const signals = computed(() => [...strips.value, ...buses.value]);
export const signalOf = (id) => strips.value.find((s) => s.id === id) || buses.value.find((b) => b.id === id) || null;
export const isBus = (id) => buses.value.some((b) => b.id === id);
export const sendOf = (from, to) => sends.value.find((s) => s.from === from && s.to === to) || null;
/** An input's name (C2): its alias, else the name of what is connected, else "Input n". */
export const inputName = (i) => (i.label && i.label !== `Input ${i.input}` ? i.label : i.connected_label || `Input ${i.input}`);
export const settingValue = (key) => live.config?.settings?.find((s) => s.key === key)?.value ?? "";

export function select(id) {
  live.selected = id;
  store("selected", id);
  // The processing of a strip outside the multi-selection: that strip alone (B1).
  if (id && !selection.ids.includes(id)) setSelection([id], id);
  // Following the hardware (D4): this browser's pick is the shared selection too.
  if (follow.on && (id || null) !== follow.shared) {
    follow.shared = id || null;
    pick.next = pick.expect = id || null;
    sendPick();
  }
}

// ---- the shared selection (1.7.0 D4) --------------------------------------------------------
// One selected strip or bus per mix, for every client and a desk (GET/PUT /api/v1/selection, the
// "selection" event). With "Web UI follows hardware" (default on) this browser shows it and sends its own
// picks; off, it keeps its own selection.
export const follow = reactive({ on: stored("followHardware", "1") === "1", shared: null });
// This browser's own picks: sent one at a time, in order. Until the event of the newest one (`expect`)
// is back, the events of the picks before it are not shown: they would bring an older pick back for a
// moment, and a click just then would act on the wrong strip. `heard` is the server's newest selection.
const pick = { next: undefined, expect: undefined, heard: null, busy: false, timer: 0 };
async function sendPick() {
  if (pick.busy) return;
  pick.busy = true;
  clearTimeout(pick.timer);
  while (pick.next !== undefined) {
    const signal = pick.next;
    pick.next = undefined;
    await act(() => api.put("/api/v1/selection", { signal }));
  }
  pick.busy = false;
  // No event comes when the pick was refused or changed nothing: then what the server has.
  pick.timer = setTimeout(() => {
    if (pick.expect === undefined) return;
    pick.expect = undefined;
    showShared(pick.heard);
  }, 1000);
}
function showShared(id) {
  pick.heard = id ?? null;
  if (pick.expect !== undefined) {
    if (pick.heard !== pick.expect) return;
    pick.expect = undefined;
  }
  follow.shared = id ?? null;
  if (!follow.on || (id || "") === live.selected) return;
  live.selected = id || "";
  store("selected", live.selected);
  setSelection(id ? [id] : [], id || "");
}
export function setFollow(on) {
  follow.on = on;
  store("followHardware", on ? "1" : "0");
  if (on) showShared(follow.shared);
}

// ---- the multi-selection (1.6.0 B1) --------------------------------------------------------
// Per browser (each operator selects for themself). A click selects one strip, Shift a range in the
// console's order, Ctrl (or ⌘) toggles one; while several are selected their changes are linked.
function storedSelection() {
  try {
    const ids = JSON.parse(stored("selection", "[]"));
    if (Array.isArray(ids) && ids.length) return ids.map(String);
  } catch {
    /* none */
  }
  return live.selected ? [live.selected] : [];
}
export const selection = reactive({ ids: storedSelection(), anchor: live.selected, order: [] });
function setSelection(ids, anchor = selection.anchor) {
  selection.ids = ids;
  selection.anchor = anchor;
  store("selection", JSON.stringify(ids));
}
/** A click on a strip (or its select button, A12): `e` gives the keys held. */
export function pickSignal(id, e = {}) {
  const r = pickIds(selection.ids, selection.anchor, id, { ctrl: !!(e.ctrlKey || e.metaKey), shift: !!e.shiftKey }, selection.order);
  setSelection(r.ids, r.anchor);
  if (r.ids.includes(id)) select(id);
  else if (live.selected === id) select(r.ids[r.ids.length - 1] || "");
}
/** Nothing selected (D4): also the shared selection while following the hardware. */
export function clearSelection() {
  setSelection([], "");
  select("");
}
/** The signals a change of `id` applies to: the selection when `id` is one of several selected, else `id`. */
export function linkedWith(id) {
  const ids = selection.ids.filter((x) => signalOf(x));
  return ids.length > 1 && ids.includes(id) ? ids : [id];
}

/** Runs an action; a failure goes to the error banner. Returns the result (true for an empty answer), or undefined. */
export async function act(fn, notice = "") {
  try {
    const result = await fn();
    live.actionError = "";
    if (notice) live.notice = notice;
    return result ?? true;
  } catch (e) {
    live.actionError = e.message;
    return undefined;
  }
}

// ---- parameter changes -------------------------------------------------------------
// A fader or pot being moved sends at most 30 PATCHes a second per path; changes to one path merge, so
// a fast second control does not drop the first. One request per path at a time: two in flight could
// reach the server in the wrong order and leave the older value.

const pending = new Map(); // "METHOD path" -> body
const timers = new Map(); // key -> timeout
const lastSend = new Map(); // key -> time
const inFlight = new Set(); // keys
// Local changes not yet in a pushed mix: key -> { target: () => object, body, until: revision }. A mix
// pushed before the server applied them (still on its way) would otherwise undo them for a moment, and
// a toggle pressed then would toggle from the old value.
const unacked = new Map();

function flushKey(key) {
  clearTimeout(timers.get(key));
  timers.delete(key);
  if (inFlight.has(key)) return;
  const body = pending.get(key);
  pending.delete(key);
  if (!body) return;
  lastSend.set(key, performance.now());
  inFlight.add(key);
  const [method, path] = key.split(" ");
  act(() => (key === BATCH ? sendBatch(body) : exchange(path, { method, body }))).then((ok) => {
    inFlight.delete(key);
    if (body.solo || body.clearSolo) soloAnswered(ok);
    if (ok === undefined) {
      // Refused: the server's mix did not change, so take it back over the local change.
      unacked.delete(key);
      refreshMix();
    } else if (!pending.has(key) && unacked.has(key)) {
      if (ok.revision === null || ok.revision <= live.revision) unacked.delete(key);
      else unacked.get(key).until = ok.revision;
    }
    if (pending.has(key)) schedule(key);
  });
}

function schedule(key) {
  const wait = 33 - (performance.now() - (lastSend.get(key) || 0));
  if (wait <= 0) flushKey(key);
  else if (!timers.has(key)) timers.set(key, setTimeout(() => flushKey(key), wait));
}

async function refreshMix() {
  try {
    live.mix = await api.get("/api/v1/mix");
  } catch {
    /* the banner tells */
  }
}

/** PATCH (or PUT) `path` with `body`, rate-limited and merged per path. */
export function patch(path, body, method = "PATCH") {
  const key = `${method} ${path}`;
  pending.set(key, key === BATCH ? deepMerge(pending.get(key) || {}, body) : { ...(pending.get(key) || {}), ...body });
  schedule(key);
}
const BATCH = "PATCH /api/v1/signals";
const plain = (v) => v && typeof v === "object" && !Array.isArray(v);
function deepMerge(a, b) {
  const out = { ...a };
  for (const [k, v] of Object.entries(b)) out[k] = plain(v) && plain(a[k]) ? deepMerge(a[k], v) : v;
  return out;
}

// Changes show at once in this client and stay over pushed mixes until one has them, so a toggle
// pressed twice quickly toggles twice.
// A copy: pushed mixes are patched in place (D3) and must not change a body still to be sent.
function assign(target, body) {
  if (!target) return;
  for (const [k, v] of Object.entries(body)) if (k !== "ramp_ms") target[k] = v && typeof v === "object" ? JSON.parse(JSON.stringify(v)) : v;
}
function local(key, target, body) {
  assign(target(), body);
  unacked.set(key, { target, body: { ...(unacked.get(key)?.body || {}), ...body }, until: Infinity });
}
// The local changes of a batch: one entry per target ("signal" or "signal node").
function localBatch(parts) {
  const u = unacked.get(BATCH) || { parts: new Map(), until: Infinity };
  for (const [part, target, body] of parts) {
    assign(target(), body);
    u.parts.set(part, { target, body: { ...(u.parts.get(part)?.body || {}), ...body } });
  }
  u.until = Infinity;
  unacked.set(BATCH, u);
}
function reassign(u) {
  if (u.parts) for (const p of u.parts.values()) assign(p.target(), p.body);
  else assign(u.target(), u.body);
}
// This browser's own solos not yet in a pushed mix, shown over the statuses until then: { clear, solo, until }.
// `clear`: "Clear solos", or a new solo in interlock mode, ended all the others first.
let ownSolo = null;
function showOwnSolo() {
  if (!live.status) return;
  const all = { ...(ownSolo.clear ? {} : live.status.solo), ...ownSolo.solo };
  live.status.solo = Object.fromEntries(Object.entries(all).filter(([, k]) => k));
}
function changeSolo(clear, solo = {}) {
  ownSolo = { clear: clear || !!ownSolo?.clear, solo: { ...(clear ? {} : ownSolo?.solo), ...solo }, until: Infinity };
  // Solos that still wait for their request are not sent any more.
  const waiting = clear && pending.get(BATCH);
  if (waiting) delete waiting.solo;
  showOwnSolo();
}
function soloAnswered(ok) {
  const waiting = pending.get(BATCH);
  if (ok === undefined) ownSolo = null;
  else if (ownSolo && !waiting?.solo && !waiting?.clearSolo) {
    if (ok.revision === null || ok.revision <= live.revision) ownSolo = null;
    else ownSolo.until = ok.revision;
  }
}
// "Clear solos" goes through the batch too: on its own it could overtake a PATCH with solos, or be overtaken.
async function sendBatch({ clearSolo, ...body }) {
  if (clearSolo) {
    const ok = await exchange("/api/v1/solo", { method: "DELETE" });
    if (!Object.keys(body).length) return ok;
  }
  return exchange("/api/v1/signals", { method: "PATCH", body });
}
/** Changes of several signals and nodes (and solos) as one request: `signals` {id: body}, `nodes`
 * {id: {node: body}}, `solo` {id: kind or null}. Shown at once here; one mix revision on the server. */
export function patchBatch({ signals = {}, nodes = {}, solo = null }) {
  const parts = [];
  for (const [id, body] of Object.entries(signals)) parts.push([id, () => signalOf(id), body]);
  for (const [id, ns] of Object.entries(nodes))
    for (const [node, body] of Object.entries(ns)) parts.push([`${id} ${node}`, () => signalOf(id)?.chain?.find((n) => n.id === node), body]);
  localBatch(parts);
  const body = { signals, nodes };
  if (solo) {
    // Interlock: a new solo replaces the others, also those that wait.
    changeSolo(room.value.solo.mode === "interlock" && Object.values(solo).some(Boolean), solo);
    body.solo = solo;
  }
  patch("/api/v1/signals", body);
}
function changeLocally(target, path, body, method = "PATCH") {
  local(`${method} ${path}`, target, body);
  patch(path, body, method);
}
export const signalPath = (id) => `/api/v1/${isBus(id) ? "buses" : "strips"}/${encodeURIComponent(id)}`;
export function patchSignal(id, body) {
  const group = linkedWith(id);
  if (group.length > 1) return patchLinkedSignal(id, body, group);
  changeLocally(() => signalOf(id), signalPath(id), body);
}
// A linked move keeps each strip's offset from the start of the move (until 1 s without a change of
// the same strip and fields), so an offset survives the end of the travel.
let moveStart = null; // { id, keys, group, at, values: { id: { field: value } } }
const MOVE_IDLE_MS = 1000;
function startOf(id, body, group) {
  const keys = Object.keys(body).sort().join();
  const now = performance.now();
  const m = moveStart;
  if (!m || m.id !== id || m.keys !== keys || m.group !== group.join() || now - m.at > MOVE_IDLE_MS) {
    const values = {};
    for (const x of group) {
      const sig = signalOf(x);
      if (sig) values[x] = Object.fromEntries(Object.keys(body).map((k) => [k, sig[k]]));
    }
    moveStart = { id, keys, group: group.join(), values };
  }
  moveStart.at = now;
  return moveStart.values;
}
function patchLinkedSignal(id, body, group) {
  const src = signalOf(id);
  const start = startOf(id, body, group);
  const signals = { [id]: body };
  for (const other of group) {
    const o = other !== id && signalOf(other);
    const b = o && linkSignal(src, body, o, start[id] && start[other] ? { src: start[id], other: start[other] } : null);
    if (b) signals[other] = b;
  }
  if (Object.keys(signals).length === 1) return changeLocally(() => signalOf(id), signalPath(id), body);
  patchBatch({ signals });
}
export function patchSend(from, to, body) {
  changeLocally(() => sendOf(from, to), `/api/v1/sends/${encodeURIComponent(from)}/${encodeURIComponent(to)}`, body, "PUT");
}
export function patchNode(id, node, body) {
  const group = linkedWith(id);
  const src = signalOf(id);
  const srcNode = src?.chain?.find((n) => n.id === node);
  // The surround panner is pan: never linked (B1).
  if (group.length > 1 && srcNode && srcNode.type !== "surround-pan") {
    const nodes = { [id]: { [node]: body } };
    for (const other of group) {
      const o = other !== id && signalOf(other);
      const n = o && matchNode(src, node, o);
      const b = n && linkNode(srcNode, body, n);
      if (b) nodes[other] = { [n.id]: b };
    }
    if (Object.keys(nodes).length > 1) return patchBatch({ nodes });
  }
  changeLocally(() => signalOf(id)?.chain?.find((n) => n.id === node), `${signalPath(id)}/chain/${encodeURIComponent(node)}`, body);
}

// ---- routing from the console (C11) and subgroups (C12) ---------------------------------
/** Whether signal `a` reaches signal `b` through sends or strips reading it (D1): a send b → a would close a loop. */
export const reaches = (a, b) => a === b || !!reachable.value.get(a)?.has(b);
// Who each signal reaches, worked out once per mix and not per question: every strip's patch list asks
// for every source (1.7.0 D3).
const reachable = computed(() => {
  const mix = live.mix;
  const vouts = live.status?.virtual_outputs || [];
  const next = new Map(); // signal -> the signals it feeds directly
  const edge = (from, to) => (next.get(from) || next.set(from, []).get(from)).push(to);
  for (const s of mix?.sends || []) if (!s.block_delay) edge(s.from, s.to);
  for (const s of mix?.strips || [])
    for (const p of s.patch || []) {
      if (!p) continue;
      if (p.signal !== undefined) edge(p.signal, s.id);
      else if ("output" in p) {
        const src = vouts.find((v) => (v.key || String(v.slot)) === p.output)?.source?.signal;
        if (src !== undefined) edge(src, s.id);
      }
    }
  const out = new Map();
  for (const start of next.keys()) {
    const seen = new Set();
    const todo = [...next.get(start)];
    while (todo.length) {
      const x = todo.pop();
      if (seen.has(x)) continue;
      seen.add(x);
      todo.push(...(next.get(x) || []));
    }
    out.set(start, seen);
  }
  return out;
});
/** A new send at the server's defaults: 0 dB from the source's output (a strip post-pan, a bus post-fader). */
export const addSend = (from, to) =>
  act(() => api.put(`/api/v1/sends/${encodeURIComponent(from)}/${encodeURIComponent(to)}`, {}), `Send ${signalOf(from)?.name || from} → ${signalOf(to)?.name || to} added at 0 dB.`);

/** Send everything pending now (before an action that depends on it). */
export function flush() {
  for (const key of [...pending.keys()]) flushKey(key);
}

// ---- live connection --------------------------------------------------------------

const subscription = { meters: null, meter_hz: 25, analysis: false };
let socket = null;
let retry = 0;
let timer = 0;

function subscribe() {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: "subscribe", ...subscription }));
}

/** Only these signals' meters (null: all), e.g. for a widget. */
export function wantMeters(ids) {
  subscription.meters = ids;
  subscribe();
}

/** Who is soloed: { signal: "pfl" | "afl" }. */
export const soloed = computed(() => live.status?.solo || {});
/** Solo `id` (kind "pfl" or "afl"), or end its solo when it already is soloed so. */
export function toggleSolo(id, kind) {
  const on = soloed.value[id] === kind;
  // Several selected: the same solo on all of them, in one request (B1).
  patchBatch({ solo: Object.fromEntries(linkedWith(id).map((x) => [x, on ? null : kind])) });
}
export function clearSolo() {
  changeSolo(true);
  patch("/api/v1/signals", { clearSolo: true });
}
export const room = computed(() => live.mix?.control_room || { monitors: [], sources: [], solo: {}, reference_spl: [] });
export const patchMonitor = (id, body) => {
  changeLocally(() => room.value.monitors.find((m) => m.id === id), `/api/v1/monitors/${encodeURIComponent(id)}`, body);
};

// ---- VCAs and mute groups (§9) ----------------------------------------------------------
export const vcas = computed(() => live.mix?.vcas || NONE);
export const muteGroups = computed(() => live.mix?.mute_groups || NONE);
export const vcaOf = (id) => vcas.value.find((v) => v.id === id) || null;
export const patchVca = (id, body) => changeLocally(() => vcaOf(id), `/api/v1/vcas/${encodeURIComponent(id)}`, body);
export const patchMuteGroup = (id, body) =>
  changeLocally(() => muteGroups.value.find((g) => g.id === id), `/api/v1/mute-groups/${encodeURIComponent(id)}`, body);
/** Every VCA above `id` (through nested VCAs). */
export function vcasAbove(id) {
  const found = new Set();
  const todo = [id];
  while (todo.length) {
    const m = todo.pop();
    for (const v of vcas.value) if (v.members.includes(m) && !found.has(v.id)) found.add(v.id), todo.push(v.id);
  }
  return [...found].map(vcaOf).filter(Boolean);
}
/** The strips and buses under VCA `id` (through nested VCAs). */
export function vcaSignals(id) {
  const out = new Set();
  const seen = new Set();
  const todo = [id];
  while (todo.length) {
    const v = vcaOf(todo.pop());
    if (!v || seen.has(v.id)) continue;
    seen.add(v.id);
    for (const m of v.members) (vcaOf(m) ? todo.push(m) : out.add(m));
  }
  return [...out];
}
/** Muted by a VCA or an active mute group (its own mute untouched). */
export const vcaMuted = (id) => vcasAbove(id).some((v) => v.mute);
export const groupMuted = (s) => !s.mute_safe && muteGroups.value.some((g) => g.active && g.members.includes(s.id));
/** The console shows only these signals (a VCA's spill), or everything with null. */
export const spill = reactive({ vca: null });

// ---- VAD, auto-mixes and ducks (§8) ------------------------------------------------------
export const automixes = computed(() => live.mix?.automixes || NONE);
export const ducks = computed(() => live.mix?.ducks || NONE);
export const automixOf = (id) => automixes.value.find((a) => a.members.some((m) => m.signal === id)) || null;
export const patchAutomix = (id, body) =>
  changeLocally(() => automixes.value.find((a) => a.id === id), `/api/v1/automixes/${encodeURIComponent(id)}`, body);
// A duck's `ratio` and `channel_depth` are objects: the local change merges into them, as the API does.
export const patchDuck = (id, body) => {
  const d = ducks.value.find((x) => x.id === id);
  const merged = { ...body };
  for (const k of ["ratio", "channel_depth"]) if (body[k] && d) merged[k] = { ...d[k], ...body[k] };
  changeLocally(() => ducks.value.find((x) => x.id === id), `/api/v1/ducks/${encodeURIComponent(id)}`, merged);
};
export const autolevels = computed(() => live.mix?.autolevels || NONE);
export const putAutolevel = (signal, body) =>
  changeLocally(() => autolevels.value.find((l) => l.signal === signal), `/api/v1/autolevels/${encodeURIComponent(signal)}`, body, "PUT");
/** Every analysed signal: its own VAD settings, auto-mix members, duck keys, the targets of ratio
 * ducks that hear them, auto-levelled signals. */
export const vadSignals = computed(() => {
  const ids = new Set((live.mix?.vad || []).map((v) => v.signal));
  for (const a of automixes.value) for (const m of a.members) ids.add(m.signal);
  for (const d of ducks.value) for (const k of d.keys) ids.add(k);
  for (const d of ducks.value) if (d.mode === "ratio" && d.ratio?.bed_voice) for (const t of d.targets) ids.add(t);
  for (const l of autolevels.value) ids.add(l.signal);
  return [...ids];
});
/** A signal's auto node gain in dB (−Infinity for −∞), or undefined without one. */
export function autoGain(id) {
  if (!(id in live.autoDb)) return undefined;
  const v = live.autoDb[id];
  return v === null ? -Infinity : v;
}

/** The tally of a strip: { index, on_air, preview, afv, afv_open }, or null. */
export const tallyOf = (id) => live.status?.tally?.state?.strips?.[id] || null;

/** Ask for the analyser's values (spectrum, goniometer) or stop them. */
export function wantAnalysis(on) {
  subscription.analysis = on;
  if (!on) live.analysis = null;
  subscribe();
}

export async function refreshStatus() {
  try {
    live.status = await api.get("/api/v1/status");
    if (live.revision < 0) live.mix = await api.get("/api/v1/mix");
    live.error = "";
  } catch (e) {
    live.error = `API unreachable: ${e.message}`;
  }
}

export async function refreshConfig() {
  try {
    live.config = await api.get("/api/v1/config");
  } catch {
    /* keep the last answer; the connection banner tells */
  }
}

// A pushed mix or status is written into the shown one in place (D3): only the values that changed are
// set, so a fader move from a desk redraws that fader, not every strip (redrawing everything on each push
// kept the browser so busy that the pushes queued for 1–2 s). Lists of objects with ids are matched by
// id; `old` is a raw object. Returns `old` (patched) or, when it cannot be patched, `next`.
const hasIds = (a) => a.every((x) => x && typeof x === "object" && typeof x.id === "string");
function merge(old, next) {
  if (!old || !next || typeof old !== "object" || typeof next !== "object" || Array.isArray(old) !== Array.isArray(next)) return next;
  const shown = reactive(old);
  if (Array.isArray(next)) {
    if (next.length && hasIds(next) && hasIds(old)) {
      if (next.length !== old.length || next.some((x, i) => x.id !== old[i].id))
        return next.map((x) => merge(old.find((o) => o.id === x.id), x));
    } else if (next.length !== old.length) return next;
    next.forEach((x, i) => {
      const v = merge(old[i], x);
      if (v !== old[i]) shown[i] = v;
    });
    return old;
  }
  for (const k of Object.keys(old)) if (!(k in next)) delete shown[k];
  for (const [k, x] of Object.entries(next)) {
    const v = merge(old[k], x);
    if (v !== old[k]) shown[k] = v;
  }
  return old;
}

function onMessage(m) {
  // A new top object each time (watchers of the whole mix or status see the push), its parts patched.
  if (m.type === "status") {
    live.status = live.status ? { ...merge(toRaw(live.status), m.status) } : m.status;
    // A status from before this client's own solo keeps it (like the mix below): PFL pressed again
    // right then would otherwise switch on once more instead of off.
    if (ownSolo) showOwnSolo();
  } else if (m.type === "mix") {
    // A mix older than the one shown (a push that was overtaken, or this client's own change already
    // taken from its answer) is dropped.
    if (m.revision < live.revision) return;
    live.mix = live.mix ? { ...merge(toRaw(live.mix), m.mix) } : m.mix;
    live.revision = m.revision;
    // Ids of deleted signals leave the selection (a new strip may get a freed id).
    const kept = selection.ids.filter((x) => signalOf(x));
    if (kept.length !== selection.ids.length) setSelection(kept);
    for (const [key, u] of unacked) {
      if (m.revision >= u.until) unacked.delete(key);
      else reassign(u);
    }
    if (ownSolo && m.revision >= ownSolo.until) ownSolo = null;
    live.latency = m.latency_ms || {};
  } else if (m.type === "meters") {
    live.meters = m.meters;
    live.loudness = m.loudness;
    live.vad = m.vad || {};
    live.autoDb = m.auto_db || {};
    live.autolevels = m.autolevels || {};
    live.duckControl = m.ducks || {};
  } else if (m.type === "selection") showShared(m.signal);
  else if (m.type === "analysis") live.analysis = m;
}

// The meters and the analyser come 25 times a second and only their newest counts: they are kept and shown
// once per screen frame. Shown one by one, a busy browser queued them, and a desk's fader moves (mix pushes)
// waited behind them for up to a second. Other messages are shown at once. The status too (1.7.2): the UI
// writes some of it at once (solo), and a status kept for the next frame was older than that and undid it.
// A hidden page draws no frames: there everything is shown at once.
const FRAMED = new Set(["meters", "analysis"]);
let framed = null;
function later(m) {
  if (!FRAMED.has(m.type) || document.hidden) return onMessage(m);
  if (!framed) {
    framed = {};
    requestAnimationFrame(() => {
      const ms = Object.values(framed);
      framed = null;
      ms.forEach(onMessage);
    });
  }
  framed[m.type] = m;
}

function connect() {
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  socket = new WebSocket(`${proto}//${location.host}/api/v1/events`);
  socket.onopen = () => {
    // A restarted mixer counts revisions from the start again: take the first push as it comes.
    live.revision = -1;
    pick.expect = undefined;
    ownSolo = null;
    live.connected = true;
    live.everConnected = true;
    live.error = "";
    subscribe();
  };
  socket.onmessage = (ev) => {
    try {
      later(JSON.parse(ev.data));
    } catch {
      /* a broken frame is dropped; the next one replaces it */
    }
  };
  socket.onclose = () => {
    live.connected = false;
    retry = setTimeout(connect, 1000);
  };
}

/** Loads the status, the mix and the configuration, then follows the WebSocket; polls every 2 s while it is down. */
export async function startLive() {
  await refreshStatus();
  refreshConfig();
  connect();
  timer = setInterval(async () => {
    if (live.connected) return;
    await refreshStatus();
    try {
      live.mix = await api.get("/api/v1/mix");
      live.meters = await api.get("/api/v1/meters");
    } catch {
      /* the banner tells */
    }
  }, 2000);
}

export function stopLive() {
  clearInterval(timer);
  clearTimeout(retry);
  if (socket) {
    socket.onclose = null;
    socket.close();
  }
}
