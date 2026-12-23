import { useMemo, useState } from "react";
import { textDiff } from "../textDiff";
import { IconCopy } from "../ui";

/** 展開後的原文：結果已經在列上，這裡只放原文，需要時再標出改動（不再分三個分頁）。 */
export default function HistoryDiff({ raw, final, onCopy, rawLabel = "原文", allowDiff = true }: { raw: string; final: string; onCopy: (text: string) => void; rawLabel?: "原文" | "語音指令"; allowDiff?: boolean }) {
  const [showDiff, setShowDiff] = useState(false);
  const parts = useMemo(() => textDiff(raw, final), [raw, final]);
  const diff = allowDiff && showDiff;
  return <section className="history-text-card history-raw" aria-label={rawLabel}>
    <div className="history-detail-heading">
      <span>{rawLabel}</span>
      <span className="history-raw-actions">
        {allowDiff && <button className="text-button no-drag" aria-pressed={showDiff} onClick={() => setShowDiff(!showDiff)}>標出改動</button>}
        <button className="copy-btn no-drag" aria-label={`複製${rawLabel}`} title={`複製${rawLabel}`} onClick={() => onCopy(raw)}><IconCopy /></button>
      </span>
    </div>
    <p className="select-text">{diff ? parts.map((part, i) => part.kind === "delete" ? <del key={i}>{part.text}</del> : part.kind === "insert" ? <mark key={i}>{part.text}</mark> : <span key={i}>{part.text}</span>) : raw}</p>
    {diff && <small>刪除線是拿掉的字，底色是加上的字。</small>}
  </section>;
}
