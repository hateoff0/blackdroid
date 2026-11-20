<script setup lang="ts">
import { computed } from "vue";
import { AlertTriangle, Circle, CircleCheck, Loader2, Snowflake } from "@lucide/vue";
import type { InstanceState } from "@/api/generated";
import type { MessageKey } from "@/lib/i18n";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ state: InstanceState; class?: string }>();
const settings = useSettingsStore();

const icon = computed(() => {
  switch (props.state) {
    case "running":
      return CircleCheck;
    case "starting":
    case "stopping":
      return Loader2;
    case "frozen":
      return Snowflake;
    case "broken":
      return AlertTriangle;
    default:
      return Circle;
  }
});

const tone = computed(() => {
  switch (props.state) {
    case "running":
      return "text-emerald-600 dark:text-emerald-400";
    case "starting":
    case "stopping":
      return "text-amber-600 dark:text-amber-400";
    case "broken":
      return "text-destructive";
    case "frozen":
      return "text-sky-600 dark:text-sky-400";
    default:
      return "text-muted-foreground";
  }
});

const label = computed(() => settings.t(`instance.state.${props.state}` as MessageKey));
</script>

<template>
  <span class="inline-flex items-center gap-1.5 text-xs font-medium" :class="[tone, props.class]">
    <component
      :is="icon"
      class="size-3.5 shrink-0"
      :class="{ 'animate-spin': state === 'starting' || state === 'stopping' }"
    />
    {{ label }}
  </span>
</template>
