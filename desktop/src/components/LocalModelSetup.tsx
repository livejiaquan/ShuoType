import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DownloadProgress, ModelInfo, Status } from "../types";
import { resolveDownloadState } from "../downloadState";
import DownloadStatus from "./DownloadStatus";

export default function LocalModelSetup({ status, progress, refresh, onDownloadStart }: { status: Status; progress: DownloadProgress | null; refresh: () => void; onDownloadStart: () => void }) {
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [selected, setSelected] = useState("");
  const [intent, setIntent] = useState<"starting" | "cancelling" | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const reload = useCallback(() => invoke<ModelInfo[]>("list_models").then((items) => setModels(items ?? [])).catch(() => setError("無法讀取模型清單，請重試。")), []);
  useEffect(() => { void reload(); }, [reload, status.model_id, status.model_present, progress?.done, progress?.error, progress?.activation_status]);
  const available = models.filter((model) => model.available && !model.preview);
  const model = available.find((item) => item.id === selected) ?? available.find((item) => item.downloading) ?? available.find((item) => item.active && item.downloaded) ?? available.find((item) => item.recommended) ?? available[0];
  const state = model ? resolveDownloadState({ modelId: model.id, downloaded: model.downloaded, backendDownloading: model.downloading, progress, startRequested: intent === "starting", cancelRequested: intent === "cancelling" }) : null;
  const action = async (command: string, args?: Record<string, unknown>) => {
    setBusy(true); setError("");
    try { await invoke(command, args); refresh(); await reload(); }
    catch (reason) { setError(String(reason)); setIntent(null); }
    finally { setBusy(false); }
  };
  const locked = busy || Boolean(state?.active) || status.dictation_state !== "idle";
  // 雲端是第一順位時，這裡只是在準備本機備援，文案不能暗示「改用本機」。
  const fallback = (status.stt_provider ?? "local") !== "local";
  const ready = Boolean(model?.active && status.model_present);
  return <section className="inline-model card" aria-label={fallback ? "準備本機備用模型" : "準備本機模型"}>
    {/* 一個模型、一個大小、一顆按鈕；「需要下載」已寫在服務列，這裡不再加徽章。 */}
    {model && state ? <><h3 className="local-model-name">{model.label} <span className="local-model-size">· {model.size_mb.toLocaleString()} MB{/* 服務列寫的是目前設定的模型；這裡若顯示別的（通常是依硬體推薦），要講清楚是哪一種，免得看起來前後不一。 */}{model.active ? " · 目前使用" : model.recommended ? " · 建議這台 Mac 使用" : ""}</span></h3><p>{model.desc}</p>
      {fallback && <p className="helper-text">雲端服務失敗時才會使用。</p>}
      {model.downloaded || state.phase === "complete" ? <div className="service-actions"><span className="helper-text">{fallback ? ready ? "備用模型已就緒。" : "模型已下載，設為備用後生效。" : ready ? "模型已就緒，可以繼續。" : "模型已下載，使用後即可繼續。"}</span>{!ready && <button className="btn-primary" disabled={locked} onClick={() => void action("set_model", { id: model.id })}>{fallback ? "設為備用" : "使用此模型"}</button>}</div> : <button className="btn-primary" disabled={locked} onClick={() => { setSelected(model.id); setIntent("starting"); onDownloadStart(); void action("download_model", { id: model.id, activate: true }); }}>{state.phase === "failed" || state.phase === "cancelled" ? "重新下載" : fallback ? "下載備用模型" : "下載並使用"}</button>}
      <DownloadStatus state={state} label={model.label} onCancel={() => { setIntent("cancelling"); void action("cancel_download"); }} />
      <details className="model-alternatives"><summary>選擇其他模型</summary><label>本機模型<select className="select" value={model.id} disabled={locked} onChange={(e) => { setSelected(e.target.value); setIntent(null); }}>{available.map((item) => <option key={item.id} value={item.id}>{item.label} · {item.size_mb.toLocaleString()} MB{item.recommended ? "（推薦）" : ""}</option>)}</select></label></details>
    </> : !error && <p role="status">正在讀取模型…</p>}
    {error && <p className="config-error" role="alert">{error}<button className="btn" onClick={() => void reload()}>重試</button></p>}
  </section>;
}
