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
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ "update:open": [value: boolean] }>();

const router = useRouter();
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

const readyGpuModes = computed(() => host.gpu?.modes.filter((entry) => entry.state === "ready") ?? []);
const blocked = computed(
  () => !plan.value || plan.value.errors.length > 0 || planLoading.value || creating.value,
);

async function loadPlan(): Promise<void> {
  if (!name.value.trim()) {
    plan.value = null;
    planError.value = null;
    return;
  }
  planLoading.value = true;
  try {
    const params: InstancePlanParams = {
      name: name.value.trim(),
      runtime_id: runtimeId.value === "auto" ? null : runtimeId.value,
      image_system: imageSystem.value === "auto" ? null : imageSystem.value,
      gpu_mode: gpuMode.value === "auto" ? null : (gpuMode.value as InstancePlanParams["gpu_mode"]),
      native_gl: false,
      translator: "auto",
    };
    plan.value = await rpc<InstancePlan>("instance.plan", params);
    planError.value = null;
  } catch (reason) {
    plan.value = null;
    planError.value = errorText(reason);
  } finally {
    planLoading.value = false;
  }
}

const reloadPlan = useDebounceFn(loadPlan, 300);
watch([name, runtimeId, imageSystem, gpuMode], () => void reloadPlan());

const planLine = computed(() => {
  if (!name.value.trim()) return settings.t("create.plan.hint");
  if (planLoading.value) return settings.t("common.loading");
  if (planError.value) return planError.value;
  if (!plan.value) return settings.t("create.plan.hint");
  if (plan.value.errors.length) return plan.value.errors.join("; ");
  const parts = [plan.value.runtime_note, plan.value.image_note, plan.value.gpu_mode ?? settings.t("common.auto")];
  if (plan.value.native_gl) parts.push(settings.t("instance.field.nativeGl"));
  return parts.filter(Boolean).join(" · ");
});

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
    name.value = "";
    runtimeId.value = "auto";
    imageSystem.value = "auto";
    gpuMode.value = "auto";
    mode.value = "shell";
    scale.value = "fit";
    plan.value = null;
    planError.value = null;
    createError.value = null;
    void loadDefaultMode();
    void host.load();
  },
);

async function create(): Promise<void> {
  if (!plan.value || blocked.value) return;
  creating.value = true;
  createError.value = null;
  try {
    const params: PrepareInstanceParams = {
      name: plan.value.name,
      mode: mode.value,
      scale: scale.value,
      runtime_id: plan.value.runtime_id,
      translator: plan.value.translator,
      image_system: plan.value.image_system,
      image_vendor: plan.value.image_vendor,
      waydroid: {},
    };
    const result = await rpc<PrepareInstanceResult>("instance.create", params);
    emit("update:open", false);
    await router.push(`/instances/${result.id}`);
  } catch (reason) {
    createError.value = errorText(reason);
  } finally {
    creating.value = false;
  }
}
</script>

<template>
  <Dialog :open="open" @update:open="emit('update:open', $event)">
    <DialogContent class="max-h-[85vh] overflow-y-auto sm:max-w-xl">
      <DialogHeader>
        <DialogTitle>{{ settings.t("create.title") }}</DialogTitle>
        <DialogDescription>{{ settings.t("create.subtitle") }}</DialogDescription>
      </DialogHeader>

      <ErrorBanner v-if="createError" :message="createError" />

      <div class="space-y-4">
        <div class="space-y-1.5">
          <Label for="instance-name">{{ settings.t("create.name") }}</Label>
          <Input
            id="instance-name"
            v-model="name"
            :placeholder="settings.t('create.namePlaceholder')"
            autofocus
          />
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

        <p class="flex min-w-0 items-center gap-2 text-sm">
          <Loader2 v-if="planLoading" class="size-4 shrink-0 animate-spin text-muted-foreground" />
          <AlertTriangle v-else-if="plan?.errors.length || planError" class="size-4 shrink-0 text-destructive" />
          <span
            class="min-w-0 flex-1 truncate"
            :class="plan?.errors.length || planError ? 'text-destructive' : 'text-muted-foreground'"
          >
            {{ planLine }}
          </span>
        </p>
      </div>

      <DialogFooter>
        <Button variant="outline" @click="emit('update:open', false)">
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
