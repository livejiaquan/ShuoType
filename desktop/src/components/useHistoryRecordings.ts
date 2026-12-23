import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

export interface SavedRecording { id: string; created_at: number; duration_s: number; status: string }
interface Overview { entries: SavedRecording[]; history_enabled: boolean; provider: string; running_id: string | null }

/** Retry / delete commands for recordings, presented on the owning history row. */
export default function useHistoryRecordings(onRecovered: () => void) {
  const [data, setData] = useState<Overview | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [message, setMessage] = useState("");
  const [result, setResult] = useState<{ id: string; text: string } | null>(null);
  const gate = useRef(false);
  const generation = useRef(0);
  const loadGeneration = useRef(0);
  const load = useCallback(async () => {
    const token = ++loadGeneration.current;
    try {
      const overview = await invoke<Overview>("get_recordings");
      if (token === loadGeneration.current && overview) { setData(overview); setError(""); }
    } catch (reason) { if (token === loadGeneration.current) setError(`無法讀取錄音：${String(reason)}`); }
  }, []);
  const dispose = useCallback(() => { ++generation.current; ++loadGeneration.current; }, []);
  useEffect(() => {
    // get_recordings 會掃整個錄音資料夾：視窗看不到時不輪詢，回到可見時補載一次。
    const visible = () => { if (document.visibilityState === "visible") void load(); };
    void load(); const timer = window.setInterval(visible, 30_000);
    document.addEventListener("visibilitychange", visible);
    return () => { clearInterval(timer); document.removeEventListener("visibilitychange", visible); dispose(); };
  }, [load, dispose]);
  const invalidate = useCallback((clearData = false) => { ++generation.current; ++loadGeneration.current; if (clearData) setData(null); setResult(null); setConfirm(null); setDeleting(null); }, []);
  const retry = async (id: string) => {
    if (gate.current || !data) return;
    gate.current = true; const token = ++generation.current;
    setBusy(id); setConfirm(null); setResult(null); setError(""); setMessage("");
    try {
      const text = await invoke<string>("retry_recording", { id, provider: data.provider });
      if (token === generation.current) { setResult({ id, text }); setMessage("重新辨識完成，請複製結果後自行貼上。"); onRecovered(); }
    } catch (reason) { if (token === generation.current) setError(String(reason)); }
    finally { gate.current = false; setBusy(null); await load(); }
  };
  const cancel = async () => {
    ++generation.current;
    try { await invoke("cancel_recording_retry"); setMessage("已取消重新辨識，錄音仍保留。"); await load(); }
    catch (reason) { setError(String(reason)); }
  };
  const remove = async (id: string) => {
    invalidate();
    try { await invoke("delete_recording", { id }); setMessage("錄音已刪除，歷史文字仍保留。"); await load(); }
    catch (reason) { setError(`刪除失敗：${String(reason)}`); }
  };
  return { data, error, busy: busy ?? data?.running_id, confirm, setConfirm, deleting, setDeleting, message, result, load, retry, cancel, remove, invalidate };
}
