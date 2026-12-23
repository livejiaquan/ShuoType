export interface Status {
  model_id: string;
  model_label: string;
  model_present: boolean;
  stt_ready?: boolean;
  stt_provider?: "local" | "elevenlabs" | "gemini" | "groq" | "deepgram" | "openai" | "mistral";
  stt_label?: string;
  /** 這次聽寫實際先走的路線（"local" 或雲端服務 id）；雲端暫停時可能是 local。判斷資料去向看這個，不看 stt_label 文字。 */
  stt_effective_route?: string;
  /** 先用的服務失敗時，依序可能接手的服務（含本機備援）。 */
  stt_fallbacks?: string[];
  /** 已啟用、已同意且有金鑰的雲端辨識服務，不論是否暫停中；路線暫時走本機時，暫停結束後仍可能收到音訊。 */
  stt_cloud_allowed?: string[];
  accessibility: boolean;
  hotkey_active: boolean;
  hotkey_disabled_actions?: DisabledHotkeyAction[];
  input_device: string | null;
  default_input: string | null;
  input_devices: string[];
  /** 麥克風排名與目前接上的裝置（舊版後端沒有此欄位）。 */
  microphones?: MicrophonesView;
  dictation_state: "idle" | "recording" | "processing";
  context_enabled: boolean;
  hotkey: string;
  paste_last_hotkey?: string;
  revert_raw_hotkey?: string;
  rewrite_hotkey?: string;
  translate_hotkey?: string;
  target_language?: string;
  setup_completed: boolean;
  /** 設定檔存在但讀不到：後端以唯讀的保守預設值執行，設定無法儲存。 */
  config_error?: boolean;
  successful_pastes_this_launch: number;
  history_enabled: boolean;
  typing_speed_cpm?: number;
  history_retention?: "forever" | "30d" | "7d" | "24h" | "none";
  mute_while_recording?: boolean;
  recording_sounds?: boolean;
  typing_hint_enabled?: boolean;
  autostart?: boolean;
  mic_test_passed_this_launch: boolean;
  microphone_permission?: "not_determined" | "restricted" | "denied" | "authorized" | "unknown";
  polish_mode?: PolishMode;
  effective_mode?: PolishMode;
  llm_provider?: string;
  local_only?: boolean;
  execution_location?: ExecutionLocation;
  endpoint_origin?: string | null;
  blocked_reason?: PolishBlockedReason;
}

export type MicrophoneKind = "built_in" | "usb" | "thunderbolt" | "fire_wire" | "pci" | "avb" | "hdmi" | "display_port" | "continuity_wired" | "bluetooth" | "continuity_wireless" | "virtual" | "aggregate" | "unknown";
export interface MicrophoneDevice {
  name: string;
  kind: MicrophoneKind;
  /** 有同名裝置：分不出是哪一支，不會被選用。 */
  ambiguous: boolean;
}
export interface MicrophonesView {
  /** 有序清單：裝置名稱或 "auto"（自動）。 */
  ranking: string[];
  devices: MicrophoneDevice[];
  /** 命中的排名項目；null＝都沒連接，用系統預設。 */
  current_item: string | null;
  /** 現在開始錄音會用的裝置；null＝系統預設。 */
  current_device: string | null;
}

export function microphoneBlocked(status: Status): boolean {
  return status.microphone_permission !== undefined && status.microphone_permission !== "authorized";
}

export interface ContextAudit {
  text: string;
  app_id: string;
  app_name: string;
  surface: "email" | "message" | "technical" | "document" | "neutral";
  /** 擷取當下分開的各欄位；空字串代表這次沒讀到。 */
  fields: ContextAuditFields;
}

export interface ContextAuditFields {
  app: string;
  window: string;
  around_cursor: string;
  selected: string;
  visible: string;
}

export interface PendingResult {
  recovery_id: number;
  raw: string;
  text: string;
  reason: "focus_changed" | "paste_failed" | "manual_retry" | "translate_failed";
}

export type DictationOutcome =
  | "pasted"
  | "paste_failed"
  | "translate_failed"
  | "rewrite_failed"
  | "focus_changed"
  | "stt_failed"
  | "empty_transcript"
  | "mic_unavailable"
  | "too_short"
  | "silent"
  | "cancelled"
  | "error";

export interface DictationEvent {
  session: number;
  phase: "processing" | "finished";
  outcome: DictationOutcome | null;
  recovery_available: boolean;
}

export interface ModelInfo {
  id: string;
  label: string;
  desc: string;
  size_mb: number;
  recommended: boolean;
  /** false 表示只供透明展示，下載與啟用都必須 fail closed。 */
  available: boolean;
  preview: boolean;
  downloaded: boolean;
  active: boolean;
  downloading: boolean;
}

export type PolishMode = "raw" | "clean" | "correct" | "organize" | "natural" | "intent";

export type ExecutionLocation = "none" | "on_device" | "local_service" | "cloud";

export type PolishBlockedReason =
  | "provider_missing"
  | "provider_off"
  | "provider_incomplete"
  | "provider_unavailable"
  | "model_missing"
  | "organize_consent_required"
  | "natural_consent_required"
  | "intent_consent_required"
  | "correct_consent_required"
  | "cloud_consent_required"
  | "local_only"
  | "invalid_endpoint"
  | "cloud_model_unsupported"
  | "invalid_custom_url"
  | "codex_not_installed"
  | "codex_auth_required"
  | "codex_unsupported"
  | "codex_consent_required"
  | "codex_context_consent_required"
  | "codex_unavailable"
  | null;

export interface LlmConfig {
  provider: string;
  model: string;
  base_url: string;
  has_key: boolean;
  /** 與語音辨識共用金鑰的服務（gemini／openai）；其他相容服務為 null。 */
  shared_key_service?: string | null;
  /** Apple Intelligence 可用性：0=可用 1=裝置不支援 2=未開啟 3=模型下載中 4=系統過舊 5=其他 */
  apple_status: number;
  /** 新後端使用 polish_mode；mode 暫留為整合期間的相容欄位。 */
  polish_mode?: PolishMode;
  mode?: PolishMode;
  effective_mode?: PolishMode;
  local_only?: boolean;
  organize_consent_valid?: boolean;
  natural_consent_valid?: boolean;
  intent_consent_valid?: boolean;
  rewrite_consent_valid?: boolean;
  intent_cursor_context?: boolean;
  correct_consent_valid?: boolean;
  cloud_consent_valid?: boolean;
  execution_location?: ExecutionLocation;
  endpoint_origin?: string | null;
  destination_label?: string | null;
  codex_consent_valid?: boolean;
  codex_context_consent_valid?: boolean;
  codex_share_context_terms?: boolean;
  codex_correction_preferences?: string;
  blocked_reason?: PolishBlockedReason;
}

export interface ResolvedLlmConfig extends LlmConfig {
  polish_mode: PolishMode;
  effective_mode: PolishMode;
  local_only: boolean;
  organize_consent_valid: boolean;
  correct_consent_valid: boolean;
  cloud_consent_valid: boolean;
  execution_location: ExecutionLocation;
  endpoint_origin: string | null;
  destination_label: string | null;
  codex_consent_valid: boolean;
  codex_context_consent_valid: boolean;
  codex_share_context_terms: boolean;
  codex_correction_preferences: string;
  blocked_reason: PolishBlockedReason;
}

function endpointInfo(baseUrl: string): { location: ExecutionLocation; origin: string | null } {
  if (!baseUrl.trim()) return { location: "cloud", origin: null };
  try {
    const url = new URL(baseUrl);
    const host = url.hostname.toLowerCase();
    const loopback = host === "localhost" || host === "127.0.0.1" || host === "::1";
    return { location: loopback ? "local_service" : "cloud", origin: url.origin };
  } catch {
    return { location: "cloud", origin: null };
  }
}

/**
 * 後端 P0 欄位整合期間的單一相容層。等 Rust 全面回傳 derived fields 後，
 * 這裡仍保留 fail-closed fallback，避免未知 provider 被誤標成全本地。
 */
export function resolveLlmConfig(config: LlmConfig): ResolvedLlmConfig {
  const polishMode = config.polish_mode ?? config.mode ?? (config.provider === "off" ? "raw" : "clean");
  // 舊後端沒有回傳此欄位時也採隱私預設，避免相容層意外放寬資料流向。
  const localOnly = config.local_only ?? true;

  let inferredLocation: ExecutionLocation;
  let inferredOrigin: string | null = null;
  let inferredDestinationLabel: string | null = null;
  if (config.provider === "off" || !config.provider) {
    inferredLocation = "none";
  } else if (config.provider === "apple" || config.provider === "builtin") {
    inferredLocation = "on_device";
  } else if (config.provider === "ollama" || config.provider === "lmstudio") {
    inferredLocation = "local_service";
  } else if (config.provider === "codex") {
    inferredLocation = "cloud";
    inferredDestinationLabel = "OpenAI Codex";
  } else if (config.provider === "custom") {
    const info = endpointInfo(config.base_url);
    inferredLocation = info.location;
    inferredOrigin = info.origin;
  } else {
    // 未知 provider 絕不推定為本地。
    inferredLocation = "cloud";
  }

  // Codex 永遠是 OpenAI 雲端服務；即使舊後端誤標也不可在 UI 宣稱為本機。
  const executionLocation =
    config.provider === "codex" ? "cloud" : (config.execution_location ?? inferredLocation);
  const endpointOrigin =
    config.provider === "codex" ? null : (config.endpoint_origin ?? inferredOrigin);
  const destinationLabel =
    config.provider === "codex"
      ? "OpenAI Codex"
      : (config.destination_label ?? inferredDestinationLabel);
  const organizeConsentValid = config.organize_consent_valid ?? false;
  const correctConsentValid = config.correct_consent_valid ?? false;
  const codexConsentValid = config.codex_consent_valid ?? false;
  const codexContextConsentValid = config.codex_context_consent_valid ?? false;
  const codexShareContextTerms = config.codex_share_context_terms ?? false;
  const codexCorrectionPreferences = config.codex_correction_preferences ?? "";
  const cloudConsentValid =
    config.cloud_consent_valid ??
    (config.provider === "codex" ? codexConsentValid : executionLocation !== "cloud");

  let blockedReason = config.blocked_reason ?? null;
  if (!blockedReason && polishMode === "natural" && !config.natural_consent_valid) {
    blockedReason = "natural_consent_required";
  }
  if (!blockedReason && polishMode === "intent" && !config.intent_consent_valid) {
    blockedReason = "intent_consent_required";
  }
  if (!blockedReason && polishMode === "organize" && !organizeConsentValid) {
    blockedReason = "organize_consent_required";
  }
  if (!blockedReason && polishMode === "correct" && !correctConsentValid) {
    blockedReason = "correct_consent_required";
  }
  if (
    !blockedReason &&
    polishMode === "correct" &&
    config.provider !== "codex"
  ) {
    // 舊後端若仍把一般 provider 的 CLEAN 路徑回報成 CORRECT，前端也要
    // fail closed，不能向使用者宣稱已做專業校字。
    blockedReason = "provider_unavailable";
  }
  if (
    !blockedReason &&
    polishMode !== "raw" &&
    polishMode !== "correct" &&
    config.provider === "codex"
  ) {
    blockedReason = "provider_unavailable";
  }
  if (
    !blockedReason &&
    polishMode !== "raw" &&
    config.provider === "codex" &&
    !codexConsentValid
  ) {
    blockedReason = "codex_consent_required";
  }
  if (
    !blockedReason &&
    polishMode !== "raw" &&
    config.provider === "codex" &&
    codexShareContextTerms &&
    !codexContextConsentValid
  ) {
    blockedReason = "codex_context_consent_required";
  }
  if (!blockedReason && polishMode !== "raw" && executionLocation === "cloud" && localOnly) {
    blockedReason = "local_only";
  }
  if (!blockedReason && polishMode !== "raw" && executionLocation === "cloud" && !cloudConsentValid) {
    blockedReason = "cloud_consent_required";
  }
  if (!blockedReason && polishMode !== "raw" && (config.provider === "off" || !config.provider)) {
    blockedReason = "provider_missing";
  }

  return {
    ...config,
    polish_mode: polishMode,
    // 前端新認得的隱私 gate 必須能覆蓋舊後端傳回的過時 effective_mode。
    effective_mode: blockedReason ? "raw" : (config.effective_mode ?? polishMode),
    local_only: localOnly,
    organize_consent_valid: organizeConsentValid,
    correct_consent_valid: correctConsentValid,
    cloud_consent_valid: cloudConsentValid,
    execution_location: executionLocation,
    endpoint_origin: endpointOrigin,
    destination_label: destinationLabel,
    codex_consent_valid: codexConsentValid,
    codex_context_consent_valid: codexContextConsentValid,
    codex_share_context_terms: codexShareContextTerms,
    codex_correction_preferences: codexCorrectionPreferences,
    blocked_reason: blockedReason,
  };
}

/** 後端停用的選用快捷鍵：以 action（config 鍵名）比對，message 直接顯示。 */
export interface DisabledHotkeyAction {
  action: string;
  message: string;
}

export interface DictEntry {
  from: string;
  to: string;
}

export interface DownloadProgress {
  model_id: string;
  downloaded_mb: number;
  total_mb: number | null;
  done: boolean;
  downloaded: boolean;
  activation_status: "none" | "waiting_for_idle" | "retry_required";
  error: string | null;
  /** 使用者主動取消（不是失敗）；error 仍帶後端文案。 */
  cancelled: boolean;
}

export interface MicLevel {
  level: number;
  active: boolean;
  generation: number;
  passed: boolean;
  timed_out: boolean;
}

export interface HistoryEntry {
  /** 後端每筆都給（單筆刪除用）；只有錄音、沒有文字紀錄的列沒有。 */
  id?: string;
  target_language?: string;
  data_receipt?: Array<{service: string; host: string; fields: string[]; chars?: number; audio_ms?: number; keyterms: number}>;
  intent_anchors?: { added: number; removed: number };
  delivery_id?: number;
  reverted_to_raw?: boolean;
  post_edit?: { inserted_chars: number; changed_chars: number };
  recording_id?: string;
  recording_save_failed?: boolean;
  ts: string;
  duration_s: number;
  /** 新版紀錄一定會保存；舊版 history.jsonl 可能沒有這個欄位。 */
  raw?: string;
  text: string;
  status: string;
  timings?: {
    stop_to_processing_ms?: number;
    stop_to_request_ms?: number | null;
    recording_save_ms?: number;
    stt_ms?: number;
    polish_ms?: number | null;
    /** 使用者放開熱鍵到文字完成貼上的端到端延遲。 */
    release_to_paste_ms?: number;
    /** 貼上前第一次 bounded AX 目標驗證。 */
    focus_guard_ms?: number;
    /** 剪貼簿交易、最後焦點驗證、Cmd+V 與還原等待。 */
    inject_ms?: number;
    stt_model?: string;
    stt_no_verbatim?: boolean;
    stt_provider?: "local" | "elevenlabs" | "gemini" | "groq" | "deepgram" | "openai" | "mistral";
    audio_destination?: string;
    stt_family?: "Whisper" | "Qwen3Asr" | string;
    stt_language?: string;
    /** 換手或退本機時，第一個嘗試的服務；沒換手為 null／缺欄位。 */
    stt_switched_from?: string | null;
    stt_attempts?: Array<{ provider: string; model: string; outcome: string; ms: number }>;
    /** 歷史列額外標籤的 key（SPEC D19 規則表 B 級），由 Rust 依規則表產生。 */
    notices?: Array<"stt_switched" | "clipboard_not_restored" | "polish_fallback" | string>;
    prompt_term_count?: number;
    context_term_count?: number;
    audio_input_rms?: number;
    audio_clipped_ratio?: number;
    /** 2026-07-15 前曾記錄 peak-normalized RMS，不能當作實際輸入音量。 */
    audio_rms?: number;
    /** 舊版/原型相容欄位。 */
    stt?: number;
    polish?: number | null;
  };
  polish?: HistoryPolishMetadata;
  /** 舊版扁平欄位只供既有 history.jsonl 相容。 */
  polish_mode?: PolishMode;
  mode?: PolishMode | "rewrite" | "translate";
  polish_provider?: string;
  provider?: string;
  polish_outcome?: string;
  outcome?: string;
  fallback_reason?: string | null;
}

/** Rust `polish::HttpFailureKind::as_str()` 的英文碼；message 由後端給、前端只顯示。 */
export const POLISH_HTTP_FAILURE_CODES = ["auth", "permission", "quota", "model_not_found", "bad_request", "rate_limited", "server", "timeout", "connect", "invalid_response", "missing_key", "cancelled"] as const;
export type PolishHttpFailureCode = (typeof POLISH_HTTP_FAILURE_CODES)[number];

/** Tauri command 以結構化錯誤拒絕時的形狀（`CommandError`）；舊字串錯誤回 null。 */
export interface CommandError {
  code: string;
  message: string;
}

export function asCommandError(reason: unknown): CommandError | null {
  if (typeof reason !== "object" || reason === null) return null;
  const { code, message } = reason as Partial<CommandError>;
  return typeof code === "string" && typeof message === "string" ? { code, message } : null;
}

export interface HistoryPolishMetadata {
  mode: PolishMode;
  provider?: string;
  changed: boolean;
  outcome: "raw" | "changed" | "unchanged" | "fallback";
  fallback_reason?: string | null;
  fallback_detail?: PolishHttpFailureCode;
  /** false=沒有任何轉錄 payload byte 寫入主 Codex request；true=傳送已開始。 */
  codex_payload_started?: boolean;
}

export function speechReady(status: Status): boolean { return status.stt_ready ?? status.model_present; }
