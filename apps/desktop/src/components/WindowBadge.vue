<script setup lang="ts">
import { computed } from "vue";
import { Monitor, MonitorOff } from "@lucide/vue";
import { Badge } from "@/components/ui/badge";
import type { InstanceSummary } from "@/api/generated";
import type { MessageKey } from "@/lib/i18n";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ instance: InstanceSummary }>();
const settings = useSettingsStore();

const label = computed(() => {
  if (props.instance.display_mode === "headless") return settings.t("instance.window.headless");
  if (props.instance.display_mode === "direct") return settings.t("instance.window.direct");
  if (!props.instance.window) return settings.t("instance.window.none");
  return settings.t(`instance.window.${props.instance.window}` as MessageKey);
});

const offscreen = computed(
  () => props.instance.display_mode === "headless" || props.instance.window !== "open",
);
</script>

<template>
  <Badge variant="outline" class="font-normal text-muted-foreground">
    <component :is="offscreen ? MonitorOff : Monitor" data-icon="inline-start" />
    {{ label }}
  </Badge>
</template>
