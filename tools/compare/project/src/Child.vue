<script setup lang="ts">
import type { User } from "./lib";

/** A row with one user. */
const props = withDefaults(defineProps<{ user: User; size?: "small" | "large"; isActive?: boolean }>(), {
  size: "small",
});
const emit = defineEmits<{ select: [user: User]; close: [] }>();
const open = defineModel<boolean>("open");
</script>

<template>
  <div class="row" :class="{ active: props.isActive }" @click="emit('select', user)">
    {{ user.name }} {{ size }} {{ open }}
    <slot name="extra" :user="user" />
    <slot />
  </div>
</template>

<style scoped>
.row {
  color: red;
}
.active {
  font-weight: bold;
}
</style>
