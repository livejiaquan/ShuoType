import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { Row } from "../ui";
import { AppIcon } from "./BrandMark";
import { checkForUpdate, UPDATE_CHANGED, type UpdateView } from "../updateCheck";
import { failureActions, installLabel, installUpdate, useInstallState } from "../updateInstall";

/** 關於頁頁首（圖示、名稱、版本、檢查或安裝更新）與自動檢查開關。自動檢查只向 GitHub 查版本號，按下更新才下載。 */
export default function UpdateSettings({ version }: { version: string }) {
  const [view, setView] = useState<UpdateView | null>(null);
  const [checking, setChecking] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    checkForUpdate(false).then((value) => { if (alive) setView(value); }).catch(() => {});
    return () => { alive = false; };
  }, []);
  const checkNow = async () => {
    setChecking(true); setMessage(null);
    try {
      const value = await checkForUpdate(true);
      setView(value);
      setMessage(value.error ? `無法檢查：${value.error}` : value.newer ? null : value.latest ? "已是最新版本。" : "目前查不到正式版本。");
      window.dispatchEvent(new Event(UPDATE_CHANGED));
    } catch (reason) {
      setMessage(`無法檢查：${String(reason)}`);
    } finally {
      setChecking(false);
    }
  };
  const toggle = async (enabled: boolean) => {
    try {
      await invoke("set_update_check_enabled", { enabled });
      setView((current) => current && { ...current, enabled });
    } catch (reason) {
      setMessage(String(reason));
    }
  };
  const newer = view?.newer && view.latest;
  const install = useInstallState();
  const openPage = () => void invoke("open_release_page").catch((reason) => setMessage(String(reason)));
  return <>
    {/* 頁首：圖示、名稱、版本；標語獨立一行，有新版時不會被蓋掉。 */}
    <header className="about-header">
      <AppIcon className="about-icon" />
      <div className="about-title">
        <h2>ShuoType</h2>
        <p className="about-version"><span>v{version}</span>{newer && <span className="about-newer">{view.can_install ? `有新版 v${view.latest}。` : `有新版 v${view.latest} 可下載。`}</span>}</p>
      </div>
      {newer && view.can_install ? <button className="btn-primary" disabled={install.status === "running"} onClick={() => void installUpdate()}>{install.status === "running" ? installLabel(install.progress) : "更新並重新啟動"}</button>
        : newer ? <button className="btn-primary" onClick={openPage}>下載新版</button>
        : <button className="btn" disabled={checking} onClick={() => void checkNow()}>{checking ? "檢查中…" : "檢查更新"}</button>}
    </header>
    <p className="about-tagline">使用者可掌控資料去向的 macOS 聽寫工具。</p>
    {message && <p className="helper-text update-message" role="status">{message}</p>}
    {install.status === "failed" && <p className="helper-text update-message" role="alert">{install.message}{failureActions(install.code).downloadPage && <> <button type="button" className="text-button" onClick={openPage}>到下載頁</button></>}</p>}
    <Row label="自動檢查更新" sub="每天向 GitHub 查一次最新版本號，不傳使用資料。">
      <label className="local-only-control"><input type="checkbox" role="switch" aria-label="自動檢查更新" checked={view?.enabled ?? true} disabled={!view} onChange={(event) => void toggle(event.target.checked)} /></label>
    </Row>
  </>;
}

