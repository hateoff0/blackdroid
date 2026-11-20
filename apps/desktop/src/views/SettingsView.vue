<script setup lang="ts">
import { onMounted, ref } from "vue";
import { isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { HardDriveDownload, RefreshCw, Trash2 } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { errorText, rpc } from "@/api/daemon";
import type { CacheCleanResult, CacheList } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import { useDaemonStore } from "@/stores/daemon";
import { useSettingsStore, type Language, type Theme } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const settings = useSettingsStore();
const daemon = useDaemonStore();
const toasts = useToastStore();
const version = ref("—");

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
          <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5">
            <button
              v-for="value in themes"
              :key="value"
              type="button"
              class="rounded px-2.5 py-1 text-sm"
              :class="settings.theme === value ? 'bg-background shadow-xs' : 'text-muted-foreground hover:text-foreground'"
              @click="settings.theme = value"
            >
              {{ themeLabel(value) }}
            </button>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <Label>{{ settings.t("settings.language") }}</Label>
          <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5">
            <button
              v-for="value in languages"
              :key="value"
              type="button"
              class="rounded px-2.5 py-1 text-sm"
              :class="settings.language === value ? 'bg-background shadow-xs' : 'text-muted-foreground hover:text-foreground'"
              @click="settings.language = value"
            >
              {{ languageLabel(value) }}
            </button>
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
            <Label for="remember-window">{{ settings.t("settings.remember") }}</Label>
            <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.rememberHint") }}</p>
          </div>
          <Switch id="remember-window" v-model="settings.rememberWindow" />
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
