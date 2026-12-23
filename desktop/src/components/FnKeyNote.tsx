// 聽寫鍵是 fn 時，提醒關掉系統的 🌐 鍵動作；首次設定與設定 → 一般共用。
export default function FnKeyNote({ onOpenSettings, className = "" }: { onOpenSettings: () => void; className?: string }) {
  return <div className={`setup-note-row ${className}`.trim()} role="note" aria-label="fn 鍵提醒">
    <p>按 fn 會跳出表情符號或系統聽寫？到「系統設定 → 鍵盤」，把「按下 🌐 鍵時」改成「不執行任何動作」。</p>
    <button className="btn" onClick={onOpenSettings}>打開鍵盤設定</button>
  </div>;
}
