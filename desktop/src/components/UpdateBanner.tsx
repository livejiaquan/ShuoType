import { invoke } from "@tauri-apps/api/core";
import type { UpdateView } from "../updateCheck";
import { failureActions, installLabel, installUpdate, resetInstall, useInstallState } from "../updateInstall";

/** 首頁的新版提示。能在 App 內更新的版本直接更新，其餘打開下載頁。 */
export default function UpdateBanner({ update, onSkip }: { update: UpdateView; onSkip: () => void }) {
  const install = useInstallState();
  const openPage = () => void invoke("open_release_page").catch(() => { /* 開不了瀏覽器時保留提示 */ });
  if (install.status === "running") {
    return <div className="setup-prompt is-busy" role="status">
      <span>正在更新到 <b>ShuoType {update.latest}</b>：{installLabel(install.progress)}</span>
    </div>;
  }
  if (install.status === "failed") {
    const actions = failureActions(install.code);
    return <div className="setup-prompt" role="alert">
      <span>{install.message}</span>
      <span className="acts">
        {actions.downloadPage && <button className="ghost" onClick={openPage}>到下載頁</button>}
        {actions.retry
          ? <button className="btn-primary" onClick={() => void installUpdate()}>再試一次</button>
          : <button className="ghost" onClick={resetInstall}>知道了</button>}
      </span>
    </div>;
  }
  return <div className="setup-prompt" role="status">
    <span><b>ShuoType {update.latest}</b> 已推出（目前 {update.current}）。</span>
    <span className="acts">
      <button className="ghost" onClick={onSkip}>略過這版</button>
      {update.can_install
        ? <button className="btn-primary" onClick={() => void installUpdate()}>更新並重新啟動</button>
        : <button className="btn-primary" onClick={openPage}>下載</button>}
    </span>
  </div>;
}
