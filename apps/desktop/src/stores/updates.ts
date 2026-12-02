import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { errorText } from "@/api/daemon";
import type { UpdateCheck } from "@/api/updates";

export const useUpdatesStore = defineStore("updates", () => {
  const result = ref<UpdateCheck | null>(null);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const checkedAt = ref<number | null>(null);
  const count = computed(
    () => (result.value?.runtimes.length ?? 0) + (result.value?.images.length ?? 0),
  );
  let autoChecked = false;

  async function check(refresh = false): Promise<void> {
    if (!isTauri() || loading.value) return;
    loading.value = true;
    try {
      result.value = await invoke<UpdateCheck>("check_updates", { refresh });
      checkedAt.value = Date.now();
      error.value = null;
    } catch (reason) {
      error.value = errorText(reason);
    } finally {
      loading.value = false;
    }
  }

  /// One automatic check per launcher session; the caller applies the user's toggle.
  async function autoCheck(): Promise<void> {
    if (autoChecked || !isTauri()) return;
    autoChecked = true;
    await check(false);
  }

  return { result, loading, error, checkedAt, count, check, autoCheck };
});
