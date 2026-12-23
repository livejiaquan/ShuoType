import { useEffect, useLayoutEffect, useRef, type MouseEvent, type RefObject } from "react";

/** 點在 `<dialog>` 方框外（backdrop）才算；點到框內的空白處 target 也是 dialog 本身，要用座標分辨。 */
export function clickedOutside(event: MouseEvent<HTMLElement>): boolean {
  if (event.target !== event.currentTarget) return false;
  const bounds = event.currentTarget.getBoundingClientRect();
  return event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom;
}

type FocusTarget = HTMLElement | null | undefined | RefObject<HTMLElement | null>;

const resolveTarget = (target: FocusTarget) => target && "current" in target ? target.current : target;

/**
 * 確認類對話框：掛載後以 modal 打開；卸載時關閉，焦點回到開啟它的按鈕，
 * 按鈕已不在畫面上就回到 fallbackFocus。傳 ref 時在打開當下才讀元素。
 */
export function useModal(opener: FocusTarget, fallbackFocus?: FocusTarget) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    const trigger = resolveTarget(opener);
    const fallbackNode = resolveTarget(fallbackFocus);
    return () => { node?.close(); (trigger?.isConnected ? trigger : fallbackNode)?.focus(); };
  }, [opener, fallbackFocus]);
  return dialog;
}

/**
 * 從目前焦點打開的對話框：打開前記下焦點所在，卸載時關閉並把焦點還回去。
 * initialFocus：打開後改聚焦的元素（例如標題），不讓 showModal 預選第一個按鈕。
 */
export function useModalFromFocus(initialFocus?: RefObject<HTMLElement | null>) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const node = dialog.current;
    node?.showModal();
    initialFocus?.current?.focus();
    return () => { node?.close(); if (opener?.isConnected) opener.focus(); };
  }, [initialFocus]);
  return dialog;
}
