//! 雲端辨識服務的統一入口：每家服務實作同一組方法，共用流程（換手、手動重試、
//! 資料收據）只透過這裡呼叫，不再各自 `match` 服務。新增服務時只要在這裡加一個實作，
//! 並登記到 `cloud()`；`every_cloud_provider_has_an_adapter` 測試會檢查有沒有漏。

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::failure::SttFailure;
use super::provider::ProviderId;
use crate::settings::Settings;

pub trait CloudStt: Sync {
    fn id(&self) -> ProviderId;

    /// 辨識一段 16kHz mono 音訊。`terms` 是呼叫端依同意與開關決定可以送的詞，
    /// 各家自己再套欄位格式與數量上限。`request_started` 記第一個位元組送出的時間。
    fn transcribe_timed(
        &self,
        samples: &[f32],
        terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
        timeout: Duration,
        request_started: &mut Option<Instant>,
    ) -> Result<String, SttFailure>;

    /// 實際送出的語言設定（資料收據與歷史用）。
    fn request_language(&self, model: &str) -> &'static str;

    /// 這次請求實際會送出的詞數（與組請求共用同一條篩選路徑）。
    fn terms_sent(&self, model: &str, terms: &[String]) -> usize;

    /// 把錯誤回應分類（聽寫與契約測試共用）。
    fn classify(&self, status: u16, body: &[u8]) -> SttFailure;

    /// 用服務的單次上限辨識（手動重試用）。
    fn transcribe(
        &self,
        samples: &[f32],
        terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
    ) -> Result<String, SttFailure> {
        let cap = self
            .id()
            .info()
            .attempt_budget
            .map_or(Duration::from_secs(60), |b| b.hard_cap);
        self.transcribe_timed(samples, terms, settings, cancel, cap, &mut None)
    }
}

struct ElevenLabs;
struct Gemini;
struct Compat(ProviderId);
struct Deepgram;

static ELEVENLABS: ElevenLabs = ElevenLabs;
static GEMINI: Gemini = Gemini;
static GROQ: Compat = Compat(ProviderId::Groq);
static OPENAI: Compat = Compat(ProviderId::OpenAI);
static MISTRAL: Compat = Compat(ProviderId::Mistral);
static DEEPGRAM: Deepgram = Deepgram;

/// 雲端服務的實作；本機回 None。
pub fn cloud(id: ProviderId) -> Option<&'static dyn CloudStt> {
    Some(match id {
        ProviderId::ElevenLabs => &ELEVENLABS,
        ProviderId::Gemini => &GEMINI,
        ProviderId::Groq => &GROQ,
        ProviderId::OpenAI => &OPENAI,
        ProviderId::Mistral => &MISTRAL,
        ProviderId::Deepgram => &DEEPGRAM,
        ProviderId::Local => return None,
    })
}

impl CloudStt for ElevenLabs {
    fn id(&self) -> ProviderId {
        ProviderId::ElevenLabs
    }
    fn transcribe_timed(
        &self,
        samples: &[f32],
        terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
        timeout: Duration,
        request_started: &mut Option<Instant>,
    ) -> Result<String, SttFailure> {
        super::elevenlabs::transcribe_timed(
            samples,
            terms,
            settings,
            cancel,
            timeout,
            request_started,
        )
    }
    fn request_language(&self, _model: &str) -> &'static str {
        "auto"
    }
    fn terms_sent(&self, _model: &str, terms: &[String]) -> usize {
        super::elevenlabs::keyterms(terms).len()
    }
    fn classify(&self, status: u16, body: &[u8]) -> SttFailure {
        super::elevenlabs::classify(status, body)
    }
}

impl CloudStt for Gemini {
    fn id(&self) -> ProviderId {
        ProviderId::Gemini
    }
    fn transcribe_timed(
        &self,
        samples: &[f32],
        _terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
        timeout: Duration,
        request_started: &mut Option<Instant>,
    ) -> Result<String, SttFailure> {
        // Gemini 不送詞彙。
        super::gemini::transcribe_timed(samples, settings, cancel, timeout, request_started)
    }
    fn request_language(&self, _model: &str) -> &'static str {
        "auto"
    }
    fn terms_sent(&self, _model: &str, _terms: &[String]) -> usize {
        0
    }
    fn classify(&self, status: u16, body: &[u8]) -> SttFailure {
        super::gemini::classify(status, body)
    }
}

impl CloudStt for Compat {
    fn id(&self) -> ProviderId {
        self.0
    }
    fn transcribe_timed(
        &self,
        samples: &[f32],
        terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
        timeout: Duration,
        request_started: &mut Option<Instant>,
    ) -> Result<String, SttFailure> {
        super::openai_compat::transcribe_timed(
            self.0,
            samples,
            terms,
            settings,
            cancel,
            timeout,
            request_started,
        )
    }
    fn request_language(&self, model: &str) -> &'static str {
        super::openai_compat::language_sent(self.0, model)
    }
    fn terms_sent(&self, model: &str, terms: &[String]) -> usize {
        super::openai_compat::terms_sent(self.0, model, terms)
    }
    fn classify(&self, status: u16, body: &[u8]) -> SttFailure {
        match self.0 {
            ProviderId::Groq => super::openai_compat::classify_groq(status, body),
            ProviderId::OpenAI => super::openai_compat::classify_openai(status, body),
            _ => super::openai_compat::classify_mistral(status, body),
        }
    }
}

impl CloudStt for Deepgram {
    fn id(&self) -> ProviderId {
        ProviderId::Deepgram
    }
    fn transcribe_timed(
        &self,
        samples: &[f32],
        terms: &[String],
        settings: &Settings,
        cancel: &AtomicBool,
        timeout: Duration,
        request_started: &mut Option<Instant>,
    ) -> Result<String, SttFailure> {
        super::deepgram::transcribe_timed(
            samples,
            terms,
            settings,
            cancel,
            timeout,
            request_started,
        )
    }
    fn request_language(&self, _model: &str) -> &'static str {
        super::deepgram::LANGUAGE_RECEIPT
    }
    fn terms_sent(&self, _model: &str, terms: &[String]) -> usize {
        super::deepgram::terms_sent(terms)
    }
    fn classify(&self, status: u16, body: &[u8]) -> SttFailure {
        super::deepgram::classify(status, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::failure::FailureKind;

    /// 每家雲端服務、每個模型都跑同一組檢查；新增服務或模型會自動納入。
    fn every_cloud_model() -> Vec<(&'static dyn CloudStt, &'static str)> {
        ProviderId::ALL
            .into_iter()
            .filter_map(cloud)
            .flat_map(|a| a.id().info().models.iter().map(move |m| (a, m.id)))
            .collect()
    }

    #[test]
    fn contract_every_model_is_registered_completely() {
        let models = every_cloud_model();
        assert!(models.len() >= 8, "{}", models.len());
        for (a, model) in models {
            let info = a.id().info();
            assert!(info.host.is_some(), "{model}: 收據需要網域");
            assert!(info.key_url.is_some(), "{model}: 要能打開金鑰頁");
            assert!(info.attempt_budget.is_some(), "{model}: 換手需要時間上限");
            assert!(!a.request_language(model).is_empty(), "{model}");
            assert_eq!(a.id().find_model(model).map(|m| m.id), Some(model));
        }
    }

    #[test]
    fn contract_terms_sent_never_exceeds_what_was_given() {
        let few: Vec<String> = vec!["ShuoType".into(), "語音".into()];
        let many: Vec<String> = (0..300).map(|i| format!("詞彙{i}")).collect();
        for (a, model) in every_cloud_model() {
            assert_eq!(a.terms_sent(model, &[]), 0, "{model}");
            assert!(a.terms_sent(model, &few) <= few.len(), "{model}");
            let n = a.terms_sent(model, &many);
            assert!(n <= 100, "{model}: 送出 {n} 個詞，超過各家上限");
        }
    }

    #[test]
    fn contract_error_classification_is_consistent_across_services() {
        for id in ProviderId::ALL {
            let Some(a) = cloud(id) else { continue };
            // 金鑰問題一律暫停整家、要使用者處理。
            let f = a.classify(401, b"");
            assert!(
                matches!(f.kind, FailureKind::Auth | FailureKind::Permission),
                "{id:?} 401 -> {:?}",
                f.kind
            );
            // 沒有本文的 429 是忙碌，不是額度用完。
            assert_eq!(
                a.classify(429, b"").kind,
                FailureKind::RateLimited,
                "{id:?} 429"
            );
            // 伺服器錯誤可以重試。
            assert_eq!(
                a.classify(503, b"").kind,
                FailureKind::Transient,
                "{id:?} 503"
            );
            // 帳務錯誤停整家，不是只停一個模型。
            let f = a.classify(402, b"");
            assert_eq!(f.kind, FailureKind::QuotaExhausted, "{id:?} 402");
            // 任何格式的本文都不能讓分類器 panic，也不能把回應內容帶進訊息。
            for body in [
                &b"not json"[..],
                b"[]",
                b"{\"error\":null}",
                b"\xff\xfe",
                b"{\"error\":{\"message\":\"SECRET\"}}",
            ] {
                for status in [400, 401, 403, 404, 413, 422, 429, 500] {
                    let f = a.classify(status, body);
                    assert!(!f.user_message.contains("SECRET"), "{id:?} {status}");
                    assert!(f.sent, "{id:?} {status}: 收到回應表示音訊已送出");
                }
            }
        }
    }

    #[test]
    fn contract_single_model_services_never_ask_to_switch_model() {
        // 設定頁只在服務有一個以上模型時顯示模型選單（SttServices 的 models.length > 1）；
        // 只有一個模型的服務，任何錯誤說明都不能叫使用者到設定換模型。
        let bodies: [&[u8]; 8] = [
            b"",
            br#"{"error":{"code":"model_not_found","message":"model"}}"#,
            br#"{"error":{"code":"model_decommissioned"}}"#,
            br#"{"object":"error","type":"invalid_model","code":"1500"}"#,
            br#"{"err_code":"Bad Request","err_msg":"No such model/language/tier combination found."}"#,
            br#"{"error":{"code":404,"status":"NOT_FOUND","message":"model"}}"#,
            br#"{"error":{"code":"model_not_found"}}"#,
            br#"{"detail":{"status":"model_not_found","message":"model"}}"#,
        ];
        for id in ProviderId::ALL {
            let Some(a) = cloud(id) else { continue };
            if id.info().models.len() > 1 {
                continue;
            }
            for status in [400, 403, 404, 422] {
                for body in bodies {
                    let m = a.classify(status, body).user_message;
                    assert!(!m.contains("換一個模型"), "{id:?} {status}: {m}");
                }
            }
        }
    }

    #[test]
    fn every_cloud_provider_has_an_adapter() {
        for id in ProviderId::ALL {
            match cloud(id) {
                Some(adapter) => {
                    assert!(id.is_cloud(), "{id:?}");
                    assert_eq!(adapter.id(), id);
                }
                None => assert!(!id.is_cloud(), "{id:?} 是雲端服務卻沒有實作"),
            }
        }
    }
}
