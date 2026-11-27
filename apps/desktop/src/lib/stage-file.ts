import { invoke } from "@tauri-apps/api/core";

/// Stage a browser `File` in the launcher's upload directory so a Tauri command can
/// read it, then remove the staged copy once the command finishes.
export async function stageFile(file: File): Promise<string> {
  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
  return invoke<string>("save_upload_b64", {
    name: file.name,
    data: dataUrl.slice(dataUrl.indexOf(",") + 1),
  });
}

export async function stageFileCleanup(staged: string): Promise<void> {
  try {
    await invoke("read_file_b64", { path: staged });
  } catch {
    // The staged file is best-effort to remove.
  }
}
