import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";

/** 後端 `update-install` 事件：App 內更新目前做到哪一步。 */
export type InstallProgress =
  | { phase: "checking" | "installing" | "waiting" | "restarting" }
  | { phase: "downloading"; downloaded: number; total: number | null };

export type InstallState =
  | { status: "idle" }
  | { status: "running"; progress: InstallProgress }
  | { status: "failed"; code: string; message: string };

// 首頁橫幅與關於頁看同一份狀態：在其中一頁按了更新，切到另一頁也看得到進度。
let state: InstallState = { status: "idle" };
const listeners = new Set<() => void>();
const set = (next: InstallState) => { state = next; listeners.forEach((notify) => notify()); };

export function installLabel(progress: InstallProgress): string {
  switch (progress.phase) {
    case "checking": return "準備下載…";
    case "downloading":
      return progress.total
        ? `下載中 ${Math.min(100, Math.floor((progress.downloaded * 100) / progress.total))}%`
        : `下載中 ${(progress.downloaded / 1024 / 1024).toFixed(1)} MB`;
    case "installing": return "安裝中…";
    case "waiting": return "聽寫結束後重新啟動";
    case "restarting": return "重新啟動中…";
  }
}

/** 開始 App 內更新。成功後 App 會自己重新啟動，畫面停在最後一個進度。 */
export async function installUpdate(): Promise<void> {
  if (state.status === "running") return;
  set({ status: "running", progress: { phase: "checking" } });
  let unlisten = () => {};
  try {
    unlisten = await listen<InstallProgress>("update-install", (event) => {
      if (state.status === "running") set({ status: "running", progress: event.payload });
    });
    await invoke("install_update");
    set({ status: "running", progress: { phase: "restarting" } });
  } catch (reason) {
    unlisten();
    const failure = reason as { code?: unknown; message?: unknown } | null;
    set({
      status: "failed",
      code: typeof failure?.code === "string" ? failure.code : "failed",
      message: typeof failure?.message === "string" ? failure.message : "更新沒有完成。請稍後再試，也可以到下載頁手動下載。",
    });
  }
}

/** 收起失敗訊息，回到「有新版」的提示。 */
export const resetInstall = () => set({ status: "idle" });

export const useInstallState = () => useSyncExternalStore(
  (notify) => { listeners.add(notify); return () => { listeners.delete(notify); }; },
  () => state,
);

/** 失敗後還能做什麼：再試一次、改到下載頁，或兩者都不適用（要先把 App 搬到「應用程式」）。 */
export function failureActions(code: string): { retry: boolean; downloadPage: boolean } {
  if (code === "busy" || code === "in_progress") return { retry: true, downloadPage: false };
  if (code === "location") return { retry: false, downloadPage: false };
  if (code === "network" || code === "permission" || code === "failed") return { retry: true, downloadPage: true };
  return { retry: false, downloadPage: true };
}
