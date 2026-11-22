import { expect, test } from "bun:test";
import { mergeWaydroidOptions } from "./instance-settings";

const base = {
  memory_limit_mib: 2048,
  width: 1280,
  height: 720,
  gpu_mode: "nvidia-prolapse" as const,
};

test("empty numeric fields fall back to the runtime default", () => {
  const merged = mergeWaydroidOptions(base, { width: "", height: "1080" }, "__auto__", false, true);
  expect(merged.width).toBeUndefined();
  expect(merged.height).toBe(1080);
  expect(merged.memory_limit_mib).toBe(2048);
  expect(merged.gpu_mode).toBeUndefined();
  expect(merged.adb).toBeUndefined();
});

test("the soft memory limit is capped at the hard limit", () => {
  const merged = mergeWaydroidOptions(
    base,
    { memory_limit_mib: "1024", memory_high_mib: "4096" },
    "__auto__",
    false,
    true,
  );
  expect(merged.memory_limit_mib).toBe(1024);
  expect(merged.memory_high_mib).toBe(1024);
});

test("disabled ADB and native GL are stored as explicit overrides", () => {
  const merged = mergeWaydroidOptions(base, {}, "nvidia-prolapse", true, false);
  expect(merged.native_gl).toBe(true);
  expect(merged.adb).toBe(false);
  expect(merged.gpu_mode).toBe("nvidia-prolapse");
});
