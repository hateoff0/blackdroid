<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from "vue";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Check, ChevronRight, Copy, FileArchive, Loader2, MoreHorizontal, RefreshCw, X } from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import type { LogTailResult } from "@/api/generated";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();
const toasts = useToastStore();
const copied = ref(false);
const reportBusy = ref(false);

async function buildBugreport(): Promise<void> {
  if (reportBusy.value) return;
  reportBusy.value = true;
  try {
    const path = await invoke<string>("bugreport");
    toasts.push(settings.t("doctor.bugreportSaved", { path }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    reportBusy.value = false;
  }
}

const failed = computed(() => host.issues.length);
const refreshing = computed(() => host.loading || daemon.loading);

async function refreshAll(): Promise<void> {
  await Promise.all([host.load(true), daemon.refresh()]);
}

function modeState(state: string): string {
  switch (state) {
    case "ready":
      return settings.t("doctor.state.ready");
    case "stale":
      return settings.t("doctor.state.stale");
    case "missing":
      return settings.t("doctor.state.missing");
    case "unavailable":
      return settings.t("doctor.state.unavailable");
    default:
      return state;
  }
}

const daemonLog = ref<LogTailResult | null>(null);
const logLoading = ref(false);
const logError = ref<string | null>(null);
const logBox = ref<HTMLElement | null>(null);

async function loadDaemonLog(): Promise<void> {
  if (logLoading.value) return;
  logLoading.value = true;
  try {
    daemonLog.value = await rpc<LogTailResult>("logs.tail", { rootd: true, shell: false, lines: 300 });
    logError.value = null;
    await nextTick();
    if (logBox.value) logBox.value.scrollTop = logBox.value.scrollHeight;
  } catch (reason) {
    logError.value = errorText(reason);
  } finally {
    logLoading.value = false;
  }
}

async function copy(): Promise<void> {
  const report = {
    daemon: daemon.daemon,
    doctor: host.doctor,
    gpu: host.gpu,
  };
  try {
    await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
    copied.value = true;
    setTimeout(() => (copied.value = false), 1500);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

async function copyLog(): Promise<void> {
  if (!daemonLog.value) return;
  try {
    await navigator.clipboard.writeText(daemonLog.value.lines.join("\n"));
    toasts.push(settings.t("common.copied"));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

function onLogToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !daemonLog.value) void loadDaemonLog();
}

onMounted(() => {
  void daemon.refresh();
  if (isTauri()) void host.load(true);
});
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("doctor.title") }}</h1>
        <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("doctor.subtitle") }}</p>
      </div>
      <div class="flex gap-2">
        <Button variant="outline" size="sm" :disabled="refreshing" @click="refreshAll">
          <RefreshCw :class="{ 'animate-spin': refreshing }" />
          {{ settings.t("common.refresh") }}
        </Button>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <Button variant="outline" size="icon-sm" :aria-label="settings.t('common.more')">
              <MoreHorizontal />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="w-48">
            <DropdownMenuItem @select="copy">
              <Check v-if="copied" />
              <Copy v-else />
              {{ copied ? settings.t("common.copied") : settings.t("doctor.copyReport") }}
            </DropdownMenuItem>
            <DropdownMenuItem v-if="isTauri()" :disabled="reportBusy" @select="void buildBugreport()">
              <Loader2 v-if="reportBusy" class="animate-spin" />
              <FileArchive v-else />
              {{ settings.t("doctor.bugreport") }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </header>

    <ErrorBanner v-if="daemon.error" :message="daemon.error">
      <Button size="sm" variant="outline" class="mt-2" :disabled="daemon.loading" @click="daemon.refresh">
        <RefreshCw :class="{ 'animate-spin': daemon.loading }" />
        {{ settings.t("common.retry") }}
      </Button>
    </ErrorBanner>
    <ErrorBanner v-if="host.errors.doctor || host.errors.gpu" :message="host.errors.doctor ?? host.errors.gpu ?? ''">
      <Button size="sm" variant="outline" class="mt-2" :disabled="host.loading" @click="host.load(true)">
        <RefreshCw :class="{ 'animate-spin': host.loading }" />
        {{ settings.t("common.retry") }}
      </Button>
    </ErrorBanner>

    <Card size="sm">
      <CardHeader>
        <CardTitle class="flex items-center justify-between gap-3">
          {{ settings.t("doctor.host") }}
          <Badge
            v-if="host.doctor"
            :variant="failed ? 'destructive' : 'outline'"
            :class="failed ? '' : 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'"
          >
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
              <p class="text-sm font-medium">{{ check.name }}</p>
              <p class="truncate text-xs text-muted-foreground" :title="check.detail">{{ check.detail }}</p>
              <p v-if="!check.ok" class="mt-0.5 text-xs text-amber-600 dark:text-amber-400">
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
          <div v-if="host.loading && !host.gpu" class="space-y-2">
            <Skeleton v-for="index in 3" :key="index" class="h-6 w-full" />
          </div>
          <p v-else-if="!host.gpu" class="text-sm text-muted-foreground">
            {{ settings.t("doctor.unavailableGraphics") }}
          </p>
          <template v-else>
            <div>
              <p class="text-xs text-muted-foreground">{{ settings.t("doctor.renderers") }}</p>
              <p v-if="!host.gpu.renderers.length" class="text-muted-foreground">{{ settings.t("common.none") }}</p>
              <ul v-else class="mt-1 space-y-0.5">
                <li v-for="renderer in host.gpu.renderers" :key="renderer.node" class="font-mono text-xs">
                  {{ renderer.node }}
                  <span class="text-muted-foreground">· {{ renderer.driver ?? settings.t("common.unknown") }}</span>
                </li>
              </ul>
            </div>
            <div>
              <p class="text-xs text-muted-foreground">{{ settings.t("doctor.recommended") }}</p>
              <p class="mt-0.5 flex flex-wrap items-center gap-2">
                <Badge v-if="host.gpu.recommended">{{ host.gpu.recommended }}</Badge>
                <span v-else class="text-muted-foreground">{{ settings.t("common.none") }}</span>
                <span class="text-xs text-muted-foreground">{{ host.gpu.recommended_reason }}</span>
              </p>
            </div>
            <div>
              <p class="text-xs text-muted-foreground">{{ settings.t("doctor.modes") }}</p>
              <ul class="mt-1 space-y-1">
                <li v-for="mode in host.gpu.modes" :key="mode.mode" class="text-xs">
                  <span class="font-mono">{{ mode.mode }}</span>
                  <Badge
                    :variant="mode.state === 'missing' ? 'destructive' : 'outline'"
                    class="ml-1"
                    :class="mode.state === 'ready'
                      ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
                      : mode.state === 'stale'
                        ? 'border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-400'
                        : mode.state === 'unavailable' ? 'text-muted-foreground' : ''"
                  >
                    {{ modeState(mode.state) }}
                  </Badge>
                  <span class="ml-1 text-muted-foreground">{{ mode.detail }}</span>
                </li>
              </ul>
            </div>
          </template>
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

    <details class="group rounded-xl border bg-card" @toggle="onLogToggle">
      <summary class="flex cursor-pointer list-none items-center gap-2 px-4 py-3 text-sm font-medium [&::-webkit-details-marker]:hidden">
        <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
        {{ settings.t("doctor.log.title") }}
      </summary>
      <div class="space-y-2 px-4 pb-4">
        <div class="flex items-center gap-1.5">
          <Button
            size="icon-sm"
            variant="ghost"
            class="size-7"
            :aria-label="settings.t('instance.logs.refresh')"
            :disabled="logLoading"
            @click="void loadDaemonLog()"
          >
            <RefreshCw class="size-3.5" :class="logLoading && 'animate-spin'" />
          </Button>
          <Button
            v-if="daemonLog?.lines.length"
            size="icon-sm"
            variant="ghost"
            class="size-7"
            :aria-label="settings.t('common.copy')"
            :title="settings.t('common.copy')"
            @click="void copyLog()"
          >
            <Copy class="size-3.5" />
          </Button>
          <span v-if="daemonLog" class="ml-auto truncate font-mono text-[10px] text-muted-foreground">{{ daemonLog.path }}</span>
        </div>
        <p v-if="logError" class="text-sm text-destructive">{{ logError }}</p>
        <p v-else-if="!daemonLog && logLoading" class="text-sm text-muted-foreground">
          {{ settings.t("common.loading") }}
        </p>
        <pre
          v-else-if="daemonLog"
          ref="logBox"
          class="max-h-64 overflow-auto whitespace-pre-wrap rounded-lg bg-background p-3 font-mono text-[11px] leading-relaxed"
        >{{ daemonLog.lines.join("\n") || settings.t("instance.logs.empty") }}</pre>
        <p v-if="daemonLog?.truncated" class="text-[11px] text-muted-foreground">
          {{ settings.t("instance.logs.truncated") }}
        </p>
      </div>
    </details>
  </section>
</template>
