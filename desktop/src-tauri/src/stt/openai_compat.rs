//! OpenAI 相容的語音辨識服務：Groq、OpenAI、Mistral（docs/STT_PROVIDER_CHAIN.md、
//! docs/research/stt-openai-compatible-2026-10-18.md）。
//!
//! 三家都是 `POST {base}/audio/transcriptions` 的 multipart 表單、Bearer 金鑰、回 `{"text": "..."}`，
//! 差別只在詞彙偏置欄位與錯誤本文格式，因此共用一份請求流程，以 `CompatProfile` 區分。
//! 音訊在記憶體內編碼後送出、不落盤（格式見 `upload.rs`：Groq 用 Ogg Opus，其他用 WAV）；不送 `response_format`、`temperature`。
//! 失敗一律回傳 `SttFailure`，只留錯誤代碼，不留回應內文。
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

/// 一家服務與共用流程之間的差異點。
pub struct CompatProfile {
    pub id: ProviderId,
    /// 例如 `https://api.groq.com/openai/v1`，後面接 `/audio/transcriptions` 或 `/models`。
    pub base_url: &'static str,
    /// 記憶體保護上限（WAV 位元組）；不高於官方上限。
    pub max_wav_bytes: usize,
    pub classify: fn(u16, &[u8]) -> SttFailure,
}

static GROQ: CompatProfile = CompatProfile {
    id: ProviderId::Groq,
    base_url: "https://api.groq.com/openai/v1",
    max_wav_bytes: 25_000_000,
    classify: classify_groq,
};
static OPENAI: CompatProfile = CompatProfile {
    id: ProviderId::OpenAI,
    base_url: "https://api.openai.com/v1",
    max_wav_bytes: 25_000_000,
    classify: classify_openai,
};
static MISTRAL: CompatProfile = CompatProfile {
    id: ProviderId::Mistral,
    base_url: "https://api.mistral.ai/v1",
    // 官方上限 500 MB；這裡取較小值保護記憶體。
    max_wav_bytes: 100_000_000,
    classify: classify_mistral,
};

pub fn profile(id: ProviderId) -> Option<&'static CompatProfile> {
    match id {
        ProviderId::Groq => Some(&GROQ),
        ProviderId::OpenAI => Some(&OPENAI),
        ProviderId::Mistral => Some(&MISTRAL),
        _ => None,
    }
}

fn name(id: ProviderId) -> &'static str {
    id.info().display_name
}

/// 辨識端點；正式辨識與連線測試共用（`base_url` 可注入以便假伺服器測試）。
pub(crate) fn transcriptions_url(base_url: &str) -> String {
    format!("{}/audio/transcriptions", base_url.trim_end_matches('/'))
}

/// 這次請求實際會送出的詞（依服務與模型過濾、截斷）；`form_fields` 與收據共用這一條路徑。
/// Groq 與 OpenAI 非 gpt-transcribe 走 prompt，因此只是 `build_initial_prompt` 保留的詞。
pub fn sent_terms<'a>(id: ProviderId, model: &str, terms: &'a [String]) -> Vec<&'a String> {
    match (id, model) {
        // 超過服務表上限（兩家都是 100 個）時保留尾端：最重要的字典詞排在最後（與 prompt_terms 一致）。
        (ProviderId::OpenAI, "gpt-transcribe") => last_n(
            terms
                .iter()
                .filter(|t| !t.chars().any(|c| matches!(c, '<' | '>' | '\r' | '\n')))
                .collect(),
            id.max_terms(),
        ),
        (ProviderId::Mistral, _) => last_n(terms.iter().collect(), id.max_terms()),
        _ => super::prompt_terms(terms).iter().collect(),
    }
}

fn last_n<T>(mut items: Vec<T>, n: usize) -> Vec<T> {
    let skip = items.len().saturating_sub(n);
    items.drain(..skip);
    items
}

/// 實際送出的詞數，供資料收據與歷史使用。
pub fn terms_sent(id: ProviderId, model: &str, terms: &[String]) -> usize {
    sent_terms(id, model, terms).len()
}

/// 實際送出的語言設定（供資料收據）：GPT Transcribe 用 `languages[]` 同時給中英；
/// Groq 不送（Whisper 自動偵測），其他模型只給 `language=zh`。
pub fn language_sent(id: ProviderId, model: &str) -> &'static str {
    if id == ProviderId::Groq && !EVAL_GROQ_ZH.load(std::sync::atomic::Ordering::Relaxed) {
        return "auto";
    }
    match (id, model) {
        (ProviderId::OpenAI, "gpt-transcribe") => "zh+en",
        _ => "zh",
    }
}

/// 評估工具（`examples/cloud_stt --lang zh`）比較用；App 從不設定。
static EVAL_GROQ_ZH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 只給評估工具用：Groq 改回送 `language=zh`（舊行為），方便對照。
pub fn force_groq_zh_for_eval() {
    EVAL_GROQ_ZH.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// multipart 的文字欄位（不含 file）。`terms` 已由呼叫端依字典開關決定，空陣列就不送偏置。
pub fn form_fields(id: ProviderId, model: &str, terms: &[String]) -> Vec<(String, String)> {
    let mut f: Vec<(String, String)> = vec![("model".into(), model.into())];
    match (id, model) {
        (ProviderId::OpenAI, "gpt-transcribe") => {
            f.push(("languages[]".into(), "zh".into()));
            f.push(("languages[]".into(), "en".into()));
            f.extend(
                sent_terms(id, model, terms)
                    .into_iter()
                    .map(|t| ("keywords[]".into(), t.clone())),
            );
        }
        (ProviderId::Mistral, _) => {
            f.push(("language".into(), "zh".into()));
            f.extend(
                sent_terms(id, model, terms)
                    .into_iter()
                    .map(|t| ("context_bias".into(), t.clone())),
            );
        }
        _ => {
            // Groq 不送 language：指定 zh 時 Whisper 會把英文翻成中文；2026-11-29 以 29 個
            // 合成音檔比較，錯字率 22.5% → 9.3%，沒有一題變差。
            if language_sent(id, model) != "auto" {
                f.push(("language".into(), "zh".into()));
            }
            if let Some(p) = super::build_initial_prompt(terms) {
                f.push(("prompt".into(), p));
            }
        }
    }
    f
}

// ---------- 錯誤分類 ----------

/// 讀出錯誤本文（已解析）的 `(code, type)`。`nested` 為真時讀 `error.*`（Groq／OpenAI），
/// 否則讀根層（Mistral），兩種都容忍外層 `error` 包裝。
fn error_fields(v: Option<&Value>, nested: bool) -> (Option<String>, Option<String>) {
    let Some(v) = v else {
        return (None, None);
    };
    let obj = if nested {
        v.get("error").unwrap_or(&Value::Null)
    } else {
        match v.get("error") {
            Some(e) if e.is_object() => e,
            _ => v,
        }
    };
    (
        code_at(Some(obj), &[&["code"]]),
        code_at(Some(obj), &[&["type"]]),
    )
}

/// Mistral 402 的帳務原因（官方 error glossary）：2308 點數用完、2300／2301 花費上限、
/// 2302 付款失敗；其他代碼不猜，請使用者到後台看。聽寫與連線測試共用。
pub fn mistral_billing_message(code: Option<&str>) -> &'static str {
    match code {
        Some("2308") => "Mistral 點數已用完，請到 Mistral 後台儲值。",
        Some("2300" | "2301") => "Mistral 已達組織或工作區的花費上限，請到 Mistral 後台調整。",
        Some("2302") => "Mistral 付款失敗，請到 Mistral 後台更新付款方式。",
        _ => "Mistral 的帳務設定阻擋了 API，請到 Mistral 後台查看原因。",
    }
}

/// Mistral 模型無效（400，`type: invalid_model`、`code: 1500`）。
pub fn mistral_invalid_model(code: Option<&str>, typ: Option<&str>) -> bool {
    typ == Some("invalid_model") || code == Some("1500")
}

/// OpenAI 401 的原因：無效金鑰、受限金鑰缺辨識權限、IP 不在允許清單，或無法區分。
/// 只讀訊息判斷原因，不保留訊息內容。`parsed` 是 `parse_lenient` 過的錯誤本文；聽寫與連線測試共用。
pub fn openai_401(code: Option<&str>, parsed: Option<&Value>) -> (FailureKind, &'static str) {
    let message = parsed
        .and_then(|v| v.get("error")?.get("message")?.as_str())
        .unwrap_or_default();
    if code == Some("invalid_api_key") {
        (
            FailureKind::Auth,
            "OpenAI 金鑰無效或已過期，請到 OpenAI 重新建立後貼上。",
        )
    } else if message.contains("Missing scopes") || message.contains("insufficient permissions") {
        (
            FailureKind::Permission,
            "OpenAI 金鑰沒有語音辨識權限；受限金鑰要開啟「Model capabilities: Request」。",
        )
    } else if message.contains("IP not authorized") || message.contains("IP address") {
        (
            FailureKind::Permission,
            "這台電腦的 IP 不在 OpenAI 專案的允許清單，請到 OpenAI 後台調整 IP 限制。",
        )
    } else {
        (
            FailureKind::Auth,
            "OpenAI 拒絕了這把金鑰；請確認金鑰有效、權限、所屬組織與專案，以及 IP 限制。",
        )
    }
}

fn classify_common(id: ProviderId, status: u16, body: &[u8]) -> SttFailure {
    let parsed = parse_lenient(body);
    let (code, typ) = error_fields(parsed.as_ref(), id != ProviderId::Mistral);
    let n = name(id);
    let quota_account = |msg: String| (FailureKind::QuotaExhausted, true, msg);
    // 設定頁只在服務有一個以上模型時才顯示模型選單；只有一個模型就不能叫人換模型，
    // 改請使用者到服務後台確認，連線測試確認可辨識後才解除「需要處理」。
    let model_unavailable = || {
        let message = match id.info().models {
            [only] => format!(
                "{n} 這把金鑰或帳號目前無法使用 {} 模型（可能沒有使用權或已下架），請到 {n} 後台確認後再按測試連線。",
                only.label
            ),
            _ => format!("{n} 目前無法使用這個模型，請到辨識服務設定換一個模型。"),
        };
        (FailureKind::Permission, false, message)
    };
    let c = code.as_deref();
    let (kind, account_wide, message) = match (id, status) {
        (ProviderId::OpenAI, 429)
            if matches!(
                c,
                Some(
                    "credit_balance_exhausted"
                        | "organization_spend_limit_exceeded"
                        | "project_spend_limit_exceeded"
                        | "organization_usage_limit_exceeded"
                )
            ) || typ.as_deref() == Some("insufficient_quota") =>
        {
            quota_account("OpenAI 餘額或用量上限不足，請到 OpenAI 後台處理。".into())
        }
        (ProviderId::Groq, 400) if c == Some("blocked_api_access") => {
            quota_account("Groq 已達花費上限，請到 Groq 後台調整。".into())
        }
        (ProviderId::Mistral, 402) => quota_account(mistral_billing_message(c).into()),
        // 模型不存在、已下架或這把金鑰不能用（與連線測試同一套判讀）：每次聽寫都會失敗，
        // 歸「需要處理」，不再每次重送音訊；端點固定，404 也只會是模型找不到。
        (ProviderId::Mistral, 400) if mistral_invalid_model(c, typ.as_deref()) => {
            model_unavailable()
        }
        (_, 400 | 404 | 422) if c.is_some_and(|c| c.starts_with("model_")) => model_unavailable(),
        (_, 404) => model_unavailable(),
        (ProviderId::OpenAI, 401) => {
            let (kind, message) = openai_401(c, parsed.as_ref());
            (kind, false, message.into())
        }
        _ => generic_status_failure(n, status),
    };
    SttFailure {
        http_status: Some(status),
        code,
        account_wide,
        ..failure(kind, &message, true)
    }
}

pub fn classify_groq(status: u16, body: &[u8]) -> SttFailure {
    classify_common(ProviderId::Groq, status, body)
}

pub fn classify_openai(status: u16, body: &[u8]) -> SttFailure {
    classify_common(ProviderId::OpenAI, status, body)
}

pub fn classify_mistral(status: u16, body: &[u8]) -> SttFailure {
    classify_common(ProviderId::Mistral, status, body)
}

// ---------- 送出 ----------

fn parse_success(body: &[u8], n: &str) -> Result<String, SttFailure> {
    let bad = || malformed_ok(&format!("{n} 回應格式不正確"));
    let v: Value = serde_json::from_slice(body).map_err(|_| bad())?;
    v.get("text")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .ok_or_else(bad)
}

/// 實際送出：檢查 WAV 上限 → 組表單 → 送出 → 分類或解析。`base_url` 可注入以便假伺服器測試。
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_to(
    profile: &CompatProfile,
    base_url: &str,
    key: &str,
    model: &str,
    samples: &[f32],
    terms: &[String],
    cancel: &AtomicBool,
    timeout: Duration,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let n = name(profile.id);
    let audio = super::upload::encode(profile.id, samples, gemini::wav);
    super::upload::ensure_within(n, audio.bytes.len(), profile.max_wav_bytes)?;
    let mut form = reqwest::multipart::Form::new();
    for (k, v) in form_fields(profile.id, model, terms) {
        form = form.text(k, v);
    }
    let mime = audio.mime("audio/wav");
    let filename = audio.filename("audio.wav");
    let part = reqwest::multipart::Part::bytes(audio.bytes)
        .file_name(filename)
        .mime_str(mime)
        .map_err(|_| failure(FailureKind::Transient, "無法建立請求", false))?;
    form = form.part("file", part);
    let url = transcriptions_url(base_url);
    http::key_usable(key, n)?;
    let local = |m: &str| failure(FailureKind::Transient, m, false);
    http::run_blocking(|| async {
        let client = http::client(timeout).map_err(|_| local("無法建立連線"))?;
        let request = client.post(&url).bearer_auth(key).multipart(form);
        let reply = http::send_cancellable(request, n, cancel, request_started).await?;
        if !(200..300).contains(&reply.status) {
            return Err(reply_failure(profile.id, &reply, profile.classify, true));
        }
        parse_success(&reply.body, n)
    })
}

pub fn transcribe_timed(
    id: ProviderId,
    samples: &[f32],
    terms: &[String],
    settings: &Settings,
    cancel: &AtomicBool,
    timeout: Duration,
    request_started: &mut Option<Instant>,
) -> Result<String, SttFailure> {
    let profile =
        profile(id).ok_or_else(|| failure(FailureKind::Rejected, "不支援的辨識服務", false))?;
    let n = name(id);
    let key = super::request_key_to_send(
        id,
        settings,
        cancel,
        &format!("尚未允許把音訊傳送至 {n}，請前往辨識服務設定。"),
        &format!("無法讀取 {n} 金鑰，請確認 macOS 鑰匙圈授權。"),
    )?;
    let model = settings
        .stt_model(id)
        .map(|m| m.id)
        .or_else(|| id.default_model().map(|m| m.id))
        .unwrap_or_default();
    send_to(
        profile,
        profile.base_url,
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
    #[test]
    fn mistral_billing_codes_get_specific_advice() {
        let f = classify_mistral(402, br#"{"object":"error","code":"2300","type":"x"}"#);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(f.user_message.contains("花費上限"), "{}", f.user_message);
        assert!(
            classify_mistral(402, br#"{"object":"error","code":"2308"}"#)
                .user_message
                .contains("儲值")
        );
        assert!(
            classify_mistral(402, br#"{"object":"error","code":"2302"}"#)
                .user_message
                .contains("付款")
        );
        let m = classify_mistral(
            400,
            br#"{"object":"error","type":"invalid_model","code":"1500"}"#,
        );
        assert_eq!(m.kind, FailureKind::Permission);
        assert!(m.user_message.contains("模型"));
    }

    #[test]
    fn unavailable_model_needs_attention_instead_of_rejecting_each_recording() {
        // 模型不存在、已下架或這把金鑰不能用：每次聽寫都會失敗，歸「需要處理」（不再每次重送音訊）。
        for (f, what) in [
            (
                classify_openai(404, br#"{"error":{"message":"The model `x` does not exist or you do not have access to it.","type":"invalid_request_error","code":"model_not_found"}}"#),
                "openai 404",
            ),
            (
                classify_groq(400, br#"{"error":{"message":"x","type":"invalid_request_error","code":"model_decommissioned"}}"#),
                "groq decommissioned",
            ),
            (classify_groq(404, b""), "groq bare 404"),
        ] {
            assert_eq!(f.kind, FailureKind::Permission, "{what}");
            assert!(f.user_message.contains("模型"), "{what}: {}", f.user_message);
        }
        // 其他 400 仍是這段錄音被拒絕。
        assert_eq!(
            classify_openai(400, br#"{"error":{"code":"invalid_value"}}"#).kind,
            FailureKind::Rejected
        );
    }

    #[test]
    fn unavailable_model_copy_only_suggests_switching_when_there_is_a_choice() {
        // 設定頁只在服務有一個以上模型時顯示模型選單：OpenAI、Mistral 只有一個模型，
        // 不能叫人換模型，要請使用者到該服務後台確認後再測試連線。
        for (id, f) in [
            (
                ProviderId::OpenAI,
                classify_openai(404, br#"{"error":{"code":"model_not_found"}}"#),
            ),
            (
                ProviderId::Mistral,
                classify_mistral(
                    400,
                    br#"{"object":"error","type":"invalid_model","code":"1500"}"#,
                ),
            ),
        ] {
            let models = id.info().models;
            assert_eq!(models.len(), 1, "{id:?}");
            let m = &f.user_message;
            assert_eq!(f.kind, FailureKind::Permission, "{id:?}");
            assert!(!m.contains("換一個模型"), "{id:?}: {m}");
            assert!(m.contains(models[0].label), "{id:?}: {m}");
            assert!(m.contains("後台") && m.contains("測試連線"), "{id:?}: {m}");
        }
        // Groq 有兩個模型可選，維持請使用者換模型。
        assert!(ProviderId::Groq.info().models.len() > 1);
        let groq = classify_groq(404, b"");
        assert!(
            groq.user_message.contains("換一個模型"),
            "{}",
            groq.user_message
        );
    }

    #[test]
    fn openai_401_distinguishes_scope_ip_and_invalid_key() {
        let scope = classify_openai(401, br#"{"error":{"message":"You have insufficient permissions for this operation. Missing scopes: api.model.request.","code":null}}"#);
        assert_eq!(scope.kind, FailureKind::Permission);
        assert!(scope.user_message.contains("Model capabilities"));
        let ip = classify_openai(
            401,
            br#"{"error":{"message":"IP not authorized","code":null}}"#,
        );
        assert_eq!(ip.kind, FailureKind::Permission);
        assert!(ip.user_message.contains("IP"));
        let bad = classify_openai(
            401,
            br#"{"error":{"message":"Incorrect API key","code":"invalid_api_key"}}"#,
        );
        assert_eq!(bad.kind, FailureKind::Auth);
        assert!(bad.user_message.contains("無效"));
    }

    #[test]
    fn each_service_applies_its_own_term_rules() {
        let terms = crate::stt::clean_terms(&[
            "Taiwan High Speed Rail Research Center".into(),
            "[CLS]".into(),
            "a<b".into(),
            "  多個   空白 ".into(),
            "[CLS]".into(),
            "很長".repeat(26),
        ]);
        // 共用清理只合併空白、去重、排除超過 50 字的句子，不套 ElevenLabs 的五個字、括號限制。
        assert_eq!(terms.len(), 4);
        let sent = sent_terms(ProviderId::OpenAI, "gpt-transcribe", &terms);
        assert!(sent
            .iter()
            .any(|t| t.as_str() == "Taiwan High Speed Rail Research Center"));
        assert!(sent.iter().any(|t| t.as_str() == "[CLS]"));
        assert!(!sent.iter().any(|t| t.contains('<')));
        assert!(sent.iter().any(|t| t.as_str() == "多個 空白"));
    }

    #[test]
    fn over_limit_keeps_the_last_terms() {
        let terms: Vec<String> = (0..150).map(|i| format!("詞{i}")).collect();
        for (id, model) in [
            (ProviderId::OpenAI, "gpt-transcribe"),
            (ProviderId::Mistral, "voxtral-mini-transcribe-latest"),
        ] {
            let sent = sent_terms(id, model, &terms);
            assert_eq!(sent.len(), 100);
            assert_eq!(sent.first().unwrap().as_str(), "詞50");
            assert_eq!(sent.last().unwrap().as_str(), "詞149");
        }
    }

    use super::*;
    use crate::stt::failure::promote_long_retry_after;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    fn has(f: &[(String, String)], k: &str, v: &str) -> bool {
        f.contains(&(k.to_string(), v.to_string()))
    }

    fn settings(raw: serde_json::Value) -> Settings {
        Settings {
            raw: raw.as_object().cloned().unwrap(),
        }
    }

    #[test]
    fn gpt_transcribe_sends_languages_not_language() {
        let f = form_fields(ProviderId::OpenAI, "gpt-transcribe", &[]);
        assert!(has(&f, "languages[]", "zh") && has(&f, "languages[]", "en"));
        assert!(!f
            .iter()
            .any(|(k, _)| k == "language" || k == "response_format" || k == "temperature"));
    }

    #[test]
    fn gpt_transcribe_keywords_drop_unsafe_terms() {
        let terms = vec![
            "ShuoType".into(),
            "a<b".into(),
            "x\ny".into(),
            "c>d".into(),
            "e\rf".into(),
        ];
        let kw: Vec<_> = form_fields(ProviderId::OpenAI, "gpt-transcribe", &terms)
            .into_iter()
            .filter(|(k, _)| k == "keywords[]")
            .collect();
        assert_eq!(kw, vec![("keywords[]".to_string(), "ShuoType".to_string())]);
    }

    #[test]
    fn gpt_4o_mini_uses_language_and_prompt() {
        let f = form_fields(
            ProviderId::OpenAI,
            "gpt-4o-mini-transcribe",
            &["ShuoType".into()],
        );
        assert!(has(&f, "language", "zh") && has(&f, "prompt", "ShuoType。"));
        assert!(!f
            .iter()
            .any(|(k, _)| k == "languages[]" || k == "keywords[]"));
    }

    #[test]
    fn groq_prompt_only_when_terms() {
        assert!(!form_fields(ProviderId::Groq, "whisper-large-v3", &[])
            .iter()
            .any(|(k, _)| k == "prompt"));
        let f = form_fields(ProviderId::Groq, "whisper-large-v3", &["ShuoType".into()]);
        assert!(has(&f, "prompt", "ShuoType。"));
        // Groq 讓 Whisper 自動偵測語言，不然英文會被翻成中文。
        assert!(!f.iter().any(|(k, _)| k == "language"));
        assert_eq!(language_sent(ProviderId::Groq, "whisper-large-v3"), "auto");
        assert!(!f
            .iter()
            .any(|(k, _)| k == "response_format" || k == "temperature"));
    }

    #[test]
    fn mistral_context_bias_capped_at_100() {
        let terms: Vec<String> = (0..150).map(|i| format!("詞{i}")).collect();
        let f = form_fields(
            ProviderId::Mistral,
            "voxtral-mini-transcribe-latest",
            &terms,
        );
        assert_eq!(f.iter().filter(|(k, _)| k == "context_bias").count(), 100);
        assert!(has(&f, "language", "zh"));
        assert!(!f.iter().any(|(k, _)| k == "prompt"));
    }

    #[test]
    fn openai_billing_429_is_account_wide_quota() {
        let f = classify_openai(
            429,
            br#"{"error":{"code":"credit_balance_exhausted","type":"insufficient_quota","message":"x"}}"#,
        );
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(f.account_wide);
        assert_eq!(f.code.as_deref(), Some("credit_balance_exhausted"));
        let t = classify_openai(429, br#"{"error":{"type":"insufficient_quota"}}"#);
        assert!(t.account_wide && t.kind == FailureKind::QuotaExhausted);
    }

    #[test]
    fn openai_slow_down_is_rate_limited() {
        let f = classify_openai(429, br#"{"error":{"code":"slow_down","type":"requests"}}"#);
        assert_eq!(f.kind, FailureKind::RateLimited);
        assert!(!f.account_wide);
        assert_eq!(f.user_message, "OpenAI 暫時忙碌。");
    }

    #[test]
    fn groq_blocked_api_access_is_quota_other_400_rejected() {
        let f = classify_groq(
            400,
            br#"{"error":{"code":"blocked_api_access","message":"x"}}"#,
        );
        assert!(f.kind == FailureKind::QuotaExhausted && f.account_wide);
        let o = classify_groq(
            400,
            br#"{"error":{"code":"invalid_request","message":"x"}}"#,
        );
        assert_eq!(o.kind, FailureKind::Rejected);
        assert!(!o.account_wide);
    }

    #[test]
    fn mistral_root_level_error_and_402() {
        let f = classify_mistral(402, br#"{"object":"error","code":"x"}"#);
        assert!(f.kind == FailureKind::QuotaExhausted && f.account_wide);
        assert_eq!(f.code.as_deref(), Some("x"));
        let a = classify_mistral(
            401,
            br#"{"object":"error","message":"m","type":"auth","code":"401"}"#,
        );
        assert_eq!(a.kind, FailureKind::Auth);
        assert_eq!(a.code.as_deref(), Some("401"));
        let w = classify_mistral(429, br#"{"error":{"code":"rate_limited"}}"#);
        assert_eq!(w.kind, FailureKind::RateLimited);
        assert_eq!(w.code.as_deref(), Some("rate_limited"));
    }

    #[test]
    fn status_table_for_remaining_codes() {
        let k = |s| classify_groq(s, b"").kind;
        assert_eq!(k(401), FailureKind::Auth);
        assert_eq!(k(403), FailureKind::Permission);
        assert_eq!(k(413), FailureKind::Rejected);
        assert_eq!(k(422), FailureKind::Rejected);
        assert_eq!(k(404), FailureKind::Permission);
        for s in [500, 502, 503, 504, 498] {
            assert_eq!(k(s), FailureKind::Transient);
        }
        assert!(classify_groq(413, b"").user_message.contains("Groq"));
    }

    #[test]
    fn promote_helper_only_affects_long_rate_limit() {
        let mut f = classify_groq(429, b"");
        f.retry_after = Some(Duration::from_secs(3600));
        promote_long_retry_after(&mut f, ProviderId::Groq);
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(!f.account_wide);
        assert_eq!(f.user_message, "Groq 今日免費額度已用完。");

        let mut o = classify_openai(429, b"");
        o.retry_after = Some(Duration::from_secs(61));
        promote_long_retry_after(&mut o, ProviderId::OpenAI);
        assert_eq!(o.user_message, "OpenAI 額度已用完。");

        let mut s = classify_groq(429, b"");
        s.retry_after = Some(Duration::from_secs(60));
        promote_long_retry_after(&mut s, ProviderId::Groq);
        assert_eq!(s.kind, FailureKind::RateLimited);
        let mut n = classify_groq(429, b"");
        promote_long_retry_after(&mut n, ProviderId::Groq);
        assert_eq!(n.kind, FailureKind::RateLimited);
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

    fn send(base: &str, id: ProviderId) -> Result<String, SttFailure> {
        send_to(
            profile(id).unwrap(),
            base,
            "test-key",
            "whisper-large-v3",
            &[0.0; 1600],
            &["ShuoType".to_string()],
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
    }

    #[test]
    fn long_retry_after_promotes_to_quota() {
        let (base, h) = mock(reply(
            "429 Too Many Requests",
            "Retry-After: 3600\r\n",
            "{}",
        ));
        let f = send(&base, ProviderId::Groq).unwrap_err();
        h.join().unwrap();
        assert_eq!(f.kind, FailureKind::QuotaExhausted);
        assert!(!f.account_wide);
        assert_eq!(f.retry_after, Some(Duration::from_secs(3600)));
        assert!(f.sent);
    }

    #[test]
    fn invalid_key_chars_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let f = send_to(
            profile(ProviderId::Groq).unwrap(),
            &base,
            "金鑰\u{200b}",
            "whisper-large-v3",
            &[0.0; 1600],
            &[],
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert!(!f.sent);
        assert!(listener.accept().is_err(), "不該有任何連線");
    }

    #[test]
    fn short_retry_after_stays_rate_limited() {
        let (base, h) = mock(reply("429 Too Many Requests", "Retry-After: 5\r\n", "{}"));
        let f = send(&base, ProviderId::Groq).unwrap_err();
        h.join().unwrap();
        assert_eq!(f.kind, FailureKind::RateLimited);
        assert_eq!(f.retry_after, Some(Duration::from_secs(5)));
    }

    #[test]
    fn oversized_audio_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        // OpenAI 仍送未壓縮 WAV，用它測上限（Groq 已改 Opus，同樣長度遠低於上限）。
        let samples = vec![0.0f32; 12_600_000]; // WAV > 25_000_000
        let f = send_to(
            profile(ProviderId::OpenAI).unwrap(),
            &base,
            "k",
            "whisper-large-v3",
            &samples,
            &[],
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert_eq!(f.kind, FailureKind::Rejected);
        assert!(!f.sent);
        assert!(listener.accept().is_err(), "no connection should be made");
    }

    #[test]
    fn missing_consent_blocks_before_key() {
        let f = transcribe_timed(
            ProviderId::Groq,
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
        assert!(f.user_message.contains("Groq"));
    }

    #[test]
    fn cancelled_before_consent_is_not_sent() {
        let f = transcribe_timed(
            ProviderId::Groq,
            &[0.0; 160],
            &[],
            &settings(serde_json::json!({"groq_stt_consent": true})),
            &AtomicBool::new(true),
            Duration::from_secs(5),
            &mut None,
        )
        .unwrap_err();
        assert_eq!(f.kind, FailureKind::Cancelled);
        assert!(!f.sent);
    }

    #[test]
    fn success_parses_text_and_rejects_bad_json() {
        let (base, h) = mock(reply("200 OK", "", r#"{"text":" 你好 "}"#));
        assert_eq!(send(&base, ProviderId::Mistral).unwrap(), "你好");
        h.join().unwrap();
        let (base, h) = mock(reply("200 OK", "", "nope"));
        let f = send(&base, ProviderId::OpenAI).unwrap_err();
        h.join().unwrap();
        assert_eq!(f.kind, FailureKind::Transient);
        assert!(f.sent);
        let (base, h) = mock(reply("200 OK", "", r#"{"nottext":1}"#));
        assert_eq!(
            send(&base, ProviderId::Groq).unwrap_err().kind,
            FailureKind::Transient
        );
        h.join().unwrap();
    }

    #[test]
    fn multipart_carries_bearer_and_file() {
        let (base, h) = mock(reply("200 OK", "", r#"{"text":"ok"}"#));
        send(&base, ProviderId::Groq).unwrap();
        let req = String::from_utf8_lossy(&h.join().unwrap()).to_string();
        let lower = req.to_lowercase();
        assert!(req.starts_with("POST /v1/audio/transcriptions"));
        assert!(lower.contains("authorization: bearer test-key"));
        assert!(lower.contains("content-type: multipart/form-data"));
        assert!(req.contains(r#"name="file"; filename="audio.ogg""#));
        assert!(lower.contains("content-type: audio/ogg"));
        assert!(req.contains(r#"name="model""#) && req.contains(r#"name="prompt""#));
    }
}
