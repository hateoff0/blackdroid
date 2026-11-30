<script setup lang="ts">
import { computed } from "vue";
import { useRouter } from "vue-router";
import { ExternalLink, Loader2, MoreHorizontal, Play, RotateCcw, Square, Trash2 } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { InstanceSummary } from "@/api/generated";
import { useDaemonStore } from "@/stores/daemon";
import { useSettingsStore } from "@/stores/settings";

const props = withDefaults(
  defineProps<{ instance: InstanceSummary; compact?: boolean; hideDetails?: boolean }>(),
  { compact: false, hideDetails: false },
);
const emit = defineEmits<{ delete: [instance: InstanceSummary]; reset: [instance: InstanceSummary] }>();

const router = useRouter();
const daemon = useDaemonStore();
const settings = useSettingsStore();

const busy = computed(() => daemon.busy[props.instance.id]);
const running = computed(
  () => props.instance.state === "running" || props.instance.state === "frozen",
);
const detached = computed(() => running.value && props.instance.window === "detached");
const stopped = computed(() => props.instance.state === "stopped");
const broken = computed(() => props.instance.state === "broken");
const hasMenu = computed(() => !props.hideDetails || stopped.value || broken.value);

const busyLabel = computed(() => {
  const action = busy.value ?? (props.instance.state === "stopping" ? "stop" : "start");
  switch (action) {
    case "stop":
      return settings.t("instance.action.stopping");
    case "open":
      return settings.t("instance.action.opening");
    case "delete":
      return settings.t("instance.action.deleting");
    case "reset":
      return settings.t("instance.action.resetting");
    default:
      return settings.t("instance.action.starting");
  }
});

function details(): void {
  void router.push(`/instances/${props.instance.id}`);
}
</script>

<template>
  <div class="flex items-center gap-1.5">
    <Button v-if="busy" variant="outline" size="sm" disabled>
      <Loader2 class="animate-spin" />
      {{ busyLabel }}
    </Button>
    <Button v-else-if="stopped" size="sm" @click="daemon.start(instance.id)">
      <Play />
      {{ settings.t("instance.action.start") }}
    </Button>
    <template v-else-if="running">
      <Button v-if="detached" size="sm" @click="daemon.open(instance.id)">
        <ExternalLink />
        {{ settings.t("instance.action.open") }}
      </Button>
      <Button
        :variant="detached ? 'ghost' : 'outline'"
        size="sm"
        @click="daemon.stop(instance.id)"
      >
        <Square />
        {{ settings.t("instance.action.stop") }}
      </Button>
    </template>
    <Button v-else-if="!broken" variant="outline" size="sm" disabled>
      <Loader2 class="animate-spin" />
      {{ busyLabel }}
    </Button>
    <Button v-else variant="outline" size="sm" @click="emit('reset', instance)">
      <RotateCcw />
      {{ settings.t("instance.action.reset") }}
    </Button>

    <DropdownMenu v-if="hasMenu">
      <DropdownMenuTrigger as-child>
        <Button variant="ghost" :size="compact ? 'icon-sm' : 'icon'" :aria-label="settings.t('instance.menu')">
          <MoreHorizontal />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" class="w-40">
        <DropdownMenuItem v-if="!hideDetails" @select="details">
          {{ settings.t("common.details") }}
        </DropdownMenuItem>
        <DropdownMenuSeparator v-if="!hideDetails && (stopped || broken)" />
        <DropdownMenuItem v-if="stopped" @select="emit('reset', instance)">
          <RotateCcw />
          {{ settings.t("instance.action.reset") }}
        </DropdownMenuItem>
        <DropdownMenuSeparator v-if="stopped" />
        <DropdownMenuItem
          v-if="stopped || broken"
          variant="destructive"
          @select="emit('delete', instance)"
        >
          <Trash2 />
          {{ settings.t("instance.action.delete") }}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  </div>
</template>
