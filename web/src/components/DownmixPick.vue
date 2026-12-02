<script setup>
// The down-mix preset of a bus, monitor or direct out (C8, 1.7.0): the mix's default unless another
// preset is picked here. Only a choice: the presets themselves are edited in Settings.
import { computed } from "vue";
import { live } from "../store.js";

defineProps({
  value: { type: String, default: null },
  label: { type: String, default: "Down-mix preset" },
});
const emit = defineEmits(["change"]);
const presets = computed(() => live.mix?.settings?.downmixes || []);
const def = computed(() => live.mix?.settings?.downmix_set || "");
const defName = computed(() => presets.value.find((d) => d.id === def.value)?.name || "—");
</script>

<template>
  <select :value="value && value !== def ? value : ''" :aria-label="label" data-downmix-pick @change="emit('change', $event.target.value || null)">
    <option value="">Default ({{ defName }})</option>
    <option v-for="d in presets.filter((p) => p.id !== def)" :key="d.id" :value="d.id">{{ d.name }}</option>
  </select>
</template>
