import type { InstanceSummary } from "./generated";

export type Overview = { running: number; detached: number };

/// Header counters; a detached instance is still running, so it counts in both.
export function summarize(instances: InstanceSummary[]): Overview {
  return instances.reduce(
    (overview, instance) => {
      if (instance.state === "running") overview.running += 1;
      if (instance.window === "detached") overview.detached += 1;
      return overview;
    },
    { running: 0, detached: 0 },
  );
}
