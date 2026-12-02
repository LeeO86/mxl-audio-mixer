<script setup>
// A strip's input patch (A1). The strip shows channel 1's source only: a mono strip picks it right there;
// a wider strip's button opens a dialog with every channel's source side by side, and the Link switch
// (C3): linked, only the first channel is chosen and the others follow in order, from one MXL input into
// the next (B1, 1.7.0). Linked is remembered per strip in this browser; without a choice, linked while the
// patch is in order.
// Input sets A and B (B5, 1.7.0): a strip can have a second patch (`patch_b`) prepared beside its patch
// (`patch`, A); `input_set` says which one is heard, and a switch crossfades in the engine. The strip shows
// the heard set and, once there is a B set, an A/B button that switches; the dialog (a wider strip's
// button, a mono strip's "A/B inputs…" entry) edits both sets. `set` limits the dialog to one set (the
// graph view's two buttons).
// An MXL input shows what is routed to it, as the graph names it (1.7.0 A16): "RX1 Audio1·2", not "1·2".
import { computed, ref, watch } from "vue";
import Modal from "./Modal.vue";
import { channelLabels, isLinked, linkedPatch } from "../console.js";
import { signalPatchKey, signalPatchOf, signalPatchText, signalSources } from "../patchsources.js";
import { inputName, live, patchSignal, store, stored } from "../store.js";

const props = defineProps({
  signal: { type: Object, required: true },
  // "a" or "b": a button for that set only (opens the dialog on it); "": the strip's control.
  set: { type: String, default: "" },
});
const s = computed(() => props.signal);
const open = ref(false);

const inputs = computed(() => live.status?.inputs || []);
// The inputs' channel counts, for a linked patch across inputs (B1).
const inputChannels = computed(() => inputs.value.map((i) => ({ input: i.input, channels: i.channels || 0 })));
const hasB = computed(() => (s.value.patch_b || []).length > 0);
const heard = computed(() => (s.value.input_set === "b" && hasB.value ? "b" : "a"));
const sets = computed(() => (props.set ? [props.set] : hasB.value ? ["a", "b"] : ["a"]));
const patchOf = (set) => (set === "b" ? s.value.patch_b || [] : s.value.patch);
const field = (set) => (set === "b" ? "patch_b" : "patch");
// The set the strip's own control shows and edits: the button's set, else the heard one.
const own = computed(() => props.set || heard.value);
const ownPatch = computed(() => patchOf(own.value));

function patchValue(p) {
  if (!p) return "";
  if ("signal" in p || "output" in p) return signalPatchKey(p);
  return "talkback" in p ? `t:${p.talkback}` : `${p.input}:${p.channel}`;
}
function pointOf(value) {
  if (!value) return null;
  if (signalPatchOf(value)) return signalPatchOf(value);
  if (value.startsWith("t:")) return { talkback: value.slice(2) };
  const [input, channel] = value.split(":").map(Number);
  return { input, channel };
}
function setPatch(set, ch, value) {
  const patch = [...patchOf(set)];
  patch[ch] = pointOf(value);
  patchSignal(s.value.id, { [field(set)]: patch });
}
// Talkback mics (§10.2): the show's and the browsers' that are on, and any a strip already uses.
const talkOptions = computed(() => {
  const ids = new Set([
    ...(live.mix?.control_room?.talkback?.mics || []).map((m) => m.id),
    ...(live.status?.talkback?.browser_mics || []),
    ...[...s.value.patch, ...(s.value.patch_b || [])].filter((p) => p && "talkback" in p).map((p) => p.talkback),
  ]);
  const name = (id) => live.mix?.control_room?.talkback?.mics?.find((m) => m.id === id)?.name || id;
  return [...ids].map((id) => ({ value: `t:${id}`, text: `TB ${name(id)}` }));
});
const patchOptions = computed(() =>
  inputs.value.flatMap((i) =>
    Array.from({ length: Math.max(i.channels || 0, 2) }, (_, c) => ({ value: `${i.input}:${c + 1}`, text: `${inputName(i)}·${c + 1}`, dim: !i.channels || c >= i.channels })),
  ),
);
// Buses, direct outs and virtual outputs as inputs (D1); a loop is greyed out and refused by the server.
const signalGroups = computed(() => signalSources(s.value.id));
const patchState = (set, ch) => (set === "b" ? s.value.patch_b_state : s.value.patch_state)?.[ch] || (patchOf(set)[ch] ? "ok" : "unpatched");
// The worst state of all channels of the strip's own set, for its button.
const overall = computed(() => (ownPatch.value.some((_, ch) => patchState(own.value, ch) === "missing") ? "missing" : patchState(own.value, 0)));

// Linked, per set (B's choice under its own key).
const linkKey = (set) => `console.link.${s.value.id}${set === "b" ? ".b" : ""}`;
const linkChoice = ref({ a: stored(linkKey("a"), ""), b: stored(linkKey("b"), "") });
watch(
  () => s.value.id,
  () => (linkChoice.value = { a: stored(linkKey("a"), ""), b: stored(linkKey("b"), "") }),
);
const linked = (set) => {
  const patch = patchOf(set);
  if (patch.length < 2) return false;
  const choice = linkChoice.value[set];
  return choice ? choice === "1" : isLinked(patch, inputChannels.value);
};
function setLinked(set, on) {
  linkChoice.value = { ...linkChoice.value, [set]: on ? "1" : "0" };
  store(linkKey(set), linkChoice.value[set]);
}
function setLinkedFirst(set, value) {
  const n = patchOf(set).length;
  // A talkback mic is mono: on the first channel only.
  const point = pointOf(value);
  const patch = point && "talkback" in point ? [point, ...Array(n - 1).fill(null)] : linkedPatch(n, point, inputChannels.value);
  patchSignal(s.value.id, { [field(set)]: patch });
}
function pick(set, ch, value) {
  if (ch === 0 && linked(set)) setLinkedFirst(set, value);
  else setPatch(set, ch, value);
}
// The mono strip's select: its entry "A/B inputs…" opens the dialog.
function pickOwn(ev) {
  if (ev.target.value === "__ab") {
    ev.target.value = patchValue(ownPatch.value[0]);
    open.value = true;
  } else setPatch(own.value, 0, ev.target.value);
}
// The input sets (B5): switch, add a B set (unpatched), remove it (only while A is heard).
const setHeard = (set) => patchSignal(s.value.id, { input_set: set });
const addB = () => patchSignal(s.value.id, { patch_b: Array(s.value.patch.length).fill(null) });
const removeB = () => patchSignal(s.value.id, { patch_b: [] });

const labels = computed(() => channelLabels(s.value.format));
const chLabel = (ch) => labels.value[ch] || String(ch + 1);
const inputText = (p) => {
  const i = inputs.value.find((x) => x.input === p.input);
  return `${i ? inputName(i) : `Input ${p.input}`}·${p.channel}`;
};
const patchText = (p) => (!p ? "—" : "talkback" in p ? `TB ${p.talkback}` : "input" in p ? inputText(p) : signalPatchText(p));
</script>

<template>
  <div class="patch" :class="{ ab: hasB && !set }">
    <select
      v-if="s.patch.length === 1 && !set"
      :class="patchState(own, 0)"
      :value="patchValue(ownPatch[0])"
      :aria-label="`${s.name} input`"
      :title="`input${hasB ? ` ${own.toUpperCase()}` : ''}: ${patchState(own, 0)}`"
      @change="pickOwn"
    >
      <option value="">—</option>
      <option v-for="o in patchOptions" :key="o.value" :value="o.value">{{ o.text }}</option>
      <option v-for="o in talkOptions" :key="o.value" :value="o.value">{{ o.text }}</option>
      <optgroup v-for="g in signalGroups" :key="g.label" :label="g.label">
        <option v-for="o in g.points" :key="o.value" :value="o.value" :disabled="o.disabled" :title="o.title">{{ o.text }}</option>
      </optgroup>
      <option value="__ab">A/B inputs…</option>
    </select>
    <button
      v-else
      class="patchbtn"
      :class="overall"
      :aria-label="set ? `${s.name} input ${set.toUpperCase()}` : `${s.name} input`"
      :data-set="own"
      :title="`${hasB ? `${own.toUpperCase()}: ` : ''}${chLabel(0)} from ${patchText(ownPatch[0])}${linked(own) ? '; the others follow' : ''}: click for every channel`"
      @click="open = true"
    >
      <span>{{ set ? `${set.toUpperCase()}: ` : "" }}{{ set === "b" && !hasB ? "none" : patchText(ownPatch[0]) }}</span><span class="more">{{ linked(own) ? "→" : "…" }}</span>
    </button>
    <button
      v-if="hasB && !set"
      class="abbtn"
      :class="{ b: heard === 'b' }"
      :data-input-set="heard"
      :aria-label="`${s.name} input set`"
      :title="`input set ${heard.toUpperCase()} is heard: click for ${heard === 'a' ? 'B' : 'A'} (crossfades)`"
      @click="setHeard(heard === 'a' ? 'b' : 'a')"
    >
      {{ heard.toUpperCase() }}
    </button>

    <Modal v-if="open" :title="`Input: ${s.name}`" wide @close="open = false">
      <div class="abrow" role="group" aria-label="Input set heard">
        <span>Heard:</span>
        <button v-for="x in ['a', 'b']" :key="x" class="btn small" :class="heard === x ? '' : 'secondary'" :aria-pressed="heard === x" :disabled="x === 'b' && !hasB" @click="setHeard(x)">
          {{ x.toUpperCase() }}
        </button>
        <span class="spacer"></span>
        <button v-if="!hasB" class="btn small secondary" title="a second patch, prepared beside A; the A/B switch crossfades between them" @click="addB">Add B input set</button>
        <button v-else class="btn small secondary" :disabled="heard === 'b'" :title="heard === 'b' ? 'switch to A first' : 'remove the B input set'" @click="removeB">Remove B set</button>
      </div>
      <section v-for="set_ in sets" :key="set_" class="patchset" :data-patch-set="set_">
        <h4 v-if="hasB">
          Input {{ set_.toUpperCase() }} <span v-if="heard === set_" class="muted small">(heard)</span>
        </h4>
        <template v-if="patchOf(set_).length">
          <label v-if="patchOf(set_).length > 1" class="check linkck" title="choose the first channel; the others follow in order, into the next inputs"
            ><input type="checkbox" :checked="linked(set_)" :aria-label="`${s.name} link channels${set_ === 'b' ? ' B' : ''}`" @change="setLinked(set_, $event.target.checked)" /> Link: the first channel chooses, the others follow in order</label
          >
          <div class="patchgrid">
            <label v-for="(p, ch) in patchOf(set_)" :key="ch" class="patchcell" :class="{ follows: linked(set_) && ch > 0 }">
              <span class="chl">{{ chLabel(ch) }}</span>
              <select
                :class="patchState(set_, ch)"
                :value="patchValue(p)"
                :disabled="linked(set_) && ch > 0"
                :aria-label="`${s.name} channel ${ch + 1} input${set_ === 'b' ? ' B' : ''}`"
                :title="`channel ${ch + 1} (${chLabel(ch)}): ${patchState(set_, ch)}`"
                @change="pick(set_, ch, $event.target.value)"
              >
                <option value="">—</option>
                <option v-for="o in patchOptions" :key="o.value" :value="o.value">{{ o.text }}</option>
                <option v-for="o in talkOptions" :key="o.value" :value="o.value">{{ o.text }}</option>
                <optgroup v-for="g in signalGroups" :key="g.label" :label="g.label">
                  <option v-for="o in g.points" :key="o.value" :value="o.value" :disabled="o.disabled" :title="o.title">{{ o.text }}</option>
                </optgroup>
              </select>
            </label>
          </div>
        </template>
        <p v-else class="note">No B input set yet.</p>
      </section>
      <div class="actions"><button class="btn secondary" @click="open = false">Close</button></div>
    </Modal>
  </div>
</template>

<style scoped>
.patch.ab > select,
.patch.ab > .patchbtn {
  flex: 1 1 0;
  width: auto;
  min-width: 0;
}
.abbtn {
  flex: 0 0 auto;
  background: var(--panel2);
  border: 1px solid var(--border);
  border-radius: 4px;
  color: var(--text);
  font-size: 0.68rem;
  font-weight: 700;
  padding: 0 0.3rem;
  cursor: pointer;
  font-family: inherit;
}
.abbtn.b {
  border-color: var(--accent);
  color: var(--accent);
}
.abrow {
  display: flex;
  align-items: center;
  gap: 0.35rem;
  margin-bottom: 0.4rem;
}
.abrow .spacer {
  flex: 1;
}
.patchset h4 {
  margin: 0.4rem 0 0.2rem;
  font-size: 0.8rem;
}
</style>
