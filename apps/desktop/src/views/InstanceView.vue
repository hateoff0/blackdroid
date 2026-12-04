<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { RouterLink, useRoute, useRouter } from "vue-router";
import { useIntervalFn } from "@vueuse/core";
import {
  Activity,
  AlertTriangle,
  ArrowLeft,
  ChevronRight,
  Gauge,
  RefreshCw,
  SlidersHorizontal,
} from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import ErrorBanner from "@/components/ErrorBanner.vue";
import InstanceAdbCard from "@/components/InstanceAdbCard.vue";
import InstanceActions from "@/components/InstanceActions.vue";
import InstanceAdvancedCard from "@/components/InstanceAdvancedCard.vue";
import InstanceAppsCard from "@/components/InstanceAppsCard.vue";
import InstanceBindingsCard from "@/components/InstanceBindingsCard.vue";
import InstanceControlsCard from "@/components/InstanceControlsCard.vue";
import InstanceKeymapCard from "@/components/InstanceKeymapCard.vue";
import InstanceLogsCard from "@/components/InstanceLogsCard.vue";
import InstancePlanCard from "@/components/InstancePlanCard.vue";
import InstanceStatusCard from "@/components/InstanceStatusCard.vue";
import StateBadge from "@/components/StateBadge.vue";
import WindowBadge from "@/components/WindowBadge.vue";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText, rpc } from "@/api/daemon";
import { useAdvancedSettings } from "@/lib/advanced-settings";
import { mergeWaydroidOptions } from "@/lib/instance-settings";
import type { MessageKey } from "@/lib/i18n";
import type {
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

const running = computed(
  () => instance.value?.state === "running" || instance.value?.state === "frozen",
);
const adbPort = computed(() =>
  status.value ? status.value.adb_port : (instance.value?.adb_port ?? null),
);
const sections = computed(() => {
  const items: { id: string; label: MessageKey }[] = [
    { id: "overview", label: "instance.group.overview" },
  ];
  if (running.value) {
    items.push(
      { id: "controls", label: "instance.controls.title" },
      { id: "apps", label: "instance.apps.title" },
    );
  }
  items.push(
    { id: "config", label: "instance.group.config" },
    { id: "diagnostics", label: "instance.group.diagnostics" },
  );
  return items;
});

function jump(id: string): void {
  const target = document.getElementById(id);
  if (!target) return;
  const header = document.querySelector<HTMLElement>("[data-instance-header]");
  // The sticky header height changes when it wraps; keep the target clear of it.
  target.style.scrollMarginTop = `${(header?.offsetHeight ?? 0) + 16}px`;
  target.scrollIntoView({ block: "start" });
}

const stoppedOrBroken = computed(
  () => instance.value?.state === "stopped" || instance.value?.state === "broken",
);
const canEditAdvanced = computed(() => stoppedOrBroken.value || running.value);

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
  <section class="mx-auto max-w-4xl space-y-5">
    <div v-if="!instance && daemon.loading">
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

    <div v-if="!instance && daemon.loading" class="space-y-4">
      <Skeleton class="h-8 w-52" />
      <Skeleton class="h-40 w-full rounded-xl" />
    </div>

    <div v-else-if="!instance" class="rounded-xl border border-dashed px-6 py-12 text-center">
      <p class="font-medium">{{ settings.t("instance.notFound") }}</p>
      <Button as-child variant="outline" class="mt-4">
        <RouterLink to="/instances">{{ settings.t("instance.back") }}</RouterLink>
      </Button>
    </div>

    <template v-else-if="instance">
      <header data-instance-header class="sticky top-0 z-20 -mx-2 flex flex-wrap items-center gap-2 rounded-lg border bg-background/95 px-3 py-2.5 shadow-xs backdrop-blur">
        <Button
          variant="ghost"
          size="icon-sm"
          as-child
          class="-ml-1 shrink-0 text-muted-foreground"
          :title="settings.t('instance.back')"
        >
          <RouterLink to="/instances" :aria-label="settings.t('instance.back')">
            <ArrowLeft />
          </RouterLink>
        </Button>
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-x-2.5 gap-y-1">
            <h1 class="truncate text-xl font-semibold tracking-tight sm:text-2xl">{{ instance.name }}</h1>
            <StateBadge :state="instance.state" />
            <WindowBadge v-if="instance.display_mode === 'shell'" :instance="instance" />
          </div>
          <p class="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
            <span class="font-mono">{{ instance.runtime_id ?? settings.t("common.auto") }}</span>
            <span aria-hidden="true">·</span>
            <span class="font-mono">{{ instance.image_system ?? settings.t("common.auto") }}</span>
            <span aria-hidden="true">·</span>
            <span>{{ settings.t(modeLabels[instance.display_mode]) }}</span>
            <span aria-hidden="true">·</span>
            <span>{{ adbPort ? settings.t("instance.adb", { port: adbPort }) : settings.t("instance.adbOff") }}</span>
          </p>
        </div>
        <InstanceActions
          :instance="instance"
          hide-details
          @delete="pendingDelete = $event"
          @reset="pendingReset = $event"
        />
      </header>

      <nav class="flex flex-wrap items-center gap-1" :aria-label="settings.t('instance.nav')">
        <a
          v-for="item in sections"
          :key="item.id"
          :href="`#${item.id}`"
          class="rounded-md px-2 py-1 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          @click.prevent="jump(item.id)"
        >
          {{ settings.t(item.label) }}
        </a>
      </nav>

      <p v-if="instance.broken" class="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
        <AlertTriangle class="mt-0.5 size-4 shrink-0" />
        {{ instance.broken }}
      </p>

      <h2 id="overview" class="flex scroll-mt-24 items-center gap-2 pt-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Gauge class="size-3.5" />
        {{ settings.t("instance.group.overview") }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
      </h2>

      <div class="grid gap-4 md:grid-cols-2">
        <InstanceStatusCard :instance="instance" :status="status" />

        <InstanceAdbCard
          :id="instance.id"
          :status="status"
          :running="running"
          @changed="loadStatus"
        />
      </div>

      <div v-if="running" id="controls" class="space-y-4 scroll-mt-24">
        <InstanceControlsCard
          :key="instance.id"
          :id="instance.id"
          :name="instance.name"
        />
      </div>

      <div v-if="running" id="apps" class="scroll-mt-24">
        <InstanceAppsCard :key="instance.id" :id="instance.id" />
      </div>

      <h2 id="config" class="flex scroll-mt-24 items-center gap-2 pt-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <SlidersHorizontal class="size-3.5" />
        {{ settings.t("instance.group.config") }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
      </h2>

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

      <InstanceKeymapCard
        v-if="instance.display_mode === 'shell'"
        :key="instance.id"
        :id="instance.id"
        :name="instance.name"
      />

      <h2 id="diagnostics" class="flex scroll-mt-24 items-center gap-2 pt-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Activity class="size-3.5" />
        {{ settings.t("instance.group.diagnostics") }}
        <span class="h-px flex-1 bg-border" aria-hidden="true" />
      </h2>

      <InstancePlanCard :key="instance.id" :instance="instance" />

      <InstanceLogsCard :key="instance.id" :id="instance.id" />

      <details class="group rounded-xl border bg-card px-4 py-3">
        <summary class="flex cursor-pointer list-none items-center gap-2 text-sm font-medium [&::-webkit-details-marker]:hidden">
          <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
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
