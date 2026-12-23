import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import LocalModelSetup from "../components/LocalModelSetup";
import PermissionSetup from "../components/PermissionSetup";
import PolishSetup from "../components/PolishSetup";
import SpeechSettings from "../components/SpeechSettings";
import MicrophonePermission from "../components/MicrophonePermission";
import { microphoneBlocked, speechReady, type DownloadProgress, type MicLevel, type Status } from "../types";
import type { DownloadKind } from "../downloadState";
import { hotkeyText } from "../hotkeyText";
import HotkeySettings from "../components/HotkeySettings";
import { Hotkey, LevelBar } from "../ui";
import MicrophoneRow from "../components/MicrophoneRow";
import "../styles/onboarding.css";
import { inputDeviceState, practiceRouteNote } from "../speechRoute";

export default function Onboarding({ status, mic, progress, onDownloadStart, refresh, onToast, onDone, initialStep = null }: {
  status: Status; mic: MicLevel; progress: DownloadProgress | null;
  onDownloadStart: (kind: DownloadKind) => void; refresh: () => void | Promise<void>; onToast: (message: string) => void;
  /** skippedPractice：使用者在第 4 步按了「略過，稍後再試」，後端免除「完成一次貼上」檢查。 */
  onDone: (skippedPractice: boolean) => void;
  /** 指定開啟的步驟（首頁「試說一句」直接開練習框）；不給就開第一個未完成的步驟。只在開啟時讀一次。 */
  initialStep?: number | null;
}) {
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<number | null>(initialStep);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  // 第 4 步可略過：外接鍵盤沒有 fn 鍵等情況不會卡在這裡。
  const [skippedPractice, setSkippedPractice] = useState(false);
  const permissions = status.accessibility && status.hotkey_active;
  // 收音通過紀錄只代表「當時」聽得到；最後一支麥克風拔掉後這一步就不算完成（與首頁、側欄同一套裝置判斷）。
  const devices = inputDeviceState(status);
  const micAvailable = !devices.unavailable;
  const microphone = !microphoneBlocked(status) && micAvailable && (mic.passed || status.mic_test_passed_this_launch);
  const service = speechReady(status);
  // 練習框：進到第 4 步時記下貼上次數，之後次數增加且框內出現文字就算完成。
  const [practiceText, setPracticeText] = useState("");
  const [practiceBaseline, setPracticeBaseline] = useState<number | null>(null);
  // 進到這一步之前的貼上（例如先前在別的 App 聽寫過）不算這次練習送出的。
  const pastedSincePractice = practiceBaseline !== null && status.successful_pastes_this_launch > practiceBaseline;
  const practiceDone = pastedSincePractice && practiceText.trim() !== "";
  const dictationDone = practiceDone || (pastedSincePractice && confirmed);
  const polishOn = status.effective_mode === "intent";
  const complete = [service, permissions, microphone, dictationDone, polishOn];
  const checks = complete.slice(0, 3).filter(Boolean).length;
  const active = selected ?? Math.min(complete.findIndex((done) => !done) === -1 ? 3 : complete.findIndex((done) => !done), 3);
  // 第 5 步可跳過：不計入必要進度，也不會自動跳過去。
  const titles = ["選擇服務", "允許貼上", "確認收音", "試說一句", "AI 整理（選用）"];
  const canFinish = status.setup_completed || (checks === 3 && (dictationDone || skippedPractice));
  const canSkipPractice = !status.setup_completed && checks === 3 && !dictationDone;
  const missingSteps = complete.slice(0, 4).flatMap((done, index) => done || (index === 3 && skippedPractice) ? [] : [index + 1]);
  const call = useCallback(async (command: string, args?: Record<string, unknown>) => {
    setBusy(true); setError(null);
    try { const result = await invoke(command, args); refresh(); return result; }
    catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }, [refresh]);
  // 進到收音步驟就自動開始；已通過就不重測（mic_test_start 會清掉通過紀錄）。
  const micStep = active === 2;
  const micCanStart = !microphoneBlocked(status) && micAvailable && status.dictation_state === "idle" && !microphone && !mic.active;
  const micAutoStarted = useRef(false);
  useEffect(() => {
    if (!micStep) { micAutoStarted.current = false; return; }
    if (!micCanStart || micAutoStarted.current) return;
    micAutoStarted.current = true;
    void call("mic_test_start");
  }, [call, micCanStart, micStep]);
  // 練習框有焦點時才允許聽寫結果貼進 ShuoType；離開這一步或卸載時一定關掉。
  const practiceStep = active === 3;
  const practiceHeartbeat = useRef<number | null>(null);
  const setPracticeTarget = useCallback((on: boolean) => {
    if (practiceHeartbeat.current !== null) { window.clearInterval(practiceHeartbeat.current); practiceHeartbeat.current = null; }
    if (on) practiceHeartbeat.current = window.setInterval(() => { void invoke("set_practice_target", { active: true }).catch(() => {}); }, 20_000);
    void invoke("set_practice_target", { active: on }).catch(() => {});
  }, []);
  const pastesNow = status.successful_pastes_this_launch;
  useEffect(() => {
    if (practiceStep) setPracticeBaseline((current) => current ?? pastesNow);
  }, [pastesNow, practiceStep]);
  useEffect(() => {
    if (!practiceStep) return;
    return () => setPracticeTarget(false);
  }, [practiceStep, setPracticeTarget]);
  const go = (step: number) => {
    if (mic.active && step !== 2) void call("mic_test_stop");
    // 從步驟條直接跳到第 5 步也算略過練習，不然第 5 步的「完成」會停用、要自己回第 4 步按略過。
    if (step === 4 && canSkipPractice) setSkippedPractice(true);
    setSelected(step); setError(null);
  };
  return <div className="page-in setup-page">
    <div className="page-heading"><h1>{status.setup_completed ? "檢查聽寫設定" : "開始使用 ShuoType"}</h1></div>
    <nav className="onboarding-progress" aria-label="首次設定步驟">{titles.map((title, index) => <button key={title} className={active === index ? "current" : complete[index] ? "done" : ""} aria-current={active === index ? "step" : undefined} onClick={() => go(index)}><span>{index + 1}</span>{title}{/* 完成／目前步驟由進度條顏色表示，「選用」已寫在標題裡；只標出例外（已略過）。 */}{index === 3 && skippedPractice && !complete[index] ? <small>已略過</small> : complete[index] && <small className="sr-only">已完成</small>}</button>)}</nav>
    {/* 窄版（視窗窄或文字放大）時步驟條收成一行，不佔掉可用高度。 */}
    <p className="onboarding-step-compact" aria-hidden="true">第 {active + 1} / {titles.length} 步：{titles[active]}</p>
    {error && <div className="config-error" role="alert">{error}</div>}
    <section className="setup-panel" aria-label={`第 ${active + 1} 步：${titles[active]}`}>
      {active === 0 && <><div className="setup-step-top"><div><h2>選擇誰來辨識你的聲音</h2><p>選擇雲端辨識服務（多家有免費額度），或下載模型在本機辨識。</p></div></div><SpeechSettings status={status} refresh={refresh} localDetail={<LocalModelSetup status={status} progress={progress} refresh={refresh} onDownloadStart={() => onDownloadStart("stt")} />} /></>}
      {active === 1 && <><div className="setup-step-top"><div><h2>允許快捷鍵與貼上</h2><p>ShuoType 需要「輔助使用」，才能接收快捷鍵、將文字貼進你正在使用的 App。</p></div></div><PermissionSetup status={status} refresh={refresh} /></>}
      {active === 2 && <><div className="setup-step-top"><div><h2>確認麥克風聽得到</h2><p>說幾個字，確認音量條有反應。測試不辨識、不保存、不傳送音訊。</p></div></div>
        <MicrophonePermission status={status} call={(command) => void call(command)} />
        {/* 與設定頁同一個麥克風列與選擇視窗，不另做一套下拉選單。 */}
        <div className="setup-mic-row"><MicrophoneRow status={status} mic={mic} onChanged={() => void refresh()} /></div>
        {devices.unavailable && <p className="helper-text" role="status">{devices.note}</p>}
        <div className="mic-setup-controls"><LevelBar level={mic.level} active={mic.active} /><button className={`btn ${mic.active ? "recording" : ""}`} disabled={busy || (!mic.active && (microphoneBlocked(status) || !micAvailable)) || status.dictation_state !== "idle"} onClick={() => void call(mic.active ? "mic_test_stop" : "mic_test_start")}>{mic.active ? "停止測試" : mic.timed_out ? "再測一次" : "開始測試"}</button></div>
        {microphone && <p className="save-feedback" role="status">收音正常，可以繼續。</p>}{mic.timed_out && !microphone && <p className="config-error setup-mic-timeout" role="status">還沒收到足夠音量，請檢查輸入裝置與麥克風權限後再試。</p>}
      </>}
      {active === 3 && <div className="first-dictation">
        <h2>讓文字出現在游標處</h2>
        <p>點一下下面的練習框，按住 <Hotkey combo={status.hotkey} /> 說「明天下午三點開會」，放開後文字會出現在框裡。</p>
        <p className="helper-text practice-route">{practiceRouteNote(status)}</p>
        <textarea className="select practice-input" aria-label="練習輸入框" placeholder={`點這裡，按住 ${hotkeyText(status.hotkey)} 說一句話`} value={practiceText}
          onFocus={() => setPracticeTarget(true)} onBlur={() => setPracticeTarget(false)} onChange={(event) => setPracticeText(event.target.value)} />
        <p className={practiceDone ? "save-feedback" : "helper-text"} role="status">{practiceDone ? "成功了，文字已貼進練習框。" : pastedSincePractice ? "ShuoType 已送出貼上，請確認輸入框內的結果。" : checks === 3 || (status.setup_completed && service && permissions && micAvailable && !microphoneBlocked(status)) ? "準備好了，等你完成第一次聽寫。" : "請先完成前三項準備，再試說一句。"}</p>
        {pastedSincePractice && !practiceDone && <label className="check-row"><input type="checkbox" checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} /><span>我確認文字已出現在輸入框</span></label>}
        {/* 疑難排解一律收起：照著做的人只需要上面那一句和練習框。 */}
        <details className="setup-trouble">
          <summary>按了沒反應？</summary>
          <p className="helper-text">外接鍵盤可能沒有 fn 鍵，可以在下面換成其他按鍵。</p>
          <HotkeySettings status={status} refresh={() => void refresh()} onToast={onToast} actions={["hotkey"]} title="聽寫快捷鍵" showLanguage={false} />
          <p className="helper-text">有辨識出文字卻沒貼上時，ShuoType 會保留結果讓你複製。</p>
          <div className="setup-note-row"><p className="helper-text">也可以在其他 App 試試看。</p><button className="btn" disabled={busy} onClick={() => void call("open_dictation_practice")}>打開 TextEdit</button></div>
        </details>
      </div>}
      {active === 4 && <PolishSetup status={status} refresh={refresh} />}
    </section>
    <div className="setup-navigation">
      {active > 0 && <button className="btn" disabled={busy} onClick={() => go(active - 1)}>上一步</button>}
      <span className="helper-text">{active === 4 && !canFinish ? `先完成第 ${missingSteps.join("、")} 步，才能完成首次設定。` : active < 3 && !complete[active] ? "完成這一步後即可繼續。" : `${active + 1} / ${titles.length}`}</span>
      {active < 3 && <button className="btn-primary" disabled={busy || !complete[active]} onClick={() => go(active + 1)}>下一步：{titles[active + 1]}</button>}
      {active === 3 && canSkipPractice && <button className="btn" disabled={busy} onClick={() => { setSkippedPractice(true); go(4); }}>略過，稍後再試</button>}
      {active === 3 && !canSkipPractice && <button className="btn-primary" disabled={!canFinish || busy} onClick={() => go(4)}>下一步：{titles[4]}</button>}
      {active === 4 && <button className="btn-primary" disabled={!canFinish || busy} onClick={() => onDone(skippedPractice && !dictationDone)}>{status.setup_completed ? "回首頁" : "完成首次設定"}</button>}
    </div>
  </div>;
}
