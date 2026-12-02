<script setup>
// The menu of a strip or bus (1.6.0 B5–B11; 1.7.0 A1, A6–A11, A13, A15): next to its ⋮ button (PopMenu).
// Its format and routing (the strip's own dialogs, `choose`), copy its settings, its auto-mix, VCAs and
// mute groups, MIDI learn and the MIDI devices, the meter scale, auto and operations, a new strip or bus,
// delete. With several selected, the actions run on all of them (B1). Without a signal (an empty console),
// only what makes sense then: a new strip or bus, the meters. The gear opens the processing.
import { computed, ref } from "vue";
import CheckModal from "./CheckModal.vue";
import Modal from "./Modal.vue";
import PopMenu from "./PopMenu.vue";
import { api } from "../api.js";
import { SCALES } from "../dsp.js";
import { copyBody } from "../link.js";
import { startLearn } from "../midi.js";
import { consoleUi } from "../consoleui.js";
import { act, automixOf, automixes, buses, isBus, linkedWith, live, muteGroups, patchAutomix, patchBatch, selection, signalOf, strips, vcas } from "../store.js";

const props = defineProps({
  signal: { type: Object, default: null },
  bus: { type: Boolean, default: false },
  anchor: { type: Object, default: null }, // the ⋮ button
});
const emit = defineEmits(["close", "choose"]);

const s = computed(() => props.signal);
const kind = computed(() => (props.bus ? "bus" : "strip"));
// The selected signals this menu acts on (it, or every selected one when it is one of them).
const group = computed(() => (s.value ? linkedWith(s.value.id).filter((id) => signalOf(id)) : []));
const others = computed(() => Math.max(0, group.value.length - 1));
const title = computed(() => {
  if (!s.value) return props.bus ? "Buses" : "Strips";
  return others.value ? `${s.value.name} and ${others.value} more selected` : s.value.name;
});
const step = ref("menu"); // "menu", "copy", "automix", "vca", "group"

function choose(what) {
  emit("choose", what);
  emit("close");
}
function panel(what) {
  consoleUi.panel = what;
  emit("close");
}
function add() {
  consoleUi.add = kind.value;
  emit("close");
}
function learn() {
  startLearn({ signal: s.value.id, param: "fader" });
  emit("close");
}

// Copy (B11, A15): every setting and the processing, not the label, to the ticked signals of its kind or to
// the selected ones (the source may be outside the selection), in one request.
const copyItems = computed(() =>
  (props.bus ? buses.value : strips.value).filter((x) => x.id !== s.value?.id).map((x) => ({ id: x.id, name: x.name, checked: false })),
);
const selectedTargets = computed(() => selection.ids.filter((id) => id !== s.value?.id && signalOf(id) && isBus(id) === props.bus));
function copyTo(ids) {
  const signals = {};
  for (const id of ids) {
    const to = signalOf(id);
    if (to) signals[id] = copyBody(s.value, to);
  }
  if (!Object.keys(signals).length) return;
  patchBatch({ signals });
  live.notice = `Settings of ${s.value.name} copied to ${ids.map((id) => signalOf(id)?.name || id).join(", ")}.`;
  emit("close");
}
const copyTicked = (changes) => copyTo(Object.keys(changes).filter((id) => changes[id]));

// Auto-mix (B7, A8): the strips join one auto-mix (and leave any other) or none; "Add auto-mix" makes a new
// one with them at once; "Show overview" opens the auto-mix dialog.
const amStrips = computed(() => group.value.filter((id) => !isBus(id)));
const current = computed(() => {
  const ams = new Set(amStrips.value.map((id) => automixOf(id)?.id || ""));
  return ams.size === 1 ? [...ams][0] : null; // null: mixed
});
function leaveOthers(keep) {
  const ids = new Set(amStrips.value);
  for (const a of automixes.value) {
    if (a.id === keep) continue;
    const kept = a.members.filter((m) => !ids.has(m.signal));
    if (kept.length !== a.members.length) patchAutomix(a.id, { members: kept });
  }
}
function assign(amId) {
  leaveOthers(amId);
  const a = automixes.value.find((x) => x.id === amId);
  if (a) patchAutomix(a.id, { members: [...a.members.filter((m) => !amStrips.value.includes(m.signal)), ...amStrips.value.map((signal) => a.members.find((m) => m.signal === signal) || { signal, weight_db: 0, bypass: false })] });
  emit("close");
}
async function newAutomix() {
  leaveOthers("");
  const members = amStrips.value.map((signal) => ({ signal, weight_db: 0, bypass: false }));
  const r = await act(() => api.post("/api/v1/automixes", { members }));
  if (r) live.notice = `Auto-mix ${r.name || r.id} added with ${amStrips.value.map((id) => signalOf(id)?.name || id).join(", ")}.`;
  emit("close");
}

// VCAs (A10) and mute groups (A11): a tick per VCA or group, ticked when every selected one is in it; "New"
// makes one with them.
const tickOf = (list) => {
  const n = group.value.filter((id) => list.includes(id)).length;
  return n === 0 ? false : n === group.value.length ? true : null;
};
const vcaItems = computed(() => vcas.value.map((v) => ({ id: v.id, name: v.name, checked: tickOf(v.members) })));
const groupItems = computed(() => muteGroups.value.map((g) => ({ id: g.id, name: g.name, checked: tickOf(g.members) })));
const toggled = (members, on) => (on ? [...members, ...group.value.filter((id) => !members.includes(id))] : members.filter((id) => !group.value.includes(id)));
async function setMembers(path, list, changes) {
  for (const [id, on] of Object.entries(changes)) {
    const x = list.find((y) => y.id === id);
    if (x) await act(() => api.patch(`${path}/${encodeURIComponent(id)}`, { members: toggled(x.members, on) }));
  }
  emit("close");
}
const newName = ref("");
async function createWith(path, what) {
  const body = { members: [...group.value] };
  if (newName.value.trim()) body.name = newName.value.trim();
  const r = await act(() => api.post(path, body));
  if (r) live.notice = `${what} ${r.name || r.id} added with ${group.value.map((id) => signalOf(id)?.name || id).join(", ")}.`;
  emit("close");
}
</script>

<template>
  <PopMenu v-if="step === 'menu'" :anchor="props.anchor" :label="title" @close="emit('close')">
    <div class="menulist" role="menu" data-strip-menu :aria-label="title">
      <div class="menuhead">{{ title }}</div>
      <p v-if="others" class="note">The actions run on all {{ group.length }} selected.</p>
      <template v-if="s">
        <button role="menuitem" @click="choose('format')">Format…</button>
        <button role="menuitem" @click="choose('send-to')">Send to BUS…</button>
        <button v-if="bus" role="menuitem" @click="choose('receive-from')">Receive from…</button>
        <button v-if="bus" role="menuitem" @click="choose('subgroup')">{{ s.subgroup ? "Plain bus…" : "Subgroup…" }}</button>
        <button role="menuitem" @click="step = 'copy'">Copy settings…</button>
        <button v-if="!bus" role="menuitem" @click="step = 'automix'">Auto-mix…</button>
        <button role="menuitem" @click="step = 'vca'">Assign VCA…</button>
        <button role="menuitem" @click="step = 'group'">Assign mute group…</button>
        <button role="menuitem" :disabled="others > 0" title="pick its fader, then move a control on the MIDI device" @click="learn">MIDI learn</button>
      </template>
      <button role="menuitem" title="MIDI control surfaces: Mackie Control, MIDI learn" @click="panel('midi')">MIDI devices…</button>
      <div class="menurow">
        <span>Meters</span>
        <select v-model="consoleUi.scale" aria-label="Meter scale">
          <option v-for="(m, k) in SCALES" :key="k" :value="k">{{ m.label }}</option>
        </select>
      </div>
      <button role="menuitem" title="auto-level, ducking, voice detection" @click="panel('auto')">Auto…</button>
      <button role="menuitem" title="group, N-1, link, mix-minus" @click="panel('operations')">Operations…</button>
      <button role="menuitem" @click="add">+ {{ bus ? "Bus" : "Strip" }}…</button>
      <button v-if="s" role="menuitem" class="danger" @click="choose('delete')">Delete…</button>
    </div>
  </PopMenu>

  <CheckModal v-else-if="step === 'copy'" :title="`Copy settings of ${s.name}`" :items="copyItems" :empty="`No other ${kind}.`" @close="emit('close')" @ok="copyTicked">
    <template #actions>
      <button class="btn secondary" data-copy-selected :disabled="!selectedTargets.length" :title="`every setting and the processing go to the selected ${kind === 'bus' ? 'buses' : 'strips'}`" @click="copyTo(selectedTargets)">
        To selected{{ selectedTargets.length ? ` (${selectedTargets.length})` : "" }}
      </button>
    </template>
  </CheckModal>

  <Modal v-else-if="step === 'automix'" :title="others ? `Auto-mix: ${group.length} strips` : `Auto-mix: ${s.name}`" @close="emit('close')">
    <p class="note">A strip is in one gain-sharing auto-mix at most.</p>
    <div class="pickgrid">
      <button class="btn" :class="current === '' ? '' : 'secondary'" data-automix="" @click="assign('')">None</button>
      <button v-for="a in automixes" :key="a.id" class="btn" :class="current === a.id ? '' : 'secondary'" :data-automix="a.id" @click="assign(a.id)">{{ a.name }}</button>
    </div>
    <div class="actions">
      <button class="btn secondary" data-automix-overview @click="panel('automix')">Show overview</button>
      <span class="spacer"></span>
      <button class="btn" data-automix-new @click="newAutomix">Add auto-mix</button>
    </div>
  </Modal>

  <CheckModal v-else-if="step === 'vca'" title="Assign VCA" :items="vcaItems" empty="No VCA yet." @close="emit('close')" @ok="(c) => setMembers('/api/v1/vcas', vcas, c)">
    <div class="row newrow">
      <input v-model="newName" placeholder="name (automatic)" aria-label="New VCA name" />
      <button class="btn secondary" data-new-vca @click="createWith('/api/v1/vcas', 'VCA')">New VCA</button>
    </div>
    <template #actions><button class="btn secondary" title="names, colours, recall-safe, remove" @click="panel('groups')">Edit…</button></template>
  </CheckModal>

  <CheckModal v-else-if="step === 'group'" title="Assign mute group" :items="groupItems" empty="No mute group yet." @close="emit('close')" @ok="(c) => setMembers('/api/v1/mute-groups', muteGroups, c)">
    <div class="row newrow">
      <input v-model="newName" placeholder="name (automatic)" aria-label="New mute group name" />
      <button class="btn secondary" data-new-group @click="createWith('/api/v1/mute-groups', 'Mute group')">New group</button>
    </div>
    <template #actions><button class="btn secondary" title="names, remove" @click="panel('groups')">Edit…</button></template>
  </CheckModal>
</template>
