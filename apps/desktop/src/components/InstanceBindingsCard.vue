<script setup lang="ts">
import { computed, ref } from "vue";
import { Boxes, Eraser, Languages, Loader2, Monitor, RotateCcw, ShieldCheck, Undo2 } from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorText, rpc } from "@/api/daemon";
import type {
  AdbOutput,
  DisplayMode,
  ImageBindingResult,
  InstanceLiveStatus,
  InstanceSummary,
  WindowScale,
} from "@/api/generated";
import { currentWaydroid } from "@/lib/instance-waydroid";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{
  instance: InstanceSummary;
  status: InstanceLiveStatus | null;
  running: boolean;
}>();
const emit = defineEmits<{ changed: [] }>();

const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();
const toasts = useToastStore();

const stoppedOrBroken = computed(
  () => props.instance.state === "stopped" || props.instance.state === "broken",
);
const canEditAdvanced = computed(() => stoppedOrBroken.value || props.running);

const pendingImage = ref<string | null>(null);
const imageSwitching = ref(false);
const pendingRuntime = ref<string | null>(null);
const runtimeKey = ref(0);
const runtimeBusy = ref(false);
const pendingPrepare = ref(false);
const preparing = ref(false);
const pendingMode = ref<DisplayMode | null>(null);
const modeSaving = ref(false);
const pendingScale = ref<WindowScale | null>(null);
const scaleSaving = ref(false);
const translatorBusy = ref(false);
const verifyBusy = ref(false);
const pendingRollback = ref(false);
const pendingTranslatorRemove = ref(false);

function pickRuntime(value: unknown): void {
  const target = String(value);
  if (!target || target === (props.instance.runtime_id ?? "")) return;
  requestAnimationFrame(() => {
    pendingRuntime.value = target;
  });
}

function closeRuntimeDialog(): void {
  pendingRuntime.value = null;
  runtimeKey.value += 1;
}

async function confirmRuntime(): Promise<void> {
  const target = pendingRuntime.value;
  closeRuntimeDialog();
  if (!target || runtimeBusy.value) return;
  runtimeBusy.value = true;
  try {
    await rpc("runtime.use", { name: props.instance.id, runtime_id: target });
    toasts.push(settings.t("instance.runtime.switched", { runtime: target }));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    runtimeBusy.value = false;
    await daemon.refresh();
  }
}

// Reka's Select fires its outside-dismiss in the same task; opening the
// dialog immediately would close it again instantly, so wait one frame.
function pickImage(value: unknown): void {
  const target = String(value);
  if (!target || target === (props.instance.image_system ?? "")) return;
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
      name: props.instance.id,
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

function pickMode(value: unknown): void {
  const target = String(value);
  if (!target || target === (props.instance.display_mode ?? "")) return;
  requestAnimationFrame(() => {
    pendingMode.value = target as DisplayMode;
  });
}

async function confirmMode(): Promise<void> {
  const target = pendingMode.value;
  pendingMode.value = null;
  if (!target || modeSaving.value) return;
  const restart = props.running;
  modeSaving.value = true;
  try {
    if (restart) await rpc("container.stop", { name: props.instance.id, pointer: false });
    await rpc("instance.prepare", {
      name: props.instance.id,
      mode: target,
      scale: null,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(props.instance.id, props.status),
    });
    if (restart) await rpc("instance.up", { name: props.instance.id, pointer: false });
    toasts.push(settings.t(restart ? "instance.mode.appliedRestart" : "instance.mode.applied"));
    await daemon.refresh();
    emit("changed");
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    modeSaving.value = false;
  }
}

function pickScale(value: unknown): void {
  const target = String(value);
  if (!target || target === (props.instance.display_scale ?? "")) return;
  requestAnimationFrame(() => {
    pendingScale.value = target as WindowScale;
  });
}

async function confirmScale(): Promise<void> {
  const target = pendingScale.value;
  pendingScale.value = null;
  if (!target || scaleSaving.value) return;
  const restart = props.running;
  scaleSaving.value = true;
  try {
    if (restart) await rpc("container.stop", { name: props.instance.id, pointer: false });
    await rpc("instance.prepare", {
      name: props.instance.id,
      mode: null,
      scale: target,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(props.instance.id, props.status),
    });
    if (restart) await rpc("instance.up", { name: props.instance.id, pointer: false });
    toasts.push(settings.t(restart ? "instance.scale.appliedRestart" : "instance.scale.applied"));
    await daemon.refresh();
    emit("changed");
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    scaleSaving.value = false;
  }
}

async function applyTranslator(value: unknown): Promise<void> {
  if (translatorBusy.value) return;
  translatorBusy.value = true;
  try {
    let target = String(value);
    if (target === "auto") target = (await rpc<{ auto: string }>("translator.list", {})).auto;
    const result = await rpc<{ translator: string }>("translator.apply", {
      name: props.instance.id,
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
    await rpc("translator.remove", { name: props.instance.id });
    toasts.push(settings.t("instance.translator.removed"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    translatorBusy.value = false;
    await daemon.refresh();
  }
}

async function verifyTranslator(): Promise<void> {
  if (verifyBusy.value) return;
  verifyBusy.value = true;
  try {
    const result = await rpc<AdbOutput>("adb.shell", {
      name: props.instance.id,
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

async function confirmRollback(): Promise<void> {
  pendingRollback.value = false;
  if (runtimeBusy.value) return;
  runtimeBusy.value = true;
  try {
    const result = await rpc<{ runtime_id: string }>("runtime.rollback", { name: props.instance.id });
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
      name: props.instance.id,
      mode: null,
      scale: null,
      runtime_id: null,
      translator: null,
      image_system: null,
      image_vendor: null,
      waydroid: await currentWaydroid(props.instance.id, props.status),
    });
    toasts.push(settings.t("instance.prepare.done"));
  } catch (reason) {
    toasts.push(errorText(reason));
  } finally {
    preparing.value = false;
    await daemon.refresh();
  }
}
</script>

<template>
  <Card size="sm">
    <CardHeader>
      <CardTitle>{{ settings.t("instance.section.bindings") }}</CardTitle>
      <p class="text-xs text-muted-foreground">{{ settings.t("instance.bindings.hint") }}</p>
    </CardHeader>
    <CardContent class="space-y-5">
      <section class="space-y-3">
        <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
          <Boxes class="size-3.5" />
          {{ settings.t("instance.bindings.runtimeGroup") }}
        </h3>
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="flex min-w-0 flex-col gap-1.5">
            <span class="text-sm font-medium">{{ settings.t("instance.field.runtime") }}</span>
            <div class="flex min-w-0 items-center gap-1.5">
              <div v-if="stoppedOrBroken && host.installedRuntimes.length > 1" class="min-w-0 flex-1">
                <Select
                  :key="`r-${runtimeKey}`"
                  :model-value="instance.runtime_id ?? ''"
                  :disabled="runtimeBusy"
                  @update:model-value="pickRuntime"
                >
                  <SelectTrigger class="h-8 w-full" :aria-label="settings.t('instance.field.runtime')">
                    <SelectValue :placeholder="settings.t('common.auto')" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem v-for="runtime in host.installedRuntimes" :key="runtime.id" :value="runtime.id">
                      {{ runtime.id }}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <span
                v-else
                class="flex h-8 min-w-0 flex-1 items-center rounded-md border bg-muted/30 px-2.5 font-mono text-xs text-muted-foreground"
              >
                <span class="truncate">{{ instance.runtime_id ?? settings.t("common.auto") }}</span>
              </span>
              <Button
                v-if="stoppedOrBroken && instance.runtime_id"
                size="icon-sm"
                variant="ghost"
                class="shrink-0 text-muted-foreground hover:text-foreground"
                :disabled="runtimeBusy"
                :aria-label="settings.t('instance.runtime.rollback')"
                :title="settings.t('instance.runtime.rollback')"
                @click="pendingRollback = true"
              >
                <Loader2 v-if="runtimeBusy" class="size-3.5 animate-spin" />
                <Undo2 v-else class="size-3.5" />
              </Button>
            </div>
          </div>
          <div class="flex min-w-0 flex-col gap-1.5">
            <span class="text-sm font-medium">{{ settings.t("instance.field.images") }}</span>
            <Select
              v-if="stoppedOrBroken && host.installedImages.length"
              :key="selectKey"
              :model-value="instance.image_system ?? ''"
              @update:model-value="pickImage"
            >
              <SelectTrigger class="h-8 w-full" :aria-label="settings.t('instance.field.images')">
                <SelectValue :placeholder="settings.t('common.auto')" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem v-for="image in host.installedImages" :key="image.id" :value="image.id">
                  {{ image.id }}
                </SelectItem>
              </SelectContent>
            </Select>
            <span
              v-else
              class="flex h-8 items-center rounded-md border bg-muted/30 px-2.5 font-mono text-xs text-muted-foreground"
            >
              <span class="truncate">{{ instance.image_system ?? settings.t("common.auto") }}</span>
            </span>
          </div>
        </div>
      </section>

      <section class="space-y-3 border-t pt-4">
        <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
          <Monitor class="size-3.5" />
          {{ settings.t("instance.bindings.displayGroup") }}
        </h3>
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="flex min-w-0 flex-col gap-1.5">
            <span class="text-sm font-medium">{{ settings.t("instance.field.mode") }}</span>
            <Select :model-value="instance.display_mode" :disabled="modeSaving || !canEditAdvanced" @update:model-value="pickMode">
              <SelectTrigger class="h-8 w-full" :aria-label="settings.t('instance.field.mode')">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="shell">{{ settings.t("create.mode.shell") }}</SelectItem>
                <SelectItem value="direct">{{ settings.t("create.mode.direct") }}</SelectItem>
                <SelectItem value="headless">{{ settings.t("create.mode.headless") }}</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div v-if="instance.display_mode === 'shell'" class="flex min-w-0 flex-col gap-1.5">
            <span class="text-sm font-medium">{{ settings.t("instance.field.scale") }}</span>
            <Select
              :model-value="instance.display_scale"
              :disabled="scaleSaving || !canEditAdvanced"
              @update:model-value="pickScale"
            >
              <SelectTrigger class="h-8 w-full" :aria-label="settings.t('instance.field.scale')">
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
      </section>

      <section class="space-y-3 border-t pt-4">
        <h3 class="flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
          <Languages class="size-3.5" />
          {{ settings.t("instance.bindings.compatGroup") }}
        </h3>
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="min-w-0">
            <span class="text-sm font-medium">{{ settings.t("instance.field.translator") }}</span>
            <p class="text-xs text-muted-foreground">{{ settings.t("instance.bindings.translatorHint") }}</p>
          </div>
          <div class="flex min-w-0 items-center gap-1.5">
            <Button
              v-if="running"
              size="icon-sm"
              variant="ghost"
              class="shrink-0 text-muted-foreground hover:text-foreground"
              :disabled="verifyBusy"
              :aria-label="settings.t('instance.translator.verify')"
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
              class="shrink-0 text-muted-foreground hover:text-destructive"
              :disabled="translatorBusy"
              :aria-label="settings.t('instance.translator.remove')"
              :title="settings.t('instance.translator.remove')"
              @click="pendingTranslatorRemove = true"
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
              <SelectTrigger class="h-8 w-36 font-mono" :aria-label="settings.t('instance.field.translator')">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="auto">{{ settings.t("common.auto") }}</SelectItem>
                <SelectItem value="none">none</SelectItem>
                <SelectItem value="libndk">libndk</SelectItem>
                <SelectItem value="libhoudini">libhoudini</SelectItem>
              </SelectContent>
            </Select>
            <span
              v-else
              class="flex h-8 items-center rounded-md border bg-muted/30 px-2.5 font-mono text-xs text-muted-foreground"
            >
              {{ instance.translator }}
            </span>
          </div>
        </div>
      </section>
    </CardContent>
    <CardFooter v-if="stoppedOrBroken" class="flex-wrap items-center gap-2 border-t">
      <Button size="sm" variant="outline" :disabled="preparing" @click="pendingPrepare = true">
        <Loader2 v-if="preparing" class="animate-spin" />
        <RotateCcw v-else />
        {{ preparing ? settings.t("instance.prepare.doing") : settings.t("instance.prepare.action") }}
      </Button>
      <span class="text-xs text-muted-foreground">{{ settings.t("instance.prepare.hint") }}</span>
    </CardFooter>
  </Card>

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
        mode: pendingMode ? settings.t(`create.mode.${pendingMode}`) : '',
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
        scale: pendingScale ? settings.t(`create.scale.${pendingScale}`) : '',
      })
    "
    :confirm-label="settings.t('instance.scale.confirm')"
    @update:open="pendingScale = null"
    @confirm="confirmScale"
  />
  <ConfirmDialog
    :open="pendingTranslatorRemove"
    :title="settings.t('instance.translator.removeTitle', { name: instance.name })"
    :description="settings.t('instance.translator.removeBody')"
    :confirm-label="settings.t('instance.translator.remove')"
    destructive
    @update:open="pendingTranslatorRemove = false"
    @confirm="removeTranslator"
  />
  <ConfirmDialog
    :open="pendingPrepare"
    :title="settings.t('instance.prepare.title', { name: instance.name })"
    :description="settings.t('instance.prepare.body')"
    :confirm-label="settings.t('instance.prepare.action')"
    @update:open="pendingPrepare = false"
    @confirm="confirmPrepare"
  />
</template>
