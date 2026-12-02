<script setup>
// A menu next to the button that opens it (1.7.0 A1): to the button's left, or to its right where there is
// no room on the left; always inside the window (it scrolls when it is taller). A click beside it or
// Escape closes it.
import { nextTick, onMounted, onUnmounted, ref } from "vue";

const props = defineProps({
  anchor: { type: Object, default: null }, // the element that opened it
  label: { type: String, default: "" },
});
const emit = defineEmits(["close"]);
const el = ref(null);
const pos = ref({ left: "-9999px", top: "0px" });

const GAP = 4;
const PAD = 8;
function place() {
  const m = el.value?.getBoundingClientRect();
  if (!m) return;
  const a = props.anchor?.getBoundingClientRect?.() || { left: innerWidth / 2, right: innerWidth / 2, top: innerHeight / 3 };
  let left = a.left - GAP - m.width;
  if (left < PAD) left = a.right + GAP;
  left = Math.max(PAD, Math.min(left, innerWidth - PAD - m.width));
  const top = Math.max(PAD, Math.min(a.top, innerHeight - PAD - m.height));
  pos.value = { left: `${left}px`, top: `${top}px` };
}
function outside(e) {
  if (!el.value?.contains(e.target) && !props.anchor?.contains?.(e.target)) emit("close");
}
const key = (e) => e.key === "Escape" && emit("close");
onMounted(async () => {
  await nextTick();
  place();
  el.value?.querySelector("[role=menuitem]:not(:disabled), select")?.focus({ preventScroll: true });
  window.addEventListener("pointerdown", outside, true);
  window.addEventListener("keydown", key);
  window.addEventListener("resize", place);
  window.addEventListener("scroll", place, true);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", outside, true);
  window.removeEventListener("keydown", key);
  window.removeEventListener("resize", place);
  window.removeEventListener("scroll", place, true);
});
</script>

<template>
  <Teleport to="body">
    <div ref="el" class="popmenu" :style="pos" :aria-label="props.label" data-popmenu>
      <slot />
    </div>
  </Teleport>
</template>
