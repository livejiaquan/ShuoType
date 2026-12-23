import { notifySttServicesChanged, useSttServicesChanged } from "../sttServicesEvents";
import { notifyHistoryChanged } from "../historyEvents";
import SpeechSettings from "../components/SpeechSettings";
import HotkeySettings from "../components/HotkeySettings";
import EditLearning from "../components/EditLearning";
import { speechReady } from "../types";
import { invoke } from "@tauri-apps/api/core";
import MicrophonePermission from "../components/MicrophonePermission";
import MicrophoneRow from "../components/MicrophoneRow";
import {
  useEffect,
  useRef,
  useState,
} from "react";
import DownloadStatus from "../components/DownloadStatus";
import {
  resolveDownloadState,
  type DownloadKind,
} from "../downloadState";
import {
  asCommandError,
  POLISH_HTTP_FAILURE_CODES,
  resolveLlmConfig,
  type ContextAudit,
  type ContextAuditFields,
  type DownloadProgress,
  type LlmConfig,
  type MicLevel,
  type ModelInfo,
  type PolishMode,
  type ResolvedLlmConfig,
  type Status,
} from "../types";
import { Row, Section } from "../ui";
import { hotkeyText } from "../hotkeyText";
import { ACTION_DEFAULTS } from "../hotkeySettings";
import { MODE_NAMES, RETENTION_NAMES } from "../polishLabels";
import { AI_SERVICE_PRESETS, GEMINI_PRESET, knownAiModels } from "../polishServices";
import "../styles/settings.css";
import { SETTINGS_CATEGORIES, type SettingsCategory } from "../settingsNavigation";
import { IconSettings, IconMic, IconStack, IconChars } from "../ui";
import { version } from "../../package.json";
import UpdateSettings from "../components/UpdateSettings";
import thirdPartyNotices from "../../../THIRD_PARTY_NOTICES.md?raw";
import NoticesDialog from "../components/NoticesDialog";
import TextSizeControl from "../components/TextSizeControl";

const CUSTOM_MODEL = "__custom";
// 「上一次讀到的內容」照後端分好的欄位逐列顯示（標籤在左、內容在右，同首頁快捷鍵卡的 dl）；沒讀到的欄位不列。
const CONTEXT_FIELDS: [keyof ContextAuditFields, string][] = [
  ["app", "App"], ["window", "視窗"], ["around_cursor", "游標附近"], ["selected", "選取的文字"], ["visible", "畫面上的文字"],
];
const LEGACY_PROVIDERS: Record<string, string> = { ollama: "Ollama", lmstudio: "LM Studio", builtin: "ShuoType 內建模型", codex: "Codex" };

function sttModelSortRank(model: ModelInfo) {
  if (model.active) return 0;
  if (model.available && model.recommended) return 1;
  if (model.available) return 2;
  if (model.preview) return 4;
  return 3;
}

const RETENTION_RANK: Record<string, number> = { forever: 4, "30d": 3, "7d": 2, "24h": 1, none: 0 };

export default function Settings({
  initialSection = "general",
  onCategoryChange,
  textSize,
  onTextSizeChange,
  status,
  mic,
  progress,
  onDownloadStart,
  refresh,
  onToast,
  onOpenSetup,
  focusTarget,
  navigationNotice,
  onFocusTargetHandled,
}: {
  initialSection?: SettingsCategory;
  onCategoryChange?: (category: SettingsCategory) => void;
  textSize: number;
  onTextSizeChange: (size: number) => void;
  status: Status;
  mic: MicLevel;
  progress: DownloadProgress | null;
  onDownloadStart: (kind: DownloadKind) => void;
  refresh: () => void;
  onToast: (msg: string) => void;
  onOpenSetup: () => void;
  focusTarget: "learning" | "ai" | "microphone" | null;
  navigationNotice?: string | null;
  onFocusTargetHandled: () => void;
}) {
  const [section, setSection] = useState<SettingsCategory>(initialSection);
  const contentRef = useRef<HTMLDivElement>(null);
  useEffect(() => { setSection(initialSection); }, [initialSection, focusTarget]);
  useEffect(() => { if (contentRef.current) contentRef.current.scrollTop = 0; }, [section]);
  const [error, setError] = useState<string | null>(null);
  // 縮短保留期限會當場刪掉舊紀錄：先確認。count＝會刪掉幾筆（查不到就是 null）。
  const [confirmRetention, setConfirmRetention] = useState<{ value: string; count: number | null } | null>(null);
  const [retentionBusy, setRetentionBusy] = useState(false);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [llm, setLlm] = useState<ResolvedLlmConfig | null>(null);
  const aiSwitchRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (focusTarget !== "ai" || section !== "ai" || !llm || !aiSwitchRef.current) return;
    aiSwitchRef.current.focus();
    aiSwitchRef.current.scrollIntoView?.({ block: "center" });
    onFocusTargetHandled();
  }, [focusTarget, section, llm, onFocusTargetHandled]);
  const [keyDraft, setKeyDraft] = useState("");
  const [aiServiceChoice, setAiServiceChoice] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [aiBusy, setAiBusy] = useState(false);
  const aiGate = useRef(false);
  const [changingKey, setChangingKey] = useState(false);
  const [testError, setTestError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<string | null>(null);
  const [pendingMode, setPendingMode] = useState<PolishMode | null>(null);
  const [polishError, setPolishError] = useState<string | null>(null);
  const [confirmDeleteKey, setConfirmDeleteKey] = useState(false);
  const [showContext, setShowContext] = useState(false);
  const [customModel, setCustomModel] = useState(false);
  const [pendingRewrite, setPendingRewrite] = useState(false);
  const contextToggleRef = useRef<HTMLButtonElement>(null);
  const [showNotices, setShowNotices] = useState(false);
  const [selectedModelId, setSelectedModelId] = useState(status.model_id);
  const [modelBusy, setModelBusy] = useState(false);
  const llmLoadGeneration = useRef(0);
  const llmRef = useRef<ResolvedLlmConfig | null>(null);
  const llmSaveQueue = useRef<Promise<unknown>>(Promise.resolve());
  const llmSaveSeq = useRef(0);
  const modeConsentHeadingRef = useRef<HTMLDivElement>(null);
  const modeReturnFocusRef = useRef<HTMLElement | null>(null);
  const polishErrorRef = useRef<HTMLDivElement>(null);
  const [contextAudit, setContextAudit] = useState<ContextAudit | null>(null);
  const [downloadIntent, setDownloadIntent] = useState<{
    key: string;
    phase: "starting" | "cancelling";
  } | null>(null);

  const loadModels = () => invoke<ModelInfo[]>("list_models").then(setModels).catch(() => {});
  const saveRetention = async (value: string, confirmedClear: boolean) => {
    setRetentionBusy(true);
    try {
      await invoke("set_history_retention", { value, confirmedClear });
      setConfirmRetention(null);
      setError(null);
      notifyHistoryChanged();
      refresh();
    } catch (reason) { setError(String(reason)); }
    finally { setRetentionBusy(false); }
  };
  // 開關類設定：重試成功時把上一次的錯誤收掉，不要一直掛在頁首。
  const saved = () => { setError(null); refresh(); };
  const chooseRetention = async (value: string) => {
    if (value === "none") { setConfirmRetention({ value, count: null }); return; }
    const current = status.history_retention ?? "forever";
    if (RETENTION_RANK[value] >= RETENTION_RANK[current]) { setConfirmRetention(null); void saveRetention(value, false); return; }
    setRetentionBusy(true);
    const count = await invoke<number>("count_history_to_prune", { value }).catch(() => null);
    setRetentionBusy(false);
    if (count === 0) { setConfirmRetention(null); void saveRetention(value, false); }
    else setConfirmRetention({ value, count });
  };
  const acceptLlmConfig = (config: LlmConfig) => {
    ++llmLoadGeneration.current;
    const resolved = resolveLlmConfig(config);
    llmRef.current = resolved;
    setLlm(resolved);
  };
  const loadLlm = () => {
    const generation = ++llmLoadGeneration.current;
    return invoke<LlmConfig>("get_llm_config")
      .then((config) => {
        if (generation === llmLoadGeneration.current) acceptLlmConfig(config);
      })
      .catch((e) => {
        if (generation === llmLoadGeneration.current) setError(String(e));
      });
  };
  const loadContextAudit = () =>
    invoke<ContextAudit | null>("get_context_audit").then(setContextAudit).catch(() => {});

  // 等前面的設定寫入都完成才讀：不然正在輸入的網址或模型會被較舊的值蓋掉。
  // generation 在寫入完成後才取，讀取期間又有新的輸入也會作廢這次結果。
  const loadLlmAfterSaves = () => llmSaveQueue.current.then(loadLlm);

  // 語音辨識那邊換了 Gemini／OpenAI 金鑰時，AI 整理的金鑰狀態一起更新（同一把）。
  useSttServicesChanged(() => { void loadLlmAfterSaves(); });
  useEffect(() => {
    loadLlm();
    loadContextAudit();
    // 僅在 mount 載入；各 loader 的 closure 每次 render 會重建。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    if (!polishError) return;
    const frame = requestAnimationFrame(() => {
      polishErrorRef.current?.scrollIntoView({
        block: "nearest",
        behavior: "auto",
      });
      polishErrorRef.current?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [polishError]);
  // 開啟時載入模型清單；下載進度事件與模型切換後也重讀
  useEffect(() => {
    loadModels();
  }, [
    progress?.model_id,
    progress?.done,
    progress?.downloaded,
    progress?.activation_status,
    progress?.error,
    status.model_id,
  ]);

  const call = (cmd: string, args?: Record<string, unknown>, then?: () => void) => {
    setError(null);
    invoke(cmd, args)
      .then(() => {
        refresh();
        loadModels();
        then?.();
      })
      .catch((e) => setError(String(e)));
  };

  const requestDownload = async (
    kind: DownloadKind,
    modelId: string,
    command: string,
    args: Record<string, unknown>,
  ) => {
    const key = `${kind}:${modelId}`;
    setError(null);
    setDownloadIntent({ key, phase: "starting" });
    onDownloadStart(kind);
    try {
      await invoke(command, args);
      refresh();
      loadModels();
    } catch (reason) {
      setDownloadIntent((current) => (current?.key === key ? null : current));
      setError(String(reason));
    }
  };

  const cancelDownload = (kind: DownloadKind, modelId: string) => {
    const key = `${kind}:${modelId}`;
    setError(null);
    setDownloadIntent({ key, phase: "cancelling" });
    invoke("cancel_download").catch((reason) => {
      setDownloadIntent((current) => (current?.key === key ? null : current));
      setError(`無法取消下載：${String(reason)}`);
    });
  };

  const intentMatches = (
    kind: DownloadKind,
    modelId: string,
    phase: "starting" | "cancelling",
  ) => downloadIntent?.key === `${kind}:${modelId}` && downloadIntent.phase === phase;

  const sttDownloadState = (model: ModelInfo) =>
    resolveDownloadState({
      modelId: model.id,
      downloaded: model.downloaded,
      backendDownloading: model.downloading,
      progress,
      startRequested: downloadIntent?.key === `stt:${model.id}`,
      cancelRequested: intentMatches("stt", model.id, "cancelling"),
    });

  // 連續操作（選 preset 後馬上改欄位）的兩道防線：
  // 1) llmRef 即時反映最新值——閉包裡的舊 llm 不會把欄位倒退
  // 2) 寫入請求串行化——舊請求不會晚到蓋掉新請求
  // 刻意在 render 同步：事件可能在 effect 前連續觸發，非同步同步會重現欄位倒退 race。
  // eslint-disable-next-line react-hooks/refs
  llmRef.current = llm;
  // 第三道防線（review 發現）：佇列中「較舊請求」的後端回應不能落地——
  // 快速連續輸入時，第一個字元的回應會把畫面與 llmRef 倒退成舊前綴，
  // 後續字元再從舊值 merge，最終覆蓋掉完整的新值
  const saveLlm = (next: Partial<ResolvedLlmConfig>, confirmed = false) => {
    const cur = llmRef.current;
    if (!cur) return;
    if (next.provider === "custom" && cur.provider !== "custom" && !cur.base_url && next.base_url === undefined) {
      next = { ...next, base_url: GEMINI_PRESET.baseUrl, model: GEMINI_PRESET.model };
    }
    setPolishError(null);
    const switchingAwayFromCodex =
      next.provider !== undefined &&
      cur.provider === "codex" &&
      next.provider !== "codex";
    const downgradeCodexCorrection =
      switchingAwayFromCodex && cur.polish_mode === "correct";
    const previousLlmSaves = llmSaveQueue.current;
    const merged = {
      ...cur,
      ...next,
      ...(downgradeCodexCorrection
        ? { polish_mode: "clean" as const, effective_mode: "clean" as const }
        : {}),
    };
    llmRef.current = merged;
    ++llmLoadGeneration.current;
    setLlm(merged);
    if (next.provider !== undefined) {
      setPendingMode(null);
    }
    setTestResult(null);
    setTestError(null);
    const seq = ++llmSaveSeq.current;
    llmSaveQueue.current = previousLlmSaves
      .then(() =>
        invoke<LlmConfig | null>("set_llm_config", {
          provider: merged.provider,
          model: merged.model,
          baseUrl: merged.base_url,
          confirmed,
        }),
      )
      .then((updated) => {
        if (seq === llmSaveSeq.current) {
          if (updated) acceptLlmConfig(updated);
          else loadLlm();
          if (confirmed) {
            onToast("已確認這個雲端服務");
          } else if (downgradeCodexCorrection) {
            onToast("已離開 Codex；文字整理改為保守校訂");
          }
        }
      })
      .catch((e) => {
        // 吞在 queue 尾端，讓一次失敗不會永久阻塞後續設定；同時重讀後端
        // authoritative 狀態，撤回尚未成功的 optimistic provider 切換。
        if (seq === llmSaveSeq.current) {
          setPolishError(`無法更新 AI 整理設定：${String(e)}`);
          loadLlm();
        }
      });
    return llmSaveQueue.current;
  };

  const applyMode = (mode: PolishMode, confirmed: boolean) => {
    void mutateAi(async () => {
      await updateAiConfig("set_polish_mode", { mode, confirmed });
      setPendingMode(null);
      requestAnimationFrame(() => modeReturnFocusRef.current?.focus());
      onToast(mode === "raw" ? "已關閉 AI 整理" : "已開啟 AI 整理");
    });
  };

  useEffect(() => {
    if (!pendingMode) return;
    requestAnimationFrame(() => modeConsentHeadingRef.current?.focus());
  }, [pendingMode]);

  const cancelPendingMode = () => {
    setPendingMode(null);
    requestAnimationFrame(() => modeReturnFocusRef.current?.focus());
  };

  // 主區所有敏感操作沿用後端指令，等待現有寫入佇列；失敗重讀真值。
  const mutateAi = async (action: () => Promise<void>) => {
    if (aiGate.current) return;
    aiGate.current = true;
    setAiBusy(true);
    setPolishError(null);
    setTestResult(null);
    setTestError(null);
    try {
      await llmSaveQueue.current;
      await action();
    } catch (reason) {
      setPolishError(`無法儲存設定：${String(reason)}`);
      await loadLlm();
    } finally {
      aiGate.current = false;
      setAiBusy(false);
    }
  };
  const updateAiConfig = async (command: string, args: Record<string, unknown>) => {
    const updated = await invoke<LlmConfig>(command, args);
    acceptLlmConfig(updated);
    refresh();
  };
  const turnAiOff = async () => {
    await updateAiConfig("set_local_only", { enabled: true, confirmed: true });
    await updateAiConfig("set_polish_mode", { mode: "raw", confirmed: false });
  };
  const enableIntent = () => {
    const current = llmRef.current;
    // 開啟 AI 整理＝同意：雲端服務的傳送同意已收回（關閉、換服務都會收回）就要再確認一次。
    const transferOk = current?.execution_location !== "cloud" || (current.cloud_consent_valid && !current.local_only);
    if (current?.intent_consent_valid && current.provider !== "codex" && transferOk) applyMode("intent", false);
    else setPendingMode("intent");
  };
  // 確認面板的按鈕：雲端服務先取得傳送同意（綁目前服務網址，翻譯共用），再確認整理行為。
  const confirmAi = () => {
    const enabling = aiPanelEnables;
    // 按下時畫面寫的目的地；網址還在儲存中就可能和實際送出的不同，不同就不同意、請使用者再看一次。
    const shownOrigin = llm?.endpoint_origin ?? null;
    void mutateAi(async () => {
      const current = llmRef.current;
      if (current?.execution_location === "cloud" && (current.endpoint_origin ?? null) !== shownOrigin) {
        setPolishError("服務網址剛改過，請確認新的傳送目的地後再按一次。");
        return;
      }
      if (current?.execution_location === "cloud" && (current.local_only || !current.cloud_consent_valid)) {
        await updateAiConfig("set_local_only", { enabled: false, confirmed: true });
      }
      if (enabling) await updateAiConfig("set_polish_mode", { mode: "intent", confirmed: true });
      setPendingMode(null);
      requestAnimationFrame(() => modeReturnFocusRef.current?.focus());
      onToast(enabling ? "已開啟 AI 整理" : "已確認傳送");
    });
  };
  const toggleAi = (enabled: boolean) => {
    if (enabled) {
      // 行為同意仍以既有確認面板完成；打開設定不等於允許外送。
      modeReturnFocusRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      enableIntent();
    } else {
      setPendingMode(null);
      void mutateAi(turnAiOff);
    }
  };
  // 舊版模式換新版：效果同關閉再開啟 AI 整理，收回雲端同意，行為同意仍走既有確認面板。
  const upgradeLegacyMode = async () => {
    modeReturnFocusRef.current = aiSwitchRef.current;
    await mutateAi(turnAiOff);
    if (llmRef.current?.polish_mode === "raw") enableIntent();
  };
  const selectAiService = (value: string) => {
    setKeyDraft("");
    setChangingKey(false);
    setConfirmDeleteKey(false);
    setCustomModel(false);
    setPendingRewrite(false);
    const preserveIntentSetup = pendingMode === "intent";
    const preset = AI_SERVICE_PRESETS.find((item) => item.id === value);
    void mutateAi(async () => {
      // 換服務不沿用雲端同意，即使兩個自訂服務恰好同 origin。
      await updateAiConfig("set_local_only", { enabled: true, confirmed: true });
      await saveLlm(preset
        ? { provider: "custom", base_url: preset.baseUrl, model: preset.model }
        : value === "apple" ? { provider: "apple" } : { provider: "custom", base_url: "", model: "" });
      setAiServiceChoice(value);
      if (preserveIntentSetup) setPendingMode("intent");
    });
  };
  const saveKey = () => void mutateAi(async () => {
    await invoke("set_llm_key", { key: keyDraft.trim() });
    setKeyDraft("");
    setChangingKey(false);
    await loadLlm();
    notifySttServicesChanged();
    onToast(llm?.shared_key_service ? "金鑰已儲存，語音辨識也會使用" : "金鑰已儲存在鑰匙圈");
  });
  const deleteKey = () => void mutateAi(async () => {
    await invoke("set_llm_key", { key: "" });
    setKeyDraft("");
    setChangingKey(false);
    setConfirmDeleteKey(false);
    await loadLlm();
    notifySttServicesChanged();
    onToast("金鑰已移除");
  });
  const runTest = async () => {
    if (aiGate.current) return;
    aiGate.current = true;
    setTesting(true);
    setTestResult(null);
    setTestError(null);
    try {
      await llmSaveQueue.current;
      const result = await invoke<string>("test_polish");
      setTestResult(result);
    } catch (reason) {
      // 後端已依 HttpFailureKind 分類；只有診斷類的 code 才把後端訊息原樣顯示，
      // 其餘（raw_mode／blocked／fallback／舊字串錯誤）一律用通用文案。
      const error = asCommandError(reason);
      const diagnostic = error && (POLISH_HTTP_FAILURE_CODES as readonly string[]).includes(error.code);
      setTestError(diagnostic ? error.message : "無法連線，請確認服務設定與網路後再試。");
    } finally {
      aiGate.current = false;
      setTesting(false);
    }
  };

  const permsOk = status.accessibility && status.hotkey_active;
  const setupReady = permsOk && speechReady(status) && status.setup_completed;
  const orderedModels = models
    .map((model, index) => ({ model, index }))
    .sort((a, b) => sttModelSortRank(a.model) - sttModelSortRank(b.model) || a.index - b.index)
    .map(({ model }) => model);
  // 雲端是第一順位時，本機模型只當備援；「使用中」會讓人以為正在用本機辨識。
  const localIsFallback = (status.stt_provider ?? "local") !== "local";
  const anyDownloadActive = orderedModels.some((model) => sttDownloadState(model).active);
  const selectedModel = orderedModels.find((model) => model.id === selectedModelId);
  useEffect(() => { setSelectedModelId(status.model_id); }, [status.model_id]);
  const activateModel = async (id: string) => {
    setModelBusy(true); setError(null);
    try { await invoke("set_model", { id }); refresh(); loadModels(); }
    catch (reason) { setSelectedModelId(status.model_id); setError(String(reason)); }
    finally { setModelBusy(false); }
  };
  // 選單選到已下載的模型就直接切換；未下載的只改選取，等使用者按「下載」（下載完成後自動啟用）。
  const selectModel = (id: string) => {
    setSelectedModelId(id);
    const model = models.find((item) => item.id === id);
    if (model?.downloaded && !model.active) void activateModel(id);
  };
  const aiExpanded = Boolean(llm && (llm.polish_mode !== "raw" || pendingMode === "intent"));
  const aiService = llm?.provider === "apple" ? "apple" : llm?.provider === "custom"
    // Gemini 只看網址：模型改成選單裡的「自訂…」後仍是 Gemini，不會跳成自訂服務。
    ? aiServiceChoice ?? AI_SERVICE_PRESETS.find((preset) => preset.baseUrl === llm.base_url && (preset.id === "gemini" || preset.model === llm.model))?.id ?? "custom"
    : llm?.provider === "off" ? "" : "advanced";
  const aiServiceName = AI_SERVICE_PRESETS.find((preset) => preset.id === aiService)?.label ?? "所選服務";
  const aiNeedsTransfer = llm?.execution_location === "cloud";
  const aiNeedsKey = llm?.provider === "custom" && aiNeedsTransfer;
  const aiCanTest = Boolean(llm && llm.provider !== "off" && llm.provider !== "codex" &&
    llm.effective_mode !== "raw" && !llm.blocked_reason &&
    (!aiNeedsKey || llm.has_key) &&
    (!aiNeedsTransfer || (llm.cloud_consent_valid && !llm.local_only)));
  const aiActive = llm?.polish_mode === "intent" && llm.intent_consent_valid && aiCanTest;
  const aiTransferPending = Boolean(llm && aiNeedsTransfer && (llm.local_only || !llm.cloud_consent_valid));
  // 文字送到哪裡：預設服務寫名稱，其他相容服務寫網址的主機。
  const aiDestination = aiService === "gemini" ? "Google Gemini" : llm?.endpoint_origin ? llm.endpoint_origin.replace(/^https?:\/\//, "") : aiServiceName;
  const aiNextStep = !llm ? "讀取設定" : llm.provider === "off" ? "選擇服務"
    : llm.provider === "custom" && (!llm.base_url || !llm.model) ? "設定服務網址與模型"
    : pendingMode === "intent" ? "按下方「開啟 AI 整理」"
    : aiTransferPending ? "按下方「確認傳送」"
    : aiNeedsKey && !llm.has_key ? "貼上金鑰"
    : !aiCanTest ? "選擇服務並完成設定"
    : !testResult && !aiActive ? "測試連線" : null;
  // 開啟後換了服務（同意已收回）也用同一個面板重新確認，只是不必再確認整理行為。
  // 整理行為的同意也失效（例如同意版本更新）時，面板連行為一起確認，不只確認傳送。
  const aiPanelEnables = pendingMode === "intent" || Boolean(llm?.polish_mode === "intent" && !llm.intent_consent_valid);
  const showAiConfirm = Boolean(llm && aiExpanded && (aiPanelEnables || (aiTransferPending && llm.endpoint_origin)));
  const aiConfirmReady = Boolean(llm && llm.provider !== "codex" && llm.provider !== "off" && (!aiNeedsTransfer || llm.endpoint_origin));
  // 實際會一起送出的內容（照目前設定，不寫「若已允許」這種假設）。
  const aiMode = pendingMode === "intent" ? "intent" : llm?.polish_mode;
  const aiSentExtra = aiMode === "organize" && status.context_enabled ? "和畫面文字"
    : aiMode === "intent" ? llm?.intent_cursor_context ? "、App 類別和游標前的文字（最多 300 字）" : "和 App 類別" : "";
  // 說明文字裡的 Space 寫成字，不用 ␣（小字裡看起來像破字）。
  const rewriteHotkey = hotkeyText(status.rewrite_hotkey ?? ACTION_DEFAULTS.rewrite_hotkey).replace("␣", "Space");
  const knownModels = knownAiModels(aiService);
  const modelIsCustom = customModel || !knownModels.some((model) => model.id === llm?.model);
  // 測試連線併在金鑰列；不需要金鑰的服務（Apple、本機相容服務）才單獨一列。
  const keySaved = Boolean(llm?.provider === "custom" && llm.has_key && !changingKey);
  const showStandaloneTest = Boolean(llm) && !keySaved && !(aiNeedsKey && !llm?.has_key);
  const testFeedback = testError ? <span className="settings-inline-error" role="alert">連線失敗：{testError}</span> : testResult ? <span role="status">✓ {testResult}</span> : null;
  const testButton = <button className="btn" disabled={!aiCanTest || testing || aiBusy} onClick={() => void runTest()}>{testing ? "測試中…" : "測試連線"}</button>;

  return (
    <div className="settings-layout">
      {<nav className="settings-categories" aria-label="設定分類">{SETTINGS_CATEGORIES.map(([id, label], index) => {
        const Icon = [IconSettings, IconMic, IconStack, IconChars][index];
        return <button key={id} aria-current={section === id ? "page" : undefined} className={section === id ? "active" : ""} onClick={() => { setSection(id); onCategoryChange?.(id); }}><Icon /><span>{label}</span></button>;
      })}</nav>}
      <div className="settings-scroll" data-settings-section={section} ref={contentRef}>
      <div className="page-heading"><h1 tabIndex={-1} autoFocus id="settings-modal-title">{SETTINGS_CATEGORIES.find(([id]) => id === section)?.[1]}</h1></div>
      {section === "ai" && navigationNotice && <p className="config-warning" role="status">{navigationNotice}</p>}

      <div hidden={section !== "general" || setupReady} className="setup-compact pending">
        <div>
          <b>首次設定尚未完成</b>
          <span>用引導頁逐項完成權限、麥克風與辨識服務。</span>
        </div>
        <button className="btn no-drag" onClick={onOpenSetup}>繼續設定</button>
      </div>

      {error && <div className="config-error mb-5" role="alert">{error}</div>}

      {section === "general" && <HotkeySettings status={status} refresh={refresh} onToast={onToast} />}
      <Section title="音訊" hidden={section !== "general"}>
        <Row label="錄音時靜音" sub="錄音時先把系統聲音關掉，結束後恢復。">
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="錄音時靜音" checked={status.mute_while_recording ?? true} onChange={(event) => invoke("set_recording_feedback", { key: "mute_while_recording", enabled: event.target.checked }).then(saved).catch((reason) => setError(String(reason)))} /></label>
        </Row>
        <Row label="開始與結束音效" sub="錄音開始與結束時播放短提示音。">
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="開始與結束音效" checked={status.recording_sounds ?? true} onChange={(event) => invoke("set_recording_feedback", { key: "recording_sounds", enabled: event.target.checked }).then(saved).catch((reason) => setError(String(reason)))} /></label>
        </Row>
        <MicrophonePermission status={status} call={(command) => void call(command)} />
        <MicrophoneRow status={status} mic={mic} onChanged={refresh} focusRequested={focusTarget === "microphone"} onFocusHandled={onFocusTargetHandled} />
      </Section>

      <Section title="系統" hidden={section !== "general"}>
        <Row label="打字時提醒用語音" sub="打字較多時提醒你改用快捷鍵說話；只計按鍵次數，不記錄內容。">
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="打字時提醒用語音" checked={status.typing_hint_enabled ?? true} onChange={(event) => invoke("set_typing_hint_enabled", { enabled: event.target.checked }).then(saved).catch((reason) => setError(String(reason)))} /></label>
        </Row>
        <Row label="文字大小">
          <TextSizeControl size={textSize} onChange={onTextSizeChange} />
        </Row>

        <Row label="開機啟動" sub="登入 Mac 後自動打開 ShuoType。">
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="開機啟動" checked={status.autostart ?? false} onChange={(event) => invoke("set_autostart", { enabled: event.target.checked }).then(saved).catch((reason) => setError(String(reason)))} /></label>
        </Row>
        {setupReady && <Row label="重新檢查聽寫設定" sub="照首次設定的步驟再檢查一次，最後試說一句。">
          <button className="btn no-drag" onClick={onOpenSetup}>開始檢查</button>
        </Row>}
      </Section>

      {section === "ai" && <Section title="語音辨識">
        <SpeechSettings
          status={status}
          refresh={refresh}
          localDetail={<Row label="模型" sub={selectedModel && !selectedModel.downloaded ? "下載後才能使用。" : localIsFallback ? "雲端服務都失敗時才會用。" : undefined}>
          <div className="model-row-controls">
            <select className="select" aria-label="語音辨識模型" value={selectedModelId} disabled={modelBusy || anyDownloadActive || status.dictation_state !== "idle"} onChange={(event) => selectModel(event.target.value)}>
              {orderedModels.filter((model) => model.available && !model.preview).map((model) => <option key={model.id} value={model.id}>{model.label} · {model.size_mb >= 1024 ? `${(model.size_mb / 1024).toFixed(1)} GB` : `${model.size_mb} MB`}{model.downloaded ? " · 已下載" : ""}{model.recommended ? " · 推薦" : ""}</option>)}
            </select>
            {selectedModel && <DownloadStatus state={sttDownloadState(selectedModel)} label={selectedModel.label} onCancel={() => cancelDownload("stt", selectedModel.id)} />}
            {selectedModel && !selectedModel.downloaded && sttDownloadState(selectedModel).canStart && <button className="btn" disabled={anyDownloadActive || modelBusy || status.dictation_state !== "idle"} onClick={() => void requestDownload("stt", selectedModel.id, "download_model", { id: selectedModel.id, activate: true })}>下載</button>}
            {selectedModel?.downloaded && !sttDownloadState(selectedModel).active && (selectedModel.active || modelBusy
              ? <span role="status">{modelBusy ? "切換中…" : localIsFallback ? "作為備用" : "使用中"}</span>
              : <button className="btn" disabled={anyDownloadActive || status.dictation_state !== "idle"} onClick={() => void activateModel(selectedModel.id)}>{localIsFallback ? "設為備用" : "使用"}</button>)}
          </div>
        </Row>}
        />
      </Section>}
      <Section title="AI 整理" hidden={section !== "ai"}>
        {polishError && (
          <div
            className="config-error"
            role="alert"
            ref={polishErrorRef}
            tabIndex={-1}
          >
            <span>{polishError}</span>
            <button
              className="btn no-drag"
              onClick={() => {
                setPolishError(null);
                loadLlm();
              }}
            >
              重新載入
            </button>
          </div>
        )}

        <Row label="AI 整理" sub={`刪掉說錯的部分、長段自動分點。不滿意按 ${hotkeyText(status.revert_raw_hotkey ?? "Ctrl+Cmd+Z")} 換回原文。`}>
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="AI 整理" ref={aiSwitchRef} checked={aiExpanded} disabled={!llm || aiBusy || testing} onChange={(event) => toggleAi(event.target.checked)} /></label>
        </Row>
        {aiExpanded && <>
          {llm && !["raw", "intent"].includes(llm.polish_mode) && <Row label={`目前使用舊版 ${MODE_NAMES[llm.polish_mode]}`} sub="改用新版後，可能要重新確認 AI 整理。">
            <button className="btn" disabled={aiBusy || testing} onClick={() => void upgradeLegacyMode()}>改用新版</button>
          </Row>}
          {aiNextStep && <p className="helper-text ai-next-step" role="status">還差：{aiNextStep}</p>}
          <fieldset className="ai-settings-fields" disabled={aiBusy || testing}>
            <Row label="服務" sub={llm?.provider === "apple" ? llm.apple_status === 0 ? "使用 Apple Intelligence，文字留在這台 Mac。" : "Apple Intelligence 尚未就緒，請確認系統設定。" : undefined}>
              <select className="select" aria-label="AI 整理服務" value={aiService} onChange={(event) => selectAiService(event.target.value)}>
                <option value="" disabled>選擇服務</option>
                <option value="gemini">Google Gemini（推薦）</option>
                <option value="custom">自訂服務（OpenAI 相容）</option>
                {/* OpenAI、Apple Intelligence 未通過整理／翻譯實測（2026-10-20），不再列為選項；已在用的人照常運作。 */}
                {aiService === "openai" && <option value="openai" disabled>目前：OpenAI</option>}
                {llm?.provider === "apple" && <option value="apple" disabled>目前：Apple Intelligence</option>}
                {llm && !["custom", "off"].includes(llm.provider) && aiService !== "apple" && <option value="advanced" disabled>目前：{LEGACY_PROVIDERS[llm.provider] ?? llm.provider}</option>}
              </select>
            </Row>
            {llm?.provider === "custom" && <>
              {aiService === "custom" && <>
                <Row label="服務網址"><input className="select" aria-label="AI 整理服務網址" value={llm.base_url} placeholder="https://…/v1" onChange={(event) => void saveLlm({ base_url: event.target.value })} /></Row>
              </>}
              <Row label="模型">{knownModels.length ? <div className="ai-settings-stack">
                <select className="select" aria-label="AI 整理模型" value={modelIsCustom ? CUSTOM_MODEL : llm.model} onChange={(event) => {
                  if (event.target.value === CUSTOM_MODEL) { setCustomModel(true); return; }
                  setCustomModel(false); void saveLlm({ model: event.target.value });
                }}>
                  {knownModels.map((model) => <option key={model.id} value={model.id}>{model.label}</option>)}
                  <option value={CUSTOM_MODEL}>自訂…</option>
                </select>
                {modelIsCustom && <input className="select" aria-label="自訂模型名稱" placeholder="模型名稱" autoComplete="off" spellCheck={false} value={llm.model} onChange={(event) => void saveLlm({ model: event.target.value })} />}
              </div> : <input className="select" aria-label="AI 整理模型" placeholder="模型名稱" autoComplete="off" spellCheck={false} value={llm.model} onChange={(event) => void saveLlm({ model: event.target.value })} />}</Row>
              {keySaved ? <Row label="金鑰" sub={testFeedback ?? (llm.shared_key_service ? "與語音辨識共用同一把金鑰。" : "已儲存在鑰匙圈")}>
                <div className="ai-key-actions">{testButton}<button className="btn" onClick={() => setChangingKey(true)}>更換</button></div>
              </Row> : <Row label="金鑰" sub={llm.shared_key_service ? `與語音辨識共用；${aiService === "gemini" ? "到 Google AI Studio 取得金鑰" : "貼上一次，兩邊都能用"}。` : aiService === "gemini" ? "到 Google AI Studio 取得金鑰" : "金鑰儲存在 macOS 鑰匙圈。"}>
                <div className="ai-settings-stack">
                  <input className="select" type="password" aria-label="AI 整理金鑰" autoComplete="off" spellCheck={false} value={keyDraft} placeholder="貼上金鑰" onChange={(event) => setKeyDraft(event.target.value)} />
                  <div className="service-actions"><button className="btn" disabled={!keyDraft.trim()} onClick={saveKey}>儲存</button>{llm.has_key && <><button className="btn" onClick={() => { setChangingKey(false); setKeyDraft(""); setConfirmDeleteKey(false); }}>取消</button><button className="btn danger-quiet" onClick={() => setConfirmDeleteKey(true)}>移除</button></>}</div>
                </div>
              </Row>}
              {confirmDeleteKey && <div className="config-warning" role="alertdialog" aria-label="確認移除 AI 整理金鑰"><p>{llm.shared_key_service ? `移除後，AI 整理和語音辨識的 ${aiServiceName} 都要重新提供金鑰。` : "移除後需重新提供金鑰才能使用此服務。"}</p><div className="service-actions"><button className="btn" onClick={() => setConfirmDeleteKey(false)}>取消</button><button className="btn danger-quiet" onClick={deleteKey}>移除</button></div></div>}
            </>}
          </fieldset>
          {showAiConfirm && llm && <section className="consent-panel" aria-labelledby="intent-confirm-title">
            <div><div ref={modeConsentHeadingRef} id="intent-confirm-title" className="consent-title" tabIndex={-1}>{aiPanelEnables ? "開啟「AI 整理」？" : `把文字傳到 ${aiDestination}？`}</div>
              {aiPanelEnables && <p>改口只留最後的說法，口述的項目排成清單。可能會整理錯，重要內容請再看一次。</p>}
              {llm.provider === "off" ? <p>選好服務後，這裡會寫明文字送到哪裡。</p>
                : !aiNeedsTransfer ? <p>使用 {llm.provider === "apple" ? "Apple Intelligence" : aiDestination}，文字留在這台 Mac。</p>
                : <p>
                  每次聽寫完，會把聽寫文字{aiSentExtra}送到 <strong>{aiDestination}</strong> 整理；翻譯也用這個服務。不送音訊{aiSentExtra.includes("畫面") ? "" : "或視窗全文"}。換服務要重新確認。
                </p>}
              {aiNeedsTransfer && aiService === "gemini" && <p className="warn">免費方案的內容可能用於改進 Google 產品。</p>}
            </div>
            <div className="consent-actions">{pendingMode === "intent" && <button className="btn" onClick={cancelPendingMode}>取消</button>}<button className="btn-primary" disabled={aiBusy || testing || !aiConfirmReady} onClick={confirmAi}>{aiPanelEnables ? "開啟 AI 整理" : "確認傳送"}</button></div>
          </section>}
          {showStandaloneTest && <Row label="測試連線" sub={testFeedback ?? undefined}>{testButton}</Row>}
          {llm?.provider === "custom" && pendingMode !== "intent" && <>
            <Row label="改寫選取文字" sub={`選取文字後按住 ${rewriteHotkey}，說要怎麼改。`}>
              <label className="local-only-control"><input type="checkbox" role="switch" aria-label="改寫選取文字" checked={Boolean(llm.rewrite_consent_valid) || pendingRewrite} disabled={aiBusy || testing || !llm.cloud_consent_valid || llm.local_only} onChange={(event) => {
                if (event.target.checked) { setPendingRewrite(true); return; }
                setPendingRewrite(false);
                void mutateAi(() => updateAiConfig("set_rewrite_consent", { confirmed: false }));
              }} /></label>
            </Row>
            {pendingRewrite && !llm.rewrite_consent_valid && <section className="consent-panel" aria-labelledby="rewrite-confirm-title">
              <div><div id="rewrite-confirm-title" className="consent-title">開啟「改寫選取文字」？</div>
                <p>按下快捷鍵時，會把選取的文字（最多 5,000 字，部分服務較少）和你的要求送到 <strong>{aiDestination}</strong>；原文不存進歷史。</p>
              </div>
              <div className="consent-actions"><button className="btn" onClick={() => setPendingRewrite(false)}>取消</button><button className="btn-primary" disabled={aiBusy || testing} onClick={() => void mutateAi(async () => { await updateAiConfig("set_rewrite_consent", { confirmed: true }); setPendingRewrite(false); })}>開啟</button></div>
            </section>}
          </>}
        </>}
      </Section>

      <Section title="畫面詞彙" hidden={section !== "privacy"}>
        <Row label="畫面詞彙" sub={status.context_enabled ? "讀取當下畫面上的詞彙幫助辨識；密碼欄與密碼管理器永不讀取。" : "已關閉，ShuoType 不會讀取畫面。"}>
          <label className="local-only-control"><input type="checkbox" role="switch" aria-label="畫面詞彙" checked={status.context_enabled} onChange={(event) => {
            const enabled = event.target.checked;
            invoke("set_context_enabled", { enabled }).then(() => { setError(null); if (!enabled) { setContextAudit(null); setShowContext(false); } refresh(); loadLlm(); }).catch((reason) => setError(String(reason)));
          }} /></label>
        </Row>
        {/* 展開時按 Esc 只收起內容，不關掉整個設定視窗。 */}
        {status.context_enabled && <div className="context-audit-group" onKeyDown={(event) => {
          if (event.key !== "Escape" || !showContext) return;
          event.preventDefault(); event.stopPropagation();
          setShowContext(false); contextToggleRef.current?.focus();
        }}>
          <Row label="上一次讀到的內容" sub={contextAudit ? "只在這次執行期間保留，讓你確認 ShuoType 看見了什麼。" : "這次執行還沒有讀過畫面。"}>
            <button ref={contextToggleRef} className="btn" disabled={!contextAudit} aria-expanded={showContext && Boolean(contextAudit)} onClick={() => setShowContext(!showContext)}>{showContext && contextAudit ? "收起" : "查看"}</button>
          </Row>
          {showContext && contextAudit && <div className="context-audit"><dl className="context-audit-text context-audit-fields">{CONTEXT_FIELDS.filter(([key]) => contextAudit.fields[key]).map(([key, label]) => <div key={key}><dt>{label}</dt><dd>{contextAudit.fields[key]}</dd></div>)}</dl><button className="btn" onClick={() => invoke("clear_context_audit").then(() => { setContextAudit(null); setShowContext(false); }).catch((reason) => setError(String(reason)))}>清除</button></div>}
        </div>}
      </Section>

      <Section title="歷史與學習" hidden={section !== "privacy"}>
        <Row label="歷史保留期限" sub="文字依此期限保留；錄音最多保留 7 天、最多使用 200 MB。">
          <select className="select" aria-label="歷史保留期限" disabled={retentionBusy} value={status.history_retention ?? "forever"} onChange={(event) => void chooseRetention(event.target.value)}>
            <option value="forever">永久</option><option value="30d">30 天</option><option value="7d">7 天</option><option value="24h">24 小時</option><option value="none">不保留</option>
          </select>
        </Row>
        {confirmRetention?.value === "none" && <div role="alertdialog" aria-label="確認不保留歷史" className="config-warning"><p>改為不保留後，新文字與錄音不會寫入磁碟；既有歷史與錄音會立即清除。確定要清除嗎？</p><div className="service-actions"><button className="btn danger-quiet" disabled={retentionBusy} onClick={() => void saveRetention("none", true)}>清除並不保留</button><button className="btn" disabled={retentionBusy} onClick={() => setConfirmRetention(null)}>取消</button></div></div>}
        {confirmRetention && confirmRetention.value !== "none" && <div role="alertdialog" aria-label="確認縮短保留期限" className="config-warning"><p>改為保留 {RETENTION_NAMES[confirmRetention.value]} 後，{confirmRetention.count === null ? "超過期限的歷史紀錄" : `${confirmRetention.count.toLocaleString("zh-TW")} 筆超過期限的歷史紀錄`}和錄音會立即刪除，無法復原。</p><div className="service-actions"><button className="btn danger-quiet" disabled={retentionBusy} onClick={() => void saveRetention(confirmRetention.value, false)}>刪除並改為 {RETENTION_NAMES[confirmRetention.value]}</button><button className="btn" disabled={retentionBusy} onClick={() => setConfirmRetention(null)}>取消</button></div></div>}
        <Row
          label="保存本機歷史"
          sub="關閉後，新聽寫不會保存到這台 Mac；既有紀錄仍依保留期限清除。"
        >
          <label className="local-only-control">
            <input
              type="checkbox"
              role="switch"
              aria-label="保存本機歷史"
              name="history-enabled"
              checked={status.history_enabled}
              onChange={(event) =>
                invoke("set_history_enabled", { enabled: event.target.checked })
                  .then(saved)
                  .catch((reason) => setError(String(reason)))
              }
            />
          </label>
        </Row>
        <EditLearning focusRequested={focusTarget === "learning"} onFocusHandled={onFocusTargetHandled} />
      </Section>

      {section === "about" && <div className="settings-about">
        <UpdateSettings version={version} />
        <div className="settings-link-rows">
          <button className="settings-link-row" onClick={() => invoke("open_project_page").catch((reason) => setError(String(reason)))}>
            <span className="settings-link-text"><span className="row-label">GitHub 專案頁</span><span className="row-sub">github.com/livejiaquan/ShuoType</span></span>
            <span className="settings-link-icon" aria-hidden="true">↗</span>
          </button>
          <button className="settings-link-row" aria-haspopup="dialog" onClick={() => setShowNotices(true)}>
            <span className="settings-link-text"><span className="row-label">開源授權</span><span className="row-sub">ShuoType 使用的第三方元件與授權。</span></span>
          </button>
        </div>
        {showNotices && <NoticesDialog source={thirdPartyNotices} onClose={() => setShowNotices(false)} />}
      </div>}
      </div>
    </div>
  );
}
