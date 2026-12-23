import { useEffect, useEffectEvent } from "react";

/** 辨識服務清單、金鑰或同意變了：各畫面重讀服務狀態。 */
export const STT_SERVICES_CHANGED = "stt-services-changed";

export function notifySttServicesChanged() {
  window.dispatchEvent(new Event(STT_SERVICES_CHANGED));
}

/** 在 effect 裡訂閱；回傳取消訂閱的函式，跟同一個 effect 的其他清理一起呼叫。 */
export function onSttServicesChanged(listener: () => void): () => void {
  window.addEventListener(STT_SERVICES_CHANGED, listener);
  return () => window.removeEventListener(STT_SERVICES_CHANGED, listener);
}

/** 元件掛載期間訂閱；callback 永遠用最新一次 render 的版本。 */
export function useSttServicesChanged(callback: () => void) {
  const changed = useEffectEvent(callback);
  useEffect(() => onSttServicesChanged(() => changed()), []);
}
