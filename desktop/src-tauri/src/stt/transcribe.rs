//! transcribe.cpp provider：Whisper 與 Qwen3-ASR 共用 GGUF/Metal runtime。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::Duration;

use anyhow::{Context, Result};
use transcribe_cpp::{
    CancelToken, Model, RunExtension, RunOptions, Session, Task, WhisperRunOptions,
};

use super::registry::{ModelFamily, ModelSpec};
use super::{SttEngine, SttRequest};

fn init_backends_once() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if let Err(_e) = transcribe_cpp::init_backends_default() {
            tracing::warn!("transcribe-cpp backend init failed: [details omitted]");
        }
    });
}

/// 解碼期間多久檢查一次取消（Esc 到放掉引擎鎖的延遲上限，另加 whisper 一個解碼步驟）。
const CANCEL_POLL: Duration = Duration::from_millis(20);

/// 在 `run` 執行期間由監看執行緒輪詢 `should_abort`，成立就呼叫一次 `abort`
/// （transcribe.cpp 在解碼步驟之間輪詢 abort callback）。`run` 一結束（含 panic）
/// 就喚醒並收掉監看執行緒，不拖慢正常的辨識。
fn run_with_abort<T>(
    should_abort: impl Fn() -> bool + Sync,
    abort: impl Fn() + Sync,
    run: impl FnOnce() -> T,
) -> T {
    struct Finished<'a> {
        done: &'a AtomicBool,
        watcher: std::thread::Thread,
    }
    impl Drop for Finished<'_> {
        fn drop(&mut self) {
            self.done.store(true, Ordering::SeqCst);
            self.watcher.unpark();
        }
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                if should_abort() {
                    abort();
                    return;
                }
                std::thread::park_timeout(CANCEL_POLL);
            }
        });
        let _finished = Finished {
            done: &done,
            watcher: watcher.thread().clone(),
        };
        run()
    })
}

/// 中止的解碼一律當成取消：不採用中止前已完成片段的部分結果。
fn run_error(error: transcribe_cpp::Error, label: &str) -> anyhow::Error {
    match error {
        transcribe_cpp::Error::Aborted { .. } => anyhow::anyhow!("已取消"),
        error => anyhow::Error::new(error).context(format!("{label} transcription run")),
    }
}

pub struct TranscribeEngine {
    spec: &'static ModelSpec,
    model_path: PathBuf,
    session: Option<Session>,
}

impl TranscribeEngine {
    pub fn new(spec: &'static ModelSpec, model_path: PathBuf) -> Self {
        Self {
            spec,
            model_path,
            session: None,
        }
    }

    fn run_options(&self, req: &SttRequest<'_>) -> RunOptions {
        let family = match self.spec.family {
            ModelFamily::Whisper => Some(RunExtension::Whisper(WhisperRunOptions {
                initial_prompt: req.initial_prompt.clone(),
                // prototype 經驗：condition_on_previous_text=False 降低幻覺循環
                condition_on_prev_tokens: Some(false),
                ..Default::default()
            })),
            // ShuoType 鎖定的 transcribe.cpp 0.1.1 可接受 BCP-47 language hint，
            // 但沒有 Whisper initial_prompt extension；pipeline 目前固定傳 zh
            // （見 pipeline.rs 的 SttRequest 與 stt::request_language）。
            ModelFamily::Qwen3Asr => None,
        };
        RunOptions {
            task: Task::Transcribe,
            language: req.language.map(str::to_string),
            family,
            ..Default::default()
        }
    }
}

impl SttEngine for TranscribeEngine {
    fn id(&self) -> &str {
        self.spec.id
    }

    fn is_loaded(&self) -> bool {
        self.session.is_some()
    }

    fn load(&mut self) -> Result<()> {
        if self.session.is_some() {
            return Ok(());
        }
        crate::models::verify_model_file(&self.model_path, self.spec.sha256).with_context(
            || {
                format!(
                    "verify STT model {} ({})",
                    self.spec.label,
                    self.model_path.display()
                )
            },
        )?;
        init_backends_once();
        let t0 = std::time::Instant::now();
        let model = Model::load(&self.model_path)
            .with_context(|| format!("load STT model {}", self.model_path.display()))?;
        let backend = model.backend().to_string();
        let session = model.session().context("create STT session")?;
        tracing::info!(
            "STT '{}' ({:?}) loaded in {:.1}s (backend: {})",
            self.spec.id,
            self.spec.family,
            t0.elapsed().as_secs_f32(),
            backend,
        );
        self.session = Some(session);
        Ok(())
    }

    fn unload(&mut self) {
        self.session = None;
    }

    fn transcribe(&mut self, req: &SttRequest<'_>) -> Result<String> {
        self.load()?;
        // 先建 options 再借用 session，避免同時對 self 做 immutable/mutable borrow。
        let options = self.run_options(req);
        let session = self.session.as_mut().expect("loaded above");
        let transcript = session
            .run(req.audio, &options)
            .with_context(|| format!("{} transcription run", self.spec.label))?;
        Ok(transcript.text.trim().to_string())
    }

    fn transcribe_cancellable(
        &mut self,
        req: &SttRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        self.load()?;
        let options = self.run_options(req);
        let label = self.spec.label;
        let session = self.session.as_mut().expect("loaded above");
        // 每次辨識用新的 token：上一次中止留下的取消狀態不會影響這次。
        let token = CancelToken::new();
        session.set_cancel_token(&token);
        let result = run_with_abort(
            || cancel.load(Ordering::SeqCst) || crate::SHUTTING_DOWN.load(Ordering::SeqCst),
            || token.cancel(),
            || session.run(req.audio, &options),
        );
        session.clear_cancel_token();
        match result {
            Ok(transcript) => Ok(transcript.text.trim().to_string()),
            Err(error) => Err(run_error(error, label)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::registry;

    fn request<'a>(audio: &'a [f32]) -> SttRequest<'a> {
        SttRequest {
            audio,
            language: Some("zh"),
            initial_prompt: Some("ShuoType、PyTorch。".into()),
        }
    }

    #[test]
    fn whisper_keeps_language_and_prompt_extension() {
        let spec = registry::find("large-v3-turbo").unwrap();
        let engine = TranscribeEngine::new(spec, registry::model_path(spec));
        let audio = [];
        let options = engine.run_options(&request(&audio));
        assert_eq!(options.language.as_deref(), Some("zh"));
        match options.family {
            Some(RunExtension::Whisper(options)) => {
                assert_eq!(
                    options.initial_prompt.as_deref(),
                    Some("ShuoType、PyTorch。")
                );
                assert_eq!(options.condition_on_prev_tokens, Some(false));
            }
            _ => panic!("Whisper model must use Whisper run extension"),
        }
    }

    /// Esc 在解碼中途按下：監看執行緒要叫醒原生 abort，讓辨識提早結束、放掉引擎鎖。
    #[test]
    fn abort_fires_while_run_is_in_progress() {
        let cancel = AtomicBool::new(false);
        let aborted = AtomicBool::new(false);
        let started = std::time::Instant::now();
        let finished_by_abort = run_with_abort(
            || cancel.load(Ordering::SeqCst),
            || aborted.store(true, Ordering::SeqCst),
            || {
                // 模擬長解碼：中途按 Esc，之後只在 abort 被呼叫後才結束。
                cancel.store(true, Ordering::SeqCst);
                while !aborted.load(Ordering::SeqCst) {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "abort never fired"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
                true
            },
        );
        assert!(finished_by_abort);
    }

    #[test]
    fn quick_run_neither_aborts_nor_waits_for_poll() {
        let aborted = AtomicBool::new(false);
        let started = std::time::Instant::now();
        let value = run_with_abort(|| false, || aborted.store(true, Ordering::SeqCst), || 7);
        assert_eq!(value, 7);
        assert!(!aborted.load(Ordering::SeqCst));
        // 正常辨識不能被輪詢間隔拖慢。
        assert!(started.elapsed() < CANCEL_POLL * 5);
    }

    #[test]
    fn panicking_run_does_not_hang_watcher() {
        let result = std::panic::catch_unwind(|| {
            run_with_abort(|| false, || {}, || -> u8 { panic!("decode crashed") })
        });
        assert!(result.is_err());
    }

    #[test]
    fn aborted_run_reads_as_cancelled_not_failure() {
        let aborted = transcribe_cpp::Error::Aborted {
            message: "aborted".into(),
            partial: None,
        };
        assert_eq!(run_error(aborted, "Whisper").to_string(), "已取消");
        let other = transcribe_cpp::Error::Backend("metal".into());
        assert!(run_error(other, "Whisper")
            .to_string()
            .contains("transcription run"));
    }

    #[test]
    fn qwen_keeps_supported_language_hint_but_ignores_whisper_prompt() {
        let spec = registry::find("qwen3-asr-1.7b-q8_0").unwrap();
        let engine = TranscribeEngine::new(spec, registry::model_path(spec));
        let audio = [];
        let options = engine.run_options(&request(&audio));
        assert_eq!(options.language.as_deref(), Some("zh"));
        assert!(options.family.is_none());
    }
}
