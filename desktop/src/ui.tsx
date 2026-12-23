import { keyName, keySymbol } from "./hotkeyText";
import { Children, cloneElement, isValidElement, useId, type ReactElement, type ReactNode } from "react";

/* ── 共用小元件與 icons ──────────────────────────────────────────────── */

export function Section({ title, children, hidden = false }: { title?: string; children: ReactNode; hidden?: boolean }) {
  const titleId = useId();
  if (hidden) return null;
  return (
    <section className="settings-section" aria-labelledby={title ? titleId : undefined}>
      {title && <h2 id={titleId} className="section-title">{SECTION_ICONS[title] && <span className="settings-section-icon" aria-hidden>{SECTION_ICONS[title]}</span>}{title}</h2>}
      <div className="card settings-card">{children}</div>
    </section>
  );
}

function isNativeFormControl(child: ReactNode): child is ReactElement<Record<string, unknown>> {
  return (
    isValidElement<Record<string, unknown>>(child) &&
    typeof child.type === "string" &&
    ["input", "select", "textarea"].includes(child.type)
  );
}

export function Row({
  label,
  sub,
  children,
  alignTop,
}: {
  label: string;
  sub?: ReactNode;
  children?: ReactNode;
  alignTop?: boolean;
}) {
  const labelId = useId();
  const childList = Children.toArray(children);
  const hasSingleDirectControl = childList.length === 1 && isNativeFormControl(childList[0]);
  const labelledChildren = childList.map((child) => {
    if (!isNativeFormControl(child)) return child;
    if (child.props["aria-label"] || child.props["aria-labelledby"]) return child;
    return cloneElement(child, { "aria-labelledby": labelId });
  });

  return (
    <div className="row" style={alignTop ? { alignItems: "flex-start" } : undefined}>
      <div className="flex-1 min-w-0">
        <div className="row-label" id={labelId}>{label}</div>
        {sub && <div className="row-sub">{sub}</div>}
      </div>
      <div
        className="row-control"
        role={hasSingleDirectControl ? undefined : "group"}
        aria-labelledby={hasSingleDirectControl ? undefined : labelId}
      >
        {labelledChildren}
      </div>
    </div>
  );
}

export function Kbd({ k }: { k: string }) {
  return <kbd className={[...k].length === 1 ? "keycap keycap-char" : "keycap"}>{k}</kbd>;
}


/** 渲染快捷鍵組合（handy-keys 字串格式，如 "Fn"、"Opt+Shift+C"、"CmdRight"）。
 *  symbols：修飾鍵用 Mac 標準符號（⌃⌥⇧⌘），適合窄欄；預設用文字鍵名。 */
export function Hotkey({ combo = "Fn", symbols = false }: { combo?: string; symbols?: boolean }) {
  const parts = combo.split("+").map((p) => p.trim()).filter(Boolean);
  // 符號鍵帽（⌃⌥⇧⌘）不是每個人都認得：hover 顯示完整鍵名。
  return (
    <span className="hotkey-keys" aria-label={parts.map(keyName).join(" + ")} title={symbols ? parts.map(keyName).join(" + ") : undefined}>
      {parts.map((p, i) => (
        <Kbd key={i} k={symbols ? keySymbol(p) : keyName(p)} />
      ))}
    </span>
  );
}

export function LevelBar({ level, active }: { level: number; active: boolean }) {
  const pct = active ? Math.min(100, level * 400) : 0;
  const stateText = !active ? "麥克風測試未啟動" : level > 0.01 ? "收音正常" : "音量偏低";
  return (
    <>
      <div
        className="level-track"
        role="meter"
        aria-label="麥克風音量"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(pct)}
        aria-valuetext={stateText}
      >
        {/* 靜音門檻 0.01 → 4% */}
        <div className="level-thresh" style={{ left: "4%" }} />
        <div
          className={`level-fill ${level > 0.01 ? "hot" : ""}`}
          style={{ width: `${active ? Math.max(pct, 1.5) : 0}%` }}
        />
      </div>
      <span className="sr-only" role="status" aria-live="polite">{stateText}</span>
    </>
  );
}

/* icons：1.6px stroke 手繪風 */
const S = {
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.6,
  strokeLinecap: "round",
  strokeLinejoin: "round",
  "aria-hidden": true,
  focusable: false,
} as const;

export const IconHome = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M3.5 8.5 10 3l6.5 5.5V16a1 1 0 0 1-1 1h-3.6v-4.4H8.1V17H4.5a1 1 0 0 1-1-1V8.5Z" />
  </svg>
);
export const IconHistory = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <circle cx="10" cy="10" r="6.7" />
    <path d="M10 6.6V10l2.4 1.6" />
  </svg>
);
export const IconSettings = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M8.4 3.3h3.2l.5 1.9 1.7 1 1.9-.6 1.6 2.7-1.5 1.4v1.9l1.5 1.4-1.6 2.7-1.9-.6-1.7 1-.5 1.9H8.4l-.5-1.9-1.7-1-1.9.6-1.6-2.7 1.5-1.4V9.7L2.7 8.3l1.6-2.7 1.9.6 1.7-1 .5-1.9Z" transform="scale(0.92) translate(0.9,0.9)" />
    <circle cx="10" cy="10" r="2.4" />
  </svg>
);
export const IconHelp = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <circle cx="10" cy="10" r="6.7" />
    <path d="M8.1 8.2a2 2 0 0 1 3.9.5c0 1.4-2 1.7-2 3M10 13.9h.01" />
  </svg>
);
export const IconGlobe = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14ZM3 10h14M10 3c2 2.2 2.8 4.5 2.8 7S12 14.8 10 17c-2-2.2-2.8-4.5-2.8-7S8 5.2 10 3Z" />
  </svg>
);
export const IconPen = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M12.8 4.2 15.8 7.2 7.4 15.6l-3.6.6.6-3.6 8.4-8.4ZM11.2 5.8l3 3" />
  </svg>
);
export const IconMic = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <rect x="7.2" y="2.8" width="5.6" height="9" rx="2.8" />
    <path d="M4.6 9.6a5.4 5.4 0 0 0 10.8 0M10 15v2.4" />
  </svg>
);
export const IconBook = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M5.5 3h10v14h-10a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM3.5 14a2 2 0 0 1 2-2h10M6.5 3v9" />
  </svg>
);
export const IconChars = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="M4 5.2h12M10 5.2V16M6.5 16h7" />
  </svg>
);
export const IconStack = () => (
  <svg viewBox="0 0 20 20" {...S}>
    <path d="m10 3 7 3.6L10 10 3 6.6 10 3ZM3 10.2l7 3.4 7-3.4M3 13.8l7 3.4 7-3.4" />
  </svg>
);
export const IconCopy = () => (
  <svg viewBox="0 0 20 20" width="15" height="15" {...S}>
    <rect x="7" y="7" width="9" height="9.5" rx="2" />
    <path d="M13 7V5.5A1.5 1.5 0 0 0 11.5 4H5.6A1.6 1.6 0 0 0 4 5.6v6A1.4 1.4 0 0 0 5.4 13H7" />
  </svg>
);

/** 歷史與字典頁的搜尋、清除圖示，以及可拖曳排序清單的把手。 */
export function SearchIcon() {
  return <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5" /><path d="m16 16 5 5" /></svg>;
}
export function TrashIcon() {
  return <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" /></svg>;
}
export function GripIcon() {
  return <svg width="10" height="15" viewBox="0 0 10 15" aria-hidden="true"><g fill="currentColor"><circle cx="3" cy="3" r="1.35" /><circle cx="7" cy="3" r="1.35" /><circle cx="3" cy="7.5" r="1.35" /><circle cx="7" cy="7.5" r="1.35" /><circle cx="3" cy="12" r="1.35" /><circle cx="7" cy="12" r="1.35" /></g></svg>;
}

const SectionGlyph = ({ d, extra }: { d: string; extra?: ReactNode }) => (
  <svg viewBox="0 0 20 20" {...S}><path d={d} />{extra}</svg>
);
const SECTION_ICONS: Record<string, ReactNode> = {
  快捷鍵: <SectionGlyph d="M3.5 5.5h13a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1ZM6 12h8M5.5 8.5h.01M8.5 8.5h.01M11.5 8.5h.01M14.5 8.5h.01" />,
  音訊: <IconMic />,
  系統: <SectionGlyph d="M4 5h12a1 1 0 0 1 1 1v7H3V6a1 1 0 0 1 1-1ZM1.8 15.2h16.4" />,
  語音辨識: <IconMic />,
  "AI 整理": <SectionGlyph d="M10 3.2l1.4 3.6 3.6 1.4-3.6 1.4L10 13.2l-1.4-3.6L5 8.2l3.6-1.4L10 3.2ZM15 13l.6 1.4L17 15l-1.4.6L15 17l-.6-1.4L13 15l1.4-.6L15 13Z" />,
  畫面詞彙: <SectionGlyph d="M3.5 4.5h13a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1ZM7.5 17.5h5M10 14.5v3" />,
  歷史與學習: <SectionGlyph d="M5.5 9V7a4.5 4.5 0 0 1 9 0v2M4.5 9h11v8h-11V9ZM10 12v2" />,
};
