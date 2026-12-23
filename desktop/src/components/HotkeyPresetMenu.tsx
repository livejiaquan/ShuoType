import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Hotkey } from "../ui";

export default function HotkeyPresetMenu({ label, presets, disabled, onSelect }: {
  label: string; presets: { value: string; label: string; current?: boolean }[]; disabled: boolean;
  onSelect: (value: string) => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const container = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!open || !menu.current || !button.current) return;
    const node = menu.current;
    const trigger = button.current;
    const scroller = trigger.closest(".settings-scroll");
    node.showPopover?.();
    const position = () => {
      const anchor = trigger.getBoundingClientRect();
      const bounds = scroller?.getBoundingClientRect();
      const top = Math.max(0, bounds?.top ?? 0) + 6;
      const bottom = Math.min(window.innerHeight, bounds?.bottom ?? window.innerHeight) - 6;
      const above = Math.max(0, anchor.top - top - 5);
      const below = Math.max(0, bottom - anchor.bottom - 5);
      node.style.maxHeight = `${Math.max(above, below)}px`;
      const height = node.getBoundingClientRect().height;
      const upwards = below < height && above > below;
      node.style.maxHeight = `${upwards ? above : below}px`;
      node.style.top = `${upwards ? anchor.top - 5 - node.getBoundingClientRect().height : anchor.bottom + 5}px`;
      const left = Math.max(6, bounds?.left ?? 6);
      const right = Math.min(window.innerWidth - 6, bounds?.right ?? window.innerWidth - 6);
      node.style.left = `${Math.max(left, Math.min(anchor.right, right) - node.getBoundingClientRect().width)}px`;
    };
    const onScroll = () => {
      const anchor = trigger.getBoundingClientRect();
      const bounds = scroller?.getBoundingClientRect();
      if (bounds && (anchor.top < bounds.top || anchor.bottom > bounds.bottom)) setOpen(false);
      else position();
    };
    position();
    scroller?.addEventListener("scroll", onScroll);
    window.addEventListener("resize", position);
    return () => {
      node.hidePopover?.();
      scroller?.removeEventListener("scroll", onScroll);
      window.removeEventListener("resize", position);
    };
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => { if (!container.current?.contains(event.target as Node)) setOpen(false); };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  const close = () => { setOpen(false); button.current?.focus(); };
  return <div className="hotkey-preset-menu" ref={container}
    onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node)) setOpen(false); }}
    onKeyDown={(event) => {
      if (event.key === "Escape" && open) { event.preventDefault(); event.stopPropagation(); close(); }
      if (["ArrowDown", "ArrowUp"].includes(event.key)) {
        event.preventDefault(); setOpen(true);
        requestAnimationFrame(() => {
          const items = Array.from(container.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
          const current = items.indexOf(document.activeElement as HTMLButtonElement);
          items[(current + (event.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
        });
      }
    }}>
    <button ref={button} className="btn hotkey-preset-trigger" aria-haspopup="menu" aria-expanded={open} aria-label={`${label}快捷鍵預設`} title="常用組合" disabled={disabled} onClick={() => setOpen(!open)}><svg width="9" height="6" viewBox="0 0 9 6" aria-hidden="true"><path d="M1 1l3.5 4L8 1" stroke="currentColor" strokeWidth="1.5" fill="none" strokeLinecap="round" strokeLinejoin="round" /></svg></button>
    {open && <div ref={menu} popover="manual" className="hotkey-preset-options" role="menu" aria-label={`${label}快捷鍵預設`}>
      {presets.map((preset) => <button key={preset.value} role="menuitem" aria-current={preset.current ? "true" : undefined} aria-label={preset.label} onClick={() => {
        close(); void onSelect(preset.value).finally(() => button.current?.focus());
      }}><span className="hotkey-preset-check" aria-hidden="true">{preset.current ? "✓" : ""}</span>{preset.value ? <Hotkey combo={preset.value} symbols /> : preset.label}</button>)}
    </div>}
  </div>;
}
