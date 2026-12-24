import { readFile, writeFile } from "node:fs/promises";

const indexPath = new URL("../dist/index.html", import.meta.url);
const qaPath = new URL("../dist/qa.html", import.meta.url);
// Relative asset paths work both under `vite preview` (/qa.html) and Vite dev
// (/dist/qa.html), so the durable QA harness is not coupled to one server mode.
const index = (await readFile(indexPath, "utf8")).replace(
  /(src|href)="\/assets\//g,
  '$1="./assets/',
);

const bridge = String.raw`
<script>
(() => {
  const scenario = new URLSearchParams(location.search).get("scenario") || "new-8gb";
  const querySize = Number(new URLSearchParams(location.search).get("textSize"));
  try { localStorage.setItem("shuotype.textSize", String([100, 115, 130, 150, 200].includes(querySize) ? querySize : scenario === "phase-a-200" ? 200 : 100)); } catch {}
  const phaseA = scenario.startsWith("phase-a-");
  const failDownloads = scenario === "download-error";
  const downloadTerminalDelay = failDownloads ? 1200 : 30000;
  const micTimesOut = scenario === "mic-timeout";
  const codexTestTimesOut = scenario === "codex-timeout";
  const cancelledCodexTestIds = new Set();
  let nextCallback = 1;
  let nextEvent = 1;
  let micGeneration = 0;
  let activeDownload = null;
  const callbacks = new Map();
  const listeners = new Map();

  const baseStatus = {
    model_id: "large-v3-turbo",
    model_label: "Large v3 Turbo",
    model_present: false,
    accessibility: false,
    hotkey_active: false,
    input_device: null,
    default_input: "MacBook Pro Microphone",
    input_devices: ["MacBook Pro Microphone", "Studio Display Microphone"],
    stt_cloud_allowed: [],
    dictation_state: "idle",
    context_enabled: true,
    hotkey: "Opt+Shift+C",
    typing_speed_cpm: 40,
    typing_hint_enabled: true,
    rewrite_hotkey: "Ctrl+Option+Space",
    translate_hotkey: "Ctrl+Option+T",
    paste_last_hotkey: "Ctrl+Cmd+V",
    revert_raw_hotkey: "Ctrl+Cmd+Z",
    setup_completed: false,
    successful_pastes_this_launch: 0,
    history_enabled: true,
    mic_test_passed_this_launch: false,
    polish_mode: "raw",
    effective_mode: "raw",
    llm_provider: "off",
    local_only: true,
    execution_location: "none",
    endpoint_origin: null,
    blocked_reason: "provider_missing",
  };

  const state = {
    learning: { enabled: false, terms: scenario === "learning" || scenario === "learning-error" ? [
      {from:"Cloude",term:"Claude",observations:1,active:false,dismissed:false},
      {from:"Towery",term:"Tauri",observations:2,active:true,dismissed:false},
    ] : [] },
    status: { ...baseStatus },
    appleStatus: 2,
    llm: {
      provider: "off", model: "", base_url: "", has_key: false, apple_status: 2,
      polish_mode: "raw", effective_mode: "raw", local_only: true,
      organize_consent_valid: false, correct_consent_valid: false, natural_consent_valid: false,
      cloud_consent_valid: false, execution_location: "none", endpoint_origin: null,
      destination_label: null, codex_consent_valid: false,
      codex_context_consent_valid: false, codex_share_context_terms: false,
      codex_correction_preferences: "", blocked_reason: "provider_missing",
    },
    hardware: {
      architecture: "aarch64", memory_gb: 8, tier: "compact", low_memory_mode: true,
      keep_models_warm: false, recommended_stt: "large-v3-q5_0",
      recommended_llm_provider: "builtin", recommended_llm_model: "qwen3-4b-instruct-2507",
      reason: "8 GB Apple Silicon：使用量化語音模型，轉錄後先釋放 STT 再載入 ShuoType 內建整理模型",
    },
    models: [
      { id: "qwen3-asr-1.7b-q8_0", label: "Qwen3-ASR 1.7B", desc: "新一代短篇多語辨識；台灣真人語料仍在驗證", size_mb: 2084, recommended: false, available: false, preview: true, downloaded: false, active: false, downloading: false },
      { id: "qwen3-asr-0.6b-q8_0", label: "Qwen3-ASR 0.6B", desc: "輕量短篇多語辨識；台灣真人語料仍在驗證", size_mb: 811, recommended: false, available: false, preview: true, downloaded: false, active: false, downloading: false },
      { id: "large-v3-turbo", label: "Large v3 Turbo", desc: "Whisper 速度與品質的平衡選擇，支援詞彙提示", size_mb: 1549, recommended: false, available: true, preview: false, downloaded: false, active: true, downloading: false },
      { id: "large-v3-turbo-q5_0", label: "Large v3 Turbo（量化）", desc: "體積只有 1/3、更省記憶體，品質略降", size_mb: 547, recommended: false, available: true, preview: false, downloaded: false, active: false, downloading: false },
      { id: "large-v3", label: "Large v3", desc: "Whisper 最高辨識品質，支援專有名詞提示", size_mb: 2951, recommended: false, available: true, preview: false, downloaded: false, active: false, downloading: false },
      { id: "large-v3-q5_0", label: "Large v3（量化）", desc: "接近最高品質的省空間選擇", size_mb: 1031, recommended: true, available: true, preview: false, downloaded: false, active: false, downloading: false },
      { id: "small", label: "Small", desc: "輕量、舊機友善", size_mb: 465, recommended: false, available: true, preview: false, downloaded: false, active: false, downloading: false },
    ],
    builtin: [
      { id: "qwen3-4b-instruct-2507", label: "Qwen3 4B Instruct", desc: "中英混排最穩，繁中品質佳", size_mb: 2382, recommended: true, available: true, preview: false, downloaded: false, active: false, downloading: false },
    ],
    contextAudit: scenario === "context-audit" ? { app_id: "com.google.Chrome", app_name: "Google Chrome", surface: "neutral", text: "App: Google Chrome\nVisible: " + "Inbox · 3 unread | 專案週報草稿：本週完成首頁改版、歷史紀錄精簡與字典頁設計。下週目標是設定彈出視窗與實機驗收。 | ".repeat(8), fields: { app: "Google Chrome", window: "", around_cursor: "", selected: "", visible: "Inbox · 3 unread | 專案週報草稿：本週完成首頁改版、歷史紀錄精簡與字典頁設計。下週目標是設定彈出視窗與實機驗收。 | ".repeat(8) } } : null,
    pendingResult: null,
    audioRecovery: scenario === "recovery-empty" ? { id: 1, seconds_left: 100, running: false } : null,
    history: [],
    recordings: { entries: [], retention_days: 7, history_enabled: true, provider: "elevenlabs", running_id: null },
    dictionary: [{ from: "說太普", to: "ShuoType" }],
  };

  const modelById = (id) => state.models.find((model) => model.id === id);
  if (scenario === "recovery-empty") state.pendingResult = {raw:"先前保留文字", text:"先前保留文字", reason:"paste_failed"};
  const recommendModel = (id) => {
    state.models.forEach((model) => { model.recommended = model.id === id; });
    state.hardware.recommended_stt = id;
  };

  if (scenario === "new-16gb-apple") {
    Object.assign(state.status, {
      model_id: "large-v3-turbo", model_label: "Large v3 Turbo", model_present: true,
      accessibility: true, hotkey_active: true,
      mic_test_passed_this_launch: true,
    });
    modelById("large-v3-turbo").downloaded = true;
    recommendModel("large-v3");
    state.appleStatus = 0;
    state.llm.apple_status = 0;
    Object.assign(state.hardware, {
      memory_gb: 16, tier: "balanced", low_memory_mode: false, keep_models_warm: true,
      recommended_stt: "large-v3", recommended_llm_provider: "apple",
      reason: "16 GB Apple Silicon：語音模型採 balanced 配置，文字整理交由 macOS 端上模型",
    });
  }

  if (scenario === "codex-ready" || scenario === "codex-connected" || scenario === "codex-timeout") {
    Object.assign(state.status, {
      model_present: true, accessibility: true, hotkey_active: true, setup_completed: true,
      successful_pastes_this_launch: 3, mic_test_passed_this_launch: true,
      polish_mode: "correct", effective_mode: scenario === "codex-connected" ? "correct" : "raw",
      llm_provider: "codex", local_only: scenario !== "codex-connected",
      execution_location: "cloud",
      blocked_reason: scenario === "codex-connected" ? null : "codex_consent_required",
    });
    Object.assign(state.llm, {
      provider: "codex", polish_mode: "correct",
      effective_mode: scenario === "codex-connected" ? "correct" : "raw",
      local_only: scenario !== "codex-connected",
      correct_consent_valid: scenario === "codex-connected",
      cloud_consent_valid: scenario === "codex-connected",
      execution_location: "cloud", endpoint_origin: null,
      destination_label: "OpenAI Codex",
      codex_consent_valid: scenario === "codex-connected",
      codex_context_consent_valid: false,
      codex_share_context_terms: false,
      codex_correction_preferences: scenario === "codex-connected" ? "Claude\nFlutter\nWhisper" : "",
      blocked_reason: scenario === "codex-connected" ? null : "codex_consent_required",
    });
    modelById("large-v3-turbo").downloaded = true;
  }

  if (
    scenario === "learning" || scenario === "learning-error" || scenario === "dictation-processing" ||
    scenario === "dictation-recovery" ||
    scenario === "dictation-recovery-long"
  ) {
    Object.assign(state.status, {
      model_present: true,
      accessibility: true,
      hotkey_active: true,
      setup_completed: true,
      successful_pastes_this_launch: 3,
      mic_test_passed_this_launch: true,
    });
    modelById("large-v3-turbo").downloaded = true;
  }

  if (scenario === "ui-feedback" || scenario === "accuracy-upgrade" || scenario === "accuracy-no-downgrade" || scenario === "ready-organize" || scenario === "design-review" || scenario === "readme-home" || scenario === "job1" || scenario === "history-errors" || scenario === "context-audit" || scenario === "history-off-pending") {
    Object.assign(state.status, {
      model_present: true, accessibility: true, hotkey_active: true, setup_completed: true,
      successful_pastes_this_launch: 3, mic_test_passed_this_launch: true,
      polish_mode: "organize", effective_mode: "organize", llm_provider: "builtin",
      execution_location: "on_device", blocked_reason: null,
    });
    Object.assign(state.llm, {
      provider: "builtin", model: "qwen3-4b-instruct-2507", polish_mode: "organize",
      effective_mode: "organize", execution_location: "on_device", blocked_reason: null,
      organize_consent_valid: true,
    });
    modelById("large-v3-turbo").downloaded = true;
    recommendModel("large-v3");
    Object.assign(state.hardware, {
      memory_gb: 16, tier: "balanced", low_memory_mode: false, keep_models_warm: true,
      recommended_stt: "large-v3",
      reason: "16 GB Apple Silicon：完整語音模型以辨識精準度為優先",
    });
    state.builtin[0].downloaded = true;
    state.builtin[0].active = true;
    state.contextAudit = {
      app_id: "com.tinyspeck.slackmacgap", app_name: "Slack", surface: "message",
      text: "App: Slack\nWindow: ShuoType product\nEditing(around cursor): 明天不上線，原因是測試尚未完成\nVisible: PyTorch | release candidate",
      fields: { app: "Slack", window: "ShuoType product", around_cursor: "明天不上線，原因是測試尚未完成", selected: "", visible: "PyTorch | release candidate" },
    };
    state.history = [
      { ts: "2026-07-12T09:42:00+08:00", duration_s: 8.4, raw: "先說結論明天不上線原因是測試尚未完成", text: "原因是測試尚未完成。先說結論，明天不上線。", status: "pasted", timings: { release_to_paste_ms: 3260, stt_ms: 680, polish_ms: 2200, focus_guard_ms: 18, inject_ms: 360 }, polish: { mode: "organize", provider: "builtin", changed: true, outcome: "changed" } },
      { ts: "2026-07-12T09:35:00+08:00", duration_s: 3.1, raw: "用 PyTorch 跑 training", text: "用 PyTorch 跑 training。", status: "pasted", timings: { release_to_paste_ms: 2080, stt_ms: 710, polish_ms: 900, focus_guard_ms: 16, inject_ms: 358 }, polish: { mode: "clean", provider: "builtin", changed: true, outcome: "changed" } },
    ];
  }

  // README 截圖用：合成統計＋新安裝預設鍵 fn、文字整理關閉（全部在本機）。
  if (scenario === "readme-home") {
    state.status.hotkey = "Fn";
    Object.assign(state.status, { polish_mode: "raw", effective_mode: "raw", llm_provider: "off" });
    Object.assign(state.llm, { provider: "off", model: "", polish_mode: "raw", effective_mode: "raw" });
  }

  if (scenario === "job1") {
    state.history.push({ ts: "2026-10-04T10:00:00+08:00", duration_s: 7.2,
      raw: "禮拜三喔不是禮拜四用 Cloude 整理", text: "禮拜四用 Claude 整理。", status: "pasted",
      delivery_id: 7, reverted_to_raw: true, post_edit: {inserted_chars:16,changed_chars:2},
      polish: { mode:"natural", provider:"apple", changed:true, outcome:"changed" } });
  }

  // 模擬先前版本已下載、後來因驗收不足而暫停開放的預覽模型。
  if (scenario === "accuracy-upgrade") {
    modelById("qwen3-asr-0.6b-q8_0").downloaded = true;
  }

  if (scenario === "accuracy-no-downgrade") {
    recommendModel("large-v3-turbo-q5_0");
    Object.assign(state.hardware, {
      architecture: "x86_64", memory_gb: 16, tier: "compact", low_memory_mode: true,
      keep_models_warm: false, recommended_stt: "large-v3-turbo-q5_0",
      reason: "16 GB Intel：使用省記憶體語音模型",
    });
  }

  if (scenario === "history-errors") {
    state.history.push(
      { ts: "2026-07-12T09:30:00+08:00", duration_s: 0.2, raw: "", text: "", status: "too_short" },
      { ts: "2026-07-12T09:28:00+08:00", duration_s: 2.0, raw: "", text: "", status: "silent" },
      { ts: "2026-07-12T09:25:00+08:00", duration_s: 3.4, raw: "", text: "", status: "stt_failed" },
      { ts: "2026-07-12T09:20:00+08:00", duration_s: 4.0, raw: "切換後的結果", text: "切換後的結果", status: "focus_changed", polish: { mode: "clean", provider: "builtin", changed: false, outcome: "unchanged" } },
    );
  }

  if (scenario === "history-off-pending") {
    state.status.history_enabled = false;
    state.pendingResult = {
      raw: "切換視窗後的結果",
      text: "切換視窗後的結果。",
      reason: "focus_changed",
    };
  }

  // update-available／update-install／update-install-fail：已完成設定的首頁，上方出現新版提示。
  if (scenario === "home-long" || scenario.startsWith("stats-") || scenario.startsWith("update-")) {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: true });
    modelById("large-v3-turbo").downloaded = true;
    state.history = [{ ts: "2026-10-02T08:00:00+08:00", status: "pasted", duration_s: 90, text: "明天下午三點開會，先確認設計，再討論使用者回饋。需要保留的重點包括資料去向、聽寫結果與復原方式。".repeat(6) }];
  }

  if (scenario === "stats-empty") state.history = [];

  state.speech = { provider: "local", model: "scribe_v2", has_key: false, consented: false, use_keyterms: false, no_verbatim: true };
  // 語音辨識服務清單（設定 → 辨識與 AI 整理）。情境 stt-services：ElevenLabs 使用中、Gemini 已加入但缺金鑰與同意。
  const STT_MODELS = {
    elevenlabs: [{ id: "scribe_v2", label: "Scribe v2", description: "一般語音辨識", recommended: true, free_quota: null, median_ms: 6800, samples: 12 }],
    gemini: [
      { id: "gemini-3.5-flash-lite", label: "Gemini 3.5 Flash-Lite", description: "最快，適合日常聽寫", recommended: true, free_quota: { level: "免費層不收費，次數上限登入 Google AI Studio 查看", source: "Gemini 官方定價與速率限制頁（2026-12-06）", warn: false }, median_ms: 2600, samples: 4 },
      { id: "gemini-3.8-flash", label: "Gemini 3.8 Flash", description: "較新、可能較準，但較慢", recommended: false, free_quota: { level: "免費層不收費，次數上限登入 Google AI Studio 查看", source: "Gemini 官方定價與速率限制頁（2026-12-06）", warn: false }, median_ms: null, samples: 0 },
    ],
    groq: [
      { id: "whisper-large-v3", label: "Whisper Large v3", description: "準確度優先", recommended: true, free_quota: { level: "每分鐘 20 次、每天 2,000 次，每天最多 8 小時音訊", source: "Groq 官方 Rate Limits 頁 Free Plan 表格（2026-12-06）", warn: false }, median_ms: null, samples: 0 },
      { id: "whisper-large-v3-turbo", label: "Whisper Large v3 Turbo", description: "較快、較便宜", recommended: false, free_quota: { level: "每分鐘 20 次、每天 2,000 次，每天最多 8 小時音訊", source: "Groq 官方 Rate Limits 頁 Free Plan 表格（2026-12-06）", warn: false }, median_ms: null, samples: 0 },
    ],
    deepgram: [{ id: "nova-3", label: "Nova-3", description: "中文＋英文多語模式，中英混說與只說英文都能辨識；標點較少", recommended: true, free_quota: { level: "註冊贈送 US$200（一次性，不會過期）", source: "Deepgram 官方定價頁（2026-12-06）", warn: false }, median_ms: null, samples: 0 }],
    openai: [
      { id: "gpt-transcribe", label: "GPT Transcribe", description: "官方推薦，支援中英混說", recommended: true, free_quota: null, median_ms: null, samples: 0 },
      { id: "gpt-4o-mini-transcribe", label: "GPT-4o mini Transcribe", description: "較便宜", recommended: false, free_quota: null, median_ms: null, samples: 0 },
    ],
    mistral: [{ id: "voxtral-mini-transcribe-latest", label: "Voxtral Mini Transcribe 3", description: "一般語音辨識", recommended: true, free_quota: null, median_ms: null, samples: 0 }],
  };
  const STT_META = {
    elevenlabs: { name: "ElevenLabs", host: "api.elevenlabs.io" },
    gemini: { name: "Google Gemini", host: "generativelanguage.googleapis.com" },
    groq: { name: "Groq", host: "api.groq.com" },
    deepgram: { name: "Deepgram", host: "api.deepgram.com" },
    openai: { name: "OpenAI", host: "api.openai.com" },
    mistral: { name: "Mistral", host: "api.mistral.ai" },
  };
  state.stt = { keys: {}, consent: {}, list: [], noVerbatim: true, keyterms: {}, models: {}, health: {}, quota: {}, failoverAck: true };
  // 「加入雲端服務」面板：與 src-tauri/src/stt/guide.rs 同一份內容（只給 QA 預覽用）。
  const row = (label, value, warn = false) => ({ label, value, warn });
  const STT_GUIDE = [
    { id: "gemini", name: "Google Gemini", free: true, summary: "每天有次數上限，數字要登入 AI Studio 查看", shared: "同一把金鑰也能用在 AI 整理、翻譯、改寫",
      rows: [row("免費額度", "免費層不收費；次數上限官方沒列數字，要登入 Google AI Studio 才看得到；每天台灣下午 4 點重置（美國夏令時間是 3 點）"), row("信用卡", "免費層不用綁付款方式；升級付費層才要"), row("資料用途", "免費層的內容可能拿來改進 Google 產品，也可能由人工審閱；綁定付款的專案不會", true), row("中文", "官方頁面沒寫明；ShuoType 實測中文、中英混說可用")],
      sources: ["Gemini API 定價", "使用條款", "速率限制"] },
    { id: "groq", name: "Groq", free: true, summary: "每天最多 8 小時音訊、2,000 次", shared: null,
      rows: [row("免費額度", "Whisper 每分鐘 20 次、每天 2,000 次；音訊每小時最多 2 小時、每天最多 8 小時"), row("信用卡", "免費方案官方頁面沒寫明；升級 Developer 方案才要綁付款方式"), row("資料用途", "預設不保留內容；排除故障或調查濫用時最多保存 30 天"), row("中文", "官方寫支援多語，沒點名中文；ShuoType 實測可用")],
      sources: ["Rate limits", "資料保存"] },
    { id: "deepgram", name: "Deepgram", free: true, summary: "註冊送 US$200，不會過期、不用信用卡", shared: null,
      rows: [row("免費額度", "一次性 US$200，不會過期；用完後多語模式每分鐘 US$0.0052"), row("信用卡", "不需要"), row("資料用途", "預設會用於模型改進；ShuoType 每次送出都已要求不參加"), row("中文", "多語模式含中文（輸出簡體，ShuoType 轉成繁體）")],
      sources: ["Deepgram 定價", "語言支援"] },
    { id: "elevenlabs", name: "ElevenLabs", free: true, summary: "每月 4.5 小時，限非商業用途", shared: null,
      rows: [row("免費額度", "每月 4.5 小時批次辨識；免費方案不含商業授權"), row("信用卡", "官方頁面沒寫明，註冊時以 ElevenLabs 顯示為準"), row("資料用途", "可在 ElevenLabs 帳號設定關閉「資料用於訓練」"), row("中文", "支援中文，官方列在 90 多種語言裡")],
      sources: ["API 定價"] },
    { id: "openai", name: "OpenAI", free: false, summary: "每分鐘約 US$0.0045 · ShuoType 尚未實測", shared: null,
      rows: [row("免費額度", "沒有；GPT Transcribe 每分鐘約 US$0.0045"), row("信用卡", "要；新帳號要先加付款方式並預付儲值，最少 US$5"), row("資料用途", "API 預設不拿去訓練，聽寫文字不保留"), row("中文", "官方寫支援多語與中英混說，沒列語言清單")],
      sources: ["API 定價", "資料使用", "預付儲值"] },
    { id: "mistral", name: "Mistral", free: false, summary: "要先儲值才能用 API · ShuoType 尚未實測", shared: null,
      rows: [row("免費額度", "沒有；免費模式的金鑰不能用 API，要先開預付儲值或改用含 API 的方案"), row("信用卡", "要先付款：開預付儲值，或訂閱含 API 的方案"), row("資料用途", "免費模式可能拿來訓練，可以在 Mistral 後台關閉", true), row("中文", "Voxtral 支援中文；繁體與中英混說官方頁面沒寫明")],
      sources: ["方案與限制"] },
  ];
  // provider-guide：設定頁，Gemini 已加入（面板顯示「已加入」）；provider-guide-stale：查證日期超過 90 天。
  if (scenario === "provider-guide" || scenario === "provider-guide-stale") {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: true, mic_test_passed_this_launch: true });
    state.stt.keys.gemini = true; state.stt.consent.gemini = true;
    state.stt.list = [{ id: "gemini", enabled: true }];
  }
  // README 示範影片：一次走完首頁、辨識服務、歷史紀錄、字典。全部合成。
  if (scenario === "readme-tour") {
    Object.assign(state.status, { hotkey: "Fn", mic_test_passed_this_launch: true, successful_pastes_this_launch: 3 });
    for (const id of ["groq", "gemini"]) { state.stt.keys[id] = true; state.stt.consent[id] = true; }
    state.stt.list = [{ id: "groq", enabled: true }, { id: "gemini", enabled: true }];
  }
  if (scenario === "stt-services" || scenario === "stt-failover") {
    state.stt.keys.elevenlabs = true; state.stt.consent.elevenlabs = true;
    state.stt.keys.gemini = true; state.stt.consent.gemini = true;
    state.stt.list = [{ id: "gemini", enabled: true }, { id: "elevenlabs", enabled: true }];
  }
  if (scenario === "ui-feedback") {
    // 2026-11-28 實機回饋：指定的麥克風沒接上；四家雲端依序換手，最後退本機。
    Object.assign(state.status, { input_device: "Wireless Mic Rx", stt_fallbacks: ["Google Gemini", "Groq", "Deepgram", "本機"], stt_cloud_allowed: ["ElevenLabs", "Google Gemini", "Groq", "Deepgram"] });
    Object.assign(state.speech, { provider: "elevenlabs", has_key: true, consented: true });
    for (const id of ["elevenlabs", "gemini", "groq", "deepgram"]) { state.stt.keys[id] = true; state.stt.consent[id] = true; }
    state.stt.list = [{ id: "elevenlabs", enabled: true }, { id: "gemini", enabled: true }, { id: "groq", enabled: true }, { id: "deepgram", enabled: true }];
  }
  // 麥克風（設定 → 一般）。三種狀態：mic-ranking＝排第一的 DJI 未連接、改用自動選到的 USB；
  // mic-ranking-auto＝自動排第一；mic-ranking-device＝指定的 Rode 已接上。按「更改…」看選擇視窗與編輯順序。
  const qaMicrophones = (ranking) => {
    const devices = [
      { name: "MacBook Pro Microphone", kind: "built_in", ambiguous: false },
      { name: "AirPods Pro", kind: "bluetooth", ambiguous: false },
      { name: "Rode NT-USB", kind: "usb", ambiguous: false },
      { name: "Microsoft Teams Audio", kind: "virtual", ambiguous: false },
      { name: "聚合裝置", kind: "aggregate", ambiguous: false },
    ];
    const tier = { usb: 0, built_in: 1, bluetooth: 2 };
    for (const item of ranking) {
      if (item === "auto") {
        const pick = devices.filter((d) => d.kind in tier).sort((a, b) => tier[a.kind] - tier[b.kind] || a.name.localeCompare(b.name))[0];
        if (pick) return { ranking, devices, current_item: "auto", current_device: pick.name };
      } else if (devices.some((d) => d.name === item)) return { ranking, devices, current_item: item, current_device: item };
    }
    return { ranking, devices, current_item: null, current_device: null };
  };
  const micScenario = scenario === "mic-ranking" || scenario.startsWith("mic-ranking-");
  state.status.microphones = qaMicrophones(
    scenario === "mic-ranking" ? ["DJI Mic 2", "auto", "AirPods Pro"]
      : scenario === "mic-ranking-auto" ? ["auto", "DJI Mic 2"]
      : scenario === "mic-ranking-device" ? ["Rode NT-USB", "auto", "DJI Mic 2"]
      : ["auto"],
  );
  if (micScenario) Object.assign(state.status, { setup_completed: true, accessibility: true, hotkey_active: true, input_device: state.status.microphones.ranking.find((item) => item !== "auto") ?? null });
  if (scenario === "stt-services") {
    // 四家新服務：Groq／Deepgram 已就緒、OpenAI 缺授權、Mistral 額度用完。
    for (const id of ["groq", "deepgram", "mistral"]) { state.stt.keys[id] = true; state.stt.consent[id] = true; }
    state.stt.keys.openai = true;
    state.stt.list.push({ id: "groq", enabled: true }, { id: "deepgram", enabled: true }, { id: "openai", enabled: false }, { id: "mistral", enabled: true });
    // 逐次加倍後跨天的暫停；ElevenLabs、Deepgram 查得到剩餘額度（ElevenLabs 金鑰沒開查詢權限時顯示說明）。
    state.stt.health.mistral = { health: "quota_exhausted", health_until: new Date(Date.now() + 26 * 3600e3).toISOString(), health_retry: true, health_reason: null };
    state.stt.quota.elevenlabs = { quota: { remaining: 8120, limit: 10000, unit: "credits", resets_at: new Date(Date.now() + 6 * 86400e3).toISOString() }, quota_error: null };
    state.stt.quota.deepgram = { quota: { remaining: 186.42, limit: null, unit: "usd", resets_at: null }, quota_error: null };
  }
  if (scenario === "stt-failover") {
    // 升級後尚未確認換手；Gemini 額度用完，約 3 小時後恢復。
    Object.assign(state.status, { accessibility: true, hotkey_active: true, setup_completed: true, mic_test_passed_this_launch: true });
    state.stt.failoverAck = false;
    state.stt.health.gemini = { health: "quota_exhausted", health_until: new Date(Date.now() + 3 * 3600e3).toISOString(), health_retry: false, health_reason: null };
  }
  const sttReady = (id) => Boolean(state.stt.keys[id] && state.stt.consent[id]);
  const sttView = () => {
    const list = state.stt.list.map((e) => ({ id: e.id, enabled: e.enabled && sttReady(e.id) }));
    state.stt.list = list;
    // 與後端相同：未確認換手時只看第一家；第一個未暫停者為實際使用中。
    const candidates = list.filter((e) => e.enabled).slice(0, state.stt.failoverAck ? undefined : 1);
    const first = candidates.find((e) => !state.stt.health[e.id]);
    return {
      active: first ? first.id : "local", last_error: null, failover_ack: state.stt.failoverAck,
      guide: STT_GUIDE, guide_verified_on: scenario === "provider-guide-stale" ? "2026-01-15" : "2026-12-06",
      services: list.map((e) => Object.assign({}, STT_META[e.id], {
        models: STT_MODELS[e.id],
        selected_model: state.stt.models[e.id] || STT_MODELS[e.id].find((m) => m.recommended).id,
        model_label: (STT_MODELS[e.id].find((m) => m.id === (state.stt.models[e.id] || "")) || STT_MODELS[e.id].find((m) => m.recommended)).label,
        id: e.id, enabled: e.enabled, has_key: Boolean(state.stt.keys[e.id]), consented: Boolean(state.stt.consent[e.id]),
        shares_polish_key: e.id === "gemini" || e.id === "openai",
        no_verbatim: e.id === "elevenlabs" ? state.stt.noVerbatim : null, use_keyterms: e.id === "gemini" ? null : Boolean(state.stt.keyterms[e.id]),
      }, state.stt.health[e.id] || { health: null, health_until: null, health_retry: false, health_reason: null }, state.stt.quota[e.id] || { quota: null, quota_error: null })),
    };
  };
  const sttSetEnabled = (id, wasReady) => {
    state.stt.list = state.stt.list.map((e) => e.id !== id ? e : { id: e.id, enabled: !sttReady(id) ? false : (!wasReady ? true : e.enabled) });
  };
  state.vocabulary = ["FedAvg", "non-IID", "Federated Learning", "OpenAI"];
  if (scenario.startsWith("cloud-")) {
    Object.assign(state.status, { accessibility: true, hotkey_active: true, mic_test_passed_this_launch: true });
    if (scenario !== "cloud-new") {
      Object.assign(state.speech, { provider: "elevenlabs", has_key: true, consented: true, use_keyterms: true });
      Object.assign(state.status, { setup_completed: true });
    }
  }
  if (phaseA) {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: scenario !== "phase-a-setup", mic_test_passed_this_launch: true });
    modelById("large-v3-turbo").downloaded = true;
  }
  // 設定完成後才出問題：首頁與側欄只在這種時候顯示「還不能聽寫／需要設定」。
  if (scenario === "not-ready-accessibility" || scenario === "not-ready-mic") {
    Object.assign(state.status, { model_present: true, accessibility: scenario !== "not-ready-accessibility", hotkey_active: scenario !== "not-ready-accessibility", setup_completed: true, mic_test_passed_this_launch: true });
    if (scenario === "not-ready-mic") Object.assign(state.status, { default_input: null, input_devices: [] });
    modelById("large-v3-turbo").downloaded = true;
  }
  // 設定檔讀不到：後端以預設值執行（setup_completed 為預設 false、歷史與畫面詞彙關閉）。
  if (scenario === "home-config-error") {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: false, config_error: true, history_enabled: false, context_enabled: false, mic_test_passed_this_launch: true });
    modelById("large-v3-turbo").downloaded = true;
  }

  // Phase B fixtures are entirely synthetic and never access ~/.shuotype.
  if (scenario.startsWith("phase-b-") || scenario === "readme-dict" || scenario === "readme-history" || scenario === "readme-tour") {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: true, history_retention: "7d" });
    modelById("large-v3-turbo").downloaded = true;
    state.vocabulary = ["Federated Learning", "OpenSlide", "ShuoType", "Micro:bit", "MIDOG++", "很長的合成詞條用來檢查單行省略不擠壓操作按鈕"];
    state.dictionary = [{ from: "說太普", to: "ShuoType" }, { from: "派火炬", to: "PyTorch" }];
    state.learning = { enabled: true, terms: [
      { from: "Cloude", term: "Claude", observations: 2, active: true, dismissed: false },
      { from: "Towery", term: "Tauri", observations: 1, active: false, dismissed: false },
      { from: "code x", term: "Codex", observations: 2, active: true, dismissed: false },
      { from: "忽略", term: "Hidden synthetic term", observations: 1, active: false, dismissed: true },
    ] };
    state.history = [
      { ts: "2026-10-04T09:30:00+08:00", duration_s: 3, raw: "明天下午三點開會", text: "明天下午三點開會。", status: "pasted", data_receipt: [], polish: { mode: "clean", provider: "apple", changed: true, outcome: "changed" } },
      { ts: "2026-10-05T13:17:00+08:00", duration_s: 24, raw: "這是合成測試文字，檢查長篇聽寫自動換行。", text: "這是合成測試文字，檢查長篇聽寫自動換行。包含會議重點、研究工具名稱與下一步工作；每一個字都應完整顯示，沒有截斷，也能直接選取與複製。下一次測試要保留日期與否定詞，並確認跨日分組與鍵盤操作。", status: "pasted", data_receipt: [], timings: { stt_ms: 850, release_to_paste_ms: 1220, audio_input_rms: 0.014 }, polish: { mode: "raw", outcome: "raw" } },
      { ts: "2026-10-05T14:10:00+08:00", duration_s: 5, raw: "明天上午見。", text: "See you tomorrow morning.", status: "pasted", mode: "translate", target_language: "en", data_receipt: [{ service: "Synthetic ASR", host: "fixture.invalid", fields: ["audio"], audio_ms: 5000, keyterms: 0 }] },
      { ts: "2026-10-06T09:15:00+08:00", duration_s: 4, raw: "請改成條列", text: "一、完成測試。\n二、檢查畫面。", status: "pasted", mode: "rewrite", data_receipt: [], timings: { stt_ms: 900, polish_ms: 600 } },
      { ts: "2026-10-06T09:20:00+08:00", duration_s: 2, raw: "", text: "", status: "empty_transcript", recording_id: "qa-phase-b-failed", data_receipt: [] },
      { ts: "2026-10-06T09:25:00+08:00", duration_s: 1, raw: "", text: "", status: "cancelled", data_receipt: [] },
    ];
    state.recordings = { entries: [{ id: "qa-phase-b-failed", created_at: 1791249600, duration_s: 2, status: "empty_transcript" }], history_enabled: true, provider: "elevenlabs", running_id: null };
    if (scenario === "readme-dict" || scenario === "readme-tour") {
      state.vocabulary = ["Federated Learning", "FedAvg", "non-IID", "OpenSlide", "Tauri", "OpenCC", "MIDOG++", "Micro:bit"];
      state.learning.terms = state.learning.terms.filter((term) => term.term !== "Tauri");
    }
    // README／示範影片用：像日常會說的句子，含一筆雲端辨識＋AI 整理的資料收據、一筆換手、一筆翻譯。全部合成。
    if (scenario === "readme-history" || scenario === "readme-tour") {
      const receiptGroq = { service: "Groq", host: "api.groq.com", fields: ["audio"], audio_ms: 6200, keyterms: 0 };
      const receiptGemini = { service: "Gemini", host: "generativelanguage.googleapis.com", fields: ["transcript", "app_category"], chars: 58, keyterms: 0 };
      state.history = [
        { ts: "2026-10-06T08:52:00+08:00", duration_s: 3.2, raw: "這週五前把 FedAvg 的實驗跑完", text: "這週五前把 FedAvg 的實驗跑完。", status: "pasted", data_receipt: [], timings: { stt_provider: "local", stt_ms: 640, release_to_paste_ms: 820 }, polish: { mode: "raw", outcome: "raw" } },
        { ts: "2026-10-06T09:41:00+08:00", duration_s: 6.2, raw: "呃我們先不要合併那個 PR 因為 CI 還沒過然後 review 的部分我下午再看", text: "我們先不要合併那個 PR，因為 CI 還沒過。Review 的部分我下午再看。", status: "pasted", data_receipt: [receiptGroq, receiptGemini], timings: { stt_provider: "groq", stt_ms: 710, polish_ms: 980, release_to_paste_ms: 1890 }, polish: { mode: "intent", provider: "custom", changed: true, outcome: "changed" } },
        { ts: "2026-10-06T10:15:00+08:00", duration_s: 4.1, raw: "明天下午三點開會", text: "Let's meet at 3 p.m. tomorrow.", status: "pasted", mode: "translate", target_language: "en", data_receipt: [{ service: "Groq", host: "api.groq.com", fields: ["audio"], audio_ms: 4100, keyterms: 0 }, { service: "Gemini", host: "generativelanguage.googleapis.com", fields: ["transcript"], chars: 8, keyterms: 0 }], timings: { stt_provider: "groq", stt_ms: 690, polish_ms: 760 } },
        { ts: "2026-10-06T11:03:00+08:00", duration_s: 5.4, raw: "non-IID 的資料切法要在論文裡寫清楚", text: "non-IID 的資料切法要在論文裡寫清楚。", status: "pasted", data_receipt: [{ service: "Deepgram", host: "api.deepgram.com", fields: ["audio"], audio_ms: 5400, keyterms: 2 }], timings: { stt_provider: "deepgram", stt_switched_from: "groq", notices: ["stt_switched"], stt_ms: 1320, release_to_paste_ms: 1510 }, polish: { mode: "raw", outcome: "raw" } },
      ];
      state.recordings.entries = [];
      state.status.history_retention = "forever";
    }
    if (scenario === "phase-b-empty") { state.history = []; state.vocabulary = []; state.dictionary = []; state.learning = { enabled: false, terms: [] }; state.recordings.entries = []; }
    // 歷史頁：有文字也有錄音的列（⋯ 選單裡有重新辨識、刪除錄音）。
    if (scenario === "phase-b-history-audio") {
      state.history[1].recording_id = "qa-phase-b-audio";
      state.recordings.entries.push({ id: "qa-phase-b-audio", created_at: 1791177420, duration_s: 24, status: "pasted" });
    }
  }

  function emit(event, payload) {
    for (const id of listeners.get(event) || []) {
      callbacks.get(id)?.({ event, id: 0, payload });
    }
  }

  function syncLlm() {
    Object.assign(state.status, {
      polish_mode: state.llm.polish_mode,
      effective_mode: state.llm.effective_mode,
      llm_provider: state.llm.provider,
      local_only: state.llm.local_only,
      execution_location: state.llm.execution_location,
      endpoint_origin: state.llm.endpoint_origin,
      blocked_reason: state.llm.blocked_reason,
    });
  }

  if (scenario.startsWith("recordings")) {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: true, mic_test_passed_this_launch: true });
    Object.assign(state.speech, { provider: "elevenlabs", has_key: true, consented: true });
    state.recordings.entries = [
      { id: "11111111111111111111111111111111", created_at: 1791080400, duration_s: 12.4, status: "stt_failed" },
      { id: "22222222222222222222222222222222", created_at: 1791076800, duration_s: 3.1, status: "empty_transcript" },
      { id: "33333333333333333333333333333333", created_at: 1791073200, duration_s: 20.8, status: "pasted" },
    ];
    state.history = [{ ts: "2026-10-04T10:00:00+08:00", duration_s: 12.4, status: "stt_failed", raw: "", text: "", recording_id: state.recordings.entries[0].id }];
  }

  if (scenario.startsWith("settings-modal-")) {
    Object.assign(state.status, { model_present: true, accessibility: true, hotkey_active: true, setup_completed: true, stt_provider: "local", history_retention: "forever" });
    Object.assign(state.llm, { provider: "custom", model: "gemini-3.5-flash-lite", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", execution_location: "cloud", endpoint_origin: "https://generativelanguage.googleapis.com", intent_consent_valid: false });
    state.contextAudit = { app_name: "QA Preview", surface: "neutral", text: "App: QA Preview\nVisible: 這是模擬上下文，只在 fixture 記憶體。 | 日期 2026-10-05、否定與數字保持可閱讀。", fields: { app: "QA Preview", window: "", around_cursor: "", selected: "", visible: "這是模擬上下文，只在 fixture 記憶體。 | 日期 2026-10-05、否定與數字保持可閱讀。" } };
  }

  // Settings simplification fixtures use synthetic keys and in-memory consent only.
  if (scenario.startsWith("ai-settings-")) {
    Object.assign(state.status, { accessibility: true, hotkey_active: true, setup_completed: true, model_present: false });
    Object.assign(state.speech, { provider: "elevenlabs", has_key: true, consented: true });
    if (scenario === "ai-settings-unset") Object.assign(state.speech, { has_key: false, consented: false });
    if (scenario === "ai-settings-local") {
      Object.assign(state.speech, { provider: "local", has_key: false, consented: false });
    } else if (scenario !== "ai-settings-unset") {
      Object.assign(state.llm, { provider: "custom", model: "gemini-3.5-flash-lite", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", polish_mode: "intent", intent_consent_valid: true, execution_location: "cloud", endpoint_origin: "https://generativelanguage.googleapis.com", blocked_reason: "local_only" });
      if (["ai-settings-enabled", "ai-settings-advanced"].includes(scenario)) {
        Object.assign(state.llm, { has_key: true, local_only: false, cloud_consent_valid: true, effective_mode: "intent", blocked_reason: null });
      }
    }
    syncLlm();
  }

  async function invoke(command, args = {}) {
    if (command === "plugin:event|listen") {
      const id = args.handler;
      if (!listeners.has(args.event)) listeners.set(args.event, new Set());
      listeners.get(args.event).add(id);
      if (args.event === "navigate-page" && micScenario) setTimeout(() => emit("navigate-page", "settings"), 100);
      if (args.event === "navigate-page" && scenario.startsWith("settings-modal-")) {
        const destination = { general: "settings", ai: "polish", privacy: "privacy", about: "about" }[scenario.slice("settings-modal-".length)];
        if (destination) setTimeout(() => emit("navigate-page", destination), 100);
      }
      return nextEvent++;
    }
    if (command === "plugin:event|unlisten") return null;
    if (command.startsWith("plugin:window|")) return null;
    switch (command) {
      case "get_status": return { ...structuredClone(state.status), stt_provider: state.speech.provider, stt_label: state.speech.provider === "elevenlabs" ? "ElevenLabs · Scribe v2" : "本機 · " + state.status.model_label, stt_ready: state.speech.provider === "elevenlabs" ? state.speech.has_key && state.speech.consented : state.status.model_present };
      case "get_audio_recovery": return structuredClone(state.audioRecovery);
      case "get_recordings": return structuredClone(state.recordings);
      case "delete_recording": state.recordings.entries = state.recordings.entries.filter((entry) => entry.id !== args.id); return null;
      case "cancel_recording_retry": state.recordings.running_id = null; return null;
      case "retry_recording":
        if (scenario === "recordings-error") throw new Error("網路中斷，錄音仍保留");
        state.history.push({ ts: new Date().toISOString(), duration_s: 12.4, status: "recovered", raw: "明天下午三點開會。", text: "明天下午三點開會。", recording_id: args.id });
        return "明天下午三點開會。";
      case "discard_audio_recovery": state.audioRecovery = null; return null;
      case "retry_audio_recovery": state.audioRecovery = null; state.pendingResult = {raw:"重試已完成",text:"重試已完成。",reason:"manual_retry"}; return null;
      case "open_dictation_practice": return null;
      case "get_stt_services": return sttView();
      case "refresh_stt_quota": return sttView();
      case "update_stt_services": {
        const kept = args.services.map((e) => e.id);
        state.stt.list.forEach((e) => { if (!kept.includes(e.id)) state.stt.consent[e.id] = false; });
        state.stt.list = args.services.map((e) => ({ id: e.id, enabled: e.enabled }));
        return sttView();
      }
      case "ack_stt_failover": state.stt.failoverAck = true; return null;
      case "set_stt_service_key": { delete state.stt.health[args.id]; const was = sttReady(args.id); state.stt.keys[args.id] = Boolean(args.key.trim()); sttSetEnabled(args.id, was); return sttView(); }
      case "set_stt_service_consent": { const was = sttReady(args.id); state.stt.consent[args.id] = args.consented; sttSetEnabled(args.id, was); return sttView(); }
      case "set_stt_service_option":
        if (args.option === "no_verbatim") state.stt.noVerbatim = args.value; else state.stt.keyterms[args.id] = args.value;
        return sttView();
      case "set_stt_service_model": state.stt.models[args.id] = args.model; return sttView();
      case "check_stt_service": return "預覽情境：連線檢查成功，未呼叫真實 API。";
      case "open_stt_key_page": return null;
      case "open_stt_guide_source": return null;
      case "get_vocabulary": return [...state.vocabulary];
      case "set_typing_hint_enabled": state.status.typing_hint_enabled = args.enabled; return null;
      case "set_typing_speed_cpm": state.status.typing_speed_cpm = args.value; return null;
      case "set_action_hotkey": state.status[args.action] = args.combo; return null;
      case "get_edit_learning": return structuredClone(state.learning);
      case "set_edit_learning":
        if (scenario === "learning-error") throw new Error("fixture save failure");
        state.learning.enabled = args.enabled; return structuredClone(state.learning);
      case "manage_learned_term":
        if (scenario === "learning-error") throw new Error("fixture save failure");
        if (args.action === "clear") state.learning.terms = [];
        else { const term = state.learning.terms.find(t => t.term === args.term); if (term) { term.active = args.action === "accept"; term.dismissed = args.action === "dismiss"; } }
        return structuredClone(state.learning);
      case "set_vocabulary": state.vocabulary = args.terms; return null;
      case "get_hardware_profile": return structuredClone(state.hardware);
      case "check_for_update": return scenario === "update-available" || scenario.startsWith("update-install") ? { current: "0.1.0", latest: "0.2.0", newer: true, skipped: false, enabled: true, can_install: scenario.startsWith("update-install"), error: null } : { current: "0.1.0", latest: null, newer: false, skipped: false, enabled: true, error: null };
      case "install_update": {
        // 進度照後端的事件格式送；?hold=<階段> 可以停在某個階段方便截圖。
        const total = 10936849;
        const hold = new URLSearchParams(location.search).get("hold");
        const steps = [{ phase: "checking" }, ...[0, 0.19, 0.42, 0.67, 0.93, 1].map((part) => ({ phase: "downloading", downloaded: Math.round(total * part), total })), { phase: "installing" }, { phase: "waiting" }, { phase: "restarting" }];
        for (const step of steps) {
          emit("update-install", step);
          if (hold && (step.phase === hold || (hold === "downloading-19" && step.downloaded === Math.round(total * 0.19)))) return new Promise(() => {});
          await new Promise((resolve) => setTimeout(resolve, 700));
          if (scenario === "update-install-fail" && step.phase === "downloading" && step.downloaded > total * 0.4) throw { code: "network", message: "連不上 GitHub，或下載中斷。請稍後再試，也可以到下載頁手動下載。" };
        }
        return new Promise(() => {});
      }
      case "get_report_info": return { os_version: "26.6.2", architecture: "aarch64", memory_gb: 16, log_tail: "2026-10-17T16:59:49Z  INFO shuotype_lib: ShuoType starting — STT model: large-v3\n2026-10-17T17:03:07Z  INFO shuotype_lib::typing_hint_monitor: typing hint suppressed (cooldown)（×12）" };
      case "list_models": return structuredClone(state.models);
      case "list_builtin_llms": return structuredClone(state.builtin);
      case "get_llm_config": return structuredClone(state.llm);
      case "get_codex_status":
        return {
          availability: "ready",
          version: "0.145.0",
          auth_mode: "chat_gpt",
          executable_path: "/opt/homebrew/bin/codex",
          error_code: null,
        };
      case "get_dictionary": return structuredClone(state.dictionary);
      case "get_context_audit": return structuredClone(state.contextAudit);
      case "get_recovery_notice": return scenario === "recovery-empty" ? {session:2,phase:"finished",outcome:"empty_transcript",recovery_available:false} : state.pendingResult ? { session: 1, phase: "finished", outcome: "paste_failed", recovery_available: true } : null;
      case "dismiss_recovery": return null;
      case "open_recovery_settings": emit("navigate-page", "speech"); return null;
      case "get_pending_result": return structuredClone(state.pendingResult);
      case "get_usage_stats": {
        if (scenario === "stats-error") throw new Error("Preview history unavailable");
        const populated = phaseA || scenario.startsWith("stats-") || scenario === "cloud-ready" || scenario === "design-review" || scenario === "readme-home" || scenario === "readme-tour" || scenario === "job1";
        const daily = [];
        if (populated && scenario !== "stats-empty" && scenario !== "phase-a-empty") {
          for (let offset = 180; offset >= 0; offset--) {
            if (offset % 7 === 3 || (offset > 2 && offset % 11 < 3)) continue;
            const date = new Date("2026-10-02T12:00:00Z");
            date.setUTCDate(date.getUTCDate() - offset);
            daily.push({ date: date.toISOString().slice(0, 10), count: (offset * 13 % 23) + 1 });
          }
        }
        return { total_dictations: daily.reduce((sum, day) => sum + day.count, 0), total_characters: daily.length ? 57728 : 0, total_duration_s: daily.length ? 25980 : 0, timed_characters: daily.length ? 57728 : 0, active_days: daily.length, current_streak: daily.length ? 3 : 0, longest_streak: daily.length ? 6 : 0, skipped_records: 0, missing_duration: 0, first_day: daily[0]?.date ?? null, daily, today: "2026-10-02" };
      }
      case "get_history":
        // 同後端：每筆都帶 id（歷史頁單筆刪除用）。
        state.history.forEach((entry, index) => { entry.id ??= "qa-history-" + index; });
        return structuredClone(state.history);
      case "delete_history_entry": {
        const deleted = state.history.find((entry) => entry.id === args.id);
        if (!deleted) throw new Error("找不到這筆紀錄，可能已經刪除或過期。");
        state.history = state.history.filter((entry) => entry !== deleted);
        if (deleted.recording_id && !state.history.some((entry) => entry.recording_id === deleted.recording_id)) {
          state.recordings.entries = state.recordings.entries.filter((entry) => entry.id !== deleted.recording_id);
        }
        return null;
      }
      case "history_entry_deletes_recording": {
        const target = state.history.find((entry) => entry.id === args.id);
        if (!target) throw new Error("找不到這筆紀錄，可能已經刪除或過期。");
        return Boolean(target.recording_id) && !state.history.some((entry) => entry !== target && entry.recording_id === target.recording_id);
      }
      case "list_provider_models": return [];
      case "retry_hotkey": state.status.accessibility = true; state.status.hotkey_active = true; return true;
      case "get_permission_diagnostics": return { app_path: "/Applications/ShuoType.app", bundle_id: "io.github.livejiaquan.shuotype", ad_hoc: true };
      case "reveal_current_app": return null;
      case "reset_accessibility": state.status.accessibility = false; return null;
      case "mic_test_start":
        micGeneration += 1;
        {
        const generation = micGeneration;
        state.status.mic_test_passed_this_launch = !micTimesOut;
        // 麥克風情境：模擬正在收音，讓選擇視窗的收音條有動。
        if (micScenario) { setTimeout(() => emit("mic-level", { active: true, level: 0.11, generation, passed: true, timed_out: false }), 30); return null; }
        setTimeout(
          () => emit("mic-level", {
            active: false,
            level: 0,
            generation,
            passed: !micTimesOut,
            timed_out: micTimesOut,
          }),
          30,
        );
        return null;
        }
      case "mic_test_stop":
        micGeneration += 1;
        emit("mic-level", { active: false, level: 0, generation: micGeneration, passed: state.status.mic_test_passed_this_launch, timed_out: false });
        return null;
      case "set_microphone_ranking":
        micGeneration += 1;
        state.status.microphones = qaMicrophones(args.ranking);
        state.status.mic_test_passed_this_launch = false;
        emit("mic-level", { active: false, level: 0, generation: micGeneration, passed: false, timed_out: false });
        return null;
      case "set_input_device":
        micGeneration += 1;
        state.status.input_device = args.name || null;
        {
          // 與後端相同：選一支＝排到第一；空字串＝「自動」排到第一。
          const item = args.name || "auto";
          state.status.microphones = qaMicrophones([item, ...state.status.microphones.ranking.filter((other) => other !== item)]);
        }
        state.status.mic_test_passed_this_launch = false;
        emit("mic-level", { active: false, level: 0, generation: micGeneration, passed: false, timed_out: false });
        return null;
      case "set_model":
        {
        const selected = state.models.find((model) => model.id === args.id);
        if (!selected?.available) throw new Error("此模型仍在驗證中，尚未開放使用");
        state.models.forEach((model) => { model.active = model.id === args.id; });
        state.status.model_id = args.id;
        state.status.model_label = selected?.label || args.id;
        state.status.model_present = selected?.downloaded || false;
        }
        return null;
      case "download_model": {
        if (activeDownload) throw new Error("已有模型正在下載");
        const model = state.models.find((item) => item.id === args.id);
        if (!model?.available) throw new Error("此模型仍在驗證中，尚未開放下載");
        const session = {
          kind: "stt",
          id: args.id,
          downloadedMb: 0,
          totalMb: model.size_mb,
        };
        activeDownload = session;
        model.downloading = true;
        setTimeout(() => {
          if (activeDownload !== session) return;
          session.downloadedMb = 128;
          emit("model-download", { model_id: args.id, downloaded_mb: session.downloadedMb, total_mb: model.size_mb, done: false, downloaded: false, activation_status: "none", error: null, cancelled: false });
        }, 80);
        setTimeout(() => {
          if (activeDownload !== session) return;
          model.downloading = false;
          if (failDownloads) {
            activeDownload = null;
            emit("model-download", { model_id: args.id, downloaded_mb: 128, total_mb: model.size_mb, done: false, downloaded: false, activation_status: "none", error: "網路連線中斷", cancelled: false });
            return;
          }
          model.downloaded = true;
          if (args.activate) {
            state.models.forEach((item) => { item.active = item.id === model.id; });
            state.status.model_id = model.id;
            state.status.model_label = model.label;
          }
          activeDownload = null;
          state.status.model_present = model.active;
          emit("model-download", { model_id: args.id, downloaded_mb: model.size_mb, total_mb: model.size_mb, done: true, downloaded: true, activation_status: "none", error: null, cancelled: false });
        }, downloadTerminalDelay);
        return null;
      }
      case "delete_model": {
        const model = state.models.find((item) => item.id === args.id);
        if (model?.active) throw new Error("使用中的模型不能刪除，先切換到其他模型");
        if (model) model.downloaded = false;
        return null;
      }
      case "set_llm_config":
        {
        const previousProvider = state.llm.provider;
        const previousOrigin = state.llm.endpoint_origin;
        if (args.provider === "custom" && new URL(args.baseUrl).origin !== previousOrigin) {
          state.llm.cloud_consent_valid = false;
          state.llm.rewrite_consent_valid = false;
        }
        Object.assign(state.llm, { provider: args.provider, model: args.model, base_url: args.baseUrl });
        if (["apple", "builtin"].includes(args.provider)) state.llm.execution_location = "on_device";
        else if (args.provider === "off") state.llm.execution_location = "none";
        else if (args.provider === "codex") {
          state.llm.execution_location = "cloud";
          state.llm.destination_label = "OpenAI Codex";
          if (previousProvider !== "codex") {
            state.llm.local_only = true;
            state.llm.codex_consent_valid = false;
            state.llm.cloud_consent_valid = false;
            state.llm.codex_share_context_terms = false;
          }
        }
        else if (args.provider === "custom") {
          const url = new URL(args.baseUrl || "https://invalid.example");
          const loopback = ["localhost", "127.0.0.1", "::1"].includes(url.hostname);
          state.llm.execution_location = loopback ? "local_service" : "cloud";
          state.llm.endpoint_origin = loopback ? null : url.origin;
        } else state.llm.execution_location = "local_service";
        state.llm.blocked_reason = args.provider === "codex" && !state.llm.codex_consent_valid
          ? "codex_consent_required"
          : args.provider === "builtin" && !state.builtin[0].downloaded
          ? "model_missing"
          : args.provider === "off"
            ? "provider_missing"
            : state.llm.execution_location === "cloud" && state.llm.local_only
              ? "local_only"
              : null;
        state.llm.effective_mode = state.llm.blocked_reason ? "raw" : state.llm.polish_mode;
        syncLlm();
        return structuredClone(state.llm);
        }
      case "set_llm_key": state.llm.has_key = Boolean(args.key); return null;
      case "set_rewrite_consent": state.llm.rewrite_consent_valid = Boolean(args.confirmed); return structuredClone(state.llm);
      case "set_intent_cursor_context": state.llm.intent_cursor_context = Boolean(args.enabled); return structuredClone(state.llm);
      case "set_polish_mode":
        if (args.mode === "intent" && !state.llm.intent_consent_valid && !args.confirmed) throw new Error("AI 整理需要明確同意");
        state.llm.intent_consent_valid ||= args.mode === "intent" && args.confirmed;
        if (args.mode === "natural" && !state.llm.natural_consent_valid && !args.confirmed) throw new Error("NATURAL 需要明確同意");
        state.llm.natural_consent_valid ||= args.mode === "natural" && args.confirmed;
        if (args.mode === "correct" && !state.llm.correct_consent_valid && !args.confirmed) {
          throw new Error("CORRECT 需要明確同意");
        }
        if (args.mode === "organize" && !state.llm.organize_consent_valid && !args.confirmed) {
          throw new Error("ORGANIZE 需要明確同意");
        }
        state.llm.polish_mode = args.mode;
        state.llm.effective_mode = args.mode === "raw" || state.llm.blocked_reason ? "raw" : args.mode;
        state.llm.organize_consent_valid ||= args.mode === "organize" && args.confirmed;
        state.llm.correct_consent_valid ||= args.mode === "correct" && args.confirmed;
        syncLlm();
        return structuredClone(state.llm);
      case "enable_codex_provider":
        Object.assign(state.llm, {
          provider: "codex", polish_mode: "correct", effective_mode: "correct",
          local_only: false, correct_consent_valid: true, cloud_consent_valid: true,
          execution_location: "cloud", endpoint_origin: null,
          destination_label: "OpenAI Codex", codex_consent_valid: true,
          codex_context_consent_valid: !!args.shareContextTerms,
          codex_share_context_terms: !!args.shareContextTerms,
          blocked_reason: null,
        });
        syncLlm();
        return structuredClone(state.llm);
      case "set_codex_correction_preferences":
        state.llm.codex_correction_preferences = args.correctionPreferences.trim();
        syncLlm();
        return structuredClone(state.llm);
      case "set_codex_context_terms_enabled":
        state.llm.codex_share_context_terms = !!args.enabled;
        state.llm.codex_context_consent_valid = !!args.enabled;
        syncLlm();
        return structuredClone(state.llm);
      case "test_codex_polish":
        if (cancelledCodexTestIds.delete(args.requestId)) {
          return { phase: "cancelled" };
        }
        if (codexTestTimesOut) {
          return { phase: "failed", reason: "timeout" };
        }
        return {
          phase: "success",
          input: "今天用 Clau-de 跑 training，版本是 2.7.1，不要升級到 3.0。",
          output: "今天用 Claude 跑 training，版本是 2.7.1，不要升級到 3.0。",
        };
      case "cancel_codex_test":
        cancelledCodexTestIds.add(args.requestId);
        return true;
      case "download_builtin_llm":
        if (activeDownload) throw new Error("已有模型正在下載");
        {
        const model = state.builtin.find((item) => item.id === args.id);
        if (!model) throw new Error("找不到內建整理模型");
        const session = {
          kind: "llm",
          id: args.id,
          downloadedMb: 0,
          totalMb: model.size_mb,
        };
        activeDownload = session;
        model.downloading = true;
        setTimeout(() => {
          if (activeDownload !== session) return;
          session.downloadedMb = 256;
          emit("llm-model-download", { model_id: args.id, downloaded_mb: session.downloadedMb, total_mb: session.totalMb, done: false, downloaded: false, activation_status: "none", error: null, cancelled: false });
        }, 80);
        setTimeout(() => {
          if (activeDownload !== session) return;
          model.downloading = false;
          if (failDownloads) {
            activeDownload = null;
            emit("llm-model-download", { model_id: args.id, downloaded_mb: session.downloadedMb, total_mb: session.totalMb, done: false, downloaded: false, activation_status: "none", error: "網路連線中斷", cancelled: false });
            return;
          }
          model.downloaded = true;
          activeDownload = null;
          model.active = true;
          state.llm.blocked_reason = null;
          state.llm.effective_mode = state.llm.polish_mode;
          syncLlm();
          emit("llm-model-download", { model_id: args.id, downloaded_mb: session.totalMb, total_mb: session.totalMb, done: true, downloaded: true, activation_status: "none", error: null, cancelled: false });
        }, downloadTerminalDelay);
        return null;
        }
      case "cancel_download": {
        const session = activeDownload;
        if (!session) return null;
        activeDownload = null;
        const model = session.kind === "stt"
          ? state.models.find((item) => item.id === session.id)
          : state.builtin.find((item) => item.id === session.id);
        if (model) model.downloading = false;
        emit(session.kind === "stt" ? "model-download" : "llm-model-download", {
          model_id: session.id,
          downloaded_mb: session.downloadedMb,
          total_mb: session.totalMb,
          done: false,
          downloaded: false,
          activation_status: "none",
          error: "下載已取消",
          cancelled: true,
        });
        return null;
      }
      case "set_local_only":
        if (!args.enabled && state.llm.provider === "codex") {
          throw new Error("Codex 必須從專用面板重新確認");
        }
        if (!args.enabled && !args.confirmed) throw new Error("關閉僅限本機需要明確同意");
        state.llm.local_only = args.enabled;
        if (!args.enabled && args.confirmed) state.llm.cloud_consent_valid = true;
        if (args.enabled) {
          state.llm.cloud_consent_valid = false;
          state.llm.codex_consent_valid = false;
          state.llm.codex_share_context_terms = false;
          state.llm.codex_context_consent_valid = false;
        }
        state.llm.blocked_reason = state.llm.execution_location === "cloud" && args.enabled ? "local_only" : null;
        state.llm.effective_mode = state.llm.blocked_reason ? "raw" : state.llm.polish_mode;
        syncLlm();
        return structuredClone(state.llm);
      case "set_context_enabled":
        state.status.context_enabled = args.enabled;
        if (!args.enabled) {
          state.contextAudit = null;
          state.llm.codex_share_context_terms = false;
          state.llm.codex_context_consent_valid = false;
        }
        return null;
      case "clear_context_audit": state.contextAudit = null; return null;
      case "clear_pending_result": state.pendingResult = null; return null;
      case "count_history_to_prune": {
        const hours = { "30d": 720, "7d": 168, "24h": 24, none: 0 }[args.value];
        if (hours === undefined) return 0;
        const cutoff = Date.now() - hours * 3600_000;
        return state.history.filter((row) => Date.parse(row.ts) < cutoff).length;
      }
      case "set_history_retention":
        state.status.history_retention = args.value;
        state.status.history_enabled = args.value !== "none";
        state.recordings.history_enabled = state.status.history_enabled;
        if (args.value === "none" && args.confirmedClear) { state.history = []; state.recordings.entries = []; }
        return null;
      case "set_history_enabled": state.status.history_enabled = args.enabled; return null;
      case "clear_history": state.history = []; state.pendingResult = null; state.recordings.entries = []; return null;
      case "add_dictionary_entry": {
        const existing = state.dictionary.find((entry) => entry.from === args.from);
        if (existing && existing.to !== args.to) throw new Error("字典裡已經有這個「常被聽成」，但「應該是」不一樣；請到「字典」確認後再改。");
        if (!existing) state.dictionary.push({ from: args.from, to: args.to });
        return null;
      }
      case "set_dictionary": state.dictionary = args.entries; return null;
      case "complete_setup":
        if (!state.status.accessibility || !state.status.hotkey_active) throw new Error("輔助使用權限或快捷鍵尚未就緒");
        if (!state.status.model_present) throw new Error("語音模型尚未下載或完整性驗證失敗");
        if (!state.status.setup_completed && !state.status.mic_test_passed_this_launch) throw new Error("本次尚未完成麥克風收音測試");
        if (state.llm.polish_mode !== "raw" && (state.llm.effective_mode === "raw" || state.llm.blocked_reason)) throw new Error("文字整理尚未就緒");
        if (!state.status.setup_completed && !state.status.successful_pastes_this_launch) throw new Error("請先完成一次真正的聽寫與貼上");
        state.status.setup_completed = true;
        return null;
      case "test_polish":
        if (state.llm.polish_mode === "raw" || state.llm.blocked_reason) throw new Error("整理尚未就緒");
        return "我們用 PyTorch 跑訓練。";
      default: return null;
    }
  }

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    invoke,
    transformCallback(callback, once = false) {
      const id = nextCallback++;
      callbacks.set(id, (...args) => {
        callback?.(...args);
        if (once) callbacks.delete(id);
      });
      return id;
    },
    unregisterCallback(id) { callbacks.delete(id); },
    convertFileSrc(path) { return path; },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__SHUOTYPE_QA__ = { scenario, state, emit };
  if (
    scenario === "dictation-processing" ||
    scenario === "dictation-recovery" ||
    scenario === "dictation-recovery-long"
  ) {
    setTimeout(() => {
      state.status.dictation_state = "processing";
      emit("dictation-status", {
        session: 1,
        phase: "processing",
        outcome: null,
        recovery_available: false,
      });
    }, 250);
  }
  if (scenario === "dictation-recovery" || scenario === "dictation-recovery-long") {
    setTimeout(() => {
      state.status.dictation_state = "idle";
      const recoveredText = scenario === "dictation-recovery-long"
        ? "這是一段用來驗證長時間聽寫恢復體驗的測試內容。使用者可能已經連續說了好幾分鐘，包含會議重點、日期、待辦事項與需要交付的細節；即使自動貼上失敗，完整文字也必須留在畫面上，能夠清楚閱讀、選取與複製，而且不能因為內容較長就把按鈕擠出視窗或遮住後續操作。ShuoType 應該明確告訴使用者這段文字仍然安全，不需要重新說一次，並提供前往歷史紀錄的恢復路徑。"
        : "明天會議改到下午三點。";
      state.pendingResult = {
        raw: recoveredText,
        text: recoveredText,
        reason: "paste_failed",
      };
      emit("dictation-status", {
        session: 1,
        phase: "finished",
        outcome: "paste_failed",
        recovery_available: true,
      });
    }, 1200);
  }
})();
</script>`;

// 編碼宣告要放在假資料前面：瀏覽器只在開頭約 1 KB 找 charset，找不到就用猜的，中文偶爾會變亂碼。
const qa = index
  .replace("<head>", `<head><meta charset="UTF-8" />${bridge}`)
  .replace("<title>ShuoType</title>", "<title>ShuoType User Journey QA</title>");

await writeFile(qaPath, qa);
console.log(`Prepared ${qaPath.pathname}`);
