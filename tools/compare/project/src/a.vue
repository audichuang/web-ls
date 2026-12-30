<script setup lang="ts">
import { computed, ref } from "vue";
import Child from "./Child.vue";
import { users } from "./lib";
const count = ref(1);
const twice = computed(() => count.value * 2);
</script>

<template>
  <Child v-for="user in users" :key="user.id" :user="user" @select="(u) => (count = u.id)">
    <template #extra="{ user: own }">{{ own.name }} 日本</template>
    <b v-if="count > 1" class="card p-4">{{ twice.toFixed() }}</b>
    <i v-else @click.prevent="count++">{{ count }}</i>
  </Child>
</template>

<style scoped lang="scss">
.card { &:hover { color: v-bind(count); } }
</style>
