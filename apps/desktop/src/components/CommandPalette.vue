<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from "vue";
import { useRouter } from "vue-router";
import {
  Boxes,
  Images,
  MonitorSmartphone,
  Play,
  Plus,
  Search,
  Settings,
  Square,
  Stethoscope,
} from "@lucide/vue";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { createOpen } from "@/lib/ui";
import { useDaemonStore } from "@/stores/daemon";
import { useSettingsStore } from "@/stores/settings";
import { useToastStore } from "@/stores/toasts";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ "update:open": [value: boolean] }>();

const router = useRouter();
const daemon = useDaemonStore();
const settings = useSettingsStore();
const toasts = useToastStore();
const query = ref("");
const active = ref(0);
const list = ref<HTMLElement | null>(null);

type Item = { key: string; label: string; hint?: string; icon: Component; run: () => void };

function go(path: string): void {
  emit("update:open", false);
  void router.push(path);
}

const pages = computed<Item[]>(() => [
  { key: "instances", label: settings.t("nav.instances"), icon: MonitorSmartphone, run: () => go("/instances") },
  { key: "runtime", label: settings.t("nav.runtime"), icon: Boxes, run: () => go("/runtime") },
  { key: "images", label: settings.t("nav.images"), icon: Images, run: () => go("/images") },
  {
    key: "create",
    label: settings.t("nav.new"),
    icon: Plus,
    run: () => {
      emit("update:open", false);
      createOpen.value = true;
    },
  },
  { key: "doctor", label: settings.t("nav.doctor"), icon: Stethoscope, run: () => go("/doctor") },
  { key: "settings", label: settings.t("nav.settings"), icon: Settings, run: () => go("/settings") },
]);

const instanceItems = computed<Item[]>(() =>
  daemon.instances.map((instance) => ({
    key: `instance:${instance.id}`,
    label: instance.name,
    hint: settings.t(`instance.state.${instance.state}`),
    icon: MonitorSmartphone,
    run: () => go(`/instances/${instance.id}`),
  })),
);

const actionItems = computed<Item[]>(() => {
  if (daemon.error) return [];
  return daemon.instances.flatMap((instance) => {
    const close = (): void => emit("update:open", false);
    if (instance.state === "stopped") {
      return [{
        key: `start:${instance.id}`,
        label: settings.t("instance.action.start"),
        hint: instance.name,
        icon: Play,
        run: () => {
          toasts.push(settings.t("palette.starting", { name: instance.name }), "info");
          daemon.start(instance.id);
          close();
        },
      }];
    }
    if (instance.state === "running" || instance.state === "frozen") {
      return [{
        key: `stop:${instance.id}`,
        label: settings.t("instance.action.stop"),
        hint: instance.name,
        icon: Square,
        run: () => {
          toasts.push(settings.t("palette.stopping", { name: instance.name }), "info");
          void daemon.stop(instance.id);
          close();
        },
      }];
    }
    return [];
  });
});

const items = computed(() => {
  const needle = query.value.trim().toLowerCase();
  const matches = (item: Item) =>
    item.label.toLowerCase().includes(needle) || (item.hint?.toLowerCase().includes(needle) ?? false);
  return {
    pages: pages.value.filter(matches),
    instances: instanceItems.value.filter(matches),
    actions: actionItems.value.filter(matches),
  };
});

const flat = computed(() => [...items.value.pages, ...items.value.instances, ...items.value.actions]);
const activeId = computed(() => (flat.value.length ? `palette-option-${active.value}` : undefined));

watch(query, () => (active.value = 0));
watch(
  () => props.open,
  (open) => {
    if (open) {
      query.value = "";
      active.value = 0;
    }
  },
);

function move(step: number): void {
  const total = flat.value.length;
  if (!total) return;
  active.value = (active.value + step + total) % total;
  void nextTick(() => list.value?.querySelector('[data-active="true"]')?.scrollIntoView({ block: "nearest" }));
}

function run(item: Item | undefined): void {
  item?.run();
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === "ArrowDown") {
    event.preventDefault();
    move(1);
  } else if (event.key === "ArrowUp") {
    event.preventDefault();
    move(-1);
  } else if (event.key === "Enter") {
    event.preventDefault();
    run(flat.value[active.value]);
  }
}

function indexOf(item: Item): number {
  return flat.value.findIndex((entry) => entry.key === item.key);
}
</script>

<template>
  <Dialog :open="open" @update:open="emit('update:open', $event)">
    <DialogContent class="gap-0 overflow-hidden p-0 sm:max-w-lg" :show-close-button="false">
      <DialogTitle class="sr-only">{{ settings.t("palette.placeholder") }}</DialogTitle>
      <div class="flex items-center gap-2 border-b px-3">
        <Search class="size-4 shrink-0 text-muted-foreground" />
        <Input
          v-model="query"
          :placeholder="settings.t('palette.placeholder')"
          :aria-label="settings.t('palette.placeholder')"
          role="combobox"
          aria-autocomplete="list"
          aria-controls="palette-list"
          :aria-expanded="open"
          :aria-activedescendant="activeId"
          class="h-11 border-0 bg-transparent px-0 shadow-none focus-visible:ring-0"
          autofocus
          @keydown="onKeydown"
        />
      </div>
      <div
        id="palette-list"
        ref="list"
        class="max-h-80 overflow-auto p-1.5"
        role="listbox"
        :aria-label="settings.t('palette.placeholder')"
      >
        <p v-if="!flat.length" class="px-3 py-6 text-center text-sm text-muted-foreground">
          {{ settings.t("palette.noResults") }}
        </p>
        <template v-for="group in [
          { title: settings.t('palette.pages'), items: items.pages },
          { title: settings.t('palette.instances'), items: items.instances },
          { title: settings.t('palette.actions'), items: items.actions },
        ]" :key="group.title">
          <template v-if="group.items.length">
            <p class="px-2.5 pb-1 pt-2 text-xs font-medium text-muted-foreground">{{ group.title }}</p>
            <button
              v-for="item in group.items"
              :id="`palette-option-${indexOf(item)}`"
              :key="item.key"
              type="button"
              role="option"
              tabindex="-1"
              class="flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
              :class="indexOf(item) === active ? 'bg-accent text-accent-foreground' : ''"
              :aria-selected="indexOf(item) === active"
              :data-active="indexOf(item) === active"
              @mouseenter="active = indexOf(item)"
              @click="run(item)"
            >
              <component :is="item.icon" class="size-4 text-muted-foreground" />
              <span class="flex-1 truncate">{{ item.label }}</span>
              <span v-if="item.hint" class="text-xs text-muted-foreground">{{ item.hint }}</span>
            </button>
          </template>
        </template>
      </div>
    </DialogContent>
  </Dialog>
</template>
