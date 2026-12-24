import { clickedOutside, useModalFromFocus } from "../dialogs";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { version } from "../../package.json";
import { knownCustomService, MODE_NAMES, PROVIDER_LABEL } from "../polishLabels";
import type { Status } from "../types";

type ReportInfo = { os_version: string; architecture: string; memory_gb: number; log_tail: string };

/** 「不整理」或「已開啟（Google Gemini）」；自訂端點只寫認得的服務名稱，不把網址放進回報。 */
function polishText(status: Status | null): string {
  const mode = status?.effective_mode;
  if (!mode) return "未確認";
  if (mode === "raw") return MODE_NAMES.raw;
  const provider = status.llm_provider;
  if (!provider || provider === "off") return "已開啟";
  let host = "";
  try { host = status.endpoint_origin ? new URL(status.endpoint_origin).hostname : ""; } catch { /* 網址格式不對就當成自訂服務 */ }
  const name = knownCustomService(provider, host) ?? (provider === "custom" ? "自訂服務" : PROVIDER_LABEL[provider] ?? provider);
  return `已開啟（${name}）`;
}

function reportText(description: string, status: Status | null, info: ReportInfo | null): string {
  const env = [
    `ShuoType v${version} · macOS ${info?.os_version ?? "讀取中"} · ${info?.architecture ?? "?"} · ${info?.memory_gb ?? "?"} GB`,
    `語音辨識：${status?.stt_label ?? "未確認"}`,
    `AI 整理：${polishText(status)}`,
  ];
  return [
    "【問題描述】", description.trim() || "（未填寫）", "",
    "【環境】", ...env, "",
    "【診斷紀錄（不含聽寫內容）】", info?.log_tail || "（沒有紀錄）",
  ].join("\n");
}

/**
 * 回報內容全部顯示給使用者看過，由使用者自己複製送出；ShuoType 不自動上傳。
 * 關閉規則同設定視窗：Esc、點外面、取消都能關；已經輸入描述、還沒複製時先確認，避免草稿不見。
 */
export default function ReportDialog({ status, onClose }: {
  status: Status | null;
  onClose: () => void;
}) {
  const dialog = useModalFromFocus();
  const keepEditing = useRef<HTMLButtonElement>(null);
  const [description, setDescription] = useState("");
  const [info, setInfo] = useState<ReportInfo | null>(null);
  const [failed, setFailed] = useState(false);
  // 複製後不直接關掉：告訴使用者要貼到哪裡（GitHub issue）。
  const [copied, setCopied] = useState(false);
  const [copyError, setCopyError] = useState("");
  const [openError, setOpenError] = useState("");
  const [confirmingClose, setConfirmingClose] = useState(false);
  useEffect(() => {
    let active = true;
    invoke<ReportInfo>("get_report_info").then((value) => { if (active) setInfo(value); }).catch(() => { if (active) setFailed(true); });
    return () => { active = false; };
  }, []);
  useEffect(() => { if (confirmingClose) keepEditing.current?.focus(); }, [confirmingClose]);
  const text = reportText(description, status, info);
  const copy = () => invoke("copy_text", { text })
    .then(() => { setCopyError(""); setCopied(true); })
    .catch(() => setCopyError("無法複製，請稍後再試。"));
  // 已複製的話內容在剪貼簿裡，不會不見，直接關。
  const requestClose = () => { if (description.trim() && !copied) setConfirmingClose(true); else onClose(); };
  return <dialog ref={dialog} className="dictionary-dialog report-dialog no-drag" aria-labelledby="report-title"
    onCancel={(event) => { event.preventDefault(); if (confirmingClose) setConfirmingClose(false); else requestClose(); }}
    onClick={(event) => { if (clickedOutside(event)) requestClose(); }}>
    <h2 id="report-title">回報問題</h2>
    <label>發生了什麼事？
      <textarea className="select" rows={4} autoFocus value={description} maxLength={2000} placeholder="例如：按住 Fn 說完話沒有貼上，只在 Slack 發生"
        onChange={(event) => { setDescription(event.target.value); setCopied(false); setConfirmingClose(false); }} />
    </label>
    <details>
      <summary>會一起附上的資訊</summary>
      <pre className="report-preview" aria-label="回報內容預覽">{failed ? `${text}\n\n（系統資訊讀取失敗）` : text}</pre>
    </details>
    {copied ? <p className="save-feedback" role="status">已複製，到 GitHub 新增問題後貼上。</p>
      : <p className="helper-text">不含聽寫文字、錄音、畫面詞彙、字典與金鑰。</p>}
    {copyError && <p className="config-error" role="alert">{copyError}</p>}
    {openError && <p className="config-error" role="alert">{openError}</p>}
    {confirmingClose ? <div className="report-confirm" role="group" aria-labelledby="report-confirm-text">
      <p id="report-confirm-text">關閉後，剛剛輸入的內容不會保留。</p>
      <div className="service-actions">
        <button type="button" className="btn" ref={keepEditing} onClick={() => setConfirmingClose(false)}>繼續編輯</button>
        <button type="button" className="btn" onClick={onClose}>關閉</button>
      </div>
    </div> : copied ? <div className="service-actions">
      <button type="button" className="btn" onClick={onClose}>完成</button>
      <button type="button" className="btn-primary" autoFocus onClick={() => { setOpenError(""); invoke("open_issue_page").catch(() => setOpenError("無法打開瀏覽器，請到設定 → 關於 → 專案 GitHub 打開。")); }}>打開 GitHub 回報頁</button>
    </div> : <div className="service-actions">
      <button type="button" className="btn" onClick={requestClose}>取消</button>
      <button type="button" className="btn-primary" disabled={!info && !failed} onClick={() => void copy()}>複製回報內容</button>
    </div>}
  </dialog>;
}
