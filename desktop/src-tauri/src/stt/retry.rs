//! 單次手動辨識；不自動換手，也不重試第二次。
use super::failover::Attempt;
use super::failure::{kind_slug, SttFailure};
use super::health::Health;
use super::provider::ProviderId;
use crate::settings::Settings;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use std::time::Instant;

pub struct Outcome {
    pub result: Result<String, SttFailure>,
    pub attempt: Attempt,
}

pub fn transcribe(
    id: ProviderId,
    samples: &[f32],
    terms: &[String],
    settings: &Settings,
    cancel: &AtomicBool,
    policy_gate: &Mutex<()>,
) -> Outcome {
    let model = settings.stt_model(id).expect("cloud model").id;
    let started = Instant::now();
    let result = super::adapter::cloud(id)
        .expect("manual cloud retry")
        .transcribe(samples, terms, settings, cancel);
    let _gate = policy_gate.lock().unwrap();
    let result = run_with(id, model, super::health::global(), cancel, || result);
    let (outcome, sent) = match &result {
        Ok(_) => ("ok", true),
        Err(failure) => (kind_slug(failure.kind), failure.sent),
    };
    let attempt = Attempt {
        id,
        model,
        outcome,
        sent,
        ms: started.elapsed().as_millis() as u64,
    };
    super::quota::refresh_after_attempts(std::slice::from_ref(&attempt));
    Outcome { result, attempt }
}

fn run_with(
    id: ProviderId,
    model: &'static str,
    health: &Health,
    cancel: &AtomicBool,
    call: impl FnOnce() -> Result<String, SttFailure>,
) -> Result<String, SttFailure> {
    let result = call();
    // 設定交易已作廢的舊請求，不可重新暫停剛換好金鑰／模型的服務。
    if !cancel.load(Ordering::SeqCst) {
        match &result {
            Ok(_) => health.record_success(id, model),
            Err(failure) => health.record_failure(id, model, failure, chrono::Utc::now()),
        }
    }
    result
}

pub struct RetryText {
    pub raw: String,
    pub text: String,
    pub delivery_id: u64,
}

// 清空與 append 共用鎖；單純取消不變更世代，已外送仍須留收據。
static HISTORY_GENERATION: Mutex<u64> = Mutex::new(0);

/// 目前的清除世代。普通聽寫在開始處理時取得，寫回前交給 `with_current_history` 比對。
pub fn history_generation() -> u64 {
    *HISTORY_GENERATION.lock().unwrap()
}

/// 世代仍是 `generation` 才執行寫入（歷史、待取結果、最後交付、快速重試音訊）；
/// 清除歷史後，清除前開始的工作回傳 `None`、不寫回。持鎖到寫完，避免檢查後被清除越過；
/// `write` 內不可再取世代鎖。
pub fn with_current_history<T>(generation: u64, write: impl FnOnce() -> T) -> Option<T> {
    let current = HISTORY_GENERATION.lock().unwrap();
    if *current != generation {
        return None;
    }
    Some(write())
}

/// 會遞增或依賴「世代不變」的測試共用此鎖序列化，避免平行測試互相作廢。
#[cfg(test)]
pub(crate) static CLEAR_TEST_GATE: Mutex<()> = Mutex::new(());

pub struct History {
    recording_id: Option<String>,
    generation: u64,
}

impl History {
    pub fn new(recording_id: Option<&str>) -> Self {
        Self {
            recording_id: recording_id.map(str::to_string),
            generation: history_generation(),
        }
    }
    fn append(
        &self,
        entry: crate::history::NewEntry<'_>,
        attempt: &Attempt,
        keyterms: usize,
        enabled: bool,
        path: &std::path::Path,
    ) -> anyhow::Result<serde_json::Value> {
        // 清除歷史後才完成的重試不寫回；`with_current_history` 持鎖到寫完。
        with_current_history(self.generation, || {
            append_history(entry, attempt, keyterms, enabled, path)
        })
        .unwrap_or(Ok(serde_json::Value::Null))
    }
    /// 必須在重試的結果發布檢查之後呼叫；失敗／取消只留 metadata，不留未採用的文字。
    pub fn record(
        &self,
        result: &anyhow::Result<RetryText>,
        attempt: &Attempt,
        duration_s: f64,
        keyterms: usize,
        settings: &Settings,
        cancel: &AtomicBool,
    ) {
        let (raw, text, delivery_id, status) = match result {
            Ok(text) => (
                text.raw.as_str(),
                text.text.as_str(),
                Some(text.delivery_id),
                "recovered",
            ),
            Err(_)
                if cancel.load(Ordering::SeqCst) || crate::SHUTTING_DOWN.load(Ordering::SeqCst) =>
            {
                ("", "", None, "cancelled")
            }
            Err(_) => ("", "", None, "error"),
        };
        let entry = crate::history::NewEntry {
            raw,
            text,
            duration_s,
            status,
            polish: None,
            timings: Some(
                serde_json::json!({"delivery_id":delivery_id, "recording_id":self.recording_id.as_deref(),
            "stt_no_verbatim":attempt.id.info().capabilities.native_filler_removal && settings.stt_no_verbatim()}),
            ),
        };
        if self
            .append(
                entry,
                attempt,
                keyterms,
                settings.history_enabled() && settings.history_retention() != "none",
                &crate::history::history_path(),
            )
            .is_err()
        {
            tracing::warn!("retry history save failed: [details omitted]");
        }
    }
}

pub fn clear_history<T, E>(clear: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let mut generation = HISTORY_GENERATION.lock().unwrap();
    *generation = generation.wrapping_add(1);
    clear()
}

/// 共用手動重試的歷史寫入入口；由呼叫端決定成功、失敗或取消的終態。
pub fn append_history(
    mut entry: crate::history::NewEntry<'_>,
    attempt: &Attempt,
    keyterms: usize,
    history_enabled: bool,
    path: &std::path::Path,
) -> anyhow::Result<serde_json::Value> {
    if !history_enabled {
        return Ok(serde_json::Value::Null);
    }
    let mut timings = entry
        .timings
        .take()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    timings.extend(serde_json::json!({
        "manual_retry":true, "stt_provider":attempt.id.as_str(), "stt_model":attempt.model,
        "stt_language":super::request_language(attempt.id, attempt.model),
        "audio_destination":attempt.id.audio_destination(),
        "stt_ms":attempt.ms,
        "stt_attempts":[{"provider":attempt.id.as_str(),"model":attempt.model,"outcome":attempt.outcome,"ms":attempt.ms,"sent":attempt.sent}],
        "data_receipt":crate::pipeline::stt_receipts(std::slice::from_ref(attempt),entry.duration_s,|_,_|keyterms)
    }).as_object().unwrap().clone());
    entry.timings = Some(serde_json::Value::Object(timings));
    crate::history::append_entry(entry, path)
}

#[cfg(test)]
mod receipt_tests {
    use super::super::failover::Attempt;
    use super::*;

    use super::CLEAR_TEST_GATE;
    fn check_clear_before_late_receipt(status: &str) {
        let _serial = CLEAR_TEST_GATE.lock().unwrap();
        let root = crate::test_support::TempDir::new("shuotype-retry-clear");
        let path = root.join("history.jsonl");
        let ticket = History::new(None);
        clear_history(|| std::fs::write(&path, "")).unwrap();
        let attempt = Attempt {
            id: ProviderId::Gemini,
            model: "gemini-3.8-flash",
            outcome: "ok",
            sent: true,
            ms: 10,
        };
        ticket
            .append(
                crate::history::NewEntry {
                    raw: "synthetic old text",
                    text: "synthetic old text",
                    duration_s: 1.0,
                    status,
                    timings: None,
                    polish: None,
                },
                &attempt,
                0,
                true,
                &path,
            )
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "",
            "clear must reject pre-clear work"
        );
        // A retry begun after clear, including a plain cancellation, still has an audit trail.
        History::new(None)
            .append(
                crate::history::NewEntry {
                    raw: "",
                    text: "",
                    duration_s: 1.0,
                    status: "cancelled",
                    timings: None,
                    polish: None,
                },
                &attempt,
                0,
                true,
                &path,
            )
            .unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written.lines().count(), 1);
        let row: serde_json::Value = serde_json::from_str(written.lines().next().unwrap()).unwrap();
        // 重試紀錄與一般聽寫一樣記實際送出的語言與音訊去向。
        assert_eq!(row["timings"]["stt_language"], "auto");
        assert_eq!(
            row["timings"]["audio_destination"],
            ProviderId::Gemini.audio_destination()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn history_clear_drops_late_ordinary_dictation_write() {
        let _serial = CLEAR_TEST_GATE.lock().unwrap();
        let root = crate::test_support::TempDir::new("shuotype-dictation-clear");
        let path = root.join("history.jsonl");
        let write = |path: &std::path::Path| {
            crate::history::append_entry(
                crate::history::NewEntry {
                    raw: "synthetic old text",
                    text: "synthetic old text",
                    duration_s: 1.0,
                    status: "pasted",
                    timings: None,
                    polish: None,
                },
                path,
            )
            .unwrap();
        };
        // 普通聽寫在清除前開始，清除後才完成：不得寫回。
        let ticket = history_generation();
        clear_history(|| std::fs::write(&path, "")).unwrap();
        assert!(with_current_history(ticket, || write(&path)).is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        // 清除後才開始的聽寫照常寫入。
        assert!(with_current_history(history_generation(), || write(&path)).is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn history_clear_drops_late_successful_retry() {
        check_clear_before_late_receipt("recovered");
    }
    #[test]
    fn history_clear_drops_late_cancelled_retry() {
        check_clear_before_late_receipt("cancelled");
    }

    #[test]
    fn elevenlabs_retry_receipt_records_only_term_count() {
        let path = std::env::temp_dir()
            .join(format!("shuotype-retry-terms-{}", std::process::id()))
            .join("history.jsonl");
        let a = Attempt {
            id: ProviderId::ElevenLabs,
            model: "scribe_v2",
            outcome: "ok",
            ms: 7,
            sent: true,
        };
        let record = append_history(
            crate::history::NewEntry {
                raw: "",
                text: "",
                duration_s: 1.0,
                status: "recovered",
                timings: None,
                polish: None,
            },
            &a,
            3,
            true,
            &path,
        )
        .unwrap();
        assert_eq!(
            record["data_receipt"][0]["fields"],
            serde_json::json!(["audio", "keyterms"])
        );
        assert_eq!(record["data_receipt"][0]["keyterms"], 3);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn disabled_history_never_writes_retry_receipts() {
        let path = std::env::temp_dir()
            .join(format!("shuotype-disabled-retry-{}", std::process::id()))
            .join("history.jsonl");
        let _ = std::fs::remove_file(&path);
        let a = Attempt {
            id: ProviderId::Gemini,
            model: "gemini-3.8-flash",
            outcome: "ok",
            sent: true,
            ms: 17,
        };
        append_history(
            crate::history::NewEntry {
                raw: "",
                text: "",
                duration_s: 0.125,
                status: "recovered",
                timings: None,
                polish: None,
            },
            &a,
            0,
            false,
            &path,
        )
        .unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn manual_retry_receipts_cover_success_failure_and_cancel() {
        let root = crate::test_support::TempDir::new("shuotype-retry-receipts");
        let path = root.join("history.jsonl");
        for (status, outcome, sent, receipts) in [
            ("recovered", "ok", true, 1),
            ("error", "quota_exhausted", true, 1),
            ("cancelled", "cancelled", true, 1),
            ("error", "unreachable", false, 0),
        ] {
            let a = Attempt {
                id: ProviderId::Gemini,
                model: "gemini-3.8-flash",
                outcome,
                sent,
                ms: 17,
            };
            let record = append_history(
                crate::history::NewEntry {
                    raw: "",
                    text: "",
                    duration_s: 0.125,
                    status,
                    timings: None,
                    polish: None,
                },
                &a,
                0,
                true,
                &path,
            )
            .unwrap();
            assert_eq!(
                record["data_receipt"].as_array().unwrap().len(),
                receipts,
                "{status}"
            );
            assert_eq!(record["timings"]["stt_model"], "gemini-3.8-flash");
            assert_eq!(record["timings"]["stt_attempts"][0]["outcome"], outcome);
        }
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved.lines().count(), 4);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::super::failure::FailureKind;
    use super::*;

    #[test]
    fn cancelled_attempt_does_not_repause_changed_key() {
        let health = Health::new();
        let cancel = AtomicBool::new(false);
        let result = run_with(ProviderId::Gemini, "model", &health, &cancel, || {
            cancel.store(true, Ordering::SeqCst);
            Err(crate::stt::http::failure(FailureKind::Auth, "", true))
        });
        assert!(result.is_err());
        assert!(health.available(ProviderId::Gemini, "model", chrono::Utc::now()));
    }

    #[test]
    fn manual_failure_updates_health_without_failover() {
        for kind in [
            FailureKind::QuotaExhausted,
            FailureKind::Auth,
            FailureKind::Permission,
            FailureKind::RateLimited,
        ] {
            let health = Health::new();
            let f = crate::stt::http::failure(kind, "安全錯誤", true);
            let result = run_with(
                ProviderId::Gemini,
                "model",
                &health,
                &AtomicBool::new(false),
                || Err(f),
            );
            assert_eq!(result.unwrap_err().user_message, "安全錯誤");
            assert!(!health.available(ProviderId::Gemini, "model", chrono::Utc::now()));
        }
    }

    #[test]
    fn manual_success_resets_rate_limit_hit_count() {
        let health = Health::new();
        let now = chrono::Utc::now();
        let f = crate::stt::http::failure(FailureKind::RateLimited, "", true);
        for _ in 0..2 {
            health.record_failure(ProviderId::Gemini, "model", &f, now);
        }
        assert_eq!(
            run_with(
                ProviderId::Gemini,
                "model",
                &health,
                &AtomicBool::new(false),
                || Ok("文字".into())
            )
            .unwrap(),
            "文字"
        );
        health.record_failure(
            ProviderId::Gemini,
            "model",
            &f,
            now + chrono::Duration::seconds(61),
        );
        assert_eq!(
            health.status(
                ProviderId::Gemini,
                "model",
                now + chrono::Duration::seconds(61)
            ),
            Some(super::super::health::HealthStatus::Busy)
        );
    }
}
