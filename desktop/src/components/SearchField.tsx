import { useEffect, useRef } from "react";

/** 歷史與字典共用的搜尋欄：欄內清除鈕；Esc 先清空，空白時再收起。 */
export default function SearchField({ label, placeholder, value, onChange, onClose, focusSignal }: {
  label: string; placeholder: string; value: string;
  onChange: (value: string) => void; onClose: () => void;
  /** 每次 ⌘F 遞增：搜尋欄已開著時重新聚焦並選取文字。 */
  focusSignal: number;
}) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { input.current?.focus(); input.current?.select(); }, [focusSignal]);
  return <div className="search-field">
    <input ref={input} className="select phase-b-search" aria-label={label} placeholder={placeholder} value={value}
      onChange={(event) => onChange(event.target.value)}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        // 注音／拼音選字中按 Esc 是取消組字，不是清空或收起搜尋。
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        event.stopPropagation();
        if (value) onChange(""); else onClose();
      }} />
    {value && <button type="button" className="search-clear" aria-label="清除搜尋" title="清除搜尋" onClick={() => { onChange(""); input.current?.focus(); }}>
      <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><circle cx="8" cy="8" r="7" fill="currentColor" /><path d="M5.5 5.5l5 5M10.5 5.5l-5 5" stroke="var(--bg)" strokeWidth="1.6" strokeLinecap="round" /></svg>
    </button>}
  </div>;
}
