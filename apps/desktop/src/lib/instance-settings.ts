import type { WaydroidOptions } from "@/api/generated";

/// Editable numeric waydroid options, in form order, with their i18n labels.
export const instanceNumberFields = [
  ["width", "instance.adv.width"],
  ["height", "instance.adv.height"],
  ["lcd_density", "instance.adv.density"],
  ["refresh_hz", "instance.adv.refresh"],
  ["memory_limit_mib", "instance.adv.mem"],
  ["memory_high_mib", "instance.adv.memHigh"],
  ["cpu_limit", "instance.adv.cpu"],
  ["pids_limit", "instance.adv.pids"],
  ["io_limit_mib", "instance.adv.io"],
  ["data_size_mib", "instance.adv.data"],
] as const;

/// Merge form values into the stored options. An empty field means "runtime default",
/// and the soft memory limit can never exceed the hard one.
export function mergeWaydroidOptions(
  base: WaydroidOptions,
  values: Record<string, string>,
  gpu: string,
  nativeGl: boolean,
  adb: boolean,
): WaydroidOptions {
  const result: Record<string, unknown> = { ...base };
  for (const [key] of instanceNumberFields) {
    if (!(key in values)) continue;
    const raw = values[key]?.trim();
    if (raw) result[key] = Number(raw);
    else delete result[key];
  }
  const limit = result.memory_limit_mib as number | undefined;
  const high = result.memory_high_mib as number | undefined;
  if (limit != null && high != null && high > limit) result.memory_high_mib = limit;
  if (gpu === "__auto__") delete result.gpu_mode;
  else result.gpu_mode = gpu;
  if (nativeGl) result.native_gl = true;
  else delete result.native_gl;
  if (adb) delete result.adb;
  else result.adb = false;
  return result as WaydroidOptions;
}
