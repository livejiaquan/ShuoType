import { createPortal } from "react-dom";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

const DELAY_MS = 350;
const GAP = 6;

type Tip = { text: string; anchor: DOMRect; container: HTMLElement };

/**
 * ShuoType 的 WebView 不會顯示原生 title 提示。這一層接手所有帶 title 的元素：
 * 第一次 hover 時把 title 搬到 data-tooltip（避免瀏覽器預覽時出現兩個提示），停留後畫自己的提示框。
 * hover 期間文字變了（例如側欄狀態從「待命中」變「錄音中」），提示框與 aria-description 跟著換。
 * 在 <dialog> 裡的元素，提示框畫進該 dialog，才不會被頂層視窗蓋住。
 */
// 由這一層補上的 aria-description：之後 title 換字時要一起更新；元素自己帶的不動。
const ownedDescriptions = new WeakSet<Element>();

/** 把 title 搬到 data-tooltip，並用 aria-description 補回 VoiceOver 讀得到的說明。 */
function migrateTitle(target: Element) {
  const title = target.getAttribute("title");
  if (title === null) return;
  target.setAttribute("data-tooltip", title);
  target.removeAttribute("title");
  const owned = ownedDescriptions.has(target);
  if (owned || (!target.hasAttribute("aria-description") && !target.hasAttribute("aria-describedby"))) {
    target.setAttribute("aria-description", title);
    ownedDescriptions.add(target);
  }
}

/** 按鈕的選單已打開（aria-expanded）就不畫提示，免得蓋住選項；macOS 選單打開時也不顯示提示。 */
const menuOpen = (target: Element) => target.getAttribute("aria-expanded") === "true";

export default function TooltipLayer() {
  const [tip, setTip] = useState<Tip | null>(null);
  const [position, setPosition] = useState({ left: -9999, top: -9999 });
  const bubble = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let timer = 0;
    let current: Element | null = null;
    // 目前畫出來的提示框文字；null 表示還在計時或沒有提示框。
    let shown: string | null = null;
    // 盯住 current 的 title／data-tooltip：hover 期間 React 換了文字，提示框與 aria-description 跟著換。
    const watcher = typeof MutationObserver === "undefined" ? null : new MutationObserver(() => {
      const target = current;
      if (!target) return;
      migrateTitle(target);
      const text = menuOpen(target) ? "" : target.getAttribute("data-tooltip")?.trim() ?? "";
      if (shown === null || text === shown) return;
      if (!text) { shown = null; setTip(null); return; }
      shown = text;
      setTip((tip) => tip && { ...tip, text, anchor: target.getBoundingClientRect() });
    });
    const watch = (target: Element | null) => {
      watcher?.disconnect();
      if (target) watcher?.observe(target, { attributes: true, attributeFilter: ["title", "data-tooltip", "aria-expanded"] });
    };
    // 清掉 current：捲動或點擊後滑鼠只要再動一下（mousemove）就重新計時，不必移出再移入。
    const hide = () => { window.clearTimeout(timer); current = null; shown = null; watch(null); setTip(null); };
    const arm = (target: Element | null, delay: number) => {
      if (target === current) return;
      window.clearTimeout(timer);
      shown = null;
      setTip(null);
      current = target;
      watch(target);
      if (!target) return;
      migrateTitle(target);
      if (!target.getAttribute("data-tooltip")?.trim()) return;
      timer = window.setTimeout(() => {
        if (current !== target || !target.isConnected || menuOpen(target)) return;
        // 計時期間文字可能已經換過：畫出來時才讀最新的字。
        const text = target.getAttribute("data-tooltip")?.trim();
        if (!text) return;
        const container = (target.closest("dialog[open]") as HTMLElement | null) ?? document.body;
        shown = text;
        setTip({ text, anchor: target.getBoundingClientRect(), container });
      }, delay);
    };
    const over = (event: MouseEvent) => arm((event.target as Element | null)?.closest?.("[title],[data-tooltip]") ?? null, DELAY_MS);
    // 鍵盤使用者 Tab 到元素也要看得到提示（只對聚焦到的元素本身，不含子元素）。
    // 只認 Tab 移過來的焦點：關掉選單或對話框時程式把焦點還給按鈕，不該跳提示（macOS 也不會）。
    let tabbing = false;
    const focusIn = (event: FocusEvent) => {
      const target = event.target as Element | null;
      const titled = target?.matches?.("[title],[data-tooltip]") ? target : null;
      if (titled && !tabbing) { migrateTitle(titled); return; }
      arm(titled, DELAY_MS);
    };
    const focusOut = () => { if (current && !current.matches(":hover")) hide(); };
    const key = (event: KeyboardEvent) => {
      tabbing = event.key === "Tab";
      if (!tabbing) hide();
    };
    const pointer = () => { tabbing = false; hide(); };
    document.addEventListener("mouseover", over, true);
    document.addEventListener("mousemove", over, true);
    document.addEventListener("focusin", focusIn, true);
    document.addEventListener("focusout", focusOut, true);
    document.addEventListener("mousedown", pointer, true);
    document.addEventListener("keydown", key, true);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("blur", hide);
    return () => {
      window.clearTimeout(timer);
      watcher?.disconnect();
      document.removeEventListener("mouseover", over, true);
      document.removeEventListener("mousemove", over, true);
      document.removeEventListener("focusin", focusIn, true);
      document.removeEventListener("focusout", focusOut, true);
      document.removeEventListener("mousedown", pointer, true);
      document.removeEventListener("keydown", key, true);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("blur", hide);
    };
  }, []);
  useLayoutEffect(() => {
    if (!tip || !bubble.current) return;
    const size = bubble.current.getBoundingClientRect();
    const above = tip.anchor.top - size.height - GAP;
    const top = above >= 8 ? above : tip.anchor.bottom + GAP;
    const centered = tip.anchor.left + tip.anchor.width / 2 - size.width / 2;
    setPosition({ top, left: Math.max(8, Math.min(centered, window.innerWidth - size.width - 8)) });
  }, [tip]);
  if (!tip) return null;
  return createPortal(<div ref={bubble} className="app-tooltip" role="tooltip" style={position}>{tip.text}</div>, tip.container);
}
