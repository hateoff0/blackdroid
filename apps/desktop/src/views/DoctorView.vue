<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { isTauri } from "@tauri-apps/api/core";
import { Check, Copy, RefreshCw, X } from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";

const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();
const copied = ref(false);

const failed = computed(() => host.issues.length);

async function copy(): Promise<void> {
  const report = {
    daemon: daemon.daemon,
    doctor: host.doctor,
    gpu: host.gpu,
  };
  await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
  copied.value = true;
  setTimeout(() => (copied.value = false), 1500);
}

onMounted(() => {
  void daemon.refresh();
  if (isTauri()) void host.load(true);
});
</script>

<template>
  <section class="mx-auto max-w-4xl space-y-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("doctor.title") }}</h1>
        <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("doctor.subtitle") }}</p>
      </div>
      <div class="flex gap-2">
        <Button variant="outline" size="sm" :disabled="host.loading" @click="host.load(true)">
          <RefreshCw :class="{ 'animate-spin': host.loading }" />
          {{ settings.t("common.refresh") }}
        </Button>
        <Button variant="outline" size="sm" @click="copy">
          <Copy />
          {{ copied ? settings.t("common.copied") : settings.t("doctor.copyReport") }}
        </Button>
      </div>
    </header>

    <ErrorBanner v-if="daemon.error" :message="daemon.error" />
    <ErrorBanner v-if="host.error" :message="host.error" />

    <Card size="sm">
      <CardHeader>
        <CardTitle class="flex items-center justify-between gap-3">
          {{ settings.t("doctor.host") }}
          <Badge v-if="host.doctor" :variant="failed ? 'destructive' : 'secondary'">
            {{ failed ? settings.t("doctor.checksFail", { n: failed }) : settings.t("doctor.checksPass") }}
          </Badge>
        </CardTitle>
      </CardHeader>
      <CardContent>
        <div v-if="host.loading && !host.doctor" class="space-y-2">
          <Skeleton v-for="index in 5" :key="index" class="h-8 w-full" />
        </div>
        <p v-else-if="!host.doctor" class="text-sm text-muted-foreground">
          {{ settings.t("doctor.unavailable") }}
        </p>
        <div v-else class="divide-y">
          <div
            v-for="check in host.doctor.checks"
            :key="check.name"
            class="flex items-start gap-3 py-2 first:pt-0 last:pb-0"
          >
            <span
              class="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full"
              :class="check.ok ? 'bg-emerald-500/10 text-emerald-600 dark:text-emerald-400' : 'bg-destructive/10 text-destructive'"
            >
              <component :is="check.ok ? Check : X" class="size-3" />
            </span>
            <div class="min-w-0 flex-1">
              <p class="font-mono text-xs font-medium">{{ check.name }}</p>
              <p class="truncate text-xs text-muted-foreground">{{ check.detail }}</p>
              <p v-if="!check.ok" class="mt-0.5 text-xs text-muted-foreground">
                {{ settings.t("doctor.remedy", { text: check.remedy }) }}
              </p>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <div class="grid gap-4 md:grid-cols-2">
      <Card size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("doctor.gpu") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-3 text-sm">
          <div>
            <p class="text-xs text-muted-foreground">{{ settings.t("doctor.renderers") }}</p>
            <p v-if="!host.gpu?.renderers.length" class="text-muted-foreground">{{ settings.t("common.none") }}</p>
            <ul v-else class="mt-1 space-y-0.5">
              <li v-for="renderer in host.gpu.renderers" :key="renderer.node" class="font-mono text-xs">
                {{ renderer.node }}
                <span class="text-muted-foreground">· {{ renderer.driver ?? settings.t("common.unknown") }}</span>
              </li>
            </ul>
          </div>
          <div v-if="host.gpu">
            <p class="text-xs text-muted-foreground">{{ settings.t("doctor.recommended") }}</p>
            <p class="mt-0.5 flex flex-wrap items-center gap-2">
              <Badge v-if="host.gpu.recommended">{{ host.gpu.recommended }}</Badge>
              <span v-else class="text-muted-foreground">{{ settings.t("common.none") }}</span>
              <span class="text-xs text-muted-foreground">{{ host.gpu.recommended_reason }}</span>
            </p>
          </div>
          <div v-if="host.gpu">
            <p class="text-xs text-muted-foreground">{{ settings.t("doctor.modes") }}</p>
            <ul class="mt-1 space-y-1">
              <li v-for="mode in host.gpu.modes" :key="mode.mode" class="text-xs">
                <span class="font-mono">{{ mode.mode }}</span>
                <Badge :variant="mode.state === 'ready' ? 'secondary' : 'outline'" class="ml-1">
                  {{ mode.state }}
                </Badge>
                <span class="ml-1 text-muted-foreground">{{ mode.detail }}</span>
              </li>
            </ul>
          </div>
        </CardContent>
      </Card>

      <Card size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("doctor.daemon") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-2.5 text-sm">
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("doctor.version") }}</span>
            <span class="font-mono text-xs">{{ daemon.daemon?.version ?? "—" }}</span>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("doctor.protocol") }}</span>
            <span class="font-mono text-xs">{{ daemon.daemon?.protocol ?? "—" }}</span>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("doctor.pid") }}</span>
            <span class="font-mono text-xs">{{ daemon.daemon?.pid ?? "—" }}</span>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("doctor.methods") }}</span>
            <span class="font-mono text-xs">{{ daemon.daemon?.features.length ?? "—" }}</span>
          </div>
          <div class="space-y-1">
            <p class="text-muted-foreground">{{ settings.t("doctor.socket") }}</p>
            <p class="break-all font-mono text-xs">{{ host.doctor?.socket ?? "$XDG_RUNTIME_DIR/bdroid/bdroidd.sock" }}</p>
          </div>
        </CardContent>
      </Card>
    </div>
  </section>
</template>
