import { computed, reactive, ref, watch, type Ref } from "vue";
import type { InstanceLiveStatus } from "@/api/generated";
import { advancedProblems, instanceNumberFields, memoryMax, memoryMin } from "./instance-settings";

const landscapePresets = [
  [2560, 1440],
  [1920, 1080],
  [1600, 900],
  [1280, 720],
  [1024, 576],
  [854, 480],
] as const;
const portraitPresets = [
  [1440, 2560],
  [1080, 1920],
  [900, 1600],
  [720, 1280],
  [576, 1024],
  [480, 854],
] as const;
const densityPresets = [120, 160, 240, 320, 480, 720] as const;
const refreshPresets = [60, 90, 120, 144, 240, 360] as const;
const memoryStep = 256;

/// Editable display and resource limits for one instance. The form follows the
/// polled status until the user changes a field, then keeps their edits.
export function useAdvancedSettings(status: Ref<InstanceLiveStatus | null>) {
  const cpuMax = Math.max(2, Math.min(32, navigator.hardwareConcurrency || 8));
  const adv = reactive<Record<string, string>>({});
  const advGpu = ref("__auto__");
  const advNativeGl = ref(false);
  const advAdb = ref(true);
  const advDirty = ref(false);
  const applying = ref(false);
  const pendingAdvanced = ref(false);

  function advInit(): void {
    const w = (status.value?.waydroid ?? {}) as Record<string, unknown>;
    for (const [key] of instanceNumberFields) adv[key] = w[key] == null ? "" : String(w[key]);
    // The shell falls back to these exact values when the keys are absent; show them
    // instead of an empty "auto" field so the form matches what is on screen.
    if (status.value?.display_mode === "shell") {
      if (!adv.width) adv.width = "1280";
      if (!adv.height) adv.height = "720";
      if (!adv.refresh_hz) adv.refresh_hz = "60";
    }
    advGpu.value = (w.gpu_mode as string | undefined) ?? "__auto__";
    advNativeGl.value = w.native_gl === true;
    advAdb.value = w.adb !== false;
    advDirty.value = false;
  }

  function advMark(): void {
    advDirty.value = true;
  }

  function advValue(key: string): number | null {
    const raw = String(adv[key] ?? "").trim();
    if (!raw) return null;
    const value = Number(raw);
    return Number.isFinite(value) && value > 0 ? value : null;
  }

  const advProblems = computed(() => advancedProblems(adv));

  function sliderValue(key: string, fallback: number): number {
    const value = advValue(key);
    return value == null ? fallback : value;
  }

  function setAdvNumber(key: string, value: number): void {
    adv[key] = String(value);
    advMark();
  }

  function clearAdv(key: string): void {
    adv[key] = "";
    advMark();
  }

  function setResolution(width: number, height: number): void {
    adv.width = String(width);
    adv.height = String(height);
    advMark();
  }

  function resolutionActive(width: number, height: number): boolean {
    return Number(adv.width) === width && Number(adv.height) === height;
  }

  const portrait = computed(() => {
    const width = advValue("width");
    const height = advValue("height");
    return width != null && height != null && height > width;
  });
  const resolutionPresets = computed(() => (portrait.value ? portraitPresets : landscapePresets));

  function setPortrait(value: boolean): void {
    if (value === portrait.value) return;
    const width = advValue("width");
    const height = advValue("height");
    if (width != null && height != null) {
      adv.width = String(height);
      adv.height = String(width);
    } else {
      adv.width = value ? "1080" : "1920";
      adv.height = value ? "1920" : "1080";
    }
    advMark();
  }

  function setMemoryLimit(value: number): void {
    const limit = Math.min(memoryMax, Math.max(memoryMin, value));
    adv.memory_limit_mib = String(limit);
    const high = advValue("memory_high_mib");
    if (high != null && high > limit) adv.memory_high_mib = String(limit);
    advMark();
  }

  function setMemoryHigh(value: number): void {
    const limit = advValue("memory_limit_mib") ?? memoryMax;
    setAdvNumber("memory_high_mib", Math.min(limit, Math.max(memoryMin, value)));
  }

  function setCpu(value: number): void {
    setAdvNumber("cpu_limit", Math.max(1, Math.min(cpuMax, value)));
  }

  function onRangeInput(event: Event, setter: (value: number) => void): void {
    setter(Number((event.target as HTMLInputElement).value));
  }

  function memoryGiB(value: string | number): string {
    const mib = Number(value);
    if (!Number.isFinite(mib) || mib <= 0) return "";
    return `${(mib / 1024).toFixed(mib % 1024 === 0 ? 0 : 1)} GiB`;
  }

  const memoryLimitSlider = computed(() =>
    Math.min(memoryMax, sliderValue("memory_limit_mib", memoryMax)),
  );
  const memoryHighSlider = computed(() =>
    Math.min(memoryMax, sliderValue("memory_high_mib", memoryMax)),
  );
  const cpuSlider = computed(() => Math.min(cpuMax, sliderValue("cpu_limit", cpuMax)));

  watch(status, () => {
    if (!advDirty.value) advInit();
  }, { immediate: true });

  return {
    densityPresets,
    refreshPresets,
    memoryStep,
    cpuMax,
    adv,
    advGpu,
    advNativeGl,
    advAdb,
    advDirty,
    applying,
    pendingAdvanced,
    advProblems,
    advInit,
    advMark,
    setAdvNumber,
    clearAdv,
    setResolution,
    resolutionActive,
    portrait,
    resolutionPresets,
    setPortrait,
    setMemoryLimit,
    setMemoryHigh,
    setCpu,
    onRangeInput,
    memoryGiB,
    memoryLimitSlider,
    memoryHighSlider,
    cpuSlider,
  };
}

export type AdvancedSettings = ReturnType<typeof useAdvancedSettings>;
