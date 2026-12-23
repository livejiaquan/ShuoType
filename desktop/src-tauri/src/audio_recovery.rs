//! One failed cloud recording, memory only. Fixed lifetime, no automatic upload.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(120);
struct Clip {
    id: u64,
    samples: Arc<Vec<f32>>,
    terms: Vec<String>,
    /// 新服務（Groq、Deepgram、OpenAI、Mistral）只吃個人詞彙，不含畫面詞彙。
    personal_terms: Vec<String>,
    deadline: Instant,
    running: bool,
    cancel: Arc<AtomicBool>,
}
#[derive(Default)]
struct Inner {
    clip: Option<Clip>,
    next: u64,
}
#[derive(Default)]
pub struct AudioRecovery {
    inner: Mutex<Inner>,
    wake: Condvar,
}
#[derive(serde::Serialize)]
pub struct RecoveryStatus {
    pub id: u64,
    pub seconds_left: u64,
    pub running: bool,
}
pub struct RetryJob {
    pub id: u64,
    pub samples: Arc<Vec<f32>>,
    pub terms: Vec<String>,
    pub personal_terms: Vec<String>,
    pub cancel: Arc<AtomicBool>,
}
impl Inner {
    fn clear(&mut self) {
        if let Some(clip) = self.clip.take() {
            clip.cancel.store(true, Ordering::SeqCst);
        }
    }
    /// 進行中的重試不因到期被砍：結果回來前音訊與取消旗標都要留著；
    /// 重試失敗（`failed`）後若已過期，才在那時清掉。
    fn expire(&mut self, now: Instant) {
        if self
            .clip
            .as_ref()
            .is_some_and(|clip| !clip.running && now >= clip.deadline)
        {
            self.clear();
        }
    }
}
impl AudioRecovery {
    pub fn new() -> Arc<Self> {
        let recovery = Arc::new(Self::default());
        let weak = Arc::downgrade(&recovery);
        // One worker per app, never a thread per recording. Also clears while UI is hidden.
        std::thread::spawn(move || {
            while let Some(recovery) = weak.upgrade() {
                let mut inner = recovery.inner.lock().unwrap();
                inner.expire(Instant::now());
                // 重試進行中不會到期；等 `failed`／`finish` 喚醒，避免到期後空轉。
                let wait = inner
                    .clip
                    .as_ref()
                    .filter(|clip| !clip.running)
                    .map(|clip| clip.deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(Duration::from_secs(10));
                let _ = recovery.wake.wait_timeout(inner, wait).unwrap();
            }
        });
        recovery
    }
    pub fn clear(&self) {
        self.inner.lock().unwrap().clear();
        self.wake.notify_all();
    }
    pub fn clear_id(&self, id: u64) {
        let mut inner = self.inner.lock().unwrap();
        if inner.clip.as_ref().is_some_and(|clip| clip.id == id) {
            inner.clear();
        }
        self.wake.notify_all();
    }
    /// 收 `Arc`：聽寫在 state-machine 鎖內保留音訊，不能在鎖內複製最多數十 MB 的樣本。
    pub fn retain(
        &self,
        samples: impl Into<Arc<Vec<f32>>>,
        terms: Vec<String>,
        personal_terms: Vec<String>,
    ) {
        let samples = samples.into();
        let mut inner = self.inner.lock().unwrap();
        inner.clear();
        if samples.is_empty() || samples.len() > crate::audio::MAX_RECORDING_SAMPLES {
            return;
        }
        inner.next += 1;
        inner.clip = Some(Clip {
            id: inner.next,
            samples,
            terms,
            personal_terms,
            deadline: Instant::now() + TTL,
            running: false,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        self.wake.notify_all();
    }
    pub fn status(&self) -> Option<RecoveryStatus> {
        let mut inner = self.inner.lock().unwrap();
        inner.expire(Instant::now());
        inner.clip.as_ref().map(|clip| RecoveryStatus {
            id: clip.id,
            seconds_left: clip
                .deadline
                .saturating_duration_since(Instant::now())
                .as_secs(),
            running: clip.running,
        })
    }
    pub fn begin(&self, id: u64) -> Result<RetryJob, String> {
        let mut inner = self.inner.lock().unwrap();
        inner.expire(Instant::now());
        let clip = inner
            .clip
            .as_mut()
            .filter(|clip| clip.id == id)
            .ok_or("音訊已清除或過期，請重新說一次。")?;
        if clip.running {
            return Err("正在重新辨識，請稍候。".into());
        }
        clip.running = true;
        Ok(RetryJob {
            id,
            samples: clip.samples.clone(),
            terms: clip.terms.clone(),
            personal_terms: clip.personal_terms.clone(),
            cancel: clip.cancel.clone(),
        })
    }
    pub fn failed(&self, id: u64) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(clip) = inner.clip.as_mut().filter(|clip| clip.id == id) {
            clip.running = false;
        }
        inner.expire(Instant::now());
        self.wake.notify_all();
    }
    pub fn finish(&self, id: u64, publish: impl FnOnce()) -> bool {
        let mut inner = self.inner.lock().unwrap();
        inner.expire(Instant::now());
        if !inner
            .clip
            .as_ref()
            .is_some_and(|clip| clip.id == id && !clip.cancel.load(Ordering::SeqCst))
        {
            return false;
        }
        publish();
        inner.clear();
        true
    }
}
#[cfg(test)]
mod tests {

    #[test]
    fn nine_minutes_can_recover() {
        let recovery = AudioRecovery::default();
        recovery.retain(vec![0.25; 16_000 * 540], vec![], vec![]);
        let id = recovery.status().unwrap().id;
        assert_eq!(recovery.begin(id).unwrap().samples.len(), 16_000 * 540);
        recovery.retain(vec![0.25; 16_000 * 540 + 1], vec![], vec![]);
        assert!(recovery.status().is_none());
    }

    use super::*;
    /// 聽寫失敗時在 state-machine 鎖內保留音訊：共用同一份樣本，不複製。
    #[test]
    fn retained_clip_shares_the_dictation_samples() {
        let recovery = AudioRecovery::default();
        let samples = Arc::new(vec![0.25f32; 16_000]);
        recovery.retain(samples.clone(), vec![], vec![]);
        let id = recovery.status().unwrap().id;
        assert!(Arc::ptr_eq(&recovery.begin(id).unwrap().samples, &samples));
    }
    #[test]
    fn bounds_expiry_and_double_submission() {
        let recovery = AudioRecovery::default();
        recovery.retain(vec![0.0; 10], vec!["FedAvg".into()], vec![]);
        let id = recovery.status().unwrap().id;
        let job = recovery.begin(id).unwrap();
        assert!(recovery.begin(id).is_err());
        // 進行中的重試不因到期被砍，成功結果仍要能送出。
        recovery.inner.lock().unwrap().expire(Instant::now() + TTL);
        assert!(!job.cancel.load(Ordering::SeqCst));
        let published = AtomicBool::new(false);
        assert!(recovery.finish(id, || published.store(true, Ordering::SeqCst)));
        assert!(published.load(Ordering::SeqCst));
        assert!(recovery.status().is_none());
    }
    #[test]
    fn idle_clip_expires_and_failed_retry_after_deadline_clears() {
        let recovery = AudioRecovery::default();
        recovery.retain(vec![0.0; 10], vec![], vec![]);
        let id = recovery.status().unwrap().id;
        recovery.inner.lock().unwrap().expire(Instant::now() + TTL);
        assert!(recovery.status().is_none());
        assert!(!recovery.finish(id, || panic!("expired result must not publish")));

        recovery.retain(vec![0.0; 10], vec![], vec![]);
        let id = recovery.status().unwrap().id;
        let job = recovery.begin(id).unwrap();
        recovery
            .inner
            .lock()
            .unwrap()
            .clip
            .as_mut()
            .unwrap()
            .deadline = Instant::now();
        recovery.failed(id);
        assert!(job.cancel.load(Ordering::SeqCst));
        assert!(recovery.status().is_none());
    }
    #[test]
    fn replacement_and_discard_reject_stale_results() {
        let recovery = AudioRecovery::default();
        recovery.retain(vec![0.0], vec![], vec![]);
        let old = recovery.begin(recovery.status().unwrap().id).unwrap();
        recovery.retain(vec![1.0], vec![], vec![]);
        assert!(old.cancel.load(Ordering::SeqCst));
        assert!(!recovery.finish(old.id, || panic!("stale result")));
        let current = recovery.status().unwrap().id;
        recovery.failed(old.id);
        recovery.clear_id(old.id);
        assert_eq!(recovery.status().unwrap().id, current);
        let job = recovery.begin(current).unwrap();
        recovery.clear();
        assert!(job.cancel.load(Ordering::SeqCst));
        assert!(recovery.begin(current).is_err());
    }
    #[test]
    fn failure_keeps_original_deadline_and_success_consumes_audio() {
        let recovery = AudioRecovery::default();
        recovery.retain(vec![0.0], vec![], vec![]);
        let id = recovery.status().unwrap().id;
        let deadline = recovery
            .inner
            .lock()
            .unwrap()
            .clip
            .as_ref()
            .unwrap()
            .deadline;
        recovery.begin(id).unwrap();
        recovery.failed(id);
        assert_eq!(
            deadline,
            recovery
                .inner
                .lock()
                .unwrap()
                .clip
                .as_ref()
                .unwrap()
                .deadline
        );
        assert!(recovery.begin(id).is_ok());
        let published = AtomicBool::new(false);
        assert!(recovery.finish(id, || published.store(true, Ordering::SeqCst)));
        assert!(published.load(Ordering::SeqCst));
        assert!(recovery.status().is_none());
    }
}
