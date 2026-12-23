import { retryDisclosure } from "./retryDisclosure";
import type { SttServicesView } from "./SttServices";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** 前端自己丟的 Error 顯示 message；後端 invoke 拒絕時是字串，照原樣。 */
const errorText = (reason: unknown) => reason instanceof Error ? reason.message : String(reason);

interface Recovery { id: number; seconds_left: number; running: boolean }
export default function AudioRecovery({ idle, onRecovered }: { idle: boolean; onRecovered: () => void }) {
  const [clip, setClip] = useState<Recovery | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [provider, setProvider] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const previous = useRef<number | null>(null);
  const gate = useRef(false);
  const generation = useRef(0);
  const cancelled = useRef<number | null>(null);
  const reload = useCallback(async () => {
    const version = ++generation.current;
    try {
      const next = await invoke<Recovery | null>("get_audio_recovery");
      if (version !== generation.current) return;
      if (next?.id !== previous.current) {
        setConfirm(false); setError("");
        setMessage(previous.current !== null && !next ? "暫存音訊已清除。" : "");
      }
      previous.current = next?.id ?? null;
      setClip(next);
    } catch { /* A later poll can recover without hiding the main dictation error. */ }
  }, []);
  useEffect(() => {
    void reload();
    const timer = window.setInterval(() => { if (document.visibilityState === "visible") void reload(); }, 2000);
    return () => { window.clearInterval(timer); };
  }, [reload]);
  const discard = async () => {
    if (!clip) return;
    cancelled.current = clip.id;
    try { await invoke("discard_audio_recovery", { id: clip.id }); await reload(); }
    catch { cancelled.current = null; setError("無法清除暫存音訊，請重試。"); }
  };
  const prepareRetry = async () => {
    if (confirm) { setConfirm(false); return; }
    setError("");
    try {
      const route = await invoke<SttServicesView>("get_stt_services");
      if (!route || route.active === "local" || !retryDisclosure(route.active).allowed) throw new Error("無法確認可用的雲端辨識服務，請稍後再試。");
      setProvider(route.active); setConfirm(true);
    } catch (reason) { setError(errorText(reason)); }
  };
  const retry = async () => {
    if (!clip || gate.current || !provider) return;
    gate.current = true; setBusy(true); setError(""); setMessage("");
    try {
      const route = await invoke<SttServicesView>("get_stt_services");
      if (cancelled.current === clip.id || previous.current !== clip.id) return;
      if (route?.active !== provider) throw new Error("辨識服務已變更，請重新確認重試。");
      await invoke("retry_audio_recovery", { id: clip.id, expectedProvider: provider });
      await reload();
      setMessage("重試完成，文字已保留。請按「複製結果」，再貼到需要的位置。");
      onRecovered();
    } catch (reason) {
      await reload();
      if (cancelled.current !== clip.id) setError(errorText(reason));
    }
    finally { gate.current = false; setBusy(false); setConfirm(false); }
  };
  if (!clip && !message && !error) return null;
  return <section className="audio-recovery card" aria-label="辨識失敗恢復">
    {clip && <><h2>{clip.running || busy ? "正在重新辨識" : "上一段音訊還可以重試"}</h2>
      <p>這份快速重試音訊暫存在記憶體。<span aria-live="off">約 {clip.seconds_left} 秒後清除這份暫存。</span></p>
      <p className="helper-text">歷史錄音另依保留設定保存於這台 Mac，可到歷史頁查看與刪除。</p>
      <p className="helper-text">開始新的錄音、變更辨識服務設定或結束 ShuoType 也會清除。重試完成後提供文字供複製，不會自動貼上，也不做 AI 整理。</p>
      <div className="service-actions">{!(clip.running || busy) && <button className="btn-primary" disabled={!idle} onClick={() => void prepareRetry()}>重新辨識…</button>}<button className="btn" onClick={() => void discard()}>{clip.running || busy ? "取消並清除音訊" : "清除音訊"}</button></div>
      {!idle && <p className="helper-text">目前聽寫結束後可重試。</p>}
      {confirm && !busy && <div className="config-warning"><p>{retryDisclosure(provider ?? undefined).text}</p><div className="service-actions"><button className="btn-primary" disabled={!idle} onClick={() => void retry()}>重新辨識</button><button className="btn" onClick={() => setConfirm(false)}>返回</button></div></div>}
    </>}
    {error && <p className="config-error" role="alert">{error}</p>}
    {message && <p role="status">{message}</p>}
    {!clip && <button className="text-button" onClick={() => { setMessage(""); setError(""); }}>關閉</button>}
  </section>;
}
