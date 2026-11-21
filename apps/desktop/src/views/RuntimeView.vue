<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Download, Loader2, RefreshCw } from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import type { RuntimeCatalogEntry, RuntimeInfo, TranslatorInfo, TranslatorList } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import type { MessageKey } from "@/lib/i18n";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";

const host = useHostStore();
const daemon = useDaemonStore();
const settings = useSettingsStore();
const busyRuntime = ref<string | null>(null);

async function makeDefault(runtimeId: string): Promise<void> {
  busyRuntime.value = runtimeId;
  await host.setDefaultRuntime(runtimeId);
  busyRuntime.value = null;
}

const catalog = ref<RuntimeCatalogEntry[] | null>(null);
const catalogLoading = ref(false);
const catalogSource = ref("");
const downloadOp = ref<string | null>(null);

async function loadCatalog(): Promise<void> {
  catalogLoading.value = true;
  try {
    const result = await invoke<{ source: string; runtimes: RuntimeCatalogEntry[] }>("rpc", {
      method: "runtime.catalog",
      params: {},
    });
    catalogSource.value = result.source;
    catalog.value = result.runtimes;
  } catch {
    catalog.value = null;
  } finally {
    catalogLoading.value = false;
  }
}

const knownIds = computed(() => new Set(host.runtimes.map((runtime) => runtime.id)));
const downloadable = computed(() => (catalog.value ?? []).filter((entry) => !knownIds.value.has(entry.id)));

watch(
  () => daemon.opsDone,
  () => {
    if (downloadOp.value && !(downloadOp.value in daemon.ops)) {
      downloadOp.value = null;
      void host.load(true);
    }
    if (translatorOp.value && !(translatorOp.value in daemon.ops)) {
      translatorOp.value = null;
      void loadTranslators();
    }
  },
);

async function download(id: string): Promise<void> {
  if (downloadOp.value) return;
  try {
    const started = await invoke<{ op_id: string }>("rpc", {
      method: "runtime.download",
      params: { id },
    });
    downloadOp.value = started.op_id;
  } catch {
    // The toast store already surfaces the daemon error.
  }
}

const translators = ref<TranslatorList | null>(null);
const translatorOp = ref<string | null>(null);

async function loadTranslators(): Promise<void> {
  try {
    translators.value = await invoke<TranslatorList>("rpc", { method: "translator.list", params: {} });
  } catch {
    translators.value = null;
  }
}

async function downloadTranslator(name: string): Promise<void> {
  if (translatorOp.value) return;
  try {
    const started = await invoke<{ op_id: string }>("rpc", {
      method: "translator.download",
      params: { translator: name },
    });
    translatorOp.value = started.op_id;
  } catch {
    // The toast store already surfaces the daemon error.
  }
}

function percent(id: string): string | null {
  const op = downloadOp.value === id ? daemon.ops[downloadOp.value ?? ""] : undefined;
  if (!op || !op.total) return null;
  return `${Math.round((op.done / op.total) * 100)}%`;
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

onMounted(() => {
  void host.load();
  void loadCatalog();
  void loadTranslators();
});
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

    <section v-if="catalog && downloadable.length" class="space-y-3">
      <h2 class="text-sm font-medium text-muted-foreground">
        {{ settings.t("runtime.catalog.title") }}
        <span class="font-normal">· {{ catalogSource }}</span>
      </h2>
      <div class="space-y-1.5">
        <div
          v-for="entry in downloadable"
          :key="entry.id"
          class="flex items-center gap-3 rounded-xl border bg-card px-4 py-2.5"
        >
          <div class="min-w-0 flex-1">
            <p class="truncate font-mono text-sm">{{ entry.id }}</p>
            <p class="text-xs text-muted-foreground">
              {{ settings.t("runtime.meta", { version: entry.waydroid_version, patches: entry.patches }) }}
              · {{ formatBytes(entry.size) }}
              <span v-for="mode in entry.modes" :key="mode"> · {{ mode }}</span>
            </p>
          </div>
          <Button
            size="sm"
            variant="outline"
            :disabled="downloadOp !== null"
            @click="void download(entry.id)"
          >
            <Loader2 v-if="downloadOp" class="animate-spin" />
            <Download v-else />
            {{ percent(entry.id) ?? settings.t("runtime.catalog.download") }}
          </Button>
        </div>
      </div>
    </section>
    <section v-if="translators" class="space-y-3">
      <h2 class="text-sm font-medium text-muted-foreground">
        {{ settings.t("runtime.translators.title") }}
        <span class="font-normal">· {{ settings.t("runtime.translators.autoLabel") }}: {{ translators.auto }} — {{ translators.auto_reason }}</span>
      </h2>
      <div class="space-y-1.5">
        <div
          v-for="translator in translators.translators"
          :key="translator.name"
          class="flex items-center gap-3 rounded-xl border bg-card px-4 py-2.5"
        >
          <div class="min-w-0 flex-1">
            <p class="truncate font-mono text-sm">{{ translator.name }}</p>
            <p class="truncate text-xs text-muted-foreground">
              {{ translator.pin }} · {{ formatBytes(translator.cached ? translator.cached_bytes : translator.bytes) }}
              <span v-if="translator.instances.length"> · {{ settings.t("runtime.translators.usedBy", { names: translator.instances.join(", ") }) }}</span>
            </p>
          </div>
          <Badge v-if="translator.cached" variant="secondary">{{ settings.t("runtime.translators.cached") }}</Badge>
          <Button
            v-else
            size="sm"
            variant="outline"
            :disabled="translatorOp !== null || downloadOp !== null"
            @click="void downloadTranslator(translator.translator)"
          >
            <Loader2 v-if="translatorOp" class="animate-spin" />
            <Download v-else />
            {{ settings.t("runtime.catalog.download") }}
          </Button>
        </div>
      </div>
    </section>
  </section>
</template>
