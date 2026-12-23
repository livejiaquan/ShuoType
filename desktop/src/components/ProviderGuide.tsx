import { clickedOutside } from "../dialogs";
import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

export interface GuideRow { label: string; value: string; warn: boolean }
export interface GuideEntry {
  id: string;
  name: string;
  /** 有免費額度可用：面板依此分成兩組。 */
  free: boolean;
  summary: string;
  /** 同一把金鑰還能用在的其他功能；只有真的共用才有。 */
  shared: string | null;
  rows: GuideRow[];
  /** 官方來源名稱；開啟時只傳索引，網址由後端固定。 */
  sources: string[];
}
/** 確認加入：只說音訊會送去哪一家與要留意的事；網域放在服務列「資料如何處理」。 */
export interface GuideConfirm { consentText: string; consentWarn?: string }

/** 查證日期超過幾天就提示可能過期。 */
const STALE_DAYS = 90;

/** 後端（stt/guide.rs）註明「沒寫明／未查證」的句子不顯示：沒查到的事對新手只是雜訊。整句都是就整列不顯示。 */
const UNVERIFIED = /未查證|沒寫明/;
function verifiedValue(value: string): string | null {
  const kept = value.split("；").filter((part) => !UNVERIFIED.test(part));
  return kept.length ? kept.join("；") : null;
}
/** 後端在副標尾端註明尚未實測；改成名稱旁的小徽章，副標只講費用。 */
const UNTESTED = /\s*·\s*ShuoType 尚未實測$/;

function guideIsStale(verifiedOn: string, now = new Date()) {
  const t = Date.parse(`${verifiedOn}T00:00:00`);
  return Number.isFinite(t) && (now.getTime() - t) / 86_400_000 > STALE_DAYS;
}

/**
 * 「加入雲端服務」面板：依有沒有免費額度分兩組，每列只有名稱、一行額度與「加入」；
 * 取得金鑰與官方來源放在點開後的細節。按「加入」進入原本的傳送同意確認（同意併進加入這個動作，不另設開關）。
 */
export default function ProviderGuide({ entries, verifiedOn, added, confirmFor, onAdd, onClose, onError }: {
  entries: GuideEntry[];
  verifiedOn: string;
  /** 已經在清單裡的服務：顯示「已加入」，不能再加。 */
  added: string[];
  confirmFor: (id: string) => GuideConfirm | undefined;
  onAdd: (id: string) => void;
  onClose: () => void;
  onError: (message: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [openId, setOpenId] = useState<string | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const confirmCancelRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) {
      try { node.showModal(); } catch { node.setAttribute("open", ""); }
    }
    // 關閉後焦點由呼叫端交回開啟按鈕。
    return () => { if (node?.open) node.close(); };
  }, []);
  // 同意類確認預設停在「取消」（同 macOS 系統對話框），按 Enter 不會直接同意。
  useLayoutEffect(() => { if (confirmId) confirmCancelRef.current?.focus(); }, [confirmId]);

  const back = () => {
    const id = confirmId;
    setConfirmId(null);
    if (id) window.setTimeout(() => listRef.current?.querySelector<HTMLButtonElement>(`[data-add="${id}"]`)?.focus(), 0);
  };
  const open = (command: string, args: Record<string, unknown>) =>
    void invoke(command, args).catch((reason) => onError(String(reason)));

  const stale = guideIsStale(verifiedOn);
  const confirming = confirmId ? entries.find((e) => e.id === confirmId) : undefined;
  const confirm = confirming ? confirmFor(confirming.id) : undefined;

  return <dialog ref={dialog} className="pg-dialog no-drag" aria-modal="true" aria-labelledby="pg-title" role="dialog"
    onCancel={(event) => {
      event.preventDefault();
      // React 會把 cancel 傳給外層的設定視窗；擋下來，免得 Esc 連設定一起關掉。
      event.stopPropagation();
      // 確認步驟中 Esc 等同「取消」：回到服務清單，不關面板。
      if (confirmId) back(); else onClose();
    }}
    onClick={(event) => {
      event.stopPropagation();
      if (clickedOutside(event)) onClose();
    }}>
    {confirming && confirm ? <div className="pg-confirm" role="group" aria-label={`加入 ${confirming.name}`}>
      {/* 確認型對話框只有「取消」與「加入」，不放 ×。 */}
      <h2 id="pg-title">加入 {confirming.name}</h2>
      <p>{confirm.consentText}</p>
      {confirm.consentWarn && <p className="warn">{confirm.consentWarn}</p>}
      <div className="pg-confirm-actions">
        <button ref={confirmCancelRef} className="btn" onClick={back}>取消</button>
        <button className="btn-primary" onClick={() => onAdd(confirming.id)}>加入</button>
      </div>
    </div> : <>
      <button className="pg-close" aria-label="關閉" title="關閉" onClick={onClose}>×</button>
      <header className="pg-head">
        <h2 id="pg-title">加入雲端服務</h2>
        <p>加入後貼上你在該家申請的金鑰。</p>
      </header>
      <div className="pg-rows" ref={listRef}>
        {([["有免費額度", true], ["付費", false]] as const).map(([label, free]) => {
          const group = entries.filter((e) => e.free === free);
          if (!group.length) return null;
          return <section key={label} className="pg-group" aria-label={label}>
            <h3>{label}</h3>
            {group.map((e) => {
              const expanded = openId === e.id;
              const isAdded = added.includes(e.id);
              const untested = UNTESTED.test(e.summary);
              const cost = e.summary.replace(UNTESTED, "");
              const rows = e.rows.flatMap((r) => { const value = verifiedValue(r.value); return value ? [{ ...r, value }] : []; });
              return <div key={e.id} className={`pg-row ${expanded ? "open" : ""}`}>
                <div className="pg-row-top">
                  <button className="pg-toggle" aria-expanded={expanded} aria-controls={`pg-detail-${e.id}`}
                    onClick={() => setOpenId(expanded ? null : e.id)}>
                    <span className="pg-chev" aria-hidden>›</span>
                    <span className="pg-main">
                      <span className="pg-name">{e.name}{untested && <span className="pg-badge">未實測</span>}</span>
                      <span className="pg-summary">{free ? "免費額度" : "費用"}：{cost}</span>
                    </span>
                  </button>
                  {isAdded
                    ? <span className="pg-added">已加入</span>
                    : <button className="btn pg-add" data-add={e.id} onClick={() => setConfirmId(e.id)}>加入</button>}
                </div>
                {expanded && <dl className="pg-detail" id={`pg-detail-${e.id}`}>
                  {rows.map((r) => <div key={r.label} className="pg-detail-row">
                    <dt>{r.label}</dt><dd className={r.warn ? "warn" : ""}>{r.value}</dd>
                  </div>)}
                  {e.shared && <div className="pg-detail-row"><dt>金鑰</dt><dd>{e.shared}</dd></div>}
                  <div className="pg-detail-row">
                    <dt>官方頁面</dt>
                    <dd className="pg-links">
                      <button className="pg-link" onClick={() => open("open_stt_key_page", { id: e.id })}>取得金鑰 ↗</button>
                      {e.sources.map((s, i) =>
                        <button key={s} className="pg-link" onClick={() => open("open_stt_guide_source", { id: e.id, index: i })}>{s} ↗</button>)}
                    </dd>
                  </div>
                </dl>}
              </div>;
            })}
          </section>;
        })}
      </div>
      <footer className={`pg-foot ${stale ? "stale" : ""}`}>
        {stale ? `${verifiedOn} 查證，可能已過期，以各家官網為準` : `${verifiedOn} 查證，以各家官網為準`}
      </footer>
    </>}
  </dialog>;
}
