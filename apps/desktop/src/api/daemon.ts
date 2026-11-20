import { invoke } from "@tauri-apps/api/core";
import type { DaemonStatus, InstanceList, InstanceSummary } from "./generated";

/// One generic bridge command: every daemon method is reached through the typed bindings.
export function rpc<T>(method: string, params?: unknown): Promise<T> {
  return invoke<T>("rpc", { method, params: params ?? null });
}

export async function loadOverview(): Promise<{
  daemon: DaemonStatus;
  instances: InstanceSummary[];
}> {
  const [daemon, list] = await Promise.all([
    rpc<DaemonStatus>("daemon.status"),
    rpc<InstanceList>("instance.list"),
  ]);
  return { daemon, instances: list.instances };
}
