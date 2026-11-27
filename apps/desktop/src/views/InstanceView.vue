<script setup lang="ts">
import { computed, nextTick, onMounted, reactive, ref, watch } from "vue";
import { RouterLink, useRoute, useRouter } from "vue-router";
import { isTauri, invoke } from "@tauri-apps/api/core";
import { tempDir } from "@tauri-apps/api/path";
import { useIntervalFn } from "@vueuse/core";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  Copy,
  Download,
  Eraser,
  ExternalLink,
  ListTree,
  Home,
  Layers,
  Loader2,
  Mouse,
  PackagePlus,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  ShieldCheck,
  Square,
  Terminal,
  Trash2,
  Undo2,
  Upload,
} from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import StateBadge from "@/components/StateBadge.vue";
import WindowBadge from "@/components/WindowBadge.vue";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import { formatBytes } from "@/lib/format";
import { instanceNumberFields as advFields, mergeWaydroidOptions } from "@/lib/instance-settings";
import type { MessageKey } from "@/lib/i18n";
import type {
  AdbOutput,
  AdbResult,
  DisplayMode,
  ImageBindingResult,
  InstanceLiveStatus,
  InstanceOpParams,
  InstancePlan,
  InstanceSummary,
  LogTailResult,
  WaydroidOptions,
  WindowScale,
} from "@/api/generated";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const route = useRoute();
const router = useRouter();
const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();
const toasts = useToastStore();

const id = computed(() => String(route.params.id));
const instance = computed(() => daemon.find(id.value));
const status = ref<InstanceLiveStatus | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);
const pendingDelete = ref<InstanceSummary | null>(null);
const pendingReset = ref<InstanceSummary | null>(null);

const logs = ref<LogTailResult | null>(null);
const logsShell = ref(false);
const logsLoading = ref(false);
const logsError = ref<string | null>(null);
const logsBox = ref<HTMLElement | null>(null);

async function loadLogs(): Promise<void> {
  if (logsLoading.value) return;
  logsLoading.value = true;
  try {
    logs.value = await rpc<LogTailResult>("logs.tail", {
      name: id.value,
      rootd: false,
      shell: logsShell.value,
      lines: 300,
    });
    logsError.value = null;
    await nextTick();
    if (logsBox.value) logsBox.value.scrollTop = logsBox.value.scrollHeight;
  } catch (reason) {
    logsError.value = errorText(reason);
  } finally {
    logsLoading.value = false;
  }
}

function onLogsToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !logs.value) void loadLogs();
}

async function copyLogs(): Promise<void> {
  if (!logs.value) return;
  try {
    await navigator.clipboard.writeText(logs.value.lines.join("\n"));
    toasts.push(settings.t("common.copied"));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

const pendingImage = ref<string | null>(null);
const imageSwitching = ref(false);
const keyBusy = ref<string | null>(null);

const pendingRuntime = ref<string | null>(null);
const runtimeKey = ref(0);
const runtimeBusy = ref(false);
const pendingPrepare = ref(false);
const preparing = ref(false);
const pendingMode = ref<DisplayMode | null>(null);
const modeSaving = ref(false);
const pendingScale = ref<WindowScale | null>(null);
const scaleSaving = ref(false);

/// `instance.prepare` replaces the waydroid section as a whole, so a caller that only
/// changes the mode or scale must send the stored options back unchanged.
async function currentWaydroid(): Promise<WaydroidOptions> {
  if (status.value?.waydroid) return status.value.waydroid;
  const live = await rpc<InstanceLiveStatus>("instance.status", {
    name: id.value,
    pointer: false,
  });
  return live.waydroid ?? {};
}

const gpuModeOptions = ["mesa", "nvidia-prolapse", "glibc-shim", "venus"] as const;
const modeLabels: Record<DisplayMode, MessageKey> = {
  shell: "create.mode.shell",
  direct: "create.mode.direct",
  headless: "create.mode.headless",
};
const scaleLabels: Record<WindowScale, MessageKey> = {
  stretch: "create.scale.stretch",
  fit: "create.scale.fit",
  native: "create.scale.native",
};
const landscapePresets = [
  [2560, 1440],
  [1920, 1080],
  [1600, 900],
  [1280, 720],
  [1024, 576],
  [854, 480],
] as const;
const portraitPresets = [
  [1440, 2560],
  [1080, 1920],
  [900, 1600],
  [720, 1280],
  [576, 1024],
  [480, 854],
] as const;
const densityPresets = [120, 160, 240, 320, 480, 720] as const;
const refreshPresets = [60, 90, 120, 144, 240, 360] as const;
// A 1 GiB hard cap crashed system_server at boot; 2 GiB is the tested floor.
const memoryMin = 2048;
const memoryMax = 32768;
const memoryStep = 256;
const cpuMax = Math.max(2, Math.min(32, navigator.hardwareConcurrency || 8));

const adv = reactive<Record<string, string>>({});
const advGpu = ref("__auto__");
const advNativeGl = ref(false);
const advAdb = ref(true);
const advDirty = ref(false);
const applying = ref(false);
const pendingAdvanced = ref(false);

function advInit(): void {
  const w = (status.value?.waydroid ?? {}) as Record<string, unknown>;
  for (const [key] of advFields) adv[key] = w[key] == null ? "" : String(w[key]);
  // The shell falls back to these exact values when the keys are absent; show them
  // instead of an empty "auto" field so the form matches what is on screen.
  if (status.value?.display_mode === "shell") {
    if (!adv.width) adv.width = "1280";
    if (!adv.height) adv.height = "720";
    if (!adv.refresh_hz) adv.refresh_hz = "60";
  }
  advGpu.value = (w.gpu_mode as string | undefined) ?? "__auto__";
  advNativeGl.value = w.native_gl === true;
  advAdb.value = w.adb !== false;
  advDirty.value = false;
}

function advMark(): void {
  advDirty.value = true;
}

function advValue(key: string): number | null {
  const raw = adv[key]?.trim();
  if (!raw) return null;
  const value = Number(raw);
  return Number.isFinite(value) && value > 0 ? value : null;
}

const advRules: Record<string, { min: number; max?: number }> = {
  width: { min: 1 },
  height: { min: 1 },
  lcd_density: { min: 72 },
  refresh_hz: { min: 1, max: 1000 },
  memory_limit_mib: { min: memoryMin },
  memory_high_mib: { min: memoryMin },
  cpu_limit: { min: 1 },
  pids_limit: { min: 1 },
  io_limit_mib: { min: 1 },
  data_size_mib: { min: 1 },
};

const advProblems = computed<MessageKey[]>(() => {
  const out: MessageKey[] = [];
  for (const [key, label] of advFields) {
    const raw = adv[key]?.trim();
    if (!raw) continue;
    const value = Number(raw);
    const rule = advRules[key];
    if (!rule) continue;
    if (!Number.isInteger(value) || value < rule.min || (rule.max != null && value > rule.max)) {
      out.push(label);
    }
  }
  const limit = Number(adv.memory_limit_mib);
  const high = Number(adv.memory_high_mib);
  if (
    adv.memory_limit_mib?.trim() &&
    adv.memory_high_mib?.trim() &&
    Number.isInteger(limit) &&
    Number.isInteger(high) &&
    high > limit &&
    !out.includes("instance.adv.memHigh")
  ) {
    out.push("instance.adv.memHigh");
  }
  return out;
});

function sliderValue(key: string, fallback: number): number {
  const value = advValue(key);
  return value == null ? fallback : value;
}

function setAdvNumber(key: string, value: number): void {
  adv[key] = String(value);
  advMark();
}

function clearAdv(key: string): void {
  adv[key] = "";
  advMark();
}

function setResolution(width: number, height: number): void {
  adv.width = String(width);
  adv.height = String(height);
  advMark();
}

function resolutionActive(width: number, height: number): boolean {
  return Number(adv.width) === width && Number(adv.height) === height;
}

const portrait = computed(() => {
  const width = advValue("width");
  const height = advValue("height");
  return width != null && height != null && height > width;
});
const resolutionPresets = computed(() => (portrait.value ? portraitPresets : landscapePresets));

function setPortrait(value: boolean): void {
  if (value === portrait.value) return;
  const width = advValue("width");
  const height = advValue("height");
  if (width != null && height != null) {
    adv.width = String(height);
    adv.height = String(width);
  } else {
    adv.width = value ? "1080" : "1920";
    adv.height = value ? "1920" : "1080";
  }
  advMark();
}

function setMemoryLimit(value: number): void {
  const limit = Math.min(memoryMax, Math.max(memoryMin, value));
  adv.memory_limit_mib = String(limit);
  const high = advValue("memory_high_mib");
  if (high != null && high > limit) adv.memory_high_mib = String(limit);
  advMark();
}

function setMemoryHigh(value: number): void {
  const limit = advValue("memory_limit_mib") ?? memoryMax;
  setAdvNumber("memory_high_mib", Math.min(limit, Math.max(memoryMin, value)));
}

function setCpu(value: number): void {
  setAdvNumber("cpu_limit", Math.max(1, Math.min(cpuMax, value)));
}

function onRangeInput(event: Event, setter: (value: number) => void): void {
  setter(Number((event.target as HTMLInputElement).value));
}

function memoryGiB(value: string): string {
  const mib = Number(value);
  if (!Number.isFinite(mib) || mib <= 0) return "";
  return `${(mib / 1024).toFixed(mib % 1024 === 0 ? 0 : 1)} GiB`;
}

const memoryLimitSlider = computed(() => Math.min(memoryMax, sliderValue("memory_limit_mib", memoryMax)));
const memoryHighSlider = computed(() => Math.min(memoryMax, sliderValue("memory_high_mib", memoryMax)));
const cpuSlider = computed(() => Math.min(cpuMax, sliderValue("cpu_limit", cpuMax)));

watch(status, () => {
  if (!advDirty.value) advInit();
}, { immediate: true });

async function confirmAdvanced(): Promise<void> {
  pendingAdvanced.value = false;
  if (applying.value || !status.value) return;
  const w = mergeWaydroidOptions(
    status.value.waydroid ?? {},
    adv,
    advGpu.value,
    advNativeGl.value,
    advAdb.value,
  );
  const restart = running.value;
  applying.value = true;
  try {
    if (restart) {
      await rpc("container.stop", { name: id.value, pointer: false });
    }
    await rpc("instance.prepare", {
      name: id.value,
      mode: null,
      scale: null,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: w,
    });
    // The polled status still holds the old values; show the saved ones instead of
    // snapping the form back until the next poll.
    if (status.value) {
      status.value = { ...status.value, waydroid: w };
    }
    if (restart) {
      await rpc("instance.up", { name: id.value, pointer: false });
    }
    toasts.push(settings.t(restart ? "instance.adv.appliedRestart" : "instance.adv.applied"));
    await daemon.refresh();
    advInit();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    applying.value = false;
  }
}

function pickRuntime(value: unknown): void {
  const target = String(value);
  if (!target || target === (instance.value?.runtime_id ?? "")) return;
  requestAnimationFrame(() => {
    pendingRuntime.value = target;
  });
}

function closeRuntimeDialog(): void {
  pendingRuntime.value = null;
  runtimeKey.value += 1;
}

function pickMode(value: unknown): void {
  const target = String(value);
  if (!target || target === (instance.value?.display_mode ?? "")) return;
  requestAnimationFrame(() => {
    pendingMode.value = target as DisplayMode;
  });
}

async function confirmMode(): Promise<void> {
  const target = pendingMode.value;
  pendingMode.value = null;
  if (!target || modeSaving.value || !instance.value) return;
  const restart = running.value;
  modeSaving.value = true;
  try {
    if (restart) await rpc("container.stop", { name: id.value, pointer: false });
    await rpc("instance.prepare", {
      name: id.value,
      mode: target,
      scale: null,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(),
    });
    if (restart) await rpc("instance.up", { name: id.value, pointer: false });
    toasts.push(settings.t(restart ? "instance.mode.appliedRestart" : "instance.mode.applied"));
    await daemon.refresh();
    await loadStatus();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    modeSaving.value = false;
  }
}

function pickScale(value: unknown): void {
  const target = String(value);
  if (!target || target === (instance.value?.display_scale ?? "")) return;
  requestAnimationFrame(() => {
    pendingScale.value = target as WindowScale;
  });
}

async function confirmScale(): Promise<void> {
  const target = pendingScale.value;
  pendingScale.value = null;
  if (!target || scaleSaving.value || !instance.value) return;
  const restart = running.value;
  scaleSaving.value = true;
  try {
    if (restart) await rpc("container.stop", { name: id.value, pointer: false });
    await rpc("instance.prepare", {
      name: id.value,
      mode: null,
      scale: target,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(),
    });
    if (restart) await rpc("instance.up", { name: id.value, pointer: false });
    toasts.push(settings.t(restart ? "instance.scale.appliedRestart" : "instance.scale.applied"));
    await daemon.refresh();
    await loadStatus();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    scaleSaving.value = false;
  }
}

async function confirmRuntime(): Promise<void> {
  const target = pendingRuntime.value;
  closeRuntimeDialog();
  if (!target || runtimeBusy.value) return;
  runtimeBusy.value = true;
  try {
    await rpc("runtime.use", { name: id.value, runtime_id: target });
    toasts.push(settings.t("instance.runtime.switched", { runtime: target }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    runtimeBusy.value = false;
    await daemon.refresh();
  }
}

const translatorBusy = ref(false);

async function applyTranslator(value: unknown): Promise<void> {
  if (translatorBusy.value) return;
  translatorBusy.value = true;
  try {
    let target = String(value);
    if (target === "auto") target = (await rpc<{ auto: string }>("translator.list", {})).auto;
    const result = await rpc<{ translator: string }>("translator.apply", {
      name: id.value,
      translator: target,
      source: null,
    });
    toasts.push(settings.t("instance.translator.applied", { translator: result.translator }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    translatorBusy.value = false;
    await daemon.refresh();
  }
}

async function removeTranslator(): Promise<void> {
  if (translatorBusy.value) return;
  translatorBusy.value = true;
  try {
    await rpc("translator.remove", { name: id.value });
    toasts.push(settings.t("instance.translator.removed"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    translatorBusy.value = false;
    await daemon.refresh();
  }
}

const verifyBusy = ref(false);

async function verifyTranslator(): Promise<void> {
  if (verifyBusy.value) return;
  verifyBusy.value = true;
  try {
    const result = await rpc<AdbOutput>("adb.shell", {
      name: id.value,
      args: ["getprop", "ro.product.cpu.abilist"],
      timeout_secs: 10,
    });
    const abilist = result.output.trim();
    const abis = abilist.split(",");
    const ok = abis.includes("arm64-v8a") && abis.includes("armeabi-v7a");
    toasts.push(ok ? settings.t("instance.translator.verified") : settings.t("instance.translator.verifyFailed", { abilist }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    verifyBusy.value = false;
  }
}

const pendingRollback = ref(false);
async function confirmRollback(): Promise<void> {
  pendingRollback.value = false;
  if (runtimeBusy.value) return;
  runtimeBusy.value = true;
  try {
    const result = await rpc<{ runtime_id: string }>("runtime.rollback", { name: id.value });
    toasts.push(settings.t("instance.runtime.rolledBack", { runtime: result.runtime_id }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    runtimeBusy.value = false;
    await daemon.refresh();
  }
}

async function confirmPrepare(): Promise<void> {
  pendingPrepare.value = false;
  if (preparing.value) return;
  preparing.value = true;
  try {
    await rpc("instance.prepare", {
      name: id.value,
      mode: null,
      scale: null,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(),
    });
    toasts.push(settings.t("instance.prepare.done"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    preparing.value = false;
    await daemon.refresh();
  }
}

const guestKeys = [
  { code: "BACK", icon: ArrowLeft, label: "instance.controls.back" },
  { code: "HOME", icon: Home, label: "instance.controls.home" },
  { code: "APP_SWITCH", icon: Layers, label: "instance.controls.recents" },
] as const;

const serialCopied = ref(false);

async function copySerial(): Promise<void> {
  const serial = status.value?.adb_serial;
  if (!serial) return;
  try {
    await navigator.clipboard.writeText(serial);
    serialCopied.value = true;
    setTimeout(() => (serialCopied.value = false), 1500);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

async function sendKey(code: string): Promise<void> {
  if (keyBusy.value) return;
  keyBusy.value = code;
  try {
    const result = await rpc<AdbOutput>("adb.shell", {
      name: id.value,
      args: ["input", "keyevent", `KEYCODE_${code}`],
      timeout_secs: 10,
    });
    if (result.timed_out || result.exit_code !== 0) toasts.push(settings.t("instance.controls.failed"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keyBusy.value = null;
  }
}

type UITreeNode = { depth: number; cls: string; label: string; key: string; bounds: string; cx: number; cy: number };

const treeOpen = ref(false);
const treeBusy = ref(false);
const treeError = ref<string | null>(null);
const treeNodes = ref<UITreeNode[]>([]);
const treeRaw = ref("");
const treeQuery = ref("");
const treeCopied = ref(-1);

function parseUiTree(xml: string): UITreeNode[] {
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  const out: UITreeNode[] = [];
  for (const node of doc.getElementsByTagName("node")) {
    let depth = 0;
    for (let p = node.parentElement; p && p.tagName !== "hierarchy"; p = p.parentElement) depth += 1;
    const m = /(\d+),(\d+)\]\[(\d+),(\d+)/.exec(node.getAttribute("bounds") ?? "");
    out.push({
      depth,
      cls: (node.getAttribute("class") ?? "").split(".").pop() ?? "?",
      label: node.getAttribute("text") || node.getAttribute("content-desc") || "",
      key: (node.getAttribute("resource-id") ?? "").split("/").pop() ?? "",
      bounds: node.getAttribute("bounds") ?? "",
      cx: m ? (+m[1] + +m[3]) / 2 : NaN,
      cy: m ? (+m[2] + +m[4]) / 2 : NaN,
    });
  }
  return out;
}

const treeFiltered = computed(() => {
  const q = treeQuery.value.trim().toLowerCase();
  if (!q) return treeNodes.value;
  return treeNodes.value.filter((n) => `${n.cls} ${n.label} ${n.key}`.toLowerCase().includes(q));
});

async function loadTree(): Promise<void> {
  if (treeBusy.value) return;
  treeBusy.value = true;
  try {
    const path = `${await tempDir()}/bdroid-ui-${id.value}-${Date.now()}.xml`;
    await rpc("adb.ui_dump", { name: id.value, out: path });
    const bytes = Uint8Array.from(atob(await invoke<string>("read_file_b64", { path })), (c) => c.charCodeAt(0));
    treeRaw.value = new TextDecoder().decode(bytes);
    treeNodes.value = parseUiTree(treeRaw.value);
    treeError.value = null;
  } catch (reason) {
    treeError.value = errorText(reason);
  } finally {
    treeBusy.value = false;
  }
}

async function copyTap(node: UITreeNode, index: number): Promise<void> {
  try {
    await navigator.clipboard.writeText(Number.isFinite(node.cx) ? `${node.cx} ${node.cy}` : node.label);
    treeCopied.value = index;
    setTimeout(() => (treeCopied.value = -1), 1200);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

async function saveTree(): Promise<void> {
  if (!treeRaw.value) return;
  try {
    const bytes = new TextEncoder().encode(treeRaw.value);
    let bin = "";
    for (const b of bytes) bin += String.fromCharCode(b);
    const name = `ui-${id.value}.xml`;
    const staged = await invoke<string>("save_upload_b64", { name, data: btoa(bin) });
    const saved = await invoke<string>("save_pulled", { path: staged, name });
    toasts.push(settings.t("instance.controls.pulled", { path: saved }));
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

function onTreeOpen(open: boolean): void {
  treeOpen.value = open;
  if (open && !treeNodes.value.length) void loadTree();
}

type ShellEntry = { cmd: string; out: string; timeout: boolean };

const shellCmd = ref("");
const shellBusy = ref(false);
const shellLog = ref<ShellEntry[]>([]);
const shellHistory: string[] = [];
let shellHistoryAt = -1;

async function runShell(): Promise<void> {
  const cmd = shellCmd.value.trim();
  if (!cmd || shellBusy.value) return;
  shellBusy.value = true;
  shellHistory.push(cmd);
  shellHistoryAt = shellHistory.length;
  shellCmd.value = "";
  try {
    const args = cmd.match(/(?:"[^"]*"|\S+)/g)!.map((word) => word.replace(/^"|"$/g, ""));
    const result = await rpc<AdbOutput>("adb.shell", { name: id.value, args, timeout_secs: 15 });
    shellLog.value = [...shellLog.value, { cmd, out: result.output.trim(), timeout: result.timed_out }].slice(-50);
  } catch (reason) {
    shellLog.value = [...shellLog.value, { cmd, out: errorText(reason), timeout: false }].slice(-50);
  } finally {
    shellBusy.value = false;
    await nextTick();
    document.getElementById("bdroid-shell-log")?.scrollTo({ top: 1e9 });
  }
}

function shellHistoryNav(event: KeyboardEvent): void {
  if (!shellHistory.length) return;
  if (event.key === "ArrowUp") {
    event.preventDefault();
    if (shellHistoryAt > 0) shellHistoryAt -= 1;
    shellCmd.value = shellHistory[shellHistoryAt] ?? "";
  } else if (event.key === "ArrowDown") {
    event.preventDefault();
    if (shellHistoryAt < shellHistory.length - 1) shellHistoryAt += 1;
    else shellHistoryAt = shellHistory.length;
    shellCmd.value = shellHistory[shellHistoryAt] ?? "";
  }
}

const apps = ref<string[] | null>(null);
const appsLoading = ref(false);
const appsError = ref<string | null>(null);
const pendingUninstall = ref<string | null>(null);

async function loadApps(): Promise<void> {
  if (appsLoading.value) return;
  appsLoading.value = true;
  try {
    const result = await rpc<AdbOutput>("adb.shell", {
      name: id.value,
      args: ["pm", "list", "packages", "-3"],
      timeout_secs: 20,
    });
    if (result.timed_out || result.exit_code !== 0) {
      appsError.value = settings.t("instance.apps.failed");
    } else {
      apps.value = result.output
        .split("\n")
        .map((line) => line.trim().replace(/^package:/, ""))
        .filter(Boolean)
        .sort();
      appsError.value = null;
    }
  } catch (reason) {
    appsError.value = errorText(reason);
  } finally {
    appsLoading.value = false;
  }
}

function onAppsToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !apps.value) void loadApps();
}

const apkInput = ref<HTMLInputElement | null>(null);
const apkBusy = ref(false);

function pickApk(): void {
  apkInput.value?.click();
}

async function onApkPicked(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file || apkBusy.value) return;
  apkBusy.value = true;
  let staged: string | null = null;
  try {
    staged = await stageFile(file);
    const result = await rpc<{ state: string; output?: string | null }>("adb.install", { name: id.value, apk: staged });
    if (result.state !== "installed") {
      throw new Error(result.output?.trim() || settings.t("instance.apps.installFailed"));
    }
    toasts.push(settings.t("instance.apps.installed", { file: file.name }));
    await loadApps();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    apkBusy.value = false;
    if (staged) await stageFileCleanup(staged);
  }
}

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
    keymap.value = await invoke<KeymapRow[]>("keymap_list", { name: id.value });
    keymapError.value = null;
  } catch (reason) {
    keymapError.value = errorText(reason);
  } finally {
    keymapLoading.value = false;
  }
}

function onKeymapToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open) {
    if (!keymap.value) void loadKeymap();
    if (!apps.value) void loadApps();
  }
}

async function createKeymap(): Promise<void> {
  if (keymapBusy.value) return;
  keymapBusy.value = true;
  try {
    await invoke("keymap_init", { name: id.value, package: null });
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
      name: id.value,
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
    await invoke("keymap_set_mouse_as_touch", { name: id.value, package: row.package, on });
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
    await invoke("keymap_delete", { name: id.value, package: row.package });
    toasts.push(settings.t("instance.keymap.removed"));
    await loadKeymap();
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    keymapBusy.value = false;
  }
}

const plan = ref<InstancePlan | null>(null);
const planLoading = ref(false);
const planError = ref<string | null>(null);

async function loadPlan(): Promise<void> {
  if (planLoading.value) return;
  const inst = instance.value;
  if (!inst) return;
  planLoading.value = true;
  try {
    plan.value = await rpc<InstancePlan>("instance.plan", {
      name: inst.id,
      runtime_id: inst.runtime_id ?? null,
      image_system: inst.image_system ?? null,
      image_vendor: inst.image_vendor ?? null,
      gpu_mode: inst.gpu_mode ?? null,
      native_gl: inst.native_gl ?? false,
    });
    planError.value = null;
  } catch (reason) {
    planError.value = errorText(reason);
  } finally {
    planLoading.value = false;
  }
}

function onPlanToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !plan.value) void loadPlan();
}

const inTauri = isTauri();
const screen = ref<string | null>(null);
const screenLoading = ref(false);
const screenError = ref<string | null>(null);
const screenOpen = ref(false);
const shotSaving = ref(false);
let shotSeq = 0;

async function capture(): Promise<void> {
  if (screenLoading.value) return;
  screenLoading.value = true;
  const seq = ++shotSeq;
  const path = `${await tempDir()}/bdroid-shot-${Date.now()}.png`;
  try {
    await rpc("adb.screenshot", { name: id.value, out: path });
    const data = await invoke<string>("read_file_b64", { path });
    if (seq === shotSeq) {
      screen.value = `data:image/png;base64,${data}`;
      screenError.value = null;
    }
  } catch (reason) {
    if (seq === shotSeq) screenError.value = errorText(reason);
  } finally {
    screenLoading.value = false;
  }
}

async function saveShot(): Promise<void> {
  if (!screen.value || shotSaving.value) return;
  shotSaving.value = true;
  try {
    // read_file_b64 deletes the preview temp file, so the save path travels
    // through the upload bridge instead.
    const name = `bdroid-${instance.value?.name ?? "shot"}-${new Date().toISOString().slice(0, 19).replaceAll(/[:T]/g, "-")}.png`;
    const staged = await invoke<string>("save_upload_b64", { name, data: screen.value.split(",")[1] });
    const dest = await invoke<string>("save_pulled", { path: staged, name });
    toasts.push(settings.t("instance.screen.saved", { path: dest }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    shotSaving.value = false;
  }
}

function onScreenToggle(event: Event): void {
  screenOpen.value = (event.target as HTMLDetailsElement).open;
  if (screenOpen.value && !screen.value) void capture();
}

useIntervalFn(() => {
  if (screenOpen.value && running.value && !screenLoading.value) void capture();
}, 30000);

const pullPath = ref("");
const pullBusy = ref(false);

async function stageFile(file: File): Promise<string> {
  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
  return invoke<string>("save_upload_b64", {
    name: file.name,
    data: dataUrl.slice(dataUrl.indexOf(",") + 1),
  });
}

async function stageFileCleanup(staged: string): Promise<void> {
  try {
    await invoke("read_file_b64", { path: staged });
  } catch {
    // The staged file is best-effort to remove.
  }
}

async function pullFile(): Promise<void> {
  const remote = pullPath.value.trim();
  if (!remote || pullBusy.value) return;
  pullBusy.value = true;
  try {
    const base = remote.split("/").filter(Boolean).pop() ?? "file";
    const local = `${await tempDir()}/bdroid-pull-${Date.now()}-${base}`;
    await rpc("adb.pull", { name: id.value, remote, local });
    const saved = await invoke<string>("save_pulled", { path: local, name: base });
    toasts.push(settings.t("instance.controls.pulled", { path: saved }));
    pullPath.value = "";
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    pullBusy.value = false;
  }
}

const pushPath = ref("");
const pushBusy = ref(false);
const pushInput = ref<HTMLInputElement | null>(null);

function pickPushFile(): void {
  if (!pushBusy.value) pushInput.value?.click();
}

async function onPushPicked(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file || pushBusy.value) return;
  const remote = pushPath.value.trim() || `/sdcard/Download/${file.name}`;
  if (!remote.startsWith("/")) {
    toasts.push(settings.t("instance.controls.pushBadPath"));
    return;
  }
  pushBusy.value = true;
  let staged: string | null = null;
  try {
    staged = await stageFile(file);
    await rpc("adb.push", { name: id.value, local: staged, remote });
    toasts.push(settings.t("instance.controls.pushed", { file: file.name, remote }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    pushBusy.value = false;
    if (staged) await stageFileCleanup(staged);
  }
}

async function confirmUninstall(): Promise<void> {
  const pkg = pendingUninstall.value;
  pendingUninstall.value = null;
  if (!pkg) return;
  try {
    const result = await rpc<{ state: string; output?: string | null }>("adb.uninstall", { name: id.value, package: pkg });
    if (result.state !== "uninstalled") {
      throw new Error(result.output?.trim() || settings.t("instance.apps.uninstallFailed", { pkg }));
    }
    toasts.push(settings.t("instance.apps.uninstalled", { pkg }));
    if (apps.value) apps.value = apps.value.filter((entry) => entry !== pkg);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

// Reka's Select fires its outside-dismiss in the same task; opening the
// dialog immediately would close it again instantly, so wait one frame.
function pickImage(value: unknown): void {
  const target = String(value);
  if (!target || target === (instance.value?.image_system ?? "")) return;
  requestAnimationFrame(() => {
    pendingImage.value = target;
  });
}

// Remounting the select after the dialog closes snaps its trigger text back
// to the actual binding when the user cancels.
const selectKey = ref(0);

function closeImageDialog(): void {
  pendingImage.value = null;
  selectKey.value += 1;
}

async function confirmImage(): Promise<void> {
  const target = pendingImage.value;
  pendingImage.value = null;
  if (!target || imageSwitching.value) return;
  imageSwitching.value = true;
  try {
    const result = await rpc<ImageBindingResult>("image.use", {
      name: id.value,
      system: target,
      vendor: null,
    });
    toasts.push(settings.t("instance.images.switched", { system: result.image_system, vendor: result.image_vendor }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    imageSwitching.value = false;
  }
  await daemon.refresh();
}

const busy = computed(() => (instance.value ? daemon.busy[instance.value.id] : undefined));
const running = computed(
  () => instance.value?.state === "running" || instance.value?.state === "frozen",
);
const detached = computed(() => running.value && instance.value?.window === "detached");
const stoppedOrBroken = computed(
  () => instance.value?.state === "stopped" || instance.value?.state === "broken",
);
const canEditAdvanced = computed(() => stoppedOrBroken.value || running.value);
const busyLabel = computed(() => {
  if (busy.value === "stop") return settings.t("instance.action.stopping");
  if (busy.value === "open") return settings.t("instance.action.opening");
  return settings.t("instance.action.starting");
});

async function loadStatus(): Promise<void> {
  if (loading.value) return;
  loading.value = true;
  try {
    const params: InstanceOpParams = { name: id.value, pointer: false };
    status.value = await rpc<InstanceLiveStatus>("instance.status", params);
    error.value = null;
  } catch (reason) {
    error.value = errorText(reason);
  } finally {
    loading.value = false;
  }
}

const adbBusy = ref(false);

async function connectAdb(): Promise<void> {
  if (adbBusy.value) return;
  adbBusy.value = true;
  try {
    // Same repair as the CLI: bring the instance's ADB server up, then attach.
    await rpc<AdbResult>("adb.start", { name: id.value });
    const result = await rpc<AdbResult>("adb.connect", { name: id.value });
    toasts.push(settings.t("instance.adb.connected", { state: result.state }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    adbBusy.value = false;
    await loadStatus();
  }
}

async function stopAdb(): Promise<void> {
  if (adbBusy.value) return;
  adbBusy.value = true;
  try {
    await rpc<AdbResult>("adb.stop", { name: id.value });
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    adbBusy.value = false;
    await loadStatus();
  }
}

useIntervalFn(loadStatus, 5000);

function confirmDelete(): void {
  const target = pendingDelete.value;
  pendingDelete.value = null;
  if (!target) return;
  void daemon.remove(target.id).then((result) => {
    if (result) void router.push("/instances");
  });
}

function confirmReset(): void {
  const target = pendingReset.value;
  pendingReset.value = null;
  if (target) void daemon.reset(target.id).then(loadStatus);
}

onMounted(() => {
  void daemon.refresh();
  void host.load();
  void loadStatus();
});
</script>

<template>
  <section class="mx-auto max-w-3xl space-y-5">
    <div>
      <Button variant="ghost" size="sm" as-child class="-ml-2 text-muted-foreground">
        <RouterLink to="/instances">
          <ArrowLeft />
          {{ settings.t("instance.back") }}
        </RouterLink>
      </Button>
    </div>

    <ErrorBanner v-if="error" :message="error">
      <Button size="sm" variant="outline" class="mt-2" :disabled="loading" @click="loadStatus">
        <RefreshCw :class="{ 'animate-spin': loading }" />
        {{ settings.t("common.retry") }}
      </Button>
    </ErrorBanner>

    <div v-if="!instance && !daemon.loading" class="rounded-xl border border-dashed px-6 py-12 text-center">
      <p class="font-medium">{{ settings.t("instance.notFound") }}</p>
      <Button as-child variant="outline" class="mt-4">
        <RouterLink to="/instances">{{ settings.t("instance.back") }}</RouterLink>
      </Button>
    </div>

    <template v-else-if="instance">
      <header class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex min-w-0 items-center gap-3">
          <h1 class="truncate text-2xl font-semibold tracking-tight">{{ instance.name }}</h1>
          <StateBadge :state="instance.state" />
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <Button v-if="busy" size="sm" disabled>
            <Loader2 class="animate-spin" />
            {{ busyLabel }}
          </Button>
          <template v-else>
            <Button v-if="instance.state === 'starting' || instance.state === 'stopping'" size="sm" disabled>
              <Loader2 class="animate-spin" />
              {{ instance.state === "starting" ? settings.t("instance.action.starting") : settings.t("instance.action.stopping") }}
            </Button>
            <Button v-else-if="instance.state === 'stopped'" size="sm" @click="daemon.start(instance.id)">
              <Play />
              {{ settings.t("instance.action.start") }}
            </Button>
            <template v-else-if="running">
              <Button v-if="detached" size="sm" @click="daemon.open(instance.id)">
                <ExternalLink />
                {{ settings.t("instance.action.open") }}
              </Button>
              <Button size="sm" variant="outline" @click="daemon.stop(instance.id)">
                <Square />
                {{ settings.t("instance.action.stop") }}
              </Button>
            </template>
            <Button
              v-if="stoppedOrBroken"
              size="sm"
              variant="outline"
              @click="pendingReset = instance"
            >
              <RotateCcw />
              {{ settings.t("instance.action.reset") }}
            </Button>
            <Button
              v-if="stoppedOrBroken"
              size="sm"
              variant="destructive"
              @click="pendingDelete = instance"
            >
              <Trash2 />
              {{ settings.t("instance.action.delete") }}
            </Button>
          </template>
        </div>
      </header>

      <p class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
        <span class="font-mono">{{ instance.runtime_id ?? settings.t("common.auto") }}</span>
        <span aria-hidden="true">·</span>
        <span class="font-mono">{{ instance.image_system ?? settings.t("common.auto") }}</span>
        <span aria-hidden="true">·</span>
        <span>{{ settings.t(modeLabels[instance.display_mode]) }}</span>
        <span aria-hidden="true">·</span>
        <span>ADB {{ status?.adb_port ?? "—" }}</span>
      </p>

      <p v-if="instance.broken" class="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
        <AlertTriangle class="mt-0.5 size-4 shrink-0" />
        {{ instance.broken }}
      </p>

      <div class="grid gap-4 md:grid-cols-2">
        <Card size="sm">
          <CardHeader>
            <CardTitle>{{ settings.t("instance.section.status") }}</CardTitle>
          </CardHeader>
          <CardContent class="space-y-2.5">
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.boot") }}</span>
              <span>{{ status?.boot_completed ? settings.t("instance.yes") : settings.t("instance.no") }}</span>
            </div>
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.foreground") }}</span>
              <span class="truncate font-mono text-xs">{{ status?.foreground ?? "—" }}</span>
            </div>
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.window") }}</span>
              <WindowBadge :instance="instance" />
            </div>
            <Skeleton v-if="!status" class="h-4 w-32" />
          </CardContent>
        </Card>

        <Card size="sm">
          <CardHeader>
            <CardTitle>{{ settings.t("instance.section.adb") }}</CardTitle>
          </CardHeader>
          <CardContent class="space-y-2.5">
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.adbPort") }}</span>
              <Button
                v-if="running && !status?.adb_port"
                size="sm"
                variant="outline"
                class="h-6 px-2 text-xs"
                :disabled="adbBusy"
                @click="void connectAdb()"
              >
                <Loader2 v-if="adbBusy" class="size-3 animate-spin" />
                {{ settings.t("instance.adb.connect") }}
              </Button>
              <div v-else class="flex items-center gap-1.5">
                <span class="font-mono text-xs">{{ status?.adb_port || "—" }}</span>
                <Button
                  v-if="status?.adb_port"
                  size="sm"
                  variant="ghost"
                  class="h-6 px-2 text-xs"
                  :disabled="adbBusy"
                  :title="settings.t('instance.adb.stopHint')"
                  @click="void stopAdb()"
                >
                  <Loader2 v-if="adbBusy" class="size-3 animate-spin" />
                  {{ settings.t("instance.adb.stop") }}
                </Button>
              </div>
            </div>
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.adbIp") }}</span>
              <span class="font-mono text-xs">{{ status?.adb_ip ?? "—" }}</span>
            </div>
            <div class="flex items-center justify-between gap-3">
              <span class="text-muted-foreground">{{ settings.t("instance.field.serial") }}</span>
              <div class="flex min-w-0 items-center gap-1.5">
                <span class="truncate font-mono text-xs">{{ status?.adb_serial ?? "—" }}</span>
                <Button
                  v-if="status?.adb_serial"
                  size="icon-sm"
                  variant="ghost"
                  class="size-6 shrink-0"
                  :aria-label="settings.t('common.copy')"
                  @click="copySerial"
                >
                  <Check v-if="serialCopied" class="size-3" />
                  <Copy v-else class="size-3" />
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>

      <Card v-if="running" size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("instance.controls.title") }}</CardTitle>
        </CardHeader>
        <CardContent>
          <div class="flex gap-2">
            <Button
              v-for="key in guestKeys"
              :key="key.code"
              size="sm"
              variant="outline"
              :disabled="keyBusy !== null"
              @click="void sendKey(key.code)"
            >
              <Loader2 v-if="keyBusy === key.code" class="animate-spin" />
              <component :is="key.icon" v-else />
              {{ settings.t(key.label) }}
            </Button>
            <Button size="sm" variant="outline" @click="onTreeOpen(true)">
              <ListTree />
              {{ settings.t("instance.controls.tree") }}
            </Button>
          </div>
          <div class="mt-3 flex gap-2">
            <Input
              v-model="pullPath"
              :placeholder="settings.t('instance.controls.pullPlaceholder')"
              :aria-label="settings.t('instance.controls.pullPlaceholder')"
              class="h-8 font-mono text-xs"
              @keydown.enter="void pullFile()"
            />
            <Button
              size="sm"
              variant="outline"
              :disabled="pullBusy || !pullPath.trim()"
              @click="void pullFile()"
            >
              <Loader2 v-if="pullBusy" class="animate-spin" />
              <Download v-else />
              {{ settings.t("instance.controls.pull") }}
            </Button>
          </div>
          <div class="mt-2 flex gap-2">
            <Input
              v-model="pushPath"
              :placeholder="settings.t('instance.controls.pushPlaceholder')"
              :aria-label="settings.t('instance.controls.pushPlaceholder')"
              class="h-8 font-mono text-xs"
            />
            <Button
              size="sm"
              variant="outline"
              :disabled="pushBusy"
              @click="pickPushFile"
            >
              <Loader2 v-if="pushBusy" class="animate-spin" />
              <Upload v-else />
              {{ settings.t("instance.controls.push") }}
            </Button>
            <input ref="pushInput" type="file" class="hidden" @change="onPushPicked" />
          </div>
          <div class="mt-3 space-y-1.5">
            <div class="flex gap-2">
              <Terminal class="mt-1.5 size-4 shrink-0 text-muted-foreground" />
              <Input
                v-model="shellCmd"
                :placeholder="settings.t('instance.controls.shellPlaceholder')"
                :aria-label="settings.t('instance.controls.shellPlaceholder')"
                class="h-8 flex-1 font-mono text-xs"
                @keydown.enter="void runShell()"
                @keydown.arrow-up="shellHistoryNav"
                @keydown.arrow-down="shellHistoryNav"
              />
              <Button size="sm" variant="outline" :disabled="shellBusy || !shellCmd.trim()" @click="void runShell()">
                <Loader2 v-if="shellBusy" class="animate-spin" />
                {{ settings.t("instance.controls.shellRun") }}
              </Button>
              <Button v-if="shellLog.length" size="icon-sm" variant="ghost" class="shrink-0 text-muted-foreground hover:text-foreground" :title="settings.t('instance.controls.shellClear')" @click="shellLog = []">
                <Eraser />
              </Button>
            </div>
            <div v-if="shellLog.length" id="bdroid-shell-log" class="max-h-48 space-y-2 overflow-y-auto rounded-md border bg-muted/40 p-2.5 font-mono text-xs">
              <div v-for="(entry, index) in shellLog" :key="index" class="whitespace-pre-wrap break-all">
                <span class="text-muted-foreground">$ </span>{{ entry.cmd }}
                <span v-if="entry.out" class="block">{{ entry.out }}</span>
                <span v-if="entry.timeout" class="block text-destructive">⏱ timeout</span>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      <details v-if="running && inTauri" class="rounded-xl border bg-card" @toggle="onScreenToggle">
        <summary class="flex cursor-pointer items-center gap-2 px-4 py-3 text-sm font-medium">
          {{ settings.t("instance.screen.title") }}
          <span class="font-normal text-muted-foreground">· {{ settings.t("instance.screen.hint") }}</span>
          <Loader2 v-if="screenLoading" class="size-3.5 animate-spin text-muted-foreground" />
        </summary>
        <div class="space-y-2 px-4 pb-4">
          <div v-if="screenError" class="flex flex-wrap items-center justify-center gap-2 text-sm text-destructive">
            <span class="min-w-0 break-words">{{ screenError }}</span>
            <Button size="sm" variant="outline" class="h-7 px-2 text-xs" :disabled="screenLoading" @click="void capture()">
              <RefreshCw class="size-3.5" :class="screenLoading && 'animate-spin'" />
              {{ settings.t("common.retry") }}
            </Button>
          </div>
          <img
            v-else-if="screen"
            :src="screen"
            :alt="settings.t('instance.screen.title')"
            class="mx-auto max-h-[28rem] rounded-lg border bg-background"
          />
          <Skeleton v-else class="mx-auto h-64 w-36 rounded-lg" />
          <div v-if="screen" class="flex justify-center gap-2">
            <Button
              size="sm"
              variant="outline"
              class="h-7 px-2 text-xs"
              :disabled="screenLoading"
              @click="void capture()"
            >
              <RefreshCw class="size-3.5" :class="screenLoading && 'animate-spin'" />
              {{ settings.t("common.refresh") }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-7 px-2 text-xs"
              :disabled="shotSaving"
              @click="void saveShot()"
            >
              <Save class="size-3.5" />
              {{ settings.t("instance.screen.save") }}
            </Button>
          </div>
        </div>
      </details>

      <details v-if="running" class="rounded-xl border bg-card" @toggle="onAppsToggle">
        <summary class="flex cursor-pointer items-center gap-2 px-4 py-3 text-sm font-medium">
          {{ settings.t("instance.apps.title") }}
          <span v-if="apps" class="font-normal text-muted-foreground">· {{ apps.length }}</span>
          <span class="font-normal text-muted-foreground">· {{ settings.t("instance.apps.hint") }}</span>
        </summary>
        <div class="space-y-2 px-4 pb-4">
          <div class="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              class="h-7 px-2 text-xs"
              :disabled="apkBusy"
              @click="pickApk"
            >
              <Loader2 v-if="apkBusy" class="size-3.5 animate-spin" />
              <PackagePlus v-else class="size-3.5" />
              {{ settings.t("instance.apps.install") }}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="h-7 px-2 text-xs"
              :disabled="appsLoading"
              @click="void loadApps()"
            >
              <RefreshCw class="size-3.5" :class="appsLoading && 'animate-spin'" />
              {{ settings.t("instance.apps.refresh") }}
            </Button>
          </div>
          <input
            ref="apkInput"
            type="file"
            accept=".apk,application/vnd.android.package-archive"
            class="hidden"
            @change="onApkPicked"
          />
          <p v-if="appsError" class="text-sm text-destructive">{{ appsError }}</p>
          <p v-else-if="apps && !apps.length" class="text-sm text-muted-foreground">
            {{ settings.t("instance.apps.empty") }}
          </p>
          <ul v-else-if="apps" class="divide-y">
            <li v-for="pkg in apps" :key="pkg" class="flex items-center gap-3 py-1.5">
              <span class="min-w-0 flex-1 truncate font-mono text-xs">{{ pkg }}</span>
              <Button
                size="icon-sm"
                variant="ghost"
                class="size-7 shrink-0 text-muted-foreground hover:text-destructive"
                :aria-label="settings.t('instance.apps.uninstall')"
                @click="pendingUninstall = pkg"
              >
                <Trash2 class="size-3.5" />
              </Button>
            </li>
          </ul>
        </div>
      </details>

      <details
        v-if="instance.display_mode === 'shell'"
        class="rounded-xl border bg-card"
        @toggle="onKeymapToggle"
      >
        <summary class="flex cursor-pointer items-center gap-2 px-4 py-3 text-sm font-medium">
          {{ settings.t("instance.keymap.title") }}
          <span v-if="keymap" class="font-normal text-muted-foreground">· {{ keymap.length }}</span>
          <span class="font-normal text-muted-foreground">· {{ settings.t("instance.keymap.hint") }}</span>
        </summary>
        <div class="space-y-2 px-4 pb-4">
          <div class="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="outline"
              class="h-7 px-2 text-xs"
              :disabled="keymapBusy || (keymap?.length ?? 0) > 0"
              @click="void createKeymap()"
            >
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
              {{ settings.t("instance.keymap.import") }}
            </Button>
            <div class="flex min-w-0 items-center gap-2">
              <span class="text-xs text-muted-foreground">{{ settings.t("instance.keymap.overlay") }}</span>
              <Select v-model="keymapOverlayPackage">
                <SelectTrigger class="h-7 w-44 text-xs" :aria-label="settings.t('instance.keymap.overlay')">
                  <SelectValue :placeholder="settings.t('instance.keymap.overlayPlaceholder')" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="pkg in apps" :key="pkg" :value="pkg">
                    <span class="font-mono">{{ pkg }}</span>
                  </SelectItem>
                </SelectContent>
              </Select>
              <Button
                size="sm"
                variant="outline"
                class="h-7 px-2 text-xs"
                :disabled="keymapBusy || !keymapOverlayPackage"
                @click="pickKeymapFile(keymapOverlayPackage)"
              >
                {{ settings.t("instance.keymap.import") }}
              </Button>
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
          <ul v-else-if="keymap" class="divide-y">
            <li v-for="row in keymap" :key="row.package ?? ''" class="py-2">
              <div class="flex items-center gap-3">
                <span
                  class="min-w-0 flex-1 truncate text-sm"
                  :class="row.package && 'font-mono text-xs'"
                >
                  {{ row.package ?? settings.t("instance.keymap.default") }}
                </span>
                <span class="shrink-0 text-xs text-muted-foreground">
                  {{ settings.t("instance.keymap.bindings", { n: row.mappings }) }}
                </span>
                <span
                  class="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground"
                  :title="settings.t('instance.keymap.mouseHint')"
                >
                  <Mouse class="size-3.5" />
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

      <Card size="sm">
        <CardHeader>
          <CardTitle>{{ settings.t("instance.section.bindings") }}</CardTitle>
        </CardHeader>
        <CardContent class="grid gap-x-6 gap-y-2.5 sm:grid-cols-2">
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.runtime") }}</span>
            <Select
              v-if="stoppedOrBroken && host.installedRuntimes.length > 1"
              :key="`r-${runtimeKey}`"
              :model-value="instance.runtime_id ?? ''"
              :disabled="runtimeBusy"
              @update:model-value="pickRuntime"
            >
              <SelectTrigger class="h-7 w-52" :aria-label="settings.t('instance.field.runtime')">
                <SelectValue :placeholder="settings.t('common.auto')" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem v-for="runtime in host.installedRuntimes" :key="runtime.id" :value="runtime.id">
                  {{ runtime.id }}
                </SelectItem>
              </SelectContent>
            </Select>
            <span v-else class="truncate font-mono text-xs">{{ instance.runtime_id ?? settings.t("common.auto") }}</span>
            <Button
              v-if="stoppedOrBroken && instance.runtime_id"
              size="icon-sm"
              variant="ghost"
              class="shrink-0 text-muted-foreground hover:text-foreground"
              :disabled="runtimeBusy"
              :title="settings.t('instance.runtime.rollback')"
              @click="pendingRollback = true"
            >
              <Loader2 v-if="runtimeBusy" class="size-3.5 animate-spin" />
              <Undo2 v-else class="size-3.5" />
            </Button>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.images") }}</span>
            <Select
              v-if="stoppedOrBroken && host.installedImages.length"
              :key="selectKey"
              :model-value="instance.image_system ?? ''"
              @update:model-value="pickImage"
            >
              <SelectTrigger class="h-7 w-52" :aria-label="settings.t('instance.field.images')">
                <SelectValue :placeholder="settings.t('common.auto')" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem v-for="image in host.installedImages" :key="image.id" :value="image.id">
                  {{ image.id }}
                </SelectItem>
              </SelectContent>
            </Select>
            <span v-else class="truncate font-mono text-xs">{{ instance.image_system ?? settings.t("common.auto") }}</span>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.mode") }}</span>
            <Select :model-value="instance.display_mode" :disabled="modeSaving || !canEditAdvanced" @update:model-value="pickMode">
              <SelectTrigger class="h-7 w-32" :aria-label="settings.t('instance.field.mode')">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="shell">{{ settings.t("create.mode.shell") }}</SelectItem>
                <SelectItem value="direct">{{ settings.t("create.mode.direct") }}</SelectItem>
                <SelectItem value="headless">{{ settings.t("create.mode.headless") }}</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div
            v-if="instance.display_mode === 'shell'"
            class="flex items-center justify-between gap-3"
          >
            <span class="text-muted-foreground">{{ settings.t("instance.field.scale") }}</span>
            <Select
              :model-value="instance.display_scale"
              :disabled="scaleSaving || !canEditAdvanced"
              @update:model-value="pickScale"
            >
              <SelectTrigger class="h-7 w-32" :aria-label="settings.t('instance.field.scale')">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="stretch">{{ settings.t("create.scale.stretch") }}</SelectItem>
                <SelectItem value="fit">{{ settings.t("create.scale.fit") }}</SelectItem>
                <SelectItem value="native">{{ settings.t("create.scale.native") }}</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.translator") }}</span>
            <div class="flex min-w-0 items-center gap-1.5">
              <Button
                v-if="running"
                size="icon-sm"
                variant="ghost"
                class="shrink-0 text-muted-foreground hover:text-foreground"
                :disabled="verifyBusy"
                :title="settings.t('instance.translator.verify')"
                @click="void verifyTranslator()"
              >
                <Loader2 v-if="verifyBusy" class="animate-spin" />
                <ShieldCheck v-else />
              </Button>
              <Button
                v-if="stoppedOrBroken && instance.translator !== 'none'"
                size="icon-sm"
                variant="ghost"
                class="shrink-0 text-muted-foreground hover:text-foreground"
                :disabled="translatorBusy"
                :title="settings.t('instance.translator.remove')"
                @click="void removeTranslator()"
              >
                <Eraser />
              </Button>
              <Select
                v-if="stoppedOrBroken"
                :key="`t-${instance.translator}-${translatorBusy}`"
                :model-value="instance.translator"
                :disabled="translatorBusy"
                @update:model-value="applyTranslator"
              >
                <SelectTrigger class="h-7 w-32 font-mono" :aria-label="settings.t('instance.field.translator')">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="auto">{{ settings.t("common.auto") }}</SelectItem>
                  <SelectItem value="none">none</SelectItem>
                  <SelectItem value="libndk">libndk</SelectItem>
                  <SelectItem value="libhoudini">libhoudini</SelectItem>
                </SelectContent>
              </Select>
              <span v-else>{{ instance.translator }}</span>
            </div>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.gpu") }}</span>
            <span>{{ instance.gpu_mode ?? settings.t("common.auto") }}</span>
          </div>
          <div class="flex items-center justify-between gap-3">
            <span class="text-muted-foreground">{{ settings.t("instance.field.nativeGl") }}</span>
            <span>{{ instance.native_gl ? settings.t("instance.yes") : settings.t("instance.no") }}</span>
          </div>
        </CardContent>
        <div v-if="stoppedOrBroken" class="flex flex-wrap items-center gap-2 border-t px-4 py-2.5">
          <Button size="sm" variant="outline" :disabled="preparing" @click="pendingPrepare = true">
            <Loader2 v-if="preparing" class="animate-spin" />
            <RotateCcw v-else />
            {{ preparing ? settings.t("instance.prepare.doing") : settings.t("instance.prepare.action") }}
          </Button>
          <span class="text-xs text-muted-foreground">{{ settings.t("instance.prepare.hint") }}</span>
        </div>
      </Card>

      <Card size="sm">
        <CardHeader class="flex flex-row items-center justify-between space-y-0">
          <CardTitle>{{ settings.t("instance.adv.title") }}</CardTitle>
          <div class="flex items-center gap-2">
            <span v-if="advDirty" class="text-xs text-warning">{{ settings.t("instance.adv.dirty") }}</span>
            <Button
              v-if="canEditAdvanced && advDirty"
              size="sm"
              variant="ghost"
              :disabled="applying"
              @click="advInit"
            >
              {{ settings.t("common.cancel") }}
            </Button>
            <Button
              size="sm"
              :disabled="!canEditAdvanced || !advDirty || applying || advProblems.length > 0"
              :title="
                !canEditAdvanced
                  ? settings.t('instance.adv.startingHint')
                  : advProblems.length
                    ? settings.t('instance.adv.invalid', { fields: advProblems.map((key) => settings.t(key)).join(', ') })
                    : undefined
              "
              @click="pendingAdvanced = true"
            >
              <Loader2 v-if="applying" class="animate-spin" />
              {{ applying ? settings.t("instance.adv.applying") : settings.t("instance.adv.apply") }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-5">
          <p class="text-xs text-muted-foreground">
            {{ canEditAdvanced ? (stoppedOrBroken ? settings.t("instance.adv.hint") : settings.t("instance.adv.runningHint")) : settings.t("instance.adv.startingHint") }}
          </p>
          <p v-if="advProblems.length" class="text-xs text-destructive">
            {{ settings.t("instance.adv.invalid", { fields: advProblems.map((key) => settings.t(key)).join(", ") }) }}
          </p>

          <fieldset class="m-0 min-w-0 space-y-6 border-0 p-0" :disabled="!canEditAdvanced">
            <div class="space-y-2">
              <div class="flex flex-wrap items-center justify-between gap-3">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.resolution") }}</span>
                <div class="flex items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="settings.t('instance.adv.aspect')">
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="portrait ? 'ghost' : 'secondary'"
                    :aria-pressed="!portrait"
                    @click="setPortrait(false)"
                  >
                    16:9
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="portrait ? 'secondary' : 'ghost'"
                    :aria-pressed="portrait"
                    @click="setPortrait(true)"
                  >
                    9:16
                  </Button>
                </div>
              </div>
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap gap-1.5">
                  <Button
                    v-for="[width, height] in resolutionPresets"
                    :key="`${width}x${height}`"
                    type="button"
                    size="sm"
                    :variant="resolutionActive(width, height) ? 'default' : 'outline'"
                    :aria-pressed="resolutionActive(width, height)"
                    class="h-7 px-2.5 text-xs"
                    @click="setResolution(width, height)"
                  >
                    {{ width }} × {{ height }}
                  </Button>
                </div>
                <span class="font-mono text-xs text-muted-foreground">
                  {{
                    adv.width && adv.height
                      ? `${adv.width} × ${adv.height} px`
                      : settings.t("common.auto")
                  }}
                </span>
              </div>
              <div class="flex items-center gap-2 pt-1">
                <Input
                  v-model="adv.width"
                  type="number"
                  min="1"
                  :aria-label="settings.t('instance.adv.width')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
                <span class="text-muted-foreground">×</span>
                <Input
                  v-model="adv.height"
                  type="number"
                  min="1"
                  :aria-label="settings.t('instance.adv.height')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
                <span class="text-xs text-muted-foreground">px</span>
              </div>
            </div>

            <div class="grid gap-4 sm:grid-cols-2">
              <div class="space-y-2">
                <div class="flex items-baseline justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.density") }}</span>
                  <span class="text-xs text-muted-foreground">DPI</span>
                </div>
                <div class="flex flex-wrap gap-1.5">
                  <Button
                    v-for="dpi in densityPresets"
                    :key="dpi"
                    type="button"
                    size="sm"
                    :variant="Number(adv.lcd_density) === dpi ? 'default' : 'outline'"
                    :aria-pressed="Number(adv.lcd_density) === dpi"
                    class="h-7 px-2.5 text-xs"
                    @click="setAdvNumber('lcd_density', dpi)"
                  >
                    {{ dpi }}
                  </Button>
                </div>
                <Input
                  v-model="adv.lcd_density"
                  type="number"
                  min="72"
                  :aria-label="settings.t('instance.adv.density')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
              </div>
              <div class="space-y-2">
                <div class="flex items-baseline justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.refresh") }}</span>
                  <span class="text-xs text-muted-foreground">Hz</span>
                </div>
                <div class="flex flex-wrap gap-1.5">
                  <Button
                    v-for="hz in refreshPresets"
                    :key="hz"
                    type="button"
                    size="sm"
                    :variant="Number(adv.refresh_hz) === hz ? 'default' : 'outline'"
                    :aria-pressed="Number(adv.refresh_hz) === hz"
                    class="h-7 px-2.5 text-xs"
                    @click="setAdvNumber('refresh_hz', hz)"
                  >
                    {{ hz }}
                  </Button>
                </div>
                <Input
                  v-model="adv.refresh_hz"
                  type="number"
                  min="1"
                  :aria-label="settings.t('instance.adv.refresh')"
                  :placeholder="settings.t('common.auto')"
                  class="h-8 w-24 text-right font-mono text-xs"
                  @input="advMark"
                />
              </div>
            </div>

            <div class="space-y-4 rounded-lg border bg-muted/20 p-3">
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.cpu") }}</span>
                  <div class="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="xs"
                      :disabled="!adv.cpu_limit"
                      @click="clearAdv('cpu_limit')"
                    >
                      {{ settings.t("common.auto") }}
                    </Button>
                    <Input
                      v-model="adv.cpu_limit"
                      type="number"
                      :aria-label="settings.t('instance.adv.cpu')"
                      min="1"
                      :placeholder="settings.t('common.auto')"
                      class="h-8 w-24 text-right font-mono text-xs"
                      @input="advMark"
                    />
                  </div>
                </div>
                <input
                  type="range"
                  min="1"
                  :max="cpuMax"
                  step="1"
                  :value="cpuSlider"
                  :aria-label="settings.t('instance.adv.cpu')"
                  class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                  @input="onRangeInput($event, setCpu)"
                />
                <div class="flex justify-between text-[11px] text-muted-foreground">
                  <span>1</span>
                  <span>{{ cpuMax }}</span>
                </div>
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.cpuHint", { n: cpuMax }) }}
                </p>
              </div>
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.mem") }}</span>
                  <div class="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="xs"
                      :disabled="!adv.memory_limit_mib"
                      @click="clearAdv('memory_limit_mib')"
                    >
                      {{ settings.t("common.auto") }}
                    </Button>
                    <span class="text-xs text-muted-foreground">{{ memoryGiB(adv.memory_limit_mib) }}</span>
                    <Input
                      v-model="adv.memory_limit_mib"
                      type="number"
                      :aria-label="settings.t('instance.adv.mem')"
                      :min="memoryMin"
                      :step="memoryStep"
                      :placeholder="settings.t('common.auto')"
                      class="h-8 w-24 text-right font-mono text-xs"
                      @input="advMark"
                    />
                  </div>
                </div>
                <input
                  type="range"
                  :min="memoryMin"
                  :max="memoryMax"
                  :step="memoryStep"
                  :value="memoryLimitSlider"
                  :aria-label="settings.t('instance.adv.mem')"
                  class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                  @input="onRangeInput($event, setMemoryLimit)"
                />
                <div class="flex justify-between text-[11px] text-muted-foreground">
                  <span>{{ memoryMin }} MiB</span>
                  <span>{{ memoryMax / 1024 }} GiB</span>
                </div>
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.memHint") }}
                </p>
              </div>
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-3">
                  <span class="text-sm font-medium">{{ settings.t("instance.adv.memHigh") }}</span>
                  <div class="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="xs"
                      :disabled="!adv.memory_high_mib"
                      @click="clearAdv('memory_high_mib')"
                    >
                      {{ settings.t("common.auto") }}
                    </Button>
                    <span class="text-xs text-muted-foreground">{{ memoryGiB(adv.memory_high_mib) }}</span>
                    <Input
                      v-model="adv.memory_high_mib"
                      type="number"
                      :aria-label="settings.t('instance.adv.memHigh')"
                      :min="memoryMin"
                      :step="memoryStep"
                      :placeholder="settings.t('common.auto')"
                      class="h-8 w-24 text-right font-mono text-xs"
                      @input="advMark"
                    />
                  </div>
                </div>
                <input
                  type="range"
                  :min="memoryMin"
                  :max="memoryMax"
                  :step="memoryStep"
                  :value="memoryHighSlider"
                  :aria-label="settings.t('instance.adv.memHigh')"
                  class="w-full cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
                  @input="onRangeInput($event, setMemoryHigh)"
                />
                <div class="flex justify-between text-[11px] text-muted-foreground">
                  <span>{{ memoryMin }} MiB</span>
                  <span>{{ memoryMax / 1024 }} GiB</span>
                </div>
                <p class="text-[11px] text-muted-foreground">
                  {{ settings.t("instance.adv.memHighHint") }}
                </p>
              </div>
            </div>

            <details class="rounded-lg border px-3 py-2">
              <summary class="cursor-pointer text-sm font-medium">{{ settings.t("instance.adv.advanced") }}</summary>
              <div class="grid gap-3 pt-3 sm:grid-cols-3">
                <label class="space-y-1.5">
                  <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.pids") }}</span>
                  <Input
                    v-model="adv.pids_limit"
                    type="number"
                    :aria-label="settings.t('instance.adv.pids')"
                    min="1"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-full text-right font-mono text-xs"
                    @input="advMark"
                  />
                </label>
                <label class="space-y-1.5">
                  <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.io") }}</span>
                  <Input
                    v-model="adv.io_limit_mib"
                    type="number"
                    :aria-label="settings.t('instance.adv.io')"
                    min="1"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-full text-right font-mono text-xs"
                    @input="advMark"
                  />
                </label>
                <label class="space-y-1.5">
                  <span class="text-xs text-muted-foreground">{{ settings.t("instance.adv.data") }}</span>
                  <Input
                    v-model="adv.data_size_mib"
                    type="number"
                    :aria-label="settings.t('instance.adv.data')"
                    min="1"
                    :placeholder="settings.t('common.auto')"
                    class="h-8 w-full text-right font-mono text-xs"
                    @input="advMark"
                  />
                </label>
              </div>
              <p class="pt-2 text-[11px] text-muted-foreground">{{ settings.t("instance.adv.dataHint") }}</p>
            </details>

            <div class="grid gap-3 sm:grid-cols-2">
              <div class="flex items-center justify-between gap-3" :title="canEditAdvanced ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.gpu") }}</span>
                <Select
                  :model-value="advGpu"
                  :disabled="!canEditAdvanced"
                  @update:model-value="advGpu = String($event); advMark()"
                >
                  <SelectTrigger class="h-8 w-44" :aria-label="settings.t('instance.adv.gpu')">
                    <SelectValue :placeholder="settings.t('common.auto')" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="__auto__">{{ settings.t("instance.adv.gpuAuto") }}</SelectItem>
                    <SelectItem v-for="mode in gpuModeOptions" :key="mode" :value="mode">
                      {{ settings.t(`instance.gpu.${mode}`) }}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <div class="flex items-center justify-between gap-3" :title="canEditAdvanced ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.nativeGl") }}</span>
                <div class="flex items-center gap-0.5 rounded-md border p-0.5">
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advNativeGl ? 'ghost' : 'secondary'"
                    :aria-pressed="!advNativeGl"
                    @click="advNativeGl = false; advMark()"
                  >
                    {{ settings.t("common.off") }}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advNativeGl ? 'secondary' : 'ghost'"
                    :aria-pressed="advNativeGl"
                    @click="advNativeGl = true; advMark()"
                  >
                    {{ settings.t("common.on") }}
                  </Button>
                </div>
              </div>
              <div class="flex items-center justify-between gap-3" :title="canEditAdvanced ? undefined : settings.t('instance.adv.startingHint')">
                <span class="text-sm font-medium">{{ settings.t("instance.adv.adb") }}</span>
                <div class="flex items-center gap-0.5 rounded-md border p-0.5">
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advAdb ? 'ghost' : 'secondary'"
                    :aria-pressed="!advAdb"
                    @click="advAdb = false; advMark()"
                  >
                    {{ settings.t("common.off") }}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    class="h-7 px-2.5 text-xs"
                    :variant="advAdb ? 'secondary' : 'ghost'"
                    :aria-pressed="advAdb"
                    @click="advAdb = true; advMark()"
                  >
                    {{ settings.t("common.on") }}
                  </Button>
                </div>
              </div>
            </div>
          </fieldset>
        </CardContent>
      </Card>

      <details class="rounded-xl border bg-card" @toggle="onPlanToggle">
        <summary class="flex cursor-pointer items-center gap-2 px-4 py-3 text-sm font-medium">
          {{ settings.t("instance.plan.title") }}
          <span class="font-normal text-muted-foreground">· {{ settings.t("instance.plan.hint") }}</span>
        </summary>
        <div class="space-y-3 px-4 pb-4">
          <Button
            size="sm"
            variant="ghost"
            class="h-7 px-2 text-xs"
            :disabled="planLoading"
            @click="void loadPlan()"
          >
            <RefreshCw class="size-3.5" :class="planLoading && 'animate-spin'" />
            {{ settings.t("instance.apps.refresh") }}
          </Button>
          <p v-if="planError" class="text-sm text-destructive">{{ planError }}</p>
          <template v-else-if="plan">
            <p v-if="plan.errors.length" class="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
              <AlertTriangle class="mt-0.5 size-4 shrink-0" />
              <span>{{ plan.errors.join("; ") }}</span>
            </p>
            <div class="space-y-1 text-sm">
              <p class="text-muted-foreground">{{ settings.t("instance.plan.runtime") }}: {{ plan.runtime_id ?? "—" }} · {{ plan.runtime_note }}</p>
              <p class="text-muted-foreground">{{ settings.t("instance.plan.image") }}: {{ plan.image_system ?? "—" }} · {{ plan.image_note }}</p>
              <p class="text-muted-foreground">{{ settings.t("instance.field.translator") }}: {{ plan.translator ?? "—" }} · {{ plan.translator_reason }}</p>
            </div>
            <div v-if="plan.downloads.length" class="space-y-1">
              <p class="text-xs font-medium text-muted-foreground">{{ settings.t("instance.plan.downloads") }}</p>
              <p v-for="item in plan.downloads" :key="`d-${item.kind}-${item.id}`" class="font-mono text-xs">
                {{ item.kind }}/{{ item.id }} · {{ formatBytes(item.bytes) }}
              </p>
            </div>
            <div v-if="plan.installs.length" class="space-y-1">
              <p class="text-xs font-medium text-muted-foreground">{{ settings.t("instance.plan.installs") }}</p>
              <p v-for="item in plan.installs" :key="`i-${item.kind}-${item.id}`" class="font-mono text-xs">
                {{ item.kind }}/{{ item.id }} · {{ formatBytes(item.bytes) }}
              </p>
            </div>
            <p v-if="!plan.downloads.length && !plan.installs.length && !plan.errors.length" class="text-sm text-muted-foreground">
              {{ settings.t("instance.plan.ready") }}
            </p>
          </template>
        </div>
      </details>

      <details class="rounded-xl border bg-card" @toggle="onLogsToggle">
        <summary class="flex cursor-pointer items-center gap-2 px-4 py-3 text-sm font-medium">
          {{ settings.t("instance.section.logs") }}
          <span class="font-normal text-muted-foreground">
            · {{ logsShell ? settings.t("instance.logs.shell") : settings.t("instance.logs.session") }}
          </span>
        </summary>
        <div class="space-y-2 px-4 pb-4">
          <div class="flex flex-wrap items-center gap-1.5">
            <Button
              size="sm"
              variant="ghost"
              class="h-7 px-2 text-xs"
              :class="!logsShell && 'bg-muted font-medium'"
              @click="logsShell = false; void loadLogs()"
            >
              {{ settings.t("instance.logs.session") }}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="h-7 px-2 text-xs"
              :class="logsShell && 'bg-muted font-medium'"
              @click="logsShell = true; void loadLogs()"
            >
              {{ settings.t("instance.logs.shell") }}
            </Button>
            <Button
              size="icon-sm"
              variant="ghost"
              class="size-7"
              :aria-label="settings.t('instance.logs.refresh')"
              :disabled="logsLoading"
              @click="void loadLogs()"
            >
              <RefreshCw class="size-3.5" :class="logsLoading && 'animate-spin'" />
            </Button>
            <Button
              v-if="logs?.lines.length"
              size="icon-sm"
              variant="ghost"
              class="size-7"
              :aria-label="settings.t('common.copy')"
              @click="void copyLogs()"
            >
              <Copy class="size-3.5" />
            </Button>
            <span v-if="logs" class="ml-auto truncate font-mono text-[10px] text-muted-foreground">
              {{ logs.path }}
            </span>
          </div>
          <p v-if="logsError" class="text-sm text-destructive">{{ logsError }}</p>
          <pre
            v-else-if="logs"
            ref="logsBox"
            class="max-h-64 overflow-auto whitespace-pre-wrap rounded-lg bg-background p-3 font-mono text-[11px] leading-relaxed"
          >{{ logs.lines.join("\n") || settings.t("instance.logs.empty") }}</pre>
          <p v-else-if="logsLoading" class="text-sm text-muted-foreground">
            {{ settings.t("common.loading") }}
          </p>
          <p v-if="logs?.truncated" class="text-[11px] text-muted-foreground">
            {{ settings.t("instance.logs.truncated") }}
          </p>
        </div>
      </details>

      <details class="rounded-xl border bg-card px-4 py-3">
        <summary class="cursor-pointer text-sm font-medium">
          {{ settings.t("instance.section.details") }}
          <span class="font-normal text-muted-foreground">· {{ settings.t("instance.details.hint") }}</span>
        </summary>
        <pre class="mt-3 max-h-80 overflow-auto whitespace-pre-wrap text-xs">{{
          JSON.stringify({ summary: instance, status }, null, 2)
        }}</pre>
      </details>

      <ConfirmDialog
        :open="!!pendingDelete"
        :title="settings.t('instance.delete.title', { name: pendingDelete?.name ?? '' })"
        :description="settings.t('instance.delete.body')"
        :confirm-label="settings.t('instance.delete.confirm')"
        destructive
        @update:open="pendingDelete = null"
        @confirm="confirmDelete"
      />
      <ConfirmDialog
        :open="!!pendingImage"
        :title="settings.t('instance.images.switch.title', { name: instance.name })"
        :description="settings.t('instance.images.switch.body', { image: pendingImage ?? '' })"
        :confirm-label="settings.t('instance.images.switch.confirm')"
        @update:open="closeImageDialog"
        @confirm="confirmImage"
      />
      <ConfirmDialog
        :open="pendingRollback"
        :title="settings.t('instance.runtime.rollbackTitle')"
        :description="settings.t('instance.runtime.rollbackBody', { name: instance.name })"
        :confirm-label="settings.t('instance.runtime.rollback')"
        @update:open="pendingRollback = false"
        @confirm="confirmRollback"
      />
      <ConfirmDialog
        :open="pendingAdvanced"
        :title="running ? settings.t('instance.adv.restartTitle') : settings.t('instance.adv.title')"
        :description="running ? settings.t('instance.adv.restartBody') : settings.t('instance.adv.body')"
        :confirm-label="running ? settings.t('instance.adv.restartConfirm') : settings.t('instance.adv.apply')"
        @update:open="pendingAdvanced = false"
        @confirm="confirmAdvanced"
      />
      <ConfirmDialog
        :open="!!pendingRuntime"
        :title="settings.t('instance.runtime.switch.title', { name: instance.name })"
        :description="settings.t('instance.runtime.switch.body', { runtime: pendingRuntime ?? '' })"
        :confirm-label="settings.t('instance.runtime.switch.confirm')"
        @update:open="closeRuntimeDialog"
        @confirm="confirmRuntime"
      />
      <ConfirmDialog
        :open="!!pendingMode"
        :title="settings.t('instance.mode.title')"
        :description="
          settings.t(running ? 'instance.mode.bodyRestart' : 'instance.mode.body', {
            mode: pendingMode ? settings.t(modeLabels[pendingMode]) : '',
          })
        "
        :confirm-label="settings.t('instance.mode.confirm')"
        @update:open="pendingMode = null"
        @confirm="confirmMode"
      />
      <ConfirmDialog
        :open="!!pendingScale"
        :title="settings.t('instance.scale.title')"
        :description="
          settings.t(running ? 'instance.scale.bodyRestart' : 'instance.scale.body', {
            scale: pendingScale ? settings.t(scaleLabels[pendingScale]) : '',
          })
        "
        :confirm-label="settings.t('instance.scale.confirm')"
        @update:open="pendingScale = null"
        @confirm="confirmScale"
      />
      <ConfirmDialog
        :open="pendingPrepare"
        :title="settings.t('instance.prepare.title', { name: instance.name })"
        :description="settings.t('instance.prepare.body')"
        :confirm-label="settings.t('instance.prepare.action')"
        @update:open="pendingPrepare = false"
        @confirm="confirmPrepare"
      />
      <ConfirmDialog
        :open="!!pendingUninstall"
        :title="settings.t('instance.apps.uninstall.title', { pkg: pendingUninstall ?? '' })"
        :description="settings.t('instance.apps.uninstall.body')"
        :confirm-label="settings.t('instance.apps.uninstall')"
        destructive
        @update:open="pendingUninstall = null"
        @confirm="confirmUninstall"
      />
      <ConfirmDialog
        :open="!!pendingKeymapDelete"
        :title="settings.t('instance.keymap.remove.title')"
        :description="
          pendingKeymapDelete?.package
            ? settings.t('instance.keymap.remove.bodyPkg', { pkg: pendingKeymapDelete.package, name: instance?.name ?? '' })
            : settings.t('instance.keymap.remove.bodyDefault', { name: instance?.name ?? '' })
        "
        destructive
        :confirm-label="settings.t('instance.keymap.confirm')"
        @update:open="pendingKeymapDelete = null"
        @confirm="confirmKeymapDelete"
      />
      <ConfirmDialog
        :open="!!pendingReset"
        :title="settings.t('instance.reset.title', { name: pendingReset?.name ?? '' })"
        :description="settings.t('instance.reset.body')"
        :confirm-label="settings.t('instance.reset.confirm')"
        destructive
        @update:open="pendingReset = null"
        @confirm="confirmReset"
      />
      <Dialog :open="treeOpen" @update:open="onTreeOpen">
        <DialogContent class="max-w-3xl">
          <DialogHeader>
            <DialogTitle>{{ settings.t("instance.controls.tree") }}</DialogTitle>
            <DialogDescription>{{ settings.t("instance.controls.treeHint") }}</DialogDescription>
          </DialogHeader>
          <ErrorBanner v-if="treeError" :message="treeError" />
          <div class="flex items-center gap-2">
            <div class="relative min-w-0 flex-1">
              <Search class="absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
              <Input
                v-model="treeQuery"
                :placeholder="settings.t('instance.controls.treeFilter')"
                :aria-label="settings.t('instance.controls.treeFilter')"
                class="h-8 pl-8 font-mono text-xs"
              />
            </div>
            <span class="shrink-0 text-xs text-muted-foreground">
              {{ treeFiltered.length }} / {{ treeNodes.length }}
            </span>
            <Button size="sm" variant="outline" :disabled="treeBusy || !treeNodes.length" @click="void loadTree()">
              <Loader2 v-if="treeBusy" class="animate-spin" />
              <RefreshCw v-else />
            </Button>
            <Button size="sm" variant="outline" :disabled="!treeRaw" @click="void saveTree()">
              <Download />
              {{ settings.t("instance.controls.treeSave") }}
            </Button>
          </div>
          <div v-if="!treeError && (treeBusy || !treeNodes.length)" class="flex h-64 items-center justify-center">
            <Loader2 v-if="treeBusy" class="size-5 animate-spin text-muted-foreground" />
            <span v-else class="text-sm text-muted-foreground">{{ settings.t("instance.controls.treeEmpty") }}</span>
          </div>
          <div v-else class="max-h-[50vh] overflow-y-auto rounded-md border">
            <button
              v-for="(node, index) in treeFiltered"
              :key="index"
              class="flex w-full items-baseline gap-2 border-b border-dashed px-1 py-1 text-left font-mono text-xs last:border-b-0 hover:bg-accent"
              :style="{ paddingLeft: `${node.depth * 14 + 6}px` }"
              @click="void copyTap(node, index)"
            >
              <span class="shrink-0 text-muted-foreground">&lt;{{ node.cls }}&gt;</span>
              <span class="min-w-0 flex-1 truncate">{{ node.label || node.key }}</span>
              <Check v-if="treeCopied === index" class="size-3.5 shrink-0 text-emerald-500" />
              <span v-else class="shrink-0 text-[10px] text-muted-foreground/70">{{ node.bounds }}</span>
            </button>
          </div>
          <DialogFooter>
            <DialogClose as-child>
              <Button variant="outline">{{ settings.t("common.close") }}</Button>
            </DialogClose>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </template>
  </section>
</template>
