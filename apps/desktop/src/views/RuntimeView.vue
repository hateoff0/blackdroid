<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Boxes, Download, Languages, Loader2, PackagePlus, RefreshCw, Trash2, X } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import StateCard from "@/components/StateCard.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardAction, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import type { RuntimeCatalogEntry, RuntimeInfo, TranslatorInfo, TranslatorList } from "@/api/generated";
import { errorText, rpc } from "@/api/daemon";
import { formatBytes } from "@/lib/format";
import type { MessageKey } from "@/lib/i18n";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const host = useHostStore();
const daemon = useDaemonStore();
const settings = useSettingsStore();
const toasts = useToastStore();
const busyRuntime = ref<string | null>(null);

async function makeDefault(runtimeId: string): Promise<void> {
  if (busyRuntime.value) return;
  busyRuntime.value = runtimeId;
  try {
    await host.setDefaultRuntime(runtimeId);
  } finally {
    busyRuntime.value = null;
  }
}

const pendingRemove = ref<RuntimeInfo | null>(null);
const removeBusy = ref<string | null>(null);

async function removeRuntime(): Promise<void> {
  const runtime = pendingRemove.value;
  if (!runtime || removeBusy.value) return;
  removeBusy.value = runtime.id;
  try {
    await invoke("remove_artifact", { kind: "runtime", id: runtime.id });
    toasts.push(settings.t("runtime.removed", { id: runtime.id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    removeBusy.value = null;
  }
}

const pendingCacheRemove = ref<RuntimeInfo | null>(null);
const cacheBusy = ref<string | null>(null);

async function removeCachedRuntime(): Promise<void> {
  const runtime = pendingCacheRemove.value;
  pendingCacheRemove.value = null;
  if (!runtime || cacheBusy.value) return;
  cacheBusy.value = runtime.id;
  try {
    await rpc("cache.clean", { kind: "runtime", id: runtime.id, all: true });
    toasts.push(settings.t("runtime.removed", { id: runtime.id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    cacheBusy.value = null;
  }
}

const catalog = ref<RuntimeCatalogEntry[] | null>(null);
const catalogLoading = ref(false);
const catalogError = ref<string | null>(null);
const catalogSource = ref("");
const downloadOp = ref<string | null>(null);
const downloadId = ref<string | null>(null);

async function loadCatalog(): Promise<void> {
  catalogLoading.value = true;
  try {
    const result = await invoke<{ source: string; runtimes: RuntimeCatalogEntry[] }>("rpc", {
      method: "runtime.catalog",
      params: {},
    });
    catalogSource.value = result.source;
    catalog.value = result.runtimes;
    catalogError.value = null;
  } catch (reason) {
    catalog.value = null;
    catalogError.value = errorText(reason);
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
      downloadId.value = null;
      void host.load(true);
    }
    if (translatorOp.value && !(translatorOp.value in daemon.ops)) {
      translatorOp.value = null;
      translatorName.value = null;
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
    downloadId.value = id;
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

const translators = ref<TranslatorList | null>(null);
const translatorsLoading = ref(false);
const translatorError = ref<string | null>(null);
const translatorOp = ref<string | null>(null);
const translatorName = ref<string | null>(null);

async function loadTranslators(): Promise<void> {
  translatorsLoading.value = true;
  try {
    translators.value = await invoke<TranslatorList>("rpc", { method: "translator.list", params: {} });
    translatorError.value = null;
  } catch (reason) {
    translators.value = null;
    translatorError.value = errorText(reason);
  } finally {
    translatorsLoading.value = false;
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
    translatorName.value = name;
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

const pendingTranslatorRemove = ref<TranslatorInfo | null>(null);
const translatorRemoveBusy = ref<string | null>(null);

async function removeTranslator(): Promise<void> {
  const translator = pendingTranslatorRemove.value;
  pendingTranslatorRemove.value = null;
  if (!translator || translatorRemoveBusy.value) return;
  translatorRemoveBusy.value = translator.name;
  try {
    await rpc("cache.clean", { kind: "translator", id: translator.name, all: true });
    toasts.push(settings.t("runtime.translators.removed", { name: translator.name }));
    await loadTranslators();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    translatorRemoveBusy.value = null;
  }
}

const translatorRemoveBody = computed(() => {
  const translator = pendingTranslatorRemove.value;
  if (!translator?.instances.length) return settings.t("runtime.translators.removeBody");
  return settings.t("runtime.translators.removeBodyUsed", { names: translator.instances.join(", ") });
});

const refreshing = computed(() => host.loading || catalogLoading.value || translatorsLoading.value);

async function refreshAll(): Promise<void> {
  await Promise.all([host.load(true), loadCatalog(), loadTranslators()]);
}

function opProgress(opId: string | null): string | null {
  const op = opId ? daemon.ops[opId] : undefined;
  if (!op) return null;
  return op.total ? `${Math.round((op.done / op.total) * 100)}%` : op.phase;
}

function cancelLabel(opId: string | null): string {
  const progress = opProgress(opId);
  return progress ? `${progress} · ${settings.t("common.cancel")}` : settings.t("common.cancel");
}

function downloadProgress(id: string): string | null {
  if (downloadId.value !== id) return null;
  return opProgress(downloadOp.value);
}

const installBusy = ref<string | null>(null);

async function install(kind: string, id: string): Promise<void> {
  if (installBusy.value) return;
  installBusy.value = id;
  try {
    await invoke("rpc", { method: kind, params: { id } });
    toasts.push(settings.t("runtime.installed", { id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    installBusy.value = null;
  }
}

const installedCount = computed(() => host.runtimes.filter((runtime) => runtime.installed).length);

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
    case "mesa":
      return settings.t("runtime.family.mesa");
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
      <Button variant="outline" size="sm" :disabled="refreshing" @click="refreshAll">
        <RefreshCw :class="{ 'animate-spin': refreshing }" />
        {{ settings.t("common.refresh") }}
      </Button>
    </header>

    <ErrorBanner v-if="host.errors.runtime" :message="host.errors.runtime" />

    <div v-if="host.loading && !host.runtimes.length" class="grid gap-3 md:grid-cols-2">
      <Skeleton v-for="index in 4" :key="index" class="h-40 rounded-xl" />
    </div>

    <StateCard
      v-else-if="!host.runtimes.length"
      :icon="Boxes"
      :title="settings.t('runtime.empty')"
    />

    <section v-for="[family, runtimes] in groups" :key="family" class="space-y-3">
      <h2 class="flex items-center gap-2 pt-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Boxes class="size-3.5" />
        {{ familyLabel(family) }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
        <span class="normal-case tracking-normal tabular-nums">{{ runtimes.length }}</span>
      </h2>
      <div class="grid gap-3 md:grid-cols-2">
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
            <CardAction>
              <Button
                v-if="runtime.cached && !runtime.installed"
                size="icon-sm"
                variant="ghost"
                class="text-muted-foreground hover:text-destructive"
                :disabled="cacheBusy !== null"
                :aria-label="settings.t('runtime.remove')"
                :title="settings.t('runtime.remove')"
                @click="pendingCacheRemove = runtime"
              >
                <Loader2 v-if="cacheBusy === runtime.id" class="animate-spin" />
                <Trash2 v-else />
              </Button>
              <Button
                v-else-if="runtime.installed && !runtime.default && !runtime.instances && installedCount > 1"
                size="icon-sm"
                variant="ghost"
                class="text-muted-foreground hover:text-destructive"
                :disabled="removeBusy !== null"
                :aria-label="settings.t('runtime.remove')"
                :title="settings.t('runtime.remove')"
                @click="pendingRemove = runtime"
              >
                <Loader2 v-if="removeBusy === runtime.id" class="animate-spin" />
                <Trash2 v-else />
              </Button>
            </CardAction>
          </CardHeader>
          <CardContent class="flex flex-1 flex-col gap-2 text-sm">
            <p class="text-muted-foreground">
              {{ settings.t("runtime.meta", { version: runtime.waydroid_version, features: Object.keys(runtime.features).length }) }}
              <span v-if="runtime.size"> · {{ formatBytes(runtime.size) }}</span>
            </p>
            <p v-if="runtime.wdn" class="text-xs text-muted-foreground">waydroid-nvidia {{ runtime.wdn }}</p>
            <div class="flex flex-wrap items-center gap-1">
              <span class="mr-1 text-xs text-muted-foreground">{{ settings.t("runtime.modes") }}</span>
              <Badge v-for="mode in runtime.modes" :key="mode" variant="outline">{{ mode }}</Badge>
              <span v-if="!runtime.modes.length" class="text-xs text-muted-foreground">{{ settings.t("common.none") }}</span>
            </div>
            <p v-if="runtime.instances" class="text-xs text-muted-foreground">
              {{ settings.t("runtime.instances", { n: runtime.instances }) }}
            </p>
            <p v-if="runtime.broken" class="flex items-start gap-1.5 text-xs text-destructive">
              <AlertTriangle class="mt-0.5 size-3 shrink-0" />
              {{ runtime.broken }}
            </p>
            <div
              v-if="(runtime.cached && !runtime.installed && !runtime.broken) || (runtime.installed && !runtime.default)"
              class="mt-auto space-y-2 pt-1"
            >
              <Button
                v-if="runtime.cached && !runtime.installed && !runtime.broken"
                size="sm"
                variant="outline"
                class="w-full"
                :disabled="installBusy !== null"
                @click="void install('runtime.install', runtime.id)"
              >
                <Loader2 v-if="installBusy === runtime.id" class="animate-spin" />
                <PackagePlus v-else />
                {{ settings.t("runtime.install") }}
              </Button>
              <Button
                v-if="runtime.installed && !runtime.default"
                size="sm"
                class="w-full"
                :disabled="busyRuntime !== null"
                @click="makeDefault(runtime.id)"
              >
                <Loader2 v-if="busyRuntime === runtime.id" class="animate-spin" />
                {{ settings.t("runtime.makeDefault") }}
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>
    </section>

    <section class="space-y-3">
      <h2 class="flex items-center gap-2 pt-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Download class="size-3.5" />
        {{ settings.t("runtime.catalog.title") }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
        <span v-if="catalog" class="normal-case tracking-normal tabular-nums">{{ downloadable.length }}</span>
      </h2>
      <p v-if="catalogSource" class="truncate font-mono text-xs text-muted-foreground">{{ catalogSource }}</p>
      <div v-if="catalogLoading && !catalog" class="space-y-1.5">
        <Skeleton v-for="index in 3" :key="index" class="h-14 rounded-xl" />
      </div>
      <ErrorBanner v-else-if="catalogError" :message="catalogError">
        <Button size="sm" variant="outline" class="mt-2" @click="loadCatalog">
          <RefreshCw />
          {{ settings.t("common.retry") }}
        </Button>
      </ErrorBanner>
      <p v-else-if="catalog && !downloadable.length" class="text-sm text-muted-foreground">
        {{ settings.t("runtime.catalog.empty") }}
      </p>
      <div v-else-if="downloadable.length" class="space-y-1.5">
        <div
          v-for="entry in downloadable"
          :key="entry.id"
          class="flex items-center gap-3 rounded-xl border bg-card px-4 py-2.5"
        >
          <div class="min-w-0 flex-1">
            <p class="flex flex-wrap items-center gap-2 font-mono text-sm">
              <span class="truncate">{{ entry.id }}</span>
              <Badge variant="outline">{{ familyLabel(entry.family) }}</Badge>
            </p>
            <p class="text-xs text-muted-foreground">
              {{ settings.t("runtime.meta", { version: entry.waydroid_version, features: Object.keys(entry.features).length }) }}
              · {{ formatBytes(entry.size) }}
              <span v-for="mode in entry.modes" :key="mode"> · {{ mode }}</span>
              <span v-if="downloadProgress(entry.id)"> · {{ downloadProgress(entry.id) }}</span>
            </p>
          </div>
          <Button
            size="sm"
            :variant="downloadId === entry.id ? 'secondary' : 'outline'"
            :disabled="downloadOp !== null && downloadId !== entry.id"
            @click="downloadId === entry.id && downloadOp ? daemon.cancelOp(downloadOp) : void download(entry.id)"
          >
            <X v-if="downloadId === entry.id && downloadOp" />
            <Loader2 v-else-if="downloadId === entry.id" class="animate-spin" />
            <Download v-else />
            {{ downloadId === entry.id && downloadOp ? settings.t("common.cancel") : settings.t("runtime.catalog.download") }}
          </Button>
        </div>
      </div>
    </section>

    <section class="space-y-3">
      <h2 class="flex items-center gap-2 pt-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Languages class="size-3.5" />
        {{ settings.t("runtime.translators.title") }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
        <span v-if="translators" class="normal-case tracking-normal tabular-nums">{{ translators.translators.length }}</span>
      </h2>
      <p v-if="translators" class="text-xs text-muted-foreground">
        {{ settings.t("runtime.translators.autoLabel") }} <span class="font-mono text-foreground">{{ translators.auto }}</span>
        <span v-if="translators.auto_reason"> — {{ translators.auto_reason }}</span>
      </p>
      <div v-if="translatorsLoading && !translators" class="space-y-1.5">
        <Skeleton v-for="index in 2" :key="index" class="h-14 rounded-xl" />
      </div>
      <ErrorBanner v-else-if="translatorError" :message="translatorError">
        <Button size="sm" variant="outline" class="mt-2" @click="loadTranslators">
          <RefreshCw />
          {{ settings.t("common.retry") }}
        </Button>
      </ErrorBanner>
      <p v-else-if="translators && !translators.translators.length" class="text-sm text-muted-foreground">
        {{ settings.t("runtime.translators.empty") }}
      </p>
      <div v-else-if="translators" class="space-y-1.5">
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
            v-if="translator.cached"
            size="sm"
            variant="ghost"
            class="text-muted-foreground hover:text-destructive"
            :disabled="translatorRemoveBusy !== null"
            @click="pendingTranslatorRemove = translator"
          >
            <Loader2 v-if="translatorRemoveBusy === translator.name" class="animate-spin" />
            <Trash2 v-else />
            {{ settings.t("runtime.remove") }}
          </Button>
          <Button
            v-else
            size="sm"
            :variant="translatorName === translator.name ? 'secondary' : 'outline'"
            :disabled="translatorOp !== null && translatorName !== translator.name"
            @click="translatorName === translator.name && translatorOp ? daemon.cancelOp(translatorOp) : void downloadTranslator(translator.translator)"
          >
            <X v-if="translatorName === translator.name && translatorOp" />
            <Loader2 v-else-if="translatorName === translator.name" class="animate-spin" />
            <Download v-else />
            {{ translatorName === translator.name && translatorOp ? cancelLabel(translatorOp) : settings.t("runtime.catalog.download") }}
          </Button>
        </div>
      </div>
    </section>

    <ConfirmDialog
      :open="!!pendingRemove"
      :title="settings.t('runtime.removeTitle', { id: pendingRemove?.id ?? '' })"
      :description="settings.t('runtime.removeBody')"
      :confirm-label="settings.t('runtime.remove')"
      destructive
      @update:open="pendingRemove = null"
      @confirm="removeRuntime"
    />

    <ConfirmDialog
      :open="!!pendingCacheRemove"
      :title="settings.t('runtime.removeCachedTitle', { id: pendingCacheRemove?.id ?? '' })"
      :description="settings.t('runtime.removeCachedBody')"
      :confirm-label="settings.t('runtime.remove')"
      destructive
      @update:open="pendingCacheRemove = null"
      @confirm="removeCachedRuntime"
    />

    <ConfirmDialog
      :open="!!pendingTranslatorRemove"
      :title="settings.t('runtime.translators.removeTitle', { name: pendingTranslatorRemove?.name ?? '' })"
      :description="translatorRemoveBody"
      :confirm-label="settings.t('runtime.remove')"
      destructive
      @update:open="pendingTranslatorRemove = null"
      @confirm="removeTranslator"
    />
  </section>
</template>
