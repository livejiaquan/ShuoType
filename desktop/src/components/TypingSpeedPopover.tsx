import { invoke } from "@tauri-apps/api/core";
import { createPortal } from "react-dom";
import { useEffect, useRef, useState } from "react";
import { usePopover } from "./usePopover";

export default function TypingSpeedPopover({ value, onSaved }: { value: number; onSaved: (value: number) => void }) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(String(value));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  // 進行中的儲存：Enter、失焦、點外面可能同時觸發，共用同一個請求。
  const inflight = useRef<Promise<boolean> | null>(null);
  // 最後確定存好的值：父層還沒重繪前，再按一次也不會重送。
  const committed = useRef(value);
  // Esc 取消時焦點回到按鈕會讓輸入框失焦；這次失焦不能把剛取消的值存進去。
  const cancelling = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { setDraft(String(value)); committed.current = value; }, [value]);
  const save = (): Promise<boolean> => {
    if (inflight.current) return inflight.current;
    const next = Number(draft);
    if (!draft.trim() || !Number.isFinite(next) || next < 1 || next > 1000) { setError("打字速度需介於 1–1000 字／分鐘"); return Promise.resolve(false); }
    if (next === committed.current) return Promise.resolve(true);
    setBusy(true); setError("");
    const request = invoke("set_typing_speed_cpm", { value: next })
      .then(() => { committed.current = next; onSaved(next); return true; })
      .catch(() => { setError("無法儲存打字速度，請重試。"); return false; })
      .finally(() => { inflight.current = null; setBusy(false); });
    inflight.current = request;
    return request;
  };
  // 關閉前先存；存不進去就留著視窗顯示錯誤，不讓使用者以為改好了。
  const commit = async (returnFocus: boolean) => {
    if (!(await save())) return;
    setOpen(false);
    if (returnFocus) trigger.current?.focus();
  };
  const cancel = () => {
    cancelling.current = true;
    setDraft(String(committed.current)); setError(""); setOpen(false);
    trigger.current?.focus();
    cancelling.current = false;
  };
  useEffect(() => { if (open) input.current?.focus({preventScroll:true}); }, [open]);
  // 錯誤訊息或「儲存中…」出現時視窗變高，要重新定位。
  const { container, popup, trigger, position } = usePopover({ open, leftShift: 120, onOutside: () => void commit(false), relayout: `${busy}|${error}` });
  return <span className="estimate-help" ref={container} onKeyDown={(event) => {
    if (event.key === "Escape" && open) { event.preventDefault(); event.stopPropagation(); cancel(); }
  }}>
    <button className="text-button estimate-trigger" ref={trigger} aria-label="節省時間怎麼算與打字速度" title="節省時間怎麼算" aria-expanded={open} onClick={() => { if (open) void commit(true); else setOpen(true); }}>ⓘ</button>
    {open && createPortal(<span ref={popup} style={position} className="typing-speed-popover" role="dialog" aria-label="節省時間估算">
      <span>估算方式：同樣的字數用你的打字速度打完的時間，減去實際說話的時間。</span>
      <label>打字速度（字／分）<input ref={input} className="select" type="text" inputMode="decimal" aria-label="打字速度（字／分）" value={draft} disabled={busy} onChange={(event) => { setDraft(event.target.value); setError(""); }} onBlur={() => { if (!cancelling.current) void save(); }} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void commit(true); } }} /></label>
      {error && <span className="config-error" role="alert">{error}</span>}
      <span className="popover-actions">
        {busy && <span role="status">儲存中…</span>}
        {/* 不在儲存中停用：點按鈕時輸入框先失焦開始存，按鈕若被停用這次點擊就會被吃掉。 */}
        <button className="btn-primary" onClick={() => void commit(true)}>完成</button>
      </span>
    </span>, document.body)}
  </span>;
}
