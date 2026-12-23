//! ElevenLabs Scribe v2 batch ASR. Audio stays in memory; fixed HTTPS origin,
//! no redirects/retries, bounded response, and cancellation drops the HTTP future.
use super::failure::{
    fallback_kind, kind_for_unrecognized_code, malformed_ok, parse_lenient, reply_failure,
    truncate_code, FailureKind, SttFailure,
};
use super::http::{self, client, failure};
use super::quota::{QuotaError, QuotaSnapshot};
use crate::settings::Settings;
use anyhow::Result;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const ENDPOINT: &str = "https://api.elevenlabs.io/v1/speech-to-text";
/// 單次辨識等待的硬上限（spec §4）；換手執行器的上限再往下算。
pub const HARD_CAP: Duration = super::provider::ELEVENLABS_BUDGET.hard_cap;

/// Secret retrieval belongs to a user-initiated request, never status polling.
fn request_key() -> Option<String> {
    super::ELEVENLABS_KEY.request_key()
}
/// Metadata only: requesting password bytes here can display Keychain's
/// authorization dialog after an update and freeze startup/status polling.
pub fn has_key() -> bool {
    super::ELEVENLABS_KEY.has_key()
}
/// Keep whole phrases and case. 100 avoids the provider's >100 term minimum charge.
/// 保留前 100 個（不是尾端）：ElevenLabs 的清單是「個人詞彙在前、畫面詞彙在後」，
/// 保留前段才會優先送個人字典。
/// Stricter <50 char bound follows the endpoint schema, rather than the guide's <=50.
pub fn keyterms(terms: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .iter()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| {
            !s.is_empty()
                && s.chars().count() < 50
                && s.split_whitespace().count() <= 5
                && !s.chars().any(|c| c.is_control() || "<>{}[]\\".contains(c))
        })
        .filter(|s| seen.insert(s.clone()))
        .take(super::provider::ProviderId::ElevenLabs.max_terms())
        .collect()
}
pub(crate) fn pcm(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    write_pcm(samples, &mut out);
    out
}

/// 16-bit little-endian PCM 直接寫進 `out`（呼叫端先預留容量，長錄音不重複配置與複製）。
pub(crate) fn write_pcm(samples: &[f32], out: &mut Vec<u8>) {
    for x in samples {
        let x = if x.is_finite() {
            x.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        out.extend_from_slice(&((x * 32767.0).round() as i16).to_le_bytes());
    }
}
fn form(samples: &[f32], terms: &[String], no_verbatim: bool) -> reqwest::multipart::Form {
    let audio = super::upload::encode(super::provider::ProviderId::ElevenLabs, samples, pcm);
    let mut form = reqwest::multipart::Form::new().text("model_id", "scribe_v2");
    // 原始 PCM 要告訴服務取樣格式；壓縮檔由服務自己判斷（file_format 預設 other）。
    if audio.format == super::upload::Format::Uncompressed {
        form = form.text("file_format", "pcm_s16le_16");
    }
    let filename = audio.filename("dictation.pcm");
    let file = reqwest::multipart::Part::bytes(audio.bytes).file_name(filename);
    let mut form = form
        .text("tag_audio_events", "false")
        .text("diarize", "false")
        .text("timestamps_granularity", "none")
        .text("no_verbatim", no_verbatim.to_string())
        .part("file", file);
    // Language is auto-detected; preserve English terminology in mixed speech.
    for term in keyterms(terms) {
        form = form.text("keyterms", term);
    }
    form
}
/// 使用者可見文案，依分類（而非狀態碼）決定，避免代碼與狀態不一致時文案說錯話。
fn user_message(kind: FailureKind, status: u16) -> &'static str {
    match kind {
        FailureKind::Auth => "ElevenLabs 金鑰無效或已失效，請重新設定。",
        FailureKind::QuotaExhausted => "ElevenLabs 點數已用完，請檢查方案。",
        FailureKind::Permission => {
            "ElevenLabs 金鑰缺少 Speech to Text 權限，請到 ElevenLabs 調整。"
        }
        FailureKind::RateLimited => "ElevenLabs 暫時達到使用上限，請稍後再試。",
        FailureKind::Rejected if matches!(status, 400 | 422) => {
            "ElevenLabs 拒絕這次辨識設定，請先關閉字典詞彙後重試。"
        }
        FailureKind::Transient if (500..=599).contains(&status) => {
            "ElevenLabs 暫時無法服務，請稍後再試。"
        }
        _ => "ElevenLabs 未完成辨識，請檢查服務設定後再試。",
    }
}
fn kind_for_code(code: &str) -> Option<FailureKind> {
    Some(match code {
        "insufficient_credits" | "quota_exceeded" => FailureKind::QuotaExhausted,
        "rate_limit_exceeded" | "concurrent_limit_exceeded" | "system_busy" => {
            FailureKind::RateLimited
        }
        "invalid_api_key" | "missing_api_key" | "unauthorized" => FailureKind::Auth,
        // `missing_permissions`：受限金鑰缺該端點權限時，實測回 401＋舊格式 detail.status。
        "insufficient_permissions"
        | "missing_permissions"
        | "forbidden"
        | "subscription_required" => FailureKind::Permission,
        "internal_error" | "service_unavailable" | "maintenance" => FailureKind::Transient,
        _ => return None,
    })
}
/// 依官方錯誤格式分類：先讀 `detail.code`，沒有再讀舊格式 `detail.status`；
/// 認不得的 4xx 代碼視為 Rejected，無法解析就用狀態碼退路。只留代碼字串，不留回應內容。
pub fn classify(status: u16, body: &[u8]) -> SttFailure {
    let code = parse_lenient(body)
        .as_ref()
        .and_then(|v| v.get("detail"))
        .and_then(|d| d.get("code").or_else(|| d.get("status")))
        .and_then(|c| c.as_str())
        .map(truncate_code);
    let kind = match code.as_deref().map(|c| (c, kind_for_code(c))) {
        Some((_, Some(kind))) => kind,
        Some(_) => kind_for_unrecognized_code(status),
        None => fallback_kind(status),
    };
    SttFailure {
        http_status: Some(status),
        code,
        ..failure(kind, user_message(kind, status), true)
    }
}
/// 金鑰標頭：標成 sensitive，不會出現在 HTTP 函式庫的除錯輸出；放不進標頭的金鑰送出前就擋下。
fn key_header(key: &str) -> Result<reqwest::header::HeaderValue, SttFailure> {
    http::key_usable(key, "ElevenLabs")?;
    http::sensitive_header(key).ok_or_else(|| {
        failure(
            FailureKind::Auth,
            "ElevenLabs 金鑰格式不正確，請重新貼上。",
            false,
        )
    })
}

/// 200 回應的解析：不是 JSON 或缺 `text` 都算暫時性失敗（可重試／換手）。
fn parse_success(bytes: &[u8]) -> Result<String, SttFailure> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| malformed_ok("ElevenLabs 回應格式不正確"))?;
    value
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| malformed_ok("ElevenLabs 回應缺少聽寫文字"))
}
/// 送出一次辨識請求並分類或解析回應；`endpoint` 可注入以便假伺服器測試。
#[allow(clippy::too_many_arguments)]
async fn send_to(
    client: &http::Client,
    endpoint: &str,
    key: &str,
    samples: &[f32],
    terms: &[String],
    no_verbatim: bool,
    cancel: &AtomicBool,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let request = client
        .post(endpoint)
        .header("xi-api-key", key_header(key)?)
        .multipart(form(samples, terms, no_verbatim));
    let reply = http::send_cancellable(request, "ElevenLabs", cancel, request_started).await?;
    if !(200..300).contains(&reply.status) {
        // 分類器不給 retry_after，等同直接採用 Retry-After 標頭。
        return Err(reply_failure(
            super::provider::ProviderId::ElevenLabs,
            &reply,
            classify,
            false,
        ));
    }
    parse_success(&reply.body)
}

/// 連線測試附加的提示：金鑰沒有讀取方案用量的權限。
pub const SUBSCRIPTION_PERMISSION_HINT: &str =
    "想在額度用完時看到確切的恢復日期，可以到 ElevenLabs 的金鑰設定開啟「User」的讀取權限。";

pub const SUBSCRIPTION_ENDPOINT: &str = "https://api.elevenlabs.io/v1/user/subscription";

/// 方案用量（`GET /v1/user/subscription`）：不傳音訊、不消耗額度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscription {
    pub used: u64,
    pub limit: u64,
    /// 下次額度重置時間；免費方案等可能沒有。
    pub resets_at: Option<chrono::DateTime<chrono::Utc>>,
    /// 方案點數用完後還能超額計費（usage-based billing）多少。
    pub overage: Overage,
}

/// 超額計費（官方欄位 `can_extend_character_limit`＋`max_credit_limit_extension`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overage {
    /// 沒開（或欄位缺漏、看不懂）：方案點數用完就會被拒。
    Off,
    /// 最多再超出這麼多點。
    UpTo(u64),
    Unlimited,
}

impl Subscription {
    /// 方案點數＋可超額的點數都用完（開了超額計費時，用到方案上限不算用完）。
    pub fn exhausted(&self) -> bool {
        self.limit > 0
            && match self.overage {
                Overage::Off => self.used >= self.limit,
                Overage::UpTo(extra) => self.used >= self.limit.saturating_add(extra),
                Overage::Unlimited => false,
            }
    }
}

/// 解析方案用量；欄位缺漏或格式不對回 None（呼叫端退回原本的一小時後再試）。
pub fn parse_subscription(body: &[u8]) -> Option<Subscription> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let used = v.get("character_count")?.as_u64()?;
    let limit = v.get("character_limit")?.as_u64()?;
    let resets_at = v
        .get("next_character_count_reset_unix")
        .and_then(serde_json::Value::as_i64)
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    // 「可超額」與「上限不是 0」都成立才算開了；欄位缺漏或格式不對照舊當成沒開。
    let can_extend = v
        .get("can_extend_character_limit")
        .and_then(serde_json::Value::as_bool)
        == Some(true);
    let overage = match v.get("max_credit_limit_extension") {
        _ if !can_extend => Overage::Off,
        Some(serde_json::Value::String(s)) if s == "unlimited" => Overage::Unlimited,
        Some(n) => match n.as_u64() {
            Some(0) | None => Overage::Off,
            Some(extra) => Overage::UpTo(extra),
        },
        None => Overage::Off,
    };
    Some(Subscription {
        used,
        limit,
        resets_at,
        overage,
    })
}

/// 連線測試與開發工具用：以鑰匙圈的金鑰查一次方案用量（與設定頁、聽寫途中同一條路徑）。
pub fn diagnose_subscription() -> Result<QuotaSnapshot, QuotaError> {
    let key = request_key().ok_or(QuotaError::Auth)?;
    super::http::block_on(async {
        let client = client(SUBSCRIPTION_TIMEOUT).map_err(|_| QuotaError::Unavailable)?;
        super::quota::fetch_elevenlabs(&client, SUBSCRIPTION_ENDPOINT, &key).await
    })
    .map_err(|_| QuotaError::Unavailable)?
}

/// 額度用完時，依方案用量把暫停延到真正的重置時間（只延長、不縮短）。
fn quota_retry_after(
    snapshot: Option<&QuotaSnapshot>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<Duration> {
    let snapshot = snapshot.filter(|s| s.exhausted())?;
    (snapshot.resets_at? - now).to_std().ok()
}

/// 聽寫途中查方案用量最多等多久：查不到就照原本的暫停規則，不拖住這次聽寫。
const SUBSCRIPTION_TIMEOUT: Duration = Duration::from_secs(5);

/// 聽寫途中查方案用量：最多等 `limit`、可隨時取消（含 App 關閉）。結果記進額度快取，
/// 背景「被拒後再查一次」就在 1 分鐘節流內，不再重查。沒時間查或被取消回 None。
async fn lookup_subscription(
    endpoint: &str,
    key: &str,
    limit: Duration,
    cancel: &AtomicBool,
    health: &super::health::Health,
) -> Option<Result<QuotaSnapshot, QuotaError>> {
    use super::provider::ProviderId::ElevenLabs;
    if limit.is_zero() {
        return None;
    }
    // 先拿世代：查到一半換金鑰的話結果作廢；另一個查詢進行中就只用結果、不寫快取。
    let generation =
        health.begin_quota_fetch(ElevenLabs, chrono::Utc::now(), chrono::Duration::zero());
    let result = match client(limit) {
        Ok(client) => {
            http::until_cancelled(
                super::quota::fetch_elevenlabs(&client, endpoint, key),
                cancel,
            )
            .await
        }
        Err(_) => None,
    };
    if let Some(generation) = generation {
        match &result {
            Some(r) => {
                health.finish_quota_fetch(ElevenLabs, generation, r.clone(), chrono::Utc::now())
            }
            None => health.abandon_quota_fetch(ElevenLabs, generation),
        }
    }
    result
}

pub fn transcribe_timed(
    samples: &[f32],
    terms: &[String],
    settings: &Settings,
    cancel: &AtomicBool,
    timeout: Duration,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let key = super::request_key_to_send(
        super::provider::ProviderId::ElevenLabs,
        settings,
        cancel,
        NO_CONSENT,
        NO_KEY,
    )?;
    let health = super::health::global();
    let probing =
        health.quota_pause_expired(super::provider::ProviderId::ElevenLabs, chrono::Utc::now());
    http::run_blocking(|| {
        attempt(
            (ENDPOINT, SUBSCRIPTION_ENDPOINT),
            &key,
            samples,
            terms,
            settings.stt_no_verbatim(),
            probing,
            health,
            cancel,
            (timeout, SUBSCRIPTION_TIMEOUT),
            request_started,
        )
    })
}

/// 一次辨識嘗試。`(speech, subscription)` 端點與 `(整次上限, 查方案用量上限)` 可注入以便測試。
/// 查方案用量的時間算在這次嘗試的上限內：送音訊時只給剩下的時間。
#[allow(clippy::too_many_arguments)]
async fn attempt(
    (speech, subscription): (&str, &str),
    key: &str,
    samples: &[f32],
    terms: &[String],
    no_verbatim: bool,
    probing: bool,
    health: &super::health::Health,
    cancel: &AtomicBool,
    (timeout, lookup_cap): (Duration, Duration),
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let started = Instant::now();
    let left = || timeout.saturating_sub(started.elapsed());
    let mut looked_up = false;
    // 額度用完的暫停剛結束：先查方案用量，確定恢復了才送音訊，不拿錄音去試。
    if probing {
        let snapshot =
            lookup_subscription(subscription, key, lookup_cap.min(left()), cancel, health).await;
        if cancel.load(Ordering::SeqCst) || crate::SHUTTING_DOWN.load(Ordering::SeqCst) {
            return Err(http::cancelled(false));
        }
        let snapshot = snapshot.and_then(Result::ok);
        if let Some(wait) = quota_retry_after(snapshot.as_ref(), chrono::Utc::now()) {
            let mut f = failure(
                FailureKind::QuotaExhausted,
                user_message(FailureKind::QuotaExhausted, 401),
                false,
            );
            f.account_wide = true;
            f.retry_after = Some(wait);
            f.reset_known = true;
            return Err(f);
        }
        looked_up = true;
    }
    let remaining = left();
    if remaining.is_zero() {
        return Err(failure(
            FailureKind::Timeout,
            "ElevenLabs 回應逾時，請檢查網路後再試。",
            false,
        ));
    }
    let client =
        client(remaining).map_err(|_| failure(FailureKind::Transient, "無法建立連線", false))?;
    let result = send_to(
        &client,
        speech,
        key,
        samples,
        terms,
        no_verbatim,
        cancel,
        request_started,
    )
    .await;
    // 額度用完：查方案用量，把暫停延到真正的重置時間，設定頁才能寫「幾號恢復」。
    // 剛才試探時已查過就不再查；只用這次嘗試剩下的時間，沒時間就交給背景再查。
    match result {
        Err(mut f) if f.kind == FailureKind::QuotaExhausted && !looked_up => {
            let snapshot =
                lookup_subscription(subscription, key, lookup_cap.min(left()), cancel, health)
                    .await
                    .and_then(Result::ok);
            if let Some(wait) = quota_retry_after(snapshot.as_ref(), chrono::Utc::now()) {
                f.retry_after = Some(wait);
                f.reset_known = true;
            }
            Err(f)
        }
        other => other,
    }
}

/// 送出前檢查（`stt::request_key_to_send`）的文案：尚未同意外送、讀不到鑰匙圈金鑰。
const NO_CONSENT: &str = "尚未同意把音訊送到 ElevenLabs，請前往辨識服務設定。";
const NO_KEY: &str = "無法讀取 ElevenLabs 金鑰，請確認 macOS 鑰匙圈授權。";

#[cfg(test)]
async fn send(
    client: &http::Client,
    endpoint: &str,
    key: &str,
    samples: &[f32],
    terms: &[String],
    no_verbatim: bool,
) -> Result<String, SttFailure> {
    let cancel = AtomicBool::new(false);
    send_to(
        client,
        endpoint,
        key,
        samples,
        terms,
        no_verbatim,
        &cancel,
        &mut None,
    )
    .await
}

#[cfg(test)]
async fn send_cancellable(
    client: &http::Client,
    endpoint: &str,
    key: &str,
    samples: &[f32],
    terms: &[String],
    no_verbatim: bool,
    cancel: &AtomicBool,
) -> Result<String, SttFailure> {
    send_to(
        client,
        endpoint,
        key,
        samples,
        terms,
        no_verbatim,
        cancel,
        &mut None,
    )
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn subscription_parses_usage_and_reset_time() {
        let s = parse_subscription(br#"{"tier":"free","character_count":10000,"character_limit":10000,"next_character_count_reset_unix":1767225600,"status":"free"}"#).unwrap();
        assert!(s.exhausted());
        assert_eq!(s.resets_at.unwrap().timestamp(), 1_767_225_600);
        let open = parse_subscription(br#"{"character_count":10,"character_limit":10000,"next_character_count_reset_unix":null}"#).unwrap();
        assert!(!open.exhausted() && open.resets_at.is_none());
        assert_eq!(parse_subscription(b"not json"), None);
        assert_eq!(
            parse_subscription(br#"{"character_count":"x","character_limit":1}"#),
            None
        );
    }

    #[test]
    fn usage_based_billing_is_not_exhausted_at_the_plan_limit() {
        // 官方 GET /v1/user/subscription：`can_extend_character_limit`＝可超額計費，
        // `max_credit_limit_extension` 是可超出的點數（"unlimited"＝不設上限，0＝沒開）。
        // 開了超額計費，方案點數用完仍可辨識，不可當成用完、暫停到下個月重置。
        let unlimited = parse_subscription(br#"{"character_count":12000,"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":"unlimited","next_character_count_reset_unix":1767225600}"#).unwrap();
        assert!(!unlimited.exhausted());
        let now = chrono::DateTime::from_timestamp(1_767_000_000, 0).unwrap();
        let snapshot = crate::stt::quota::parse_elevenlabs(br#"{"character_count":12000,"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":"unlimited","next_character_count_reset_unix":1767225600}"#).unwrap();
        assert_eq!(quota_retry_after(Some(&snapshot), now), None);
        let capped = |used: u64| {
            parse_subscription(format!(r#"{{"character_count":{used},"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":500}}"#).as_bytes()).unwrap()
        };
        assert!(!capped(10_400).exhausted());
        assert!(capped(10_500).exhausted());
        // 沒有超額資格、上限 0 或欄位缺漏：照舊在方案上限就算用完。
        for body in [
            r#"{"character_count":10000,"character_limit":10000,"can_extend_character_limit":false,"max_credit_limit_extension":"unlimited"}"#,
            r#"{"character_count":10000,"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":0}"#,
            r#"{"character_count":10000,"character_limit":10000}"#,
        ] {
            assert!(
                parse_subscription(body.as_bytes()).unwrap().exhausted(),
                "{body}"
            );
        }
    }

    #[test]
    fn quota_wait_uses_reset_time_only_when_exhausted_and_in_future() {
        let now = chrono::DateTime::from_timestamp(1_767_000_000, 0).unwrap();
        let sub = |used: u64, reset: Option<i64>| {
            let reset = reset.map_or("null".to_string(), |t| t.to_string());
            crate::stt::quota::parse_elevenlabs(
                format!(r#"{{"character_count":{used},"character_limit":100,"next_character_count_reset_unix":{reset}}}"#)
                    .as_bytes(),
            )
            .unwrap()
        };
        assert_eq!(
            quota_retry_after(Some(&sub(100, Some(1_767_000_600))), now),
            Some(Duration::from_secs(600))
        );
        // 還有額度、沒有重置時間、重置時間已過、查不到：都不改，照原本一小時後再試。
        assert_eq!(
            quota_retry_after(Some(&sub(50, Some(1_767_000_600))), now),
            None
        );
        assert_eq!(quota_retry_after(Some(&sub(100, None)), now), None);
        assert_eq!(
            quota_retry_after(Some(&sub(100, Some(1_766_000_000))), now),
            None
        );
        assert_eq!(quota_retry_after(None, now), None);
    }

    use super::*;

    /// 假伺服器：依序接受連線；查方案用量（GET）照 `sub` 回應或停住不回，
    /// 辨識（POST）收完請求後等 `speech_delay` 再回 `speech`。回傳兩個端點與收到的請求行。
    fn two_endpoint_server(
        sub: Option<&'static str>,
        speech: &'static str,
        speech_delay: Duration,
    ) -> (
        (String, String),
        std::sync::mpsc::Receiver<String>,
        std::sync::Arc<AtomicBool>,
    ) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                let Ok((mut s, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let tx = tx.clone();
                let stop = stop_flag.clone();
                std::thread::spawn(move || {
                    let mut data = Vec::new();
                    let mut buf = [0u8; 8192];
                    loop {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        data.extend_from_slice(&buf[..n]);
                        if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&data[..p]).to_lowercase();
                            let len = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length: "))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if data.len() >= p + 4 + len {
                                break;
                            }
                        }
                    }
                    let line = String::from_utf8_lossy(&data)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    let _ = tx.send(line.clone());
                    let reply = |body: &str, status: &str| {
                        format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    };
                    if line.starts_with("GET") {
                        match sub {
                            Some(body) => {
                                let _ = s.write_all(reply(body, "200 OK").as_bytes());
                            }
                            // 停住不回：直到測試結束。
                            None => {
                                while !stop.load(Ordering::SeqCst) {
                                    std::thread::sleep(Duration::from_millis(10));
                                }
                            }
                        }
                    } else {
                        std::thread::sleep(speech_delay);
                        let status = if speech.contains("quota_exceeded") {
                            "429 Too Many Requests"
                        } else {
                            "200 OK"
                        };
                        let _ = s.write_all(reply(speech, status).as_bytes());
                    }
                });
            }
        });
        (
            (
                format!("{base}/v1/user/subscription"),
                format!("{base}/v1/speech-to-text"),
            ),
            rx,
            stop,
        )
    }

    fn run_attempt(
        (sub, speech): &(String, String),
        probing: bool,
        health: &crate::stt::health::Health,
        cancel: &AtomicBool,
        budgets: (Duration, Duration),
    ) -> Result<String, SttFailure> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(attempt(
                (speech, sub),
                "fake",
                &[0.5; 160],
                &[],
                true,
                probing,
                health,
                cancel,
                budgets,
                &mut None,
            ))
    }

    #[test]
    fn stuck_subscription_lookup_is_cancellable_and_sends_no_audio() {
        // 試探時查方案用量卡住：按 Esc 要馬上停，不能等查詢（原本最多跟著整次上限等 90 秒）。
        let (urls, rx, stop) = two_endpoint_server(None, r#"{"text":"x"}"#, Duration::ZERO);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let f = run_attempt(
            &urls,
            true,
            &crate::stt::health::Health::new(),
            &cancel,
            (Duration::from_secs(30), Duration::from_secs(20)),
        )
        .unwrap_err();
        stop.store(true, Ordering::SeqCst);
        canceller.join().unwrap();
        assert_eq!((f.kind, f.sent), (FailureKind::Cancelled, false));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        let lines: Vec<String> = rx.try_iter().collect();
        assert!(lines.iter().all(|l| l.starts_with("GET")), "{lines:?}");
    }

    #[test]
    fn subscription_lookup_time_comes_out_of_the_attempt_budget() {
        // 查方案用量最多等 0.8 秒（卡住到逾時），整次上限 2 秒：送音訊只剩約 1.2 秒，
        // 辨識要 1.5 秒才回 → 逾時（原本送音訊還會再給滿 2 秒，換手的時間預算被吃掉）。
        let (urls, _rx, stop) =
            two_endpoint_server(None, r#"{"text":"x"}"#, Duration::from_millis(1500));
        let started = Instant::now();
        let f = run_attempt(
            &urls,
            true,
            &crate::stt::health::Health::new(),
            &AtomicBool::new(false),
            (Duration::from_secs(2), Duration::from_millis(800)),
        )
        .unwrap_err();
        stop.store(true, Ordering::SeqCst);
        assert_eq!(f.kind, FailureKind::Timeout);
        assert!(
            started.elapsed() < Duration::from_millis(2400),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn quota_lookup_after_rejection_is_cached_so_background_refresh_skips() {
        // 被拒當下查到的方案用量要寫進額度快取：背景「被拒後再查一次」在 1 分鐘節流內不再重查。
        let (urls, rx, stop) = two_endpoint_server(
            Some(
                r#"{"character_count":10000,"character_limit":10000,"next_character_count_reset_unix":4102444800}"#,
            ),
            r#"{"detail":{"code":"quota_exceeded"}}"#,
            Duration::ZERO,
        );
        let health = crate::stt::health::Health::new();
        let f = run_attempt(
            &urls,
            false,
            &health,
            &AtomicBool::new(false),
            (Duration::from_secs(10), Duration::from_secs(5)),
        )
        .unwrap_err();
        stop.store(true, Ordering::SeqCst);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(f.reset_known && f.retry_after.is_some());
        let state = health
            .quota_state(crate::stt::provider::ProviderId::ElevenLabs)
            .expect("查到的結果要記進快取");
        assert!(state.result.unwrap().exhausted());
        assert_eq!(
            health.begin_quota_fetch(
                crate::stt::provider::ProviderId::ElevenLabs,
                chrono::Utc::now(),
                chrono::Duration::seconds(60)
            ),
            None,
            "1 分鐘內不再重查"
        );
        let lines: Vec<String> = rx.try_iter().collect();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("GET")).count(),
            1,
            "{lines:?}"
        );
    }

    #[test]
    fn api_key_header_is_marked_sensitive() {
        // 標成 sensitive 的標頭不會出現在 reqwest／hyper 的除錯輸出與記錄裡。
        assert!(key_header("fake-key").unwrap().is_sensitive());
        // 放不進 HTTP 標頭的金鑰：送出前就擋下，音訊未送出。
        let f = key_header("金鑰").unwrap_err();
        assert_eq!((f.kind, f.sent), (FailureKind::Auth, false));
    }

    #[test]
    fn disconnect_after_full_upload_is_sent() {
        let (url, rx, handle) = mock_server("", "", Duration::ZERO);
        let f = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &url,
                "fake",
                &[0.5; 160],
                &[],
                false,
            ))
            .unwrap_err();
        assert!(rx.recv().unwrap().contains("audio.ogg"));
        handle.join().unwrap();
        assert_eq!(f.kind, FailureKind::Transient);
        assert!(f.sent, "response loss cannot prove audio was not received");
    }

    #[test]
    fn preserves_phrases_case_and_filters_provider_limits() {
        let terms = vec![
            "Federated Learning".into(),
            "non-IID".into(),
            "FedAvg".into(),
            "mAP".into(),
            "MAP".into(),
            "FedAvg".into(),
            "a b c d e f".into(),
            "bad<term>".into(),
            "x".repeat(50),
        ];
        assert_eq!(
            keyterms(&terms),
            vec!["Federated Learning", "non-IID", "FedAvg", "mAP", "MAP"]
        );
        assert_eq!(
            keyterms(&(0..150).map(|n| format!("Term{n}")).collect::<Vec<_>>()).len(),
            100
        );
    }
    #[test]
    fn pcm_is_little_endian_bounded_and_finite() {
        assert_eq!(
            pcm(&[0.0, 1.0, -2.0, f32::NAN]),
            [0, 0, 255, 127, 1, 128, 0, 0]
        );
    }
    #[test]
    fn defaults_do_not_authorize_audio_egress() {
        let cfg = Settings {
            raw: crate::settings::default_config(),
        };
        assert!(!cfg.cloud_stt());
        assert!(!cfg.stt_consent_for(super::super::provider::ProviderId::ElevenLabs));
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            transcribe_timed(&[], &[], &cfg, &cancelled, HARD_CAP, &mut None)
                .unwrap_err()
                .to_string(),
            "已取消"
        );
    }
    #[test]
    fn error_copy_never_contains_provider_payload_or_key() {
        assert!(classify(401, b"").user_message.contains("金鑰"));
        assert!(classify(429, b"").user_message.contains("上限"));
    }
    fn mock_server(
        status: &str,
        body: &str,
        delay: Duration,
    ) -> (
        String,
        std::sync::mpsc::Receiver<String>,
        std::thread::JoinHandle<()>,
    ) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!(
            "http://{}/v1/speech-to-text",
            listener.local_addr().unwrap()
        );
        let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let (tx, rx) = std::sync::mpsc::channel();
        let status_is_empty = status.is_empty();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let count = stream.read(&mut buf).unwrap();
                if count == 0 {
                    break;
                }
                bytes.extend_from_slice(&buf[..count]);
                if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length: ")
                                .and_then(|v| v.parse::<usize>().ok())
                        })
                        .unwrap();
                    if bytes.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
            std::thread::sleep(delay);
            if !status_is_empty {
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (endpoint, rx, handle)
    }
    #[test]
    fn http_contract_uses_scribe_v2_pcm_and_whole_phrase_keyterms() {
        let (url, rx, handle) = mock_server(
            "200 OK",
            r#"{"text":"我們用 FedAvg 跑實驗"}"#,
            Duration::ZERO,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let text = rt
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &url,
                "fake-test-key",
                &[0.5; 160],
                &["Federated Learning".into(), "FedAvg".into()],
                true,
            ))
            .unwrap();
        assert_eq!(text, "我們用 FedAvg 跑實驗");
        let request = rx.recv().unwrap();
        assert!(request.starts_with("POST /v1/speech-to-text HTTP/1.1"));
        assert!(request.contains("xi-api-key: fake-test-key"));
        assert!(request.contains("scribe_v2"));
        // 送 Ogg Opus：不帶 PCM 專用的 file_format。
        assert!(!request.contains("pcm_s16le_16"));
        assert!(request.contains(r#"filename="audio.ogg""#));
        assert!(request.contains("Federated Learning"));
        assert_eq!(request.matches("name=\"keyterms\"").count(), 2);
        assert!(!request.contains("name=\"language_code\""));
        assert!(request.contains("name=\"no_verbatim\"\r\n\r\ntrue\r\n"));
        assert!(!request.contains("transcript_edit"));
        handle.join().unwrap();
    }
    #[test]
    fn no_verbatim_can_be_disabled_without_enabling_transcript_editing() {
        let (url, rx, handle) = mock_server("200 OK", r#"{"text":"嗯，測試"}"#, Duration::ZERO);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let text = rt
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &url,
                "fake",
                &[0.5; 160],
                &[],
                false,
            ))
            .unwrap();
        assert_eq!(text, "嗯，測試");
        let request = rx.recv().unwrap();
        assert!(request.contains("name=\"no_verbatim\"\r\n\r\nfalse\r\n"));
        assert!(!request.contains("transcript_edit"));
        handle.join().unwrap();
    }

    #[test]
    fn http_auth_failure_does_not_echo_private_provider_body() {
        let (url, _, handle) = mock_server(
            "401 Unauthorized",
            r#"{"detail":"secret transcript and key"}"#,
            Duration::ZERO,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = rt
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &url,
                "fake",
                &[0.5; 160],
                &[],
                true,
            ))
            .unwrap_err()
            .to_string();
        assert!(error.contains("金鑰無效"));
        assert!(!error.contains("secret"));
        handle.join().unwrap();
    }
    #[test]
    fn in_flight_cancel_returns_before_slow_response() {
        let (url, rx, handle) =
            mock_server("200 OK", r#"{"text":"late"}"#, Duration::from_millis(500));
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let canceller = std::thread::spawn(move || {
            rx.recv().unwrap();
            flag.store(true, Ordering::SeqCst);
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let error = rt
            .block_on(send_cancellable(
                &client(HARD_CAP).unwrap(),
                &url,
                "fake",
                &[0.5; 160],
                &[],
                true,
                &cancel,
            ))
            .unwrap_err()
            .to_string();
        assert_eq!(error, "已取消");
        assert!(started.elapsed() < Duration::from_millis(450));
        canceller.join().unwrap();
        handle.join().unwrap();
    }
    fn detail(code: &str) -> Vec<u8> {
        format!(r#"{{"detail":{{"type":"x","code":"{code}","message":"m"}}}}"#).into_bytes()
    }
    #[test]
    fn classifies_documented_error_bodies() {
        use FailureKind::*;
        let cases: [(u16, &str, FailureKind); 14] = [
            (402, "insufficient_credits", QuotaExhausted),
            (429, "quota_exceeded", QuotaExhausted),
            (429, "rate_limit_exceeded", RateLimited),
            (429, "concurrent_limit_exceeded", RateLimited),
            (503, "system_busy", RateLimited),
            (401, "invalid_api_key", Auth),
            (401, "missing_api_key", Auth),
            (401, "unauthorized", Auth),
            (403, "insufficient_permissions", Permission),
            (403, "forbidden", Permission),
            (402, "subscription_required", Permission),
            (500, "internal_error", Transient),
            (503, "service_unavailable", Transient),
            (422, "invalid_parameters", Rejected),
        ];
        for (status, code, kind) in cases {
            let f = classify(status, &detail(code));
            assert_eq!(f.kind, kind, "{code}");
            assert_eq!(f.code.as_deref(), Some(code));
            assert_eq!(f.http_status, Some(status));
            assert!(f.sent);
        }
        assert_eq!(classify(502, &detail("maintenance")).kind, Transient);
    }
    #[test]
    fn legacy_status_missing_permissions_is_permission() {
        // 受限金鑰沒開該端點權限時，實測回 401 的舊格式 detail.status（見 quota.rs 的同格式測試）。
        let f = classify(
            401,
            br#"{"detail":{"status":"missing_permissions","message":"The API key you used is missing the permission speech_to_text to execute this operation."}}"#,
        );
        assert_eq!(f.kind, FailureKind::Permission);
        assert!(
            f.user_message.contains("Speech to Text"),
            "{}",
            f.user_message
        );
    }
    #[test]
    fn legacy_status_quota_exceeded_is_quota() {
        let f = classify(401, br#"{"detail":{"status":"quota_exceeded"}}"#);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert_eq!(f.user_message, "ElevenLabs 點數已用完，請檢查方案。");
    }
    #[test]
    fn unparseable_body_uses_status_fallback() {
        assert_eq!(classify(429, b"oops").kind, FailureKind::RateLimited);
        assert_eq!(classify(502, b"").kind, FailureKind::Transient);
        // 純字串 detail、純量 JSON 不可 panic
        assert_eq!(classify(401, br#"{"detail":"x"}"#).kind, FailureKind::Auth);
        assert_eq!(classify(500, b"42").kind, FailureKind::Transient);
        assert_eq!(classify(418, &detail("weird")).kind, FailureKind::Rejected);
    }
    #[test]
    fn permission_and_quota_messages_are_distinct() {
        assert_eq!(
            classify(403, b"").user_message,
            "ElevenLabs 金鑰缺少 Speech to Text 權限，請到 ElevenLabs 調整。"
        );
        assert_eq!(
            classify(402, b"").user_message,
            "ElevenLabs 點數已用完，請檢查方案。"
        );
    }
    #[test]
    fn ok_status_with_html_is_transient() {
        let f = parse_success(b"<html>").unwrap_err();
        assert_eq!(f.kind, FailureKind::Transient);
        let f = parse_success(br#"{"nope":1}"#).unwrap_err();
        assert_eq!(f.kind, FailureKind::Transient);
        assert_eq!(
            parse_success(r#"{"text":" 嗨 "}"#.as_bytes()).unwrap(),
            "嗨"
        );
    }
    #[test]
    fn slow_response_times_out_as_sent_timeout() {
        let (url, _rx, handle) =
            mock_server("200 OK", r#"{"text":"x"}"#, Duration::from_millis(600));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let f = rt
            .block_on(send(
                &client(Duration::from_millis(150)).unwrap(),
                &url,
                "fake",
                &[0.5; 160],
                &[],
                true,
            ))
            .unwrap_err();
        assert_eq!(f.kind, FailureKind::Timeout);
        assert!(f.sent);
        handle.join().unwrap();
    }
    #[test]
    fn refused_connection_is_unsent_transient() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let f = rt
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &format!("http://127.0.0.1:{port}/v1/speech-to-text"),
                "fake",
                &[0.5; 160],
                &[],
                true,
            ))
            .unwrap_err();
        assert_eq!(f.kind, FailureKind::Transient);
        assert!(!f.sent);
    }
    #[test]
    fn connect_phase_timeout_is_unsent() {
        // 不可路由位址＋極短連線逾時；環境若直接回報網路不可達也走同一條連線失敗路徑。
        let client = http::Client::custom(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(100))
                .build()
                .unwrap(),
            HARD_CAP,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let f = rt
            .block_on(send(
                &client,
                "http://10.255.255.1/v1/speech-to-text",
                "fake",
                &[0.5; 160],
                &[],
                true,
            ))
            .unwrap_err();
        assert!(
            matches!(f.kind, FailureKind::Unreachable | FailureKind::Transient),
            "{:?}",
            f.kind
        );
        assert!(!f.sent);
    }
    #[test]
    fn http_429_body_is_classified_over_the_wire() {
        let (url, _rx, handle) = mock_server(
            "429 Too Many Requests",
            r#"{"detail":{"code":"rate_limit_exceeded"}}"#,
            Duration::ZERO,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let f = rt
            .block_on(send(
                &client(HARD_CAP).unwrap(),
                &url,
                "k",
                &[0.5; 160],
                &[],
                true,
            ))
            .unwrap_err();
        assert_eq!(f.kind, FailureKind::RateLimited);
        handle.join().unwrap();
    }
    #[test]
    fn cancellation_maps_to_cancelled_kind() {
        let cancelled = AtomicBool::new(true);
        let cfg = Settings {
            raw: crate::settings::default_config(),
        };
        assert_eq!(
            transcribe_timed(&[], &[], &cfg, &cancelled, HARD_CAP, &mut None)
                .unwrap_err()
                .kind,
            FailureKind::Cancelled
        );
    }

    #[test]
    fn keychain_read_failure_is_not_auth() {
        // 鑰匙圈讀不到不代表金鑰無效：不可暫停服務、音訊未送出
        let _keychain = crate::secrets::tests::reset();
        let consented = Settings {
            raw: serde_json::json!({"elevenlabs_consent": true})
                .as_object()
                .cloned()
                .unwrap(),
        };
        let f = crate::stt::request_key_to_send(
            crate::stt::provider::ProviderId::ElevenLabs,
            &consented,
            &AtomicBool::new(false),
            NO_CONSENT,
            NO_KEY,
        )
        .unwrap_err();
        assert_eq!(f.kind, FailureKind::Rejected);
        assert!(!f.sent);
    }

    #[test]
    fn consent_alone_gates_egress_regardless_of_route() {
        // 換手時本服務可能不是 stt_provider 指向的第一家：只看本服務的同意
        let with = |raw: serde_json::Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        let consent_gate = |settings: &Settings| {
            crate::stt::send_gate(
                crate::stt::provider::ProviderId::ElevenLabs,
                settings,
                &AtomicBool::new(false),
                NO_CONSENT,
            )
        };
        assert!(consent_gate(&with(
            serde_json::json!({"stt_provider": "gemini", "elevenlabs_consent": true})
        ))
        .is_ok());
        let f = consent_gate(&with(
            serde_json::json!({"stt_provider": "gemini", "elevenlabs_consent": false}),
        ))
        .unwrap_err();
        assert_eq!((f.kind, f.sent), (FailureKind::Permission, false));
    }
}
