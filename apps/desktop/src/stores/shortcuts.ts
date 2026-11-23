import { ref } from "vue";
import { defineStore } from "pinia";
import { invoke, isTauri } from "@tauri-apps/api/core";

interface ConfigRow {
  key: string;
  value: unknown;
}

export const useShortcutsStore = defineStore("shortcuts", () => {
  const palette = ref("Ctrl+K");
  const newInstance = ref("Ctrl+N");

  async function load(): Promise<void> {
    if (!isTauri()) return;
    try {
      const rows = await invoke<ConfigRow[]>("config_list");
      const read = (key: string): string | null => {
        const value = rows.find((row) => row.key === key)?.value;
        return typeof value === "string" && value ? value : null;
      };
      palette.value = read("user.key_palette") ?? palette.value;
      newInstance.value = read("user.key_new_instance") ?? newInstance.value;
    } catch {
      // The Settings page reports CLI failures; keep the built-in defaults here.
    }
  }

  return { palette, newInstance, load };
});
