import { HISTORY_CHANGED, historyEntryWasDeleted, historyWasCleared, notifyHistoryChanged } from "../historyEvents";
import { retryDisclosure } from "../components/retryDisclosure";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useState, useRef, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { DictationEvent, HistoryEntry, PendingResult, PolishMode } from "../types";
import WordCorrection from "../components/WordCorrection";
import HistoryDiff from "../components/HistoryDiff";
import useHistoryRecordings from "../components/useHistoryRecordings";
import { IconCopy, SearchIcon, TrashIcon } from "../ui";
import SearchField from "../components/SearchField";
import { useFindShortcut } from "../useFindShortcut";
import { TARGET_LANGUAGE_NAMES } from "../languages";
import { knownCustomService, MODE_NAMES, PROVIDER_LABEL, RETENTION_NAMES, STT_PROVIDER_NAME } from "../polishLabels";
import { useModal } from "../dialogs";
import "../styles/history.css";

/** 歷史列只標例外：貼上成功是常態，不掛標籤。 */
const STATUS_PILL: Record<string, { label: string; cls: string } | undefined> = {
  cancelled: { label: "已取消", cls: "amber" },
  error: { label: "錯誤", cls: "red" },
  too_short: { label: "太短", cls: "amber" },
  silent: { label: "靜音", cls: "amber" },
  mic_unavailable: { label: "麥克風不可用", cls: "red" },
  stt_failed: { label: "辨識失敗", cls: "red" },
  empty_transcript: { label: "辨識無文字", cls: "amber" },
  translate_failed: { label: "翻譯失敗", cls: "red" },
  rewrite_failed: { label: "改寫失敗", cls: "red" },
  paste_failed: { label: "貼上失敗", cls: "red" },
  focus_changed: { label: "已保留、未貼上", cls: "amber" },
  recovered: { label: "重新辨識完成", cls: "green" },
};

/** 一次載入幾筆；後端上限同 lib.rs 的 HISTORY_PAGE_MAX。 */
const HISTORY_PAGE = 200;
const HISTORY_MAX = 5000;

/** 沒有文字的列只顯示這一句（不再另掛同義的標籤或 ⓘ）。 */
const EMPTY_STATUS_TEXT: Record<string, string> = {
  cancelled: "聽寫已取消",
  interrupted: "處理中斷或尚未完成",
  error: "聽寫發生錯誤",
  too_short: "錄音太短，沒有送出辨識",
  silent: "沒有偵測到語音",
  mic_unavailable: "麥克風無法使用",
  stt_failed: "辨識失敗",
  empty_transcript: "辨識服務沒有回傳文字",
  paste_failed: "文字已保留，但沒有貼上",
  rewrite_failed: "改寫失敗，選取的文字沒有改動",
  focus_changed: "沒有可以貼上的輸入框",
};

/** 展開後的「下一步」，一行為限。 */
const STATUS_RECOVERY: Record<string, string> = {
  translate_failed: "原文已保留，可以複製。",
  rewrite_failed: "再說一次指令，或改用聽寫。",
  error: "到設定的「一般」重新檢查聽寫設定後再試一次。",
  too_short: "按住快捷鍵久一點，說完再放開。",
  silent: "到設定的「一般」測試麥克風，或換一個輸入裝置。",
  mic_unavailable: "打開 macOS 的麥克風權限，或換一個輸入裝置。",
  stt_failed: "到設定的「辨識與 AI 整理」檢查金鑰、網路和額度。",
  empty_transcript: "常發生的話，檢查麥克風和辨識服務。",
  paste_failed: "先複製文字；常發生的話，檢查 ShuoType 的輔助使用權限。",
  focus_changed: "點回輸入框，再複製這段文字貼上。",
};

/** 歷史列額外標籤（SPEC D19 規則表 B 級）：key 由 Rust 依規則表寫在 `timings.notices`。 */
const NOTICE_PILL: Record<string, { label: string; cls: string } | undefined> = {
  stt_switched: { label: "已改用其他服務", cls: "blue" },
  clipboard_not_restored: { label: "剪貼簿未還原", cls: "amber" },
  polish_fallback: { label: "已貼原文", cls: "amber" },
};

/** 「已改用其他服務」的 title：A → B；缺資料時回 undefined。 */
function sttSwitchTitle(timings: HistoryEntry["timings"]): string | undefined {
  const from = timings?.stt_switched_from;
  const to = timings?.stt_provider;
  if (!from || !to) return undefined;
  return `${STT_PROVIDER_NAME[from] ?? from} → ${STT_PROVIDER_NAME[to] ?? to}`;
}

const MODE_LABEL: Record<PolishMode | "rewrite" | "translate", string> = { ...MODE_NAMES, rewrite: "改寫選取文字", translate: "翻譯" };

const OUTCOME_LABEL: Record<string, string> = {
  raw: "原樣輸出",
  changed: "已整理",
  unchanged: "無需變更",
  fallback: "未整理，保留原文",
};

const FALLBACK_LABEL: Record<string, string> = {
  natural_consent_required: "尚未確認 AI 整理",
  intent_consent_required: "尚未確認 AI 整理",
  correct_consent_required: "尚未確認 AI 整理",
  organize_consent_required: "尚未確認 AI 整理",
  provider_unavailable: "AI 整理服務無法使用",
  codex_not_installed: "尚未找到 Codex CLI",
  codex_auth_required: "Codex CLI 尚未登入",
  codex_unsupported: "Codex CLI 版本不支援安全校字",
  local_only: "僅限本機已阻擋雲端",
  cloud_model_unsupported: "Ollama 雲端模型會把文字送上雲端，ShuoType 不支援",
  cloud_consent_required: "尚未確認雲端資料傳送",
  invalid_custom_url: "服務網址格式不正確",
  provider_error: "AI 整理服務執行失敗",
  codex_busy: "Codex 正在處理上一段文字",
  codex_cancelled: "Codex 校字已取消",
  codex_timeout: "Codex 校字逾時",
  codex_usage_limited: "Codex 額度目前不可用",
  codex_invalid_output: "Codex 回傳格式不安全",
  codex_output_rejected: "Codex 校字未通過內容保護",
  empty_output: "整理結果為空",
  length_violation: "整理結果長度異常",
  low_overlap: "內容重疊度過低",
  high_novelty: "整理結果新增過多內容",
  meaning_anchor_mismatch: "整理後重要事實或意思不一致",
  novel_number: "整理結果新增原文沒有的數字",
  novel_negation: "整理結果新增原文沒有的否定",
};

const STT_MODEL_LABEL: Record<string, string> = {
  scribe_v2: "ElevenLabs Scribe v2",
  "qwen3-asr-1.7b-q8_0": "Qwen3-ASR 1.7B",
  "qwen3-asr-0.6b-q8_0": "Qwen3-ASR 0.6B",
  "large-v3-turbo": "Whisper Large v3 Turbo",
  "large-v3": "Whisper Large v3",
  "whisper-large-v3": "Whisper Large v3",
  "whisper-large-v3-turbo": "Whisper Large v3 Turbo",
  "nova-3": "Nova-3",
  "gpt-transcribe": "GPT Transcribe",
  "gpt-4o-mini-transcribe": "GPT-4o mini Transcribe",
  "voxtral-mini-latest": "Voxtral Mini Transcribe",
  "voxtral-mini-transcribe-latest": "Voxtral Mini Transcribe 3",
};

type HistoryError = {
  message: string;
  canReload: boolean;
};

function historyMetadata(entry: HistoryEntry) {
  const mode = entry.polish?.mode ?? entry.polish_mode ?? entry.mode;
  const provider = entry.polish?.provider ?? entry.polish_provider ?? entry.provider;
  const outcome = entry.polish?.outcome ?? entry.polish_outcome ?? entry.outcome;
  const fallbackReason = entry.polish?.fallback_reason ?? entry.fallback_reason;
  const codexPayloadStarted = entry.polish?.codex_payload_started;
  const sttMs = entry.timings?.stt_ms ?? entry.timings?.stt;
  const polishMs = entry.timings?.polish_ms ?? entry.timings?.polish;
  const releaseToPasteMs = entry.timings?.release_to_paste_ms;
  const focusGuardMs = entry.timings?.focus_guard_ms;
  const injectMs = entry.timings?.inject_ms;
  const sttModel = entry.timings?.stt_model;
  const promptTermCount = entry.timings?.prompt_term_count;
  const contextTermCount = entry.timings?.context_term_count;
  const audioInputRms = entry.timings?.audio_input_rms;
  const audioClippedRatio = entry.timings?.audio_clipped_ratio;
  return {
    mode,
    provider,
    outcome,
    fallbackReason,
    codexPayloadStarted,
    sttMs,
    polishMs,
    releaseToPasteMs,
    focusGuardMs,
    injectMs,
    sttModel,
    promptTermCount,
    contextTermCount,
    audioInputRms,
    audioClippedRatio,
  };
}

function formatDuration(ms: number | null | undefined) {
  if (ms === null || ms === undefined) return null;
  return ms >= 1000 ? `${(ms / 1000).toFixed(1)} 秒` : `${Math.round(ms)} ms`;
}

function audioQuality(rms: number | undefined, clippedRatio: number | undefined) {
  if (rms === undefined && clippedRatio === undefined) return null;
  if ((clippedRatio ?? 0) >= 0.005) return "可能破音，請降低輸入音量或離麥克風遠一點";
  if ((rms ?? 1) < 0.02) return "收音偏小，請靠近麥克風或提高輸入音量";
  return "收音音量正常";
}

/** 字串雜湊（FNV-1a），只用來產生穩定的列 key。 */
function hashText(text: string) {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(36);
}

/**
 * 列的穩定 key：展開狀態與草稿都掛在這裡，不能用陣列索引（載入更多或新增一筆會位移）。
 * 有 delivery_id 用它；只有錄音的列用錄音 id；都沒有就用時間＋文字算雜湊。
 */
function entryKey(entry: HistoryEntry) {
  if (entry.delivery_id !== undefined && entry.delivery_id !== null) return `d${entry.delivery_id}`;
  if (entry.recording_id) return `r${entry.recording_id}`;
  return `h${hashText(`${entry.ts}\u0000${entry.text ?? ""}\u0000${entry.raw ?? ""}`)}`;
}

const DATE_FORMAT: Intl.DateTimeFormatOptions = { year: "numeric", month: "long", day: "numeric" };
const TIME_FORMAT: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit", hour12: true };

/** 列選單是 <details>：選完項目或按 Esc 都要收起，焦點回到 ⋯。 */
function closeRowMenu(item: HTMLElement) {
  const menu = item.closest("details");
  if (menu) menu.open = false;
}

function closeRowMenuOnEscape(event: KeyboardEvent<HTMLDetailsElement>) {
  if (event.key !== "Escape" || !event.currentTarget.open) return;
  event.preventDefault();
  event.stopPropagation();
  event.currentTarget.open = false;
  event.currentTarget.querySelector("summary")?.focus();
}

/** 重新辨識前的確認：一兩句講清楚送去哪、會不會計費。網域等細節在資料收據裡。 */
function retryCopy(provider: string | undefined) {
  const disclosure = retryDisclosure(provider);
  if (!disclosure.allowed) return "無法確認要送到哪個辨識服務，請稍後再試。";
  if (provider === "local") return "用本機模型重新辨識，不會連網。結果不會自動貼上。";
  return `會把這段錄音再送到 ${disclosure.name} 辨識，可能再計費。結果不會自動貼上。`;
}

function ClearHistoryDialog({ opener, busy, onClose, onConfirm }: { opener: RefObject<HTMLButtonElement | null>; busy: boolean; onClose: () => void; onConfirm: () => void }) {
  const dialog = useModal(opener);
  return <dialog ref={dialog} className="dictionary-dialog history-clear-dialog no-drag" aria-labelledby="clear-history-title" aria-describedby="clear-history-description" onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
    <h2 id="clear-history-title">清除所有歷史紀錄？</h2>
    <p id="clear-history-description">這台 Mac 上的聽寫文字和錄音都會刪除，無法復原。</p>
    <div className="service-actions"><button className="btn" autoFocus disabled={busy} onClick={onClose}>取消</button><button className="btn danger-quiet" disabled={busy} onClick={onConfirm}>清除</button></div>
  </dialog>;
}

/**
 * 單筆刪除確認：同字典頁單筆移除的對話框。
 * 取消後焦點回到那一列的 ⋯；那一列已經刪掉就回到搜尋鈕。
 */
function DeleteEntryDialog({ withAudio, opener, fallback, busy, onClose, onConfirm }: { withAudio: boolean | null; opener: HTMLElement | null; fallback: RefObject<HTMLButtonElement | null>; busy: boolean; onClose: () => void; onConfirm: () => void }) {
  const dialog = useModal(opener, fallback);
  return <dialog ref={dialog} className="dictionary-dialog history-clear-dialog no-drag" aria-labelledby="delete-entry-title" aria-describedby="delete-entry-description" onCancel={(event) => { event.preventDefault(); if (!busy) onClose(); }}>
    <h2 id="delete-entry-title">刪除這筆紀錄？</h2>
    <p id="delete-entry-description">{withAudio === null ? "這筆紀錄會從歷史刪除，沒有其他紀錄用到的錄音也會一起刪，無法復原。" : withAudio ? "這筆紀錄和錄音都會刪除，無法復原。" : "這筆紀錄會從歷史刪除，無法復原。"}</p>
    <div className="service-actions"><button className="btn" autoFocus disabled={busy} onClick={onClose}>取消</button><button className="btn danger-quiet" disabled={busy} onClick={onConfirm}>刪除</button></div>
  </dialog>;
}

const RECEIPT_FIELD: Record<string, string> = { audio: "音訊", keyterms: "字典詞彙", transcript: "聽寫文字", instruction: "語音指令", selected_text: "選取文字", app_category: "App 類別", cursor_before: "游標前的文字", screen_context: "畫面文字" };

/** 詳細資料：資料收據與處理過程合成一份，只列有紀錄的項目（不顯示一排「未記錄」）。 */
function HistoryDetails({ entry, recording }: { entry: HistoryEntry; recording: "saved" | "expired" | "failed" | null }) {
  const meta = historyMetadata(entry);
  const audioQualityText = audioQuality(meta.audioInputRms, meta.audioClippedRatio);
  const rows: { term: string; value: ReactNode; warn?: boolean }[] = [];
  if (entry.data_receipt?.length) {
    rows.push({ term: "資料收據", value: entry.data_receipt.map((step, index) => <span className="history-receipt-step" key={`${step.host}-${index}`}>
      {step.service} → {step.host}：{step.fields.map((field) => RECEIPT_FIELD[field] ?? field).join("、")}
      {step.chars !== undefined ? `，${step.chars} 字` : ""}{step.audio_ms !== undefined ? `，${formatDuration(step.audio_ms)}` : ""}{step.keyterms ? `，${step.keyterms} 個詞彙` : ""}
    </span>) });
  } else if (meta.codexPayloadStarted) {
    rows.push({ term: "資料收據", value: "Codex CLI 已送出文字，網域由 CLI 決定" });
  } else if (entry.data_receipt) {
    rows.push({ term: "資料收據", value: "沒有連網，全在這台 Mac 處理" });
  }
  if (recording === "saved") rows.push({ term: "錄音", value: "已保存，可以重新辨識" });
  else if (recording === "expired") rows.push({ term: "錄音", value: "已到期或刪除" });
  else if (recording === "failed") rows.push({ term: "錄音", value: "沒有保存" });
  if (meta.sttModel) {
    rows.push({ term: "語音模型", value: <>{STT_MODEL_LABEL[meta.sttModel] ?? meta.sttModel}{meta.promptTermCount ? ` · 套用 ${meta.promptTermCount} 個詞彙` : ""}</> });
  }
  if (meta.mode) rows.push({ term: "AI 整理", value: MODE_LABEL[meta.mode] });
  if (entry.target_language) rows.push({ term: "目標語言", value: TARGET_LANGUAGE_NAMES[entry.target_language] ?? entry.target_language });
  if (meta.provider && meta.mode !== "raw") {
    // 收據裡不含音訊的那一步就是 AI 整理；語音辨識可能送到另一家，不能拿它的網域來認。
    const polishHost = entry.data_receipt?.find((step) => !step.fields.includes("audio"))?.host;
    rows.push({ term: "AI 整理服務", value: knownCustomService(meta.provider, polishHost) ?? PROVIDER_LABEL[meta.provider] ?? meta.provider });
  }
  // 不整理時「結果：原樣輸出」跟上一行重複，不列。
  if (meta.outcome && meta.outcome !== "raw") rows.push({ term: "結果", value: OUTCOME_LABEL[meta.outcome] ?? meta.outcome });
  if (meta.fallbackReason) rows.push({ term: "未整理原因", value: FALLBACK_LABEL[meta.fallbackReason] ?? meta.fallbackReason, warn: true });
  if (meta.provider === "codex" && meta.codexPayloadStarted !== undefined) {
    rows.push({ term: "Codex 文字傳送", value: meta.codexPayloadStarted ? "已送出文字" : meta.outcome === "unchanged" ? "沒有送出：沒有需要校對的詞，未用額度" : "沒有送出：安全檢查先擋下，未用額度" });
  }
  if (entry.intent_anchors) rows.push({ term: "重要詞語變動", value: `數字、否定、日期等新增 ${entry.intent_anchors.added} 個、移除 ${entry.intent_anchors.removed} 個` });
  if (entry.reverted_to_raw) rows.push({ term: "還原", value: "已換回原文" });
  if (entry.post_edit) rows.push({ term: "貼上後修改", value: `${entry.post_edit.changed_chars} 字／${entry.post_edit.inserted_chars} 字` });
  if (audioQualityText) rows.push({ term: "收音品質", value: audioQualityText });
  const timings = [
    ["放開到貼上", meta.releaseToPasteMs], ["語音辨識", meta.sttMs], ["AI 整理", meta.polishMs],
    ["確認游標位置", meta.focusGuardMs], ["貼上", meta.injectMs],
    ["放開到開始處理", entry.timings?.stop_to_processing_ms], ["放開到送出辨識", entry.timings?.stop_to_request_ms],
  ].flatMap(([label, ms]) => { const text = formatDuration(ms as number | null | undefined); return text ? [`${label} ${text}`] : []; });
  if (timings.length) rows.push({ term: "耗時", value: timings.map((piece, index) => <span className="history-timing" key={piece}>{index ? " · " : ""}{piece}</span>) });
  if (!rows.length) return <p className="helper-text history-details-empty">這筆是舊紀錄，沒有詳細資料。</p>;
  return <dl className="history-audit-grid">
    {rows.map((row) => <div key={row.term} className={row.warn ? "history-fallback" : undefined}><dt>{row.term}</dt><dd>{row.value}</dd></div>)}
  </dl>;
}

export default function History({
  onCopied,
  historyEnabled,
  retention = "forever",
  onOpenPrivacy,
}: {
  onCopied: () => void;
  historyEnabled: boolean;
  retention?: "forever" | "30d" | "7d" | "24h" | "none";
  onOpenPrivacy?: () => void;
}) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [pending, setPending] = useState<PendingResult | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<HistoryError | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [query, setQuery] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [limit, setLimit] = useState(HISTORY_PAGE);
  const [loadingMore, setLoadingMore] = useState(false);
  const loadGeneration = useRef(0);
  // 換關鍵字就從第一頁重新開始。
  useEffect(() => { setLimit(HISTORY_PAGE); }, [searchQuery]);
  useEffect(() => {
    const timer = window.setTimeout(() => setSearchQuery(query), 200);
    return () => window.clearTimeout(timer);
  }, [query]);
  const [filter, setFilter] = useState("all");
  const [confirmClear, setConfirmClear] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchFocus, setSearchFocus] = useState(0);
  const searchToggle = useRef<HTMLButtonElement>(null);
  useFindShortcut(() => { setSearchOpen(true); setSearchFocus((n) => n + 1); });
  const clearButton = useRef<HTMLButtonElement>(null);
  const [clearing, setClearing] = useState(false);
  /** withAudio：錄音會不會一起刪；null＝後端沒能回答，文案改成不肯定的說法。 */
  const [confirmDelete, setConfirmDelete] = useState<{ id: string; withAudio: boolean | null; opener: HTMLElement | null } | null>(null);
  const deletePrompt = useRef(0);
  const [deletingEntry, setDeletingEntry] = useState(false);
  // 刪掉那筆的錄音在錄音清單重讀前先藏起來，不要閃出一列「只有錄音」。
  const [deletedRecordings, setDeletedRecordings] = useState<ReadonlySet<string>>(() => new Set());
  // 點選單外面要收起：列選單是 <details>（選完項目時另外收起）。
  useEffect(() => {
    const outside = (event: PointerEvent) => {
      const target = event.target as Node;
      document.querySelectorAll<HTMLDetailsElement>("details.history-row-menu[open]").forEach((menu) => {
        if (!menu.contains(target)) menu.open = false;
      });
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, []);
  const [detailsOpen, setDetailsOpen] = useState<Set<string>>(() => new Set());
  // 「記住正確用語」只在選了某一列的文字時出現。
  const [selection, setSelection] = useState<{ id: string; text: string } | null>(null);
  useEffect(() => {
    const update = () => {
      const current = window.getSelection();
      const text = current?.toString().trim() ?? "";
      const anchor = current?.anchorNode ?? null;
      const element = anchor && (anchor.nodeType === Node.ELEMENT_NODE ? anchor as Element : anchor.parentElement);
      const holder = element?.closest("[data-history-text]");
      const id = holder?.getAttribute("data-history-text");
      const next = id && text && text.length <= 60 && !text.includes("\n") ? { id, text } : null;
      setSelection((previous) => previous?.id === next?.id && previous?.text === next?.text ? previous : next);
    };
    document.addEventListener("selectionchange", update);
    return () => document.removeEventListener("selectionchange", update);
  }, []);

  const loadHistory = useCallback(() => {
    const generation = ++loadGeneration.current;
    // 載入更多時保留目前清單（不跳回頂端），只把按鈕改成載入中。
    if (limit > HISTORY_PAGE) setLoadingMore(true); else setLoading(true);
    setError(null);
    Promise.all([
      invoke<HistoryEntry[]>("get_history", { n: limit, ...(searchQuery ? { query: searchQuery } : {}) }),
      invoke<PendingResult | null>("get_pending_result"),
    ])
      .then(([history, memoryResult]) => {
        if (generation !== loadGeneration.current) return;
        setEntries(history);
        setPending(memoryResult);
      })
      .catch((reason) => generation === loadGeneration.current && setError({
        message: `無法讀取歷史紀錄：${String(reason)}`,
        canReload: true,
      }))
      .finally(() => { if (generation === loadGeneration.current) { setLoading(false); setLoadingMore(false); } });
  }, [searchQuery, limit]);

  useEffect(() => {
    let disposed = false;
    let session = 0;
    const unlisten = listen<DictationEvent>("dictation-status", ({ payload }) => {
      if (disposed || payload.session < session) return;
      session = payload.session;
      if (payload.phase === "finished") loadHistory();
    });
    // Subscribe before loading so a result arriving on this page is not missed.
    loadHistory();
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, [loadHistory]);

  const recordings = useHistoryRecordings(loadHistory);
  const { invalidate: invalidateRecordings, load: loadRecordings } = recordings;
  useEffect(() => {
    const changed = (event: Event) => {
      // 這頁自己刪的單筆：清單已經更新，不整頁清空重載。
      if (historyEntryWasDeleted(event)) return;
      ++loadGeneration.current;
      setEntries([]); setPending(null); setLoading(false);
      invalidateRecordings(true);
      if (!historyWasCleared(event)) loadHistory();
      void loadRecordings();
    };
    window.addEventListener(HISTORY_CHANGED, changed);
    return () => window.removeEventListener(HISTORY_CHANGED, changed);
  }, [loadHistory, invalidateRecordings, loadRecordings]);
  const recordingData = recordings.data;
  const availableRecordings = useMemo(() => recordingData ? new Set(recordingData.entries.map((entry) => entry.id)) : undefined, [recordingData]);
  // App 每 2 秒更新狀態會讓這頁重新 render；清單、key 與日期時間字串只在資料或篩選變了才重算。
  const { rowCount, list } = useMemo(() => {
    // Interrupted recordings may not have a text history record; keep their retry reachable.
    const rows: HistoryEntry[] = [...entries, ...(recordingData?.entries ?? [])
      .filter((recording) => !deletedRecordings.has(recording.id) && !entries.some((entry) => entry.recording_id === recording.id))
      .map((recording) => ({ ts: new Date(recording.created_at * 1000).toISOString(), duration_s: recording.duration_s, status: recording.status, text: "", raw: "", recording_id: recording.id }))];
    const needle = searchQuery.toLowerCase();
    const seen = new Map<string, number>();
    const visible = rows.sort((a, b) => new Date(b.ts).getTime() - new Date(a.ts).getTime()).filter((entry) => {
      const mode = historyMetadata(entry).mode;
      const kind = mode === "translate" ? "translate" : mode === "rewrite" ? "rewrite" : "dictation";
      return (filter === "all" || filter === kind) && `${entry.text ?? ""} ${entry.raw ?? ""}`.toLowerCase().includes(needle);
    }).map((entry) => {
      const base = entryKey(entry);
      const count = seen.get(base) ?? 0;
      seen.set(base, count + 1);
      return { entry, id: count ? `${base}-${count}` : base, date: new Date(entry.ts).toLocaleDateString("zh-TW", DATE_FORMAT), time: new Date(entry.ts).toLocaleTimeString("zh-TW", TIME_FORMAT) };
    });
    return { rowCount: rows.length, list: visible };
  }, [entries, recordingData, deletedRecordings, filter, searchQuery]);
  const copy = (text: string) => {
    setError(null);
    return invoke("copy_text", { text })
      .then(onCopied)
      .catch((reason) => setError({
        message: `複製失敗：${String(reason)}`,
        canReload: false,
      }));
  };

  const toggle = (id: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const clearAll = () => {
    setError(null);
    setClearing(true);
    return invoke("clear_history")
      .then(() => notifyHistoryChanged(true))
      .catch((reason) => setError({
        message: `清除失敗：${String(reason)}`,
        canReload: false,
      }))
      .finally(() => { setClearing(false); setConfirmClear(false); });
  };

  const deleteEntry = () => {
    if (!confirmDelete) return Promise.resolve();
    const { id } = confirmDelete;
    const recordingId = entries.find((entry) => entry.id === id)?.recording_id;
    setError(null);
    setDeletingEntry(true);
    return invoke("delete_history_entry", { id })
      .then(() => {
        setEntries((current) => current.filter((entry) => entry.id !== id));
        if (recordingId) setDeletedRecordings((current) => new Set(current).add(recordingId));
        // 重讀補上下一頁的紀錄、還沒貼上的文字（可能就是刪掉的那段）與錄音。
        loadHistory();
        void loadRecordings();
        notifyHistoryChanged(false, true);
      })
      .catch((reason) => setError({
        message: `刪除失敗：${String(reason)}`,
        canReload: true,
      }))
      .finally(() => { setDeletingEntry(false); setConfirmDelete(null); });
  };

  const discardPending = () => {
    setError(null);
    if (!pending) return Promise.resolve();
    return invoke("clear_pending_result", { recoveryId: pending.recovery_id })
      .then(loadHistory)
      .catch((reason) => setError({
        message: `刪除失敗：${String(reason)}`,
        canReload: false,
      }));
  };

  return (
    <div className="page-in history-page">
      <header className="phase-b-heading">
        <h1>歷史紀錄</h1>
        <div className="phase-b-header-actions">
          <button ref={searchToggle} className="phase-b-icon" aria-label="搜尋歷史" title="搜尋（⌘F）" aria-expanded={searchOpen} onClick={() => { setSearchOpen(!searchOpen); setQuery(""); }}><SearchIcon /></button>
          <button ref={clearButton} className="phase-b-icon" aria-label="清除歷史…" title="清除歷史…" disabled={!rowCount} onClick={() => setConfirmClear(true)}><TrashIcon /></button>
        </div>
      </header>
      {searchOpen && <SearchField label="搜尋聽寫紀錄" placeholder="搜尋聽寫內容…" value={query} onChange={setQuery} focusSignal={searchFocus} onClose={() => { setSearchOpen(false); searchToggle.current?.focus(); }} />}
      {confirmClear && <ClearHistoryDialog opener={clearButton} busy={clearing} onClose={() => setConfirmClear(false)} onConfirm={() => void clearAll()} />}
      {confirmDelete && <DeleteEntryDialog withAudio={confirmDelete.withAudio} opener={confirmDelete.opener} fallback={searchToggle} busy={deletingEntry} onClose={() => setConfirmDelete(null)} onConfirm={() => void deleteEntry()} />}
      {historyEnabled ? <section className="history-info" aria-label="歷史保存資訊">
        <span>{retention === "none" ? "不保留歷史" : `保留：${RETENTION_NAMES[retention]} · 只存在這台 Mac`}</span>
        {onOpenPrivacy && <button className="text-button" onClick={onOpenPrivacy}>調整</button>}
      </section> : <div className="config-warning history-off" role="status">
        <span>歷史紀錄已關閉，新的聽寫不會保存。</span>
        {onOpenPrivacy && <button className="text-button" onClick={onOpenPrivacy}>調整</button>}
      </div>}

      {error && (
        <div className="config-error mb-4" role="alert">
          <span>{error.message}</span>
          {error.canReload && <button className="btn no-drag" onClick={loadHistory}>重新載入</button>}
        </div>
      )}

      {pending && (
        <section className="card p-4 mb-4 history-pending" aria-label="還沒貼上的文字">
          <div className="flex flex-wrap items-start justify-between gap-4">
            <div className="min-w-0">
              <strong className="text-[length:var(--font-control)]">有一段文字還沒貼上</strong>
              <p className="text-[length:var(--font-caption)] mt-1" style={{ color: "var(--muted)" }}>
                {pending.reason === "manual_retry"
                  ? "重新辨識完成，複製後自行貼上。"
                  : pending.reason === "translate_failed"
                  ? "翻譯失敗，原文可以複製。"
                  : pending.reason === "focus_changed"
                  ? "完成時沒有可以貼上的輸入框。"
                  : "ShuoType 沒能貼上這段文字。"}
                {!historyEnabled && "ShuoType 關閉後就會消失。"}
              </p>
              <p className="text-[length:var(--font-control)] mt-3 whitespace-pre-wrap select-text">{pending.text}</p>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <button className="btn no-drag" onClick={() => copy(pending.text)}>複製</button>
              <button
                className="btn danger-quiet no-drag"
                onClick={discardPending}
              >
                刪除
              </button>
            </div>
          </div>
        </section>
      )}

      <div className="phase-b-segments" role="group" aria-label="歷史類型">{[["all", "所有"], ["dictation", "聽寫"], ["translate", "翻譯"], ["rewrite", "改寫"]].map(([id, label]) => <button key={id} aria-pressed={filter === id} onClick={() => setFilter(id)}>{label}</button>)}</div>
      {recordings.error && <p className="config-error" role="alert">{recordings.error}<button className="btn" onClick={() => void recordings.load()}>重試</button></p>}
      {recordings.message && <p className="helper-text" role="status">{recordings.message}</p>}
      <div className="history-list" aria-busy={loading}>
        {/* 搜尋換字時保留目前清單（已依關鍵字即時過濾），不要每打一字整個清單閃一次。 */}
        {loading && entries.length === 0 && (
          <div className="history-state" role="status">正在載入歷史紀錄…</div>
        )}
        {!loading && !error && list.length === 0 && (!pending || query || filter !== "all") && (
          <div className="phase-b-empty"><strong>{query || filter !== "all" ? "沒有符合條件的紀錄" : "還沒有聽寫"}</strong><p>{query || filter !== "all" ? "試試其他關鍵字或類型。" : "完成第一次聽寫後，原文與輸出會顯示在這裡。"}</p></div>
        )}
        {(!loading || entries.length > 0) && list.map(({ entry, id, date, time }, index) => {
          const open = expanded.has(id);
          const finalText = entry.text || entry.raw || "";
          const pill = finalText ? STATUS_PILL[entry.status] : undefined;
          const summaryText = finalText || EMPTY_STATUS_TEXT[entry.status] || "這次聽寫沒有產生文字";
          const rawText = typeof entry.raw === "string" ? entry.raw : "";
          const meta = historyMetadata(entry);
          const recovery = STATUS_RECOVERY[entry.status];
          const previousDate = index > 0 ? list[index - 1].date : null;
          const recordingId = entry.recording_id;
          const hasAudio = Boolean(!entry.recording_save_failed && recordingId && availableRecordings?.has(recordingId));
          const recordingState = entry.recording_save_failed ? "failed" : recordingId && availableRecordings ? (hasAudio ? "saved" : "expired") : null;
          const rawLabel = meta.mode === "rewrite" ? "語音指令" : "原文";
          const showRaw = rawText.length > 0 && rawText !== finalText;
          const showDetails = detailsOpen.has(id);
          const busy = Boolean(recordings.busy);
          const startRetry = () => { recordings.setDeleting(null); recordings.setConfirm(recordingId!); };
          return (
            <section className="history-date-group" key={id}>
            {date !== previousDate && <h2 className="history-date">{date}</h2>}
            <article className={`history-entry ${open ? "expanded" : ""}`} tabIndex={0} aria-label={`紀錄 ${summaryText}`} aria-expanded={open}
              onKeyDown={(event) => { if (event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); toggle(id); } }}
              onClick={(event) => { if (!(event.target as HTMLElement).closest("button, input, select, summary, a, form, .history-details, .history-row-extra") && !window.getSelection()?.toString()) toggle(id); }}>
              <div className="history-summary">
                <time className="hist-time" dateTime={entry.ts}>{time}</time>
                <div className="history-body"><span className={`hist-text ${!finalText ? "failed" : ""}`} data-history-text={finalText ? id : undefined}>{summaryText}</span>
                  {pill && <span className={`pill ${pill.cls}`}>{pill.label}</span>}
                  {(entry.timings?.notices ?? []).map((key) => { const notice = NOTICE_PILL[key]; return notice ? <span key={key} className={`pill ${notice.cls}`} title={key === "stt_switched" ? sttSwitchTitle(entry.timings) : undefined}>{notice.label}</span> : null; })}
                  {meta.audioInputRms !== undefined && meta.audioInputRms < 0.02 && <span className="pill amber">音量不足</span>}
                </div>
                <div className="history-action-group">
                  {hasAudio && !finalText && <button className="btn history-failed-retry" disabled={busy} onClick={startRetry}>重新辨識</button>}
                  <div className="history-row-actions">
                    {finalText && <button className="phase-b-icon history-copy" aria-label="複製" title="複製" onClick={() => void copy(finalText)}><IconCopy /></button>}
                    {hasAudio || entry.id
                      ? <details className="phase-b-menu-anchor history-row-menu" onKeyDown={closeRowMenuOnEscape}><summary className="phase-b-icon" aria-label="更多動作" title="更多">⋯</summary><div className="phase-b-menu">
                        {hasAudio && <><button disabled={busy} onClick={(event) => { closeRowMenu(event.currentTarget); startRetry(); }}>重新辨識…</button><button disabled={busy} onClick={(event) => { closeRowMenu(event.currentTarget); recordings.setConfirm(null); recordings.setDeleting(recordingId!); }}>刪除錄音…</button></>}
                        {entry.id && <button className="danger" disabled={busy || deletingEntry} onClick={(event) => {
                          const opener = event.currentTarget.closest("details")?.querySelector("summary") ?? null;
                          closeRowMenu(event.currentTarget);
                          recordings.setConfirm(null); recordings.setDeleting(null);
                          const prompt = ++deletePrompt.current;
                          const id = entry.id!;
                          if (!hasAudio) { setConfirmDelete({ id, withAudio: false, opener }); return; }
                          // 錄音只有這筆在用才會跟著刪（重新辨識補回的那筆共用同一段錄音）。共用的那筆
                          // 可能不在已載入的清單裡（搜尋中、還沒載入更多），所以問後端看整個歷史檔。
                          void invoke<boolean>("history_entry_deletes_recording", { id })
                            .then((withAudio) => withAudio, () => null)
                            .then((withAudio) => { if (prompt === deletePrompt.current) setConfirmDelete({ id, withAudio, opener }); });
                        }}>刪除…</button>}
                      </div></details>
                      : <span className="history-menu-slot" aria-hidden="true" />}
                  </div>
                </div>
              </div>
              {finalText && <WordCorrection key={`${id}-correction`} text={finalText} selection={selection?.id === id ? selection.text : ""} />}
              {recordingId && recordings.confirm === recordingId && <div className="history-inline-confirm history-row-extra" role="group" aria-label="確認重新辨識" onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); recordings.setConfirm(null); } }}>
                <p>{retryCopy(recordings.data?.provider)}</p>
                <div className="service-actions"><button className="btn" onClick={() => recordings.setConfirm(null)}>取消</button><button className="btn-primary" autoFocus disabled={busy || !retryDisclosure(recordings.data?.provider).allowed} onClick={() => void recordings.retry(recordingId)}>重新辨識</button></div>
              </div>}
              {recordingId && recordings.deleting === recordingId && <div className="history-inline-confirm history-row-extra" role="group" aria-label="確認刪除錄音" onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); recordings.setDeleting(null); } }}>
                <p>刪除這段錄音後就不能重新辨識，文字會留著。</p>
                <div className="service-actions"><button className="btn" autoFocus onClick={() => recordings.setDeleting(null)}>取消</button><button className="btn danger-quiet" onClick={() => void recordings.remove(recordingId)}>刪除</button></div>
              </div>}
              {recordingId && recordings.busy === recordingId && <div className="history-inline-confirm history-row-extra"><p role="status">正在重新辨識…</p><div className="service-actions"><button className="btn" onClick={() => void recordings.cancel()}>取消重新辨識</button></div></div>}
              {recordingId && recordings.result?.id === recordingId && <div className="history-inline-confirm history-row-extra"><strong>重新辨識結果</strong><p className="select-text">{recordings.result.text}</p><div className="service-actions"><button className="btn" onClick={() => void copy(recordings.result!.text)}>複製結果</button></div></div>}

              {open && (
                <div className="history-details" id={`${id}-details`}>
                  {recovery && <p className="history-recovery">{recovery}</p>}
                  {showRaw && <HistoryDiff rawLabel={rawLabel} raw={rawText} final={finalText} allowDiff={meta.mode !== "translate" && meta.mode !== "rewrite"} onCopy={(text) => void copy(text)} />}
                  <button className="text-button history-details-toggle" aria-expanded={showDetails} aria-controls={`${id}-more`} onClick={() => setDetailsOpen((current) => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next; })}>{showDetails ? "隱藏詳細資料" : "詳細資料"}</button>
                  {showDetails && <div id={`${id}-more`}><HistoryDetails entry={entry} recording={recordingState} /></div>}
                </div>
              )}
            </article>
            </section>
          );
        })}
        {!loading && !error && entries.length >= limit && limit < HISTORY_MAX && <div className="history-more"><button className="btn" disabled={loadingMore} onClick={() => setLimit((current) => Math.min(current + HISTORY_PAGE, HISTORY_MAX))}>{loadingMore ? "載入中…" : "載入更多"}</button></div>}
        {!loading && !error && entries.length >= HISTORY_MAX && <p className="helper-text history-more" role="status">{searchQuery ? `只顯示最近 ${HISTORY_MAX.toLocaleString("zh-TW")} 筆符合的紀錄；請換更精確的關鍵字。` : `只顯示最近 ${HISTORY_MAX.toLocaleString("zh-TW")} 筆；更早的紀錄請用搜尋找。`}</p>}
      </div>
    </div>
  );
}
