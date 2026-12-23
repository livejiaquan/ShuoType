import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { DictationEvent, PendingResult, Status } from "../types";
import AudioRecovery from "../components/AudioRecovery";
import { useTextSize } from "../textSize";
import { dictationFailureCopy } from "../recoveryCopy";

export default function Recovery() {
  useTextSize();
  const [pending, setPending] = useState<PendingResult | null>(null);
  const [notice, setNotice] = useState<DictationEvent | null>(null);
  const [idle, setIdle] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [loaded, setLoaded] = useState(false);
  const requestVersion = useRef(0);
  const invalidate = useCallback(() => { ++requestVersion.current; }, []);
  const [retried, setRetried] = useState(false);
  const reload = useCallback(async () => {
    const version = ++requestVersion.current;
    try {
      const [result, event, status] = await Promise.all([invoke<PendingResult | null>("get_pending_result"), invoke<DictationEvent | null>("get_recovery_notice"), invoke<Status>("get_status")]);
      if (version !== requestVersion.current) return;
      setPending(result); setNotice(event); setIdle(status.dictation_state === "idle"); setLoaded(true);
    } catch { if (version === requestVersion.current) setError("無法讀取保留結果，請重試或打開設定。"); }
  }, []);
  useEffect(() => {
    void reload();
    const visible = () => { if (document.visibilityState === "visible") { setMessage(""); void reload(); } };
    document.addEventListener("visibilitychange", visible);
    const unlisten = listen<DictationEvent>("dictation-status", () => { setRetried(false); setMessage(""); void reload(); });
    const timer = window.setInterval(() => { if (document.visibilityState === "visible") void reload(); }, 2000);
    return () => { invalidate(); document.removeEventListener("visibilitychange", visible); window.clearInterval(timer); void unlisten.then((stop) => stop()); };
  }, [reload, invalidate]);
  const copy = async () => {
    if (!pending) return;
    try { await invoke("copy_text", { text: pending.text }); setError(""); setMessage("已複製。回到輸入框，按 ⌘V 貼上。"); }
    catch { setError("複製失敗。可以選取下方文字，手動複製。"); }
  };
  const command = (name: string) => invoke(name).catch(() => setError("操作未完成，請重試。"));
  const failure = dictationFailureCopy(notice?.outcome);
  const currentText = pending && (!notice || notice.recovery_available || (retried && pending.reason === "manual_retry"));
  const translationFailed = currentText && pending.reason === "translate_failed";
  return <main className="recovery-window" aria-label="聽寫復原">
    <span className="eyebrow">SHUOTYPE</span>
    <h1>{!loaded ? "正在取回這次結果…" : translationFailed ? failure.title : currentText ? "文字還在，不用重講。" : failure.title}</h1>
    <p>{translationFailed ? failure.detail : currentText ? "先確認輸入框是否已有文字，再複製需要的結果，避免重複貼上。" : failure.detail}</p>
    <AudioRecovery idle={idle} onRecovered={() => { setRetried(true); void reload(); }} />
    {pending && <>{!currentText && <h2>先前保留的文字</h2>}<div className="recovery-text" tabIndex={0}>{pending.text}</div><button className="btn-primary" onClick={() => void copy()}>複製結果</button></>}
    {message && <p className="save-feedback" role="status">{message}</p>}
    {error && <p className="config-error" role="alert">{error}<button className="btn" onClick={() => { setError(""); void reload(); }}>重試</button></p>}
    <div className="service-actions"><button className="btn" onClick={() => void command("dismiss_recovery")}>稍後處理</button><button className="text-button" onClick={() => void command("open_recovery_settings")}>前往設定</button></div>
    <p className="helper-text">關閉這個視窗不會刪除文字。保留結果可在 ShuoType 取回；結束 App 後會清除。</p>
  </main>;
}
