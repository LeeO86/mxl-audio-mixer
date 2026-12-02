<script setup>
// The surround panner's position (D5), seen from above: the speakers of its layout on a circle (front at
// the top), the source where it sits. Click or drag anywhere inside the circle (B3, 1.7.0): the angle is
// the azimuth, the distance from the centre the spread: on the circle a point source (0 %), in the centre
// every speaker alike (100 %). The height layouts (5.1.4, 7.1.4) draw their top speakers as round marks at
// their angles, and the height is a vertical slider beside the pad (B4), not a ring. With "LFE only" (B2)
// the dot is dimmed: the main speakers get nothing.
//
// Reusable (A8, the strip's miniature; a send's panner): `node` is any object with `layout`,
// `azimuth_deg` and optionally `elevation_deg`, `spread_pct`, `lfe_only`; `size` in px; `mini` drops the
// labels. It emits `change` with `{ azimuth_deg, spread_pct }` from the pad and `{ elevation_deg }` from
// the height slider (height layouts only).
import { computed, ref } from "vue";

const props = defineProps({
  node: { type: Object, required: true },
  size: { type: Number, default: 160 },
  mini: { type: Boolean, default: false },
});
const emit = defineEmits(["change"]);

const S = 160;
const C = S / 2;
const R = 58;
const BED = {
  "5.1": [["L", -30], ["R", 30], ["C", 0], ["Ls", -110], ["Rs", 110]],
  "7.1": [["L", -30], ["R", 30], ["C", 0], ["Lss", -90], ["Rss", 90], ["Lrs", -150], ["Rrs", 150]],
};
const TOP = [["Ltf", -45], ["Rtf", 45], ["Ltr", -135], ["Rtr", 135]];
const LAYOUTS = {
  "5.1": { bed: BED["5.1"], top: [] },
  "7.1": { bed: BED["7.1"], top: [] },
  "5.1.4": { bed: BED["5.1"], top: TOP },
  "7.1.4": { bed: BED["7.1"], top: TOP },
};
const at = (deg, r = R) => [C + r * Math.sin((deg * Math.PI) / 180), C - r * Math.cos((deg * Math.PI) / 180)];
const layout = computed(() => LAYOUTS[props.node.layout] || LAYOUTS["5.1"]);
const speakers = computed(() => layout.value.bed.map(([label, a]) => ({ label, a, xy: at(a) })));
const tops = computed(() => layout.value.top.map(([label, a]) => ({ label, a, xy: at(a) })));
const height = computed(() => (tops.value.length ? Math.min(90, Math.max(0, props.node.elevation_deg || 0)) : 0));
const spread = computed(() => Math.max(0, Math.min(1, (props.node.spread_pct || 0) / 100)));
const source = computed(() => at(props.node.azimuth_deg || 0, R * (1 - spread.value)));
const label = computed(
  () =>
    `surround position ${props.node.azimuth_deg || 0}°, spread ${Math.round(spread.value * 100)}%${tops.value.length ? `, height ${height.value}°` : ""}${props.node.lfe_only ? ", LFE only" : ""}`,
);

const svg = ref(null);
let dragging = false;
/** The pad position under the pointer: azimuth from the angle, spread from the distance to the centre. */
function placeOf(ev) {
  const r = svg.value.getBoundingClientRect();
  const x = ((ev.clientX - r.left) / r.width) * S - C;
  const y = ((ev.clientY - r.top) / r.height) * S - C;
  const d = Math.min(1, Math.hypot(x, y) / R);
  return { azimuth_deg: Math.round((Math.atan2(x, -y) * 180) / Math.PI), spread_pct: Math.round((1 - d) * 100) };
}
function down(ev) {
  dragging = true;
  ev.currentTarget.setPointerCapture?.(ev.pointerId);
  emit("change", placeOf(ev));
}
function move(ev) {
  if (dragging) emit("change", placeOf(ev));
}
function up() {
  dragging = false;
}
</script>

<template>
  <div class="surroundwrap" :class="{ mini }">
    <svg ref="svg" class="surroundpad" :viewBox="`0 0 ${S} ${S}`" :width="size" :height="size" role="img" :aria-label="label" @pointerdown="down" @pointermove="move" @pointerup="up" @pointercancel="up">
      <title v-if="mini">{{ label }}</title>
      <circle :cx="C" :cy="C" :r="R" class="ring" />
      <line :x1="C" :y1="C - R - 6" :x2="C" :y2="C - R + 6" class="front" />
      <g v-for="s in speakers" :key="s.label" class="spk">
        <rect :x="s.xy[0] - 5" :y="s.xy[1] - 5" width="10" height="10" rx="2" />
        <text v-if="!mini" :x="at(s.a, R + 15)[0]" :y="at(s.a, R + 15)[1] + 3" text-anchor="middle">{{ s.label }}</text>
      </g>
      <g v-for="s in tops" :key="s.label" class="spk top">
        <circle :cx="s.xy[0]" :cy="s.xy[1]" r="4" />
        <text v-if="!mini" :x="at(s.a, R - 12)[0]" :y="at(s.a, R - 12)[1] + 3" text-anchor="middle">{{ s.label }}</text>
      </g>
      <circle :cx="source[0]" :cy="source[1]" :r="mini ? 9 : 6" class="source" :class="{ lfe: node.lfe_only }" data-source />
    </svg>
    <label v-if="tops.length" class="height" :title="`height ${height}° (0° in the bed, 90° in the top layer)`">
      <input type="range" min="0" max="90" step="1" :value="height" aria-label="Height" data-height @input="emit('change', { elevation_deg: Number($event.target.value) })" />
      <span v-if="!mini" class="num">{{ height }}°</span>
    </label>
  </div>
</template>

<style scoped>
.surroundwrap {
  display: flex;
  align-items: center;
  gap: 0.3rem;
  margin-bottom: 0.4rem;
}
.surroundpad {
  display: block;
  touch-action: none;
  cursor: crosshair;
}
.surroundwrap.mini {
  justify-content: center;
  margin: 0 auto;
}
.height {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 0.2rem;
  font-size: 0.75rem;
  color: var(--muted);
}
.height input {
  writing-mode: vertical-lr;
  direction: rtl;
  width: 1.2rem;
  height: 6rem;
  margin: 0;
}
.mini .height input {
  height: 4.5rem;
}
.ring {
  fill: none;
  stroke: var(--border);
}
.front {
  stroke: var(--muted);
  stroke-width: 2;
}
.spk rect {
  fill: var(--panel2);
  stroke: var(--muted);
}
.spk.top circle {
  fill: var(--chip);
  stroke: var(--muted);
}
.spk text {
  font-size: 9px;
  fill: var(--muted);
  pointer-events: none;
}
.source {
  fill: var(--accent);
  pointer-events: none;
}
.source.lfe {
  fill-opacity: 0.3;
}
</style>
