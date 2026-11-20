import { invoke } from "@tauri-apps/api/core";
import type { DaemonStatus, InstanceList, InstanceSummary } from "./generated";

/// One generic bridge command: every daemon method is reached through the typed bindings.
export function rpc<T>(method: string, params?: unknown): Promise<T> {
  return invoke<T>("rpc", { method, params: params ?? null });
}

/// Tauri rejects `rpc` with the daemon's string error; keep local errors readable too.
export function errorText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value instanceof Error) return value.message;
  return JSON.stringify(value);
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
