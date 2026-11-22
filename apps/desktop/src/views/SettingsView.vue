<script setup lang="ts">
import { onMounted, ref } from "vue";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { Copy, HardDriveDownload, RefreshCw, Trash2 } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import type { CacheCleanResult, CacheList } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore, type Language, type Theme } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const settings = useSettingsStore();
const daemon = useDaemonStore();
const host = useHostStore();
const toasts = useToastStore();
const version = ref("—");

interface ConfigRow {
  key: string;
  scope: string;
  root: boolean;
  applies: string;
  default: unknown;
  description: string;
  source: string;
  value: unknown;
}

const configRows = ref<ConfigRow[] | null>(null);
const configLoading = ref(false);
const configSaving = ref(false);

async function loadConfig(): Promise<void> {
  if (!isTauri() || configLoading.value) return;
  configLoading.value = true;
  try {
    configRows.value = await invoke<ConfigRow[]>("config_list");
  } catch (reason) {
    configRows.value = [];
    toasts.push(errorText(reason));
  } finally {
    configLoading.value = false;
  }
}

function configText(value: unknown): string {
  if (value === null || value === undefined || value === "") return "—";
  return Array.isArray(value) ? value.join(", ") : String(value);
}

async function setRuntimeDefault(value: string): Promise<void> {
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    if (value) await invoke("config_set", { key: "user.runtime_default", value });
    else await invoke("config_unset", { key: "user.runtime_default" });
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

async function copySetCommand(row: ConfigRow): Promise<void> {
  const value = Array.isArray(row.value) ? row.value.join(",") : String(row.value ?? row.default ?? "");
  await navigator.clipboard.writeText(`sudo bdroid config set ${row.key} ${value}`);
  toasts.push(settings.t("settings.system.copied"));
}

const cache = ref<CacheList | null>(null);
const cacheLoading = ref(false);
const pendingPurge = ref(false);

async function loadCache(): Promise<void> {
  if (cacheLoading.value) return;
  cacheLoading.value = true;
  try {
    cache.value = await rpc<CacheList>("cache.list");
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    cacheLoading.value = false;
  }
}

async function cleanCache(all: boolean): Promise<void> {
  try {
    const result = await rpc<CacheCleanResult>("cache.clean", { kind: null, id: null, all });
    toasts.push(settings.t("settings.cache.freed", { n: result.removed, size: formatBytes(result.bytes) }));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
  await loadCache();
}

const themes: Theme[] = ["system", "light", "dark"];
const languages: Language[] = ["system", "en", "ru"];

function themeLabel(value: Theme): string {
  return settings.t(`settings.theme.${value}`);
}

function languageLabel(value: Language): string {
  return settings.t(`settings.language.${value}`);
}

onMounted(async () => {
  void daemon.refresh();
  void loadCache();
  void loadConfig();
  if (!isTauri()) return;
  version.value = await getVersion();
});
</script>

<template>
  <section class="mx-auto max-w-2xl space-y-5">
    <header>
      <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("settings.title") }}</h1>
      <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("settings.subtitle") }}</p>
    </header>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.appearance") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <Label>{{ settings.t("settings.theme") }}</Label>
          <div class="flex items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="settings.t('settings.theme')">
            <Button
              v-for="value in themes"
              :key="value"
              type="button"
              size="sm"
              class="h-7 px-2.5 text-xs"
              :variant="settings.theme === value ? 'secondary' : 'ghost'"
              :aria-pressed="settings.theme === value"
              @click="settings.theme = value"
            >
              {{ themeLabel(value) }}
            </Button>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <Label>{{ settings.t("settings.language") }}</Label>
          <div class="flex items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="settings.t('settings.language')">
            <Button
              v-for="value in languages"
              :key="value"
              type="button"
              size="sm"
              class="h-7 px-2.5 text-xs"
              :variant="settings.language === value ? 'secondary' : 'ghost'"
              :aria-pressed="settings.language === value"
              @click="settings.language = value"
            >
              {{ languageLabel(value) }}
            </Button>
          </div>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.window") }}</CardTitle>
      </CardHeader>
      <CardContent>
        <div class="flex items-start justify-between gap-4">
          <div>
            <Label>{{ settings.t("settings.remember") }}</Label>
            <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.rememberHint") }}</p>
          </div>
          <div class="flex items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="settings.t('settings.remember')">
            <Button
              type="button"
              size="sm"
              class="h-7 px-2.5 text-xs"
              :variant="settings.rememberWindow ? 'ghost' : 'secondary'"
              :aria-pressed="!settings.rememberWindow"
              @click="settings.rememberWindow = false"
            >
              {{ settings.t("common.off") }}
            </Button>
            <Button
              type="button"
              size="sm"
              class="h-7 px-2.5 text-xs"
              :variant="settings.rememberWindow ? 'secondary' : 'ghost'"
              :aria-pressed="settings.rememberWindow"
              @click="settings.rememberWindow = true"
            >
              {{ settings.t("common.on") }}
            </Button>
          </div>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.system.title") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-1">
        <p class="pb-1 text-xs text-muted-foreground">{{ settings.t("settings.system.hint") }}</p>
        <div v-if="configLoading && !configRows" class="space-y-2">
          <Skeleton v-for="index in 3" :key="index" class="h-10 w-full rounded-lg" />
        </div>
        <div v-for="row in configRows ?? []" :key="row.key" class="flex items-center gap-3 border-t py-2">
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-2">
              <span class="font-mono text-xs">{{ row.key }}</span>
              <Badge v-if="row.root" variant="outline" class="text-[10px] text-muted-foreground">
                {{ settings.t("settings.system.rootScope") }}
              </Badge>
            </div>
            <p class="truncate text-xs text-muted-foreground" :title="row.description">{{ row.description }}</p>
          </div>
          <Select
            v-if="row.key === 'user.runtime_default' && !row.root"
            :model-value="configText(row.value) === '—' ? '__unset__' : String(row.value)"
            :disabled="configSaving"
            @update:model-value="setRuntimeDefault(String($event) === '__unset__' ? '' : String($event))"
          >
            <SelectTrigger class="h-7 w-52" :aria-label="row.key">
              <SelectValue :placeholder="settings.t('settings.system.unset')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="__unset__">{{ settings.t("settings.system.unset") }}</SelectItem>
              <SelectItem v-for="runtime in host.installedRuntimes" :key="runtime.id" :value="runtime.id">
                {{ runtime.id }}
              </SelectItem>
            </SelectContent>
          </Select>
          <Button v-else-if="row.root" size="icon-sm" variant="ghost" :title="row.applies" @click="copySetCommand(row)">
            <Copy />
          </Button>
          <span v-else class="font-mono text-xs text-muted-foreground">{{ configText(row.value) }}</span>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader class="flex flex-row items-center justify-between space-y-0">
        <CardTitle>{{ settings.t("settings.cache.title") }}</CardTitle>
        <span v-if="cache" class="text-xs text-muted-foreground">{{ formatBytes(cache.total_bytes) }}</span>
      </CardHeader>
      <CardContent class="space-y-3">
        <div v-if="cacheLoading && !cache" class="space-y-2">
          <Skeleton v-for="index in 2" :key="index" class="h-8 w-full rounded-lg" />
        </div>
        <p v-else-if="!cache?.entries.length" class="text-sm text-muted-foreground">
          {{ settings.t("settings.cache.empty") }}
        </p>
        <ul v-else class="divide-y text-sm">
          <li v-for="entry in cache?.entries" :key="`${entry.kind}/${entry.id}`" class="flex items-center gap-3 py-1.5">
            <HardDriveDownload class="size-4 shrink-0 text-muted-foreground" />
            <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ entry.kind }}/{{ entry.id }}</span>
            <Badge v-if="entry.partial" variant="outline" class="text-[10px] text-muted-foreground">
              {{ settings.t("settings.cache.partial") }}
            </Badge>
            <span class="font-mono text-xs text-muted-foreground">{{ formatBytes(entry.bytes) }}</span>
          </li>
        </ul>
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" :disabled="cacheLoading" @click="void cleanCache(false)">
            {{ settings.t("settings.cache.cleanPartial") }}
          </Button>
          <Button size="sm" variant="destructive" :disabled="cacheLoading" @click="pendingPurge = true">
            <Trash2 />
            {{ settings.t("settings.cache.cleanAll") }}
          </Button>
          <Button
            size="icon-sm"
            variant="ghost"
            class="ml-auto size-8"
            :aria-label="settings.t('settings.cache.refresh')"
            :disabled="cacheLoading"
            @click="void loadCache()"
          >
            <RefreshCw class="size-4" :class="cacheLoading && 'animate-spin'" />
          </Button>
        </div>
      </CardContent>
    </Card>

    <ConfirmDialog
      :open="pendingPurge"
      :title="settings.t('settings.cache.purge.title')"
      :description="settings.t('settings.cache.purge.body')"
      :confirm-label="settings.t('settings.cache.cleanAll')"
      destructive
      @update:open="pendingPurge = false"
      @confirm="pendingPurge = false; void cleanCache(true)"
    />

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.about") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-2.5 text-sm">
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.version") }}</span>
          <span class="font-mono text-xs">{{ version }}</span>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("doctor.daemon") }}</span>
          <span class="font-mono text-xs">{{ daemon.daemon?.version ?? "—" }}</span>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("doctor.socket") }}</span>
          <span class="truncate font-mono text-xs text-muted-foreground">$XDG_RUNTIME_DIR/bdroid/bdroidd.sock</span>
        </div>
      </CardContent>
    </Card>

    <Card size="sm">
      <CardHeader>
        <CardTitle>{{ settings.t("settings.shortcuts") }}</CardTitle>
      </CardHeader>
      <CardContent class="space-y-2.5 text-sm">
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.shortcut.palette") }}</span>
          <kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs">Ctrl K</kbd>
        </div>
        <div class="flex items-center justify-between gap-3">
          <span class="text-muted-foreground">{{ settings.t("settings.shortcut.create") }}</span>
          <kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs">Ctrl N</kbd>
        </div>
      </CardContent>
    </Card>
  </section>
</template>
