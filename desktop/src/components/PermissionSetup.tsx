import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Status } from "../types";

interface Diagnostics { app_path: string; bundle_id: string; ad_hoc: boolean }

export default function PermissionSetup({ status, refresh }: { status: Status; refresh: () => void | Promise<void> }) {
  const [diagnostics, setDiagnostics] = useState<Diagnostics | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [autoSettled, setAutoSettled] = useState(false);
  const autoTried = useRef(false);
  const ready = status.accessibility && status.hotkey_active;
  useEffect(() => { void invoke<Diagnostics>("get_permission_diagnostics").then(setDiagnostics).catch(() => {}); }, []);
  const action = useCallback(async (command: string) => {
    setBusy(true); setError(""); setMessage("");
    try {
      const result = await invoke(command);
      await refresh();
      if (command === "retry_hotkey") setMessage(result ? "目前這份 ShuoType 已取得權限，快捷鍵監聽已開啟。" : "目前這份 ShuoType 仍未獲授權。若系統裡已勾選，請展開下方修復步驟。");
      if (command === "reset_accessibility") {
        setConfirmReset(false);
        setMessage("已清除 ShuoType 的舊授權。請在系統設定重新加入下方這份 App，再重新檢查；必要時結束並重開 ShuoType。");
      }
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }, [refresh]);
  // 看到授權就自動啟用一次；失敗才退回手動「重新檢查」與修復步驟。
  const needsHotkey = status.accessibility && !status.hotkey_active;
  const canAutoEnable = needsHotkey && status.dictation_state === "idle";
  useEffect(() => {
    if (!status.accessibility) { autoTried.current = false; setAutoSettled(false); return; }
    if (!canAutoEnable || autoTried.current) return;
    autoTried.current = true;
    void action("retry_hotkey").finally(() => setAutoSettled(true));
  }, [action, canAutoEnable, status.accessibility]);
  const autoEnabling = needsHotkey && !autoSettled;
  const disabled = busy || status.dictation_state !== "idle";
  return <div className="permission-setup">
    {/* 完成時只靠步驟條顏色與「下一步」表示，不另放「已就緒」膠囊。 */}
    {!ready && <div className="service-actions">
      <span className="pill amber">{autoEnabling ? "已授權，正在開啟快捷鍵" : status.accessibility ? "已授權，快捷鍵未開啟" : "目前 App 尚未獲授權"}</span>
      <p className="permission-next">{autoEnabling ? "ShuoType 已收到授權，正在自動開啟快捷鍵…" : status.accessibility ? "快捷鍵沒有自動開啟。按「重新檢查」再試一次，還是不行就看下方的修復步驟。" : "打開系統設定，找到 ShuoType 並允許「輔助使用」，再回到這裡。"}</p>
      {!autoEnabling && <><button className="btn-primary" disabled={disabled} onClick={() => void action("open_accessibility_settings")}>打開系統設定</button><button className="btn" disabled={disabled} onClick={() => void action("retry_hotkey")}>{busy ? "檢查中…" : "重新檢查"}</button></>}
    </div>}
    {message && !ready && !autoEnabling && <p className="helper-text" role="status">{message}</p>}
    {error && <p className="config-error" role="alert">{error}</p>}
    {!autoEnabling && <details className="permission-help">
      <summary>已勾選，還是不能用？</summary>
      <p>macOS 可能記住了另一份或更新前的 ShuoType。請確認授權的是目前執行的這份 App。</p>
      <ol><li>在「輔助使用」移除失效的 ShuoType 項目。</li><li>按「在 Finder 顯示」找到目前這份 App，再用系統設定的「＋」重新加入並開啟。</li><li>回來按「重新檢查」。若仍未生效，結束並重開 ShuoType。</li></ol>
      <div className="service-actions"><button className="btn" disabled={disabled} onClick={() => void action("reveal_current_app")}>在 Finder 顯示</button><button className="text-button" disabled={disabled} onClick={() => setConfirmReset(!confirmReset)}>清除 ShuoType 的舊授權…</button></div>
      {diagnostics && <details className="permission-diagnostics"><summary>查看目前 App 的位置與版本資訊</summary><code className="app-location">{diagnostics.app_path}</code>{diagnostics.ad_hoc && <p>這份 App 使用開發用臨時簽章，更新後可能需要重新授權。</p>}</details>}
      {confirmReset && <div className="config-warning"><p>只清除 ShuoType 的輔助使用授權，不影響其他 App。清除後必須由你在系統設定重新允許，ShuoType 不能代替你授權。</p><div className="service-actions"><button className="btn" disabled={disabled} onClick={() => void action("reset_accessibility")}>清除</button><button className="btn" disabled={disabled} onClick={() => setConfirmReset(false)}>取消</button></div></div>}
    </details>}
  </div>;
}
