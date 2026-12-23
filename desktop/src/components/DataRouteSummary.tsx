import { useSttServicesChanged } from "../sttServicesEvents";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { resolveLlmConfig, type LlmConfig, type ResolvedLlmConfig, type Status } from "../types";
import type { SttServicesView } from "./SttServices";
import { cloudSttNameByHost } from "./sttProviders";
import { pausedCloudServices, speechFallbackText } from "../speechRoute";
import "../styles/settings.css";

const LOCAL_LLM_SERVICES: Record<string, string> = { ollama: "Ollama", lmstudio: "LM Studio" };

export default function DataRouteSummary({ status, onManage }: { status: Status; onManage?: () => void }) {
  const [llm, setLlm] = useState<ResolvedLlmConfig | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let active = true;
    invoke<LlmConfig>("get_llm_config").then((value) => { if (active) { setLlm(resolveLlmConfig(value)); setFailed(false); } }).catch(() => { if (active) setFailed(true); });
    return () => { active = false; };
  }, [status.effective_mode, status.llm_provider, status.local_only, status.context_enabled]);
  const [sttVersion, setSttVersion] = useState(0);
  useSttServicesChanged(() => setSttVersion((v) => v + 1));
  const [stt, setStt] = useState<SttServicesView | null>(null);
  useEffect(() => {
    let active = true;
    setStt(null);
    invoke<SttServicesView>("get_stt_services").then((value) => { if (active) setStt(value); }).catch(() => { /* 去向保持未確認 */ });
    return () => { active = false; };
  }, [status.stt_provider, status.stt_label, sttVersion]);
  const audio = status.stt_label ?? "去向尚未確認";
  const fallback = status.stt_label ? speechFallbackText(status) : null;
  let service = "";
  if (llm?.provider === "apple") service = "Apple Intelligence（本機）";
  else if (llm?.provider === "codex") service = "Codex";
  else if (llm?.provider === "builtin") service = "ShuoType 內建模型（本機）";
  else if (llm && LOCAL_LLM_SERVICES[llm.provider]) {
    // Ollama／LM Studio 固定連本機埠（polish.rs from_settings），不使用殘留的自訂網址。
    service = `${LOCAL_LLM_SERVICES[llm.provider]}（本機）`;
  } else if (llm) {
    try {
      const host = new URL(llm.base_url).hostname;
      service = cloudSttNameByHost(host) ?? host;
    } catch { service = llm.destination_label ?? "無法確認"; }
  }
  // 值要能單獨看懂（不只寫「不使用」）。
  const text = failed ? "無法確認" : !llm ? "確認中…" : llm.effective_mode === "raw" ? "已關閉" : service;

  // 畫面詞彙不會送給語音辨識服務（辨識只收個人詞彙），只可能用在雲端整理。
  const screenToLlm = llm?.execution_location === "cloud" && (llm.effective_mode === "organize" || (llm.effective_mode === "intent" && llm.intent_cursor_context) || (llm.effective_mode === "correct" && llm.codex_share_context_terms && llm.codex_context_consent_valid));
  const screen = !status.context_enabled ? "已關閉" : failed || !llm || !stt ? "去向尚未確認" : screenToLlm ? llm?.effective_mode === "correct" ? "僅詞彙候選 → Codex" : "用於雲端整理" : "只在這台 Mac 使用";
  // 首頁窄欄只列主要服務；「失敗時可能改用…」整串在設定的辨識服務清單看得到。
  // 雲端全部暫停、暫時走本機時仍要寫出來，不然只看到「本機」會以為音訊不會送出。
  const pausedNote = status.stt_label && pausedCloudServices(status).length ? fallback : null;
  return <section className="card home-data-route" aria-label="資料去向">
    <h2>資料去向</h2>
    <dl><div><dt>語音辨識</dt><dd>{audio.split(" · ")[0]}{pausedNote && <small className="route-fallback">{pausedNote}</small>}</dd></div><div><dt>AI 整理</dt><dd>{text}</dd></div><div><dt>畫面詞彙</dt><dd>{screen}</dd></div></dl>
    {onManage && <button className="text-button" onClick={onManage}>隱私設定</button>}
  </section>;
}
