//! STT 共用失敗型別與退路分類（spec §3）。各服務的分類器產生 `SttFailure`，
//! 換手執行器只看 `kind` 決定重試、暫停或換下一家。

use super::http::{failure, HttpReply};
use super::provider::ProviderId;
use std::fmt;
use std::time::Duration;

/// 失敗分類。`Timeout` 與 `Transient` 分開：逾時不重試，其餘忙碌／故障會重試一次。
/// `Unreachable` 是連線階段逾時（尚未連上、音訊未送出）：網路多半整個不通，
/// 執行器不重試、也不再試其他雲端，直接改用本機。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    QuotaExhausted,
    RateLimited,
    Auth,
    Permission,
    Transient,
    Unreachable,
    Timeout,
    Rejected,
    Cancelled,
}

/// 一次辨識失敗的 metadata；不含音訊、轉錄文字或金鑰。
#[derive(Debug, Clone)]
pub struct SttFailure {
    pub kind: FailureKind,
    pub http_status: Option<u16>,
    /// 服務回報的錯誤代碼字串（僅代碼，不含完整回應）。
    pub code: Option<String>,
    pub retry_after: Option<Duration>,
    /// 額度用完是否屬於整個帳號（所有模型共用），為真時暫停整家服務。
    pub account_wide: bool,
    pub user_message: String,
    /// 音訊是否已送出（資料收據依此記錄）。
    pub sent: bool,
    /// `retry_after` 是查到的真正額度重置時間（例如 ElevenLabs 方案用量），
    /// 設定頁寫「幾點恢復」而不是「幾點再試」。
    pub reset_known: bool,
}

impl fmt::Display for SttFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message)
    }
}

impl std::error::Error for SttFailure {}

/// HTTP 狀態碼的通用退路分類（spec §3.3 表）；未列出的狀態一律視為暫時性。
pub fn fallback_kind(status: u16) -> FailureKind {
    match status {
        401 => FailureKind::Auth,
        402 => FailureKind::QuotaExhausted,
        403 => FailureKind::Permission,
        429 => FailureKind::RateLimited,
        400 | 404 | 413 | 422 => FailureKind::Rejected,
        _ => FailureKind::Transient,
    }
}

/// 歷史 `stt_attempts.outcome` 用的穩定字串。
pub fn kind_slug(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::QuotaExhausted => "quota_exhausted",
        FailureKind::RateLimited => "rate_limited",
        FailureKind::Auth => "auth",
        FailureKind::Permission => "permission",
        FailureKind::Transient => "transient",
        FailureKind::Unreachable => "unreachable",
        FailureKind::Timeout => "timeout",
        FailureKind::Rejected => "rejected",
        FailureKind::Cancelled => "cancelled",
    }
}

/// 寬鬆解析錯誤回應：物件原樣回傳；最外層是陣列取第一個元素；非 JSON 回 None。
pub fn parse_lenient(body: &[u8]) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    match v {
        serde_json::Value::Array(mut a) if !a.is_empty() => Some(a.swap_remove(0)),
        serde_json::Value::Array(_) => None,
        other => Some(other),
    }
}

/// 非 2xx 回應：用服務自己的分類器分類，分類器沒給 `retry_after` 時補上 Retry-After 標頭；
/// `promote` 為真時再把長 Retry-After 的限流升級為額度用完（見 `promote_long_retry_after`）。
pub fn reply_failure(
    id: ProviderId,
    reply: &HttpReply,
    classify: impl FnOnce(u16, &[u8]) -> SttFailure,
    promote: bool,
) -> SttFailure {
    let mut f = with_retry_after(classify(reply.status, &reply.body), reply.retry_after);
    if promote {
        promote_long_retry_after(&mut f, id);
    }
    f
}

/// 分類器沒給 `retry_after` 時採用 Retry-After 標頭的值。
pub fn with_retry_after(mut f: SttFailure, header: Option<Duration>) -> SttFailure {
    f.retry_after = f.retry_after.or(header);
    f
}

/// 429 帶超過 60 秒的 Retry-After 代表額度用完而非瞬間限流：升級為 QuotaExhausted（非整家）。
/// 分類函式看不到標頭，所以由送出流程補上 `retry_after` 後呼叫這裡。
pub(crate) fn promote_long_retry_after(f: &mut SttFailure, id: ProviderId) {
    if f.kind == FailureKind::RateLimited
        && f.retry_after.is_some_and(|d| d > Duration::from_secs(60))
    {
        f.kind = FailureKind::QuotaExhausted;
        f.user_message = if id == ProviderId::Groq {
            "Groq 今日免費額度已用完。".into()
        } else {
            format!("{} 額度已用完。", id.info().display_name)
        };
    }
}

/// 200 回應但本文格式不對：算暫時性失敗（可重試／換手），音訊已送出。
pub fn malformed_ok(message: &str) -> SttFailure {
    SttFailure {
        http_status: Some(200),
        ..failure(FailureKind::Transient, message, true)
    }
}

/// 錯誤代碼只留前 64 字。
pub fn truncate_code(code: &str) -> String {
    code.chars().take(64).collect()
}

/// 從錯誤本文（已解析）依序找第一個是代碼的欄位（只取代碼，不保留訊息內容）。
/// 代碼可能是字串或數字（Mistral 的 "1500"／1500）；字串截 64 字。
pub fn code_at(v: Option<&serde_json::Value>, paths: &[&[&str]]) -> Option<String> {
    let v = v?;
    paths.iter().find_map(|path| {
        let mut node = v;
        for key in *path {
            node = node.get(key)?;
        }
        match node {
            serde_json::Value::String(s) => Some(truncate_code(s)),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    })
}

/// 有錯誤代碼但認不得：4xx（408 除外）視為 Rejected，其他照狀態碼退路。
pub fn kind_for_unrecognized_code(status: u16) -> FailureKind {
    match fallback_kind(status) {
        FailureKind::Transient if (400..500).contains(&status) && status != 408 => {
            FailureKind::Rejected
        }
        kind => kind,
    }
}

/// 各家分類器共用的狀態碼尾段：特例分支之後的 401／403／429／413／400／422 與其他狀態。
/// 回傳 `(kind, account_wide, user_message)`。
pub fn generic_status_failure(name: &str, status: u16) -> (FailureKind, bool, String) {
    match status {
        401 => (FailureKind::Auth, false, format!("{name} 金鑰無效。")),
        403 => (FailureKind::Permission, false, format!("{name} 權限不足。")),
        429 => (
            FailureKind::RateLimited,
            false,
            format!("{name} 暫時忙碌。"),
        ),
        413 => (FailureKind::Rejected, false, too_long_message(name)),
        400 | 422 => (
            FailureKind::Rejected,
            false,
            format!("{name} 無法處理這段錄音。"),
        ),
        _ => {
            let kind = fallback_kind(status);
            let message = match kind {
                FailureKind::QuotaExhausted => format!("{name} 額度已用完。"),
                _ => format!("{name} 暫時無法使用。"),
            };
            (kind, false, message)
        }
    }
}

/// 錄音超過服務單次上限（413 與送出前的大小檢查共用）。
pub fn too_long_message(name: &str) -> String {
    format!("錄音太長，超過 {name} 單次辨識上限。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_matches_spec_table() {
        assert_eq!(fallback_kind(401), FailureKind::Auth);
        assert_eq!(fallback_kind(402), FailureKind::QuotaExhausted);
        assert_eq!(fallback_kind(403), FailureKind::Permission);
        for s in [408, 500, 503, 504, 418] {
            assert_eq!(fallback_kind(s), FailureKind::Transient, "{s}");
        }
        assert_eq!(fallback_kind(429), FailureKind::RateLimited);
        for s in [400, 404, 413, 422] {
            assert_eq!(fallback_kind(s), FailureKind::Rejected, "{s}");
        }
    }

    #[test]
    fn parse_lenient_unwraps_array_and_rejects_html() {
        let v = parse_lenient(br#"[{"error":{"code":429}}]"#).unwrap();
        assert_eq!(v["error"]["code"], 429);
        let o = parse_lenient(br#"{"a":1}"#).unwrap();
        assert_eq!(o["a"], 1);
        assert!(parse_lenient(b"<html>").is_none());
        assert!(parse_lenient(b"").is_none());
        assert!(parse_lenient(b"[]").is_none());
    }

    #[test]
    fn slugs_and_display() {
        assert_eq!(kind_slug(FailureKind::QuotaExhausted), "quota_exhausted");
        assert_eq!(kind_slug(FailureKind::Cancelled), "cancelled");
        assert_eq!(kind_slug(FailureKind::Unreachable), "unreachable");
        let f = SttFailure {
            http_status: Some(401),
            ..crate::stt::http::failure(FailureKind::Auth, "金鑰無效", true)
        };
        assert_eq!(f.to_string(), "金鑰無效");
        let e: anyhow::Error = f.into();
        assert!(e.downcast_ref::<SttFailure>().is_some());
    }
}
