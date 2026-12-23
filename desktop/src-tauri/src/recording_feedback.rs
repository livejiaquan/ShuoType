//! Recording output feedback. Device and player are replaceable so tests never touch audio.
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedMute {
    device: u32,
    /// CoreAudio 裝置編號在藍牙重連後會換；UID 才穩定。舊 marker 沒有這欄。
    #[serde(default)]
    uid: Option<String>,
    muted: bool,
    volume: Option<f32>,
}

/// 存下的輸出裝置已不存在：沒有東西可還原，視同已還原。
#[derive(Debug)]
struct DeviceGone;
impl std::fmt::Display for DeviceGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("saved output device no longer exists")
    }
}
impl std::error::Error for DeviceGone {}

trait OutputDevice: Send + Sync {
    fn current(&self) -> Result<SavedMute>;
    fn silence(&self, saved: SavedMute) -> Result<()>;
    fn restore(&self, saved: SavedMute) -> Result<()>;
    /// 存下的裝置是否仍是 ShuoType 設的靜音狀態（靜音開著，或音量仍為 0）。
    /// 使用者錄音中或 App 當掉後自己調過音量就回 false，還原時不可蓋掉。
    fn still_silenced(&self, _saved: &SavedMute) -> Result<bool> {
        Ok(true)
    }
}

/// 開始錄音上行、正常結束錄音下行；取消與失敗不出聲。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cue {
    Start,
    End,
}

trait SoundPlayer: Send + Sync {
    fn play(&self, cue: Cue);
    fn start_duration(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

struct Feedback<D: OutputDevice, P: SoundPlayer> {
    device: D,
    player: P,
    marker: PathBuf,
    saved: Mutex<Option<SavedMute>>,
    active: Mutex<bool>,
}

impl<D: OutputDevice, P: SoundPlayer> Feedback<D, P> {
    fn recover(&self) -> Result<()> {
        let saved: SavedMute = match fs::read(&self.marker) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        self.restore_saved(saved)
    }

    /// 還原成功或裝置已消失都清掉 marker；其他失敗保留 marker 讓下次錄音重試。
    /// 使用者已自己改過靜音或音量就尊重現況，不還原、只清 marker。
    /// 讀不到現況時照舊還原（寧可還原，也不讓輸出一直靜音）。
    fn restore_saved(&self, saved: SavedMute) -> Result<()> {
        let user_changed = match self.device.still_silenced(&saved) {
            Ok(silenced) => !silenced,
            Err(error) => error.is::<DeviceGone>(),
        };
        let restored = if user_changed {
            Ok(())
        } else {
            self.device.restore(saved)
        };
        if let Err(error) = restored {
            if !error.is::<DeviceGone>() {
                return Err(error);
            }
        }
        match fs::remove_file(&self.marker) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn start(&self, mute: bool, sound: bool) -> Result<()> {
        let mut active = self.active.lock().unwrap();
        if *active {
            return Ok(());
        }
        if sound {
            self.player.play(Cue::Start);
            if mute {
                std::thread::sleep(self.player.start_duration());
            }
        }
        if !mute {
            *active = true;
            return Ok(());
        }
        let mut held = self.saved.lock().unwrap();
        if held.is_some() {
            return Ok(());
        }
        // A stale marker must be restored before a new recording can change output.
        // 還原不了就這次不靜音，但仍標記 active，讓結束音照常播放、狀態不會卡住。
        if let Err(error) = self.recover() {
            *active = true;
            return Err(error);
        }
        let previous = self.device.current()?;
        if previous.muted {
            *active = true;
            return Ok(());
        }
        if let Some(dir) = self.marker.parent() {
            crate::private_file::ensure_private_dir(dir)?;
        }
        crate::private_file::write_atomic(&self.marker, "tmp", &serde_json::to_vec(&previous)?)?;
        if let Err(error) = self.device.silence(previous.clone()) {
            let _ = self.recover();
            return Err(error);
        }
        *held = Some(previous);
        *active = true;
        Ok(())
    }

    fn stop(&self, sound: bool) -> Result<()> {
        let mut active = self.active.lock().unwrap();
        if !*active {
            return Ok(());
        }
        let previous = self.saved.lock().unwrap().take();
        let restored = previous.map_or(Ok(()), |previous| self.restore_saved(previous));
        // 不論還原成敗都結束這次錄音的狀態；失敗時 marker 留給下次 start 重試。
        *active = false;
        // 先還原輸出再播，結束音才不會被錄音靜音吃掉。
        if sound {
            self.player.play(Cue::End);
        }
        restored
    }
}

struct SystemOutput;
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    use objc2_core_audio::{
        kAudioDevicePropertyDeviceUID, kAudioHardwareBadDeviceError, kAudioHardwareBadObjectError,
        kAudioHardwarePropertyTranslateUIDToDevice,
    };
    use objc2_core_audio::{
        kAudioDevicePropertyMute, kAudioDevicePropertyVolumeScalar,
        kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain,
        kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
        AudioObjectGetPropertyData, AudioObjectPropertyAddress, AudioObjectSetPropertyData,
    };
    use std::ffi::c_void;
    use std::ptr::NonNull;

    fn address(selector: u32) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: if [
                kAudioHardwarePropertyDefaultOutputDevice,
                kAudioDevicePropertyDeviceUID,
                kAudioHardwarePropertyTranslateUIDToDevice,
            ]
            .contains(&selector)
            {
                kAudioObjectPropertyScopeGlobal
            } else {
                kAudioObjectPropertyScopeOutput
            },
            mElement: kAudioObjectPropertyElementMain,
        }
    }
    fn property(object: u32, selector: u32) -> Result<u32> {
        let mut address = address(selector);
        let mut value = 0u32;
        let mut size = 4u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&mut address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };
        if status != 0 || size != 4 {
            bail!("CoreAudio output read failed: {status}");
        }
        Ok(value)
    }
    fn set_property(object: u32, selector: u32, value: u32) -> Result<()> {
        let mut address = address(selector);
        let mut value = value;
        let status = unsafe {
            AudioObjectSetPropertyData(
                object,
                NonNull::from(&mut address),
                0,
                std::ptr::null(),
                4,
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };
        if status == kAudioHardwareBadObjectError || status == kAudioHardwareBadDeviceError {
            return Err(DeviceGone.into());
        }
        if status != 0 {
            bail!("CoreAudio output write failed: {status}");
        }
        Ok(())
    }
    fn device_uid(device: u32) -> Option<String> {
        let mut address = address(kAudioDevicePropertyDeviceUID);
        let mut value: CFStringRef = std::ptr::null();
        let mut size = std::mem::size_of::<CFStringRef>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device,
                NonNull::from(&mut address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut value).cast::<c_void>(),
            )
        };
        if status != 0 || value.is_null() {
            return None;
        }
        // DeviceUID 依 Copy 規則回傳，由我們釋放。
        Some(unsafe { CFString::wrap_under_create_rule(value) }.to_string())
    }
    /// 依 UID 找目前的裝置編號；找不到代表裝置已拔除或關閉。
    pub(super) fn device_for_uid(uid: &str) -> Result<u32> {
        let uid = CFString::new(uid);
        let qualifier = uid.as_concrete_TypeRef();
        let mut address = address(kAudioHardwarePropertyTranslateUIDToDevice);
        let mut device = 0u32;
        let mut size = 4u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                kAudioObjectSystemObject as u32,
                NonNull::from(&mut address),
                std::mem::size_of::<CFStringRef>() as u32,
                (&qualifier as *const CFStringRef).cast::<c_void>(),
                NonNull::from(&mut size),
                NonNull::from(&mut device).cast::<c_void>(),
            )
        };
        if status != 0 {
            bail!("CoreAudio device lookup failed: {status}");
        }
        if device == 0 {
            return Err(DeviceGone.into());
        }
        Ok(device)
    }
    impl OutputDevice for SystemOutput {
        fn current(&self) -> Result<SavedMute> {
            let device = property(
                kAudioObjectSystemObject as u32,
                kAudioHardwarePropertyDefaultOutputDevice,
            )?;
            let uid = device_uid(device);
            if let Ok(muted) = property(device, kAudioDevicePropertyMute) {
                Ok(SavedMute {
                    device,
                    uid,
                    muted: muted != 0,
                    volume: None,
                })
            } else {
                let volume = f32::from_bits(property(device, kAudioDevicePropertyVolumeScalar)?);
                if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
                    bail!("invalid output volume");
                }
                Ok(SavedMute {
                    device,
                    uid,
                    muted: volume == 0.0,
                    volume: Some(volume),
                })
            }
        }
        fn silence(&self, saved: SavedMute) -> Result<()> {
            match saved.volume {
                Some(_) => set_property(
                    saved.device,
                    kAudioDevicePropertyVolumeScalar,
                    0f32.to_bits(),
                ),
                None => set_property(saved.device, kAudioDevicePropertyMute, 1),
            }
        }
        fn still_silenced(&self, saved: &SavedMute) -> Result<bool> {
            let device = match &saved.uid {
                Some(uid) => device_for_uid(uid)?,
                None => saved.device,
            };
            Ok(match saved.volume {
                Some(_) => {
                    f32::from_bits(property(device, kAudioDevicePropertyVolumeScalar)?) == 0.0
                }
                None => property(device, kAudioDevicePropertyMute)? != 0,
            })
        }
        fn restore(&self, saved: SavedMute) -> Result<()> {
            let device = match &saved.uid {
                Some(uid) => device_for_uid(uid)?,
                None => saved.device,
            };
            match saved.volume {
                Some(volume) => {
                    set_property(device, kAudioDevicePropertyVolumeScalar, volume.to_bits())
                }
                None => set_property(device, kAudioDevicePropertyMute, u32::from(saved.muted)),
            }
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
mod native_smoke {
    use super::*;
    /// 只讀實機 CoreAudio（不改靜音或音量）：`cargo test --lib native_uid_roundtrip -- --ignored`
    #[test]
    #[ignore]
    fn native_uid_roundtrip() {
        let current = SystemOutput.current().unwrap();
        let uid = current.uid.clone().expect("default output has a UID");
        assert_eq!(mac::device_for_uid(&uid).unwrap(), current.device);
        let gone = mac::device_for_uid("shuotype-test-missing-device:output").unwrap_err();
        assert!(gone.is::<DeviceGone>());
        println!("default output {} ok", current.device);
    }
}
#[cfg(not(target_os = "macos"))]
impl OutputDevice for SystemOutput {
    fn current(&self) -> Result<SavedMute> {
        bail!("macOS only")
    }
    fn silence(&self, _: SavedMute) -> Result<()> {
        bail!("macOS only")
    }
    fn restore(&self, _: SavedMute) -> Result<()> {
        bail!("macOS only")
    }
}

struct NativeSound;
impl SoundPlayer for NativeSound {
    fn start_duration(&self) -> std::time::Duration {
        // 與 start.wav 等長：放完再靜音，才不會把開始音切掉。
        std::time::Duration::from_millis(450)
    }
    fn play(&self, cue: Cue) {
        if cfg!(test) {
            return;
        }
        // 完成音由每段聽寫的處理執行緒觸發，執行緒結束時 thread_local 會連同
        // 播放中的 NSSound 一起釋放；統一交給常駐執行緒播放才不會被截斷。
        type Job = (Cue, std::sync::mpsc::SyncSender<()>);
        static WORKER: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<Job>>> =
            std::sync::OnceLock::new();
        let worker = WORKER.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Job>();
            std::thread::spawn(move || {
                for (cue, started) in rx {
                    play_now(cue);
                    let _ = started.send(());
                }
            });
            Mutex::new(tx)
        });
        // 等到真的開始播放才回傳：呼叫端接著依 start_duration 計時再靜音，
        // 若從排隊就開始算，執行緒初次建立或載入延遲會讓開始音被靜音切掉。
        let (started, wait) = std::sync::mpsc::sync_channel(1);
        if worker.lock().unwrap().send((cue, started)).is_ok() {
            let _ = wait.recv_timeout(std::time::Duration::from_millis(200));
        }
    }
}

fn play_now(cue: Cue) {
    #[cfg(target_os = "macos")]
    // 常駐執行緒沒有 run loop 幫忙排空 autorelease pool，每次播放自己包一層。
    objc2::rc::autoreleasepool(|_| {
        use objc2::AnyThread;
        use objc2_app_kit::NSSound;
        use objc2_foundation::NSData;
        let bytes: &[u8] = match cue {
            Cue::Start => include_bytes!("../resources/start.wav"),
            Cue::End => include_bytes!("../resources/end.wav"),
        };
        let data = unsafe { NSData::dataWithBytes_length(bytes.as_ptr().cast(), bytes.len()) };
        if let Some(sound) = NSSound::initWithData(NSSound::alloc(), &data) {
            sound.setVolume(0.25);
            if sound.play() {
                thread_local! {
                    static PLAYING: std::cell::RefCell<Vec<objc2::rc::Retained<NSSound>>> = const { std::cell::RefCell::new(Vec::new()) };
                }
                PLAYING.with(|playing| {
                    let mut playing = playing.borrow_mut();
                    playing.retain(|item| item.isPlaying());
                    playing.push(sound);
                });
            }
        }
    });
    #[cfg(not(target_os = "macos"))]
    let _ = cue;
}

type NativeFeedback = Feedback<SystemOutput, NativeSound>;
static NATIVE: std::sync::OnceLock<NativeFeedback> = std::sync::OnceLock::new();
fn native() -> &'static NativeFeedback {
    NATIVE.get_or_init(|| Feedback {
        device: SystemOutput,
        player: NativeSound,
        marker: dirs::home_dir().unwrap().join(".shuotype/output-mute.json"),
        saved: Mutex::new(None),
        active: Mutex::new(false),
    })
}
// 這裡的錯誤只有 CoreAudio 狀態碼與檔案系統錯誤種類，不含使用者內容，可完整記錄。
pub fn recover() {
    if cfg!(test) {
        return;
    }
    if let Err(error) = native().recover() {
        tracing::warn!("output restore failed: {error:#}");
    }
}
/// 開始音要先播完才靜音（約 0.45 秒），不能讓熱鍵 dispatcher 等它。
/// start／stop 依序交給同一條執行緒：stop 一定排在對應的 start 之後，
/// 不會出現「先還原、後靜音」而讓輸出一直保持靜音。
#[derive(Clone, Copy)]
enum FeedbackAction {
    Start,
    Stop { end_cue: bool },
    Restore,
}

type FeedbackJob = (FeedbackAction, Option<std::sync::mpsc::Sender<()>>);

struct FeedbackQueue {
    sender: Mutex<Option<std::sync::mpsc::Sender<FeedbackJob>>>,
    stopping: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl FeedbackQueue {
    fn new(mut handle: impl FnMut(FeedbackAction) + Send + 'static) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<FeedbackJob>();
        let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stopping = stopping.clone();
        std::thread::spawn(move || {
            for (action, ack) in rx {
                if !matches!(action, FeedbackAction::Start)
                    || !worker_stopping.load(std::sync::atomic::Ordering::SeqCst)
                {
                    handle(action);
                }
                if let Some(ack) = ack {
                    let _ = ack.send(());
                    break;
                }
            }
        });
        Self {
            sender: Mutex::new(Some(tx)),
            stopping,
        }
    }

    fn enqueue(&self, action: FeedbackAction) {
        if let Some(sender) = self.sender.lock().unwrap().as_ref() {
            let _ = sender.send((action, None));
        }
    }

    fn shutdown(&self) {
        let mut sender = self.sender.lock().unwrap();
        self.stopping
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(sender) = sender.take() {
            let (ack, wait) = std::sync::mpsc::channel();
            if sender.send((FeedbackAction::Restore, Some(ack))).is_ok() {
                let _ = wait.recv();
            }
        }
    }
}

fn queue() -> &'static FeedbackQueue {
    static QUEUE: std::sync::OnceLock<FeedbackQueue> = std::sync::OnceLock::new();
    QUEUE.get_or_init(|| {
        FeedbackQueue::new(|action| {
            let result = match action {
                FeedbackAction::Start => {
                    let settings = crate::settings::Settings::load();
                    native().start(settings.mute_while_recording(), settings.recording_sounds())
                }
                FeedbackAction::Stop { end_cue } => {
                    let settings = crate::settings::Settings::load();
                    native().stop(end_cue && settings.recording_sounds())
                }
                FeedbackAction::Restore => {
                    let result = native().stop(false);
                    if let Err(error) = native().recover() {
                        tracing::warn!("output restore failed: {error:#}");
                    }
                    result
                }
            };
            if let Err(error) = result {
                tracing::warn!("output feedback unavailable: {error:#}");
            }
        })
    })
}

pub fn start() {
    if cfg!(test) {
        return;
    }
    queue().enqueue(FeedbackAction::Start);
}
/// `end_cue`：正常結束錄音才播結束音，取消不出聲。
pub fn stop(end_cue: bool) {
    if cfg!(test) {
        return;
    }
    queue().enqueue(FeedbackAction::Stop { end_cue });
}
pub fn restore_on_exit() {
    if cfg!(test) {
        return;
    }
    queue().shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    struct FakeDevice(AtomicU32);
    impl OutputDevice for FakeDevice {
        fn current(&self) -> Result<SavedMute> {
            Ok(SavedMute {
                device: 42,
                uid: None,
                muted: self.0.load(Ordering::SeqCst) != 0,
                volume: None,
            })
        }
        fn silence(&self, _: SavedMute) -> Result<()> {
            self.0.store(1, Ordering::SeqCst);
            Ok(())
        }
        fn restore(&self, saved: SavedMute) -> Result<()> {
            self.0.store(u32::from(saved.muted), Ordering::SeqCst);
            Ok(())
        }
    }
    /// 只有音量（沒有靜音開關）的裝置；音量以千分比存。
    struct PermilleDevice(AtomicU32);
    impl OutputDevice for PermilleDevice {
        fn current(&self) -> Result<SavedMute> {
            let volume = self.0.load(Ordering::SeqCst) as f32 / 1000.0;
            Ok(SavedMute {
                device: 9,
                uid: None,
                muted: volume == 0.0,
                volume: Some(volume),
            })
        }
        fn silence(&self, _: SavedMute) -> Result<()> {
            self.0.store(0, Ordering::SeqCst);
            Ok(())
        }
        fn restore(&self, saved: SavedMute) -> Result<()> {
            self.0
                .store((saved.volume.unwrap() * 1000.0) as u32, Ordering::SeqCst);
            Ok(())
        }
        fn still_silenced(&self, _: &SavedMute) -> Result<bool> {
            Ok(self.0.load(Ordering::SeqCst) == 0)
        }
    }
    #[test]
    fn user_volume_change_is_never_overwritten_by_restore() {
        let dir = crate::test_support::TempDir::new("shuotype-user-volume");
        let marker = dir.join("state.json");
        let feedback = Feedback {
            device: PermilleDevice(AtomicU32::new(300)),
            player: FakePlayer(AtomicU32::new(0)),
            marker: marker.clone(),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        // 錄音中使用者自己把音量調到 0.6：結束錄音不可改回 0.3。
        feedback.start(true, false).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 0);
        feedback.device.0.store(600, Ordering::SeqCst);
        feedback.stop(false).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 600);
        assert!(!marker.exists());
        // App 當掉後（marker 還在）使用者已調過音量：重啟時也不覆寫。
        feedback.start(true, false).unwrap();
        let restarted = Feedback {
            device: PermilleDevice(AtomicU32::new(450)),
            player: FakePlayer(AtomicU32::new(0)),
            marker: marker.clone(),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        restarted.recover().unwrap();
        assert_eq!(restarted.device.0.load(Ordering::SeqCst), 450);
        assert!(!marker.exists());
        // 仍是靜音（沒人動過）就照常還原。
        let untouched = Feedback {
            device: PermilleDevice(AtomicU32::new(600)),
            player: FakePlayer(AtomicU32::new(0)),
            marker: marker.clone(),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        untouched.start(true, false).unwrap();
        let restarted = Feedback {
            device: PermilleDevice(AtomicU32::new(0)),
            player: FakePlayer(AtomicU32::new(0)),
            marker,
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        restarted.recover().unwrap();
        assert_eq!(restarted.device.0.load(Ordering::SeqCst), 600);
        fs::remove_dir_all(dir).unwrap();
    }
    struct FakePlayer(AtomicU32);
    impl SoundPlayer for FakePlayer {
        fn play(&self, _: Cue) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[test]
    fn shutdown_skips_queued_start_and_waits_for_restore() {
        use std::sync::{Arc, Barrier};
        let blocked = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let starts = Arc::new(AtomicU32::new(0));
        let restored = Arc::new(AtomicU32::new(0));
        let worker = Arc::new(FeedbackQueue::new({
            let (blocked, release, starts, restored) = (
                blocked.clone(),
                release.clone(),
                starts.clone(),
                restored.clone(),
            );
            move |action| match action {
                FeedbackAction::Stop { .. } => {
                    blocked.wait();
                    release.wait();
                }
                FeedbackAction::Start => {
                    starts.fetch_add(1, Ordering::SeqCst);
                }
                FeedbackAction::Restore => {
                    restored.store(1, Ordering::SeqCst);
                }
            }
        }));
        worker.enqueue(FeedbackAction::Stop { end_cue: false });
        blocked.wait();
        worker.enqueue(FeedbackAction::Start);
        let shutdown = {
            let worker = worker.clone();
            std::thread::spawn(move || worker.shutdown())
        };
        while !worker.stopping.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        assert_eq!(restored.load(Ordering::SeqCst), 0);
        release.wait();
        shutdown.join().unwrap();
        worker.enqueue(FeedbackAction::Start);
        assert_eq!(starts.load(Ordering::SeqCst), 0);
        assert_eq!(restored.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn restores_previous_state_and_recovers_after_restart() {
        let dir = crate::test_support::TempDir::new("shuotype-mute-test");
        let marker = dir.join("state.json");
        let _ = fs::remove_file(&marker);
        let feedback = Feedback {
            device: FakeDevice(AtomicU32::new(0)),
            player: FakePlayer(AtomicU32::new(0)),
            marker: marker.clone(),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        feedback.start(true, true).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 1);
        assert_eq!(feedback.player.0.load(Ordering::SeqCst), 1);
        feedback.stop(true).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 0);
        // 正常結束錄音播結束音；取消（stop(false)）不出聲。
        assert_eq!(feedback.player.0.load(Ordering::SeqCst), 2);
        feedback.start(true, false).unwrap();
        let restarted = Feedback {
            device: FakeDevice(AtomicU32::new(1)),
            player: FakePlayer(AtomicU32::new(0)),
            marker,
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        restarted.recover().unwrap();
        assert_eq!(restarted.device.0.load(Ordering::SeqCst), 0);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn already_muted_stays_muted() {
        let feedback = Feedback {
            device: FakeDevice(AtomicU32::new(1)),
            player: FakePlayer(AtomicU32::new(0)),
            marker: std::env::temp_dir().join("shuotype-muted-unused"),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        feedback.start(true, false).unwrap();
        feedback.stop(false).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 1);
    }

    /// restore 模式：0 成功、1 裝置已不存在（藍牙重連後編號失效）、2 其他寫入失敗。
    struct FlakyDevice {
        muted: AtomicU32,
        restore_mode: AtomicU32,
        silenced: AtomicU32,
    }
    impl OutputDevice for FlakyDevice {
        fn current(&self) -> Result<SavedMute> {
            Ok(SavedMute {
                device: 7,
                uid: Some("headphones:output".into()),
                muted: self.muted.load(Ordering::SeqCst) != 0,
                volume: None,
            })
        }
        fn silence(&self, _: SavedMute) -> Result<()> {
            self.silenced.fetch_add(1, Ordering::SeqCst);
            self.muted.store(1, Ordering::SeqCst);
            Ok(())
        }
        fn restore(&self, saved: SavedMute) -> Result<()> {
            match self.restore_mode.load(Ordering::SeqCst) {
                1 => Err(DeviceGone.into()),
                2 => bail!("CoreAudio output write failed: 1852797029"),
                _ => {
                    self.muted.store(u32::from(saved.muted), Ordering::SeqCst);
                    Ok(())
                }
            }
        }
    }
    fn flaky(
        name: &str,
        restore_mode: u32,
    ) -> (
        Feedback<FlakyDevice, FakePlayer>,
        crate::test_support::TempDir,
    ) {
        let dir = crate::test_support::TempDir::new(&format!("shuotype-{name}"));
        let feedback = Feedback {
            device: FlakyDevice {
                muted: AtomicU32::new(0),
                restore_mode: AtomicU32::new(restore_mode),
                silenced: AtomicU32::new(0),
            },
            player: FakePlayer(AtomicU32::new(0)),
            marker: dir.join("state.json"),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        (feedback, dir)
    }

    #[test]
    fn device_gone_during_recording_clears_state_and_next_recording_mutes_again() {
        let (feedback, dir) = flaky("mute-gone", 1);
        feedback.start(true, true).unwrap();
        feedback.stop(false).unwrap();
        assert!(!feedback.marker.exists(), "消失裝置的 marker 要清掉");
        assert_eq!(feedback.player.0.load(Ordering::SeqCst), 1, "取消不出聲");
        feedback.device.restore_mode.store(0, Ordering::SeqCst);
        feedback.device.muted.store(0, Ordering::SeqCst);
        feedback.start(true, true).unwrap();
        assert_eq!(
            feedback.device.silenced.load(Ordering::SeqCst),
            2,
            "下一次錄音照常靜音"
        );
        feedback.stop(false).unwrap();
        assert_eq!(feedback.device.muted.load(Ordering::SeqCst), 0);
        assert_eq!(feedback.player.0.load(Ordering::SeqCst), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_failure_never_leaves_feedback_stuck() {
        let (feedback, dir) = flaky("mute-fail", 2);
        feedback.start(true, true).unwrap();
        assert!(feedback.stop(false).is_err());
        assert_eq!(
            feedback.player.0.load(Ordering::SeqCst),
            1,
            "還原失敗也不補播聲音"
        );
        assert!(!*feedback.active.lock().unwrap());
        assert!(feedback.saved.lock().unwrap().is_none());
        // marker 保留給之後重試；重試仍失敗時本次不靜音，但開始音照常。
        assert!(feedback.marker.exists());
        assert!(feedback.start(true, true).is_err());
        feedback.stop(false).unwrap();
        assert_eq!(feedback.player.0.load(Ordering::SeqCst), 2);
        // 寫入恢復正常後，舊 marker 被還原並清掉，靜音功能自動回來。
        feedback.device.restore_mode.store(0, Ordering::SeqCst);
        feedback.start(true, false).unwrap();
        feedback.stop(false).unwrap();
        assert!(!feedback.marker.exists());
        assert_eq!(feedback.device.muted.load(Ordering::SeqCst), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_marker_without_uid_still_parses() {
        let saved: SavedMute =
            serde_json::from_str(r#"{"device":1156,"muted":false,"volume":null}"#).unwrap();
        assert_eq!(saved.uid, None);
        assert_eq!(saved.device, 1156);
    }

    #[test]
    fn volume_fallback_restores_exact_scalar() {
        struct VolumeDevice(AtomicU32);
        impl OutputDevice for VolumeDevice {
            fn current(&self) -> Result<SavedMute> {
                let volume = f32::from_bits(self.0.load(Ordering::SeqCst));
                Ok(SavedMute {
                    device: 9,
                    uid: None,
                    muted: volume == 0.0,
                    volume: Some(volume),
                })
            }
            fn silence(&self, _: SavedMute) -> Result<()> {
                self.0.store(0f32.to_bits(), Ordering::SeqCst);
                Ok(())
            }
            fn restore(&self, saved: SavedMute) -> Result<()> {
                self.0
                    .store(saved.volume.unwrap().to_bits(), Ordering::SeqCst);
                Ok(())
            }
        }
        let dir = crate::test_support::TempDir::new("shuotype-volume-test");
        let feedback = Feedback {
            device: VolumeDevice(AtomicU32::new(0.37f32.to_bits())),
            player: FakePlayer(AtomicU32::new(0)),
            marker: dir.join("state.json"),
            saved: Mutex::new(None),
            active: Mutex::new(false),
        };
        feedback.start(true, false).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 0f32.to_bits());
        feedback.stop(false).unwrap();
        assert_eq!(feedback.device.0.load(Ordering::SeqCst), 0.37f32.to_bits());
        fs::remove_dir_all(dir).unwrap();
    }
}
