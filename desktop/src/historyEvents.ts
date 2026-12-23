export const HISTORY_CHANGED = "shuotype-history-changed";

/** `entryDeleted`：歷史頁刪了一筆、自己已經更新清單；其他畫面（主視窗橫幅、首頁統計）照一般變動重讀。 */
export function notifyHistoryChanged(cleared = false, entryDeleted = false) {
  window.dispatchEvent(new CustomEvent(HISTORY_CHANGED, { detail: { cleared, entryDeleted } }));
}

export function historyWasCleared(event: Event): boolean {
  return (event as CustomEvent<{ cleared?: boolean }>).detail?.cleared === true;
}

export function historyEntryWasDeleted(event: Event): boolean {
  return (event as CustomEvent<{ entryDeleted?: boolean }>).detail?.entryDeleted === true;
}
