<script setup>
// A dynamics node's gain-reduction bar on a strip, read from the live meters here (not in the strip):
// the meters arrive 25 times a second, and only this bar redraws, not the whole strip.
import { computed } from "vue";
import { live } from "../store.js";

const props = defineProps({
  signal: { type: String, required: true },
  node: { type: String, required: true },
  titled: { type: Boolean, default: false }, // the value as the bar's tooltip
});
const gr = computed(() => live.meters[props.signal]?.nodes?.[props.node]?.gain_reduction_db || 0);
</script>

<template>
  <span class="gr" :title="titled ? `gain reduction ${gr.toFixed(1)} dB` : undefined"><span :style="{ width: `${Math.min(100, (gr / 20) * 100)}%` }"></span></span>
</template>
