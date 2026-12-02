<script setup>
// A VCA (§9): its fader (added to every member's, nested VCAs included), its mute (mutes the members without
// touching their mute buttons), PFL and AFL of all members, and spill: the console shows only its members.
// 1.7.0: the same rows as a strip (A3), so its fader and buttons line up with theirs; its ⋮ menu assigns
// strips, buses and VCAs to it (A12) and opens the VCA and mute group settings.
import { computed, ref } from "vue";
import CheckModal from "./CheckModal.vue";
import PopMenu from "./PopMenu.vue";
import VFader from "./VFader.vue";
import { consoleUi } from "../consoleui.js";
import { buses, patchVca, soloed, spill, strips, toggleSolo, vcaSignals, vcas, vcasAbove } from "../store.js";

const props = defineProps({
  vca: { type: Object, required: true },
  // In the vca widget: spill toggles the member strips beside it.
  compact: { type: Boolean, default: false },
});
const emit = defineEmits(["spill"]);
const v = computed(() => props.vca);
const members = computed(() => vcaSignals(v.value.id));
const above = computed(() => vcasAbove(v.value.id));
const spilled = computed(() => spill.vca === v.value.id);
function toggleSpill() {
  spill.vca = spilled.value ? null : v.value.id;
  emit("spill", spill.vca);
}

// The menu (A12): "Assign channels" ticks its members (strips, buses, other VCAs: nested).
const menu = ref(false);
const menuBtn = ref(null);
const assigning = ref(false);
const items = computed(() => [
  ...[...strips.value, ...buses.value].map((x) => ({ id: x.id, name: x.name, checked: v.value.members.includes(x.id) })),
  ...vcas.value.filter((o) => o.id !== v.value.id).map((o) => ({ id: o.id, name: `VCA ${o.name}`, checked: v.value.members.includes(o.id), title: "nested VCA" })),
]);
function assign(changes) {
  const set = new Set(v.value.members);
  for (const [id, on] of Object.entries(changes)) on ? set.add(id) : set.delete(id);
  patchVca(v.value.id, { members: [...set] });
  assigning.value = false;
}
function pick(what) {
  menu.value = false;
  if (what === "assign") assigning.value = true;
  else consoleUi.panel = "groups";
}
</script>

<template>
  <section class="strip vca" :class="{ muted: v.mute }" :style="{ '--colour': v.colour || 'var(--border)' }" :data-vca="v.id">
    <div class="shead">
      <div class="sfmt">
        <span class="fmt">VCA · {{ members.length }}<span v-if="above.length" :title="`inside ${above.map((x) => x.name).join(', ')}`"> ↑{{ above.length }}</span><span v-if="v.recall_safe" class="safe" title="recall-safe"> S</span></span>
        <div v-if="!compact" class="sicons">
          <button ref="menuBtn" class="sicon" :aria-label="`${v.name} menu`" :aria-expanded="menu" title="assign channels, settings" @click="menu = !menu">
            <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="5" r="2" /><circle cx="12" cy="12" r="2" /><circle cx="12" cy="19" r="2" /></svg>
          </button>
          <PopMenu v-if="menu" :anchor="menuBtn" :label="v.name" @close="menu = false">
            <div class="menulist" role="menu" data-vca-menu :aria-label="v.name">
              <div class="menuhead">VCA {{ v.name }}</div>
              <button role="menuitem" @click="pick('assign')">Assign channels…</button>
              <button role="menuitem" title="names, colours, recall-safe, remove; mute groups" @click="pick('edit')">VCAs and mute groups…</button>
            </div>
          </PopMenu>
        </div>
      </div>
    </div>
    <div class="upper vcamembers muted small">
      <button class="btn small spill" :class="spilled ? '' : 'secondary'" :aria-pressed="spilled" :aria-label="`Spill ${v.name}`" @click="toggleSpill">Spill</button>
      <span v-for="m in members.slice(0, 8)" :key="m">{{ m }}</span>
      <span v-if="members.length > 8">+{{ members.length - 8 }}</span>
      <span v-if="!members.length">no members</span>
    </div>
    <div v-if="!compact" class="panrow"></div>
    <div class="solo">
      <button class="btn small" :class="soloed[v.id] === 'pfl' ? 'pfl' : 'secondary'" :aria-pressed="soloed[v.id] === 'pfl'" :aria-label="`PFL ${v.name}`" title="PFL of every member" @click="toggleSolo(v.id, 'pfl')">PFL</button>
      <button v-if="!compact" class="btn small" :class="soloed[v.id] === 'afl' ? 'pfl' : 'secondary'" :aria-pressed="soloed[v.id] === 'afl'" :aria-label="`AFL ${v.name}`" title="AFL of every member" @click="toggleSolo(v.id, 'afl')">AFL</button>
    </div>
    <div class="muterow">
      <button class="btn mute" :class="v.mute ? 'danger' : 'secondary'" :aria-pressed="v.mute" :aria-label="`Mute ${v.name}`" @click="patchVca(v.id, { mute: !v.mute })">Mute</button>
    </div>
    <div v-if="!compact" class="staterow"></div>
    <div class="faderrow">
      <VFader :value="v.fader_db" :label="`${v.name} VCA fader`" :colour="v.colour || ''" @change="(x) => patchVca(v.id, { fader_db: x })" />
    </div>
    <div v-if="!compact" class="sfoot muted small">&nbsp;</div>
    <button class="sname" :aria-pressed="spilled" :title="`${v.name} (${v.id}): ${members.length} members; spill them on the console`" @click="toggleSpill">
      <span class="nm">{{ v.name }}</span>
    </button>
    <CheckModal v-if="assigning" :title="`Assign channels to ${v.name}`" :items="items" empty="No strip or bus." @close="assigning = false" @ok="assign" />
  </section>
</template>
