import { HISTORY_CHANGED, historyWasCleared } from "./historyEvents";
import { dictationFailureCopy } from "./recoveryCopy";
import { dictationReadiness } from "./speechRoute";
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./index.css";
import type {
  DictationEvent,
  DownloadProgress,
  MicLevel,
  PendingResult,
  Status,
} from "./types";
import { toastAllowed, visiblePendingResult } from "./dictationState";
import AudioRecovery from "./components/AudioRecovery";
import { useTextSize } from "./textSize";
import { useMediaMatch } from "./useMediaMatch";
import Home from "./pages/Home";
import History from "./pages/History";
import Dictionary from "./pages/Dictionary";
import Onboarding from "./pages/Onboarding";
import Toast from "./components/Toast";
import Settings from "./pages/Settings";
import SettingsModal from "./components/SettingsModal";
import HelpMenu from "./components/HelpMenu";
import { BrandMark } from "./components/BrandMark";
import ReportDialog from "./components/ReportDialog";
import TooltipLayer from "./components/TooltipLayer";
import type { SettingsCategory } from "./settingsNavigation";
import { IconHistory, IconHome, IconSettings, IconBook } from "./ui";

type Page = "home" | "history" | "setup" | "words";
/** 後端 navigate-page 事件：選單列送字串；膠囊卡片送物件（pipeline.rs 的 VoiceTaskSettingsRequest）。 */
type NavigateRequest = string
  | { page: "polish"; focusTarget: "ai"; notice: string }
  | { page: "speech"; focusTarget: ""; notice: string }
  | { page: "microphone"; focusTarget: "microphone"; notice: string };

const NAV: { id: Page; label: string; icon: () => React.ReactElement }[] = [
  { id: "home", label: "首頁", icon: IconHome },
  { id: "history", label: "歷史紀錄", icon: IconHistory },
  { id: "words", label: "字典", icon: IconBook },
];

export default function App() {
  return <AppContent />;
}

/** 側欄「需要設定」的警示圖示（三角形驚嘆號），跟其他導覽圖示同線寬。 */
const IconAlert = () => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M10 3.2 17.4 16H2.6L10 3.2Z" /><path d="M10 8.2v3.6M10 13.9v.1" />
  </svg>
);

function AppContent() {
  const [page, setPage] = useState<Page>("home");
  // 首頁「試說一句」要直接開練習框；其他進入首次設定的路徑開第一個未完成的步驟。
  const [setupStep, setSetupStep] = useState<number | null>(null);
  useEffect(() => { if (page !== "setup") setSetupStep(null); }, [page]);
  const [settingsCategory, setSettingsCategory] = useState<SettingsCategory | null>(null);
  const [settingsOpener, setSettingsOpener] = useState<HTMLElement | null>(null);
  const [settingsFocusTarget, setSettingsFocusTarget] = useState<"learning" | "ai" | "microphone" | null>(null);
  const [settingsNavigationNotice, setSettingsNavigationNotice] = useState<string | null>(null);
  const openSettings = useCallback((category: SettingsCategory = "general", target: "learning" | "ai" | "microphone" | null = null, notice: string | null = null) => {
    setSettingsNavigationNotice(notice);
    setSettingsOpener(document.activeElement instanceof HTMLElement ? document.activeElement : null);
    setSettingsFocusTarget(target);
    setSettingsCategory(category);
  }, []);
  const [textSize, setTextSize] = useTextSize();
  // 窄視窗（例如並排在螢幕半邊）側欄只留圖示；大字模式另有上方導覽列，不收合。
  const compactSidebar = useMediaMatch("(max-width: 899px)") && textSize < 150;
  const mainRef = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
  }, [page]);
  const [status, setStatus] = useState<Status | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [progress, setProgress] = useState<DownloadProgress | null>(null);
  const [dictationEvent, setDictationEvent] = useState<DictationEvent | null>(null);
  const [pendingResult, setPendingResult] = useState<PendingResult | null>(null);
  const [mic, setMic] = useState<MicLevel>({ level: 0, active: false, generation: 0, passed: false, timed_out: false });
  const micGeneration = useRef(0);
  const dictationSession = useRef(0);
  const [toast, setToast] = useState<string | null>(null);
  const [reporting, setReporting] = useState(false);
  const micRef = useRef(false);
  const toastTimer = useRef<number | undefined>(undefined);

  const closeSettings = useCallback(() => {
    if (micRef.current) invoke("mic_test_stop").catch(() => {});
    setSettingsCategory(null);
  }, []);

  // 首次啟動直接進引導；只導一次，之後的輪詢不會把使用者切走的頁面又拉回來。
  const setupGuided = useRef(false);
  // 輪詢、事件、手動重整可能同時在跑：只採用最後發出的那次，較舊的回應晚到也不能蓋掉。
  const statusGeneration = useRef(0);
  const refresh = useCallback(() => {
    const generation = ++statusGeneration.current;
    return invoke<Status>("get_status")
      .then((next) => {
        if (generation !== statusGeneration.current) return;
        if (!setupGuided.current) {
          setupGuided.current = true;
          // 設定檔讀不到時 setup_completed 只是預設值，不能把已設定好的人導回首次設定。
          if (next.setup_completed === false && !next.config_error) setPage((current) => current === "home" ? "setup" : current);
        }
        // 每 2 秒輪詢一次：內容沒變就沿用舊物件，不讓整棵樹重新 render。
        setStatus((current) => current && JSON.stringify(current) === JSON.stringify(next) ? current : next);
        setStatusError(null);
      })
      .catch((reason) => { if (generation === statusGeneration.current) setStatusError(String(reason)); });
  }, []);

  const showToast = useCallback((msg: string) => {
    // 視窗隱藏時不顯示：膠囊與歷史列才是主載體（SPEC D19）。
    if (!toastAllowed(document.visibilityState)) return;
    setToast(msg);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 1800);
  }, []);

  const pendingGeneration = useRef(0);
  const loadPendingResult = useCallback(() => {
    const generation = ++pendingGeneration.current;
    invoke<PendingResult | null>("get_pending_result")
      .then((next) => { if (generation === pendingGeneration.current) setPendingResult(next); })
      .catch(() => { if (generation === pendingGeneration.current) setPendingResult(null); });
  }, []);
  useEffect(() => {
    const changed = (event: Event) => {
      ++pendingGeneration.current; setPendingResult(null);
      if (!historyWasCleared(event)) loadPendingResult();
    };
    window.addEventListener(HISTORY_CHANGED, changed);
    return () => window.removeEventListener(HISTORY_CHANGED, changed);
  }, [loadPendingResult]);

  const copyPendingResult = useCallback(() => {
    if (!pendingResult) return;
    invoke("copy_text", { text: pendingResult.text })
      .then(() => showToast("已複製保留文字，這次不用重講"))
      .catch(() => showToast("複製失敗，請到歷史紀錄再試"));
  }, [pendingResult, showToast]);

  useEffect(() => {
    if (
      progress &&
      progress.activation_status !== "none" &&
      status?.model_id === progress.model_id
    ) {
      setProgress(null);
    }
  }, [progress, status?.model_id]);

  useEffect(() => {
    refresh();
    loadPendingResult();
    let timer: number | undefined;
    const syncPolling = () => {
      if (timer !== undefined) window.clearInterval(timer);
      timer = undefined;
      // 主視窗被 hide 時不再每 2 秒列舉 CoreAudio 裝置與模型狀態。
      if (document.visibilityState === "visible") {
        refresh();
        timer = window.setInterval(refresh, 2000);
      }
    };
    document.addEventListener("visibilitychange", syncPolling);
    syncPolling();
    const un1 = listen<DownloadProgress>("model-download", (e) => {
      setProgress(e.payload.done && e.payload.activation_status === "none" ? null : e.payload);
      if (e.payload.activation_status === "waiting_for_idle") {
        showToast("模型已下載；本次聽寫結束後請按「使用」切換");
      } else if (e.payload.activation_status === "retry_required") {
        showToast("模型已下載，但切換失敗；請到設定重試使用");
      } else if (e.payload.error) {
        showToast(
          e.payload.cancelled
            ? "已取消下載，已下載的部分已刪除"
            : `下載失敗：${e.payload.error}`,
        );
      } else if (e.payload.done) {
        showToast("模型下載完成");
      }
      if (e.payload.downloaded || e.payload.done) refresh();
    });
    const un2 = listen<MicLevel>("mic-level", (e) => {
      if (e.payload.generation < micGeneration.current) return;
      micGeneration.current = e.payload.generation;
      micRef.current = e.payload.active;
      setMic(e.payload);
    });
    const un4 = listen<DictationEvent>("dictation-status", (e) => {
      const next = e.payload;
      if (next.session < dictationSession.current) return;
      dictationSession.current = next.session;
      setDictationEvent(next);
      if (next.phase === "finished" && next.recovery_available) {
        // backend 先把 pending result 放入 queue，再送 terminal event；不把
        // transcript 放進 event，這裡只取回已保留的本機結果。
        loadPendingResult();
      }
      refresh();
    });
    const un5 = listen<NavigateRequest>("navigate-page", (e) => {
      if (typeof e.payload !== "string") {
        // 膠囊「換麥克風」：設定→一般，直接打開「選擇麥克風」視窗。
        if (e.payload.page === "microphone") openSettings("general", "microphone");
        // 卡片「打開設定」（辨識服務金鑰／權限／額度）：到語音辨識所在的分類，不指定聚焦目標。
        else if (e.payload.page === "speech") openSettings("ai", null, e.payload.notice);
        else openSettings("ai", e.payload.focusTarget, e.payload.notice);
      } else if (e.payload === "history") {
        // 選單列「開啟歷史紀錄」：設定視窗開著時要先關掉，不然只切到底下看不到的頁面。
        closeSettings();
        setPage("history");
      }
      else if (["settings", "speech", "polish", "privacy", "about"].includes(e.payload)) {
        openSettings(e.payload === "privacy" ? "privacy" : e.payload === "about" ? "about" : e.payload === "settings" ? "general" : "ai");
      }
    });
    const un6 = listen<string>("delivery-notice", (e) => { showToast(e.payload); loadPendingResult(); refresh(); });
    return () => {
      if (timer !== undefined) window.clearInterval(timer);
      document.removeEventListener("visibilitychange", syncPolling);
      un1.then((f) => f());
      un2.then((f) => f());
      un4.then((f) => f());
      un5.then((f) => f());
      un6.then((f) => f());
      if (micRef.current) invoke("mic_test_stop").catch(() => {});
    };
  }, [closeSettings, loadPendingResult, openSettings, refresh, showToast]);

  useEffect(() => {
    // History can discard or clear the backend recovery queue. Refresh when the
    // user leaves that page so a stale parent copy cannot reappear as a banner.
    if (page !== "history") loadPendingResult();
  }, [loadPendingResult, page]);

  // 離開設定／首次設定頁自動停止麥克風測試
  useEffect(() => {
    if (page !== "setup" && settingsCategory !== "general" && micRef.current) invoke("mic_test_stop").catch(() => {});
  }, [page, settingsCategory]);

  // 視窗拖曳：Tauri v2 內建的 data-tauri-drag-region 只認 event.target「本身」
  // 有沒有該屬性——logo、標題等子元素全不觸發，實際幾乎拖不動（使用者實測）。
  // 改成自己監聽 mousedown 用 closest() 判定：拖曳區的子元素也可拖，
  // 互動元件（按鈕/輸入框/.no-drag）排除。
  useEffect(() => {
    const onMouseDown = (e: MouseEvent) => {
      if (e.button !== 0 || e.detail > 1) return;
      const el = e.target as HTMLElement | null;
      if (!el || typeof el.closest !== "function") return;
      if (el.closest("button, a, input, select, textarea, [role='button'], .no-drag")) return;
      if (!el.closest("[data-tauri-drag-region]")) return;
      getCurrentWindow().startDragging().catch(() => {});
    };
    document.addEventListener("mousedown", onMouseDown);
    return () => document.removeEventListener("mousedown", onMouseDown);
  }, []);

  // 與首頁同一套判斷（含沒有可用的麥克風）。一切正常時側欄不放狀態（錄音／處理中由膠囊顯示），
  // 只有還不能聽寫時才出現「需要設定」，按了直接到第一個沒完成的步驟。
  // 首頁右欄已經有「還不能聽寫」卡片，側欄就不再重複；設定檔讀不到時首頁上方另有說明，不算沒做首次設定。
  const readiness = status ? dictationReadiness(status.config_error ? { ...status, setup_completed: true } : status) : null;
  const needsSetup = Boolean(readiness && !readiness.ready && page !== "setup" && page !== "home");
  // 沒貼上、辨識失敗、麥克風、其他錯誤都由膠囊卡片處理（複製／重試／打開設定），主視窗不再重複。
  const dictationFailed =
    dictationEvent?.phase === "finished" &&
    !["pasted", "cancelled", "paste_failed", "focus_changed", "stt_failed", "mic_unavailable", "error"].includes(dictationEvent.outcome ?? "");
  const currentPendingResult = visiblePendingResult(pendingResult, dictationEvent);
  const failureCopy = dictationFailureCopy(dictationEvent?.outcome ?? "error");

  return (
    <div className={`app-shell flex h-screen ${compactSidebar ? "sidebar-compact" : ""}`}>
      <a className="skip-link no-drag" href="#main-content">
        跳至主要內容
      </a>
      {/* 側欄 */}
      {/* data-tauri-drag-region：Tauri 的拖曳靠這個屬性（-webkit-app-region 是 Electron 的，無效） */}
      <aside
        data-tauri-drag-region
        className="app-sidebar shrink-0 flex flex-col titlebar-drag"
      >
        <div data-tauri-drag-region className="sidebar-brand flex items-center">
          <BrandMark className="brand-mark" />
          <span className="wordmark">ShuoType</span>
        </div>

        <nav className="sidebar-nav" aria-label="主要導覽">
          {NAV.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              className={`nav-item no-drag ${page === id ? "active" : ""}`}
              onClick={() => {
                setPage(id);
              }}
              aria-current={page === id ? "page" : undefined}
              // 窄側欄的文字仍是螢幕閱讀器讀得到的隱藏文字；用 data-tooltip 免得 TooltipLayer 再補一次 aria-description。
              data-tooltip={compactSidebar ? label : undefined}
            >
              <Icon />
              <span className="nav-label">{label}</span>
            </button>
          ))}
        </nav>

        <div className="sidebar-footer">
          {needsSetup && readiness && (
            // 直接給 data-tooltip（不用 title）：原因變了 React 會更新它，TooltipLayer 也會跟著換字。
            <button className="sidebar-setup no-drag" data-tooltip={compactSidebar ? `需要設定：${readiness.detail}` : readiness.detail} onClick={() => { setSetupStep(null); setPage("setup"); }}>
              <IconAlert />
              <span className="sidebar-status-text">需要設定</span>
            </button>
          )}
          <div className="sidebar-actions">
            <button className="sidebar-icon no-drag" aria-label="設定" title="設定" onClick={() => openSettings()}><IconSettings /></button>
            <HelpMenu onShortcuts={() => openSettings("general")} onReport={() => setReporting(true)} />
          </div>
          {reporting && <ReportDialog status={status} onClose={() => setReporting(false)} />}
          <TooltipLayer />
        </div>
      </aside>

      {/* 內容 */}
      <main ref={mainRef} className="app-main flex-1 overflow-y-auto" id="main-content" tabIndex={-1}>
        <div data-tauri-drag-region className="main-drag-strip titlebar-drag" />
        <div className="app-content">
          <AudioRecovery idle={status?.dictation_state === "idle"} onRecovered={() => {
            setDictationEvent((event) => event?.outcome === "stt_failed" || event?.outcome === "empty_transcript" ? null : event);
            loadPendingResult(); refresh();
          }} />
          {/* 處理中由膠囊顯示，主視窗不再重複一條橫幅。 */}
          {dictationFailed && (
            <div
              className={`dictation-feedback ${currentPendingResult ? "recovery" : "failure"}`}
              role="alert"
              aria-live="assertive"
            >
              <span className="dictation-feedback-icon" aria-hidden="true">
                {currentPendingResult ? "!" : "×"}
              </span>
              <div className="dictation-feedback-copy">
                <strong>{failureCopy.title}</strong>
                <p>{failureCopy.detail}</p>
                {currentPendingResult && (
                  <p className="dictation-recovery-text select-text">{currentPendingResult.text}</p>
                )}
              </div>
              <div className="dictation-feedback-actions">
                {currentPendingResult && (
                  <button className="btn-primary no-drag" onClick={copyPendingResult}>
                    複製結果
                  </button>
                )}
                <button className="btn no-drag" onClick={() => setPage("history")}>
                  查看歷史
                </button>
              </div>
            </div>
          )}


          {!status && statusError ? (
            <div className="page-in status-fatal" role="alert">
              <h1>無法讀取 ShuoType 狀態</h1>
              <p>{statusError}</p>
              <button className="btn-primary no-drag" onClick={refresh}>重新載入</button>
            </div>
          ) : !status ? (
            <div className="page-in space-y-4 pt-2" aria-busy>
              <div className="h-8 w-64 rounded-lg" style={{ background: "rgba(0,0,0,0.06)" }} />
              <div className="h-4 w-96 rounded-lg" style={{ background: "rgba(0,0,0,0.05)" }} />
              <div className="grid grid-cols-4 gap-3 pt-3">
                {[0, 1, 2, 3].map((i) => (
                  <div key={i} className="h-28 rounded-[14px]" style={{ background: "rgba(0,0,0,0.05)" }} />
                ))}
              </div>
            </div>
          ) : page === "home" ? (
            <Home
              status={status}
              gotoSetup={() => { setSetupStep(null); setPage("setup"); }}
              gotoSettings={() => openSettings("privacy")}
              gotoSpeechSettings={() => openSettings("ai")}
            />
          ) : page === "history" ? (
            <History
              onCopied={() => showToast("已複製")}
              historyEnabled={status.history_enabled}
              retention={status.history_retention}
              onOpenPrivacy={() => openSettings("privacy")}
            />
          ) : page === "setup" ? (
            <Onboarding
              initialStep={setupStep}
              status={status}
              mic={mic}
              progress={progress}
              onDownloadStart={() => setProgress(null)}
              refresh={refresh}
              onToast={showToast}
              onDone={(skippedPractice) => {
                if (status.setup_completed) {
                  setPage("home");
                  return;
                }
                invoke("complete_setup", { skippedPractice })
                  .then(() => {
                    refresh();
                    setPage("home");
                  })
                  .catch((reason) => showToast(`無法完成設定：${String(reason)}`));
              }}
            />
          ) : (
            <Dictionary onOpenLearning={() => openSettings("privacy", "learning")} />
          )}
        </div>
      </main>

      {status && settingsCategory && <SettingsModal onClose={closeSettings} opener={settingsOpener}>
            <Settings
              key="settings-modal"
              textSize={textSize}
              onTextSizeChange={setTextSize}
              initialSection={settingsCategory ?? "general"}
              onCategoryChange={(category) => {
                if (category !== "general" && micRef.current) invoke("mic_test_stop").catch(() => {});
                setSettingsCategory(category);
              }}
              status={status}
              mic={mic}
              progress={progress}
              onDownloadStart={() => setProgress(null)}
              refresh={refresh}
              onToast={showToast}
              onOpenSetup={() => { closeSettings(); setPage("setup"); }}
              navigationNotice={settingsNavigationNotice}
              focusTarget={settingsFocusTarget}
              onFocusTargetHandled={() => setSettingsFocusTarget(null)}
            />
      </SettingsModal>}

      {toast && <Toast text={toast} />}
    </div>
  );
}
