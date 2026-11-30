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
  const errors = ref<{ doctor: string | null; gpu: string | null; runtime: string | null; image: string | null }>({
    doctor: null,
    gpu: null,
    runtime: null,
    image: null,
  });
  const toasts = useToastStore();

  const issues = computed(() => doctor.value?.checks.filter((check) => !check.ok) ?? []);
  const installedRuntimes = computed(() => runtimes.value.filter((runtime) => runtime.installed));
  const installedImages = computed(() => images.value?.images.filter((image) => image.installed) ?? []);

  /// The host report is a temporary CLI bridge; the daemon has no doctor RPC yet.
  async function load(force = false): Promise<void> {
    if (loading.value || (loaded.value && !force)) return;
    loading.value = true;
    const [doctorResult, gpuResult, runtimeResult, imageResult] = await Promise.allSettled([
      invoke<DoctorReport>("doctor"),
      rpc<GpuReport>("gpu.status"),
      rpc<RuntimeList>("runtime.list"),
      rpc<ImageView>("image.view", {}),
    ]);
    if (doctorResult.status === "fulfilled") doctor.value = doctorResult.value;
    errors.value.doctor = doctorResult.status === "rejected" ? errorText(doctorResult.reason) : null;
    if (gpuResult.status === "fulfilled") gpu.value = gpuResult.value;
    errors.value.gpu = gpuResult.status === "rejected" ? errorText(gpuResult.reason) : null;
    if (runtimeResult.status === "fulfilled") runtimes.value = runtimeResult.value.runtimes;
    errors.value.runtime = runtimeResult.status === "rejected" ? errorText(runtimeResult.reason) : null;
    if (imageResult.status === "fulfilled") images.value = imageResult.value;
    errors.value.image = imageResult.status === "rejected" ? errorText(imageResult.reason) : null;
    // A partial load is retried on the next mount instead of being cached as done.
    loaded.value = [doctorResult, gpuResult, runtimeResult, imageResult].every(
      (result) => result.status === "fulfilled",
    );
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
    errors,
    issues,
    installedRuntimes,
    installedImages,
    load,
    setDefaultRuntime,
  };
});
