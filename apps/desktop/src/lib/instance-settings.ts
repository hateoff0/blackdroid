import type { WaydroidOptions } from "@/api/generated";
import type { MessageKey } from "./i18n";

/// A 1 GiB hard cap crashed system_server at boot; 2 GiB is the tested floor.
export const memoryMin = 2048;
export const memoryMax = 32768;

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

const advancedRules: Record<string, { min: number; max?: number }> = {
  width: { min: 1 },
  height: { min: 1 },
  lcd_density: { min: 72 },
  refresh_hz: { min: 1, max: 1000 },
  memory_limit_mib: { min: memoryMin },
  memory_high_mib: { min: memoryMin },
  cpu_limit: { min: 1 },
  pids_limit: { min: 1 },
  io_limit_mib: { min: 1 },
  data_size_mib: { min: 1 },
};

/// Numeric inputs hand back numbers; text fields hand back strings.
function text(value: string | number | undefined): string {
  return value == null ? "" : String(value).trim();
}

/// Present values must be integers inside their range, and the soft memory limit
/// can never exceed the hard one.
export function advancedProblems(values: Record<string, string | number>): MessageKey[] {
  const out: MessageKey[] = [];
  for (const [key, label] of instanceNumberFields) {
    const raw = text(values[key]);
    if (!raw) continue;
    const value = Number(raw);
    const rule = advancedRules[key];
    if (!rule) continue;
    if (!Number.isInteger(value) || value < rule.min || (rule.max != null && value > rule.max)) {
      out.push(label);
    }
  }
  const limit = Number(values.memory_limit_mib);
  const high = Number(values.memory_high_mib);
  if (
    text(values.memory_limit_mib) &&
    text(values.memory_high_mib) &&
    Number.isInteger(limit) &&
    Number.isInteger(high) &&
    high > limit &&
    !out.includes("instance.adv.memHigh")
  ) {
    out.push("instance.adv.memHigh");
  }
  return out;
}

/// Merge form values into the stored options. An empty field means "runtime default",
/// and the soft memory limit can never exceed the hard one.
export function mergeWaydroidOptions(
  base: WaydroidOptions,
  values: Record<string, string | number>,
  gpu: string,
  nativeGl: boolean,
  adb: boolean,
): WaydroidOptions {
  const result: Record<string, unknown> = { ...base };
  for (const [key] of instanceNumberFields) {
    if (!(key in values)) continue;
    const raw = text(values[key]);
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
