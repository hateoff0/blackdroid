<script setup lang="ts">
import type { Component } from "vue";

defineProps<{ icon: Component; title: string; body?: string }>();
</script>

<template>
  <div class="flex flex-col items-center rounded-xl border border-dashed px-6 py-14 text-center">
    <component :is="icon" class="size-10 text-muted-foreground/60" />
    <p class="mt-4 font-medium">{{ title }}</p>
    <p v-if="body" class="mt-1 max-w-md text-sm text-muted-foreground">{{ body }}</p>
    <div v-if="$slots.action" class="mt-5 flex justify-center">
      <slot name="action" />
    </div>
  </div>
</template>
