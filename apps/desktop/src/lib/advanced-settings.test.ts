import { expect, test } from "bun:test";
import { effectScope, nextTick, ref } from "vue";
import type { InstanceLiveStatus } from "@/api/generated";
import { useAdvancedSettings } from "./advanced-settings";

const stopped: InstanceLiveStatus = {
  id: "work",
  state: "stopped",
  boot_completed: false,
  adb_port: 0,
  display_mode: "shell",
};

function setup(status: InstanceLiveStatus | null = null) {
  const statusRef = ref<InstanceLiveStatus | null>(status);
  const scope = effectScope();
  const settings = scope.run(() => useAdvancedSettings(statusRef))!;
  return { statusRef, settings, stop: () => scope.stop() };
}

test("init mirrors stored options and shows the shell defaults", () => {
  const { settings, stop } = setup({
    ...stopped,
    waydroid: {
      width: 1920,
      height: 1080,
      refresh_hz: 90,
      memory_limit_mib: 4096,
      gpu_mode: "mesa",
      native_gl: true,
      adb: false,
    },
  });
  expect(settings.adv.width).toBe("1920");
  expect(settings.adv.height).toBe("1080");
  expect(settings.adv.refresh_hz).toBe("90");
  expect(settings.advGpu.value).toBe("mesa");
  expect(settings.advNativeGl.value).toBe(true);
  expect(settings.advAdb.value).toBe(false);
  expect(settings.advDirty.value).toBe(false);

  settings.advInit();
  expect(settings.adv.width).toBe("1920");
  stop();
});

test("a shell instance without a fixed display shows its 1280x720 default", () => {
  const { settings, stop } = setup(stopped);
  expect(settings.adv.width).toBe("1280");
  expect(settings.adv.height).toBe("720");
  expect(settings.adv.refresh_hz).toBe("60");
  stop();
});

test("edits mark the form dirty and cancel restores the stored values", () => {
  const { settings, stop } = setup(stopped);
  settings.setResolution(1600, 900);
  expect(settings.advDirty.value).toBe(true);
  expect(settings.advProblems.value).toEqual([]);

  settings.advInit();
  expect(settings.advDirty.value).toBe(false);
  expect(settings.adv.width).toBe("1280");
  stop();
});

test("portrait swaps width and height", () => {
  const { settings, stop } = setup(stopped);
  settings.setResolution(1920, 1080);
  settings.setPortrait(true);
  expect(settings.adv.width).toBe("1080");
  expect(settings.adv.height).toBe("1920");
  expect(settings.portrait.value).toBe(true);
  expect(settings.resolutionActive(1080, 1920)).toBe(true);

  settings.setPortrait(false);
  expect(settings.adv.width).toBe("1920");
  expect(settings.adv.height).toBe("1080");
  stop();
});

test("memory stays inside its bounds and the soft limit never exceeds the hard one", () => {
  const { settings, stop } = setup(stopped);
  settings.setMemoryLimit(1024);
  expect(settings.adv.memory_limit_mib).toBe("2048");

  settings.setMemoryHigh(8192);
  expect(settings.adv.memory_high_mib).toBe("2048");

  settings.setMemoryLimit(4096);
  settings.setMemoryHigh(8192);
  expect(settings.adv.memory_high_mib).toBe("4096");

  settings.setMemoryLimit(2048);
  expect(settings.adv.memory_high_mib).toBe("2048");

  settings.setMemoryLimit(65536);
  expect(settings.adv.memory_limit_mib).toBe("32768");
  stop();
});

test("cpu stays within the host core range", () => {
  const { settings, stop } = setup(stopped);
  settings.setCpu(0);
  expect(settings.adv.cpu_limit).toBe("1");
  settings.setCpu(10_000);
  expect(settings.adv.cpu_limit).toBe(String(settings.cpuMax));
  stop();
});

test("auto clears a field and memory is shown in GiB", () => {
  const { settings, stop } = setup(stopped);
  settings.setAdvNumber("memory_limit_mib", 3072);
  expect(settings.memoryGiB(settings.adv.memory_limit_mib)).toBe("3 GiB");

  settings.clearAdv("memory_limit_mib");
  expect(settings.adv.memory_limit_mib).toBe("");
  expect(settings.advDirty.value).toBe(true);
  stop();
});

test("invalid values surface their field labels", () => {
  const { settings, stop } = setup(stopped);
  settings.adv.width = "0";
  settings.adv.refresh_hz = "1001";
  expect(settings.advProblems.value).toEqual(["instance.adv.width", "instance.adv.refresh"]);
  stop();
});

test("a status refresh replaces the form unless it has unsaved edits", async () => {
  const { statusRef, settings, stop } = setup(stopped);
  statusRef.value = { ...stopped, waydroid: { width: 1600, height: 900 } };
  await nextTick();
  expect(settings.adv.width).toBe("1600");

  settings.setResolution(1024, 576);
  statusRef.value = { ...stopped, waydroid: { width: 2560, height: 1440 } };
  await nextTick();
  expect(settings.adv.width).toBe("1024");
  stop();
});
