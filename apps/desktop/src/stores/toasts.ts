import { ref } from "vue";
import { defineStore } from "pinia";

export type Toast = { id: number; text: string; tone: "error" | "info" };

let nextId = 0;

/// Transient notifications for action results; the page-level banner stays for
/// persistent failures like a dead daemon.
export const useToastStore = defineStore("toasts", () => {
  const toasts = ref<Toast[]>([]);

  function push(text: string, tone: Toast["tone"] = "error"): void {
    const toast: Toast = { id: ++nextId, text, tone };
    // Keep the stack short enough that it never covers the page.
    toasts.value = [...toasts.value.slice(-4), toast];
    setTimeout(() => dismiss(toast.id), tone === "error" ? 10000 : 5000);
  }

  function dismiss(id: number): void {
    toasts.value = toasts.value.filter((toast) => toast.id !== id);
  }

  return { toasts, push, dismiss };
});
