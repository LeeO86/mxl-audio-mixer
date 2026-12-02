<script setup>
// A dialog to tick several entries and confirm with OK (1.7.0 A6, A7, A10–A12, A15). `items`: [{ id, name,
// checked (true, false, or null: some of several), disabled, title, note }]. OK emits the entries the operator
// changed, as { id: true | false }; an entry left as it was (also a "some" one) is not in it. Extra buttons
// go in the `actions` slot, extra content (a "New …" field) in the default slot.
import { ref } from "vue";
import Modal from "./Modal.vue";

const props = defineProps({
  title: { type: String, required: true },
  items: { type: Array, required: true },
  empty: { type: String, default: "Nothing to pick." },
});
const emit = defineEmits(["ok", "close"]);

// The ticks as the dialog opened, and as the operator leaves them: id → true | false | null.
const first = Object.fromEntries(props.items.map((i) => [i.id, i.checked]));
const ticks = ref({ ...first });
function ok() {
  const changes = {};
  for (const i of props.items) if (!i.disabled && ticks.value[i.id] !== null && ticks.value[i.id] !== first[i.id]) changes[i.id] = ticks.value[i.id];
  emit("ok", changes);
}
</script>

<template>
  <Modal :title="props.title" @close="emit('close')">
    <div class="checklist" data-checklist>
      <label v-for="i in props.items" :key="i.id" class="check" :class="{ dim: i.disabled }" :title="i.title || ''" :data-pick="i.id">
        <input
          type="checkbox"
          :checked="ticks[i.id] === true"
          :indeterminate.prop="ticks[i.id] === null"
          :disabled="i.disabled"
          :aria-label="i.name"
          @change="ticks[i.id] = $event.target.checked"
        />
        <span>{{ i.name }}</span><span v-if="i.note" class="muted small"> {{ i.note }}</span>
      </label>
      <div v-if="!props.items.length" class="empty">{{ props.empty }}</div>
    </div>
    <slot />
    <div class="actions">
      <slot name="actions" />
      <span class="spacer"></span>
      <button class="btn secondary" @click="emit('close')">Cancel</button>
      <button class="btn" data-ok @click="ok">OK</button>
    </div>
  </Modal>
</template>
