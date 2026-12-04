<script setup lang="ts">
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, AppWindow, ChevronRight, Keyboard, Mouse, RefreshCw, Trash2, Upload } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { errorText } from "@/api/daemon";
import { listApps } from "@/lib/instance-apps";
import { stageFile, stageFileCleanup } from "@/lib/stage-file";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{ id: string; name: string }>();

const settings = useSettingsStore();
const toasts = useToastStore();

const apps = ref<string[] | null>(null);
const appsLoading = ref(false);
const appsError = ref(false);

type KeymapRow = {
  package: string | null;
  mappings: number;
  warnings: string[];
  mouse_as_touch: boolean;
};

const keymap = ref<KeymapRow[] | null>(null);
const keymapLoading = ref(false);
const keymapBusy = ref(false);
const keymapError = ref<string | null>(null);
const keymapMouseBusy = ref<string | null>(null);
const keymapOverlayPackage = ref("");
const keymapFileInput = ref<HTMLInputElement | null>(null);
const keymapImportTarget = ref<string | null | undefined>(undefined);
const pendingKeymapDelete = ref<KeymapRow | null>(null);

async function loadKeymap(): Promise<void> {
  if (keymapLoading.value) return;
  keymapLoading.value = true;
  try {
    keymap.value = await invoke<KeymapRow[]>("keymap_list", { name: props.id });
    keymapError.value = null;
  } catch (reason) {
    keymapError.value = errorText(reason);
  } finally {
    keymapLoading.value = false;
  }
}

function onToggle(event: Event): void {
  if (!(event.target as HTMLDetailsElement).open) return;
  if (!keymap.value) void loadKeymap();
  if (!apps.value) void loadApps();
}

async function loadApps(): Promise<void> {
  if (appsLoading.value) return;
  appsLoading.value = true;
  try {
    const result = await listApps(props.id);
    if (result.failed) appsError.value = true;
    else {
      apps.value = result.apps;
      appsError.value = false;
    }
  } catch {
    appsError.value = true;
  } finally {
    appsLoading.value = false;
  }
}

async function createKeymap(): Promise<void> {
  if (keymapBusy.value) return;
  keymapBusy.value = true;
  try {
    await invoke("keymap_init", { name: props.id, package: null });
    toasts.push(settings.t("instance.keymap.created"));
    await loadKeymap();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keymapBusy.value = false;
  }
}

function pickKeymapFile(target: string | null): void {
  keymapImportTarget.value = target;
  keymapFileInput.value?.click();
}

async function onKeymapFilePicked(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file || keymapBusy.value) return;
  keymapBusy.value = true;
  let staged: string | null = null;
  try {
    staged = await stageFile(file);
    await invoke("keymap_import", {
      name: props.id,
      package: keymapImportTarget.value ?? null,
      path: staged,
    });
    toasts.push(settings.t("instance.keymap.imported"));
    await loadKeymap();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keymapBusy.value = false;
    if (staged) await stageFileCleanup(staged);
  }
}

async function toggleKeymapMouse(row: KeymapRow, on: boolean): Promise<void> {
  const key = row.package ?? "";
  if (keymapMouseBusy.value !== null) return;
  keymapMouseBusy.value = key;
  try {
    await invoke("keymap_set_mouse_as_touch", { name: props.id, package: row.package, on });
    row.mouse_as_touch = on;
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keymapMouseBusy.value = null;
  }
}

async function confirmKeymapDelete(): Promise<void> {
  const row = pendingKeymapDelete.value;
  pendingKeymapDelete.value = null;
  if (!row || keymapBusy.value) return;
  keymapBusy.value = true;
  try {
    await invoke("keymap_delete", { name: props.id, package: row.package });
    toasts.push(settings.t("instance.keymap.removed"));
    await loadKeymap();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keymapBusy.value = false;
  }
}
</script>

<template>
  <details class="group rounded-xl border bg-card" @toggle="onToggle">
    <summary class="flex cursor-pointer list-none items-center gap-2.5 px-4 py-3 [&::-webkit-details-marker]:hidden">
      <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
      <Keyboard class="size-4 shrink-0 text-muted-foreground" />
      <span class="text-sm font-medium">{{ settings.t("instance.keymap.title") }}</span>
      <Badge v-if="keymap" variant="secondary" class="text-[10px]">{{ keymap.length }}</Badge>
      <span class="ml-auto hidden text-xs font-normal text-muted-foreground sm:inline">
        {{ settings.t("instance.keymap.hint") }}
      </span>
    </summary>
    <div class="space-y-3 border-t px-4 py-3">
      <div class="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          class="h-7 px-2 text-xs"
          :disabled="keymapBusy || (keymap?.length ?? 0) > 0"
          @click="void createKeymap()"
        >
          <Keyboard class="size-3.5" />
          {{ settings.t("instance.keymap.create") }}
        </Button>
        <Button
          size="sm"
          variant="outline"
          class="h-7 px-2 text-xs"
          :disabled="keymapBusy"
          @click="pickKeymapFile(null)"
        >
          <Upload class="size-3.5" />
          {{ settings.t("instance.keymap.importDefault") }}
        </Button>
      </div>
      <div class="space-y-2 rounded-lg border bg-muted/20 p-3">
        <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
          <AppWindow class="size-3.5 text-muted-foreground" />
          <span class="text-xs font-medium">{{ settings.t("instance.keymap.overlayTitle") }}</span>
          <span class="text-[11px] text-muted-foreground">{{ settings.t("instance.keymap.overlayHint") }}</span>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <template v-if="appsError">
            <span class="text-xs text-muted-foreground">{{ settings.t("instance.keymap.overlayUnavailable") }}</span>
            <Button size="sm" variant="ghost" class="h-7 px-2 text-xs" :disabled="appsLoading" @click="void loadApps()">
              <RefreshCw class="size-3.5" :class="appsLoading && 'animate-spin'" />
              {{ settings.t("common.retry") }}
            </Button>
          </template>
          <template v-else>
            <div class="min-w-0 flex-1">
              <Select v-model="keymapOverlayPackage">
                <SelectTrigger class="h-8 w-full text-xs" :disabled="appsLoading" :aria-label="settings.t('instance.keymap.overlayTitle')">
                  <SelectValue :placeholder="settings.t(appsLoading ? 'common.loading' : 'instance.keymap.overlayPlaceholder')" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="pkg in apps" :key="pkg" :value="pkg">
                    <span class="font-mono">{{ pkg }}</span>
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <Button
              size="sm"
              variant="outline"
              class="h-7 px-2 text-xs"
              :disabled="keymapBusy || !keymapOverlayPackage"
              @click="pickKeymapFile(keymapOverlayPackage)"
            >
              <Upload class="size-3.5" />
              {{ settings.t("instance.keymap.importFor") }}
            </Button>
          </template>
        </div>
      </div>
      <input
        ref="keymapFileInput"
        type="file"
        accept=".json,application/json"
        class="hidden"
        @change="onKeymapFilePicked"
      />
      <div v-if="keymapError" class="flex flex-wrap items-center gap-2 text-sm text-destructive">
        <span class="min-w-0 break-words">{{ keymapError }}</span>
        <Button size="sm" variant="outline" class="h-7 px-2 text-xs" :disabled="keymapLoading" @click="void loadKeymap()">
          <RefreshCw class="size-3.5" :class="keymapLoading && 'animate-spin'" />
          {{ settings.t("common.retry") }}
        </Button>
      </div>
      <ul v-else-if="keymapLoading" class="space-y-2">
        <li v-for="row in 2" :key="row"><Skeleton class="h-7 w-full" /></li>
      </ul>
      <p v-else-if="keymap && !keymap.length" class="text-sm text-muted-foreground">
        {{ settings.t("instance.keymap.empty") }}
      </p>
      <ul v-else-if="keymap" class="divide-y rounded-lg border">
        <li v-for="row in keymap" :key="row.package ?? ''" class="px-3 py-2">
          <div class="flex flex-wrap items-center gap-2">
            <span class="flex min-w-0 flex-1 items-center gap-2">
              <AppWindow v-if="row.package" class="size-4 shrink-0 text-muted-foreground" />
              <Keyboard v-else class="size-4 shrink-0 text-muted-foreground" />
              <span class="min-w-0">
                <span
                  class="block truncate text-sm"
                  :class="row.package && 'font-mono text-xs'"
                >
                  {{ row.package ?? settings.t("instance.keymap.default") }}
                </span>
                <span class="block text-[11px] text-muted-foreground">
                  {{ settings.t("instance.keymap.bindings", { n: row.mappings }) }}
                </span>
              </span>
            </span>
            <span
              class="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground"
              :title="settings.t('instance.keymap.mouseHint')"
            >
              <Mouse class="size-3.5" />
              <span class="hidden sm:inline">{{ settings.t("instance.keymap.mouseAsTouch") }}</span>
              <Switch
                :id="`keymap-mouse-${row.package ?? 'default'}`"
                :model-value="row.mouse_as_touch"
                :aria-label="settings.t('instance.keymap.mouseAsTouch')"
                :disabled="(row.warnings.length > 0 && row.mappings === 0) || keymapMouseBusy !== null"
                @update:model-value="void toggleKeymapMouse(row, Boolean($event))"
              />
            </span>
            <Button
              size="icon-sm"
              variant="ghost"
              class="size-7 shrink-0 text-muted-foreground hover:text-destructive"
              :aria-label="settings.t('instance.keymap.remove')"
              @click="pendingKeymapDelete = row"
            >
              <Trash2 class="size-3.5" />
            </Button>
          </div>
          <ul v-if="row.warnings.length" class="mt-1 space-y-0.5">
            <li
              v-for="warning in row.warnings"
              :key="warning"
              class="flex items-start gap-1.5 text-xs text-muted-foreground"
            >
              <AlertTriangle class="mt-0.5 size-3 shrink-0" />
              {{ warning }}
            </li>
          </ul>
        </li>
      </ul>
    </div>
  </details>

  <ConfirmDialog
    :open="!!pendingKeymapDelete"
    :title="settings.t('instance.keymap.remove.title')"
    :description="
      pendingKeymapDelete?.package
        ? settings.t('instance.keymap.remove.bodyPkg', { pkg: pendingKeymapDelete.package, name })
        : settings.t('instance.keymap.remove.bodyDefault', { name })
    "
    :confirm-label="settings.t('instance.keymap.confirm')"
    destructive
    @update:open="pendingKeymapDelete = null"
    @confirm="confirmKeymapDelete"
  />
</template>
