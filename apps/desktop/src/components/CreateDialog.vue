<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { useDebounceFn } from "@vueuse/core";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { AlertTriangle, Loader2 } from "@lucide/vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorText, rpc } from "@/api/daemon";
import type {
  DisplayMode,
  InstancePlan,
  InstancePlanParams,
  PrepareInstanceParams,
  PrepareInstanceResult,
  WindowScale,
} from "@/api/generated";
import { formatBytes } from "@/lib/format";
import type { MessageKey } from "@/lib/i18n";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ "update:open": [value: boolean] }>();

const router = useRouter();
const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();

const name = ref("");
const runtimeId = ref("auto");
const imageSystem = ref("auto");
const gpuMode = ref("auto");
const mode = ref<DisplayMode>("shell");
const scale = ref<WindowScale>("fit");

const plan = ref<InstancePlan | null>(null);
const planLoading = ref(false);
const planError = ref<string | null>(null);
const creating = ref(false);
const createError = ref<string | null>(null);
const stage = ref<string | null>(null);
const currentOp = ref<string | null>(null);
const currentProgress = computed(() =>
  currentOp.value ? daemon.ops[currentOp.value] : undefined,
);
const progressPercent = computed(() => {
  const op = currentProgress.value;
  if (!op?.total) return 0;
  return Math.min(100, Math.round((op.done / op.total) * 100));
});

const readyGpuModes = computed(() => host.gpu?.modes.filter((entry) => entry.state === "ready") ?? []);
const NAME_RE = /^[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?$/;
const nameError = computed<MessageKey | null>(() => {
  const value = name.value.trim();
  if (!value) return null;
  if (!NAME_RE.test(value)) return "create.nameInvalid";
  if (daemon.instances.some((entry) => entry.id === value || entry.name === value)) {
    return "create.nameTaken";
  }
  return null;
});
const missing = computed(() => {
  const items = [...(plan.value?.downloads ?? []), ...(plan.value?.installs ?? [])];
  const seen = new Set<string>();
  return items.filter((item) => {
    if (item.kind === "translator") return false;
    const key = `${item.kind}/${item.id}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
});
const blocked = computed(
  () =>
    !plan.value ||
    plan.value.errors.length > 0 ||
    planLoading.value ||
    creating.value ||
    nameError.value !== null,
);
const gpuLabel = computed(() => plan.value?.gpu_mode ?? settings.t("common.auto"));
const translatorLabel = computed(() => plan.value?.translator ?? settings.t("common.auto"));

let planSeq = 0;

async function loadPlan(): Promise<void> {
  const seq = ++planSeq;
  const value = name.value.trim();
  if (!value || nameError.value) {
    plan.value = null;
    planError.value = null;
    planLoading.value = false;
    return;
  }
  planLoading.value = true;
  try {
    const params: InstancePlanParams = {
      name: value,
      runtime_id: runtimeId.value === "auto" ? null : runtimeId.value,
      image_system: imageSystem.value === "auto" ? null : imageSystem.value,
      gpu_mode: gpuMode.value === "auto" ? null : (gpuMode.value as InstancePlanParams["gpu_mode"]),
      native_gl: false,
      translator: "auto",
    };
    const next = await rpc<InstancePlan>("instance.plan", params);
    if (seq !== planSeq) return;
    plan.value = next;
    planError.value = null;
  } catch (reason) {
    if (seq !== planSeq) return;
    plan.value = null;
    planError.value = errorText(reason);
  } finally {
    if (seq === planSeq) planLoading.value = false;
  }
}

const reloadPlan = useDebounceFn(loadPlan, 300);
watch([name, runtimeId, imageSystem, gpuMode], () => {
  plan.value = null;
  planError.value = null;
  planLoading.value = true;
  void reloadPlan();
});

function go(path: string): void {
  emit("update:open", false);
  void router.push(path);
}

function onOpenChange(value: boolean): void {
  if (!value && creating.value) return;
  emit("update:open", value);
}

async function loadDefaultMode(): Promise<void> {
  if (!isTauri()) return;
  try {
    const rows = await invoke<{ key: string; value: unknown }[]>("config_list");
    const value = rows.find((row) => row.key === "user.default_mode")?.value;
    if (value === "shell" || value === "direct" || value === "headless") mode.value = value;
  } catch {
    // The dialog still works with the shell default.
  }
}

watch(
  () => props.open,
  (open) => {
    if (!open) return;
    name.value = "android";
    runtimeId.value = "auto";
    imageSystem.value = "auto";
    gpuMode.value = "auto";
    mode.value = "shell";
    scale.value = "fit";
    plan.value = null;
    planError.value = null;
    planLoading.value = false;
    createError.value = null;
    stage.value = null;
    currentOp.value = null;
    planSeq += 1;
    void loadDefaultMode();
    void host.load(true).then(() => {
      const recommended = host.gpu?.recommended;
      if (
        gpuMode.value === "auto" &&
        recommended &&
        readyGpuModes.value.some((entry) => entry.mode === recommended)
      ) {
        gpuMode.value = recommended;
      }
    });
    void daemon.refresh();
  },
);

/// Start one daemon operation and wait for its terminal event.
async function runOp(method: string, params: unknown): Promise<void> {
  if (!daemon.live) throw new Error(settings.t("create.noEvents"));
  const started = await rpc<{ op_id: string }>(method, params);
  currentOp.value = started.op_id;
  const error = await daemon.waitForOp(started.op_id);
  currentOp.value = null;
  if (error) throw new Error(error);
}

async function acquire(target: InstancePlan): Promise<void> {
  for (const item of target.downloads) {
    if (item.kind === "translator") {
      stage.value = settings.t("create.acquiring", { item: item.id });
      await runOp("translator.download", { translator: target.translator });
    } else if (item.kind === "image") {
      stage.value = settings.t("create.acquiring", { item: item.id });
      await runOp("image.download_official", { id: item.id });
    } else if (item.kind === "runtime") {
      stage.value = settings.t("create.acquiring", { item: item.id });
      await runOp("runtime.download", { id: item.id, base: null });
    }
  }
  for (const item of target.installs) {
    if (item.kind !== "image" && item.kind !== "runtime") continue;
    stage.value = settings.t("create.installing", { item: item.id });
    await runOp(`${item.kind}.install`, { id: item.id });
  }
}

async function create(): Promise<void> {
  const target = plan.value;
  if (!target || blocked.value) return;
  creating.value = true;
  createError.value = null;
  try {
    await acquire(target);
    stage.value = settings.t("create.creating");
    const params: PrepareInstanceParams = {
      name: target.name,
      mode: mode.value,
      scale: scale.value,
      runtime_id: target.runtime_id,
      translator: target.translator,
      image_system: target.image_system,
      image_vendor: target.image_vendor,
      waydroid: {
        gpu_mode: target.gpu_mode ?? null,
        native_gl: target.native_gl,
      },
    };
    const result = await rpc<PrepareInstanceResult>("instance.create", params);
    emit("update:open", false);
    await router.push(`/instances/${result.id}`);
  } catch (reason) {
    createError.value = errorText(reason);
  } finally {
    creating.value = false;
    stage.value = null;
    currentOp.value = null;
  }
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="max-h-[85vh] overflow-y-auto sm:max-w-xl">
      <DialogHeader>
        <DialogTitle>{{ settings.t("create.title") }}</DialogTitle>
        <DialogDescription>{{ settings.t("create.subtitle") }}</DialogDescription>
      </DialogHeader>

      <div class="space-y-4">
        <div class="space-y-1.5">
          <Label for="instance-name">{{ settings.t("create.name") }}</Label>
          <Input
            id="instance-name"
            v-model="name"
            :placeholder="settings.t('create.namePlaceholder')"
            maxlength="32"
            autocomplete="off"
            spellcheck="false"
            :aria-invalid="nameError !== null"
            aria-describedby="instance-name-help"
            autofocus
            @keydown.enter.prevent="create"
          />
          <p
            id="instance-name-help"
            class="text-xs"
            :class="nameError ? 'text-destructive' : 'text-muted-foreground'"
          >
            {{ settings.t(nameError ?? "create.nameHint") }}
          </p>
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label>{{ settings.t("create.runtime") }}</Label>
            <Select v-model="runtimeId">
              <SelectTrigger class="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="auto">{{ settings.t("common.auto") }}</SelectItem>
                <SelectItem v-for="runtime in host.installedRuntimes" :key="runtime.id" :value="runtime.id">
                  {{ runtime.id }}
                </SelectItem>
              </SelectContent>
            </Select>
            <p v-if="!host.installedRuntimes.length" class="flex flex-wrap items-center gap-1 text-xs text-muted-foreground">
              {{ settings.t("create.noRuntimes") }}
              <button type="button" class="underline underline-offset-2 hover:text-foreground" @click="go('/runtime')">
                {{ settings.t("create.openRuntime") }}
              </button>
            </p>
          </div>

          <div class="space-y-1.5">
            <Label>{{ settings.t("create.image") }}</Label>
            <Select v-model="imageSystem">
              <SelectTrigger class="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="auto">{{ settings.t("common.auto") }}</SelectItem>
                <SelectItem v-for="image in host.installedImages" :key="image.id" :value="image.id">
                  {{ image.id }} · {{ settings.t("images.android", { version: image.android }) }} ·
                  {{ formatBytes(image.system_size + image.vendor_size) }}
                </SelectItem>
              </SelectContent>
            </Select>
            <p v-if="!host.installedImages.length" class="flex flex-wrap items-center gap-1 text-xs text-muted-foreground">
              {{ settings.t("create.noImages") }}
              <button type="button" class="underline underline-offset-2 hover:text-foreground" @click="go('/images')">
                {{ settings.t("create.openImages") }}
              </button>
            </p>
          </div>
        </div>

        <div class="space-y-1.5">
          <Label>{{ settings.t("create.gpu") }}</Label>
          <Select v-model="gpuMode">
            <SelectTrigger class="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="auto">{{ settings.t("common.auto") }}</SelectItem>
              <SelectItem v-for="entry in readyGpuModes" :key="entry.mode" :value="entry.mode">
                {{ entry.mode }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <details class="rounded-lg border px-3 py-2.5">
          <summary class="cursor-pointer text-sm font-medium">{{ settings.t("create.advanced") }}</summary>
          <div class="mt-3 grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>{{ settings.t("create.mode") }}</Label>
              <Select v-model="mode">
                <SelectTrigger class="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="shell">{{ settings.t("create.mode.shell") }}</SelectItem>
                  <SelectItem value="direct">{{ settings.t("create.mode.direct") }}</SelectItem>
                  <SelectItem value="headless">{{ settings.t("create.mode.headless") }}</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="space-y-1.5">
              <Label>{{ settings.t("create.scale") }}</Label>
              <Select v-model="scale">
                <SelectTrigger class="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="stretch">{{ settings.t("create.scale.stretch") }}</SelectItem>
                  <SelectItem value="fit">{{ settings.t("create.scale.fit") }}</SelectItem>
                  <SelectItem value="native">{{ settings.t("create.scale.native") }}</SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>
        </details>

        <div class="rounded-lg border bg-muted/30 p-3 text-sm">
          <div v-if="planLoading" class="flex items-center gap-2 text-muted-foreground">
            <Loader2 class="size-4 shrink-0 animate-spin" />
            {{ settings.t("common.loading") }}
          </div>
          <p v-else-if="!name.trim()" class="text-muted-foreground">
            {{ settings.t("create.plan.hint") }}
          </p>
          <p v-else-if="planError" class="flex items-start gap-2 text-destructive">
            <AlertTriangle class="mt-0.5 size-4 shrink-0" />
            <span class="min-w-0 break-words">{{ planError }}</span>
          </p>
          <div v-else-if="plan" class="space-y-2">
            <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">
              <dt class="text-muted-foreground">{{ settings.t("create.runtime") }}</dt>
              <dd class="min-w-0 break-words">
                {{ plan.runtime_id ?? settings.t("common.auto") }}
                <span class="text-muted-foreground">· {{ plan.runtime_note }}</span>
              </dd>
              <dt class="text-muted-foreground">{{ settings.t("create.image") }}</dt>
              <dd class="min-w-0 break-words">
                {{ plan.image_system ?? settings.t("common.auto") }}
                <span class="text-muted-foreground">· {{ plan.image_note }}</span>
              </dd>
              <dt class="text-muted-foreground">{{ settings.t("create.gpu") }}</dt>
              <dd class="min-w-0 break-words">{{ gpuLabel }}</dd>
              <dt class="text-muted-foreground">{{ settings.t("instance.field.translator") }}</dt>
              <dd class="min-w-0 break-words">
                {{ translatorLabel }}
                <span class="text-muted-foreground">· {{ plan.translator_reason }}</span>
              </dd>
            </dl>
            <ul v-if="plan.errors.length" class="space-y-1 text-destructive">
              <li v-for="(error, index) in plan.errors" :key="index" class="flex items-start gap-2">
                <AlertTriangle class="mt-0.5 size-4 shrink-0" />
                <span class="min-w-0 break-words">{{ error }}</span>
              </li>
            </ul>
            <div v-if="missing.length" class="space-y-1 text-muted-foreground">
              <p>{{ settings.t("create.needsInstall", { items: missing.map((item) => item.id).join(", ") }) }}</p>
            </div>
          </div>
        </div>

        <div v-if="creating && stage" class="space-y-1.5">
          <p class="text-sm">{{ stage }}</p>
          <div v-if="currentProgress" class="h-1.5 overflow-hidden rounded-full bg-muted">
            <div
              class="h-full rounded-full bg-primary transition-[width] duration-300"
              :style="{ width: `${progressPercent}%` }"
            />
          </div>
          <p v-if="currentProgress" class="text-xs text-muted-foreground">
            {{ currentProgress.phase }}
            <span v-if="currentProgress.total">
              · {{ progressPercent }}% · {{ formatBytes(currentProgress.done) }} /
              {{ formatBytes(currentProgress.total) }}
            </span>
          </p>
        </div>
      </div>

      <ErrorBanner v-if="createError" :message="createError" />

      <DialogFooter>
        <Button variant="outline" :disabled="creating" @click="onOpenChange(false)">
          {{ settings.t("common.cancel") }}
        </Button>
        <Button :disabled="blocked" @click="create">
          <Loader2 v-if="creating" class="animate-spin" />
          {{ creating ? settings.t("create.creating") : settings.t("create.submit") }}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
