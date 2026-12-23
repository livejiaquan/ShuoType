//! Bounded local recordings. No screen context, automatic requests, or playback.
use crate::hotkey::unix_now;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SAMPLES: usize = crate::audio::MAX_RECORDING_SAMPLES;
const MAX_BYTES: u64 = 200 * 1024 * 1024;
const MAX_RECORDINGS: usize = 1000;

pub type SaveTask = std::thread::JoinHandle<Result<(Option<String>, u64)>>;

#[derive(Clone, Deserialize, Serialize)]
pub struct Recording {
    pub id: String,
    pub created_at: u64,
    pub duration_s: f64,
    pub provider: String,
    pub status: String,
    pub bytes: u64,
}

/// 檔案操作（存錄音含 F_FULLFSYNC、清理、刪除）都在這把鎖內。
#[derive(Default)]
struct Inner {}

/// 目前進行中的重試。放在自己的小鎖：開始錄音要立刻取消重試，不能等一段長錄音
/// 寫完並 fsync。鎖順序固定為 inner → retry（持有 retry 時不取 inner）。
type ActiveRetry = Option<(String, Arc<AtomicBool>)>;

pub struct Recordings {
    root: PathBuf,
    inner: Mutex<Inner>,
    retry: Mutex<ActiveRetry>,
    generation: AtomicU64,
}

pub struct Retry {
    store: Arc<Recordings>,
    pub id: String,
    pub samples: Vec<f32>,
    pub cancel: Arc<AtomicBool>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > limit {
        bail!("錄音檔案格式或大小不正確。");
    }
    let mut bytes = Vec::new();
    (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("錄音檔案過大。");
    }
    Ok(bytes)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

impl Recordings {
    pub fn new() -> Arc<Self> {
        let store = Arc::new(Self::at(
            crate::history::history_path()
                .parent()
                .unwrap()
                .join("recordings"),
        ));
        #[cfg(not(test))]
        let weak = Arc::downgrade(&store);
        #[cfg(not(test))]
        std::thread::spawn(move || {
            while let Some(store) = weak.upgrade() {
                if let Err(_error) =
                    store.cleanup(crate::settings::Settings::load().recording_retention_days())
                {
                    tracing::warn!("recording cleanup failed: [details omitted]");
                }
                if let Err(_error) = crate::history::prune_current(&crate::history::history_path())
                {
                    tracing::warn!("history cleanup failed: [details omitted]");
                }
                drop(store);
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        });
        store
    }

    fn at(root: PathBuf) -> Self {
        Self {
            root,
            inner: Mutex::new(Inner::default()),
            retry: Mutex::new(None),
            generation: AtomicU64::new(0),
        }
    }

    fn ensure_root(&self) -> Result<()> {
        if let Some(parent) = self.root.parent() {
            crate::private_file::ensure_private_dir(parent)?;
        }
        fs::create_dir_all(&self.root)?;
        if fs::symlink_metadata(&self.root)?.file_type().is_symlink() {
            bail!("錄音資料夾不可為符號連結。");
        }
        fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    fn path(&self, id: &str, extension: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            bail!("錄音識別碼不正確。");
        }
        Ok(self.root.join(format!("{id}.{extension}")))
    }

    fn metadata(&self, id: &str) -> Result<Recording> {
        let recording: Recording =
            serde_json::from_slice(&read_file(&self.path(id, "json")?, 4096)?)?;
        if recording.id != id || recording.bytes > (MAX_SAMPLES * 4) as u64 {
            bail!("錄音資料不正確。");
        }
        Ok(recording)
    }

    fn write_metadata(&self, recording: &Recording) -> Result<()> {
        // A interrupted metadata write is never exposed as a completed recording.
        crate::private_file::write_atomic(
            &self.path(&recording.id, "json")?,
            "tmp",
            &serde_json::to_vec(recording)?,
        )?;
        Ok(())
    }

    fn remove_locked(&self, id: &str, _inner: &mut Inner) -> Result<()> {
        {
            let mut retry = self.retry.lock().unwrap();
            if retry.as_ref().is_some_and(|(active, _)| active == id) {
                if let Some((_, cancel)) = retry.take() {
                    cancel.store(true, Ordering::SeqCst);
                }
            }
        }
        for extension in ["pcm", "json", "tmp"] {
            match fs::remove_file(self.path(id, extension)?) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    fn cleanup_locked(&self, inner: &mut Inner, days: u64, time: u64) -> Result<Vec<Recording>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        self.ensure_root()?;
        let mut recordings = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let path = entry?.path();
            let Some(id) = path
                .file_stem()
                .and_then(|id| id.to_str())
                .filter(|id| valid_id(id))
            else {
                continue;
            };
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let recording = self.metadata(id).ok();
            let available = recording.as_ref().is_some_and(|r| {
                days > 0
                    && r.created_at <= time
                    && time.saturating_sub(r.created_at) < days.saturating_mul(86400)
                    && fs::symlink_metadata(self.path(id, "pcm").unwrap())
                        .is_ok_and(|m| m.is_file() && m.len() == r.bytes)
            });
            if available {
                recordings.push(recording.unwrap());
            } else {
                self.remove_locked(id, inner)?;
            }
        }
        recordings.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        let mut total: u64 = recordings.iter().map(|r| r.bytes).sum();
        while total > MAX_BYTES || recordings.len() > MAX_RECORDINGS {
            let first = recordings.remove(0);
            total -= first.bytes;
            self.remove_locked(&first.id, inner)?;
        }
        // Remove uncommitted audio and temporary files left by a crash.
        for entry in fs::read_dir(&self.root)? {
            let path = entry?.path();
            if let Some(id) = path
                .file_stem()
                .and_then(|id| id.to_str())
                .filter(|id| valid_id(id))
            {
                if !recordings.iter().any(|r| r.id == id) {
                    self.remove_locked(id, inner)?;
                }
            }
        }
        recordings.reverse();
        Ok(recordings)
    }

    pub fn cleanup(&self, days: u64) -> Result<Vec<Recording>> {
        self.cleanup_locked(&mut self.inner.lock().unwrap(), days, unix_now())
    }

    pub fn save(
        &self,
        samples: &[f32],
        provider: &str,
        cancel: &AtomicBool,
    ) -> Result<Option<String>> {
        self.save_checked(samples, provider, cancel, None)
    }

    fn save_checked(
        &self,
        samples: &[f32],
        provider: &str,
        cancel: &AtomicBool,
        generation: Option<u64>,
    ) -> Result<Option<String>> {
        let mut inner = self.inner.lock().unwrap();
        let settings = crate::settings::Settings::load();
        if !settings.history_enabled()
            || settings.recording_retention_days() == 0
            || cancel.load(Ordering::SeqCst)
            || generation
                .is_some_and(|generation| generation != self.generation.load(Ordering::SeqCst))
        {
            return Ok(None);
        }
        let id = self.save_locked(
            samples,
            provider,
            settings.recording_retention_days(),
            &mut inner,
        )?;
        if cancel.load(Ordering::SeqCst) {
            self.remove_locked(&id, &mut inner)?;
            return Ok(None);
        }
        Ok(Some(id))
    }

    pub fn spawn_save(
        self: &Arc<Self>,
        samples: Arc<Vec<f32>>,
        provider: String,
        cancel: Arc<AtomicBool>,
    ) -> std::thread::JoinHandle<Result<(Option<String>, u64)>> {
        let generation = self.generation.load(Ordering::SeqCst);
        let store = self.clone();
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            let id = store.save_checked(&samples, &provider, &cancel, Some(generation))?;
            Ok((id, started.elapsed().as_millis() as u64))
        })
    }

    fn save_locked(
        &self,
        samples: &[f32],
        provider: &str,
        days: u64,
        inner: &mut Inner,
    ) -> Result<String> {
        if samples.is_empty() || samples.len() > MAX_SAMPLES {
            bail!("錄音長度超出保留範圍。");
        }
        if samples.iter().any(|s| !s.is_finite() || s.abs() > 1.0) {
            bail!("錄音資料不正確。");
        }
        self.ensure_root()?;
        self.cleanup_locked(inner, days, unix_now())?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let id = format!(
            "{:024x}{:08x}",
            nanos,
            NEXT.fetch_add(1, Ordering::SeqCst) as u32
        );
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let recording = Recording {
            id: id.clone(),
            created_at: unix_now(),
            duration_s: samples.len() as f64 / 16000.0,
            provider: provider.into(),
            status: "interrupted".into(),
            bytes: bytes.len() as u64,
        };
        let result = write_file(&self.path(&id, "pcm")?, &bytes)
            .and_then(|()| self.write_metadata(&recording));
        if let Err(error) = result {
            let _ = self.remove_locked(&id, inner);
            return Err(error);
        }
        self.cleanup_locked(inner, days, unix_now())?;
        Ok(id)
    }

    pub fn set_status(&self, id: &str, status: &str) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        if status == "cancelled" {
            return self.remove_locked(id, &mut inner);
        }
        let Ok(mut recording) = self.metadata(id) else {
            return Ok(());
        };
        recording.status = status.into();
        self.write_metadata(&recording)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.remove_locked(id, &mut self.inner.lock().unwrap())
    }

    pub fn clear(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.cleanup_locked(&mut inner, 0, unix_now()).map(|_| ())
    }

    /// 只取 retry 小鎖，不等進行中的錄音寫檔。還在 `begin` 途中（尚未登記）的重試
    /// 取消不到：重試指令與開始錄音都在 `audio_start_gate` 內呼叫，由那把鎖排序。
    pub fn cancel_retry(&self) {
        if let Some((_, cancel)) = self.retry.lock().unwrap().take() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn invalidate_pending_writes(&self) {
        let _guard = self.inner.lock().unwrap();
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn active_retry(&self) -> Option<String> {
        self.retry
            .lock()
            .unwrap()
            .as_ref()
            .map(|(id, _)| id.clone())
    }

    pub fn begin(self: &Arc<Self>, id: &str, days: u64) -> Result<Retry> {
        let mut inner = self.inner.lock().unwrap();
        if self.retry.lock().unwrap().is_some() {
            bail!("已有錄音正在重新辨識，請稍候或取消。");
        }
        if !self
            .cleanup_locked(&mut inner, days, unix_now())?
            .iter()
            .any(|r| r.id == id)
        {
            bail!("音訊已刪除、過期或未保留。");
        }
        let bytes = read_file(&self.path(id, "pcm")?, (MAX_SAMPLES * 4) as u64)?;
        if bytes.is_empty() || bytes.len() % 4 != 0 {
            bail!("錄音檔案不完整。");
        }
        let samples: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if samples.iter().any(|s| !s.is_finite() || s.abs() > 1.0) {
            bail!("錄音資料不正確。");
        }
        let cancel = Arc::new(AtomicBool::new(false));
        // 檢查與登記之間由 inner 排序（另一個 begin 也要先拿 inner）。
        *self.retry.lock().unwrap() = Some((id.into(), cancel.clone()));
        Ok(Retry {
            store: self.clone(),
            id: id.into(),
            samples,
            cancel,
        })
    }
}

impl Retry {
    pub fn publish<T>(&self, publish: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut inner = self.store.inner.lock().unwrap();
        let days = crate::settings::Settings::load().recording_retention_days();
        self.store.cleanup_locked(&mut inner, days, unix_now())?;
        // 核對到發布完都持有 retry 鎖：取消要嘛在核對前生效，要嘛等這次發布完成。
        let retry = self.store.retry.lock().unwrap();
        if self.cancel.load(Ordering::SeqCst)
            || crate::SHUTTING_DOWN.load(Ordering::SeqCst)
            || !retry
                .as_ref()
                .is_some_and(|(id, token)| id == &self.id && Arc::ptr_eq(token, &self.cancel))
        {
            bail!("重試已取消或音訊已過期，未採用結果。");
        }
        publish()
    }
}

impl Drop for Retry {
    fn drop(&mut self) {
        let mut retry = self.store.retry.lock().unwrap();
        if retry
            .as_ref()
            .is_some_and(|(_, token)| Arc::ptr_eq(token, &self.cancel))
        {
            *retry = None;
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn nine_minutes_can_save_and_retry() {
        let store = Arc::new(store());
        let samples = vec![0.25; 16_000 * 540];
        let id = store
            .save_locked(&samples, "local", 7, &mut store.inner.lock().unwrap())
            .unwrap();
        assert_eq!(store.begin(&id, 7).unwrap().samples, samples);
        assert!(store
            .save_locked(
                &vec![0.25; 16_000 * 540 + 1],
                "local",
                7,
                &mut store.inner.lock().unwrap()
            )
            .is_err());
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }

    use super::*;
    fn store() -> Arc<Recordings> {
        Arc::new(Recordings::at(
            crate::test_support::unique_temp_path("shuotype-recordings").join("audio"),
        ))
    }
    fn save(store: &Recordings) -> String {
        store
            .save_locked(
                &[0.25, -0.5],
                "elevenlabs",
                7,
                &mut store.inner.lock().unwrap(),
            )
            .unwrap()
    }
    /// 歷史單筆刪除（lib.rs `delete_history_entry_at`）連同錄音：只刪沒有其他紀錄共用的那段，
    /// 刪到的交付交給呼叫端從記憶體收掉；找不到這筆時什麼都不動。
    #[test]
    fn deleting_a_history_entry_removes_its_unshared_audio() {
        let store = store();
        let alone = save(&store);
        let shared = save(&store);
        let history = store.root.parent().unwrap().join("history.jsonl");
        let row = |text: &str, recording: &str, delivery: u64| {
            crate::history::append_entry(
                crate::history::NewEntry {
                    raw: text,
                    text,
                    duration_s: 1.0,
                    status: "pasted",
                    timings: Some(
                        serde_json::json!({"recording_id": recording, "delivery_id": delivery}),
                    ),
                    polish: None,
                },
                &history,
            )
            .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let alone_row = row("單獨", &alone, 1);
        let failed_row = row("", &shared, 2);
        row("取回", &shared, 3);
        let ids = |store: &Recordings| -> Vec<String> {
            store
                .cleanup(7)
                .unwrap()
                .into_iter()
                .map(|r| r.id)
                .collect()
        };

        let forgotten = Mutex::new(Vec::new());
        crate::delete_history_entry_at(&history, &alone_row, &store, |id| {
            forgotten.lock().unwrap().push(id)
        })
        .unwrap();
        assert_eq!(ids(&store), std::slice::from_ref(&shared));
        assert!(!store.path(&alone, "pcm").unwrap().exists());
        // 還有「取回」那筆用同一段錄音：錄音留著。
        crate::delete_history_entry_at(&history, &failed_row, &store, |id| {
            forgotten.lock().unwrap().push(id)
        })
        .unwrap();
        assert_eq!(ids(&store), std::slice::from_ref(&shared));
        assert_eq!(*forgotten.lock().unwrap(), [1, 2]);
        let error = crate::delete_history_entry_at(&history, &alone_row, &store, |_| {
            panic!("nothing to forget")
        })
        .unwrap_err();
        assert_eq!(error, crate::history::DELETE_NOT_FOUND);
        assert_eq!(ids(&store), [shared]);
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }

    #[test]
    fn survives_restart_with_private_permissions_and_exact_samples() {
        let store = store();
        let id = save(&store);
        store.set_status(&id, "stt_failed").unwrap();
        let restarted = Arc::new(Recordings::at(store.root.clone()));
        let recordings = restarted.cleanup(7).unwrap();
        assert_eq!(recordings[0].status, "stt_failed");
        assert_eq!(restarted.begin(&id, 7).unwrap().samples, vec![0.25, -0.5]);
        assert_eq!(
            fs::metadata(&store.root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(store.path(&id, "pcm").unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        store.clear().unwrap();
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }
    #[test]
    fn deletion_expiry_and_cancellation_stop_duplicate_and_stale_retries() {
        let store = store();
        let id = save(&store);
        let retry = store.begin(&id, 7).unwrap();
        assert!(store.begin(&id, 7).is_err());
        store.delete(&id).unwrap();
        assert!(retry.cancel.load(Ordering::SeqCst));
        assert!(retry
            .publish::<()>(|| panic!("deleted result must not publish"))
            .is_err());
        let id = save(&store);
        let retry = store.begin(&id, 7).unwrap();
        store.cancel_retry();
        assert!(retry.cancel.load(Ordering::SeqCst));
        store
            .cleanup_locked(&mut store.inner.lock().unwrap(), 7, unix_now() + 7 * 86400)
            .unwrap();
        assert!(!store.path(&id, "pcm").unwrap().exists());
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }
    /// 開始錄音要立刻取消歷史重試：不能等另一段錄音寫檔（含 F_FULLFSYNC）放開 inner。
    #[test]
    fn cancel_retry_does_not_wait_for_file_operations() {
        let store = store();
        let id = save(&store);
        let retry = store.begin(&id, 7).unwrap();
        let busy = store.inner.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let canceller = {
            let store = store.clone();
            std::thread::spawn(move || {
                store.cancel_retry();
                tx.send(()).unwrap();
            })
        };
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .expect("cancel_retry blocked on the file-operation lock");
        assert!(retry.cancel.load(Ordering::SeqCst));
        assert!(store.active_retry().is_none());
        drop(busy);
        canceller.join().unwrap();
        assert!(retry
            .publish::<()>(|| panic!("cancelled retry must not publish"))
            .is_err());
        drop(retry);
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }

    #[test]
    fn rejects_paths_symlinks_and_cleans_interrupted_writes() {
        let store = store();
        let id = save(&store);
        assert!(store.delete("../config").is_err());
        fs::remove_file(store.path(&id, "pcm").unwrap()).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", store.path(&id, "pcm").unwrap()).unwrap();
        assert!(store.begin(&id, 7).is_err());
        let orphan = "0123456789abcdef0123456789abcdef";
        write_file(&store.path(orphan, "pcm").unwrap(), &[0; 4]).unwrap();
        store.cleanup(7).unwrap();
        assert!(!store.path(orphan, "pcm").unwrap().exists());
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }

    #[test]
    fn clearing_invalidates_queued_writes_and_cancelling_removes_audio() {
        let store = store();
        let epoch = store.generation.load(Ordering::SeqCst);
        store.clear().unwrap();
        assert!(store
            .save_checked(&[0.25], "local", &AtomicBool::new(false), Some(epoch))
            .unwrap()
            .is_none());
        let id = save(&store);
        store.set_status(&id, "cancelled").unwrap();
        assert!(store.cleanup(7).unwrap().is_empty());
        fs::remove_dir_all(store.root.parent().unwrap()).unwrap();
    }
}
