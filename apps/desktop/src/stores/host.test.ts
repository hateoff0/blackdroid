import { beforeEach, expect, mock, test } from "bun:test";
import { createPinia, setActivePinia } from "pinia";

const invoke = mock(async () => ({ checks: [] }));
const rpc = mock(async () => ({}));

mock.module("@tauri-apps/api/core", () => ({ invoke }));
mock.module("@/api/daemon", () => ({
  rpc,
  errorText: (reason: unknown) => String(reason),
}));

const { useHostStore } = await import("./host");

beforeEach(() => {
  setActivePinia(createPinia());
  invoke.mockClear();
  rpc.mockClear();
  invoke.mockImplementation(async () => ({ checks: [] }));
  rpc.mockImplementation(async () => ({}));
});

test("a failed host load is not cached as loaded", async () => {
  invoke.mockImplementation(async () => {
    throw new Error("doctor down");
  });
  rpc.mockImplementation(async () => {
    throw new Error("daemon down");
  });

  const host = useHostStore();
  await host.load();
  expect(host.loaded).toBe(false);

  await host.load();
  expect(rpc).toHaveBeenCalledTimes(6);
});

test("a complete host load is cached", async () => {
  rpc.mockImplementation(async (method: string) => {
    if (method === "runtime.list") return { runtimes: [] };
    if (method === "image.view") return { images: [] };
    return {};
  });

  const host = useHostStore();
  await host.load();
  expect(host.loaded).toBe(true);

  await host.load();
  expect(rpc).toHaveBeenCalledTimes(3);
});
