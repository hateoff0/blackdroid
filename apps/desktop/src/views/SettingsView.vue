<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { Copy, HardDriveDownload, Loader2, RefreshCw, Trash2 } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { errorText, rpc } from "@/api/daemon";
import type { CacheCleanResult, CacheList, GpuMode } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore, type Language, type Theme } from "@/stores/settings";
import { useUpdatesStore } from "@/stores/updates";
import type { MessageKey } from "@/lib/i18n";
import { shortcutFromEvent, isModifierKey } from "@/lib/shortcut";
import { useShortcutsStore } from "@/stores/shortcuts";
import { useToastStore } from "@/stores/toasts";

const settings = useSettingsStore();
const shortcuts = useShortcutsStore();
const daemon = useDaemonStore();
const host = useHostStore();
const updates = useUpdatesStore();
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

interface TrayStatus {
  available: boolean;
  active: boolean;
}

type SettingsTab = "general" | "instances" | "gpu" | "updates" | "system" | "maintenance";
type SettingsCard =
  | "appearance"
  | "window"
  | "instances"
  | "gpu"
  | "system"
  | "cache"
  | "updates"
  | "about"
  | "shortcuts"
  | "uninstall";

const tabs: { id: SettingsTab; label: MessageKey }[] = [
  { id: "general", label: "settings.tabs.general" },
  { id: "instances", label: "settings.tabs.instances" },
  { id: "gpu", label: "settings.tabs.gpu" },
  { id: "updates", label: "settings.tabs.updates" },
  { id: "system", label: "settings.tabs.system" },
  { id: "maintenance", label: "settings.tabs.maintenance" },
];

const tabCards: Record<SettingsTab, SettingsCard[]> = {
  general: ["appearance", "window", "shortcuts", "about"],
  instances: ["instances"],
  gpu: ["gpu"],
  updates: ["updates"],
  system: ["system", "cache"],
  maintenance: ["uninstall"],
};

const activeTab = ref<SettingsTab>("general");
const page = ref<HTMLElement | null>(null);

function selectTab(tab: SettingsTab): void {
  activeTab.value = tab;
  page.value?.closest("main")?.scrollTo({ top: 0 });
}

function onTabKey(event: KeyboardEvent, index: number): void {
  const last = tabs.length - 1;
  let next: number;
  if (event.key === "ArrowRight") next = index === last ? 0 : index + 1;
  else if (event.key === "ArrowLeft") next = index === 0 ? last : index - 1;
  else if (event.key === "Home") next = 0;
  else if (event.key === "End") next = last;
  else return;
  event.preventDefault();
  selectTab(tabs[next].id);
  void nextTick(() => document.getElementById(`settings-tab-${tabs[next].id}`)?.focus());
}

function shows(card: SettingsCard): boolean {
  return tabCards[activeTab.value].includes(card);
}

const configRows = ref<ConfigRow[] | null>(null);
const configLoading = ref(false);
const configError = ref<string | null>(null);
const configSaving = ref(false);
const autostart = ref(false);
const autostartBusy = ref(false);
const autostartLoading = ref(true);
const trayAvailable = ref(false);
const trayActive = ref(false);
const trayBusy = ref(false);
const trayLoading = ref(true);
const gpuBusy = ref(false);
const gpuPending = ref<{ mode: GpuMode; nativeGl?: boolean } | null>(null);
const uninstallBusy = ref(false);
const launcherPending = ref(false);
const keepDataPending = ref(false);
const uninstallPending = ref(false);

const modeOptions: { value: string; label: MessageKey }[] = [
  { value: "shell", label: "create.mode.shell" },
  { value: "direct", label: "create.mode.direct" },
  { value: "headless", label: "create.mode.headless" },
];
const shellToggles: { key: string; label: MessageKey; hint: MessageKey }[] = [
  { key: "user.sidebar", label: "settings.window.sidebar", hint: "settings.window.sidebarHint" },
];
const panelSides: { value: string; label: MessageKey }[] = [
  { value: "left", label: "settings.window.panelLeft" },
  { value: "right", label: "settings.window.panelRight" },
];
const limitModes: { value: string; label: MessageKey }[] = [
  { value: "off", label: "settings.instances.off" },
  { value: "soft", label: "settings.instances.soft" },
  { value: "hard", label: "settings.instances.hard" },
];
const shortcutRows: { key: string; label: MessageKey }[] = [
  { key: "user.key_fullscreen", label: "settings.shortcut.fullscreen" },
  { key: "user.key_sidebar", label: "settings.shortcut.sidebar" },
  { key: "user.key_palette", label: "settings.shortcut.palette" },
  { key: "user.key_new_instance", label: "settings.shortcut.create" },
];
const shortcutDefaults: Record<string, string> = {
  "user.key_fullscreen": "F11",
  "user.key_sidebar": "F10",
  "user.key_palette": "Ctrl+K",
  "user.key_new_instance": "Ctrl+N",
};
const managedKeys = new Set([
  "user.default_mode",
  "user.panel_position",
  ...shellToggles.map((row) => row.key),
  ...shortcutRows.map((row) => row.key),
]);
const otherRows = computed(() => (configRows.value ?? []).filter((row) => !managedKeys.has(row.key)));
const listening = ref<string | null>(null);
const shortcutCard = ref<HTMLElement | null>(null);

function configValue(key: string): unknown {
  return configRows.value?.find((row) => row.key === key)?.value;
}

function configBool(key: string): boolean {
  return configValue(key) !== false;
}

function defaultMode(): string {
  const value = configValue("user.default_mode");
  return typeof value === "string" ? value : "shell";
}

function panelPosition(): string {
  return configValue("user.panel_position") === "left" ? "left" : "right";
}

function shortcutValue(key: string): string {
  const value = configValue(key);
  return typeof value === "string" && value ? value : (shortcutDefaults[key] ?? "");
}

async function loadConfig(): Promise<void> {
  if (!isTauri() || configLoading.value) return;
  configLoading.value = true;
  try {
    configRows.value = await invoke<ConfigRow[]>("config_list");
    configError.value = null;
  } catch (reason) {
    configError.value = errorText(reason);
  } finally {
    configLoading.value = false;
  }
}

async function loadAutostart(): Promise<void> {
  if (!isTauri()) {
    autostartLoading.value = false;
    return;
  }
  try {
    autostart.value = await invoke<boolean>("autostart_enabled");
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    autostartLoading.value = false;
  }
}

async function setAutostart(enabled: boolean): Promise<void> {
  if (!isTauri() || autostartBusy.value) return;
  autostartBusy.value = true;
  try {
    autostart.value = await invoke<boolean>("set_autostart", { enabled });
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    autostartBusy.value = false;
  }
}

async function loadTray(): Promise<void> {
  if (!isTauri()) {
    trayLoading.value = false;
    return;
  }
  try {
    const status = await invoke<TrayStatus>("tray_status");
    trayAvailable.value = status.available;
    trayActive.value = status.active;
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    trayLoading.value = false;
  }
}

async function setTray(enabled: boolean): Promise<void> {
  if (!isTauri() || trayBusy.value) return;
  trayBusy.value = true;
  try {
    const status = await invoke<TrayStatus>("tray_set_enabled", { enabled });
    trayAvailable.value = status.available;
    trayActive.value = status.active;
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    trayBusy.value = false;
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
  try {
    await navigator.clipboard.writeText(`sudo bdroid config set ${row.key} ${value}`);
    toasts.push(settings.t("settings.system.copied"));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

async function setConfigBool(key: string, value: boolean): Promise<void> {
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    await invoke("config_set", { key, value: String(value) });
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

async function setDefaultMode(value: string): Promise<void> {
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    await invoke("config_set", { key: "user.default_mode", value });
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

async function setPanelPosition(value: string): Promise<void> {
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    await invoke("config_set", { key: "user.panel_position", value });
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

function limitValue(): number {
  const value = configValue("user.max_running_instances");
  return typeof value === "number" ? value : Number(value) || 0;
}

function limitMode(): string {
  const value = configValue("user.instance_limit_mode");
  return typeof value === "string" ? value : "off";
}

async function setUserConfig(key: string, value: string): Promise<void> {
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    await invoke("config_set", { key, value });
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

function setLimit(raw: string): void {
  const value = Math.max(0, Math.trunc(Number(raw) || 0));
  void setUserConfig("user.max_running_instances", String(value));
}

const switchableGpuModes = computed(
  () => host.gpu?.modes.filter((mode) => mode.mode !== "mesa") ?? [],
);
const nvidiaHost = computed(
  () => host.gpu?.renderers.some((renderer) => renderer.driver === "nvidia") ?? false,
);
const hostGpuMode = computed(() => host.gpu?.host_mode ?? null);
const nativeGlSupported = computed(
  () => hostGpuMode.value === "nvidia-prolapse" || hostGpuMode.value === "glibc-shim",
);
const nativeGlOn = computed(() => host.gpu?.host_native_gl === true);

const gpuStates: Record<string, MessageKey> = {
  ready: "settings.gpu.state.ready",
  stale: "settings.gpu.state.stale",
  missing: "settings.gpu.state.missing",
  unavailable: "settings.gpu.state.unavailable",
};

function gpuLabel(mode: string): string {
  return settings.t(`instance.gpu.${mode}` as MessageKey);
}

function gpuState(state: string): string {
  const key = gpuStates[state];
  return key ? settings.t(key) : state;
}

function glState(on: boolean): string {
  return settings.t(on ? "common.on" : "common.off");
}

function queueGpuMode(mode: GpuMode, state: string): void {
  if (gpuBusy.value) return;
  if (hostGpuMode.value === mode && state === "ready") return;
  gpuPending.value = { mode };
}

const gpuConfirmTitle = computed(() => {
  const pending = gpuPending.value;
  if (!pending) return "";
  if (pending.nativeGl !== undefined) {
    return settings.t("settings.gpu.glConfirm.title", { state: glState(pending.nativeGl) });
  }
  if (hostGpuMode.value === pending.mode) {
    return settings.t("settings.gpu.confirm.reapplyTitle", { mode: gpuLabel(pending.mode) });
  }
  if (!hostGpuMode.value) {
    return settings.t("settings.gpu.confirm.enableTitle", { to: gpuLabel(pending.mode) });
  }
  return settings.t("settings.gpu.confirm.title", {
    from: gpuLabel(hostGpuMode.value),
    to: gpuLabel(pending.mode),
  });
});
const gpuConfirmBody = computed(() => {
  const pending = gpuPending.value;
  if (!pending) return "";
  if (pending.nativeGl === undefined) return settings.t("settings.gpu.confirm.body");
  return settings.t("settings.gpu.glConfirm.body", { state: glState(pending.nativeGl) });
});
const gpuConfirmLabel = computed(() =>
  gpuPending.value?.nativeGl === undefined
    ? settings.t("settings.gpu.confirm.action")
    : settings.t("settings.gpu.glConfirm.action"),
);

function queueNativeGl(value: boolean): void {
  const mode = hostGpuMode.value;
  if (!mode || !nativeGlSupported.value) return;
  gpuPending.value = { mode, nativeGl: value };
}

function confirmGpu(): void {
  const pending = gpuPending.value;
  gpuPending.value = null;
  if (pending) void switchGpu(pending.mode, pending.nativeGl);
}

async function switchGpu(mode: GpuMode, nativeGl?: boolean): Promise<void> {
  if (gpuBusy.value) return;
  gpuBusy.value = true;
  try {
    await invoke("host_action", { action: "gpu-switch", value: mode, nativeGl });
    if (nativeGl === undefined) {
      toasts.push(settings.t("settings.gpu.switched", { mode: gpuLabel(mode) }), "info");
    } else {
      toasts.push(
        settings.t("settings.gpu.glSwitched", { state: glState(nativeGl) }),
        "info",
      );
    }
    await host.load(true);
    await daemon.refresh();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    gpuBusy.value = false;
  }
}

async function removeLauncher(): Promise<void> {
  launcherPending.value = false;
  if (uninstallBusy.value) return;
  uninstallBusy.value = true;
  try {
    await invoke("host_action", { action: "uninstall-launcher" });
    toasts.push(settings.t("settings.uninstall.launcherDone"), "info");
    setTimeout(() => void closeLauncher(), 1200);
  } catch (reason) {
    toasts.push(errorText(reason));
    uninstallBusy.value = false;
  }
}

async function removeKeepData(): Promise<void> {
  keepDataPending.value = false;
  if (uninstallBusy.value) return;
  uninstallBusy.value = true;
  try {
    await invoke("host_action", { action: "uninstall-keep-data" });
    toasts.push(settings.t("settings.uninstall.keepDone"), "info");
    setTimeout(() => void closeLauncher(), 1200);
  } catch (reason) {
    toasts.push(errorText(reason));
    uninstallBusy.value = false;
  }
}

async function removeEverything(): Promise<void> {
  uninstallPending.value = false;
  if (uninstallBusy.value) return;
  uninstallBusy.value = true;
  try {
    await invoke("host_action", { action: "uninstall-all" });
    toasts.push(settings.t("settings.uninstall.allDone"), "info");
    setTimeout(() => void closeLauncher(), 1200);
  } catch (reason) {
    toasts.push(errorText(reason));
    uninstallBusy.value = false;
  }
}

async function closeLauncher(): Promise<void> {
  if (!isTauri()) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().close();
}

function stopListening(): void {
  listening.value = null;
  window.removeEventListener("keydown", onShortcutKey, true);
  window.removeEventListener("pointerdown", onShortcutOutside, true);
}

function onShortcutOutside(event: PointerEvent): void {
  if (shortcutCard.value?.contains(event.target as Node)) return;
  stopListening();
}

function startListening(key: string): void {
  stopListening();
  listening.value = key;
  window.addEventListener("keydown", onShortcutKey, true);
  window.addEventListener("pointerdown", onShortcutOutside, true);
}

function toggleListening(key: string): void {
  if (listening.value === key) stopListening();
  else startListening(key);
}

function onShortcutKey(event: KeyboardEvent): void {
  if (!listening.value || isModifierKey(event.key)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (event.key === "Escape") {
    stopListening();
    return;
  }
  const key = listening.value;
  const shellOnly = key === "user.key_fullscreen" || key === "user.key_sidebar";
  const value = shortcutFromEvent(event, shellOnly);
  if (!value) {
    const message = shellOnly ? "settings.shortcut.shellKey" : "settings.shortcut.launcherKey";
    toasts.push(settings.t(message));
    return;
  }
  void saveShortcut(key, value);
}

async function saveShortcut(key: string, value: string): Promise<void> {
  stopListening();
  if (configSaving.value) return;
  configSaving.value = true;
  try {
    await invoke("config_set", { key, value });
    await shortcuts.load();
    toasts.push(settings.t("settings.system.updated"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    configSaving.value = false;
    await loadConfig();
  }
}

const cache = ref<CacheList | null>(null);
const cacheLoading = ref(false);
const cacheBusy = ref(false);
const cacheError = ref<string | null>(null);
const pendingPurge = ref(false);

async function loadCache(): Promise<void> {
  if (cacheLoading.value) return;
  cacheLoading.value = true;
  try {
    cache.value = await rpc<CacheList>("cache.list");
    cacheError.value = null;
  } catch (reason) {
    cacheError.value = errorText(reason);
  } finally {
    cacheLoading.value = false;
  }
}

async function cleanCache(all: boolean): Promise<void> {
  if (cacheBusy.value) return;
  cacheBusy.value = true;
  try {
    const result = await rpc<CacheCleanResult>("cache.clean", { kind: null, id: null, all });
    toasts.push(settings.t("settings.cache.freed", { n: result.removed, size: formatBytes(result.bytes) }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    cacheBusy.value = false;
    await loadCache();
  }
}

function checkedTime(): string {
  if (!updates.checkedAt) return "";
  return new Date(updates.checkedAt).toLocaleString(settings.locale, {
    dateStyle: "short",
    timeStyle: "short",
  });
}

function setAutoUpdate(enabled: boolean): void {
  settings.autoUpdateCheck = enabled;
  if (enabled) void updates.autoCheck();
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
  void host.load(true);
  void loadCache();
  void loadConfig();
  void loadAutostart();
  void loadTray();
  if (!isTauri()) return;
  version.value = await getVersion();
});
onUnmounted(stopListening);
</script>

<template>
  <section ref="page" class="mx-auto max-w-3xl space-y-5">
    <header>
      <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("settings.title") }}</h1>
      <p class="mt-1 text-sm text-muted-foreground">
        {{ settings.t("settings.subtitle") }}
        <span v-if="configSaving" class="text-foreground">· {{ settings.t("settings.saving") }}</span>
      </p>
    </header>

    <div
      class="sticky top-0 z-10 -mx-2 flex flex-wrap gap-0.5 rounded-lg border bg-background/95 p-1 shadow-xs backdrop-blur"
      role="tablist"
      :aria-label="settings.t('settings.tabs.label')"
    >
      <Button
        v-for="(tab, index) in tabs"
        :id="`settings-tab-${tab.id}`"
        :key="tab.id"
        type="button"
        role="tab"
        size="sm"
        class="h-7 px-2.5 text-xs"
        :variant="activeTab === tab.id ? 'secondary' : 'ghost'"
        :aria-selected="activeTab === tab.id"
        aria-controls="settings-panel"
        :tabindex="activeTab === tab.id ? 0 : -1"
        @click="selectTab(tab.id)"
        @keydown="onTabKey($event, index)"
      >
        {{ settings.t(tab.label) }}
      </Button>
    </div>

    <div
      id="settings-panel"
      role="tabpanel"
      :aria-labelledby="`settings-tab-${activeTab}`"
      class="space-y-5"
    >
      <Card v-if="shows('appearance')" size="sm">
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

      <Card v-if="shows('window')" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("settings.window") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="flex items-start justify-between gap-4">
            <div>
              <Label>{{ settings.t("settings.remember") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.rememberHint") }}</p>
            </div>
            <Switch
              :model-value="settings.rememberWindow"
              :aria-label="settings.t('settings.remember')"
              @update:model-value="settings.rememberWindow = $event"
            />
          </div>

          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.autostart") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.autostartHint") }}</p>
            </div>
            <Switch
              :model-value="autostart"
              :disabled="autostartBusy || autostartLoading"
              :aria-label="settings.t('settings.autostart')"
              @update:model-value="void setAutostart($event)"
            />
          </div>

          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.tray") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">
                {{
                  settings.t(
                    trayAvailable ? "settings.trayHint" : "settings.trayUnavailable",
                  )
                }}
              </p>
            </div>
            <Switch
              :model-value="trayActive"
              :disabled="trayBusy || trayLoading || !trayAvailable"
              :aria-label="settings.t('settings.tray')"
              @update:model-value="void setTray($event)"
            />
          </div>

          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.window.defaultMode") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.window.defaultModeHint") }}</p>
            </div>
            <div
              class="flex shrink-0 items-center gap-0.5 rounded-md border p-0.5"
              role="group"
              :aria-label="settings.t('settings.window.defaultMode')"
            >
              <Button
                v-for="mode in modeOptions"
                :key="mode.value"
                type="button"
                size="sm"
                class="h-7 px-2.5 text-xs"
                :variant="defaultMode() === mode.value ? 'secondary' : 'ghost'"
                :aria-pressed="defaultMode() === mode.value"
                :disabled="configSaving"
                @click="void setDefaultMode(mode.value)"
              >
                {{ settings.t(mode.label) }}
              </Button>
            </div>
          </div>

          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.window.panelPosition") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.window.panelPositionHint") }}</p>
            </div>
            <div
              class="flex shrink-0 items-center gap-0.5 rounded-md border p-0.5"
              role="group"
              :aria-label="settings.t('settings.window.panelPosition')"
            >
              <Button
                v-for="side in panelSides"
                :key="side.value"
                type="button"
                size="sm"
                class="h-7 px-2.5 text-xs"
                :variant="panelPosition() === side.value ? 'secondary' : 'ghost'"
                :aria-pressed="panelPosition() === side.value"
                :disabled="configSaving"
                @click="void setPanelPosition(side.value)"
              >
                {{ settings.t(side.label) }}
              </Button>
            </div>
          </div>

          <div
            v-for="toggle in shellToggles"
            :key="toggle.key"
            class="flex items-start justify-between gap-4 border-t pt-4"
          >
            <div>
              <Label>{{ settings.t(toggle.label) }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t(toggle.hint) }}</p>
            </div>
            <Switch
              :model-value="configBool(toggle.key)"
              :disabled="configSaving"
              :aria-label="settings.t(toggle.label)"
              @update:model-value="void setConfigBool(toggle.key, $event)"
            />
          </div>
        </CardContent>
      </Card>

      <Card v-if="shows('instances')" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("settings.instances.title") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="flex items-start justify-between gap-4">
            <div>
              <Label for="running-limit">{{ settings.t("settings.instances.limit") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.instances.limitHint") }}</p>
            </div>
            <Input
              id="running-limit"
              type="number"
              min="0"
              step="1"
              class="h-8 w-20 shrink-0 text-right"
              :model-value="limitValue()"
              :disabled="configSaving"
              @change="setLimit(($event.target as HTMLInputElement).value)"
            />
          </div>
          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.instances.mode") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.instances.modeHint") }}</p>
            </div>
            <div
              class="flex shrink-0 items-center gap-0.5 rounded-md border p-0.5"
              role="group"
              :aria-label="settings.t('settings.instances.mode')"
            >
              <Button
                v-for="mode in limitModes"
                :key="mode.value"
                type="button"
                size="sm"
                class="h-7 px-2.5 text-xs"
                :variant="limitMode() === mode.value ? 'secondary' : 'ghost'"
                :aria-pressed="limitMode() === mode.value"
                :disabled="configSaving"
                @click="void setUserConfig('user.instance_limit_mode', mode.value)"
              >
                {{ settings.t(mode.label) }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card v-if="shows('gpu')" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("settings.gpu.title") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-4">
          <p class="text-xs text-muted-foreground">{{ settings.t("settings.gpu.hint") }}</p>
          <ErrorBanner v-if="host.errors.gpu" :message="host.errors.gpu" />
          <div v-else-if="host.loading && !host.gpu" class="space-y-2">
            <Skeleton class="h-8 w-full rounded-lg" />
          </div>
          <template v-else-if="host.gpu">
            <div class="rounded-lg border bg-muted/30 p-3">
              <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                  <p class="text-xs text-muted-foreground">{{ settings.t("settings.gpu.current") }}</p>
                  <p class="mt-0.5 text-base font-medium">
                    {{ host.gpu.host_mode ? gpuLabel(host.gpu.host_mode) : settings.t("settings.gpu.none") }}
                  </p>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <Badge v-if="gpuBusy" variant="outline">
                    <Loader2 class="animate-spin" />
                    {{ settings.t("settings.gpu.switching") }}
                  </Badge>
                  <Badge v-else-if="host.gpu.host_mode" variant="secondary">
                    {{ settings.t("settings.gpu.active") }}
                  </Badge>
                  <Badge v-if="nativeGlSupported" variant="outline">
                    {{ settings.t("settings.gpu.nativeGl") }}: {{ glState(nativeGlOn) }}
                  </Badge>
                </div>
              </div>
            </div>
            <p v-if="nvidiaHost && hostGpuMode === 'mesa'" class="text-xs text-muted-foreground">
              {{ settings.t("settings.gpu.mesaHint") }}
            </p>
            <p v-if="!nvidiaHost" class="text-xs text-muted-foreground">
              {{ settings.t("settings.gpu.requiresNvidia") }}
            </p>
            <template v-else>
              <div class="space-y-2" role="radiogroup" :aria-label="settings.t('settings.gpu.title')">
                <button
                  v-for="mode in switchableGpuModes"
                  :key="mode.mode"
                  type="button"
                  role="radio"
                  :aria-checked="host.gpu.host_mode === mode.mode"
                  :disabled="gpuBusy || mode.state === 'unavailable'"
                  class="flex w-full items-start gap-3 rounded-lg border p-3 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-60"
                  :class="host.gpu.host_mode === mode.mode ? 'border-primary bg-primary/5' : 'border-border hover:bg-muted/50'"
                  @click="queueGpuMode(mode.mode, mode.state)"
                >
                  <span
                    class="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border"
                    :class="host.gpu.host_mode === mode.mode ? 'border-primary' : 'border-muted-foreground/40'"
                    aria-hidden="true"
                  >
                    <span v-if="host.gpu.host_mode === mode.mode" class="size-2 rounded-full bg-primary" />
                  </span>
                  <span class="min-w-0 flex-1">
                    <span class="flex flex-wrap items-center gap-2">
                      <span class="text-sm font-medium">{{ gpuLabel(mode.mode) }}</span>
                      <Badge v-if="host.gpu.host_mode === mode.mode" variant="secondary">
                        {{ settings.t("settings.gpu.active") }}
                      </Badge>
                      <Badge v-if="host.gpu.recommended === mode.mode" variant="outline">
                        {{ settings.t("settings.gpu.recommended") }}
                      </Badge>
                      <Badge v-if="mode.state !== 'ready'" variant="outline">
                        {{ gpuState(mode.state) }}
                      </Badge>
                    </span>
                    <span class="mt-1 block break-words text-xs text-muted-foreground">{{ mode.detail }}</span>
                  </span>
                </button>
              </div>
              <div
                v-if="nativeGlSupported"
                class="flex items-start justify-between gap-4 border-t pt-4"
              >
                <div>
                  <Label>{{ settings.t("settings.gpu.nativeGl") }}</Label>
                  <p class="mt-1 text-xs text-muted-foreground">
                    {{ settings.t("settings.gpu.nativeGlHint") }}
                  </p>
                  <p class="mt-1 text-xs font-medium">
                    {{ settings.t("settings.gpu.nativeGlCurrent", { state: glState(nativeGlOn) }) }}
                  </p>
                </div>
                <Switch
                  :model-value="nativeGlOn"
                  :disabled="gpuBusy"
                  :aria-label="settings.t('settings.gpu.nativeGl')"
                  @update:model-value="queueNativeGl"
                />
              </div>
              <p class="text-xs text-muted-foreground">{{ settings.t("settings.gpu.warning") }}</p>
            </template>
          </template>
        </CardContent>
      </Card>

      <Card v-if="shows('system')" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("settings.system.title") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-1">
          <p class="pb-1 text-xs text-muted-foreground">{{ settings.t("settings.system.hint") }}</p>
          <ErrorBanner v-if="configError" :message="configError">
            <Button size="sm" variant="outline" class="mt-2" :disabled="configLoading" @click="loadConfig">
              <RefreshCw :class="{ 'animate-spin': configLoading }" />
              {{ settings.t("common.retry") }}
            </Button>
          </ErrorBanner>
          <div v-else-if="configLoading && !configRows" class="space-y-2">
            <Skeleton v-for="index in 3" :key="index" class="h-10 w-full rounded-lg" />
          </div>
          <div v-for="row in otherRows" :key="row.key" class="flex items-center gap-3 border-t py-2">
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
            <template v-else-if="row.root">
              <span class="font-mono text-xs text-muted-foreground">{{ configText(row.value) }}</span>
              <Button
                size="icon-sm"
                variant="ghost"
                :title="settings.t('settings.system.copy')"
                :aria-label="settings.t('settings.system.copy')"
                @click="copySetCommand(row)"
              >
                <Copy />
              </Button>
            </template>
            <span v-else class="font-mono text-xs text-muted-foreground">{{ configText(row.value) }}</span>
          </div>
        </CardContent>
      </Card>

      <Card v-if="shows('cache')" size="sm">
        <CardHeader class="flex flex-row items-center justify-between space-y-0">
          <CardTitle>{{ settings.t("settings.cache.title") }}</CardTitle>
          <span v-if="cache" class="text-xs text-muted-foreground">{{ formatBytes(cache.total_bytes) }}</span>
        </CardHeader>
        <CardContent class="space-y-3">
          <ErrorBanner v-if="cacheError" :message="cacheError">
            <Button size="sm" variant="outline" class="mt-2" :disabled="cacheLoading" @click="loadCache">
              <RefreshCw :class="{ 'animate-spin': cacheLoading }" />
              {{ settings.t("common.retry") }}
            </Button>
          </ErrorBanner>
          <div v-else-if="cacheLoading && !cache" class="space-y-2">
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
            <Button
              size="sm"
              variant="outline"
              :disabled="cacheLoading || cacheBusy || !cache?.entries.some((entry) => entry.partial)"
              @click="void cleanCache(false)"
            >
              {{ settings.t("settings.cache.cleanPartial") }}
            </Button>
            <Button
              size="sm"
              variant="destructive"
              :disabled="cacheLoading || cacheBusy || !cache?.entries.length"
              @click="pendingPurge = true"
            >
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

      <Card v-if="shows('updates')" size="sm">
        <CardHeader class="flex flex-row items-center justify-between space-y-0">
          <CardTitle>{{ settings.t("settings.updates.title") }}</CardTitle>
          <Button size="sm" variant="outline" :disabled="updates.loading" @click="void updates.check(true)">
            <RefreshCw class="size-4" :class="updates.loading && 'animate-spin'" />
            {{ settings.t(updates.loading ? "settings.updates.checking" : "settings.updates.check") }}
          </Button>
        </CardHeader>
        <CardContent class="space-y-3">
          <div class="flex items-start justify-between gap-4">
            <div>
              <Label>{{ settings.t("settings.updates.auto") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.updates.autoHint") }}</p>
            </div>
            <Switch
              :model-value="settings.autoUpdateCheck"
              :aria-label="settings.t('settings.updates.auto')"
              @update:model-value="setAutoUpdate"
            />
          </div>
          <p class="border-t pt-3 text-xs text-muted-foreground">{{ settings.t("settings.updates.hint") }}</p>
          <ErrorBanner v-if="updates.error" :message="updates.error">
            <Button size="sm" variant="outline" class="mt-2" :disabled="updates.loading" @click="void updates.check(true)">
              <RefreshCw :class="{ 'animate-spin': updates.loading }" />
              {{ settings.t("common.retry") }}
            </Button>
          </ErrorBanner>
          <div v-else-if="updates.loading && !updates.result" class="space-y-2">
            <Skeleton class="h-8 w-full rounded-lg" />
          </div>
          <p v-else-if="!updates.result" class="text-sm text-muted-foreground">
            {{ settings.t("settings.updates.never") }}
          </p>
          <template v-else>
            <p v-if="updates.checkedAt" class="text-xs text-muted-foreground">
              {{ settings.t("settings.updates.checkedAt", { time: checkedTime() }) }}
            </p>
            <p v-if="updates.count" class="text-sm">
              {{ settings.t("settings.updates.available", { n: updates.count }) }}
            </p>
            <p v-else-if="!updates.result.errors.length" class="text-sm">
              {{ settings.t("settings.updates.current") }}
            </p>
            <ul v-if="updates.count" class="divide-y text-sm">
              <li
                v-for="item in updates.result.runtimes"
                :key="item.installed"
                class="flex flex-wrap items-center gap-2 py-1.5"
              >
                <Badge variant="outline" class="text-[10px]">{{ settings.t("settings.updates.runtime") }}</Badge>
                <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ item.installed }} → {{ item.available }}</span>
              </li>
              <li
                v-for="item in updates.result.images"
                :key="item.installed"
                class="flex flex-wrap items-center gap-2 py-1.5"
              >
                <Badge variant="outline" class="text-[10px]">{{ settings.t("settings.updates.image") }}</Badge>
                <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ item.installed }} → {{ item.available }}</span>
              </li>
            </ul>
            <p v-if="updates.count" class="text-xs text-muted-foreground">
              {{ settings.t("settings.updates.installHint") }}
            </p>
            <ul v-if="updates.result.errors.length" class="space-y-1 text-xs text-muted-foreground">
              <li v-for="message in updates.result.errors" :key="message">
                {{ settings.t("settings.updates.warning", { message }) }}
              </li>
            </ul>
          </template>
        </CardContent>
      </Card>

      <div v-if="shows('shortcuts')" ref="shortcutCard">
        <Card size="sm">
          <CardHeader>
            <CardTitle>{{ settings.t("settings.shortcuts") }}</CardTitle>
          </CardHeader>
          <CardContent class="space-y-2.5 text-sm">
            <p class="text-xs text-muted-foreground">{{ settings.t("settings.shortcut.hint") }}</p>
            <div v-for="row in shortcutRows" :key="row.key" class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t(row.label) }}</span>
              <Button
                size="sm"
                variant="outline"
                class="min-w-28 font-mono text-xs"
                :disabled="configSaving"
                :aria-label="settings.t(row.label)"
                :aria-pressed="listening === row.key"
                @click="toggleListening(row.key)"
              >
                {{ listening === row.key ? settings.t("settings.shortcut.listening") : shortcutValue(row.key) }}
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>

      <Card v-if="shows('about')" size="sm">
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

      <Card v-if="shows('uninstall')" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("settings.uninstall.title") }}</CardTitle>
        </CardHeader>
        <CardContent class="space-y-4">
          <p class="text-xs text-muted-foreground">{{ settings.t("settings.uninstall.hint") }}</p>
          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.uninstall.launcher") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.uninstall.launcherHint") }}</p>
            </div>
            <Button variant="outline" :disabled="uninstallBusy" @click="launcherPending = true">
              <Trash2 />
              {{ settings.t("settings.uninstall.launcherAction") }}
            </Button>
          </div>
          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.uninstall.keep") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.uninstall.keepHint") }}</p>
            </div>
            <Button variant="outline" :disabled="uninstallBusy" @click="keepDataPending = true">
              <Trash2 />
              {{ settings.t("settings.uninstall.keepAction") }}
            </Button>
          </div>
          <div class="flex items-start justify-between gap-4 border-t pt-4">
            <div>
              <Label>{{ settings.t("settings.uninstall.all") }}</Label>
              <p class="mt-1 text-xs text-muted-foreground">{{ settings.t("settings.uninstall.allHint") }}</p>
            </div>
            <Button variant="destructive" :disabled="uninstallBusy" @click="uninstallPending = true">
              <Trash2 />
              {{ settings.t("settings.uninstall.allAction") }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <ConfirmDialog
        :open="gpuPending !== null"
        :title="gpuConfirmTitle"
        :description="gpuConfirmBody"
        :confirm-label="gpuConfirmLabel"
        destructive
        @update:open="gpuPending = null"
        @confirm="confirmGpu"
      />
      <ConfirmDialog
        :open="launcherPending"
        :title="settings.t('settings.uninstall.launcherConfirm.title')"
        :description="settings.t('settings.uninstall.launcherConfirm.body')"
        :confirm-label="settings.t('settings.uninstall.launcherAction')"
        destructive
        @update:open="launcherPending = false"
        @confirm="void removeLauncher()"
      />
      <ConfirmDialog
        :open="keepDataPending"
        :title="settings.t('settings.uninstall.keepConfirm.title')"
        :description="settings.t('settings.uninstall.keepConfirm.body')"
        :confirm-label="settings.t('settings.uninstall.keepAction')"
        destructive
        @update:open="keepDataPending = false"
        @confirm="void removeKeepData()"
      />
      <ConfirmDialog
        :open="uninstallPending"
        :title="settings.t('settings.uninstall.allConfirm.title')"
        :description="settings.t('settings.uninstall.allConfirm.body')"
        :confirm-label="settings.t('settings.uninstall.allAction')"
        destructive
        @update:open="uninstallPending = false"
        @confirm="void removeEverything()"
      />
    </div>
  </section>
</template>
