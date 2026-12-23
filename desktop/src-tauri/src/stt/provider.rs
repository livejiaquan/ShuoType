//! 語音辨識服務的身分與能力表（docs/STT_PROVIDER_CHAIN.md §0、§4）。
//!
//! pipeline、狀態查詢與資料收據只透過這裡取得「這次用哪一家」以及它的名稱、
//! 網域、模型與能力，不再各自寫死字串。新增一家雲端服務 = 在 `ProviderId`
//! 加一個值、在 `info()` 補上它的資料，再於辨識入口的 `match` 補上呼叫。
//!
//! 階段 1 只有本機與 ElevenLabs，行為與泛化前完全相同：順序清單由設定檔的
//! `stt_provider` 推導，且只使用第一家，尚未自動換下一家。（Swift 膠囊／選單列
//! 不讀設定檔，只讀 history.jsonl。）

use std::time::Duration;

use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, Utc, Weekday};

/// 辨識服務代號。`as_str()` 的值會寫進設定檔與歷史紀錄，既有值不可改名。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderId {
    Local,
    ElevenLabs,
    Gemini,
    Groq,
    Deepgram,
    OpenAI,
    Mistral,
}

/// 詞彙偏置的送法。各家格式與上限不同，呼叫端依此決定送什麼。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VocabBias {
    /// 不送詞彙。
    None,
    /// 本機 Whisper 的 initial_prompt；實際上限由 `build_initial_prompt` 的 token 預算控制。
    InitialPrompt,
    /// 雲端 Whisper 式 prompt 參數（Groq），以 `build_initial_prompt` 組字串。
    Prompt,
    /// 逐詞清單：OpenAI `keywords[]`、Mistral `context_bias`、Deepgram `keyterm`。
    KeywordList { max_terms: usize },
    /// 獨立的詞彙清單參數（ElevenLabs keyterms）。
    KeyTerms { max_terms: usize },
}

impl VocabBias {
    /// 逐詞清單的單次上限；不是逐詞清單的送法為 None。
    pub fn max_terms(self) -> Option<usize> {
        match self {
            VocabBias::KeywordList { max_terms } | VocabBias::KeyTerms { max_terms } => {
                Some(max_terms)
            }
            VocabBias::None | VocabBias::InitialPrompt | VocabBias::Prompt => None,
        }
    }
}

impl ProviderId {
    /// 服務表登記的單次詞數上限；不是逐詞清單的服務為 0。
    pub fn max_terms(self) -> usize {
        self.info().capabilities.vocab_bias.max_terms().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// 服務端能直接去除「嗯、呃」等口語贅詞。
    pub native_filler_removal: bool,
    pub vocab_bias: VocabBias,
    /// 需要 API 金鑰與音訊外送同意才算就緒。
    pub needs_key_and_consent: bool,
}

/// 免費額度的說明：只寫官方頁面寫的內容（有數字寫數字，沒數字寫去哪裡看），並標出處與查證日期。
/// 查證筆記：docs/research/stt-provider-guide-2026-12-03.md 的「2026-12-06 重新查證」。
#[derive(Debug, PartialEq, Eq)]
pub struct FreeQuota {
    pub level: &'static str,
    pub source: &'static str,
    /// 額度少到可能影響日常聽寫時，介面以提醒色顯示。
    pub warn: bool,
}

/// 服務可選的辨識模型。只列已確認能用的模型；介面在只有一個模型時不顯示模型選項。
#[derive(Debug, PartialEq, Eq)]
pub struct ModelOption {
    /// 送給服務的模型代號，也寫進歷史紀錄 `stt_model`。
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub recommended: bool,
    pub free_quota: Option<FreeQuota>,
}

/// 免費額度用完後多久才能再用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaReset {
    /// 每日太平洋時間 0 點重置（Gemini）；其他時區出現時再一般化。
    DailyPacificMidnight,
    /// 官方沒有重置時間，隔一段時間送一次探測請求確認是否恢復（ElevenLabs）。
    ProbeAfter(Duration),
}

/// 單次辨識的等待上限：`min(base + 每秒係數 × 錄音秒數, hard_cap)`。
/// 各服務的 hard_cap 只寫在這張表（單一真值），其他地方一律由此取值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttemptBudget {
    pub base: Duration,
    pub per_audio_second: f32,
    pub hard_cap: Duration,
}

impl AttemptBudget {
    pub fn for_audio(&self, audio_secs: f32) -> Duration {
        let secs = if audio_secs.is_finite() {
            audio_secs.max(0.0)
        } else {
            0.0
        };
        let extra =
            Duration::try_from_secs_f32(self.per_audio_second * secs).unwrap_or(self.hard_cap);
        (self.base + extra).min(self.hard_cap)
    }
}

pub(crate) const ELEVENLABS_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    hard_cap: Duration::from_secs(90),
};

pub(crate) const GEMINI_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    // 免費方案偶有排隊，超過一分鐘不再等。
    hard_cap: Duration::from_secs(60),
};

pub(crate) const GROQ_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    hard_cap: Duration::from_secs(60),
};

pub(crate) const DEEPGRAM_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    hard_cap: Duration::from_secs(60),
};

pub(crate) const OPENAI_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    hard_cap: Duration::from_secs(90),
};

pub(crate) const MISTRAL_BUDGET: AttemptBudget = AttemptBudget {
    base: Duration::from_secs(10),
    per_audio_second: 0.75,
    hard_cap: Duration::from_secs(90),
};

#[derive(Debug, PartialEq)]
pub struct ProviderInfo {
    pub id: ProviderId,
    /// 介面與資料收據顯示的服務名稱。
    pub display_name: &'static str,
    /// 可選模型（第一個推薦者為預設）；本機的模型由模型管理決定，此處為空。
    pub models: &'static [ModelOption],
    /// 音訊送往的網域；本機為 None。
    pub host: Option<&'static str>,
    /// 取得 API 金鑰的固定網址（只由後端開啟，不接受前端傳入網址）。
    pub key_url: Option<&'static str>,
    pub capabilities: Capabilities,
    /// 額度用完後的恢復方式；本機無額度概念為 None。
    pub quota_reset: Option<QuotaReset>,
    /// 單次辨識等待上限；本機為 None。
    pub attempt_budget: Option<AttemptBudget>,
}

const LOCAL: ProviderInfo = ProviderInfo {
    id: ProviderId::Local,
    display_name: "本機 Whisper",
    models: &[],
    host: None,
    key_url: None,
    capabilities: Capabilities {
        native_filler_removal: false,
        vocab_bias: VocabBias::InitialPrompt,
        needs_key_and_consent: false,
    },
    quota_reset: None,
    attempt_budget: None,
};

const ELEVENLABS: ProviderInfo = ProviderInfo {
    id: ProviderId::ElevenLabs,
    display_name: "ElevenLabs",
    // Scribe v2 Medical 針對臨床錄音、Scribe v2 Realtime 是串流介面，皆不適用一般批次聽寫。
    models: &[ModelOption {
        id: "scribe_v2",
        label: "Scribe v2",
        description: "一般語音辨識",
        recommended: true,
        free_quota: Some(FreeQuota {
            level: "免費方案每月 4.5 小時（非商業用途）",
            source: "ElevenLabs 官方 API 定價頁（2026-12-06）",
            warn: false,
        }),
    }],
    host: Some("api.elevenlabs.io"),
    key_url: Some("https://elevenlabs.io/app/developers/api-keys"),
    capabilities: Capabilities {
        native_filler_removal: true,
        // 超過 100 個詞，ElevenLabs 每次最少以 20 秒計費。
        vocab_bias: VocabBias::KeyTerms { max_terms: 100 },
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::ProbeAfter(Duration::from_secs(3600))),
    attempt_budget: Some(ELEVENLABS_BUDGET),
};

const GEMINI: ProviderInfo = ProviderInfo {
    id: ProviderId::Gemini,
    display_name: "Google Gemini",
    // 不列 gemini-3.5-transcribe：仍為 preview，且有 REST 全路徑回傳空字串的回報（2026-08）。
    models: &[
        ModelOption {
            id: "gemini-3.5-flash-lite",
            label: "Gemini 3.5 Flash-Lite",
            description: "最快，適合日常聽寫",
            recommended: true,
            free_quota: Some(FreeQuota {
                level: "免費層不收費，次數上限登入 Google AI Studio 查看",
                source: "Gemini 官方定價與速率限制頁（2026-12-06）",
                warn: false,
            }),
        },
        ModelOption {
            id: "gemini-3.8-flash",
            label: "Gemini 3.8 Flash",
            description: "較新、可能較準，但較慢",
            recommended: false,
            // 官方沒列免費層的次數；論壇回報的每天約 20 次不是官方數字，不放進介面。
            free_quota: Some(FreeQuota {
                level: "免費層不收費，次數上限登入 Google AI Studio 查看",
                source: "Gemini 官方定價與速率限制頁（2026-12-06）",
                warn: false,
            }),
        },
    ],
    host: Some("generativelanguage.googleapis.com"),
    key_url: Some("https://aistudio.google.com/app/apikey"),
    capabilities: Capabilities {
        native_filler_removal: false,
        // 字典詞彙要另外取得同意才能外送；這一版先不送。
        vocab_bias: VocabBias::None,
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::DailyPacificMidnight),
    attempt_budget: Some(GEMINI_BUDGET),
};

/// Groq 官方 Rate Limits 頁的 Free Plan 表格（頁面預設分頁）：兩個 whisper 模型都是
/// 20 RPM、2K RPD、每小時 7,200 秒、每天 28,800 秒音訊。
const GROQ_FREE_LEVEL: &str = "每分鐘 20 次、每天 2,000 次，每天最多 8 小時音訊";
const GROQ_FREE_SOURCE: &str = "Groq 官方 Rate Limits 頁 Free Plan 表格（2026-12-06）";

const GROQ: ProviderInfo = ProviderInfo {
    id: ProviderId::Groq,
    display_name: "Groq",
    models: &[
        ModelOption {
            id: "whisper-large-v3",
            label: "Whisper Large v3",
            description: "準確度優先",
            recommended: true,
            free_quota: Some(FreeQuota {
                level: GROQ_FREE_LEVEL,
                source: GROQ_FREE_SOURCE,
                warn: false,
            }),
        },
        ModelOption {
            id: "whisper-large-v3-turbo",
            label: "Whisper Large v3 Turbo",
            description: "較快、較便宜",
            recommended: false,
            free_quota: Some(FreeQuota {
                level: GROQ_FREE_LEVEL,
                source: GROQ_FREE_SOURCE,
                warn: false,
            }),
        },
    ],
    host: Some("api.groq.com"),
    key_url: Some("https://console.groq.com/keys"),
    capabilities: Capabilities {
        native_filler_removal: false,
        vocab_bias: VocabBias::Prompt,
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::ProbeAfter(Duration::from_secs(3600))),
    attempt_budget: Some(GROQ_BUDGET),
};

const DEEPGRAM: ProviderInfo = ProviderInfo {
    id: ProviderId::Deepgram,
    display_name: "Deepgram",
    models: &[ModelOption {
        id: "nova-3",
        label: "Nova-3",
        description: "中文＋英文多語模式，中英混說與只說英文都能辨識；標點較少",
        recommended: true,
        free_quota: Some(FreeQuota {
            level: "註冊贈送 US$200（一次性，不會過期）",
            source: "Deepgram 官方定價頁（2026-12-06）",
            warn: false,
        }),
    }],
    host: Some("api.deepgram.com"),
    key_url: Some("https://console.deepgram.com/"),
    capabilities: Capabilities {
        native_filler_removal: false,
        vocab_bias: VocabBias::KeywordList { max_terms: 50 },
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::ProbeAfter(Duration::from_secs(3600))),
    attempt_budget: Some(DEEPGRAM_BUDGET),
};

const OPENAI: ProviderInfo = ProviderInfo {
    id: ProviderId::OpenAI,
    display_name: "OpenAI",
    models: &[
        ModelOption {
            id: "gpt-transcribe",
            label: "GPT Transcribe",
            description: "官方推薦，支援中英混說",
            recommended: true,
            free_quota: None,
        },
        // gpt-4o-mini-transcribe 已公告 2027-02-26 下架，不再列出；舊設定選到它會退回推薦模型。
    ],
    host: Some("api.openai.com"),
    key_url: Some("https://platform.openai.com/api-keys"),
    capabilities: Capabilities {
        native_filler_removal: false,
        // 依模型不同的送法由各模型的 profile 決定；這裡登記服務預設。
        vocab_bias: VocabBias::KeywordList { max_terms: 100 },
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::ProbeAfter(Duration::from_secs(3600))),
    attempt_budget: Some(OPENAI_BUDGET),
};

const MISTRAL: ProviderInfo = ProviderInfo {
    id: ProviderId::Mistral,
    display_name: "Mistral",
    models: &[ModelOption {
        // voxtral-mini-latest 屬於 Transcribe 2，官方自 2026-10-31 標為停用；
        // 改用 Transcribe 3 的別名（docs.mistral.ai/models/voxtral-mini-transcribe-3-0）。
        // 舊設定存的 voxtral-mini-latest 會因不在清單而退回這個推薦模型。
        id: "voxtral-mini-transcribe-latest",
        label: "Voxtral Mini Transcribe 3",
        description: "一般語音辨識",
        recommended: true,
        free_quota: None,
    }],
    host: Some("api.mistral.ai"),
    key_url: Some("https://console.mistral.ai/"),
    capabilities: Capabilities {
        native_filler_removal: false,
        vocab_bias: VocabBias::KeywordList { max_terms: 100 },
        needs_key_and_consent: true,
    },
    quota_reset: Some(QuotaReset::ProbeAfter(Duration::from_secs(3600))),
    attempt_budget: Some(MISTRAL_BUDGET),
};

/// 該年某月第 n 個週日的日期。
fn nth_sunday(year: i32, month: u32, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let to_sunday = (7 + Weekday::Sun.num_days_from_monday() as i64
        - first.weekday().num_days_from_monday() as i64)
        % 7;
    first + ChronoDuration::days(to_sunday + 7 * (n as i64 - 1))
}

/// 美國太平洋夏令：3 月第二個週日 02:00 至 11 月第一個週日 02:00（當地時間）。
/// 以 UTC 時刻判斷：開始 = 當日 10:00Z（PST 02:00），結束 = 當日 09:00Z（PDT 02:00）。
fn is_pacific_dst(t: DateTime<Utc>) -> bool {
    let year = t.year();
    let start = nth_sunday(year, 3, 2)
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_utc();
    let end = nth_sunday(year, 11, 1)
        .and_hms_opt(9, 0, 0)
        .unwrap()
        .and_utc();
    t >= start && t < end
}

/// 下一個太平洋時間 0 點的 UTC 時刻（Gemini 每日額度重置）。
/// 切換日在 02:00 發生，0 點一定不落在空窗，因此以「該日 0 點」的日期判斷偏移。
pub fn next_pacific_midnight(now_utc: DateTime<Utc>) -> DateTime<Utc> {
    let offset_hours = if is_pacific_dst(now_utc) { 7 } else { 8 };
    let local_date = (now_utc - ChronoDuration::hours(offset_hours)).date_naive();
    let next = local_date + ChronoDuration::days(1);
    let dst_at_midnight =
        next > nth_sunday(next.year(), 3, 2) && next <= nth_sunday(next.year(), 11, 1);
    let offset = if dst_at_midnight { 7 } else { 8 };
    next.and_hms_opt(0, 0, 0).unwrap().and_utc() + ChronoDuration::hours(offset)
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::ElevenLabs => "elevenlabs",
            Self::Gemini => "gemini",
            Self::Groq => "groq",
            Self::Deepgram => "deepgram",
            Self::OpenAI => "openai",
            Self::Mistral => "mistral",
        }
    }

    /// 所有服務；新增服務時要補進來（測試靠它檢查每家都有實作）。
    pub const ALL: [ProviderId; 7] = [
        Self::Local,
        Self::ElevenLabs,
        Self::Gemini,
        Self::Groq,
        Self::Deepgram,
        Self::OpenAI,
        Self::Mistral,
    ];

    /// 只認得已知代號；未知值交由呼叫端決定（設定檔讀取時一律退回本機）。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "local" => Some(Self::Local),
            "elevenlabs" => Some(Self::ElevenLabs),
            "gemini" => Some(Self::Gemini),
            "groq" => Some(Self::Groq),
            "deepgram" => Some(Self::Deepgram),
            "openai" => Some(Self::OpenAI),
            "mistral" => Some(Self::Mistral),
            _ => None,
        }
    }

    pub fn info(self) -> &'static ProviderInfo {
        match self {
            Self::Local => &LOCAL,
            Self::ElevenLabs => &ELEVENLABS,
            Self::Gemini => &GEMINI,
            Self::Groq => &GROQ,
            Self::Deepgram => &DEEPGRAM,
            Self::OpenAI => &OPENAI,
            Self::Mistral => &MISTRAL,
        }
    }

    pub fn is_cloud(self) -> bool {
        self.info().host.is_some()
    }

    /// 預設模型：第一個推薦者，沒有推薦就取第一個；本機為 None。
    pub fn default_model(self) -> Option<&'static ModelOption> {
        let models = self.info().models;
        models
            .iter()
            .find(|m| m.recommended)
            .or_else(|| models.first())
    }

    pub fn find_model(self, id: &str) -> Option<&'static ModelOption> {
        self.info().models.iter().find(|m| m.id == id)
    }

    /// 使用者選的模型；未設定或已不在清單內（例如模型下架）時退回預設。
    pub fn model_for(self, selected: Option<&str>) -> Option<&'static ModelOption> {
        selected
            .and_then(|id| self.find_model(id))
            .or_else(|| self.default_model())
    }

    /// 狀態列標籤，例如「ElevenLabs · Scribe v2」；本機需要模型名稱，故回傳 None。
    pub fn cloud_label(self, selected: Option<&str>) -> Option<String> {
        let info = self.info();
        self.model_for(selected)
            .map(|model| format!("{} · {}", info.display_name, model.label))
    }

    /// 歷史紀錄 `audio_destination` 的值。
    pub fn audio_destination(self) -> &'static str {
        self.info().host.unwrap_or("on_device")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deprecated_mistral_model_falls_back_to_transcribe_3() {
        let m = ProviderId::Mistral
            .model_for(Some("voxtral-mini-latest"))
            .unwrap();
        assert_eq!(m.id, "voxtral-mini-transcribe-latest");
    }

    #[test]
    fn ids_round_trip_with_existing_config_values() {
        for id in [
            ProviderId::Local,
            ProviderId::ElevenLabs,
            ProviderId::Gemini,
        ] {
            assert_eq!(ProviderId::parse(id.as_str()), Some(id));
        }
        // 這兩個字串已寫在使用者的設定檔與歷史紀錄裡，不能改。
        assert_eq!(ProviderId::Local.as_str(), "local");
        assert_eq!(ProviderId::ElevenLabs.as_str(), "elevenlabs");
        assert_eq!(ProviderId::Gemini.as_str(), "gemini");
        assert_eq!(ProviderId::parse("unknown-service"), None);
        assert_eq!(ProviderId::parse(""), None);
    }

    #[test]
    fn cloud_and_destination_follow_host() {
        assert!(!ProviderId::Local.is_cloud());
        assert_eq!(ProviderId::Local.audio_destination(), "on_device");
        assert!(ProviderId::ElevenLabs.is_cloud());
        assert_eq!(
            ProviderId::ElevenLabs.audio_destination(),
            "api.elevenlabs.io"
        );
        // 狀態列沿用泛化前的字串。
        assert_eq!(
            ProviderId::ElevenLabs.cloud_label(None).as_deref(),
            Some("ElevenLabs · Scribe v2")
        );
        assert_eq!(ProviderId::Local.cloud_label(None), None);
    }

    #[test]
    fn capabilities_match_current_behavior() {
        let el = ProviderId::ElevenLabs.info();
        assert_eq!(
            ProviderId::ElevenLabs.default_model().map(|m| m.id),
            Some("scribe_v2")
        );
        assert_eq!(el.models.len(), 1, "只有一個模型時介面不顯示模型選項");
        assert!(el.capabilities.native_filler_removal);
        assert_eq!(
            el.capabilities.vocab_bias,
            VocabBias::KeyTerms { max_terms: 100 }
        );
        assert!(el.capabilities.needs_key_and_consent);

        let gm = ProviderId::Gemini.info();
        assert_eq!(
            ProviderId::Gemini.default_model().map(|m| m.id),
            Some("gemini-3.5-flash-lite")
        );
        assert_eq!(gm.host, Some("generativelanguage.googleapis.com"));
        assert!(!gm.capabilities.native_filler_removal);
        assert_eq!(gm.capabilities.vocab_bias, VocabBias::None);
        assert!(gm.capabilities.needs_key_and_consent);
        assert_eq!(
            ProviderId::Gemini.cloud_label(None).as_deref(),
            Some("Google Gemini · Gemini 3.5 Flash-Lite")
        );
        assert_eq!(
            ProviderId::Gemini
                .cloud_label(Some("gemini-3.8-flash"))
                .as_deref(),
            Some("Google Gemini · Gemini 3.8 Flash")
        );

        let local = ProviderId::Local.info();
        assert!(local.models.is_empty());
        assert_eq!(ProviderId::Local.default_model(), None);
        assert!(!local.capabilities.native_filler_removal);
        assert_eq!(local.capabilities.vocab_bias, VocabBias::InitialPrompt);
        assert!(!local.capabilities.needs_key_and_consent);
    }

    #[test]
    fn unknown_or_retired_model_falls_back_to_recommended() {
        let gm = ProviderId::Gemini;
        assert_eq!(
            gm.model_for(Some("gemini-3.8-flash")).unwrap().id,
            "gemini-3.8-flash"
        );
        // 設定檔裡的舊值或手改的值不能送出去：退回推薦模型。
        assert_eq!(
            gm.model_for(Some("gemini-3.5-transcribe")).unwrap().id,
            "gemini-3.5-flash-lite"
        );
        assert_eq!(gm.model_for(None).unwrap().id, "gemini-3.5-flash-lite");
        assert_eq!(ProviderId::Local.model_for(Some("x")), None);
        // 已公告下架的 gpt-4o-mini-transcribe：不再列出，舊設定退回推薦模型。
        let openai = ProviderId::OpenAI;
        assert!(openai.find_model("gpt-4o-mini-transcribe").is_none());
        let settings = crate::settings::Settings {
            raw: serde_json::json!({"stt_models": {"openai": "gpt-4o-mini-transcribe"}})
                .as_object()
                .cloned()
                .unwrap(),
        };
        assert_eq!(settings.stt_model(openai).unwrap().id, "gpt-transcribe");
    }

    #[test]
    fn every_cloud_provider_has_exactly_one_recommended_model() {
        for id in [
            ProviderId::ElevenLabs,
            ProviderId::Gemini,
            ProviderId::Groq,
            ProviderId::Deepgram,
            ProviderId::OpenAI,
            ProviderId::Mistral,
        ] {
            let rec = id.info().models.iter().filter(|m| m.recommended).count();
            assert_eq!(rec, 1, "{id:?}");
        }
    }

    #[test]
    fn new_ids_round_trip() {
        for (id, s) in [
            (ProviderId::Groq, "groq"),
            (ProviderId::Deepgram, "deepgram"),
            (ProviderId::OpenAI, "openai"),
            (ProviderId::Mistral, "mistral"),
        ] {
            assert_eq!(id.as_str(), s);
            assert_eq!(ProviderId::parse(s), Some(id));
            assert!(id.is_cloud());
            assert!(id.info().capabilities.needs_key_and_consent);
            assert_eq!(id.info().id, id);
        }
    }

    #[test]
    fn groq_recommends_large_v3_with_free_quota() {
        let m = ProviderId::Groq.info().models;
        assert_eq!(m[0].id, "whisper-large-v3");
        assert!(m[0].recommended);
        // 官方 Rate Limits 頁 Free Plan 表格：兩個 whisper 模型都是每天 2,000 次、28,800 秒音訊。
        assert!(m.iter().all(|m| m
            .free_quota
            .as_ref()
            .is_some_and(|q| q.level.contains("每天 2,000 次") && q.level.contains("8 小時"))));
    }

    #[test]
    fn free_quota_text_cites_official_pages_only() {
        // 免費額度只寫官方頁面寫的內容；官方沒列數字就說去哪裡看，不放論壇回報或推估。
        for id in ProviderId::ALL {
            for m in id.info().models {
                let Some(q) = &m.free_quota else { continue };
                for word in ["未查證", "論壇", "未經官方", "未公開數字"] {
                    assert!(!q.level.contains(word), "{}：{}", m.id, q.level);
                    assert!(!q.source.contains(word), "{}：{}", m.id, q.source);
                }
                assert!(q.source.contains("官方"), "{}：{}", m.id, q.source);
            }
        }
    }

    #[test]
    fn model_descriptions_leave_quota_to_free_quota() {
        // 額度只放在有官方出處的 free_quota；模型說明不比較額度多寡（官方沒列各模型免費層數字）。
        for id in ProviderId::ALL {
            for m in id.info().models {
                assert!(
                    !m.description.contains("額度"),
                    "{}：{}",
                    m.id,
                    m.description
                );
            }
        }
    }

    #[test]
    fn new_services_register_vocab_bias_and_budgets() {
        let bias = |id: ProviderId| id.info().capabilities.vocab_bias;
        assert_eq!(bias(ProviderId::Groq), VocabBias::Prompt);
        assert_eq!(
            bias(ProviderId::Deepgram),
            VocabBias::KeywordList { max_terms: 50 }
        );
        assert_eq!(
            bias(ProviderId::OpenAI),
            VocabBias::KeywordList { max_terms: 100 }
        );
        assert_eq!(
            bias(ProviderId::Mistral),
            VocabBias::KeywordList { max_terms: 100 }
        );
        let cap = |id: ProviderId| id.info().attempt_budget.unwrap().hard_cap;
        assert_eq!(cap(ProviderId::Groq), Duration::from_secs(60));
        assert_eq!(cap(ProviderId::Deepgram), Duration::from_secs(60));
        assert_eq!(cap(ProviderId::OpenAI), Duration::from_secs(90));
        assert_eq!(cap(ProviderId::Mistral), Duration::from_secs(90));
        assert_eq!(
            ProviderId::OpenAI.default_model().unwrap().id,
            "gpt-transcribe"
        );
        assert_eq!(ProviderId::Deepgram.info().models.len(), 1);
    }

    fn utc(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .with_timezone(&chrono::Utc)
    }

    #[test]
    fn pacific_midnight_handles_dst() {
        for (now, expect) in [
            // 簡報原列 10-16T05:00Z→10-17T07:00Z 與 03-08T07:30Z→03-09T07:00Z 算錯（前者其實是
            // 當地 10/15 22:00，後者是 3/7 23:30），改用同樣期望值的正確輸入，並補上原輸入的正確結果。
            ("2026-10-16T15:00:00Z", "2026-10-17T07:00:00Z"),
            ("2026-10-16T05:00:00Z", "2026-10-16T07:00:00Z"),
            ("2026-12-01T09:00:00Z", "2026-12-02T08:00:00Z"),
            ("2026-10-31T20:00:00Z", "2026-11-01T07:00:00Z"),
            ("2026-03-08T20:00:00Z", "2026-03-09T07:00:00Z"),
            ("2026-03-08T07:30:00Z", "2026-03-08T08:00:00Z"),
            ("2026-03-07T20:00:00Z", "2026-03-08T08:00:00Z"),
        ] {
            assert_eq!(next_pacific_midnight(utc(now)), utc(expect), "now={now}");
        }
    }

    #[test]
    fn budget_scales_and_caps() {
        let g = ProviderId::Gemini.info().attempt_budget.as_ref().unwrap();
        assert_eq!(g.for_audio(0.0), Duration::from_secs(10));
        assert_eq!(g.for_audio(40.0), Duration::from_secs(40));
        assert_eq!(g.for_audio(200.0), Duration::from_secs(60));
        let e = ProviderId::ElevenLabs
            .info()
            .attempt_budget
            .as_ref()
            .unwrap();
        assert_eq!(e.for_audio(200.0), Duration::from_secs(90));
        assert!(ProviderId::Local.info().attempt_budget.is_none());
        assert!(ProviderId::Local.info().quota_reset.is_none());
        assert_eq!(
            ProviderId::ElevenLabs.info().quota_reset,
            Some(QuotaReset::ProbeAfter(Duration::from_secs(3600)))
        );
        assert_eq!(
            ProviderId::Gemini.info().quota_reset,
            Some(QuotaReset::DailyPacificMidnight)
        );
    }
}
