import { notifySttServicesChanged } from "../sttServicesEvents";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Status } from "../types";
import type { SttServicesView } from "./SttServices";
import { GEMINI_PRESET } from "../polishServices";

/** 與設定頁「Google Gemini（推薦）」同一組設定（polishServices）；整理與翻譯只推實測通過的這一個。 */
const GEMINI = { provider: "custom", model: GEMINI_PRESET.model, baseUrl: GEMINI_PRESET.baseUrl };

/** 首次設定第 5 步：可跳過。按「開啟」即同意把轉錄文字送到 Google；金鑰與語音辨識的 Gemini 共用。 */
export default function PolishSetup({ status, refresh }: { status: Status; refresh: () => void }) {
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const enabled = status.effective_mode === "intent";
  useEffect(() => {
    let alive = true;
    invoke<SttServicesView>("get_stt_services")
      .then((view) => { if (alive) setHasKey(view.services.some((service) => service.id === "gemini" && service.has_key)); })
      .catch(() => { if (alive) setHasKey(false); });
    return () => { alive = false; };
  }, []);
  const enable = async () => {
    setBusy(true); setError(null);
    try {
      // 先切到 Gemini，金鑰才會存進與語音辨識共用的位置。
      await invoke("set_llm_config", { ...GEMINI, confirmed: true });
      if (!hasKey) await invoke("set_llm_key", { key: key.trim() });
      await invoke("set_local_only", { enabled: false, confirmed: true });
      await invoke("set_polish_mode", { mode: "intent", confirmed: true });
      notifySttServicesChanged();
      setKey("");
      refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  return <div className="polish-setup">
    <h2>讓 AI 幫你整理文字</h2>
    <p>說話時的贅詞、改口和列點，會整理成可以直接送出的文字。</p>
    <dl className="polish-example" aria-label="整理範例">
      <div><dt>你說</dt><dd>禮拜三，喔不是，禮拜四去吃鍋燒意麵。</dd></div>
      <div><dt>貼上</dt><dd>禮拜四去吃鍋燒意麵。</dd></div>
    </dl>
    {enabled ? <p className="save-feedback" role="status">已開啟 AI 整理。</p> : <>
      <p className="helper-text">會把聽寫文字（不含錄音）送到 Google Gemini；整理失敗時照樣貼上原文。</p>
      <p className="helper-text warn">免費方案的內容可能用於改進 Google 產品。</p>
      {hasKey === false && <div className="polish-key">
        <input className="select" type="password" aria-label="Google AI Studio 金鑰" autoComplete="off" spellCheck={false} placeholder="貼上 Google AI Studio 金鑰" value={key} disabled={busy} onChange={(event) => setKey(event.target.value)} />
        <button className="text-button" onClick={() => void invoke("open_stt_key_page", { id: "gemini" }).catch((reason) => setError(String(reason)))}>取得金鑰（有免費額度）↗</button>
      </div>}
      {hasKey && <p className="helper-text">會使用你在語音辨識加入的 Google 金鑰，不必再貼一次。</p>}
      <button className="btn" disabled={busy || hasKey === null || (!hasKey && !key.trim())} onClick={() => void enable()}>{busy ? "開啟中…" : "開啟 AI 整理"}</button>
    </>}
    {error && <p className="config-error" role="alert">{error}</p>}
  </div>;
}
