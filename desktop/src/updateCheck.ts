import { invoke } from "@tauri-apps/api/core";

/** 後端 check_for_update 的回應：只有版本號，沒有任何使用資料。can_install＝這個版本能在 App 內直接更新。 */
export type UpdateView = { current: string; latest: string | null; newer: boolean; skipped: boolean; enabled: boolean; can_install?: boolean; error: string | null };

export const UPDATE_CHANGED = "shuotype-update-changed";

export const checkForUpdate = (force: boolean) => invoke<UpdateView>("check_for_update", { force });
