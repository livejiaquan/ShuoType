import { createPortal } from "react-dom";
import { useState, type ReactNode } from "react";
import { usePopover } from "./usePopover";

/** ⓘ 說明小視窗：沿用打字速度 popover 的樣式與定位，只放唯讀說明。 */
export default function InfoPopover({ label, children }: { label: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const { container, popup, trigger, position } = usePopover({ open, leftShift: 24, onOutside: () => setOpen(false) });
  return <span className="estimate-help" ref={container} onKeyDown={(event) => {
    if (event.key === "Escape" && open) { event.preventDefault(); event.stopPropagation(); setOpen(false); trigger.current?.focus(); }
  }}>
    <button className="text-button estimate-trigger" ref={trigger} aria-label={label} title={label} aria-expanded={open} onClick={() => setOpen(!open)}>ⓘ</button>
    {open && createPortal(<span ref={popup} style={position} className="typing-speed-popover info-popover" role="dialog" aria-label={label}>{children}</span>, document.body)}
  </span>;
}
