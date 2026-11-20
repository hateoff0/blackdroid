import type { ImageInfo } from "@/api/generated";

export function formatBytes(bytes: number): string {
  if (!bytes) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 10 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/// Installed system images grouped by id; a pair keeps the vendor id when it differs.
export function installedImageSets(images: ImageInfo[]): ImageInfo[] {
  return images.filter((image) => image.installed);
}
