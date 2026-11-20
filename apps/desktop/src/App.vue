<script setup lang="ts">
import { onMounted } from "vue";
import { RouterLink, RouterView } from "vue-router";
import { useIntervalFn } from "@vueuse/core";
import { Boxes, Images, MonitorSmartphone, Settings } from "@lucide/vue";
import { useDaemonStore } from "@/stores/daemon";

const daemon = useDaemonStore();

onMounted(daemon.refresh);
useIntervalFn(daemon.refresh, 5000);
</script>

<template>
  <div class="flex min-h-screen bg-background text-foreground">
    <aside class="flex w-56 shrink-0 flex-col border-r border-sidebar-border bg-sidebar">
      <div class="px-5 py-5">
        <p class="text-lg font-semibold leading-none">blackdroid</p>
        <p class="mt-1 text-xs text-muted-foreground">Waydroid superset</p>
      </div>

      <nav class="flex flex-col gap-1 px-3">
        <RouterLink
          to="/instances"
          class="flex items-center gap-2 rounded-md px-3 py-2 text-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          active-class="bg-sidebar-accent text-sidebar-accent-foreground"
        >
          <MonitorSmartphone class="size-4" />
          Instances
        </RouterLink>
        <RouterLink
          to="/images"
          class="flex items-center gap-2 rounded-md px-3 py-2 text-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          active-class="bg-sidebar-accent text-sidebar-accent-foreground"
        >
          <Images class="size-4" />
          Images
        </RouterLink>
        <RouterLink
          to="/runtime"
          class="flex items-center gap-2 rounded-md px-3 py-2 text-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          active-class="bg-sidebar-accent text-sidebar-accent-foreground"
        >
          <Boxes class="size-4" />
          Runtime
        </RouterLink>
        <RouterLink
          to="/settings"
          class="flex items-center gap-2 rounded-md px-3 py-2 text-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          active-class="bg-sidebar-accent text-sidebar-accent-foreground"
        >
          <Settings class="size-4" />
          Settings
        </RouterLink>
      </nav>

      <div class="mt-auto space-y-1 border-t border-sidebar-border p-4 text-xs">
        <p v-if="daemon.daemon">
          daemon {{ daemon.daemon.version }} · protocol {{ daemon.daemon.protocol }}
        </p>
        <p v-else-if="daemon.error" class="text-destructive">daemon offline</p>
        <p v-else class="text-muted-foreground">connecting…</p>
        <p class="text-muted-foreground">{{ daemon.instances.length }} instances</p>
      </div>
    </aside>

    <main class="min-w-0 flex-1 overflow-auto p-6">
      <RouterView />
    </main>
  </div>
</template>
