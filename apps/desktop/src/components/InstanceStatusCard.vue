<script setup lang="ts">
import { computed } from "vue";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import WindowBadge from "@/components/WindowBadge.vue";
import type { InstanceLiveStatus, InstanceSummary } from "@/api/generated";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ instance: InstanceSummary; status: InstanceLiveStatus | null }>();

const settings = useSettingsStore();

const off = computed(
  () => props.instance.state === "stopped" || props.instance.state === "broken",
);
const boot = computed<"loading" | "off" | "yes" | "no">(() => {
  if (off.value) return "off";
  if (!props.status) return "loading";
  return props.status.boot_completed ? "yes" : "no";
});
</script>

<template>
  <Card size="sm">
    <CardHeader>
      <CardTitle>{{ settings.t("instance.section.status") }}</CardTitle>
    </CardHeader>
    <CardContent class="space-y-2.5">
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.boot") }}</span>
        <Skeleton v-if="boot === 'loading'" class="h-4 w-16" />
        <span v-else-if="boot === 'off'" class="text-muted-foreground">—</span>
        <span v-else>{{ boot === "yes" ? settings.t("instance.yes") : settings.t("instance.no") }}</span>
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.foreground") }}</span>
        <span v-if="off" class="text-muted-foreground">—</span>
        <span v-else class="truncate font-mono text-xs">{{ status?.foreground ?? "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.window") }}</span>
        <WindowBadge :instance="instance" />
      </div>
    </CardContent>
  </Card>
</template>
