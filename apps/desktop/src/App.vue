<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { RouterLink, RouterView, useRoute } from "vue-router";
import { useDebounceFn, useIntervalFn } from "@vueuse/core";
import { invoke, isTauri } from "@tauri-apps/api/core";
import {
  Boxes,
  Images,
  MonitorSmartphone,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  Stethoscope,
} from "@lucide/vue";
import CommandPalette from "@/components/CommandPalette.vue";
import CreateDialog from "@/components/CreateDialog.vue";
import Logo from "@/components/Logo.vue";
import ToastHost from "@/components/ToastHost.vue";
import { Button } from "@/components/ui/button";
import { createOpen } from "@/lib/ui";
import { matchesShortcut } from "@/lib/shortcut";
import { useDaemonStore } from "@/stores/daemon";
import { clampSidebarWidth, useSettingsStore } from "@/stores/settings";
import { useShortcutsStore } from "@/stores/shortcuts";
import { useToastStore } from "@/stores/toasts";
import { useUpdatesStore } from "@/stores/updates";

const daemon = useDaemonStore();
const settings = useSettingsStore();
const shortcuts = useShortcutsStore();
const toasts = useToastStore();
const updates = useUpdatesStore();
const route = useRoute();
const main = ref<HTMLElement | null>(null);
const paletteOpen = ref(false);
const resizing = ref(false);
const WINDOW_KEY = "bdroid.window";
const SIDEBAR_COLLAPSE_AT = 80;

onMounted(() => {
  void daemon.refresh();
  void daemon.connectEvents();
  void shortcuts.load();
  window.addEventListener("keydown", onKeydown);
  void trackWindowState();
  void autoCheckUpdates();
});
onUnmounted(() => window.removeEventListener("keydown", onKeydown));

async function autoCheckUpdates(): Promise<void> {
  if (!settings.autoUpdateCheck) return;
  await updates.autoCheck();
  if (updates.error || !updates.count) return;
  toasts.push(settings.t("settings.updates.notify", { n: updates.count }), "info");
}

// The subscription is the fast path; the poll only runs while it is down.
useIntervalFn(() => {
  if (!daemon.live) void daemon.refresh();
}, 5000);

function onKeydown(event: KeyboardEvent): void {
  if (matchesShortcut(event, shortcuts.palette)) {
    event.preventDefault();
    paletteOpen.value = !paletteOpen.value;
  } else if (matchesShortcut(event, shortcuts.newInstance)) {
    event.preventDefault();
    createOpen.value = true;
  }
}

async function trackWindowState(): Promise<void> {
  if (!isTauri()) return;
  localStorage.removeItem(WINDOW_KEY); // superseded by the $configDir/window.json state
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const window_ = getCurrentWindow();
  const save = useDebounceFn(async () => {
    if (!settings.rememberWindow) return;
    if ((await window_.isMaximized()) || (await window_.isMinimized())) return;
    const size = await window_.innerSize();
    const position = await window_.outerPosition();
    const scale = await window_.scaleFactor();
    void invoke("window_state_save", {
      state: {
        width: size.width / scale,
        height: size.height / scale,
        x: position.x / scale,
        y: position.y / scale,
      },
    });
  }, 500);
  await window_.onResized(() => void save());
  await window_.onMoved(() => void save());
}

watch(
  () => settings.rememberWindow,
  (remember) => {
    if (isTauri() && !remember) void invoke("window_state_reset");
  },
);

// The page scroller outlives the route, so reset it when the view changes.
watch(
  () => route.fullPath,
  () => main.value?.scrollTo({ top: 0 }),
);

function resizeKey(event: KeyboardEvent): void {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  event.preventDefault();
  if (settings.sidebarCollapsed) {
    if (event.key === "ArrowRight") settings.sidebarCollapsed = false;
    return;
  }
  const next = settings.sidebarWidth + (event.key === "ArrowRight" ? 16 : -16);
  if (next < 180) settings.sidebarCollapsed = true;
  else settings.sidebarWidth = clampSidebarWidth(next);
}

function startResize(event: PointerEvent): void {
  event.preventDefault();
  resizing.value = true;
  const startX = event.clientX;
  const collapsedWidth = 64;
  let collapsed = settings.sidebarCollapsed;
  const startWidth = collapsed ? collapsedWidth : settings.sidebarWidth;
  const move = (moveEvent: PointerEvent) => {
    // Pulling the compact sidebar's handle to the right expands it again.
    if (collapsed) {
      if (moveEvent.clientX < collapsedWidth + 32) return;
      collapsed = false;
      settings.sidebarCollapsed = false;
    }
    // Dragging the handle to the window edge collapses the sidebar, like the button.
    // Keep tracking the pointer so the same press can pull it back out.
    if (moveEvent.clientX < SIDEBAR_COLLAPSE_AT) {
      collapsed = true;
      settings.sidebarCollapsed = true;
      return;
    }
    settings.sidebarWidth = clampSidebarWidth(startWidth + moveEvent.clientX - startX);
  };
  const stop = () => {
    resizing.value = false;
    window.removeEventListener("pointermove", move);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", stop, { once: true });
}

const nav = [
  { to: "/instances", label: "nav.instances", icon: MonitorSmartphone },
  { to: "/runtime", label: "nav.runtime", icon: Boxes },
  { to: "/images", label: "nav.images", icon: Images },
] as const;

const navClass =
  "flex items-center gap-2.5 rounded-md px-2.5 py-2 text-sm text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground";
const navIconClass = `${navClass} justify-center px-0`;
const navActive = "bg-sidebar-accent text-sidebar-accent-foreground font-medium";

const width = computed(() => (settings.sidebarCollapsed ? 64 : settings.sidebarWidth));
const daemonTone = computed(() =>
  daemon.daemon ? "bg-emerald-500" : daemon.error ? "bg-destructive" : "bg-muted-foreground",
);
const daemonLabel = computed(() => {
  if (daemon.daemon) return settings.t("daemon.online");
  return daemon.error ? settings.t("daemon.offline") : settings.t("daemon.connecting");
});
</script>

<template>
  <div class="flex h-screen bg-background text-foreground" :class="{ 'cursor-col-resize select-none': resizing }">
    <aside
      class="relative flex shrink-0 flex-col border-r border-sidebar-border bg-sidebar"
      :style="{ width: `${width}px` }"
    >
      <div
        class="flex items-center py-4"
        :class="settings.sidebarCollapsed ? 'flex-col gap-2 px-0' : 'gap-2.5 px-2.5'"
      >
        <Logo class="size-8 shrink-0" />
        <p v-if="!settings.sidebarCollapsed" class="flex-1 text-sm font-semibold leading-tight">
          blackdroid
        </p>
        <Button
          variant="ghost"
          size="icon-sm"
          :title="settings.sidebarCollapsed ? settings.t('sidebar.expand') : settings.t('sidebar.collapse')"
          :aria-label="settings.sidebarCollapsed ? settings.t('sidebar.expand') : settings.t('sidebar.collapse')"
          @click="settings.sidebarCollapsed = !settings.sidebarCollapsed"
        >
          <PanelLeftOpen v-if="settings.sidebarCollapsed" />
          <PanelLeftClose v-else />
        </Button>
      </div>

      <nav class="flex flex-col gap-0.5" :class="settings.sidebarCollapsed ? 'items-center px-0' : 'px-2.5'">
        <RouterLink
          v-for="item in nav"
          :key="item.to"
          :to="item.to"
          :class="settings.sidebarCollapsed ? navIconClass : navClass"
          :active-class="navActive"
          :title="settings.sidebarCollapsed ? settings.t(item.label) : undefined"
        >
          <component :is="item.icon" :class="settings.sidebarCollapsed ? 'size-5' : 'size-4'" />
          <template v-if="!settings.sidebarCollapsed">
            <span class="flex-1">{{ settings.t(item.label) }}</span>
            <span v-if="item.to === '/instances' && daemon.instances.length" class="text-xs text-muted-foreground">
              {{ daemon.instances.length }}
            </span>
          </template>
        </RouterLink>
      </nav>

      <nav
        class="mt-auto flex flex-col gap-0.5 pb-1"
        :class="settings.sidebarCollapsed ? 'items-center px-0' : 'px-2.5'"
      >
        <RouterLink
          to="/doctor"
          :class="settings.sidebarCollapsed ? navIconClass : navClass"
          :active-class="navActive"
          :title="settings.sidebarCollapsed ? settings.t('nav.doctor') : undefined"
        >
          <Stethoscope :class="settings.sidebarCollapsed ? 'size-5' : 'size-4'" />
          <span v-if="!settings.sidebarCollapsed">{{ settings.t("nav.doctor") }}</span>
        </RouterLink>
        <RouterLink
          to="/settings"
          :class="settings.sidebarCollapsed ? navIconClass : navClass"
          :active-class="navActive"
          :title="settings.sidebarCollapsed ? settings.t('nav.settings') : undefined"
        >
          <Settings :class="settings.sidebarCollapsed ? 'size-5' : 'size-4'" />
          <template v-if="!settings.sidebarCollapsed">
            <span class="flex-1">{{ settings.t("nav.settings") }}</span>
            <span v-if="updates.count" class="text-xs text-muted-foreground">{{ updates.count }}</span>
          </template>
        </RouterLink>
      </nav>

      <div class="pb-3 pt-2" :class="settings.sidebarCollapsed ? 'flex justify-center' : 'px-2.5'">
        <RouterLink
          to="/doctor"
          class="flex items-center rounded-md hover:bg-sidebar-accent"
          :class="settings.sidebarCollapsed ? 'justify-center p-2' : 'gap-2 px-2.5 py-2'"
          :title="daemonLabel"
        >
          <span class="size-2 shrink-0 rounded-full" :class="daemonTone" />
          <span v-if="!settings.sidebarCollapsed" class="truncate text-xs" :class="daemon.error && !daemon.daemon ? 'text-destructive' : 'text-muted-foreground'">
            {{ daemonLabel }}
          </span>
        </RouterLink>
      </div>

      <div
        class="absolute inset-y-0 -right-1 z-10 w-2 cursor-col-resize hover:bg-border/60 focus-visible:bg-border/60 focus-visible:outline-none"
        role="separator"
        tabindex="0"
        aria-orientation="vertical"
        aria-valuemin="64"
        aria-valuemax="360"
        :aria-valuenow="width"
        :aria-label="settings.sidebarCollapsed ? settings.t('sidebar.expand') : settings.t('sidebar.collapse')"
        @pointerdown="startResize"
        @keydown="resizeKey"
      />
    </aside>

    <main ref="main" class="min-w-0 flex-1 overflow-auto">
      <div class="p-6 lg:p-8">
        <div
          v-if="daemon.error && !daemon.daemon && route.path !== '/instances'"
          class="mb-5 flex flex-wrap items-center gap-2 rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm"
        >
          <span class="min-w-0 flex-1 text-destructive">{{ settings.t("daemon.offlineTitle") }}</span>
          <RouterLink
            to="/doctor"
            class="text-sm underline decoration-border underline-offset-4 hover:decoration-foreground"
          >
            {{ settings.t("nav.doctor") }}
          </RouterLink>
        </div>
        <RouterView />
      </div>
    </main>

    <CommandPalette v-model:open="paletteOpen" />
    <CreateDialog v-model:open="createOpen" />
    <ToastHost />
  </div>
</template>
