<script setup lang="ts">
import { computed, nextTick, ref } from "vue";
import { isTauri, invoke } from "@tauri-apps/api/core";
import { tempDir } from "@tauri-apps/api/path";
import { useIntervalFn } from "@vueuse/core";
import {
  ArrowLeft,
  Check,
  ChevronRight,
  Download,
  Eraser,
  Home,
  Layers,
  ListTree,
  Loader2,
  RefreshCw,
  Save,
  Search,
  Terminal,
  Upload,
} from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import { stageFile, stageFileCleanup } from "@/lib/stage-file";
import type { AdbOutput } from "@/api/generated";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{ id: string; name: string }>();

const settings = useSettingsStore();
const toasts = useToastStore();

const guestKeys = [
  { code: "BACK", icon: ArrowLeft, label: "instance.controls.back" },
  { code: "HOME", icon: Home, label: "instance.controls.home" },
  { code: "APP_SWITCH", icon: Layers, label: "instance.controls.recents" },
] as const;

const keyBusy = ref<string | null>(null);

async function sendKey(code: string): Promise<void> {
  if (keyBusy.value) return;
  keyBusy.value = code;
  try {
    const result = await rpc<AdbOutput>("adb.shell", {
      name: props.id,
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
    const path = `${await tempDir()}/bdroid-ui-${props.id}-${Date.now()}.xml`;
    await rpc("adb.ui_dump", { name: props.id, out: path });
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
    const name = `ui-${props.id}.xml`;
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
    const result = await rpc<AdbOutput>("adb.shell", { name: props.id, args, timeout_secs: 15 });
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
    await rpc("adb.screenshot", { name: props.id, out: path });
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
    const name = `bdroid-${props.name}-${new Date().toISOString().slice(0, 19).replaceAll(/[:T]/g, "-")}.png`;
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
  if (screenOpen.value && !screenLoading.value) void capture();
}, 30000);

const pullPath = ref("");
const pullBusy = ref(false);

async function pullFile(): Promise<void> {
  const remote = pullPath.value.trim();
  if (!remote || pullBusy.value) return;
  pullBusy.value = true;
  try {
    const base = remote.split("/").filter(Boolean).pop() ?? "file";
    const local = `${await tempDir()}/bdroid-pull-${Date.now()}-${base}`;
    await rpc("adb.pull", { name: props.id, remote, local });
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
    await rpc("adb.push", { name: props.id, local: staged, remote });
    toasts.push(settings.t("instance.controls.pushed", { file: file.name, remote }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    pushBusy.value = false;
    if (staged) await stageFileCleanup(staged);
  }
}
</script>

<template>
  <Card size="sm">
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
          <Button v-if="shellLog.length" size="icon-sm" variant="ghost" class="shrink-0 text-muted-foreground hover:text-foreground" :aria-label="settings.t('instance.controls.shellClear')" :title="settings.t('instance.controls.shellClear')" @click="shellLog = []">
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

  <details v-if="inTauri" class="group rounded-xl border bg-card" @toggle="onScreenToggle">
    <summary class="flex cursor-pointer list-none items-center gap-2 px-4 py-3 text-sm font-medium [&::-webkit-details-marker]:hidden">
      <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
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
        <Button size="sm" variant="outline" :disabled="treeBusy || !treeNodes.length" :aria-label="settings.t('instance.controls.treeRefresh')" :title="settings.t('instance.controls.treeRefresh')" @click="void loadTree()">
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
