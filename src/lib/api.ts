import type { AppConfig, Snapshot } from "../types";
import {
  previewCleanup,
  previewDeleteSecret,
  previewDrain,
  previewEvict,
  previewPause,
  previewRestart,
  previewResume,
  previewSaveConfig,
  previewSetSecret,
  previewSnapshot,
  previewSync,
} from "./mock";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  return tauriInvoke<T>(command, args);
}

export async function getSnapshot(): Promise<Snapshot> {
  if (!isTauri()) return previewSnapshot();
  return invoke<Snapshot>("snapshot");
}

export async function saveConfig(config: AppConfig): Promise<Snapshot> {
  if (!isTauri()) return previewSaveConfig(config);
  return invoke<Snapshot>("save_config", { config });
}

export async function pauseRunners(): Promise<Snapshot> {
  if (!isTauri()) return previewPause();
  return invoke<Snapshot>("pause");
}

export async function resumeRunners(): Promise<Snapshot> {
  if (!isTauri()) return previewResume();
  return invoke<Snapshot>("resume");
}

export async function emergencyDrain(): Promise<Snapshot> {
  if (!isTauri()) return previewDrain();
  return invoke<Snapshot>("emergency_drain");
}

export async function syncNow(): Promise<Snapshot> {
  if (!isTauri()) return previewSync();
  return invoke<Snapshot>("sync_now");
}

export async function restartWorker(id: string): Promise<Snapshot> {
  if (!isTauri()) return previewRestart(id);
  return invoke<Snapshot>("restart_worker", { id });
}

export async function evictCache(paths: string[]): Promise<Snapshot> {
  if (!isTauri()) return previewEvict(paths);
  return invoke<Snapshot>("evict_cache", { paths });
}

export async function cleanupCache(): Promise<Snapshot> {
  if (!isTauri()) return previewCleanup();
  return invoke<Snapshot>("cleanup_cache");
}

export async function setSecret(account: string, value: string): Promise<Snapshot> {
  if (!isTauri()) return previewSetSecret(account);
  return invoke<Snapshot>("set_secret", { account, value });
}

export async function deleteSecret(account: string): Promise<Snapshot> {
  if (!isTauri()) return previewDeleteSecret(account);
  return invoke<Snapshot>("delete_secret", { account });
}

export async function listenSnapshot(onSnapshot: (snapshot: Snapshot) => void): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<Snapshot>("snapshot", (event) => onSnapshot(event.payload));
  return unlisten;
}
