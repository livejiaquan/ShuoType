import { useEffect, useRef, useState } from "react";
import { IconHelp } from "../ui";

/** 側欄左下「說明」：快捷鍵設定與回報問題。使用說明網址備妥後再加入選單。 */
export default function HelpMenu({ onShortcuts, onReport }: { onShortcuts: () => void; onReport: () => void }) {
  // "keyboard"：用 Enter／空白鍵打開，先選第一項；"pointer"：滑鼠打開，不預選（同 macOS 選單）。
  const [open, setOpen] = useState<false | "keyboard" | "pointer">(false);
  const container = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    // 滑鼠打開時焦點放在選單本身（不畫焦點底色），Esc 與上下鍵照樣能用。
    if (open === "keyboard") menu.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    else menu.current?.focus();
    const outside = (event: PointerEvent) => { if (!container.current?.contains(event.target as Node)) setOpen(false); };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  // 先把焦點還給 ? 按鈕再開視窗：視窗關閉後焦點回到這裡，而不是回到已經消失的選單項目。
  const choose = (action: () => void) => { setOpen(false); trigger.current?.focus(); action(); };
  return <div className="help-menu" ref={container} onBlur={(event) => {
    // Tab 到選單外就收起；點空白處（沒有新焦點）交給上面的 pointerdown 處理。
    const next = event.relatedTarget as Node | null;
    if (open && next && !container.current?.contains(next)) setOpen(false);
  }} onKeyDown={(event) => {
    if (!open) return;
    if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setOpen(false); trigger.current?.focus(); }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const items = Array.from(menu.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
      const current = items.indexOf(document.activeElement as HTMLButtonElement);
      const down = event.key === "ArrowDown";
      const next = current < 0 ? (down ? 0 : items.length - 1) : (current + (down ? 1 : items.length - 1)) % items.length;
      items[next]?.focus();
    }
  }}>
    <button ref={trigger} className="sidebar-icon no-drag" aria-label="說明" title="說明" aria-haspopup="menu" aria-expanded={!!open} onClick={(event) => setOpen(open ? false : event.detail === 0 ? "keyboard" : "pointer")}><IconHelp /></button>
    {open && <div ref={menu} className="help-menu-options" role="menu" aria-label="說明" tabIndex={-1}>
      <button role="menuitem" onClick={() => choose(onShortcuts)}>快捷鍵設定</button>
      <button role="menuitem" onClick={() => choose(onReport)}>回報問題…</button>
    </div>}
  </div>;
}
