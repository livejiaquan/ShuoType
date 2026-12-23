import { clickedOutside, useModalFromFocus } from "../dialogs";
import { useMemo, useRef } from "react";
import "../styles/dialogs.css";
import { parseNotices, type NoticeEntry } from "./notices";

/**
 * 「開源授權」：照 macOS 系統設定「法律聲明」的做法，先列「元件 · 授權」，點一項才展開全文。
 * 內容來自打包時一起編進來的 THIRD_PARTY_NOTICES.md，只當純文字顯示，不轉成 HTML。
 */

function Entry({ entry }: { entry: NoticeEntry }) {
  return <details className="notice-item">
    <summary>
      <span className="notice-chev" aria-hidden>▸</span>
      <span className="notice-name">{entry.name}</span>
      {entry.license && <span className="notice-license-name">{entry.license}</span>}
    </summary>
    <div className="notice-detail">
      {entry.packages ? <ul className="notice-packages">
        {entry.packages.map((pkg) => <li key={`${pkg.name}@${pkg.version}`}><span>{pkg.name} {pkg.version}</span><span>{pkg.license}</span></li>)}
      </ul> : entry.blocks.map((block, index) => block.kind === "pre"
        ? <pre key={index} className="notice-license">{block.text}</pre>
        : <p key={index}>{block.text}</p>)}
    </div>
  </details>;
}

/** 資訊型對話框：右上 × 關閉；Esc、點外面也能關。 */
export default function NoticesDialog({ source, onClose }: { source: string; onClose: () => void }) {
  const heading = useRef<HTMLHeadingElement>(null);
  // 開窗不把焦點圈與「關閉」提示放在 × 上（同設定視窗）。
  const dialog = useModalFromFocus(heading);
  const groups = useMemo(() => parseNotices(source), [source]);
  return <dialog ref={dialog} className="notices-dialog no-drag" aria-labelledby="notices-title"
    onKeyDown={(event) => event.stopPropagation()}
    onCancel={(event) => { event.preventDefault(); event.stopPropagation(); onClose(); }}
    onClick={(event) => { if (clickedOutside(event)) onClose(); }}>
    <header className="notices-header">
      <h2 id="notices-title" ref={heading} tabIndex={-1}>開源授權</h2>
      <button className="settings-modal-close" aria-label="關閉開源授權" title="關閉" onClick={onClose}>×</button>
    </header>
    <div className="notices-body" tabIndex={0} role="region" aria-label="元件與授權">
      {groups.map((group) => <section key={group.title} className="notice-group" aria-label={group.title}>
        <h3>{group.title}</h3>
        {group.entries.map((entry) => <Entry key={entry.name} entry={entry} />)}
      </section>)}
    </div>
  </dialog>;
}
