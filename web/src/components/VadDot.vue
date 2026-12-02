<script setup>
// A strip's voice-activity dot, read from the live meters here (not in the strip): only the dot redraws
// at the meter rate.
import { computed } from "vue";
import { live } from "../store.js";

const props = defineProps({ signal: { type: String, required: true } });
const vad = computed(() => live.vad[props.signal] || null);
</script>

<template>
  <span v-if="vad" class="vad" :class="{ on: vad.active }" :title="`voice activity: ${vad.active ? 'speech' : 'no speech'}, probability ${vad.probability.toFixed(2)}`" :data-vad="vad.active ? 'speech' : 'quiet'"> ●</span>
</template>
