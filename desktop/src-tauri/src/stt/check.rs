//! 設定頁的「連線測試」：確認金鑰有效，而且有「語音辨識」這個權限。
//!
//! 做法：對各家**真正的辨識端點**送一個不含音訊的請求（缺 file／空本文）。
//! - 金鑰無效 → 401；金鑰有效但沒有辨識權限 → 401／403（各家不同，見下表）；
//!   都通過 → 因為缺音訊回 400／422。辨識沒有開始，不送音訊、不計費。
//! - 不再用「列出模型」：OpenAI、ElevenLabs 的受限金鑰把「列出模型」和「辨識」分成
//!   不同權限（OpenAI `api.model.read` vs `api.model.request`；ElevenLabs 依端點限制），
//!   只開辨識權限的金鑰會被列模型擋下，連線測試誤判失敗。
//! - Gemini 例外：辨識走 chat/completions，缺內容時也回 400，與「金鑰無效」的 400
//!   分不開；Gemini 金鑰沒有逐端點權限，改用官方 `models.list` 並讀 `reason`。
//!
//! 依據（2026-11-11 查證）：
//! - 各家假金鑰實測：六家辨識端點在缺檔案時都先回 401，代表先驗證金鑰再檢查內容；
//!   Gemini 金鑰無效回 400 `API_KEY_INVALID`（不是 401）。
//! - ElevenLabs `docs/eleven-api/resources/errors`：401 authentication_error；
//!   403 authorization_error／`insufficient_permissions`；402 payment_required。
//!   受限金鑰缺端點權限實測回 401 舊格式 `detail.status = missing_permissions`（2026-11-29）。
//! - OpenAI `guides/error-codes`：401 也涵蓋「金鑰沒有該端點權限」；403 地區不支援；
//!   429 的 `credit_balance_exhausted`、spend／usage limit 屬於額度。
//!   `guides/rbac`：`/v1/models` 需 List models Read，`/v1/audio` 需 Model capabilities Request。
//! - Deepgram `docs/errors`：401 `INVALID_AUTH`／`INSUFFICIENT_PERMISSIONS`；
//!   403 專案沒有該模型的使用權；402 額度不足。
//! - Groq 花費上限是 400 `blocked_api_access`（沿用 `openai_compat` 的既有分類）；
//!   Mistral 402 需要先儲值。

use anyhow::Result;
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::failure::{code_at, parse_lenient};
use super::http;
use super::provider::ProviderId;

const TIMEOUT: Duration = Duration::from_secs(15);
const GEMINI_MODELS_URL: &str = "https://generativelanguage.googleapis.com/v1beta/models";

/// 連線測試確認到的程度。只有 `Transcription` 能證明辨識權限沒問題；
/// `KeyOnly` 只證明金鑰本身有效（例如服務忙碌，或回應看不出是不是因為缺音訊才拒絕）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verified {
    Transcription,
    KeyOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOk {
    pub message: String,
    pub verified: Verified,
}

/// 連線測試。Ok＝金鑰可用（`verified` 說明確認到哪一層），Err＝使用者要處理的問題。
pub async fn check(id: ProviderId, model: &str) -> Result<ProbeOk> {
    let n = id.info().display_name;
    let key = tokio::task::spawn_blocking(move || super::request_key_for_check(id))
        .await
        .map_err(|_| anyhow::anyhow!("鑰匙圈讀取中斷"))?
        .ok_or_else(|| {
            anyhow::anyhow!("無法讀取 {n} 的金鑰，請確認已儲存並允許 macOS 鑰匙圈存取。")
        })?;
    http::key_usable(&key, n).map_err(|f| anyhow::anyhow!("{}", f.user_message))?;
    let request = probe(id, model, &key)?;
    let reply = http::send_cancellable(request, n, &AtomicBool::new(false), &mut None)
        .await
        .map_err(|f| anyhow::anyhow!("{}", f.user_message))?;
    interpret(id, model, reply.status, &reply.body).map_err(|message| anyhow::anyhow!(message))
}

/// 不含音訊的探測請求。
fn probe(id: ProviderId, model: &str, key: &str) -> Result<reqwest::RequestBuilder> {
    let client = http::client(TIMEOUT)?;
    let sensitive = |value: String| {
        http::sensitive_header(&value)
            .ok_or_else(|| anyhow::anyhow!("金鑰格式不正確，請重新貼上。"))
    };
    Ok(match id {
        ProviderId::ElevenLabs => client
            .post(super::elevenlabs::ENDPOINT)
            .header("xi-api-key", sensitive(key.to_string())?)
            .multipart(reqwest::multipart::Form::new().text("model_id", model.to_string())),
        ProviderId::Deepgram => client
            .post(reqwest::Url::parse_with_params(
                &super::deepgram::listen_url(super::deepgram::BASE_URL),
                &[("model", model), ("language", super::deepgram::LANGUAGE)],
            )?)
            .header(
                reqwest::header::AUTHORIZATION,
                sensitive(format!("Token {key}"))?,
            )
            .header(reqwest::header::CONTENT_TYPE, "audio/wav")
            .body(Vec::new()),
        // 查選定的模型：同時確認金鑰有效、這個模型存在且這把金鑰可用。
        ProviderId::Gemini => client
            .get(format!("{GEMINI_MODELS_URL}/{model}"))
            .header("x-goog-api-key", sensitive(key.to_string())?),
        ProviderId::Groq | ProviderId::OpenAI | ProviderId::Mistral => {
            let profile = super::openai_compat::profile(id)
                .ok_or_else(|| anyhow::anyhow!("不支援的辨識服務"))?;
            client
                .post(super::openai_compat::transcriptions_url(profile.base_url))
                .header(
                    reqwest::header::AUTHORIZATION,
                    sensitive(format!("Bearer {key}"))?,
                )
                .multipart(reqwest::multipart::Form::new().text("model", model.to_string()))
        }
        ProviderId::Local => anyhow::bail!("本機模型不需要測試連線"),
    })
}

fn gemini_reason(v: Option<&Value>) -> Option<String> {
    v?.get("error")?
        .get("details")?
        .as_array()?
        .iter()
        .find_map(|d| d.get("reason").and_then(Value::as_str).map(str::to_string))
}

/// 缺音訊的 400／422 才能證明「金鑰與辨識權限都過了，只差音訊」；回應要真的提到缺檔案或音訊。
fn missing_audio(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body).to_lowercase();
    ["file", "audio", "cloud_storage_url"]
        .iter()
        .any(|w| text.contains(w))
}

/// 依狀態碼與錯誤代碼判讀；純函式，方便以各家實際回應測試。
pub fn interpret(id: ProviderId, model: &str, status: u16, body: &[u8]) -> Result<ProbeOk, String> {
    let n = id.info().display_name;
    let verified = |message: String| {
        Ok(ProbeOk {
            message,
            verified: Verified::Transcription,
        })
    };
    let key_only = |message: String| {
        Ok(ProbeOk {
            message,
            verified: Verified::KeyOnly,
        })
    };
    let ok = || verified(format!("{n} 金鑰有效，也有語音辨識權限。"));
    // 被拒絕的原因看不出是缺音訊：金鑰多半有效，但辨識權限沒確認到。
    let rejected_unclear = || key_only(format!("{n} 金鑰有效；辨識權限要等下次聽寫才能確認。"));
    let missing_or_unclear = || {
        if missing_audio(body) {
            ok()
        } else {
            rejected_unclear()
        }
    };
    let invalid = || Err(format!("{n} 金鑰無效或已過期，請到 {n} 重新建立後貼上。"));
    let busy = || {
        key_only(format!(
            "{n} 金鑰有效；服務目前請求太多，聽寫時會自動稍後再試。"
        ))
    };
    let server = || Err(format!("{n} 服務暫時有問題（HTTP {status}），請稍後再試。"));
    if status >= 500 {
        return server();
    }
    // 錯誤本文只解析一次，各欄位都從這份讀。
    let parsed = parse_lenient(body);
    let parsed = parsed.as_ref();
    match id {
        ProviderId::ElevenLabs => {
            let code = code_at(parsed, &[&["detail", "code"], &["detail", "status"]]);
            let typ = code_at(parsed, &[&["detail", "type"]]);
            match status {
                200..=299 => ok(),
                400 | 422 => missing_or_unclear(),
                // 舊格式的額度用完也回 401（與聽寫的分類一致）。
                401 if matches!(code.as_deref(), Some("quota_exceeded" | "insufficient_credits")) => {
                    Err("ElevenLabs 金鑰有效，但額度已用完。".into())
                }
                // 權限不足：官方文件寫 403 insufficient_permissions；受限金鑰實測回 401 missing_permissions。
                401 | 403
                    if matches!(
                        code.as_deref(),
                        Some("insufficient_permissions" | "missing_permissions")
                    ) || (status == 403 && typ.as_deref() == Some("authorization_error")) =>
                {
                    Err("ElevenLabs 金鑰有效，但沒有開放 Speech to Text 權限；請到 ElevenLabs 編輯這把金鑰，開啟 Speech to Text。".into())
                }
                401 => invalid(),
                402 => Err("ElevenLabs 金鑰有效，但額度不足，請到 ElevenLabs 儲值或升級方案。".into()),
                403 => Err("ElevenLabs 拒絕了這個請求；如果金鑰設了 IP 限制，請加入這台電腦的 IP。".into()),
                429 if matches!(code.as_deref(), Some("quota_exceeded" | "insufficient_credits")) => {
                    Err("ElevenLabs 金鑰有效，但額度已用完。".into())
                }
                429 => busy(),
                _ => Err(format!("ElevenLabs 回應無法判讀（HTTP {status}）。")),
            }
        }
        ProviderId::Deepgram => {
            let code = code_at(parsed, &[&["err_code"], &["category"]]);
            match status {
                200..=299 => ok(),
                400 => missing_or_unclear(),
                401 if code.as_deref() == Some("INSUFFICIENT_PERMISSIONS") => Err(
                    "Deepgram 金鑰有效，但權限不足以辨識語音；請在 Deepgram 建立 Member 以上角色的金鑰。".into(),
                ),
                401 => invalid(),
                402 => Err("Deepgram 金鑰有效，但額度不足。".into()),
                403 => Err(format!("這個 Deepgram 專案沒有 {model} 模型的使用權。")),
                429 => busy(),
                _ => Err(format!("Deepgram 回應無法判讀（HTTP {status}）。")),
            }
        }
        ProviderId::Gemini => {
            let reason = gemini_reason(parsed);
            let message = code_at(parsed, &[&["error", "message"]]).unwrap_or_default();
            match status {
                // Gemini 金鑰沒有逐端點的權限；查得到選定模型就能辨識。
                200..=299 => verified(format!("Google Gemini 金鑰有效，{model} 可以使用。")),
                404 => Err(format!("Google Gemini 找不到 {model} 模型，或這把金鑰不能使用它。")),
                400 if reason.as_deref() == Some("API_KEY_INVALID") => invalid(),
                400 if message.contains("location is not supported") => {
                    Err("Google Gemini API 不支援目前所在的地區。".into())
                }
                401 => invalid(),
                403 if reason.as_deref() == Some("API_KEY_SERVICE_BLOCKED") => Err(
                    "這把 Google 金鑰被限制只能使用其他 API；請在 Google Cloud 的金鑰限制中加入 Generative Language API。".into(),
                ),
                403 if reason.as_deref() == Some("SERVICE_DISABLED") => Err(
                    "這把金鑰所屬的專案尚未啟用 Generative Language API。".into(),
                ),
                403 => Err("Google Gemini 拒絕了這把金鑰（權限不足）。".into()),
                429 => key_only("Google Gemini 金鑰有效；目前免費額度用完或請求太多，稍後會恢復。".into()),
                _ => Err(format!("Google Gemini 回應無法判讀（HTTP {status}）。")),
            }
        }
        ProviderId::Groq | ProviderId::OpenAI | ProviderId::Mistral => {
            // Mistral 的錯誤物件在根層；Groq／OpenAI 在 `error` 底下。
            let code = code_at(parsed, &[&["error", "code"], &["code"]]);
            let typ = code_at(parsed, &[&["error", "type"], &["type"]]);
            let model_problem = || Err(format!("{n} 目前無法使用 {model} 模型。"));
            match (id, status) {
                (ProviderId::Groq, 400) if code.as_deref() == Some("blocked_api_access") => {
                    Err("Groq 金鑰有效，但帳號已達花費上限，請到 Groq 後台調整。".into())
                }
                (_, 400 | 404 | 422)
                    if code.as_deref().is_some_and(|c| c.starts_with("model_"))
                        || (id == ProviderId::Mistral
                            && super::openai_compat::mistral_invalid_model(
                                code.as_deref(),
                                typ.as_deref(),
                            )) =>
                {
                    model_problem()
                }
                (_, 200..=299) => ok(),
                (_, 400 | 422) => missing_or_unclear(),
                // 與聽寫共用同一套 401 判讀（無效金鑰／缺辨識權限／IP 限制）。
                (ProviderId::OpenAI, 401) => {
                    Err(super::openai_compat::openai_401(code.as_deref(), parsed)
                        .1
                        .into())
                }
                (_, 401) => invalid(),
                (ProviderId::Mistral, 402) => {
                    Err(super::openai_compat::mistral_billing_message(code.as_deref()).into())
                }
                (ProviderId::OpenAI, 403) => Err("OpenAI API 不支援目前所在的地區。".into()),
                (_, 403) => Err(format!("{n} 拒絕了這把金鑰（權限不足）。")),
                (_, 404) => model_problem(),
                (ProviderId::OpenAI, 429)
                    if matches!(
                        code.as_deref(),
                        Some(
                            "credit_balance_exhausted"
                                | "insufficient_quota"
                                | "organization_spend_limit_exceeded"
                                | "project_spend_limit_exceeded"
                                | "organization_usage_limit_exceeded"
                        )
                    ) || typ.as_deref() == Some("insufficient_quota") =>
                {
                    Err("OpenAI 金鑰有效，但餘額或用量上限不足，請到 OpenAI 後台處理。".into())
                }
                (_, 429) => busy(),
                _ => Err(format!("{n} 回應無法判讀（HTTP {status}）。")),
            }
        }
        ProviderId::Local => Err("本機模型不需要測試連線".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderId::*;

    fn passes(id: ProviderId, status: u16, body: &str) -> bool {
        interpret(id, "m", status, body.as_bytes()).is_ok()
    }
    fn message(id: ProviderId, status: u16, body: &str) -> String {
        match interpret(id, "m", status, body.as_bytes()) {
            Ok(ProbeOk { message, .. }) | Err(message) => message,
        }
    }

    /// 探測請求打的是各家正式辨識同一個端點（Gemini 例外，查模型），金鑰標頭標成 sensitive。
    #[test]
    fn probes_hit_the_transcription_endpoints() {
        let cases = [
            (
                ElevenLabs,
                "https://api.elevenlabs.io/v1/speech-to-text",
                "xi-api-key",
            ),
            (
                Deepgram,
                "https://api.deepgram.com/v1/listen?model=m&language=multi",
                "authorization",
            ),
            (
                Gemini,
                "https://generativelanguage.googleapis.com/v1beta/models/m",
                "x-goog-api-key",
            ),
            (
                Groq,
                "https://api.groq.com/openai/v1/audio/transcriptions",
                "authorization",
            ),
            (
                OpenAI,
                "https://api.openai.com/v1/audio/transcriptions",
                "authorization",
            ),
            (
                Mistral,
                "https://api.mistral.ai/v1/audio/transcriptions",
                "authorization",
            ),
        ];
        for (id, url, header) in cases {
            let request = probe(id, "m", "k").unwrap().build().unwrap();
            assert_eq!(request.url().as_str(), url, "{id:?}");
            assert!(request.headers()[header].is_sensitive(), "{id:?}");
        }
        assert_eq!(
            probe(Deepgram, "m", "k")
                .unwrap()
                .build()
                .unwrap()
                .headers()["authorization"],
            "Token k"
        );
    }

    // 以下 401／400 本文是 2026-11-11 用假金鑰實際打各家端點拿到的回應。
    const ELEVEN_401: &str = r#"{"detail":{"type":"authentication_error","code":"unauthorized","message":"Invalid API key","status":"invalid_api_key"}}"#;
    const GEMINI_400: &str = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID","domain":"googleapis.com"}]}}"#;
    const OPENAI_401: &str = r#"{"error":{"message":"Incorrect API key provided: fake****","type":"invalid_request_error","param":null,"code":"invalid_api_key"}}"#;
    const GROQ_401: &str = r#"{"error":{"message":"Invalid API Key","type":"invalid_request_error","code":"invalid_api_key"}}"#;
    const MISTRAL_401: &str = r#"{"detail":"Invalid API Key"}"#;
    const DEEPGRAM_401: &str = r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#;

    #[test]
    fn invalid_keys_fail_for_every_provider() {
        for (id, status, body) in [
            (ElevenLabs, 401, ELEVEN_401),
            (Gemini, 400, GEMINI_400),
            (OpenAI, 401, OPENAI_401),
            (Groq, 401, GROQ_401),
            (Mistral, 401, MISTRAL_401),
            (Deepgram, 401, DEEPGRAM_401),
        ] {
            let m = message(id, status, body);
            assert!(!passes(id, status, body), "{id:?}");
            assert!(m.contains("金鑰無效"), "{id:?}: {m}");
        }
    }

    #[test]
    fn ambiguous_rejections_only_confirm_the_key() {
        let level = |id, status, body: &str| {
            interpret(id, "m", status, body.as_bytes()).map(|p| p.verified)
        };
        // 回應沒提到缺音訊：可能是別的欄位錯，不能當成辨識權限沒問題。
        assert_eq!(
            level(
                ElevenLabs,
                422,
                r#"{"detail":[{"loc":["body","model_id"],"msg":"invalid"}]}"#
            ),
            Ok(Verified::KeyOnly)
        );
        assert_eq!(level(Groq, 429, "{}"), Ok(Verified::KeyOnly));
        assert_eq!(level(Gemini, 429, "{}"), Ok(Verified::KeyOnly));
        assert_eq!(
            level(
                ElevenLabs,
                422,
                r#"{"detail":[{"loc":["body","file"],"msg":"field required"}]}"#
            ),
            Ok(Verified::Transcription)
        );
        // Mistral 模型無效不算通過。
        assert!(!passes(
            Mistral,
            400,
            r#"{"object":"error","message":"Invalid model","type":"invalid_model","code":"1500"}"#
        ));
        // ElevenLabs 舊格式額度用完（401）不誤判成金鑰無效。
        assert!(
            message(ElevenLabs, 401, r#"{"detail":{"status":"quota_exceeded"}}"#).contains("額度")
        );
        assert!(message(Mistral, 402, r#"{"object":"error","code":"2300"}"#).contains("花費上限"));
        assert!(message(Gemini, 404, "{}").contains("找不到"));
    }

    #[test]
    fn missing_audio_means_key_and_transcription_permission_are_fine() {
        for (id, status, body) in [
            (
                ElevenLabs,
                400,
                r#"{"detail":{"type":"validation_error","code":"missing_required_field","param":"file"}}"#,
            ),
            (
                ElevenLabs,
                422,
                r#"{"detail":[{"loc":["body","file"],"msg":"field required"}]}"#,
            ),
            (
                OpenAI,
                400,
                r#"{"error":{"message":"you must provide a file","type":"invalid_request_error","param":"file","code":null}}"#,
            ),
            (
                Groq,
                400,
                r#"{"error":{"message":"file or url must be provided","type":"invalid_request_error"}}"#,
            ),
            (
                Mistral,
                422,
                r#"{"detail":[{"loc":["body","file"],"msg":"Field required"}]}"#,
            ),
            (
                Deepgram,
                400,
                r#"{"err_code":"Bad Request","err_msg":"Bad Request: failed to process audio"}"#,
            ),
            (
                Gemini,
                200,
                r#"{"models":[{"name":"models/gemini-3.5-flash-lite"}]}"#,
            ),
        ] {
            // 不只要通過，還要確認到「辨識權限」這一層（不能降成只確認金鑰）。
            assert_eq!(
                interpret(id, "m", status, body.as_bytes()).map(|p| p.verified),
                Ok(Verified::Transcription),
                "{id:?} {status}"
            );
        }
        // 數字代碼也認得（Mistral 模型無效）。
        assert!(!passes(Mistral, 400, r#"{"object":"error","code":1500}"#));
    }

    #[test]
    fn restricted_keys_without_transcription_permission_say_which_permission() {
        let eleven = message(
            ElevenLabs,
            403,
            r#"{"detail":{"type":"authorization_error","code":"insufficient_permissions"}}"#,
        );
        assert!(eleven.contains("Speech to Text"), "{eleven}");
        let eleven_legacy = message(
            ElevenLabs,
            401,
            r#"{"detail":{"status":"missing_permissions","message":"The API key you used is missing the permission speech_to_text to execute this operation."}}"#,
        );
        assert!(eleven_legacy.contains("Speech to Text"), "{eleven_legacy}");
        let openai = message(
            OpenAI,
            401,
            r#"{"error":{"message":"You have insufficient permissions for this operation. Missing scopes: api.model.request.","type":"invalid_request_error","code":null}}"#,
        );
        assert!(openai.contains("Model capabilities"), "{openai}");
        let deepgram = message(
            Deepgram,
            401,
            r#"{"err_code":"INSUFFICIENT_PERMISSIONS","err_msg":"User does not have sufficient permissions."}"#,
        );
        assert!(deepgram.contains("權限不足"), "{deepgram}");
        assert!(!passes(
            Deepgram,
            403,
            r#"{"err_code":"INSUFFICIENT_PERMISSIONS","err_msg":"Project does not have access to the requested model."}"#
        ));
    }

    #[test]
    fn billing_problems_fail_but_rate_limits_pass() {
        assert!(!passes(
            ElevenLabs,
            402,
            r#"{"detail":{"type":"payment_required"}}"#
        ));
        assert!(!passes(Mistral, 402, "{}"));
        assert!(!passes(Deepgram, 402, "{}"));
        assert!(!passes(
            Groq,
            400,
            r#"{"error":{"code":"blocked_api_access"}}"#
        ));
        assert!(!passes(
            OpenAI,
            429,
            r#"{"error":{"code":"credit_balance_exhausted"}}"#
        ));
        assert!(!passes(
            OpenAI,
            429,
            r#"{"error":{"type":"insufficient_quota","code":"insufficient_quota"}}"#
        ));
        assert!(!passes(
            ElevenLabs,
            429,
            r#"{"detail":{"code":"quota_exceeded"}}"#
        ));
        assert!(passes(
            OpenAI,
            429,
            r#"{"error":{"code":"rate_limit_exceeded"}}"#
        ));
        assert!(passes(Groq, 429, "{}"));
        assert!(passes(
            Gemini,
            429,
            r#"{"error":{"status":"RESOURCE_EXHAUSTED"}}"#
        ));
    }

    #[test]
    fn gemini_key_restrictions_and_region_are_explained() {
        let blocked = r#"{"error":{"code":403,"status":"PERMISSION_DENIED","details":[{"reason":"API_KEY_SERVICE_BLOCKED"}]}}"#;
        assert!(message(Gemini, 403, blocked).contains("Generative Language API"));
        let region = r#"{"error":{"code":400,"message":"User location is not supported for the API use.","status":"FAILED_PRECONDITION"}}"#;
        assert!(message(Gemini, 400, region).contains("地區"));
        // 400 但不是金鑰或地區問題：不能當成通過。
        assert!(!passes(
            Gemini,
            400,
            r#"{"error":{"status":"INVALID_ARGUMENT"}}"#
        ));
    }

    #[test]
    fn model_and_server_problems_fail() {
        assert!(!passes(
            Groq,
            404,
            r#"{"error":{"code":"model_not_found"}}"#
        ));
        assert!(!passes(
            OpenAI,
            400,
            r#"{"error":{"code":"model_not_found"}}"#
        ));
        for id in [ElevenLabs, Gemini, OpenAI, Groq, Mistral, Deepgram] {
            assert!(!passes(id, 503, "{}"), "{id:?}");
            assert!(!passes(id, 418, "{}"), "{id:?}");
        }
    }

    #[test]
    fn error_text_never_echoes_provider_messages() {
        let m = message(OpenAI, 401, OPENAI_401);
        assert!(!m.contains("fake"), "{m}");
    }

    /// 用假金鑰實際打六家的探測端點，確認請求組法正確、回應判讀為「金鑰無效」。
    /// 不含任何使用者資料、不送音訊。`cargo test --lib -- --ignored live_fake_key`
    #[test]
    #[ignore]
    fn live_fake_key_is_reported_invalid_by_every_provider() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (id, model) in [
            (ElevenLabs, "scribe_v2"),
            (Gemini, ""),
            (Groq, "whisper-large-v3"),
            (OpenAI, "gpt-transcribe"),
            (Mistral, "voxtral-mini-transcribe-latest"),
            (Deepgram, "nova-3"),
        ] {
            let request = probe(id, model, "shuotype_fake_probe_key_0000").unwrap();
            let reply = rt
                .block_on(http::send_cancellable(
                    request,
                    "test",
                    &AtomicBool::new(false),
                    &mut None,
                ))
                .unwrap_or_else(|f| panic!("{id:?}: {}", f.user_message));
            let verdict = interpret(id, model, reply.status, &reply.body);
            println!("{id:?} HTTP {} -> {verdict:?}", reply.status);
            assert!(
                verdict.as_ref().is_err_and(|m| m.contains("金鑰無效")),
                "{id:?}: {verdict:?}"
            );
        }
    }
}
