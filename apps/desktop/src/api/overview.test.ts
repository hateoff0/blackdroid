import { expect, test } from "bun:test";
import type { InstanceSummary } from "./generated";
import { summarize } from "./overview";

function instance(name: string, state: InstanceSummary["state"], window?: InstanceSummary["window"]): InstanceSummary {
  return {
    id: name,
    name,
    state,
    display_mode: "shell",
    display_scale: "stretch",
    adb_port: 0,
    window,
    translator: "none",
  };
}

test("a detached window is still a running instance", () => {
  expect(summarize([instance("a", "running", "open"), instance("b", "running", "detached")])).toEqual({
    running: 2,
    detached: 1,
  });
});

test("stopped and headless instances are not detached", () => {
  expect(summarize([instance("a", "stopped"), instance("b", "running", "headless")])).toEqual({
    running: 1,
    detached: 0,
  });
});
