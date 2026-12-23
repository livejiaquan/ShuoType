import { Row } from "../ui";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

interface Learning { enabled: boolean }

export default function EditLearning({ focusRequested = false, onFocusHandled }: { focusRequested?: boolean; onFocusHandled?: () => void }) {
  const toggleRef = useRef<HTMLInputElement>(null);
  const [state, setState] = useState<Learning | null>(null);
  const [loadError, setLoadError] = useState("");
  const [saveError, setSaveError] = useState("");
  const error = saveError || loadError;
  const [busy, setBusy] = useState(false);
  const gate = useRef(false);
  const version = useRef(0);
  const invalidate = useCallback(() => { ++version.current; }, []);
  const reload = useCallback(async () => {
    if (gate.current) return;
    const request = ++version.current;
    try {
      const next = await invoke<Learning>("get_edit_learning");
      if (request === version.current && next) { setState(next); setLoadError(""); }
    } catch { if (request === version.current) setLoadError("無法讀取修改學習，請重試。"); }
  }, []);
  // 這個開關只有這裡會改，打開時讀一次就好，不輪詢。
  useEffect(() => {
    void reload();
    return invalidate;
  }, [reload, invalidate]);
  const change = async (command: string, args: Record<string, unknown>) => {
    if (gate.current) return;
    gate.current = true; ++version.current; setBusy(true); setSaveError("");
    try { setState(await invoke<Learning>(command, args)); }
    catch { setSaveError("變更未能儲存，原設定保持不變。請重試。"); }
    finally { gate.current = false; setBusy(false); }
  };
  useEffect(() => {
    if (!focusRequested || !state || !toggleRef.current) return;
    toggleRef.current.scrollIntoView?.({ block: "center" });
    toggleRef.current.focus(); onFocusHandled?.();
  }, [focusRequested, state, onFocusHandled]);
  return <>
    <Row label="從你的修正學習" sub="貼上後你改掉的詞，ShuoType 會在本機記住並加進字典。">
      <label className="local-only-control"><input ref={(node) => { toggleRef.current = node; }} type="checkbox" role="switch" aria-label="從你的修正學習" checked={state?.enabled ?? false} disabled={!state || busy} onChange={(event) => void change("set_edit_learning", { enabled: event.target.checked })} /></label>
    </Row>
    {error && <p className="config-error" role="alert">{error}<button className="btn" disabled={busy} onClick={() => { setSaveError(""); void reload(); }}>重試</button></p>}
  </>;
}
