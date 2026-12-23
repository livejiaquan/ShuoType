import type { DictationEvent, PendingResult } from "./types";

/**
 * 主視窗 toast 只在視窗可見時顯示（SPEC D19）：主視窗通常隱藏，1.8 秒的 toast
 * 不能當成唯一載體；看不見時什麼都不畫，膠囊與歷史列才是主載體。
 */
export function toastAllowed(visibility: DocumentVisibilityState): boolean {
  return visibility === "visible";
}

/**
 * A terminal STT failure must not reuse an older pending result in the banner.
 * A successful paste or cancellation, however, must leave an older queued
 * recovery visible until the user handles it.
 */
export function visiblePendingResult(
  pending: PendingResult | null,
  event: DictationEvent | null,
): PendingResult | null {
  if (!pending) return null;
  if (!event || event.phase === "processing") {
    return event?.phase === "processing" ? null : pending;
  }
  if (event.recovery_available) return pending;
  return event.outcome === "pasted" || event.outcome === "cancelled" ? pending : null;
}
