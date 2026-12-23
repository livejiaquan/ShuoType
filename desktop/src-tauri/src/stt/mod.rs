//! STT 抽象層（SPEC §5–6）。新增 provider = 實作 `SttEngine` + 在 registry 註冊。

pub mod adapter;
pub mod check;
pub mod deepgram;
pub mod elevenlabs;
pub mod failover;
pub mod failure;
pub mod gemini;
pub mod guide;
pub mod health;
pub mod http;
pub mod keystore;
pub mod ogg_opus;
pub mod openai_compat;
pub mod provider;
pub mod quota;
pub mod registry;
pub mod retry;
#[cfg(target_os = "macos")]
pub mod transcribe;
pub mod upload;
pub mod warm;

use anyhow::Result;

use crate::settings::Settings;
use keystore::KeyStore;
use provider::ProviderId;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// 最近一次辨識最終失敗的使用者可讀原因，所有服務共用（給膠囊卡片與設定頁顯示）。
pub fn last_error() -> Option<String> {
    LAST_ERROR.lock().unwrap().clone()
}

pub fn set_last_error(error: Option<String>) {
    *LAST_ERROR.lock().unwrap() = error;
}

/// 目前選用的辨識服務是否已可聽寫：本機看模型校驗，雲端看金鑰與外送同意。
/// 只查鑰匙圈項目屬性，不讀金鑰明文，可安全用於狀態輪詢。
pub fn ready(settings: &Settings, local_ready: bool) -> bool {
    match settings.stt_route() {
        ProviderId::Local => local_ready,
        cloud => cloud_ready(settings, cloud),
    }
}

/// 雲端服務是否已有金鑰且同意外送。
pub fn cloud_ready(settings: &Settings, id: ProviderId) -> bool {
    settings.stt_consent_for(id) && has_key(id)
}

pub static ELEVENLABS_KEY: KeyStore = KeyStore::new("elevenlabs", "Claro ASR ElevenLabs");
pub static GEMINI_KEY: KeyStore = KeyStore::new("gemini", "Claro ASR Gemini");
pub static GROQ_KEY: KeyStore = KeyStore::new("groq", "Claro ASR Groq");
pub static DEEPGRAM_KEY: KeyStore = KeyStore::new("deepgram", "Claro ASR Deepgram");
pub static OPENAI_KEY: KeyStore = KeyStore::new("openai", "Claro ASR OpenAI");
pub static MISTRAL_KEY: KeyStore = KeyStore::new("mistral", "Claro ASR Mistral");

/// 每家雲端服務的金鑰；本機回 None。
pub fn key_store(id: ProviderId) -> Option<&'static KeyStore> {
    match id {
        ProviderId::ElevenLabs => Some(&ELEVENLABS_KEY),
        ProviderId::Gemini => Some(&GEMINI_KEY),
        ProviderId::Groq => Some(&GROQ_KEY),
        ProviderId::Deepgram => Some(&DEEPGRAM_KEY),
        ProviderId::OpenAI => Some(&OPENAI_KEY),
        ProviderId::Mistral => Some(&MISTRAL_KEY),
        ProviderId::Local => None,
    }
}

pub fn has_key(id: ProviderId) -> bool {
    match id {
        ProviderId::Local => false,
        _ => key_store(id).is_some_and(KeyStore::has_key),
    }
}

/// 讀金鑰明文（只在使用者發起的請求中呼叫）。ElevenLabs 只做辨識，不提供給其他功能。
pub fn request_key(id: ProviderId) -> Option<String> {
    match id {
        ProviderId::Local | ProviderId::ElevenLabs => None,
        _ => key_store(id).and_then(KeyStore::request_key),
    }
}

/// 連線測試用：每家（含 ElevenLabs）都讀自己的金鑰，只送到該家的官方端點。
pub(crate) fn request_key_for_check(id: ProviderId) -> Option<String> {
    key_store(id).and_then(KeyStore::request_key)
}

/// 正式辨識送出音訊前各家共用的檢查，依序：已取消 → 本服務的外送同意（`send_gate`）→
/// 讀鑰匙圈金鑰。鑰匙圈讀不到（授權被拒、鑰匙圈鎖住等）不代表金鑰無效：歸 Rejected，
/// 不暫停服務。這些失敗都還沒送出音訊；沒同意與讀不到金鑰的文案由各家提供。
pub(crate) fn request_key_to_send(
    id: ProviderId,
    settings: &Settings,
    cancel: &AtomicBool,
    no_consent: &str,
    no_key: &str,
) -> Result<String, failure::SttFailure> {
    send_gate(id, settings, cancel, no_consent)?;
    key_store(id)
        .and_then(KeyStore::request_key)
        .ok_or_else(|| http::failure(failure::FailureKind::Rejected, no_key, false))
}

/// `request_key_to_send` 讀金鑰之前的兩步：已取消、沒有本服務的外送同意就擋下。
/// 只看本服務的同意：換手時本服務不一定是 `stt_provider` 指向的第一家。
pub(crate) fn send_gate(
    id: ProviderId,
    settings: &Settings,
    cancel: &AtomicBool,
    no_consent: &str,
) -> Result<(), failure::SttFailure> {
    if cancel.load(Ordering::SeqCst) {
        return Err(http::cancelled(false));
    }
    if !settings.stt_consent_for(id) {
        return Err(http::failure(
            failure::FailureKind::Permission,
            no_consent,
            false,
        ));
    }
    Ok(())
}

/// 背景查額度用：這次執行已讀過鑰匙圈才有值，不會跳授權視窗。
pub(crate) fn cached_key(id: ProviderId) -> Option<String> {
    key_store(id).and_then(KeyStore::cached_key)
}

/// 空字串代表移除金鑰。
pub fn set_key(id: ProviderId, key: &str) -> Result<()> {
    match id {
        ProviderId::Local => anyhow::bail!("本機辨識不需要金鑰"),
        _ => key_store(id)
            .map(|store| store.set_key(key))
            .unwrap_or_else(|| anyhow::bail!("未知的辨識服務")),
    }
}

/// 這次請求實際送給服務的語言設定，寫進歷史的資料收據；沒有語言參數、交給服務
/// 自行判斷的寫 `auto`。各服務的值直接取自組請求的常數，不另外維護一份表。
pub fn request_language(id: ProviderId, model: &str) -> &'static str {
    adapter::cloud(id).map_or("zh", |a| a.request_language(model))
}

/// 依清單順序取第一個「已啟用且就緒」的雲端服務；都沒有就用本機。
/// 尚未實作失敗時自動換下一個，因此實際只用這一家。
pub fn first_ready(
    services: &[(ProviderId, bool)],
    ready: impl Fn(ProviderId) -> bool,
) -> ProviderId {
    services
        .iter()
        .find(|(id, enabled)| *enabled && *id != ProviderId::Local && ready(*id))
        .map(|(id, _)| *id)
        .unwrap_or(ProviderId::Local)
}

pub struct SttRequest<'a> {
    /// 16kHz mono f32
    pub audio: &'a [f32],
    /// ISO 語言碼 hint（None = 自動偵測）
    pub language: Option<&'a str>,
    /// Whisper initial_prompt（詞彙偏置；Qwen3-ASR 安全忽略）
    pub initial_prompt: Option<String>,
}

pub trait SttEngine: Send {
    fn id(&self) -> &str;
    fn is_loaded(&self) -> bool;
    fn load(&mut self) -> Result<()>;
    fn unload(&mut self);
    fn transcribe(&mut self, req: &SttRequest) -> Result<String>;
    /// 同 `transcribe`，但解碼中 `cancel` 立起（Esc、取消重試）或 App 開始結束時盡快中止，
    /// 回「已取消」錯誤並放掉引擎鎖。不支援中途中止的引擎照常跑完。
    fn transcribe_cancellable(
        &mut self,
        req: &SttRequest,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<String> {
        let _ = cancel;
        self.transcribe(req)
    }
}

/// Whisper initial_prompt 要像「前一段轉錄」，不是對模型下指令。
/// 因此無詞彙時不傳 prompt，有詞彙時只傳正規寫法清單。
///
/// 底層上限是 223 個 text token，且超限時**從左邊截斷**（保留尾端）；
/// attention 也讓尾端 token 權重最高。兩者都指向同一件事：最重要的詞要排在
/// 最後。因此這裡超出預算時同樣只從前面丟，呼叫端負責把高價值詞排在尾端。
pub fn build_initial_prompt(terms: &[String]) -> Option<String> {
    let kept = prompt_terms(terms);
    (!kept.is_empty()).then(|| format!("{}。", kept.join("、")))
}

/// 雲端服務共用的字典詞清理：合併連續空白、去掉空字串、含控制字元與超過 50 字的詞
/// （那已是句子不是詞彙，會吃掉各家的詞彙預算或讓請求被拒）、去重（保留順序）。
/// 不做任何一家的格式或數量限制——那些由各家實作自己處理（例如 ElevenLabs 每詞最多 5 個字，
/// OpenAI 不收 `<`、`>`），避免某家的規則刪掉別家收得下的詞。
pub fn clean_terms(terms: &[String]) -> Vec<String> {
    const MAX_TERM_CHARS: usize = 50;
    let mut seen = std::collections::HashSet::new();
    terms
        .iter()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| {
            !t.is_empty() && t.chars().count() <= MAX_TERM_CHARS && !t.chars().any(char::is_control)
        })
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

/// 本機 Whisper prompt 的詞先過一次清理（保留順序）：
/// - 套 `clean_terms`：超過 50 字的詞最多約 76 token，尾端一筆異常長的字典值
///   不會讓 `prompt_terms` 第一輪就停下、把整個 prompt 清空。
/// - 拿掉含 `<|` 的詞：transcribe.cpp 會掃描 prompt 裡的 `<|...|>`，碰到
///   `<|endoftext|>` 這類 Whisper 特殊 token 就拒收整次辨識。
///
/// 只影響偏置；字典的事後替換照常。
pub fn local_prompt_terms(terms: Vec<String>) -> Vec<String> {
    clean_terms(&terms)
        .into_iter()
        .filter(|t| !t.contains("<|"))
        .collect()
}

/// `build_initial_prompt` 實際會放進 prompt 的詞（依 token 預算從前面丟）。
/// 收據與歷史的詞數與請求共用這一條路徑。
pub fn prompt_terms(terms: &[String]) -> &[String] {
    /// 留在 223 硬上限之下的保守預算，吸收估算誤差。
    const TOKEN_BUDGET: usize = 180;

    let mut used = 1; // 結尾的「。」
    let mut start = terms.len();
    for (i, term) in terms.iter().enumerate().rev() {
        let cost = approx_tokens(term) + 1; // 詞本身 + 分隔用的「、」
        if used + cost > TOKEN_BUDGET {
            break;
        }
        used += cost;
        start = i;
    }
    &terms[start..]
}

/// 保守估 Whisper token 數。
///
/// 係數取自實測（mlx_whisper multilingual tokenizer）：中文每字 0.84–0.94
/// token，而本函式面對的「頓號分隔詞表」格式最差為 1.21；ASCII 實測約 5.2
/// 字元一個 token。這裡取 CJK 1.5、ASCII 3，兩者都留有餘裕。
/// 寧可高估而少放幾個詞，也不要低估而讓 prompt 實際超過 223 硬限。
pub(crate) fn approx_tokens(text: &str) -> usize {
    let (mut cjk, mut ascii) = (0usize, 0usize);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            cjk += 1;
        }
    }
    (cjk * 3).div_ceil(2) + ascii.div_ceil(3)
}

/// 一次性遷移：`stt_failover_ack` 鍵不存在時回應寫入的值——已啟用雲端服務少於 2 家
/// 視為不需確認（true），2 家以上要使用者先確認（false）；鍵已存在回 None。
pub fn migrate_failover_ack(settings: &Settings) -> Option<bool> {
    if settings.raw.contains_key("stt_failover_ack") {
        return None;
    }
    Some(settings.stt_failover_ack())
}

/// 失敗換手可嘗試的雲端候選（依使用者順序、已啟用且就緒）。
/// 未確認換手（ack=false）時只留第一家；使用者選了本機（`stt_provider` 非雲端，
/// 例如舊的語音設定頁）時一家都不送。只查鑰匙圈屬性，不讀金鑰明文。
pub fn candidates(settings: &Settings) -> Vec<failover::Candidate> {
    candidates_with(settings, &|id| cloud_ready(settings, id))
}

pub(crate) fn candidates_with(
    settings: &Settings,
    ready: &dyn Fn(ProviderId) -> bool,
) -> Vec<failover::Candidate> {
    if !settings.stt_route().is_cloud() {
        return Vec::new();
    }
    settings
        .stt_services()
        .into_iter()
        .filter(|(id, on)| *on && id.is_cloud())
        // 先固定確認範圍，再看 readiness；不可把第二家升成第一家。
        .take(if settings.stt_failover_ack() {
            usize::MAX
        } else {
            1
        })
        .filter(|(id, _)| ready(*id))
        .filter_map(|(id, _)| {
            let model = settings.stt_model(id)?;
            let budget = id.info().attempt_budget?;
            Some(failover::Candidate {
                id,
                model: model.id,
                budget,
            })
        })
        .collect()
}

/// 實際會先用的服務：候選中第一個未暫停者，否則本機。
pub fn effective_route(
    settings: &Settings,
    now: chrono::DateTime<chrono::Utc>,
    local_ready: bool,
) -> ProviderId {
    effective_route_with(
        settings,
        health::global(),
        now,
        &|id| cloud_ready(settings, id),
        local_ready,
    )
}

pub(crate) fn effective_route_with(
    settings: &Settings,
    health: &health::Health,
    now: chrono::DateTime<chrono::Utc>,
    ready: &dyn Fn(ProviderId) -> bool,
    local_ready: bool,
) -> ProviderId {
    plan_with(settings, health, now, ready, local_ready).route
}

/// 一次聽寫的辨識路線。
#[derive(Debug)]
pub struct RoutePlan {
    /// 先用的服務；錄音標記、上下文等待與記憶體策略以它為準。
    pub route: ProviderId,
    /// 要交給換手執行器的雲端候選；路線是本機時為空。
    pub chain: Vec<failover::Candidate>,
    /// 本機未就緒且有候選在暫停：暫停中的服務也照順序嘗試（部分暫停時已排到最後）。
    pub try_paused: bool,
    /// 路線原本是雲端，因候選全在暫停而改走本機（本機失敗時保留音訊）。
    pub diverted: bool,
    /// 改走本機的暫停原因（第一家）；本機也失敗時顯示它，而非本機模型錯誤。
    pub paused_reason: Option<String>,
}

/// 依設定、健康狀態與本機是否就緒決定這次聽寫的路線。
pub fn plan(
    settings: &Settings,
    now: chrono::DateTime<chrono::Utc>,
    local_ready: bool,
) -> RoutePlan {
    plan_with(
        settings,
        health::global(),
        now,
        &|id| cloud_ready(settings, id),
        local_ready,
    )
}

pub(crate) fn plan_with(
    settings: &Settings,
    health: &health::Health,
    now: chrono::DateTime<chrono::Utc>,
    ready: &dyn Fn(ProviderId) -> bool,
    local_ready: bool,
) -> RoutePlan {
    let mut chain = candidates_with(settings, ready);
    let local = |diverted, paused_reason| RoutePlan {
        route: ProviderId::Local,
        chain: Vec::new(),
        try_paused: false,
        diverted,
        paused_reason,
    };
    let Some(head) = chain.first().copied() else {
        return local(false, None);
    };
    if let Some(c) = chain
        .iter()
        .find(|c| health.available(c.id, c.model, now))
        .copied()
    {
        let partly_paused = chain.iter().any(|c| !health.available(c.id, c.model, now));
        let try_paused = !local_ready && partly_paused;
        if try_paused {
            // 本機未就緒、只有部分服務暫停：沒暫停的先試，暫停中的排到最後當最後退路
            // （暫停只為省時間，不該讓這次聽寫直接失敗）；兩組內維持使用者順序。
            chain.sort_by_key(|c| !health.available(c.id, c.model, now));
        }
        return RoutePlan {
            route: c.id,
            chain,
            try_paused,
            diverted: false,
            paused_reason: None,
        };
    }
    if !local_ready {
        // 暫停只為省時間；沒有別路可走時照樣依序嘗試。
        return RoutePlan {
            route: head.id,
            chain,
            try_paused: true,
            diverted: false,
            paused_reason: None,
        };
    }
    local(true, failover::pause_message(&head, health, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(raw: serde_json::Value) -> Settings {
        Settings {
            raw: raw.as_object().cloned().unwrap(),
        }
    }

    /// 送出前檢查的順序：取消先於同意、同意先於讀金鑰；三種失敗都還沒送出音訊，文案用各家給的。
    #[test]
    fn send_preflight_checks_cancel_then_consent_then_key() {
        let _keychain = crate::secrets::tests::reset();
        let check = |raw: serde_json::Value, cancelled: bool| {
            request_key_to_send(
                ProviderId::Deepgram,
                &cfg(raw),
                &AtomicBool::new(cancelled),
                "沒同意",
                "讀不到",
            )
            .unwrap_err()
        };
        let f = check(serde_json::json!({}), true);
        assert_eq!((f.kind, f.sent), (failure::FailureKind::Cancelled, false));
        let f = check(serde_json::json!({}), false);
        assert_eq!((f.kind, f.sent), (failure::FailureKind::Permission, false));
        assert_eq!(f.user_message, "沒同意");
        // 只看本服務的同意，別家的同意不算。
        let f = check(serde_json::json!({"groq_stt_consent": true}), false);
        assert_eq!(f.kind, failure::FailureKind::Permission);
        let f = check(serde_json::json!({"deepgram_stt_consent": true}), false);
        assert_eq!((f.kind, f.sent), (failure::FailureKind::Rejected, false));
        assert_eq!(f.user_message, "讀不到");
    }

    #[test]
    fn migration_requires_ack_only_for_two_or_more_enabled() {
        let svc = |a: bool, b: bool| {
            serde_json::json!({"stt_services": [
                {"id": "elevenlabs", "enabled": a}, {"id": "gemini", "enabled": b}]})
        };
        assert_eq!(
            migrate_failover_ack(&cfg(serde_json::json!({}))),
            Some(true)
        );
        assert_eq!(migrate_failover_ack(&cfg(svc(true, false))), Some(true));
        assert_eq!(migrate_failover_ack(&cfg(svc(true, true))), Some(false));
        let mut has = svc(true, true);
        has["stt_failover_ack"] = serde_json::json!(false);
        assert_eq!(migrate_failover_ack(&cfg(has)), None);
    }

    #[test]
    fn candidates_respect_order_ready_and_ack() {
        use ProviderId::*;
        let base = |ack: bool| {
            cfg(
                serde_json::json!({"stt_provider": "gemini", "stt_failover_ack": ack, "stt_services": [
                {"id": "gemini", "enabled": true},
                {"id": "elevenlabs", "enabled": true}]}),
            )
        };
        let ids = |s: &Settings, r: &dyn Fn(ProviderId) -> bool| -> Vec<ProviderId> {
            candidates_with(s, r).iter().map(|c| c.id).collect()
        };
        assert_eq!(ids(&base(true), &|_| true), vec![Gemini, ElevenLabs]);
        assert_eq!(ids(&base(true), &|id| id == ElevenLabs), vec![ElevenLabs]);
        assert_eq!(ids(&base(false), &|_| true), vec![Gemini]);
        let off = cfg(
            serde_json::json!({"stt_provider": "elevenlabs", "stt_failover_ack": true, "stt_services": [
            {"id": "gemini", "enabled": false}, {"id": "elevenlabs", "enabled": true}]}),
        );
        assert_eq!(ids(&off, &|_| true), vec![ElevenLabs]);
        assert!(!candidates_with(&base(true), &|_| true)[0].model.is_empty());
    }

    #[test]
    fn unacked_unready_first_never_promotes_second_cloud() {
        let s = cfg(
            serde_json::json!({"stt_provider":"gemini", "stt_failover_ack":false,
            "stt_services":[{"id":"gemini","enabled":true},{"id":"elevenlabs","enabled":true}]}),
        );
        let ready = |id| id == ProviderId::ElevenLabs;
        assert!(candidates_with(&s, &ready).is_empty());
        for local_ready in [false, true] {
            let p = plan_with(
                &s,
                &health::Health::new(),
                chrono::Utc::now(),
                &ready,
                local_ready,
            );
            assert_eq!(p.route, ProviderId::Local);
            assert!(p.chain.is_empty());
        }
    }

    #[test]
    fn effective_route_skips_paused() {
        use ProviderId::*;
        let s = cfg(
            serde_json::json!({"stt_provider": "gemini", "stt_failover_ack": true, "stt_services": [
            {"id": "gemini", "enabled": true}, {"id": "elevenlabs", "enabled": true}]}),
        );
        let now = chrono::Utc::now();
        let h = health::Health::new();
        assert_eq!(effective_route_with(&s, &h, now, &|_| true, true), Gemini);
        let model = candidates_with(&s, &|_| true)[0].model;
        let fail =
            crate::stt::http::failure(super::failure::FailureKind::QuotaExhausted, "", false);
        h.record_failure(Gemini, model, &fail, now);
        assert_eq!(
            effective_route_with(&s, &h, now, &|_| true, true),
            ElevenLabs
        );
        // 第二家也不可用時退本機；清除暫停後回到第一家。
        h.clear_provider(Gemini);
        assert_eq!(effective_route_with(&s, &h, now, &|_| true, true), Gemini);
        assert_eq!(
            effective_route_with(&cfg(serde_json::json!({})), &h, now, &|_| true, true),
            Local
        );
    }

    #[test]
    fn unacked_paused_first_falls_to_local_not_second_cloud() {
        let s = cfg(
            serde_json::json!({"stt_provider": "gemini", "stt_failover_ack": false, "stt_services": [
            {"id": "gemini", "enabled": true}, {"id": "elevenlabs", "enabled": true}]}),
        );
        let now = chrono::Utc::now();
        let h = health::Health::new();
        let model = candidates_with(&s, &|_| true)[0].model;
        let fail =
            crate::stt::http::failure(super::failure::FailureKind::QuotaExhausted, "", false);
        h.record_failure(ProviderId::Gemini, model, &fail, now);
        assert_eq!(
            effective_route_with(&s, &h, now, &|_| true, true),
            ProviderId::Local
        );
    }

    #[test]
    fn local_route_sends_no_cloud_even_if_list_enabled() {
        // 舊的語音設定頁選「本機」只寫 stt_provider；清單內仍啟用的雲端不可收到音訊。
        let s = cfg(
            serde_json::json!({"stt_provider": "local", "stt_failover_ack": true,
            "stt_services": [{"id": "gemini", "enabled": true}, {"id": "elevenlabs", "enabled": true}]}),
        );
        assert!(candidates_with(&s, &|_| true).is_empty());
        let h = health::Health::new();
        let now = chrono::Utc::now();
        assert_eq!(
            effective_route_with(&s, &h, now, &|_| true, true),
            ProviderId::Local
        );
        for local_ready in [true, false] {
            let p = plan_with(&s, &h, now, &|_| true, local_ready);
            assert_eq!(p.route, ProviderId::Local);
            assert!(p.chain.is_empty() && !p.try_paused && !p.diverted);
            assert_eq!(p.paused_reason, None);
        }
    }

    #[test]
    fn plan_when_only_cloud_is_paused() {
        use ProviderId::ElevenLabs;
        let s = cfg(
            serde_json::json!({"stt_provider": "elevenlabs", "stt_services": [
            {"id": "elevenlabs", "enabled": true}]}),
        );
        let now = chrono::Utc::now();
        let h = health::Health::new();
        // 沒暫停：照常走雲端
        let p = plan_with(&s, &h, now, &|_| true, false);
        assert_eq!(p.route, ElevenLabs);
        assert_eq!(p.chain.len(), 1);
        assert!(!p.try_paused && !p.diverted);

        let busy = super::failure::SttFailure {
            http_status: Some(429),
            ..crate::stt::http::failure(super::failure::FailureKind::RateLimited, "", true)
        };
        let model = candidates_with(&s, &|_| true)[0].model;
        h.record_failure(ElevenLabs, model, &busy, now);
        // 本機未就緒：沒有別路可走，仍嘗試暫停中的服務
        let p = plan_with(&s, &h, now, &|_| true, false);
        assert_eq!(p.route, ElevenLabs);
        assert_eq!(
            p.chain.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![ElevenLabs]
        );
        assert!(p.try_paused && !p.diverted);
        assert_eq!(p.paused_reason, None);
        // 本機就緒：改走本機，但記得是因暫停改道（失敗時保留音訊、顯示暫停原因）
        let p = plan_with(&s, &h, now, &|_| true, true);
        assert_eq!(p.route, ProviderId::Local);
        assert!(p.chain.is_empty() && !p.try_paused && p.diverted);
        assert_eq!(
            p.paused_reason.as_deref(),
            Some("ElevenLabs 暫時忙碌，請稍後再試。")
        );
        assert_eq!(
            effective_route_with(&s, &h, now, &|_| true, true),
            ProviderId::Local
        );
    }

    #[test]
    fn plan_without_local_model_keeps_partially_paused_cloud_as_last_resort() {
        use ProviderId::{ElevenLabs, Groq};
        let s = cfg(
            serde_json::json!({"stt_provider": "elevenlabs", "stt_failover_ack": true,
            "stt_services": [{"id": "elevenlabs", "enabled": true}, {"id": "groq", "enabled": true}]}),
        );
        let now = chrono::Utc::now();
        let busy = failure::SttFailure {
            http_status: Some(429),
            ..crate::stt::http::failure(failure::FailureKind::RateLimited, "", true)
        };
        let ids = |p: &RoutePlan| p.chain.iter().map(|c| c.id).collect::<Vec<_>>();
        // 後面那家暫停：順序不變，但前面那家失敗後仍要試暫停中的那家
        let h = health::Health::new();
        h.record_failure(Groq, s.stt_model(Groq).unwrap().id, &busy, now);
        let p = plan_with(&s, &h, now, &|_| true, false);
        assert_eq!(p.route, ElevenLabs);
        assert_eq!(ids(&p), vec![ElevenLabs, Groq]);
        assert!(p.try_paused && !p.diverted);
        // 前面那家暫停：健康的先試，暫停的排到最後
        let h = health::Health::new();
        h.record_failure(ElevenLabs, s.stt_model(ElevenLabs).unwrap().id, &busy, now);
        let p = plan_with(&s, &h, now, &|_| true, false);
        assert_eq!(p.route, Groq);
        assert_eq!(ids(&p), vec![Groq, ElevenLabs]);
        assert!(p.try_paused && !p.diverted);
        // 本機就緒：維持原本做法，只跑未暫停的服務、失敗退本機
        let p = plan_with(&s, &h, now, &|_| true, true);
        assert_eq!(p.route, Groq);
        assert_eq!(ids(&p), vec![ElevenLabs, Groq]);
        assert!(!p.try_paused);
    }

    #[test]
    fn effective_route_without_local_model_still_tries_paused_cloud() {
        let s = cfg(serde_json::json!({"stt_provider":"elevenlabs",
            "stt_services":[{"id":"elevenlabs","enabled":true}]}));
        let h = health::Health::new();
        let now = chrono::Utc::now();
        h.record_failure(
            ProviderId::ElevenLabs,
            s.stt_model(ProviderId::ElevenLabs).unwrap().id,
            &crate::stt::http::failure(failure::FailureKind::Auth, "", true),
            now,
        );
        assert_eq!(
            effective_route_with(&s, &h, now, &|_| true, false),
            ProviderId::ElevenLabs
        );
    }

    #[test]
    fn first_ready_skips_disabled_and_unready_services() {
        use ProviderId::*;
        let all = |_| true;
        assert_eq!(first_ready(&[], all), Local);
        assert_eq!(
            first_ready(&[(ElevenLabs, false), (Gemini, true)], all),
            Gemini
        );
        assert_eq!(
            first_ready(&[(ElevenLabs, true), (Gemini, true)], all),
            ElevenLabs
        );
        // 啟用但缺金鑰或同意：跳過。
        assert_eq!(
            first_ready(&[(ElevenLabs, true), (Gemini, true)], |id| id == Gemini),
            Gemini
        );
        assert_eq!(first_ready(&[(ElevenLabs, true)], |_| false), Local);
    }

    #[test]
    fn prompt_without_terms() {
        assert_eq!(build_initial_prompt(&[]), None);
    }

    #[test]
    fn prompt_with_terms() {
        assert_eq!(
            build_initial_prompt(&["PyTorch".into(), "GPT".into()]),
            Some("PyTorch、GPT。".into())
        );
    }

    /// 超出預算時只能從前面丟：底層也是左截斷，尾端才是高權重位置。
    #[test]
    fn prompt_drops_from_the_front_when_over_budget() {
        let mut terms: Vec<String> = (0..300).map(|i| format!("詞彙{i}")).collect();
        terms.push("MostImportant".into());
        let prompt = build_initial_prompt(&terms).expect("應該產生 prompt");
        assert!(
            prompt.ends_with("MostImportant。"),
            "尾端必須保留最重要的詞"
        );
        assert!(!prompt.contains("詞彙0、"), "最前面的詞應該被丟掉");
        assert!(approx_tokens(&prompt) <= 223, "不可超過 Whisper 硬上限");
    }

    /// 預算內的詞一個都不能少。
    #[test]
    fn prompt_keeps_every_term_within_budget() {
        let terms: Vec<String> = (0..20).map(|i| format!("Term{i}")).collect();
        let prompt = build_initial_prompt(&terms).expect("應該產生 prompt");
        for t in &terms {
            assert!(prompt.contains(t.as_str()), "{t} 不該被丟掉");
        }
    }

    /// 尾端一筆超長的字典值不能把整個本機 prompt 清空。
    #[test]
    fn local_prompt_skips_overlong_tail_term() {
        let terms = vec!["PyTorch".to_string(), "長".repeat(119)];
        assert_eq!(build_initial_prompt(&terms), None, "未過濾時第一輪就 break");
        let terms = local_prompt_terms(terms);
        assert_eq!(build_initial_prompt(&terms), Some("PyTorch。".into()));
    }

    /// transcribe.cpp 遇到 Whisper 特殊 token 字面會拒收整個 initial_prompt。
    #[test]
    fn local_prompt_drops_whisper_special_token_literals() {
        let terms = local_prompt_terms(vec![
            "PyTorch".into(),
            "<|endoftext|>".into(),
            "a<|zh|>b".into(),
            "GPT".into(),
        ]);
        assert_eq!(terms, vec!["PyTorch".to_string(), "GPT".to_string()]);
        assert_eq!(build_initial_prompt(&terms), Some("PyTorch、GPT。".into()));
    }
}
