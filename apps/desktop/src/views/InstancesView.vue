<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { RouterLink, useRoute, useRouter } from "vue-router";
import { useDebounceFn } from "@vueuse/core";
import {
  AlertTriangle,
  Check,
  Copy,
  LayoutGrid,
  List,
  Loader2,
  MonitorSmartphone,
  Plus,
  RefreshCw,
  Search,
  ServerOff,
  Stethoscope,
  X,
} from "@lucide/vue";
import ConfirmDialog from "@/components/ConfirmDialog.vue";
import InstanceActions from "@/components/InstanceActions.vue";
import StateBadge from "@/components/StateBadge.vue";
import StateCard from "@/components/StateCard.vue";
import WindowBadge from "@/components/WindowBadge.vue";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { errorText } from "@/api/daemon";
import type { InstanceSummary } from "@/api/generated";
import type { MessageKey } from "@/lib/i18n";
import { createOpen } from "@/lib/ui";
import { useDaemonStore } from "@/stores/daemon";
import { useHostStore } from "@/stores/host";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

type Filter = "all" | "running" | "stopped" | "broken";

const daemon = useDaemonStore();
const host = useHostStore();
const settings = useSettingsStore();
const toasts = useToastStore();

const copied = ref(false);
const OFFLINE_COMMANDS = [
  "bdroid setup",
  "systemctl --user start bdroidd",
  "journalctl --user -u bdroidd -n 50",
].join("\n");

async function copyCommands(): Promise<void> {
  try {
    await navigator.clipboard.writeText(OFFLINE_COMMANDS);
    copied.value = true;
    setTimeout(() => (copied.value = false), 1500);
  } catch (reason) {
    toasts.push(errorText(reason));
  }
}

const route = useRoute();
const router = useRouter();

const search = ref(typeof route.query.q === "string" ? route.query.q : "");
const initialFilter = String(route.query.filter ?? "all");
const filter = ref<Filter>(
  ["all", "running", "stopped", "broken"].includes(initialFilter)
    ? (initialFilter as Filter)
    : "all",
);
const grid = ref(localStorage.getItem("bdroid.instances-grid") === "1");
const pendingDelete = ref<InstanceSummary | null>(null);
const pendingReset = ref<InstanceSummary | null>(null);

// Deep-linkable list state: search and filter live in the query string.
const syncUrl = useDebounceFn(() => {
  const query: Record<string, string> = {};
  if (search.value) query.q = search.value;
  if (filter.value !== "all") query.filter = filter.value;
  void router.replace({ query });
}, 300);
watch([search, filter], syncUrl);

const running = computed(
  () =>
    daemon.instances.filter((instance) =>
      ["starting", "running", "frozen"].includes(instance.state),
    ).length,
);

const visible = computed(() => {
  const needle = search.value.trim().toLowerCase();
  return daemon.instances.filter((instance) => {
    if (filter.value === "running" && !["starting", "running", "frozen"].includes(instance.state)) return false;
    if (filter.value === "stopped" && !["stopping", "stopped"].includes(instance.state)) return false;
    if (filter.value === "broken" && instance.state !== "broken") return false;
    if (!needle) return true;
    return [instance.name, instance.runtime_id, instance.image_system]
      .filter(Boolean)
      .some((value) => String(value).toLowerCase().includes(needle));
  });
});

const health = computed(() => {
  if (daemon.error) {
    return { issues: 0, text: settings.t("daemon.offline") };
  }
  if (host.errors.doctor) {
    return { issues: 0, text: settings.t("health.unknown") };
  }
  if (host.loading && !host.loaded) {
    return { issues: 0, text: settings.t("common.loading") };
  }
  if (host.issues.length) {
    return {
      issues: host.issues.length,
      text: settings.t("health.issues", { n: host.issues.length }),
    };
  }
  return { issues: 0, text: settings.t("health.ready") };
});

const filters: Filter[] = ["all", "running", "stopped", "broken"];

function filterLabel(value: Filter): string {
  return settings.t(`instances.filter.${value}` as MessageKey);
}

function setGrid(value: boolean): void {
  grid.value = value;
  localStorage.setItem("bdroid.instances-grid", value ? "1" : "0");
}

function clearFilters(): void {
  search.value = "";
  filter.value = "all";
}

function confirmDelete(): void {
  const instance = pendingDelete.value;
  pendingDelete.value = null;
  if (instance) void daemon.remove(instance.id);
}

function confirmReset(): void {
  const instance = pendingReset.value;
  pendingReset.value = null;
  if (instance) void daemon.reset(instance.id);
}

onMounted(() => {
  void daemon.refresh();
  void host.load();
});
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold tracking-tight">{{ settings.t("instances.title") }}</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          <RouterLink
            v-if="health.issues"
            to="/doctor"
            class="inline-flex items-center gap-1.5 text-foreground underline decoration-border underline-offset-4 hover:decoration-foreground"
          >
            <AlertTriangle class="size-3.5 text-amber-500" />
            {{ health.text }} · {{ settings.t("health.openDoctor") }}
          </RouterLink>
          <span v-else>{{ health.text }}</span>
          <template v-if="!daemon.error">
            <span class="px-1">·</span>
            {{ settings.t("instances.count", { running, total: daemon.instances.length }) }}
          </template>
        </p>
      </div>
      <div class="flex items-center gap-2">
        <div class="flex items-center gap-0.5 rounded-md border p-0.5">
          <Button
            :variant="!grid ? 'secondary' : 'ghost'"
            size="icon-sm"
            :aria-label="settings.t('instances.view.list')"
            :aria-pressed="!grid"
            @click="setGrid(false)"
          >
            <List />
          </Button>
          <Button
            :variant="grid ? 'secondary' : 'ghost'"
            size="icon-sm"
            :aria-label="settings.t('instances.view.grid')"
            :aria-pressed="grid"
            @click="setGrid(true)"
          >
            <LayoutGrid />
          </Button>
        </div>
        <Button
          size="sm"
          :disabled="!!daemon.error"
          :title="daemon.error ? settings.t('daemon.offlineTitle') : undefined"
          @click="createOpen = true"
        >
          <Plus />
          {{ settings.t("nav.new") }}
        </Button>
      </div>
    </header>

    <Card v-if="daemon.error" size="sm">
      <CardHeader>
        <CardTitle class="flex items-center gap-2 text-base">
          <ServerOff class="size-4 text-destructive" />
          {{ settings.t("daemon.offlineTitle") }}
        </CardTitle>
        <CardDescription>{{ settings.t("daemon.offlineBody") }}</CardDescription>
      </CardHeader>
      <CardContent class="space-y-3">
        <pre class="overflow-x-auto rounded-lg bg-muted p-3 font-mono text-xs leading-relaxed">{{ OFFLINE_COMMANDS }}</pre>
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" @click="copyCommands">
            <Check v-if="copied" />
            <Copy v-else />
            {{ copied ? settings.t("common.copied") : settings.t("common.copy") }}
          </Button>
          <Button size="sm" variant="outline" :disabled="daemon.loading" @click="daemon.refresh">
            <RefreshCw :class="{ 'animate-spin': daemon.loading }" />
            {{ settings.t("common.retry") }}
          </Button>
          <RouterLink
            to="/doctor"
            class="inline-flex items-center gap-1.5 text-sm text-muted-foreground underline decoration-border underline-offset-4 hover:text-foreground hover:decoration-foreground"
          >
            <Stethoscope class="size-4" />
            {{ settings.t("nav.doctor") }}
          </RouterLink>
        </div>
        <p class="break-all font-mono text-xs text-muted-foreground">{{ daemon.error }}</p>
      </CardContent>
    </Card>

    <template v-else>
    <div class="flex flex-wrap items-center gap-2">
      <div class="relative min-w-48 flex-1">
        <Search class="absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
        <Input
          v-model="search"
          :placeholder="settings.t('instances.search')"
          :aria-label="settings.t('instances.search')"
          class="pl-8"
        />
        <button
          v-if="search"
          type="button"
          class="absolute right-2 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground"
          :aria-label="settings.t('common.close')"
          @click="search = ''"
        >
          <X class="size-4" />
        </button>
      </div>

      <div class="flex items-center gap-0.5 rounded-md bg-muted p-0.5">
        <Button
          v-for="value in filters"
          :key="value"
          :variant="filter === value ? 'secondary' : 'ghost'"
          size="sm"
          class="h-7 px-2.5"
          :aria-pressed="filter === value"
          @click="filter = value"
        >
          {{ filterLabel(value) }}
        </Button>
      </div>
    </div>

    <div v-if="Object.keys(daemon.ops).length" class="space-y-1.5">
      <div
        v-for="(op, opId) in daemon.ops"
        :key="opId"
        class="flex items-center gap-3 rounded-lg border bg-card px-3 py-2 text-sm"
      >
        <Loader2 class="size-4 shrink-0 animate-spin text-muted-foreground" />
        <span class="min-w-0 flex-1 truncate">{{ op.phase }}</span>
        <span v-if="op.total" class="font-mono text-xs text-muted-foreground">
          {{ Math.round((op.done / op.total) * 100) }}%
        </span>
        <Button
          variant="ghost"
          size="icon-sm"
          class="size-7 shrink-0"
          :aria-label="settings.t('common.cancel')"
          @click="daemon.cancelOp(opId)"
        >
          <X class="size-3.5" />
        </Button>
      </div>
    </div>

    <div v-if="daemon.loading && !daemon.instances.length" class="space-y-2" :aria-label="settings.t('instances.loading')">
      <Skeleton v-for="index in 4" :key="index" class="h-16 w-full rounded-xl" />
    </div>

    <StateCard
      v-else-if="!daemon.instances.length && !daemon.error"
      :icon="MonitorSmartphone"
      :title="settings.t('instances.empty.title')"
      :body="settings.t('instances.empty.body')"
    >
      <template #action>
        <Button @click="createOpen = true">
          <Plus />
          {{ settings.t("instances.empty.action") }}
        </Button>
      </template>
    </StateCard>

    <div v-else-if="!visible.length" class="rounded-xl border border-dashed px-6 py-10 text-center text-sm text-muted-foreground">
      <p>{{ settings.t("palette.noResults") }}</p>
      <Button size="sm" variant="outline" class="mt-3" @click="clearFilters">
        {{ settings.t("instances.filter.clear") }}
      </Button>
    </div>

    <div v-else-if="grid" class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
      <div
        v-for="instance in visible"
        :key="instance.id"
        class="group relative flex flex-col gap-3 rounded-xl border bg-card p-4 transition-colors hover:border-foreground/20 hover:bg-accent/30"
      >
        <RouterLink
          :to="`/instances/${instance.id}`"
          :aria-label="settings.t('instances.open', { name: instance.name })"
          class="absolute inset-0 z-0 rounded-xl focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
        <div class="flex items-start justify-between gap-2">
          <div class="min-w-0">
            <p class="truncate font-medium group-hover:underline">{{ instance.name }}</p>
            <p class="mt-1 truncate text-xs text-muted-foreground">
              {{ instance.runtime_id ?? settings.t("common.auto") }}
            </p>
          </div>
          <StateBadge :state="instance.state" class="shrink-0" />
        </div>
        <WindowBadge :instance="instance" class="self-start" />
        <p v-if="instance.broken" class="flex items-start gap-1.5 text-xs text-destructive">
          <AlertTriangle class="mt-0.5 size-3 shrink-0" />
          {{ instance.broken }}
        </p>
        <p class="text-xs text-muted-foreground">
          {{ instance.adb_port ? settings.t("instance.adb", { port: instance.adb_port }) : settings.t("instance.adbOff") }}
        </p>
        <div class="relative z-10 mt-auto self-end pt-1">
          <InstanceActions
            :instance="instance"
            compact
            @delete="pendingDelete = $event"
            @reset="pendingReset = $event"
          />
        </div>
      </div>
    </div>

    <div v-else class="space-y-2">
      <div
        v-for="instance in visible"
        :key="instance.id"
        class="group relative flex items-center gap-3 rounded-xl border bg-card px-4 py-3 transition-colors hover:border-foreground/20 hover:bg-accent/30"
      >
        <RouterLink
          :to="`/instances/${instance.id}`"
          :aria-label="settings.t('instances.open', { name: instance.name })"
          class="absolute inset-0 z-0 rounded-xl focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-x-2.5 gap-y-1">
            <p class="truncate font-medium group-hover:underline">{{ instance.name }}</p>
            <StateBadge :state="instance.state" />
            <Badge v-if="instance.broken" variant="destructive">
              <AlertTriangle data-icon="inline-start" />
              {{ instance.broken }}
            </Badge>
          </div>
          <p class="mt-1 truncate text-xs text-muted-foreground">
            {{ instance.runtime_id ?? settings.t("common.auto") }}
            ·
            {{ instance.image_system ?? settings.t("common.auto") }}
            ·
            {{ instance.adb_port ? settings.t("instance.adb", { port: instance.adb_port }) : settings.t("instance.adbOff") }}
          </p>
        </div>
        <WindowBadge :instance="instance" class="hidden shrink-0 sm:inline-flex" />
        <InstanceActions
          :instance="instance"
          class="relative z-10"
          @delete="pendingDelete = $event"
          @reset="pendingReset = $event"
        />
      </div>
    </div>
    </template>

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
      :open="!!pendingReset"
      :title="settings.t('instance.reset.title', { name: pendingReset?.name ?? '' })"
      :description="settings.t('instance.reset.body')"
      :confirm-label="settings.t('instance.reset.confirm')"
      destructive
      @update:open="pendingReset = null"
      @confirm="confirmReset"
    />
  </section>
</template>
