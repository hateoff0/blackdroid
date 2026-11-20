import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { errorText, rpc } from "@/api/daemon";
import type { DoctorReport } from "@/api/doctor";
import type { GpuReport, ImageView, RuntimeInfo, RuntimeList } from "@/api/generated";
import { useToastStore } from "@/stores/toasts";

export const useHostStore = defineStore("host", () => {
  const doctor = ref<DoctorReport | null>(null);
  const gpu = ref<GpuReport | null>(null);
  const runtimes = ref<RuntimeInfo[]>([]);
  const images = ref<ImageView | null>(null);
  const loaded = ref(false);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const toasts = useToastStore();

  const issues = computed(() => doctor.value?.checks.filter((check) => !check.ok) ?? []);
  const installedRuntimes = computed(() => runtimes.value.filter((runtime) => runtime.installed));
  const installedImages = computed(() => images.value?.images.filter((image) => image.installed) ?? []);

  /// The host report is a temporary CLI bridge; the daemon has no doctor RPC yet.
  async function load(force = false): Promise<void> {
    if (loading.value || (loaded.value && !force)) return;
    loading.value = true;
    const failing: unknown[] = [];
    const [doctorResult, gpuResult, runtimeResult, imageResult] = await Promise.allSettled([
      invoke<DoctorReport>("doctor"),
      rpc<GpuReport>("gpu.status"),
      rpc<RuntimeList>("runtime.list"),
      rpc<ImageView>("image.view", {}),
    ]);
    if (doctorResult.status === "fulfilled") doctor.value = doctorResult.value;
    else failing.push(doctorResult.reason);
    if (gpuResult.status === "fulfilled") gpu.value = gpuResult.value;
    else failing.push(gpuResult.reason);
    if (runtimeResult.status === "fulfilled") runtimes.value = runtimeResult.value.runtimes;
    else failing.push(runtimeResult.reason);
    if (imageResult.status === "fulfilled") images.value = imageResult.value;
    else failing.push(imageResult.reason);
    error.value = failing.length ? errorText(failing[0]) : null;
    loading.value = false;
  }

  async function setDefaultRuntime(runtimeId: string): Promise<void> {
    try {
      await rpc("runtime.default.set", { runtime_id: runtimeId });
      runtimes.value = (await rpc<RuntimeList>("runtime.list")).runtimes;
    } catch (reason) {
      toasts.push(errorText(reason));
    }
  }

  return {
    doctor,
    gpu,
    runtimes,
    images,
    loaded,
    loading,
    error,
    issues,
    installedRuntimes,
    installedImages,
    load,
    setDefaultRuntime,
  };
});
