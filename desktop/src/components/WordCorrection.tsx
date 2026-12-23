import { useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * 選了這筆文字裡的詞才出現「記住正確用語…」，把它加進字典。
 * An explicit replacement rule; never edits the saved transcript or sends it to a model.
 */
export default function WordCorrection({ text, selection = "" }: { text: string; selection?: string }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const gate = useRef(false);
  const valid = from.trim() && to.trim() && from.trim() !== to.trim() && text.includes(from.trim());
  const start = () => { setFrom(selection); setTo(""); setError(""); setMessage(""); setOpen(true); };
  const save = async () => {
    if (!valid || gate.current) return;
    gate.current = true; setBusy(true); setError("");
    try {
      await invoke("add_dictionary_entry", { from: from.trim(), to: to.trim() });
      setMessage(`已記住「${from.trim()} → ${to.trim()}」，下次聽寫生效。`);
      setFrom(""); setTo(""); setOpen(false);
    } catch (reason) { setError(String(reason)); }
    finally { gate.current = false; setBusy(false); }
  };
  if (!open && !selection && !message) return null;
  return <div className={`word-correction ${open ? "is-open" : ""}`}>
    {/* mousedown 不搶走選取，點下去時才拿得到選的字。 */}
    {!open && selection && <button className="btn word-correction-trigger" aria-controls={id} onMouseDown={(event) => event.preventDefault()} onClick={start}>記住正確用語…</button>}
    {open && <form id={id} className="correction-form" aria-label="記住正確用語" onSubmit={(e) => { e.preventDefault(); void save(); }}
      onKeyDown={(event) => { if (event.key === "Escape" && !busy) { event.preventDefault(); event.stopPropagation(); setOpen(false); } }}>
      <div className="correction-fields"><label>常被聽成<input className="select" value={from} onChange={(e) => setFrom(e.target.value)} maxLength={200} disabled={busy} /></label><span aria-hidden="true">→</span><label>應該是<input className="select" value={to} onChange={(e) => setTo(e.target.value)} placeholder="例如：ShuoType" maxLength={200} autoFocus disabled={busy} /></label></div>
      <p className="helper-text">{from.trim() && !text.includes(from.trim()) ? "要填這段文字裡出現的詞。" : "之後聽到會自動換成正確寫法，這筆紀錄不會改。"}</p>
      <div className="service-actions"><button className="btn" type="button" disabled={busy} onClick={() => setOpen(false)}>取消</button><button className="btn-primary" disabled={!valid || busy}>{busy ? "儲存中…" : "儲存"}</button></div>
      {error && <p className="config-error" role="alert">{error}</p>}
    </form>}
    {message && !open && <p className="save-feedback" role="status">{message}</p>}
  </div>;
}
