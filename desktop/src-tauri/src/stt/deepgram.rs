//! Deepgram 語音辨識（docs/research/stt-deepgram-2026-10-18.md）。
//!
//! 與 OpenAI 相容服務不同：不是 multipart，而是把完整音檔（Ogg Opus，見 `upload.rs`）當作原始本文送出，
//! `Authorization: Token <key>`，參數走 query string，文字在
//! `results.channels[0].alternatives[0].transcript`，錯誤根層為 `err_code`。
//! 每次請求都帶 `mip_opt_out=true`（不參與 Deepgram 模型改進計畫）。
//! 音訊在記憶體內編碼後送出、不落盤；失敗一律回傳 `SttFailure`，只留錯誤代碼，不留回應內文。
use super::failure::{
    code_at, generic_status_failure, malformed_ok, parse_lenient, reply_failure, FailureKind,
    SttFailure,
};
use super::gemini;
use super::http::{self, failure};
use super::provider::ProviderId;
use crate::settings::Settings;
use serde_json::Value;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

const ID: ProviderId = ProviderId::Deepgram;
pub(crate) const BASE_URL: &str = "https://api.deepgram.com/v1";
/// 記憶體保護上限（WAV 位元組）；官方單檔上限遠高於此。
const MAX_WAV_BYTES: usize = 100_000_000;

fn name() -> &'static str {
    ID.info().display_name
}

/// 辨識端點；正式辨識與連線測試共用（`base_url` 可注入以便假伺服器測試）。
pub(crate) fn listen_url(base_url: &str) -> String {
    format!("{}/listen", base_url.trim_end_matches('/'))
}

/// Deepgram 每請求 keyterm 合計硬上限 500 tokens；取保守 400（估算法同 prompt_terms）。
const KEYTERM_TOKEN_BUDGET: usize = 400;

/// 實際送出的詞：上限為服務表登記的個數（50）且合計不超過 token 預算，超過時保留尾端
/// （最重要的字典詞排在最後，與 `prompt_terms` 一致）。
fn sent_terms(terms: &[String]) -> &[String] {
    let max_keyterms = ID.max_terms();
    let mut used = 0;
    let mut start = terms.len();
    for (i, term) in terms.iter().enumerate().rev() {
        let cost = super::approx_tokens(term) + 1;
        if used + cost > KEYTERM_TOKEN_BUDGET || terms.len() - i > max_keyterms {
            break;
        }
        used += cost;
        start = i;
    }
    &terms[start..]
}

/// 這次請求實際送出的詞數。
pub fn terms_sent(terms: &[String]) -> usize {
    sent_terms(terms).len()
}

/// 送給 Deepgram 的語言設定：多語模式＋提示中文與英文。台灣繁體 `zh-TW` 只有單語模式，
/// 只轉錄中文、英文整句會漏掉；2026-11-29 以 29 個合成音檔比較，錯字率 27.4% → 7.9%。
/// 多語模式輸出簡體，由後處理轉成繁體。
pub const LANGUAGE: &str = "multi";
pub const LANGUAGE_HINTS: [&str; 2] = ["zh", "en"];
/// 資料收據記的值。
pub const LANGUAGE_RECEIPT: &str = "multi(zh,en)";

/// 評估工具（`examples/cloud_stt --lang`）比較語言設定用；App 從不設定，正式請求一律送 `LANGUAGE`。
static EVAL_LANGUAGE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();

/// 只給評估工具用：以指定的語言參數取代預設的 multi＋language_hint（例如 `zh-TW`）。
pub fn override_language_for_eval(pairs: Vec<(String, String)>) {
    let _ = EVAL_LANGUAGE.set(pairs);
}

/// query string 參數。`terms` 已由呼叫端依字典開關決定，空陣列就不送 `keyterm`。
/// 不送 `encoding`、`sample_rate`（WAV 標頭自帶）、`punctuate`、`filler_words`。
pub fn query_params(model: &str, terms: &[String]) -> Vec<(String, String)> {
    let mut q: Vec<(String, String)> = vec![("model".into(), model.into())];
    match EVAL_LANGUAGE.get() {
        Some(pairs) => q.extend(pairs.iter().cloned()),
        None => {
            q.push(("language".into(), LANGUAGE.into()));
            q.extend(
                LANGUAGE_HINTS
                    .iter()
                    .map(|h| ("language_hint".into(), (*h).into())),
            );
        }
    }
    q.extend([
        ("smart_format".into(), "true".into()),
        ("mip_opt_out".into(), "true".into()),
        // keyterm 預設會以原文留在 Deepgram 使用紀錄；要求遮蔽。
        ("redact_usage".into(), "true".into()),
    ]);
    q.extend(
        sent_terms(terms)
            .iter()
            .map(|t| ("keyterm".into(), t.clone())),
    );
    q
}

// ---------- 錯誤分類 ----------

/// 錯誤物件：根層，也容忍外層 `error` 包裝。
fn error_object(v: &Value) -> &Value {
    match v.get("error") {
        Some(e) if e.is_object() => e,
        _ => v,
    }
}

/// 讀出錯誤代碼：根層 `err_code`，也容忍 `category`、`code`。截 64 字。
fn error_code(obj: Option<&Value>) -> Option<String> {
    code_at(obj, &[&["err_code"], &["category"], &["code"]])
}

/// 是否為「模型／語言／層級組合不存在」（只用來分類，不保留訊息內容）。官方錯誤文件
/// （developers.deepgram.com/docs/errors）的範例是 400、`err_code` 為 `Bad Request`、
/// `err_msg` 為「Bad Request: No such model/language/tier combination found.」；只認這句，
/// 不認任何提到 model 的訊息——其他 400 是這段錄音的問題，不該讓整家停到使用者處理。
/// 無權使用模型是 403 `INSUFFICIENT_PERMISSIONS`，在 `classify` 依狀態碼處理。
fn unsupported_model_combination(obj: Option<&Value>) -> bool {
    let Some(obj) = obj else {
        return false;
    };
    ["err_msg", "message"].iter().any(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .is_some_and(|m| m.to_ascii_lowercase().contains("no such model/"))
    })
}

pub fn classify(status: u16, body: &[u8]) -> SttFailure {
    let n = name();
    // 錯誤本文只解析一次；代碼與「模型組合不存在」都從同一個錯誤物件讀。
    let parsed = parse_lenient(body);
    let obj = parsed.as_ref().map(error_object);
    let code = error_code(obj);
    let c = code.as_deref();
    let (kind, account_wide, message) = match status {
        402 => (
            FailureKind::QuotaExhausted,
            true,
            "Deepgram 額度已用完，請到 Deepgram 後台加值。".to_string(),
        ),
        _ if c == Some("ASR_PAYMENT_REQUIRED") => (
            FailureKind::QuotaExhausted,
            true,
            "Deepgram 額度已用完，請到 Deepgram 後台加值。".to_string(),
        ),
        // 一般權限不足也可能回 401，所以先看 err_code
        401 | 403 if c == Some("INSUFFICIENT_PERMISSIONS") => {
            (FailureKind::Permission, false, format!("{n} 權限不足。"))
        }
        // 網址太長（keyterm 放在 query）：原樣重送也一樣，直接換下一家。
        414 => (
            FailureKind::Rejected,
            false,
            format!("{n} 拒絕了這次請求（詞彙清單太長）。"),
        ),
        // 模型／語言組合不存在（官方訊息「No such model/language/tier combination」）：
        // 設定層級的問題，每次聽寫都會失敗，歸「需要處理」，不再每次重送音訊。
        // Deepgram 只有一個模型、語言固定送 multi，設定頁沒有可換的；多半是方案或層級不含這個組合，
        // 請使用者到後台確認，修好後連線測試確認可辨識才解除。
        400 if unsupported_model_combination(obj) => (
            FailureKind::Permission,
            false,
            format!(
                "{n} 這把金鑰或帳號目前無法以 {} 模型做多語言辨識（可能方案或層級不含這個語言組合，或模型已下架），請到 {n} 後台確認方案後再按測試連線。",
                ID.info().models[0].label
            ),
        ),
        _ => generic_status_failure(n, status),
    };
    SttFailure {
        http_status: Some(status),
        code,
        account_wide,
        ..failure(kind, &message, true)
    }
}

// ---------- 送出 ----------

fn parse_success(body: &[u8]) -> Result<String, SttFailure> {
    let bad = || malformed_ok(&format!("{} 回應格式不正確", name()));
    let v: Value = serde_json::from_slice(body).map_err(|_| bad())?;
    // 不去除空白：中文轉錄的空白由 Deepgram 決定，不在這裡改動。
    v.pointer("/results/channels/0/alternatives/0/transcript")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(bad)
}

/// 實際送出：檢查 WAV 上限 → 送原始 WAV → 分類或解析。`base_url` 可注入以便假伺服器測試。
/// 上傳檔超過記憶體保護上限就不送（音訊未送出）。
fn check_size(len: usize) -> Result<(), SttFailure> {
    super::upload::ensure_within(name(), len, MAX_WAV_BYTES)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn send_to(
    base_url: &str,
    key: &str,
    model: &str,
    samples: &[f32],
    terms: &[String],
    cancel: &AtomicBool,
    timeout: Duration,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let n = name();
    let audio = super::upload::encode(ID, samples, gemini::wav);
    check_size(audio.bytes.len())?;
    // reqwest 未開 `query` feature，改用 Url 直接編碼參數。
    let url = reqwest::Url::parse_with_params(&listen_url(base_url), query_params(model, terms))
        .map_err(|_| failure(FailureKind::Transient, "無法建立請求", false))?;
    http::key_usable(key, n)?;
    let auth = http::sensitive_header(&format!("Token {key}"))
        .ok_or_else(|| failure(FailureKind::Auth, "金鑰格式不正確，請重新貼上。", false))?;
    let local = |m: &str| failure(FailureKind::Transient, m, false);
    http::run_blocking(|| async {
        let client = http::client(timeout).map_err(|_| local("無法建立連線"))?;
        let request = client
            .post(url)
            .header(reqwest::header::AUTHORIZATION, auth)
            .header(reqwest::header::CONTENT_TYPE, audio.mime("audio/wav"))
            .body(audio.bytes);
        let reply = http::send_cancellable(request, n, cancel, request_started).await?;
        if !(200..300).contains(&reply.status) {
            return Err(reply_failure(ID, &reply, classify, true));
        }
        parse_success(&reply.body)
    })
}

pub fn transcribe_timed(
    samples: &[f32],
    terms: &[String],
    settings: &Settings,
    cancel: &AtomicBool,
    timeout: Duration,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let n = name();
    let key = super::request_key_to_send(
        ID,
        settings,
        cancel,
        &format!("尚未允許把音訊傳送至 {n}，請前往辨識服務設定。"),
        &format!("無法讀取 {n} 金鑰，請確認 macOS 鑰匙圈授權。"),
    )?;
    // 解析不到模型就不送（不送空的 model 參數）。
    let model = settings
        .stt_model(ID)
        .or_else(|| ID.default_model())
        .map(|m| m.id)
        .ok_or_else(|| failure(FailureKind::Rejected, "找不到可用的辨識模型", false))?;
    send_to(
        BASE_URL,
        &key,
        model,
        samples,
        terms,
        cancel,
        timeout,
        request_started,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::failure::promote_long_retry_after;

    #[test]
    fn uri_too_long_is_not_retried() {
        let f = classify(414, b"");
        assert_eq!(f.kind, FailureKind::Rejected);
    }

    #[test]
    fn unsupported_model_needs_attention_but_bad_audio_is_rejected() {
        // 模型／語言組合不存在：每次聽寫都會失敗，歸「需要處理」，不再每次重送音訊。
        let f = classify(
            400,
            br#"{"err_code":"Bad Request","err_msg":"No such model/language/tier combination found.","request_id":"r"}"#,
        );
        assert_eq!(f.kind, FailureKind::Permission);
        assert!(f.user_message.contains("模型"), "{}", f.user_message);
        // 壞掉或不支援的音訊仍是這段錄音的問題。
        let f = classify(
            400,
            br#"{"err_code":"Bad Request","err_msg":"Bad Request: failed to process audio: corrupt or unsupported data","request_id":"r"}"#,
        );
        assert_eq!(f.kind, FailureKind::Rejected);
    }

    /// 只認官方錯誤文件的「模型／語言／層級組合不存在」：官方範例帶 `Bad Request:` 前綴，
    /// 也容忍沒有前綴與外層 `error` 包裝。訊息只是「提到 model」的其他 400 仍是這段錄音的問題，
    /// 不能讓整家停用到使用者處理。
    #[test]
    fn only_documented_model_combination_errors_pause_the_service() {
        for body in [
            br#"{"err_code":"Bad Request","err_msg":"Bad Request: No such model/language/tier combination found.","request_id":"r"}"#.as_slice(),
            br#"{"err_code":"Bad Request","err_msg":"No such model/language/tier combination found."}"#,
            br#"{"error":{"message":"no such MODEL/language/tier combination found."}}"#,
        ] {
            let f = classify(400, body);
            assert_eq!(f.kind, FailureKind::Permission, "{}", String::from_utf8_lossy(body));
        }
        for body in [
            br#"{"err_code":"Bad Request","err_msg":"Bad Request: the model could not decode this audio","request_id":"r"}"#.as_slice(),
            br#"{"err_code":"Bad Request","err_msg":"Bad Request: keyterm is too long for model input"}"#,
            br#"{"category":"INVALID_JSON","message":"Invalid JSON submitted.","details":"model"}"#,
            br#"{"error":{"message":"Model input was empty."}}"#,
        ] {
            let f = classify(400, body);
            assert_eq!(f.kind, FailureKind::Rejected, "{}", String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn unsupported_combination_copy_points_to_plan_not_model_switch() {
        // Deepgram 只登記一個模型，設定頁沒有模型選單；這類錯誤多半是方案或層級不含這個組合，
        // 要請使用者到 Deepgram 後台確認，修好後連線測試確認可辨識才解除「需要處理」。
        let f = classify(
            400,
            br#"{"err_code":"Bad Request","err_msg":"No such model/language/tier combination found.","request_id":"r"}"#,
        );
        let m = &f.user_message;
        assert!(!m.contains("換一個模型"), "{m}");
        assert!(m.contains("方案") && m.contains("語言"), "{m}");
        assert!(m.contains(ID.info().models[0].label), "{m}");
        assert!(m.contains("後台") && m.contains("測試連線"), "{m}");
    }

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    fn settings(raw: serde_json::Value) -> Settings {
        Settings {
            raw: raw.as_object().cloned().unwrap(),
        }
    }

    fn pair(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn query_without_terms() {
        assert_eq!(
            query_params("nova-3", &[]),
            vec![
                pair("model", "nova-3"),
                pair("language", "multi"),
                pair("language_hint", "zh"),
                pair("language_hint", "en"),
                pair("smart_format", "true"),
                pair("mip_opt_out", "true"),
                pair("redact_usage", "true"),
            ]
        );
    }

    #[test]
    fn query_with_terms_and_cap() {
        let q = query_params("nova-3", &["ShuoType".into(), "語音".into()]);
        assert!(q.contains(&pair("keyterm", "ShuoType")) && q.contains(&pair("keyterm", "語音")));
        let terms: Vec<String> = (0..60).map(|i| format!("詞{i}")).collect();
        let q = query_params("nova-3", &terms);
        assert_eq!(q.iter().filter(|(k, _)| k == "keyterm").count(), 50);
        for banned in ["encoding", "sample_rate", "punctuate", "filler_words"] {
            assert!(!q.iter().any(|(k, _)| k == banned));
        }
    }

    #[test]
    fn keyterms_respect_token_budget_and_keep_tail() {
        // 每詞 20 個中文字 ≈ 30+1 tokens，50 個 ≈ 1550，遠超預算
        let terms: Vec<String> = (0..50)
            .map(|i| format!("{:02}{}", i, "字".repeat(18)))
            .collect();
        let sent = sent_terms(&terms);
        assert!(sent.len() < 50 && !sent.is_empty());
        let total: usize = sent
            .iter()
            .map(|t| super::super::approx_tokens(t) + 1)
            .sum();
        assert!(total <= KEYTERM_TOKEN_BUDGET, "{total}");
        assert_eq!(sent.last(), terms.last(), "保留尾端");
        assert_eq!(terms_sent(&terms), sent.len());
        let q = query_params("nova-3", &terms);
        assert_eq!(q.iter().filter(|(k, _)| k == "keyterm").count(), sent.len());
    }

    #[test]
    fn invalid_key_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let f = send_to(
            &base,
            "金鑰",
            "nova-3",
            &[0.0; 1600],
            &[],
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert!(!f.sent);
        assert!(listener.accept().is_err());
    }

    #[test]
    fn auth_and_permission_classification() {
        let a = classify(401, br#"{"err_code":"INVALID_AUTH","err_msg":"x"}"#);
        assert_eq!(a.kind, FailureKind::Auth);
        assert_eq!(a.code.as_deref(), Some("INVALID_AUTH"));
        let p401 = classify(401, br#"{"err_code":"INSUFFICIENT_PERMISSIONS"}"#);
        assert_eq!(p401.kind, FailureKind::Permission);
        let p403 = classify(403, br#"{"err_code":"INSUFFICIENT_PERMISSIONS"}"#);
        assert_eq!(p403.kind, FailureKind::Permission);
        assert_eq!(classify(403, b"").kind, FailureKind::Permission);
        assert_eq!(classify(401, b"").kind, FailureKind::Auth);
    }

    #[test]
    fn payment_required_is_account_wide_quota() {
        let f = classify(402, br#"{"err_code":"ASR_PAYMENT_REQUIRED"}"#);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(f.account_wide);
        assert_eq!(
            f.user_message,
            "Deepgram 額度已用完，請到 Deepgram 後台加值。"
        );
        let b = classify(402, b"");
        assert!(b.account_wide && b.kind == FailureKind::QuotaExhausted);
        let c = classify(400, br#"{"err_code":"ASR_PAYMENT_REQUIRED"}"#);
        assert!(c.account_wide && c.kind == FailureKind::QuotaExhausted);
    }

    #[test]
    fn rate_limit_and_long_retry_after() {
        let mut f = classify(429, b"");
        assert_eq!(f.kind, FailureKind::RateLimited);
        assert!(!f.account_wide);
        f.retry_after = Some(Duration::from_secs(3600));
        promote_long_retry_after(&mut f, ID);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(!f.account_wide);
    }

    #[test]
    fn rejected_and_transient_classification() {
        let b = classify(400, br#"{"err_code":"Bad Request","err_msg":"corrupt"}"#);
        assert_eq!(b.kind, FailureKind::Rejected);
        assert_eq!(b.code.as_deref(), Some("Bad Request"));
        assert_eq!(classify(413, b"").kind, FailureKind::Rejected);
        assert_eq!(classify(422, b"").kind, FailureKind::Rejected);
        for s in [500, 502, 503, 504] {
            assert_eq!(classify(s, b"").kind, FailureKind::Transient);
        }
        assert!(classify(503, b"").sent);
    }

    #[test]
    fn category_message_shape_and_error_wrapper_tolerated() {
        let f = classify(401, br#"{"category":"INVALID_AUTH","message":"m"}"#);
        assert_eq!(f.code.as_deref(), Some("INVALID_AUTH"));
        let w = classify(403, br#"{"error":{"err_code":"INSUFFICIENT_PERMISSIONS"}}"#);
        assert_eq!(w.kind, FailureKind::Permission);
        assert_eq!(w.code.as_deref(), Some("INSUFFICIENT_PERMISSIONS"));
        let long = format!(r#"{{"err_code":"{}"}}"#, "x".repeat(200));
        assert_eq!(
            classify(400, long.as_bytes()).code.unwrap().chars().count(),
            64
        );
        assert!(classify(500, b"<html>").code.is_none());
    }

    /// 假伺服器：收完整個請求（依 Content-Length）後回 `response`，並把請求原文交回。
    fn mock(response: String) -> (String, JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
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
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if data.len() >= p + 4 + len {
                        break;
                    }
                }
            }
            let _ = s.write_all(response.as_bytes());
            data
        });
        (base, h)
    }

    fn reply(status: &str, extra: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn send(base: &str) -> Result<String, SttFailure> {
        send_to(
            base,
            "test-key",
            "nova-3",
            &[0.0; 1600],
            &["ShuoType".to_string()],
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
    }

    #[test]
    fn request_carries_token_content_type_query_and_raw_wav() {
        let (base, h) = mock(reply("200 OK", "", r#"{"results":{"channels":[]}}"#));
        let _ = send(&base);
        let raw = h.join().unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let lower = head.to_lowercase();
        let first = head.lines().next().unwrap();
        assert!(first.starts_with("POST /v1/listen?"), "{first}");
        for p in [
            "model=nova-3",
            "language=multi",
            "language_hint=zh",
            "language_hint=en",
            "smart_format=true",
            "mip_opt_out=true",
            "redact_usage=true",
            "keyterm=ShuoType",
        ] {
            assert!(first.contains(p), "missing {p} in {first}");
        }
        assert!(lower.contains("authorization: token test-key"));
        // 送 Ogg Opus 原始本文（不是 multipart）。
        assert!(lower.contains("content-type: audio/ogg"));
        assert!(!lower.contains("multipart"));
        assert_eq!(&raw[split + 4..split + 8], b"OggS");
    }

    #[test]
    fn success_reads_transcript_path_without_trimming() {
        let body = r#"{"results":{"channels":[{"alternatives":[{"transcript":" 你好 world ","confidence":0.9}]}]}}"#;
        let (base, h) = mock(reply("200 OK", "", body));
        assert_eq!(send(&base).unwrap(), " 你好 world ");
        h.join().unwrap();
    }

    #[test]
    fn bad_success_bodies_are_transient_sent() {
        for body in [
            "nope",
            r#"{"results":{"channels":[]}}"#,
            r#"{"results":{"channels":[{"alternatives":[{"transcript":5}]}]}}"#,
        ] {
            let (base, h) = mock(reply("200 OK", "", body));
            let f = send(&base).unwrap_err();
            h.join().unwrap();
            assert_eq!(f.kind, FailureKind::Transient);
            assert!(f.sent);
        }
    }

    #[test]
    fn long_retry_after_promotes_over_the_wire() {
        let (base, h) = mock(reply(
            "429 Too Many Requests",
            "Retry-After: 3600\r\n",
            "{}",
        ));
        let f = send(&base).unwrap_err();
        h.join().unwrap();
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert_eq!(f.retry_after, Some(Duration::from_secs(3600)));
    }

    #[test]
    fn oversized_audio_not_sent() {
        // 壓縮後的上傳檔超過上限才擋；單位是實際送出的位元組。
        let f = check_size(MAX_WAV_BYTES + 1).unwrap_err();
        assert_eq!(f.kind, FailureKind::Rejected);
        assert!(!f.sent);
        assert!(check_size(MAX_WAV_BYTES).is_ok());
    }

    #[test]
    fn missing_consent_blocks_before_key() {
        let f = transcribe_timed(
            &[0.0; 160],
            &[],
            &settings(serde_json::json!({})),
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert_eq!(f.kind, FailureKind::Permission);
        assert!(!f.sent);
        assert!(f.user_message.contains("Deepgram"));
    }

    #[test]
    fn cancelled_before_consent_is_not_sent() {
        let f = transcribe_timed(
            &[0.0; 160],
            &[],
            &settings(serde_json::json!({"deepgram_stt_consent": true})),
            &AtomicBool::new(true),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert_eq!(f.kind, FailureKind::Cancelled);
        assert!(!f.sent);
    }
}
