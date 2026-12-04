<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Download, Globe, Images, Layers, Loader2, PackagePlus, RefreshCw, Trash2, X } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import StateCard from "@/components/StateCard.vue";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardAction, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import type { ImageInfo } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const host = useHostStore();
const daemon = useDaemonStore();
const settings = useSettingsStore();
const toasts = useToastStore();

const downloadOp = ref<string | null>(null);
const downloadId = ref<string | null>(null);

const urlOpen = ref(false);
const urlValue = ref("");
const urlBusy = ref(false);

async function downloadFromUrl(): Promise<void> {
  if (!urlValue.value.trim() || urlBusy.value) return;
  urlBusy.value = true;
  try {
    const started = await invoke<{ op_id: string }>("rpc", {
      method: "image.download",
      params: { url: urlValue.value.trim() },
    });
    downloadOp.value = started.op_id;
    urlOpen.value = false;
    urlValue.value = "";
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    urlBusy.value = false;
  }
}

watch(
  () => daemon.opsDone,
  () => {
    if (downloadOp.value && !(downloadOp.value in daemon.ops)) {
      downloadOp.value = null;
      downloadId.value = null;
      void host.load(true);
    }
  },
);

async function download(id: string): Promise<void> {
  if (downloadOp.value) return;
  try {
    const started = await invoke<{ op_id: string }>("rpc", {
      method: "image.download_official",
      params: { id },
    });
    downloadOp.value = started.op_id;
    downloadId.value = id;
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

function opLabel(): string {
  const op = daemon.ops[downloadOp.value ?? ""];
  if (!op) return settings.t("images.download");
  if (op.total) return `${Math.round((op.done / op.total) * 100)}%`;
  return op.phase;
}

const installBusy = ref<string | null>(null);

async function install(id: string): Promise<void> {
  if (installBusy.value) return;
  installBusy.value = id;
  try {
    await invoke("rpc", { method: "image.install", params: { id } });
    toasts.push(settings.t("images.installed", { id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    installBusy.value = null;
  }
}

const pendingRemove = ref<ImageInfo | null>(null);
const removeBusy = ref<string | null>(null);

async function removeImage(): Promise<void> {
  const image = pendingRemove.value;
  if (!image || removeBusy.value) return;
  removeBusy.value = image.id;
  try {
    await invoke("remove_artifact", { kind: "image", id: image.id });
    toasts.push(settings.t("images.removed", { id: image.id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    removeBusy.value = null;
  }
}

const pendingCacheRemove = ref<ImageInfo | null>(null);
const cacheBusy = ref<string | null>(null);

async function removeCachedImage(): Promise<void> {
  const image = pendingCacheRemove.value;
  pendingCacheRemove.value = null;
  if (!image || cacheBusy.value) return;
  cacheBusy.value = image.id;
  try {
    await rpc("cache.clean", { kind: "image", id: image.id, all: true });
    toasts.push(settings.t("images.removed", { id: image.id }));
    await host.load(true);
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    cacheBusy.value = null;
  }
}

const images = computed(() => host.images?.images ?? []);
const channels = computed(() => {
  const map = new Map<string, typeof images.value>();
  for (const image of images.value) {
    const list = map.get(image.channel) ?? [];
    list.push(image);
    map.set(image.channel, list);
  }
  return [...map.entries()];
});

onMounted(() => host.load());
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("images.title") }}</h1>
        <p class="mt-1 text-sm text-muted-foreground">{{ settings.t("images.subtitle") }}</p>
      </div>
      <div class="flex gap-2">
        <Button variant="outline" size="sm" :disabled="host.loading" @click="host.load(true)">
          <RefreshCw :class="{ 'animate-spin': host.loading }" />
          {{ settings.t("common.refresh") }}
        </Button>
        <Button
          :variant="downloadOp && !downloadId ? 'outline' : 'default'"
          size="sm"
          :disabled="downloadOp !== null && downloadId !== null"
          @click="downloadOp && !downloadId ? daemon.cancelOp(downloadOp) : (urlOpen = true)"
        >
          <X v-if="downloadOp && !downloadId" />
          <Globe v-else class="size-4" />
          {{ downloadOp && !downloadId ? `${opLabel()} · ${settings.t("common.cancel")}` : settings.t("images.downloadUrl") }}
        </Button>
      </div>
    </header>

    <ErrorBanner v-if="host.errors.image" :message="host.errors.image" />

    <Alert v-if="host.images?.catalog_error">
      <AlertTriangle class="mt-0.5 size-4 text-amber-600 dark:text-amber-400" />
      <AlertTitle>{{ settings.t("images.catalog.offline") }}</AlertTitle>
      <AlertDescription>
        <p>{{ settings.t("images.catalog.cached", { error: host.images.catalog_error }) }}</p>
        <Button size="sm" variant="outline" class="mt-2" :disabled="host.loading" @click="host.load(true)">
          <RefreshCw :class="{ 'animate-spin': host.loading }" />
          {{ settings.t("common.retry") }}
        </Button>
      </AlertDescription>
    </Alert>

    <div v-if="host.loading && !images.length" class="grid gap-3 md:grid-cols-2">
      <Skeleton v-for="index in 4" :key="index" class="h-36 rounded-xl" />
    </div>

    <StateCard
      v-else-if="!images.length"
      :icon="Images"
      :title="settings.t('images.empty')"
    >
      <template #action>
        <Button size="sm" variant="outline" @click="urlOpen = true">
          <Globe />
          {{ settings.t("images.downloadUrl") }}
        </Button>
      </template>
    </StateCard>

    <section v-for="[channel, entries] in channels" :key="channel" class="space-y-3">
      <h2 class="flex items-center gap-2 pt-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Layers class="size-3.5" />
        {{ settings.t("images.channel", { channel }) }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
        <span class="normal-case tracking-normal tabular-nums">{{ entries.length }}</span>
      </h2>
      <div class="grid gap-3 md:grid-cols-2">
        <Card v-for="image in entries" :key="image.id" size="sm">
          <CardHeader>
            <CardTitle class="flex flex-wrap items-center gap-2 font-mono text-sm">
              {{ image.id }}
              <Badge v-if="image.installed" variant="default">
                {{ settings.t("images.badge.installed") }}
              </Badge>
              <Badge v-if="image.cached && !image.installed" variant="secondary">
                {{ settings.t("images.badge.cached") }}
              </Badge>
              <Badge v-if="image.available && !image.cached && !image.installed" variant="outline">
                {{ settings.t("images.badge.catalog") }}
              </Badge>
              <Badge v-if="image.broken" variant="destructive">
                {{ settings.t("images.badge.broken") }}
              </Badge>
            </CardTitle>
            <CardAction>
              <Button
                v-if="image.cached || (image.installed && !image.used_by.length)"
                size="icon-sm"
                variant="ghost"
                class="text-muted-foreground hover:text-destructive"
                :disabled="removeBusy !== null || cacheBusy !== null"
                :aria-label="settings.t('images.remove')"
                :title="settings.t('images.remove')"
                @click="image.installed ? pendingRemove = image : pendingCacheRemove = image"
              >
                <Loader2 v-if="removeBusy === image.id || cacheBusy === image.id" class="animate-spin" />
                <Trash2 v-else />
              </Button>
            </CardAction>
          </CardHeader>
          <CardContent class="flex flex-1 flex-col gap-2 text-sm">
            <p>
              {{ settings.t("images.android", { version: image.android }) }}
              <span class="text-muted-foreground"> · {{ image.variant }}</span>
            </p>
            <p class="text-xs text-muted-foreground">
              {{ formatBytes(image.system_size + image.vendor_size) }}
            </p>
            <p v-if="image.used_by.length" class="text-xs text-muted-foreground">
              {{ settings.t("images.usedBy", { names: image.used_by.join(", ") }) }}
            </p>
            <p v-if="image.broken" class="flex items-start gap-1.5 text-xs text-destructive">
              <AlertTriangle class="mt-0.5 size-3 shrink-0" />
              {{ image.broken }}
            </p>
            <Button
              v-if="image.cached && !image.installed && !image.broken"
              size="sm"
              variant="outline"
              class="mt-auto w-full"
              :disabled="installBusy !== null"
              @click="void install(image.id)"
            >
              <Loader2 v-if="installBusy === image.id" class="animate-spin" />
              <PackagePlus v-else />
              {{ settings.t("images.install") }}
            </Button>
            <Button
              v-if="image.available && !image.cached && !image.installed && !image.broken"
              size="sm"
              :variant="downloadId === image.id ? 'secondary' : 'outline'"
              class="mt-auto w-full"
              :disabled="downloadOp !== null && downloadId !== image.id"
              @click="downloadId === image.id && downloadOp ? daemon.cancelOp(downloadOp) : void download(image.id)"
            >
              <X v-if="downloadId === image.id && downloadOp" />
              <Loader2 v-else-if="downloadId === image.id" class="animate-spin" />
              <Download v-else />
              {{ downloadId === image.id && downloadOp ? settings.t("common.cancel") : downloadId === image.id ? opLabel() : settings.t("images.download") }}
            </Button>
          </CardContent>
        </Card>
      </div>
    </section>

    <ConfirmDialog
      :open="!!pendingRemove"
      :title="settings.t('images.removeTitle', { id: pendingRemove?.id ?? '' })"
      :description="settings.t('images.removeBody')"
      :confirm-label="settings.t('images.remove')"
      destructive
      @update:open="pendingRemove = null"
      @confirm="removeImage"
    />

    <ConfirmDialog
      :open="!!pendingCacheRemove"
      :title="settings.t('images.removeCachedTitle', { id: pendingCacheRemove?.id ?? '' })"
      :description="settings.t('images.removeCachedBody')"
      :confirm-label="settings.t('images.remove')"
      destructive
      @update:open="pendingCacheRemove = null"
      @confirm="removeCachedImage"
    />

    <Dialog :open="urlOpen" @update:open="urlOpen = $event">
      <DialogContent class="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{{ settings.t("images.downloadUrl") }}</DialogTitle>
          <DialogDescription>{{ settings.t("images.url.hint") }}</DialogDescription>
        </DialogHeader>
        <div class="space-y-4">
          <Input
            v-model="urlValue"
            type="url"
            :placeholder="settings.t('images.url.placeholder')"
            autofocus
            @keydown.enter="void downloadFromUrl()"
          />
          <DialogFooter>
            <Button type="button" variant="outline" @click="urlOpen = false">
              {{ settings.t("common.cancel") }}
            </Button>
            <Button :disabled="!urlValue.trim() || urlBusy" @click="void downloadFromUrl()">
              <Loader2 v-if="urlBusy" class="animate-spin" />
              {{ settings.t("images.download") }}
            </Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
  </section>
</template>
