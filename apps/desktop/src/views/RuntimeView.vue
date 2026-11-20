<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { AlertTriangle, RefreshCw } from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import type { RuntimeInfo } from "@/api/generated";
import type { MessageKey } from "@/lib/i18n";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";

const host = useHostStore();
const settings = useSettingsStore();
const busyRuntime = ref<string | null>(null);

async function makeDefault(runtimeId: string): Promise<void> {
  busyRuntime.value = runtimeId;
  await host.setDefaultRuntime(runtimeId);
  busyRuntime.value = null;
}

const groups = computed(() => {
  const map = new Map<string, RuntimeInfo[]>();
  for (const runtime of host.runtimes) {
    const list = map.get(runtime.family) ?? [];
    list.push(runtime);
    map.set(runtime.family, list);
  }
  return [...map.entries()];
});

function familyLabel(family: string): string {
  switch (family) {
    case "stock":
      return settings.t("runtime.family.stock");
    case "nvidia":
      return settings.t("runtime.family.nvidia");
    default:
      return family;
  }
}

onMounted(() => host.load());
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("runtime.title") }}</h1>
        <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("runtime.subtitle") }}</p>
      </div>
      <Button variant="outline" size="sm" :disabled="host.loading" @click="host.load(true)">
        <RefreshCw :class="{ 'animate-spin': host.loading }" />
        {{ settings.t("common.refresh") }}
      </Button>
    </header>

    <ErrorBanner v-if="host.error" :message="host.error" />

    <div v-if="host.loading && !host.runtimes.length" class="grid gap-3 sm:grid-cols-2">
      <Skeleton v-for="index in 4" :key="index" class="h-40 rounded-xl" />
    </div>

    <div v-else-if="!host.runtimes.length" class="rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground">
      {{ settings.t("runtime.empty") }}
    </div>

    <section v-for="[family, runtimes] in groups" :key="family" class="space-y-3">
      <h2 class="text-sm font-medium text-muted-foreground">{{ familyLabel(family) }}</h2>
      <div class="grid gap-3 sm:grid-cols-2">
        <Card v-for="runtime in runtimes" :key="runtime.id" size="sm">
          <CardHeader>
            <CardTitle class="flex flex-wrap items-center gap-2 font-mono text-sm">
              {{ runtime.id }}
              <Badge v-if="runtime.default" variant="default">
                {{ settings.t("runtime.badge.default") }}
              </Badge>
              <Badge v-if="runtime.instances" variant="secondary">
                {{ settings.t("runtime.badge.inUse") }}
              </Badge>
              <Badge v-if="runtime.cached && !runtime.installed" variant="outline">
                {{ settings.t("runtime.badge.cached") }}
              </Badge>
              <Badge v-if="runtime.broken" variant="destructive">
                {{ settings.t("runtime.badge.broken") }}
              </Badge>
              <Badge v-if="!runtime.default && !runtime.instances && !runtime.broken && runtime.installed" variant="outline">
                {{ settings.t("runtime.badge.installed") }}
              </Badge>
            </CardTitle>
          </CardHeader>
          <CardContent class="space-y-2 text-sm">
            <p class="text-muted-foreground">
              {{ settings.t("runtime.meta", { version: runtime.waydroid_version, patches: runtime.patches }) }}
            </p>
            <p class="text-xs text-muted-foreground">{{ runtime.wdn ?? settings.t("common.none") }}</p>
            <div class="flex flex-wrap gap-1">
              <Badge v-for="mode in runtime.modes" :key="mode" variant="outline">{{ mode }}</Badge>
            </div>
            <p v-if="runtime.instances" class="text-xs text-muted-foreground">
              {{ settings.t("runtime.instances", { n: runtime.instances }) }}
            </p>
            <p v-if="runtime.broken" class="flex items-start gap-1.5 text-xs text-destructive">
              <AlertTriangle class="mt-0.5 size-3 shrink-0" />
              {{ runtime.broken }}
            </p>
            <Button
              v-if="runtime.installed && !runtime.default"
              size="sm"
              variant="outline"
              class="w-full"
              :disabled="busyRuntime === runtime.id"
              @click="makeDefault(runtime.id)"
            >
              {{ settings.t("runtime.makeDefault") }}
            </Button>
          </CardContent>
        </Card>
      </div>
    </section>
  </section>
</template>
