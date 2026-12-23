import { createPortal } from "react-dom";
import { useLayoutEffect, useState } from "react";

/** 最上層開著的 <dialog>；toast 要畫進去，否則會被 modal 的頂層蓋住（同 TooltipLayer）。 */
function topDialog(): HTMLElement | null {
  const open = document.querySelectorAll<HTMLDialogElement>("dialog[open]");
  return open.length ? open[open.length - 1] : null;
}

export default function Toast({ text }: { text: string }) {
  const [container, setContainer] = useState<HTMLElement | null>(null);
  // 每則新訊息出現時才看一次：設定視窗開著時畫進設定視窗。
  useLayoutEffect(() => { setContainer(topDialog()); }, [text]);
  const node = <div className="toast" role="status" aria-live="polite">{text}</div>;
  return container?.isConnected ? createPortal(node, container) : node;
}
