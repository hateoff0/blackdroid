import { rpc } from "@/api/daemon";
import type { InstanceLiveStatus, WaydroidOptions } from "@/api/generated";

/// `instance.prepare` replaces the waydroid section as a whole, so a caller that only
/// changes the mode or scale must send the stored options back unchanged.
export async function currentWaydroid(
  name: string,
  status: InstanceLiveStatus | null,
): Promise<WaydroidOptions> {
  if (status?.waydroid) return status.waydroid;
  const live = await rpc<InstanceLiveStatus>("instance.status", {
    name,
    pointer: false,
  });
  return live.waydroid ?? {};
}
