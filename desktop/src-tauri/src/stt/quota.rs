//! 查雲端辨識服務的剩餘額度：只送金鑰，不送音訊、不扣額度。
//!
//! 只有官方提供查詢端點的服務才查：
//! - ElevenLabs `GET /v1/user/subscription`：已用量、上限、下次重置時間（金鑰要有「使用者」權限）。
//! - Deepgram `GET /v1/projects` → `GET /v1/projects/{id}/balances`：剩餘金額（送的點數用完不會自己補）。
//!
//! 兩家都要金鑰有額外權限（ElevenLabs `user_read`、Deepgram `billing:read`），一般辨識金鑰
//! 多半沒有；查不到就只靠錯誤回應與暫停（2026-11-29 以使用者的金鑰實測兩家都回權限不足）。
//! 背景查詢不排程、不輪詢：只在打開設定頁（同一家 10 分鐘一次）與聽寫遇到額度用完時查。
//!
//! Gemini、Groq、OpenAI、Mistral 沒有可用一般金鑰查剩餘量的端點，回 `Unsupported`，
//! 改由錯誤回應與已知重置規則處理（`health.rs`）。

use chrono::{DateTime, Utc};
use serde_json::Value;
use std::time::Duration;

use super::failure::parse_lenient;
use super::http;
use super::provider::ProviderId;

const TIMEOUT: Duration = Duration::from_secs(10);
const DEEPGRAM_PROJECTS_URL: &str = "https://api.deepgram.com/v1/projects";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaUnit {
    /// ElevenLabs 點數（官方欄位名仍叫 character）。
    Credits,
    /// 美元（Deepgram 餘額）。
    Usd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaSnapshot {
    pub remaining: f64,
    /// 本期上限；只有餘額、沒有上限的服務為 None。
    pub limit: Option<f64>,
    pub unit: QuotaUnit,
    /// 下次重置；不會自己補充的額度為 None。
    pub resets_at: Option<DateTime<Utc>>,
    /// `remaining` 用完後仍可超額計費（ElevenLabs usage-based billing，且還沒到超額上限）。
    pub overage: bool,
}

impl QuotaSnapshot {
    pub fn exhausted(&self) -> bool {
        self.remaining <= 0.0 && !self.overage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaError {
    /// 這家沒有查額度的端點。
    Unsupported,
    /// 金鑰有效但沒有查詢權限（例如 ElevenLabs 金鑰沒開「使用者」權限）。
    NoPermission,
    /// 金鑰無效。
    Auth,
    /// 網路或服務暫時問題；之後再查。
    Unavailable,
    /// 回應格式看不懂。
    Unreadable,
}

pub fn supported(id: ProviderId) -> bool {
    matches!(id, ProviderId::ElevenLabs | ProviderId::Deepgram)
}

/// 查一次額度。呼叫端負責取得金鑰（只在這次執行已讀過鑰匙圈時才在背景呼叫）。
pub async fn fetch(id: ProviderId, key: &str) -> Result<QuotaSnapshot, QuotaError> {
    fetch_gated(id, key, &|| true).await
}

/// 同 `fetch`，但每送出一個請求前都問一次 `still_ok`：Deepgram 要先查專案再逐一查餘額，
/// 中途使用者撤回同意、移除服務或換金鑰，後面的請求就不再送（不只是丟掉回應）。
async fn fetch_gated(
    id: ProviderId,
    key: &str,
    still_ok: &(dyn Fn() -> bool + Sync),
) -> Result<QuotaSnapshot, QuotaError> {
    let client = http::client(TIMEOUT).map_err(|_| QuotaError::Unavailable)?;
    match id {
        ProviderId::ElevenLabs => {
            if !still_ok() {
                return Err(QuotaError::Unavailable);
            }
            fetch_elevenlabs(&client, super::elevenlabs::SUBSCRIPTION_ENDPOINT, key).await
        }
        ProviderId::Deepgram => fetch_deepgram(&client, DEEPGRAM_PROJECTS_URL, key, still_ok).await,
        _ => Err(QuotaError::Unsupported),
    }
}

/// ElevenLabs 方案用量（設定頁、連線測試與聽寫途中共用）。`endpoint` 可注入以便測試。
pub(crate) async fn fetch_elevenlabs(
    client: &http::Client,
    endpoint: &str,
    key: &str,
) -> Result<QuotaSnapshot, QuotaError> {
    let body = get(client.get(endpoint).header("xi-api-key", sensitive(key)?)).await?;
    parse_elevenlabs(&body)
}

async fn fetch_deepgram(
    client: &http::Client,
    projects_url: &str,
    key: &str,
    still_ok: &(dyn Fn() -> bool + Sync),
) -> Result<QuotaSnapshot, QuotaError> {
    let auth = sensitive(&format!("Token {key}"))?;
    if !still_ok() {
        return Err(QuotaError::Unavailable);
    }
    let projects = get(client
        .get(projects_url)
        .header(reqwest::header::AUTHORIZATION, auth.clone()))
    .await?;
    let mut total = 0.0;
    let mut found = false;
    for project in parse_deepgram_projects(&projects)? {
        if !still_ok() {
            return Err(QuotaError::Unavailable);
        }
        let url = format!("{projects_url}/{project}/balances");
        let body = get(client
            .get(url)
            .header(reqwest::header::AUTHORIZATION, auth.clone()))
        .await?;
        if let Some(amount) = parse_deepgram_balances(&body)? {
            total += amount;
            found = true;
        }
    }
    if !found {
        return Err(QuotaError::Unreadable);
    }
    Ok(QuotaSnapshot {
        remaining: total,
        limit: None,
        unit: QuotaUnit::Usd,
        resets_at: None,
        overage: false,
    })
}

/// 用鑰匙圈裡存的金鑰查（開發工具與設定頁「重新查詢」用；會讀鑰匙圈明文）。
pub async fn fetch_saved(id: ProviderId) -> Result<QuotaSnapshot, QuotaError> {
    let key = tokio::task::spawn_blocking(move || super::request_key_for_check(id))
        .await
        .map_err(|_| QuotaError::Unavailable)?
        .ok_or(QuotaError::Auth)?;
    fetch(id, &key).await
}

/// 打開設定頁時，同一家多久內查過就不再查。
const SETTINGS_MIN_AGE_SECS: i64 = 600;
/// 聽寫遇到額度用完後查重置時間：同一家 1 分鐘內只查一次。
const AFTER_FAILURE_MIN_AGE_SECS: i64 = 60;

/// 誰觸發這次查詢：決定節流間隔，以及查到「剩餘變多」時能不能解除暫停。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 使用者打開設定頁（10 分鐘節流；剩餘比上次多就解除暫停）。
    Settings,
    /// 聽寫剛被拒（1 分鐘節流；只用來得知重置時間）。
    AfterFailure,
}

/// 用這次執行已讀過的金鑰在背景查一次並記到健康狀態；沒讀過金鑰、不支援或剛查過就不查。
/// 回傳是否真的送出查詢。不排程、不輪詢：只在打開設定頁與遇到額度用完時呼叫。
pub async fn refresh(id: ProviderId, health: &super::health::Health, trigger: Trigger) -> bool {
    if !supported(id) {
        return false;
    }
    let min_age = chrono::Duration::seconds(match trigger {
        Trigger::Settings => SETTINGS_MIN_AGE_SECS,
        Trigger::AfterFailure => AFTER_FAILURE_MIN_AGE_SECS,
    });
    let Some(generation) = health.begin_quota_fetch(id, Utc::now(), min_age) else {
        return false;
    };
    // 送出前才確認：等前一家查詢時使用者可能已移除這家或撤回同意，那就連金鑰也不送。
    let key = super::cached_key(id).filter(|_| allowed(&crate::settings::Settings::load(), id));
    let Some(key) = key else {
        health.abandon_quota_fetch(id, generation);
        return false;
    };
    // 每個請求送出前都重查：金鑰沒換（世代相同）、仍同意、仍在清單且啟用。
    let still_ok = || {
        health.quota_fetch_current(id, generation)
            && allowed(&crate::settings::Settings::load(), id)
    };
    let result = fetch_gated(id, &key, &still_ok).await;
    if !still_ok() {
        // 中途撤回或換金鑰：不留這次（可能半途而廢的）結果。
        health.abandon_quota_fetch(id, generation);
    } else if trigger == Trigger::Settings {
        health.finish_settings_quota_fetch(id, generation, result, Utc::now());
    } else {
        health.finish_quota_fetch(id, generation, result, Utc::now());
    }
    true
}

/// 這家目前已啟用且同意傳送（查額度只送金鑰，仍以同意為前提）。
pub fn allowed(settings: &crate::settings::Settings, id: ProviderId) -> bool {
    supported(id)
        && settings.stt_consent_for(id)
        && settings
            .stt_services()
            .into_iter()
            .any(|(listed, enabled)| listed == id && enabled)
}

/// 聽寫有服務回「額度用完」：在背景查那家的確切重置時間（查得到就暫停到那一刻）。
pub fn refresh_after_attempts(attempts: &[super::failover::Attempt]) {
    // 單元測試不開背景網路請求。
    if cfg!(test) {
        return;
    }
    let mut ids: Vec<ProviderId> = attempts
        .iter()
        .filter(|a| {
            a.outcome == super::failure::kind_slug(super::failure::FailureKind::QuotaExhausted)
                && supported(a.id)
        })
        .map(|a| a.id)
        .collect();
    ids.dedup();
    for id in ids {
        tauri::async_runtime::spawn(async move {
            refresh(id, super::health::global(), Trigger::AfterFailure).await;
        });
    }
}

fn sensitive(value: &str) -> Result<reqwest::header::HeaderValue, QuotaError> {
    http::sensitive_header(value).ok_or(QuotaError::Auth)
}

/// 額度回應很小；邊讀邊檢查上限，異常的大回應不會先整份收進記憶體。
const MAX_BODY: usize = 256 * 1024;

async fn get(request: reqwest::RequestBuilder) -> Result<Vec<u8>, QuotaError> {
    let mut response = request.send().await.map_err(|_| QuotaError::Unavailable)?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| QuotaError::Unavailable)?
    {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(QuotaError::Unreadable);
        }
        body.extend_from_slice(&chunk);
    }
    status_error(status, &body).map_or(Ok(body), Err)
}

/// 401／403 分辨「金鑰無效」與「有效但沒有這個權限」。
fn status_error(status: u16, body: &[u8]) -> Option<QuotaError> {
    match status {
        200..=299 => None,
        401 | 403 => {
            let text = String::from_utf8_lossy(body).to_lowercase();
            Some(
                if text.contains("permission") || text.contains("scope") || status == 403 {
                    QuotaError::NoPermission
                } else {
                    QuotaError::Auth
                },
            )
        }
        _ => Some(QuotaError::Unavailable),
    }
}

/// ElevenLabs：`character_limit - character_count`；重置時間是 Unix 秒。
pub fn parse_elevenlabs(body: &[u8]) -> Result<QuotaSnapshot, QuotaError> {
    // 與聽寫被拒時的方案用量查詢共用同一個解析（`elevenlabs::parse_subscription`）。
    let sub = super::elevenlabs::parse_subscription(body).ok_or(QuotaError::Unreadable)?;
    // 上限 0 的方案看不出剩多少（聽寫路徑的 `Subscription::exhausted` 也不當成用完）。
    if sub.limit == 0 {
        return Err(QuotaError::Unreadable);
    }
    // 剩餘只算方案內的點數（超額部分會另外計費，不算「剩餘」）；開了超額計費且還沒到
    // 超額上限時不算用完，健康狀態才不會把暫停延到下個月重置。
    Ok(QuotaSnapshot {
        remaining: sub.limit.saturating_sub(sub.used) as f64,
        limit: Some(sub.limit as f64),
        unit: QuotaUnit::Credits,
        resets_at: sub.resets_at,
        overage: sub.overage != super::elevenlabs::Overage::Off && !sub.exhausted(),
    })
}

pub fn parse_deepgram_projects(body: &[u8]) -> Result<Vec<String>, QuotaError> {
    let v = parse_lenient(body).ok_or(QuotaError::Unreadable)?;
    let projects = v
        .get("projects")
        .and_then(Value::as_array)
        .ok_or(QuotaError::Unreadable)?;
    Ok(projects
        .iter()
        .filter_map(|p| p.get("project_id").and_then(Value::as_str))
        // 專案代號只會是 UUID 字元；擋掉任何會改變網址路徑的內容。
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_string)
        .collect())
}

/// 一個專案可能有多筆餘額（例如送的點數與儲值）；加總美元餘額。沒有任何美元餘額回 None。
/// `units` 是選填欄位；沒標單位的不算進美元（不知道是不是美元，就不顯示成 US$）。
pub fn parse_deepgram_balances(body: &[u8]) -> Result<Option<f64>, QuotaError> {
    let v = parse_lenient(body).ok_or(QuotaError::Unreadable)?;
    let balances = v
        .get("balances")
        .and_then(Value::as_array)
        .ok_or(QuotaError::Unreadable)?;
    let amounts: Vec<f64> = balances
        .iter()
        .filter(|b| {
            b.get("units")
                .and_then(Value::as_str)
                .is_some_and(|u| u.eq_ignore_ascii_case("usd"))
        })
        .filter_map(|b| b.get("amount").and_then(Value::as_f64))
        .collect();
    Ok((!amounts.is_empty()).then(|| amounts.iter().sum()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// 本機假伺服器：每個連線回同一份 JSON，並記下收到幾個請求。
    fn fake_deepgram(body: &'static str) -> (String, Arc<AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1/projects", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                counter.fetch_add(1, Ordering::SeqCst);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (base, hits)
    }

    #[test]
    fn deepgram_stops_before_balances_when_consent_is_withdrawn() {
        let (base, hits) = fake_deepgram(
            r#"{"projects":[{"project_id":"p1"},{"project_id":"p2"}],"balances":[]}"#,
        );
        let client = http::client(TIMEOUT).unwrap();
        let calls = AtomicUsize::new(0);
        // 第一次（查專案前）允許；查完專案清單後使用者撤回同意。
        let still_ok = || calls.fetch_add(1, Ordering::SeqCst) == 0;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = rt.block_on(fetch_deepgram(&client, &base, "k", &still_ok));
        assert_eq!(result, Err(QuotaError::Unavailable));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "只送了專案清單，沒送餘額");
    }

    #[test]
    fn oversized_elevenlabs_reply_is_cut_off_without_reading_it_all() {
        // 宣稱 10 MB、先送 300 KB 後停住：超過上限就放棄，不等整份收完、不整份收進記憶體。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/v1/user/subscription",
            listener.local_addr().unwrap()
        );
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 10000000\r\n\r\n",
            );
            let _ = s.write_all(&vec![b' '; 300_000]);
            std::thread::sleep(std::time::Duration::from_secs(3));
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let r = rt.block_on(fetch_elevenlabs(&http::client(TIMEOUT).unwrap(), &url, "k"));
        assert_eq!(r, Err(QuotaError::Unreadable));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        server.join().unwrap();
    }

    #[test]
    fn elevenlabs_zero_limit_is_unreadable_not_exhausted() {
        assert_eq!(
            parse_elevenlabs(br#"{"character_count":0,"character_limit":0}"#),
            Err(QuotaError::Unreadable)
        );
    }

    #[test]
    fn deepgram_balance_without_units_is_not_counted_as_usd() {
        assert_eq!(
            parse_deepgram_balances(br#"{"balances":[{"balance_id":"a","amount":5.0}]}"#).unwrap(),
            None
        );
        assert_eq!(
            parse_deepgram_balances(
                br#"{"balances":[{"balance_id":"a","amount":5.0},{"balance_id":"b","amount":2.5,"units":"USD"}]}"#
            )
            .unwrap(),
            Some(2.5)
        );
    }

    #[test]
    fn elevenlabs_remaining_and_reset_time() {
        let snap = parse_elevenlabs(br#"{"tier":"free","character_count":10050,"character_limit":10000,"next_character_count_reset_unix":1764892800}"#).unwrap();
        assert_eq!(snap.remaining, 0.0);
        assert!(snap.exhausted());
        assert_eq!(snap.limit, Some(10000.0));
        assert_eq!(snap.resets_at.unwrap().timestamp(), 1_764_892_800);
        let open = parse_elevenlabs(br#"{"character_count":2500,"character_limit":10000,"next_character_count_reset_unix":null}"#).unwrap();
        assert_eq!(open.remaining, 7500.0);
        assert_eq!(open.resets_at, None);
        assert_eq!(
            parse_elevenlabs(br#"{"tier":"free"}"#),
            Err(QuotaError::Unreadable)
        );
    }

    #[test]
    fn elevenlabs_usage_based_billing_is_not_exhausted() {
        // 方案點數用完但開了超額計費：剩餘照實顯示 0（方案內），但不算用完，
        // 健康狀態不會因此把暫停延到下個月重置。
        let snap = parse_elevenlabs(br#"{"character_count":12000,"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":"unlimited","next_character_count_reset_unix":1764892800}"#).unwrap();
        assert_eq!(snap.remaining, 0.0);
        assert!(!snap.exhausted());
        let capped = parse_elevenlabs(br#"{"character_count":10500,"character_limit":10000,"can_extend_character_limit":true,"max_credit_limit_extension":500}"#).unwrap();
        assert!(capped.exhausted());
    }

    #[test]
    fn deepgram_projects_and_usd_balances() {
        assert_eq!(
            parse_deepgram_projects(br#"{"projects":[{"project_id":"3fa85f64-5717-4562-b3fc-2c963f66afa6","name":"x"},{"project_id":"../evil"}]}"#).unwrap(),
            vec!["3fa85f64-5717-4562-b3fc-2c963f66afa6"]
        );
        assert_eq!(
            parse_deepgram_balances(br#"{"balances":[{"balance_id":"a","amount":18.52,"units":"usd"},{"balance_id":"b","amount":1.48,"units":"usd"}]}"#).unwrap(),
            Some(20.0)
        );
        assert_eq!(
            parse_deepgram_balances(br#"{"balances":[]}"#).unwrap(),
            None
        );
    }

    #[test]
    fn permission_errors_are_not_reported_as_bad_keys() {
        assert_eq!(status_error(401, br#"{"detail":{"status":"missing_permissions","message":"The API key you used is missing the permission user_read"}}"#), Some(QuotaError::NoPermission));
        assert_eq!(
            status_error(401, br#"{"detail":{"status":"invalid_api_key"}}"#),
            Some(QuotaError::Auth)
        );
        assert_eq!(status_error(403, b""), Some(QuotaError::NoPermission));
        assert_eq!(status_error(500, b""), Some(QuotaError::Unavailable));
        assert_eq!(status_error(200, b"{}"), None);
    }
}
