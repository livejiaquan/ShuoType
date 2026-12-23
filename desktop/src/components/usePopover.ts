import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";

/**
 * ⓘ 小視窗共用的定位與點外面判斷：開著時跟著視窗縮放、捲動重新定位，
 * 點在按鈕容器與視窗以外就呼叫 onOutside。
 * leftShift：視窗左緣相對按鈕往左移多少；relayout 變了也重新定位（內容高度會變時用）。
 */
export function usePopover({ open, leftShift, onOutside, relayout }: {
  open: boolean; leftShift: number; onOutside: () => void; relayout?: unknown;
}) {
  const container = useRef<HTMLSpanElement>(null);
  const popup = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const [position, setPosition] = useState({ top: 24, left: 24 });
  const outsideEvent = useEffectEvent(onOutside);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (!container.current?.contains(event.target as Node) && !popup.current?.contains(event.target as Node)) outsideEvent();
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  useLayoutEffect(() => {
    if (!open) return;
    const place = () => {
      const anchor = trigger.current?.getBoundingClientRect();
      const bounds = popup.current?.getBoundingClientRect();
      if (!anchor || !bounds) return;
      const top = anchor.bottom + bounds.height + 12 <= window.innerHeight ? anchor.bottom + 8 : Math.max(24, anchor.top - bounds.height - 8);
      setPosition({ top, left: Math.max(24, Math.min(anchor.left - leftShift, window.innerWidth - bounds.width - 24)) });
    };
    place(); window.addEventListener("resize", place); window.addEventListener("scroll", place, true);
    return () => { window.removeEventListener("resize", place); window.removeEventListener("scroll", place, true); };
  }, [open, leftShift, relayout]);
  return { container, popup, trigger, position };
}
