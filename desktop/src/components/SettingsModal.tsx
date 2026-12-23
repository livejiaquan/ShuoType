import { clickedOutside } from "../dialogs";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** Native modal dialog supplies focus containment and makes the background inert. */
export default function SettingsModal({ children, onClose, opener }: {
  children: ReactNode; onClose: () => void; opener: HTMLElement | null;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [closing, setClosing] = useState(false);
  const closeTimer = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    // showModal 會把焦點搶給第一個按鈕（右上 ×），畫焦點圈、跳「關閉」提示；macOS 設定視窗打開時不預選任何控制項。
    // 改給分類標題（本來就設了 autoFocus，讓 VoiceOver 先讀到在哪一頁）；頁面要聚焦的欄位會在之後的 effect 接手。
    (node?.querySelector<HTMLElement>('h1[tabindex="-1"]') ?? node)?.focus();
    return () => {
      window.clearTimeout(closeTimer.current);
      node?.close();
      if (opener?.isConnected) opener.focus();
    };
  }, [opener]);
  const close = () => {
    if (closing) return;
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) onClose();
    else {
      setClosing(true);
      closeTimer.current = window.setTimeout(onClose, 150);
    }
  };
  return <dialog ref={dialog} tabIndex={-1} className={`settings-modal no-drag ${closing ? "closing" : ""}`}
    aria-modal="true" aria-labelledby="settings-modal-title" role="dialog"
    onKeyDown={(event) => {
      if (event.key !== "Tab") return;
      const controls = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("button, a[href], input, select, textarea, summary, [tabindex]:not([tabindex='-1'])"))
        .filter((element) => !element.matches(":disabled, [hidden]") && element.getClientRects().length > 0);
      const first = controls[0];
      const last = controls[controls.length - 1];
      if (!first || !last) { event.preventDefault(); return; }
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    }}
    onCancel={(event) => { event.preventDefault(); close(); }}
    onClick={(event) => { if (clickedOutside(event)) close(); }}>
    <button className="settings-modal-close" aria-label="關閉設定" title="關閉" onClick={close}>×</button>
    {children}
  </dialog>;
}
