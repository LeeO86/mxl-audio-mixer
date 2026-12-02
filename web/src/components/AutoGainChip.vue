<script setup>
// A strip's auto gain (its auto-mix share or duck), read from the live meters here (not in the strip):
// only this chip redraws at the meter rate. Nothing shows for a signal without an auto gain. A click on it
// is the strip's (take the strip out of its auto-mix's sharing and back).
import { computed } from "vue";
import { fmtSigned } from "../api.js";
import { autoGain } from "../store.js";

const props = defineProps({
  signal: { type: String, required: true },
  name: { type: String, default: "" },
  automix: { type: Object, default: null }, // its auto-mix, if any
  bypass: { type: Boolean, default: false }, // out of the auto-mix's sharing
  clickable: { type: Boolean, default: false },
  colour: { type: String, default: "" },
});
const emit = defineEmits(["toggle"]);
const auto = computed(() => autoGain(props.signal));
const title = computed(() => {
  const am = props.automix;
  const g = Number.isFinite(auto.value) ? `${auto.value.toFixed(1)} dB` : "−∞";
  if (!am) return `auto gain ${g} (ducking), after the fader`;
  return props.bypass
    ? `auto-mix ${am.name}: out of the sharing (0 dB); click to take part again`
    : `auto gain ${g} (auto-mix ${am.name}), after the fader; click to take this strip out of the sharing`;
});
</script>

<template>
  <button
    v-if="auto !== undefined"
    class="autogain small"
    :class="{ off: bypass, clickable }"
    :title="title"
    :aria-pressed="automix ? !bypass : undefined"
    :aria-label="`${name} auto gain`"
    :data-auto="Number.isFinite(auto) ? auto.toFixed(1) : '-inf'"
    :style="colour ? { '--am': colour } : null"
    @click="emit('toggle')"
  >
    <span class="gr"><span :style="{ width: `${Math.min(100, (-Math.max(auto, -30) / 30) * 100)}%` }"></span></span>
    <span>{{ bypass ? "off" : Number.isFinite(auto) ? fmtSigned(auto) : "−∞" }}</span>
  </button>
</template>
