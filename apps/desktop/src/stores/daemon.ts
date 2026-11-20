import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { loadOverview, errorText } from "@/api/daemon";
import type { DaemonStatus, InstanceSummary } from "@/api/generated";
import { summarize } from "@/api/overview";

export const useDaemonStore = defineStore("daemon", () => {
  const daemon = ref<DaemonStatus | null>(null);
  const instances = ref<InstanceSummary[]>([]);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const counts = computed(() => summarize(instances.value));

  async function refresh(): Promise<void> {
    if (loading.value) return;
    loading.value = true;
    try {
      const loaded = await loadOverview();
      daemon.value = loaded.daemon;
      instances.value = loaded.instances;
      error.value = null;
    } catch (reason) {
      error.value = errorText(reason);
    } finally {
      loading.value = false;
    }
  }

  return { daemon, instances, loading, error, counts, refresh };
});
