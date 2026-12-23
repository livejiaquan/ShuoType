import { onSttServicesChanged } from "../sttServicesEvents";
import { HISTORY_CHANGED } from "../historyEvents";
import TypingSpeedPopover from "../components/TypingSpeedPopover";
import InfoPopover from "../components/InfoPopover";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import type { DictationEvent, Status } from "../types";
import { Hotkey, IconGlobe, IconMic, IconPen } from "../ui";
import { ACTION_DEFAULTS } from "../hotkeySettings";
import { TARGET_LANGUAGE_NAMES } from "../languages";
import ActivityCalendar from "../components/ActivityCalendar";
import DataRouteSummary from "../components/DataRouteSummary";
import { compactCharacters, durationParts, savedMinutes, typingSpeed, type UsageStats } from "../usageStats";
import type { SttServicesView } from "../components/SttServices";
import { checkForUpdate, UPDATE_CHANGED, type UpdateView } from "../updateCheck";
import { dictationReadiness } from "../speechRoute";
import { dayText } from "../dayText";
import "../styles/home.css";

export default function Home({ status, gotoSetup, gotoSettings, gotoSpeechSettings }: {
  /** gotoSetup 開到第一個未完成的步驟。 */
  status: Status; gotoSetup: () => void; gotoSettings: () => void; gotoSpeechSettings: () => void;
}) {
  // 換手說明：只在未確認、且已啟用兩家以上雲端服務時顯示；「＜服務名＞」為排第二的服務。
  const [failoverNext, setFailoverNext] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    let version = 0;
    const reload = () => {
      const token = ++version;
      invoke<SttServicesView>("get_stt_services").then((v) => {
        const enabled = v && Array.isArray(v.services) ? v.services.filter((s) => s.enabled) : [];
        if (alive && token === version) setFailoverNext(v?.failover_ack === false && enabled.length >= 2 ? enabled[1].name : null);
      }).catch(() => { /* 讀不到就不顯示 */ });
    };
    reload();
    const unsubscribe = onSttServicesChanged(reload);
    return () => { alive = false; unsubscribe(); };
  }, []);
  // 有新版通知：啟動時與每 6 小時問一次後端（後端 24 小時內沿用上次結果、關閉時不連網）。
  const [update, setUpdate] = useState<UpdateView | null>(null);
  useEffect(() => {
    let alive = true;
    const load = () => { checkForUpdate(false).then((value) => { if (alive) setUpdate(value); }).catch(() => { /* 查不到就不顯示 */ }); };
    load();
    const timer = window.setInterval(load, 6 * 60 * 60 * 1000);
    window.addEventListener(UPDATE_CHANGED, load);
    return () => { alive = false; window.clearInterval(timer); window.removeEventListener(UPDATE_CHANGED, load); };
  }, []);
  const skipUpdate = () => {
    if (!update?.latest) return;
    invoke("skip_update_version", { version: update.latest }).then(() => setUpdate({ ...update, skipped: true })).catch(() => { /* 失敗時保留提示 */ });
  };
  const ackFailover = () => { invoke("ack_stt_failover").then(() => setFailoverNext(null)).catch(() => { /* 失敗時保留橫幅，下次再確認 */ }); };
  const [savedTypingSpeed, setSavedTypingSpeed] = useState<number | null>(null);
  useEffect(() => { setSavedTypingSpeed(null); }, [status.typing_speed_cpm]);
  const currentTypingSpeed = savedTypingSpeed ?? typingSpeed(status.typing_speed_cpm);
  const [stats, setStats] = useState<UsageStats | null>(null);
  const [loading, setLoading] = useState(true);
  const [statsError, setStatsError] = useState("");
  const statsGeneration = useRef(0);
  const reload = useCallback(async () => {
    const generation = ++statsGeneration.current;
    try {
      const next = await invoke<UsageStats>("get_usage_stats");
      if (generation === statsGeneration.current) { setStats(next); setStatsError(""); }
    }
    catch { if (generation === statsGeneration.current) setStatsError("暫時無法讀取使用統計。"); }
    finally { if (generation === statsGeneration.current) setLoading(false); }
  }, []);
  useEffect(() => {
    void reload();
    const refresh = () => { if (document.visibilityState === "visible") void reload(); };
    const timer = window.setInterval(refresh, 30000);
    document.addEventListener("visibilitychange", refresh);
    const changed = () => { setStats(null); setLoading(true); void reload(); };
    window.addEventListener(HISTORY_CHANGED, changed);
    return () => { window.clearInterval(timer); document.removeEventListener("visibilitychange", refresh); window.removeEventListener(HISTORY_CHANGED, changed); };
  }, [reload, status.history_enabled]);
  // 只在一次聽寫結束（歷史已寫入）時重讀；錄音中、處理中的狀態切換不必每次都重算整份歷史。
  useEffect(() => {
    const unlisten = listen<DictationEvent>("dictation-status", (event) => { if (event.payload.phase === "finished") void reload(); });
    return () => { void unlisten.then((stop) => stop()).catch(() => {}); };
  }, [reload]);
  const speed = stats && stats.total_duration_s > 0 ? Math.round(stats.timed_characters / stats.total_duration_s * 60) : null;
  const saved = stats ? savedMinutes(stats, currentTypingSpeed) : null;
  const hotkeyEnabled = ({ action, combo }: { action: string; combo: string }) => combo.trim() && !status.hotkey_disabled_actions?.some((item) => item.action === action);
  // 設定檔讀不到時 setup_completed 只是預設值：上方已說明設定檔問題，這裡只看其他真正擋住聽寫的原因。
  const readiness = dictationReadiness(status.config_error ? { ...status, setup_completed: true } : status);
  const shortcuts = [
    { label: "聽寫", action: "hotkey", combo: status.hotkey, icon: <IconMic />, hint: "按住說話，放開就貼上" },
    { label: "翻譯", action: "translate_hotkey", combo: status.translate_hotkey ?? ACTION_DEFAULTS.translate_hotkey, icon: <IconGlobe />, hint: `說中文，貼上${TARGET_LANGUAGE_NAMES[status.target_language ?? "en"] ?? "英文"}` },
    { label: "改寫", action: "rewrite_hotkey", combo: status.rewrite_hotkey ?? ACTION_DEFAULTS.rewrite_hotkey, icon: <IconPen />, hint: "先選取，再說怎麼改" },
  ].filter(hotkeyEnabled);
  const rescueShortcuts = [
    { label: "貼上上一筆", action: "paste_last_hotkey", combo: status.paste_last_hotkey ?? ACTION_DEFAULTS.paste_last_hotkey },
    { label: "換回原文", action: "revert_raw_hotkey", combo: status.revert_raw_hotkey ?? ACTION_DEFAULTS.revert_raw_hotkey },
  ].filter(hotkeyEnabled);
  // 從來沒有聽寫過（不是讀取失敗）：首頁改顯示一句引導，不擺整片 0。
  const empty = Boolean(stats && stats.total_dictations === 0 && stats.daily.length === 0);
  const timeValue = (seconds: number) => durationParts(seconds).map((part) => <span className="metric-part" key={part.unit}><strong>{part.value}</strong><span>{part.unit === "分" ? "分鐘" : part.unit}</span></span>);
  return <div className="page-in home-page">
    {/* 還不能聽寫（含首次設定沒做完）只在右欄卡片說一次；上方橫幅只放別的事，而且一次一條。 */}
    {status.config_error ? <div className="setup-prompt" role="alert"><span><b>讀不到設定檔</b>，ShuoType 先用預設值執行，變更不會儲存。修好或移走 <code>~/.shuotype/config.json</code> 後重新打開 ShuoType。</span></div>
      // 換手說明等能聽寫了再講：沒按「知道了」之前後端只會改用本機，不會送到第二家。
      : failoverNext && readiness.ready ? <div className="setup-prompt" role="status">
        <span>辨識失敗時會自動改用下一個服務。排在後面的 <b>{failoverNext}</b> 會在前一家失敗時收到你的音訊。</span>
        <span className="acts"><button className="ghost" onClick={gotoSpeechSettings}>查看順序</button><button className="btn-primary" onClick={ackFailover}>知道了</button></span>
      </div>
      : update?.newer && !update.skipped && update.latest ? <div className="setup-prompt" role="status">
        <span><b>ShuoType {update.latest}</b> 已推出（目前 {update.current}）。</span>
        <span className="acts"><button className="ghost" onClick={skipUpdate}>略過這版</button><button className="btn-primary" onClick={() => void invoke("open_release_page").catch(() => {})}>下載</button></span>
      </div> : null}
    <div className="home-stage">
      <header className="page-heading dashboard-heading"><h1>說話，讓想法成形。</h1></header>
      <section className="dashboard-primary" aria-labelledby="insights-title">
        <div className="section-heading dashboard-section-heading"><h2 id="insights-title">活動</h2>{stats && !empty && <InfoPopover label="統計範圍與計算方式">
          <span>{stats.first_day ? `統計自${dayText(stats.first_day)}起本機保存的聽寫，清除歷史會一併清除。` : "統計本機保存的聽寫，清除歷史會一併清除。"}</span>
          <span>字數含標點、不含空白，沒有文字的錄音不計入。</span>
          {stats.missing_duration > 0 && <span>{stats.missing_duration} 筆舊紀錄缺少時長，只計入字數與次數。</span>}
          {stats.skipped_records > 0 && <span>{stats.skipped_records} 筆紀錄無法讀取，沒有計入。</span>}
        </InfoPopover>}</div>
        {statsError && <div className="config-error" role="alert">{statsError}<button className="btn" disabled={loading} aria-busy={loading} onClick={() => { setLoading(true); void reload(); }}>{loading ? "重試中…" : "重試"}</button></div>}
        {loading && <div className="card history-state" role="status">正在讀取使用紀錄…</div>}
        {/* 還沒有任何紀錄：不擺一整片 0，只說一句怎麼開始。歷史保存關閉時由下方那句說明代替。 */}
        {stats && empty && status.history_enabled && <p className="card home-empty">還沒有聽寫紀錄。說完第一句，這裡就會開始累積。</p>}
        {stats && !empty && <>
          <dl className="usage-metrics" aria-label="累積使用統計">
            <div className="metric-card"><dt>聽寫字數</dt><dd><strong>{compactCharacters(stats.total_characters)}</strong><span>字</span></dd></div>
            <div className="metric-card"><dt>節省時間<TypingSpeedPopover value={currentTypingSpeed} onSaved={setSavedTypingSpeed} /></dt><dd>{saved === null ? <><strong>—</strong><span>缺少時長</span></> : timeValue(saved * 60)}</dd></div>
            <div className="metric-card"><dt>平均口述速度</dt><dd><strong>{speed === null ? "—" : speed.toLocaleString("zh-TW")}</strong><span>字／分</span></dd></div>
            <div className="metric-card"><dt>總聽寫時間</dt><dd>{timeValue(stats.total_duration_s)}</dd></div>
          </dl>
          <ActivityCalendar stats={stats} />
        </>}
        {!status.history_enabled && <p className="history-paused">歷史保存已關閉；新的聽寫不會累積到這裡。<button className="text-button" onClick={gotoSettings}>管理歷史保存</button></p>}
      </section>
    </div>
    <aside className="dashboard-rail" aria-label="聽寫資訊">
        <section className="card shortcut-card" aria-labelledby="shortcuts-title">
        {/* 一切正常時不放狀態；還不能聽寫才說卡在哪一步並給設定入口。只播報原因，按鈕在 live region 外。 */}
        <div role="status">{!readiness.ready && <div className="dictation-blocked">
          <span className="dictation-blocked-text"><strong>還不能聽寫</strong><small>{readiness.detail}</small></span>
          <button className="btn" onClick={gotoSetup}>{status.setup_completed ? "前往設定" : "繼續設定"}</button>
        </div>}</div>
        <h2 id="shortcuts-title">快捷鍵</h2>
        {shortcuts.length > 0 ? <ul>{shortcuts.map(({ label, combo, icon, hint }) => <li key={label}>
          <span className="shortcut-icon" aria-hidden="true">{icon}</span><strong>{label}</strong><Hotkey combo={combo} symbols /><small>{hint}</small>
        </li>)}</ul> : <p className="helper-text">快捷鍵已關閉</p>}
        {rescueShortcuts.length > 0 && <div className="shortcut-extras">{rescueShortcuts.map(({ label, combo }) => <div className="shortcut-extra" key={label}>
          <span>{label}</span><Hotkey combo={combo} symbols />
        </div>)}</div>}</section>
        <DataRouteSummary status={status} onManage={gotoSettings} />
    </aside>
  </div>;
}
