<script setup lang="ts">
import { ref } from "vue";
import { AlertTriangle, ChevronRight, RefreshCw } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { errorText, rpc } from "@/api/daemon";
import type { InstancePlan, InstanceSummary } from "@/api/generated";
import { formatBytes } from "@/lib/format";
import { useSettingsStore } from "@/stores/settings";

const props = defineProps<{ instance: InstanceSummary }>();

const settings = useSettingsStore();

const plan = ref<InstancePlan | null>(null);
const planLoading = ref(false);
const planError = ref<string | null>(null);

async function loadPlan(): Promise<void> {
  if (planLoading.value) return;
  planLoading.value = true;
  try {
    plan.value = await rpc<InstancePlan>("instance.plan", {
      name: props.instance.id,
      runtime_id: props.instance.runtime_id ?? null,
      image_system: props.instance.image_system ?? null,
      image_vendor: props.instance.image_vendor ?? null,
      gpu_mode: props.instance.gpu_mode ?? null,
      native_gl: props.instance.native_gl ?? false,
    });
    planError.value = null;
  } catch (reason) {
    planError.value = errorText(reason);
  } finally {
    planLoading.value = false;
  }
}

function onToggle(event: Event): void {
  if ((event.target as HTMLDetailsElement).open && !plan.value) void loadPlan();
}
</script>

<template>
  <details class="group rounded-xl border bg-card" @toggle="onToggle">
    <summary class="flex cursor-pointer list-none items-center gap-2 px-4 py-3 text-sm font-medium [&::-webkit-details-marker]:hidden">
      <ChevronRight class="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" />
      {{ settings.t("instance.plan.title") }}
      <span class="font-normal text-muted-foreground">· {{ settings.t("instance.plan.hint") }}</span>
    </summary>
    <div class="space-y-3 px-4 pb-4">
      <Button
        size="sm"
        variant="ghost"
        class="h-7 px-2 text-xs"
        :disabled="planLoading"
        @click="void loadPlan()"
      >
        <RefreshCw class="size-3.5" :class="planLoading && 'animate-spin'" />
        {{ settings.t("instance.apps.refresh") }}
      </Button>
      <p v-if="planError" class="text-sm text-destructive">{{ planError }}</p>
      <template v-else-if="plan">
        <p v-if="plan.errors.length" class="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
          <AlertTriangle class="mt-0.5 size-4 shrink-0" />
          <span>{{ plan.errors.join("; ") }}</span>
        </p>
        <div class="space-y-1 text-sm">
          <p class="text-muted-foreground">{{ settings.t("instance.plan.runtime") }}: {{ plan.runtime_id ?? "—" }} · {{ plan.runtime_note }}</p>
          <p class="text-muted-foreground">{{ settings.t("instance.plan.image") }}: {{ plan.image_system ?? "—" }} · {{ plan.image_note }}</p>
          <p class="text-muted-foreground">{{ settings.t("instance.field.translator") }}: {{ plan.translator ?? "—" }} · {{ plan.translator_reason }}</p>
        </div>
        <div v-if="plan.downloads.length" class="space-y-1">
          <p class="text-xs font-medium text-muted-foreground">{{ settings.t("instance.plan.downloads") }}</p>
          <p v-for="item in plan.downloads" :key="`d-${item.kind}-${item.id}`" class="font-mono text-xs">
            {{ item.kind }}/{{ item.id }} · {{ formatBytes(item.bytes) }}
          </p>
        </div>
        <div v-if="plan.installs.length" class="space-y-1">
          <p class="text-xs font-medium text-muted-foreground">{{ settings.t("instance.plan.installs") }}</p>
          <p v-for="item in plan.installs" :key="`i-${item.kind}-${item.id}`" class="font-mono text-xs">
            {{ item.kind }}/{{ item.id }} · {{ formatBytes(item.bytes) }}
          </p>
        </div>
        <p v-if="!plan.downloads.length && !plan.installs.length && !plan.errors.length" class="text-sm text-muted-foreground">
          {{ settings.t("instance.plan.ready") }}
        </p>
      </template>
    </div>
  </details>
</template>
