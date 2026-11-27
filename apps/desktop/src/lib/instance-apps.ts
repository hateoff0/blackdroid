import { rpc } from "@/api/daemon";
import type { AdbOutput } from "@/api/generated";

/// Installed third-party packages, newest list from `pm list packages -3`.
export async function listApps(name: string): Promise<{ apps: string[]; failed: boolean }> {
  const result = await rpc<AdbOutput>("adb.shell", {
    name,
    args: ["pm", "list", "packages", "-3"],
    timeout_secs: 20,
  });
  return {
    apps: parsePackages(result.output),
    failed: result.timed_out || result.exit_code !== 0,
  };
}

export function parsePackages(output: string): string[] {
  return output
    .split("\n")
    .map((line) => line.trim().replace(/^package:/, ""))
    .filter(Boolean)
    .sort();
}
