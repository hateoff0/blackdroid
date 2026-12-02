import { beforeEach, expect, mock, test } from "bun:test";
import { createPinia, setActivePinia } from "pinia";
import type { UpdateCheck } from "@/api/updates";

const report: UpdateCheck = {
  up_to_date: false,
  runtimes: [
    {
      installed: "blackdroid-mesa-0.1.0",
      available: "blackdroid-mesa-0.2.0",
      default: true,
      instances: 1,
      commands: [],
    },
  ],
  images: [
    {
      installed: "official-old",
      available: "official-new",
      android: "13",
      variant: "VANILLA",
      used_by: ["android"],
      commands: [],
    },
  ],
  errors: [],
};

const invoke = mock(async () => report);

mock.module("@tauri-apps/api/core", () => ({ invoke, isTauri: () => true }));
mock.module("@/api/daemon", () => ({
  errorText: (reason: unknown) =>
    reason instanceof Error ? reason.message : String(reason),
}));

const { useUpdatesStore } = await import("./updates");

beforeEach(() => {
  setActivePinia(createPinia());
  invoke.mockClear();
  invoke.mockImplementation(async () => report);
});

test("a manual check refreshes the catalog and stores the report", async () => {
  const updates = useUpdatesStore();
  await updates.check(true);
  expect(invoke).toHaveBeenCalledWith("check_updates", { refresh: true });
  expect(updates.count).toBe(2);
  expect(updates.error).toBeNull();
  expect(updates.checkedAt).not.toBeNull();
});

test("the automatic check runs at most once per session", async () => {
  const updates = useUpdatesStore();
  await updates.autoCheck();
  await updates.autoCheck();
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("check_updates", { refresh: false });
});

test("a failed check keeps the last report and exposes the error", async () => {
  const updates = useUpdatesStore();
  await updates.check();
  invoke.mockImplementation(async () => {
    throw new Error("daemon down");
  });
  await updates.check(true);
  expect(updates.error).toBe("daemon down");
  expect(updates.count).toBe(2);
});
