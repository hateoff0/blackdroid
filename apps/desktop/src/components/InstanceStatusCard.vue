<script setup lang="ts">
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import WindowBadge from "@/components/WindowBadge.vue";
import type { InstanceLiveStatus, InstanceSummary } from "@/api/generated";
import { useSettingsStore } from "@/stores/settings";

defineProps<{ instance: InstanceSummary; status: InstanceLiveStatus | null }>();

const settings = useSettingsStore();
</script>

<template>
  <Card size="sm">
    <CardHeader>
      <CardTitle>{{ settings.t("instance.section.status") }}</CardTitle>
    </CardHeader>
    <CardContent class="space-y-2.5">
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.boot") }}</span>
        <span v-if="status">{{ status.boot_completed ? settings.t("instance.yes") : settings.t("instance.no") }}</span>
        <Skeleton v-else class="h-4 w-16" />
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.foreground") }}</span>
        <span class="truncate font-mono text-xs">{{ status?.foreground ?? "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-3">
        <span class="text-muted-foreground">{{ settings.t("instance.field.window") }}</span>
        <WindowBadge :instance="instance" />
      </div>
    </CardContent>
  </Card>
</template>
