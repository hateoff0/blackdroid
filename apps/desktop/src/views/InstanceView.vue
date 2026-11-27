<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { RouterLink, useRoute, useRouter } from "vue-router";
import { useIntervalFn } from "@vueuse/core";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  Copy,
  ExternalLink,
  Loader2,
  Play,
  RefreshCw,
  RotateCcw,
  Square,
  Trash2,
} from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import InstanceAdvancedCard from "@/components/InstanceAdvancedCard.vue";
import InstanceAppsCard from "@/components/InstanceAppsCard.vue";
import InstanceBindingsCard from "@/components/InstanceBindingsCard.vue";
import InstanceControlsCard from "@/components/InstanceControlsCard.vue";
import InstanceKeymapCard from "@/components/InstanceKeymapCard.vue";
import InstanceLogsCard from "@/components/InstanceLogsCard.vue";
import InstancePlanCard from "@/components/InstancePlanCard.vue";
import StateBadge from "@/components/StateBadge.vue";
import WindowBadge from "@/components/WindowBadge.vue";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import { useAdvancedSettings } from "@/lib/advanced-settings";
import { mergeWaydroidOptions } from "@/lib/instance-settings";
import type { MessageKey } from "@/lib/i18n";
import type {
  AdbResult,
  DisplayMode,
  InstanceLiveStatus,
  InstanceOpParams,
  InstanceSummary,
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

const modeLabels: Record<DisplayMode, MessageKey> = {
  shell: "create.mode.shell",
  direct: "create.mode.direct",
  headless: "create.mode.headless",
};
const advanced = useAdvancedSettings(status);
const { adv, advGpu, advNativeGl, advAdb, applying, pendingAdvanced, advInit } = advanced;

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

      <InstanceControlsCard
        v-if="running"
        :key="instance.id"
        :id="instance.id"
        :name="instance.name"
      />

      <InstanceAppsCard v-if="running" :key="instance.id" :id="instance.id" />

      <InstanceKeymapCard
        v-if="instance.display_mode === 'shell'"
        :key="instance.id"
        :id="instance.id"
        :name="instance.name"
      />

      <InstanceBindingsCard
        :key="instance.id"
        :instance="instance"
        :status="status"
        :running="running"
        @changed="loadStatus"
      />

      <InstanceAdvancedCard
        :advanced="advanced"
        :can-edit="canEditAdvanced"
        :stopped-or-broken="stoppedOrBroken"
        @apply="pendingAdvanced = true"
        @reset="advInit"
      />

      <InstancePlanCard :key="instance.id" :instance="instance" />

      <InstanceLogsCard :key="instance.id" :id="instance.id" />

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
        :open="pendingAdvanced"
        :title="running ? settings.t('instance.adv.restartTitle') : settings.t('instance.adv.title')"
        :description="running ? settings.t('instance.adv.restartBody') : settings.t('instance.adv.body')"
        :confirm-label="running ? settings.t('instance.adv.restartConfirm') : settings.t('instance.adv.apply')"
        @update:open="pendingAdvanced = false"
        @confirm="confirmAdvanced"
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
    </template>
  </section>
</template>
