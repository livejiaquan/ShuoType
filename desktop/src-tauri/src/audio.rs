//! 音訊擷取（SPEC §3）：cpal 以裝置原生取樣率擷取、downmix mono，
//! 停止時用 rubato 重採樣到 16kHz——不強迫硬體改率（Handy 實證作法）。
//! 防呆與正規化語意自 prototype/main.py 移植（<0.3s、RMS<0.01、peak normalize 0.95）。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{bounded, Sender};

pub const TARGET_RATE: u32 = 16_000;
pub const MIN_DURATION_S: f64 = 0.3;
pub const SILENCE_RMS: f32 = 0.01;
pub const MAX_RECORDING_S: f64 = 540.0;
pub const MAX_RECORDING_SAMPLES: usize = TARGET_RATE as usize * MAX_RECORDING_S as usize;
/// 使用者放開熱鍵後仍保留一小段尾音，避免最後一個音節被硬切掉。
///
/// 延遲只發生在持有 cpal stream 的錄音執行緒；音訊 callback 不會 sleep，
/// channel 非正常斷線時也會立刻關閉 stream，避免退出流程被額外拖慢。
pub const POST_ROLL: Duration = Duration::from_millis(200);

// ─── 純函數（可測） ───────────────────────────────────────────────────────────

/// Show MM:SS for the final minute, ceil remaining seconds,
/// and remove the text at the limit as processing begins.
pub fn recording_countdown(elapsed: Duration) -> Option<String> {
    let seconds = elapsed.as_secs_f64();
    if seconds < MAX_RECORDING_S - 60.0 || recording_limit_reached(elapsed) {
        return None;
    }
    let remaining = (MAX_RECORDING_S - seconds).ceil() as u64;
    Some(format!("{:02}:{:02}", remaining / 60, remaining % 60))
}

pub fn recording_limit_reached(elapsed: Duration) -> bool {
    elapsed >= Duration::from_secs_f64(MAX_RECORDING_S)
}

/// Post-roll and resampler flush can cross the cap; every downstream consumer
/// (ASR, optional retention, memory recovery) receives the same bounded audio.
fn bounded_recording(mut samples: Vec<f32>) -> Vec<f32> {
    samples.truncate(MAX_RECORDING_SAMPLES);
    samples
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// peak normalize 到 0.95（peak 太小就原樣返回，避免放大底噪）
pub fn normalize(mut samples: Vec<f32>) -> Vec<f32> {
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.001 {
        let gain = 0.95 / peak;
        for s in &mut samples {
            *s *= gain;
        }
    }
    samples
}

#[derive(Debug, PartialEq, Eq)]
pub enum AudioGuard {
    TooShort,
    Silent,
}

/// 錄音品質防呆：太短或靜音時回 Err（對應 prototype `_collect_audio`）
pub fn validate(samples: &[f32], rate: u32) -> Result<(), AudioGuard> {
    let dur = samples.len() as f64 / rate as f64;
    if dur < MIN_DURATION_S {
        return Err(AudioGuard::TooShort);
    }
    if rms(samples) < SILENCE_RMS && !has_speech_windows(samples, rate) {
        return Err(AudioGuard::Silent);
    }
    Ok(())
}

/// 整段平均會被免持錄音的長停頓拉低：改看 100ms 短窗，至少兩個短窗的 RMS 超過門檻
/// 就算有聲音（單一個敲桌、按鍵聲不算）。只會比整段平均寬鬆，不會更嚴格。
fn has_speech_windows(samples: &[f32], rate: u32) -> bool {
    const MIN_WINDOWS: usize = 2;
    let window = (rate as usize / 10).max(1);
    samples
        .chunks(window)
        .filter(|chunk| chunk.len() * 2 >= window && rms(chunk) >= SILENCE_RMS)
        .take(MIN_WINDOWS)
        .count()
        >= MIN_WINDOWS
}

/// 錄音停止後轉成 16kHz：本來就是 16kHz（藍牙 HFP 等）直接交出原 Vec，
/// 不再整段複製一份（長錄音停止瞬間的峰值記憶體）。
fn native_to_16k(native: Vec<f32>, rate: u32) -> Result<Vec<f32>> {
    if rate == TARGET_RATE {
        return Ok(native);
    }
    resample_to_16k(&native, rate)
}

/// 整段重採樣到 16kHz mono。from_rate == 16k 時原樣返回。
pub fn resample_to_16k(samples: &[f32], from_rate: u32) -> Result<Vec<f32>> {
    if from_rate == TARGET_RATE {
        return Ok(samples.to_vec());
    }
    use rubato::{FftFixedIn, Resampler};

    const CHUNK: usize = 1024;
    let mut resampler =
        FftFixedIn::<f32>::new(from_rate as usize, TARGET_RATE as usize, CHUNK, 2, 1)
            .context("create resampler")?;
    let mut out: Vec<f32> = Vec::with_capacity(
        (samples.len() as f64 * TARGET_RATE as f64 / from_rate as f64) as usize + CHUNK,
    );

    let mut pos = 0;
    while pos + CHUNK <= samples.len() {
        let chunk = [&samples[pos..pos + CHUNK]];
        let res = resampler.process(&chunk, None).context("resample chunk")?;
        out.extend_from_slice(&res[0]);
        pos += CHUNK;
    }
    // 尾段 + flush
    if pos < samples.len() {
        let tail = [&samples[pos..]];
        let res = resampler
            .process_partial(Some(&tail), None)
            .context("resample tail")?;
        out.extend_from_slice(&res[0]);
    }
    let res = resampler
        .process_partial::<&[f32]>(None, None)
        .context("resampler flush")?;
    out.extend_from_slice(&res[0]);
    Ok(out)
}

// ─── 擷取（cpal Stream 不是 Send，整個生命週期關在專屬執行緒） ─────────────────

/// f32 的原子存取（bit cast 進 AtomicU32）
#[derive(Default)]
pub struct AtomicLevel {
    smoothed: AtomicU32,
    raw: AtomicU32,
    first_frame: OnceLock<Instant>,
}

impl AtomicLevel {
    pub fn set(&self, v: f32) {
        self.smoothed.store(v.to_bits(), Ordering::Relaxed);
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.smoothed.load(Ordering::Relaxed))
    }

    fn observe(&self, rms: f32) {
        self.raw.store(rms.to_bits(), Ordering::Relaxed);
        self.first_frame.get_or_init(Instant::now);
        self.set(self.get() * 0.6 + rms * 0.4);
    }

    fn raw(&self) -> Option<f64> {
        self.first_frame.get()?;
        Some(f32::from_bits(self.raw.load(Ordering::Relaxed)) as f64)
    }
}

struct CaptureFailure {
    failed: AtomicBool,
    notify: Box<dyn Fn() + Send + Sync>,
}

impl CaptureFailure {
    fn new(notify: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            failed: AtomicBool::new(false),
            notify: Box::new(notify),
        }
    }

    fn report(&self) {
        if !self.failed.swap(true, Ordering::SeqCst) {
            (self.notify)();
        }
    }
}

pub struct CaptureHandle {
    stop_tx: Sender<bool>,
    join: JoinHandle<Result<Vec<f32>>>,
    level: Arc<AtomicLevel>,
    started: Instant,
    device_name: Option<String>,
    comparing: Arc<AtomicBool>,
    failure: Arc<CaptureFailure>,
}

impl CaptureHandle {
    /// 共享電平（給獨立的 poller 執行緒，capture handle 移交後仍可讀）
    pub fn level_handle(&self) -> Arc<AtomicLevel> {
        self.level.clone()
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// 停止並取回 16kHz mono 音訊（未 normalize、未 validate——由 pipeline 決定）
    pub fn stop(self) -> Result<Vec<f32>> {
        self.finish(true)
    }

    /// 取消、切換裝置或退出時立即關閉，不為已作廢的錄音多留尾音。
    pub fn stop_immediately(self) -> Result<Vec<f32>> {
        self.finish(false)
    }

    fn finish(self, keep_post_roll: bool) -> Result<Vec<f32>> {
        self.cancel_comparison();
        let _ = self.stop_tx.send(keep_post_roll);
        let samples = self
            .join
            .join()
            .map_err(|_| anyhow!("audio thread panicked"))??;
        // 麥克風在錄音中斷線（拔掉接收器、藍牙斷開）：錄音停在斷線那一刻，
        // 已錄到的音訊照常處理；一點都沒錄到才算失敗。
        anyhow::ensure!(
            !(self.failure.failed.load(Ordering::SeqCst) && samples.is_empty()),
            "audio input interrupted"
        );
        Ok(samples)
    }

    /// 實際打開的裝置名稱（找不到指定裝置時是系統預設的名稱）。
    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }

    pub fn has_failed(&self) -> bool {
        self.failure.failed.load(Ordering::SeqCst)
    }

    /// 裝置是否已斷線（給獨立的 poller 執行緒，capture handle 移交後仍可讀）
    pub fn failed_handle(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let failure = self.failure.clone();
        move || failure.failed.load(Ordering::SeqCst)
    }

    pub fn cancel_comparison(&self) {
        self.comparing.store(false, Ordering::SeqCst);
    }

    /// No candidate PCM leaves its callback. This worker never joins the recording path.
    /// `show` receives the better device's name.
    pub fn suggest_better_microphone(&self, show: impl FnOnce(String) + Send + 'static) {
        let level = self.level.clone();
        let active = self.comparing.clone();
        let name = self.device_name.clone();
        std::thread::spawn(move || {
            // Do not overlap probes across rapidly restarted recordings.
            static PROBE: Mutex<()> = Mutex::new(());
            let Some(name) = name else {
                return;
            };
            let running =
                || active.load(Ordering::SeqCst) && !crate::SHUTTING_DOWN.load(Ordering::SeqCst);
            while level.first_frame.get().is_none() {
                if !wait_for_probe(Duration::from_millis(10), &running) {
                    return;
                }
            }
            let delay = Duration::from_millis(crate::microphone_hint::START_DELAY_MS)
                .saturating_sub(level.first_frame.get().unwrap().elapsed());
            if !wait_for_probe(delay, &running) {
                return;
            }
            let Ok(_guard) = PROBE.try_lock() else {
                return;
            };
            let now = crate::hotkey::unix_now();
            let path = crate::settings::config_path();
            if !matches!(reserve_probe_attempt(&path, now), Ok(true)) || !running() {
                return;
            }
            if let Some(candidate) = compare_inputs(&name, &level, &running) {
                if running() {
                    show(candidate);
                }
            }
        });
    }
}

/// The reservation is consumed even if enumeration, opening, or comparison later fails.
fn reserve_probe_attempt(path: &std::path::Path, now: u64) -> Result<bool> {
    use crate::{microphone_hint::attempt_due, settings};
    let due = |cfg: &serde_json::Map<String, serde_json::Value>| {
        // Wait until onboarding for the current platform is completed.
        cfg.get("setup_completed")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
            && attempt_due(
                now,
                cfg.get("microphone_hint_last_attempt")
                    .and_then(serde_json::Value::as_u64),
            )
    };
    if !due(&settings::load_config(path)) {
        return Ok(false);
    }
    settings::mutate_config(path, |cfg| {
        let reserved = due(cfg);
        if reserved {
            cfg.insert("microphone_hint_last_attempt".into(), now.into());
        }
        Ok(reserved)
    })
}

fn wait_for_probe(duration: Duration, running: &impl Fn() -> bool) -> bool {
    let until = Instant::now() + duration;
    while running() {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
    false
}

struct CandidateProbe {
    // Stream is dropped before the suggestion is returned; all early returns drop the Vec too.
    _stream: cpal::Stream,
    name: String,
    level: Arc<AtomicLevel>,
    failed: Arc<AtomicBool>,
}

fn open_probe(device: &cpal::Device, name: String) -> Option<CandidateProbe> {
    let config = device.default_input_config().ok()?;
    let channels = config.channels() as usize;
    if channels == 0 {
        return None;
    }
    let level = Arc::new(AtomicLevel::default());
    let meter = level.clone();
    let failed = Arc::new(AtomicBool::new(false));
    let error = failed.clone();
    let err_fn = move |_| {
        error.store(true, Ordering::SeqCst);
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                meter.observe(probe_rms(data, channels, |s| s));
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config.into(),
            move |data: &[i16], _| {
                meter.observe(probe_rms(data, channels, |s| s as f32 / 32768.0));
            },
            err_fn,
            None,
        ),
        _ => return None,
    }
    .ok()?;
    stream.play().ok()?;
    Some(CandidateProbe {
        _stream: stream,
        name,
        level,
        failed,
    })
}

/// Downmix and RMS without allocating or retaining any candidate samples.
fn probe_rms<T: Copy>(data: &[T], channels: usize, to_f32: impl Fn(T) -> f32) -> f32 {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    downmix(data, channels, to_f32, |mono| {
        sum += (mono as f64) * (mono as f64);
        count += 1;
    });
    if count == 0 {
        0.0
    } else {
        (sum / count as f64).sqrt() as f32
    }
}

/// 多聲道轉單聲道：只平均這一段裡「有聲音」的聲道（能量不低於最響聲道的 1%，約 -20 dB）。
/// 多軌錄音介面只有第 1 軌接麥克風時，其他空軌不會把人聲平均掉成 1/N 而被誤判靜音；
/// 兩軌都收到同一支麥克風時仍是一般平均。即時音訊 callback 用，不配置記憶體。
fn downmix<T: Copy>(
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
    mut emit: impl FnMut(f32),
) {
    const MAX_CHANNELS: usize = 32;
    if channels <= 1 {
        data.iter().for_each(|sample| emit(to_f32(*sample)));
        return;
    }
    let mut energy = [0.0f64; MAX_CHANNELS];
    let tracked = channels.min(MAX_CHANNELS);
    if channels <= MAX_CHANNELS {
        for frame in data.chunks_exact(channels) {
            for (slot, sample) in energy.iter_mut().zip(frame) {
                let value = to_f32(*sample) as f64;
                *slot += value * value;
            }
        }
    }
    let loudest = energy[..tracked].iter().copied().fold(0.0f64, f64::max);
    // 超過 32 軌或整段全靜音：所有聲道一起平均（原本的行為）。
    let active = |channel: usize| {
        channels > MAX_CHANNELS || loudest == 0.0 || energy[channel] >= loudest * 0.01
    };
    let active_count = (0..channels).filter(|&c| active(c)).count().max(1);
    for frame in data.chunks_exact(channels) {
        let sum: f32 = frame
            .iter()
            .enumerate()
            .filter(|(channel, _)| active(*channel))
            .map(|(_, sample)| to_f32(*sample))
            .sum();
        emit(sum / active_count as f32);
    }
}

fn compare_inputs(
    current: &str,
    level: &AtomicLevel,
    running: &impl Fn() -> bool,
) -> Option<String> {
    let safe = crate::microphone_candidates::safe_names();
    let host = cpal::default_host();
    // input_devices() probes formats before filtering, potentially activating Bluetooth HAL.
    let devices: Vec<_> = host
        .devices()
        .ok()?
        .filter_map(|device| {
            let name = device.name().ok()?;
            (name != current && safe.contains(&name)).then_some((device, name))
        })
        .collect();
    let mut probes = Vec::new();
    for (index, (device, name)) in devices.iter().enumerate() {
        if !running() {
            return None;
        }
        // Re-read transport metadata just before opening (hotplug can change the inventory).
        if device.name().ok().as_ref() == Some(name)
            && crate::microphone_candidates::safe_names().contains(name)
        {
            if let Some(probe) = open_probe(device, name.clone()) {
                probes.push(probe);
            }
        }
        if index + 1 < devices.len()
            && !wait_for_probe(
                Duration::from_millis(crate::microphone_hint::OPEN_INTERVAL_MS),
                running,
            )
        {
            return None;
        }
    }
    if probes.is_empty() || !running() {
        return None;
    }
    let best = crate::microphone_hint::compare(
        probes.len(),
        |index| {
            if index == 0 {
                return level.raw();
            }
            let probe = &probes[index - 1];
            if probe.failed.load(Ordering::SeqCst) {
                None
            } else {
                // Like an empty WebAudio analyser, a not-yet-delivered first frame is silence.
                Some(probe.level.raw().unwrap_or(0.0))
            }
        },
        || {
            wait_for_probe(
                Duration::from_millis(crate::microphone_hint::SAMPLE_INTERVAL_MS),
                running,
            )
        },
    );
    let name = best
        .filter(|&index| !probes[index].failed.load(Ordering::SeqCst))
        .map(|index| probes[index].name.clone());
    drop(probes);
    name
}

/// 列出可用輸入裝置名稱（給設定 UI）
/// 只讀 CoreAudio 名稱，不打開裝置：主視窗每 2 秒刷新一次，CPAL 的 `input_devices()`
/// 會逐一試開裝置的格式，可能把附近的 iPhone（接續互通麥克風）叫醒並發出提示音。
pub fn list_input_devices() -> Vec<String> {
    crate::microphone_candidates::input_names()
}

/// 系統預設輸入裝置名稱
pub fn default_input_name() -> Option<String> {
    cpal::default_host().default_input_device()?.name().ok()
}

/// 指定麥克風時與 CPAL 清單對位用的 CoreAudio 裝置清單（`microphone_candidates::input_flags`）。
pub enum InputFlags {
    /// 開麥時在錄音執行緒列舉。
    Enumerate,
    /// 呼叫端開麥前已列舉過（列舉失敗為 None），不再列舉一次。
    Known(Option<crate::microphone_candidates::InputFlagList>),
}

fn pick_device(
    host: &cpal::Host,
    preferred: Option<&str>,
    flags: InputFlags,
) -> Option<cpal::Device> {
    if let Some(name) = preferred {
        // devices() 不試開格式；只有選中的那一個會被打開。
        if let Ok(devices) = host.devices() {
            let mut devices: Vec<_> = devices.collect();
            let names: Vec<Option<String>> = devices.iter().map(|d| d.name().ok()).collect();
            // 兩份清單對不上（列舉之間剛好插拔）時照舊退回第一個同名裝置。
            let flags = match flags {
                InputFlags::Known(flags) => flags,
                InputFlags::Enumerate => crate::microphone_candidates::input_flags(),
            };
            if let Some(index) = choose_input_device(&names, flags.as_deref(), name) {
                return Some(devices.swap_remove(index));
            }
        }
        tracing::warn!("input device not found, falling back to default");
    }
    host.default_input_device()
}

/// 指定麥克風：同名的純輸出裝置（例如同名喇叭）不可選。CoreAudio metadata 與 CPAL
/// 列舉同序；兩份清單對得上時只選有輸入串流的那個。對不上（列舉之間剛好插拔）時
/// 退回舊行為：第一個同名的裝置。
fn choose_input_device(
    names: &[Option<String>],
    flags: Option<&[(String, bool)]>,
    wanted: &str,
) -> Option<usize> {
    let aligned = flags.filter(|flags| {
        flags.len() == names.len()
            && flags
                .iter()
                .zip(names)
                .all(|((flag_name, _), name)| name.as_deref() == Some(flag_name.as_str()))
    });
    match aligned {
        Some(flags) => flags
            .iter()
            .position(|(name, input)| *input && name == wanted),
        None => names
            .iter()
            .position(|name| name.as_deref() == Some(wanted)),
    }
}

fn post_roll_duration(keep_post_roll: bool) -> Duration {
    if keep_post_roll {
        POST_ROLL
    } else {
        Duration::ZERO
    }
}

/// 開始錄音：專屬執行緒持有 cpal stream，收 mono 原生率樣本；
/// stop() 後重採樣到 16k 返回。preferred_device 找不到時退回系統預設。
pub fn start_capture_with_error(
    preferred_device: Option<String>,
    flags: InputFlags,
    notify: impl Fn() + Send + Sync + 'static,
) -> Result<CaptureHandle> {
    start_capture_inner(preferred_device, flags, notify, true)
}

/// 麥克風測試用：只算音量、不留樣本。測試可能開著好幾分鐘（選擇麥克風視窗），
/// 留樣本會一直吃記憶體；開始聽寫要先停掉測試，停止時也不必接段、重採樣而拖慢開麥。
pub fn start_level_monitor(preferred_device: Option<String>) -> Result<CaptureHandle> {
    start_capture_inner(preferred_device, InputFlags::Enumerate, || {}, false)
}

fn start_capture_inner(
    preferred_device: Option<String>,
    flags: InputFlags,
    notify: impl Fn() + Send + Sync + 'static,
    keep_samples: bool,
) -> Result<CaptureHandle> {
    crate::microphone_permission::status()
        .ensure_authorized()
        .map_err(anyhow::Error::msg)?;
    let (stop_tx, stop_rx) = bounded::<bool>(1);
    let (ready_tx, ready_rx) = bounded::<Result<Option<String>>>(1);
    let level = Arc::new(AtomicLevel::default());
    let level_thread = level.clone();
    let comparing = Arc::new(AtomicBool::new(true));
    let comparing_thread = comparing.clone();
    let failure = Arc::new(CaptureFailure::new(notify));
    let failure_thread = failure.clone();
    let (error_tx, error_rx) = bounded::<()>(1);

    let join = std::thread::spawn(move || -> Result<Vec<f32>> {
        struct StopProbe(Arc<AtomicBool>);
        impl Drop for StopProbe {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _stop_probe = StopProbe(comparing_thread.clone());
        let host = cpal::default_host();
        let device = match pick_device(&host, preferred_device.as_deref(), flags) {
            Some(d) => d,
            None => {
                let _ = ready_tx.send(Err(anyhow!("no input device available")));
                return Err(anyhow!("no input device available"));
            }
        };
        let device_name = device.name().ok();
        if device_name.is_some() {
            tracing::info!("capturing from selected input device");
        }
        let config = match device.default_input_config() {
            Ok(c) => c,
            Err(e) => {
                let _ = ready_tx.send(Err(anyhow!("default_input_config: {e}")));
                return Err(anyhow!("default_input_config: {e}"));
            }
        };
        let rate = config.sample_rate().0;
        let channels = config.channels() as usize;

        // 每段 30 秒 mono native-rate：一般聽寫只用一段；長錄音滿了開新段，
        // 即時 callback 內不會把整段錄音搬到更大的 Vec。
        let samples: Arc<Mutex<SampleChunks>> = Arc::new(Mutex::new(if keep_samples {
            SampleChunks::new(rate as usize * 30)
        } else {
            SampleChunks::discarding()
        }));
        let samples_cb = samples.clone();
        let level_cb = level_thread.clone();

        let err_fn = move |_e| {
            failure_thread.report();
            let _ = error_tx.try_send(());
            comparing_thread.store(false, Ordering::SeqCst);
            tracing::warn!("[audio] stream error: [details omitted]");
        };
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    push_mono(data, channels, &samples_cb, &level_cb);
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    push_i16_mono(data, channels, &samples_cb, &level_cb);
                },
                err_fn,
                None,
            ),
            fmt => {
                let _ = ready_tx.send(Err(anyhow!("unsupported sample format {fmt:?}")));
                return Err(anyhow!("unsupported sample format {fmt:?}"));
            }
        }
        .context("build input stream")?;

        stream.play().context("start stream")?;
        let _ = ready_tx.send(Ok(device_name));

        // 等 stop 訊號（錄音上限由 pipeline 的 watchdog 送 force_stop 事件處理）。
        // 收到明確 stop 後，錄音執行緒繼續讓 callback 收 200ms 尾音再關 stream；
        // 這不阻塞 cpal callback。若 sender 非預期被丟棄則立刻關閉，方便退出。
        let keep_post_roll = crossbeam_channel::select! {
            recv(error_rx) -> _ => false,
            recv(stop_rx) -> keep => keep.unwrap_or(false),
        };
        let delay = post_roll_duration(keep_post_roll);
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        drop(stream);
        if !keep_samples {
            return Ok(Vec::new());
        }

        let native: Vec<f32> = samples.lock().unwrap().take();
        native_to_16k(native, rate).map(bounded_recording)
    });

    // 等 stream 真的開起來（或失敗），失敗要立刻讓 caller 知道
    match ready_rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(device_name)) => Ok(CaptureHandle {
            stop_tx,
            join,
            level,
            started: Instant::now(),
            device_name,
            comparing,
            failure,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(anyhow!("audio thread did not start in time")),
    }
}

/// 錄音 callback 寫入樣本的地方。
trait SampleSink {
    fn push_sample(&mut self, sample: f32);
}

#[cfg(test)]
impl SampleSink for Vec<f32> {
    fn push_sample(&mut self, sample: f32) {
        self.push(sample);
    }
}

/// 錄音中的樣本分段存放。單一 Vec 超過容量時要整段搬家（9 分鐘 48 kHz 約 92 MB），
/// 而這發生在 CoreAudio 即時 callback 裡；分段後滿了只開新的一段，既有樣本不動。
/// 停止錄音後才在錄音執行緒接成一段。
struct SampleChunks {
    chunks: Vec<Vec<f32>>,
    chunk_len: usize,
    /// false＝只看音量（麥克風測試）：樣本直接丟掉。
    keep: bool,
}

impl SampleChunks {
    fn new(chunk_len: usize) -> Self {
        let chunk_len = chunk_len.max(1);
        // 段落清單本身預留到超過錄音上限，callback 內也不用擴充它。
        let mut chunks = Vec::with_capacity(32);
        chunks.push(Vec::with_capacity(chunk_len));
        Self {
            chunks,
            chunk_len,
            keep: true,
        }
    }

    /// 麥克風測試：不預留也不存樣本，音量照算（在 push_downmixed）。
    fn discarding() -> Self {
        Self {
            chunks: Vec::new(),
            chunk_len: 0,
            keep: false,
        }
    }

    fn take(&mut self) -> Vec<f32> {
        let mut chunks = std::mem::take(&mut self.chunks);
        if chunks.len() == 1 {
            chunks.pop().unwrap_or_default()
        } else {
            // 逐段搬入、每段搬完就釋放：峰值是總長加一段，不是兩份完整錄音。
            let total = chunks.iter().map(Vec::len).sum();
            let mut out = Vec::with_capacity(total);
            for chunk in chunks {
                out.extend_from_slice(&chunk);
            }
            out
        }
    }
}

impl SampleSink for SampleChunks {
    fn push_sample(&mut self, sample: f32) {
        if !self.keep {
            return;
        }
        match self.chunks.last_mut() {
            Some(chunk) if chunk.len() < self.chunk_len => chunk.push(sample),
            _ => {
                let mut chunk = Vec::with_capacity(self.chunk_len);
                chunk.push(sample);
                self.chunks.push(chunk);
            }
        }
    }
}

fn push_mono(data: &[f32], channels: usize, samples: &Mutex<impl SampleSink>, level: &AtomicLevel) {
    push_downmixed(data, channels, |s| s, samples, level);
}

fn push_i16_mono(
    data: &[i16],
    channels: usize,
    samples: &Mutex<impl SampleSink>,
    level: &AtomicLevel,
) {
    push_downmixed(data, channels, |s| s as f32 / 32768.0, samples, level);
}

fn push_downmixed<T: Copy>(
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
    samples: &Mutex<impl SampleSink>,
    level: &AtomicLevel,
) {
    let mut output = samples.lock().unwrap();
    let mut sum_sq = 0.0f64;
    let mut count = 0usize;
    downmix(data, channels, to_f32, |mono| {
        output.push_sample(mono);
        sum_sq += (mono as f64) * (mono as f64);
        count += 1;
    });
    // 平滑：level*0.6 + rms*0.4（prototype 語意）
    if count > 0 {
        level.observe((sum_sq / count as f64).sqrt() as f32);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stream_failure_notifies_once_and_keeps_partial_capture() {
        let (tx, rx) = bounded(1);
        let failure = Arc::new(CaptureFailure::new(move || {
            let _ = tx.send(());
        }));
        let (stop_tx, _) = bounded(1);
        let handle = CaptureHandle {
            stop_tx,
            join: std::thread::spawn(|| Ok(vec![0.2; 16_000])),
            level: Arc::new(AtomicLevel::default()),
            started: Instant::now(),
            device_name: None,
            comparing: Arc::new(AtomicBool::new(true)),
            failure: failure.clone(),
        };
        // 收音測試的背景迴圈拿這個看裝置是否斷線（handle 已交給 mic_test 槽位）。
        let failed = handle.failed_handle();
        assert!(!failed());
        failure.report();
        failure.report();
        assert!(failed());
        assert!(rx.try_recv().is_ok());
        assert!(
            rx.try_recv().is_err(),
            "one terminal notification per capture"
        );
        assert_eq!(
            handle.stop_immediately().unwrap().len(),
            16_000,
            "audio recorded before the device disconnected is kept"
        );
        let failure = Arc::new(CaptureFailure::new(|| {}));
        let (stop_tx, _) = bounded(1);
        let empty = CaptureHandle {
            stop_tx,
            join: std::thread::spawn(|| Ok(Vec::new())),
            level: Arc::new(AtomicLevel::default()),
            started: Instant::now(),
            device_name: None,
            comparing: Arc::new(AtomicBool::new(true)),
            failure: failure.clone(),
        };
        failure.report();
        assert!(
            empty.stop().is_err(),
            "a disconnect before any audio arrived is still a failure"
        );
    }

    use super::*;

    #[test]
    fn countdown_boundaries() {
        for (elapsed, expected) in [
            (479.999, None),
            (480.0, Some("01:00")),
            (480.999, Some("01:00")),
            (481.0, Some("00:59")),
            (539.0, Some("00:01")),
            (539.999, Some("00:01")),
            (540.0, None),
            (541.0, None),
        ] {
            assert_eq!(
                recording_countdown(Duration::from_secs_f64(elapsed)).as_deref(),
                expected
            );
        }
        assert!(!recording_limit_reached(Duration::from_millis(539_999)));
        assert!(recording_limit_reached(Duration::from_secs(540)));
        assert!(recording_limit_reached(Duration::from_secs(541)));
    }

    #[test]
    fn capture_output_caps_post_roll_and_resampler_padding_at_nine_minutes() {
        let short = vec![0.25; 160];
        assert_eq!(bounded_recording(short.clone()), short);
        let capped = bounded_recording(vec![0.25; 16_000 * 541]);
        assert_eq!(capped.len(), 16_000 * 540);
        assert_eq!(capped.last(), Some(&0.25));
    }

    #[test]
    fn candidate_rms_matches_main_downmix_without_saving_samples() {
        let samples = Mutex::new(Vec::new());
        let level = AtomicLevel::default();
        let data = [1.0, -1.0, 0.5, 0.5];
        assert_eq!(level.raw(), None);
        push_mono(&data, 2, &samples, &level);
        assert_eq!(level.raw(), Some(probe_rms(&data, 2, |s| s) as f64));
        assert!((level.get() as f64 - level.raw().unwrap() * 0.4).abs() < 1e-6);
        assert_eq!(probe_rms::<f32>(&[], 1, |s| s), 0.0);
        assert_eq!(probe_rms(&[1.0f32, -1.0], 1, |s| s), 1.0);
    }

    #[test]
    fn candidate_wait_cancellation_never_waits_for_the_comparison_deadline() {
        assert!(!wait_for_probe(Duration::from_secs(60), &|| false));
        assert!(wait_for_probe(Duration::ZERO, &|| true));
    }

    #[test]
    fn probe_attempt_is_persisted_before_comparison_and_survives_config_reload() {
        let dir = crate::test_support::TempDir::new("shuotype-f06");
        let path = dir.join("config.json");
        crate::settings::update_config_key(&path, "unknown_field", "preserved".into()).unwrap();
        assert!(!reserve_probe_attempt(&path, 100).unwrap());
        assert!(crate::settings::load_config(&path)["microphone_hint_last_attempt"].is_null());
        crate::settings::update_config_key(&path, "setup_completed", true.into()).unwrap();
        assert!(reserve_probe_attempt(&path, 100).unwrap());
        let cfg = crate::settings::load_config(&path);
        assert_eq!(cfg["microphone_hint_last_attempt"], 100);
        assert_eq!(cfg["unknown_field"], "preserved");
        assert!(!reserve_probe_attempt(&path, 86_499).unwrap());
        assert!(reserve_probe_attempt(&path, 86_500).unwrap());
        assert_eq!(
            crate::settings::load_config(&path)["microphone_hint_last_attempt"],
            86_500
        );
        // An unreadable config path must not allow a probe.
        let invalid = path.join("cannot-write.json");
        assert!(!reserve_probe_attempt(&invalid, 100).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rms_of_silence_is_zero_and_of_ones_is_one() {
        assert_eq!(rms(&[0.0; 100]), 0.0);
        assert!((rms(&[1.0; 100]) - 1.0).abs() < 1e-6);
        assert_eq!(rms(&[]), 0.0);
    }

    /// 長錄音跨段：樣本順序與內容不變，已寫入的段不會被搬家（callback 內沒有大量複製）。
    #[test]
    fn chunked_capture_never_moves_recorded_samples() {
        let samples = Mutex::new(SampleChunks::new(4));
        let first = samples.lock().unwrap().chunks[0].as_ptr();
        let data: Vec<f32> = (0..22).map(|i| i as f32 / 100.0).collect();
        for block in data.chunks(3) {
            push_mono(block, 1, &samples, &AtomicLevel::default());
        }
        let mut chunks = samples.lock().unwrap();
        assert_eq!(chunks.chunks[0].as_ptr(), first);
        assert!(chunks.chunks.iter().all(|chunk| chunk.len() <= 4));
        assert_eq!(chunks.take(), data);
        // 單段（一般聽寫）直接交出，不另外複製。
        let mut single = SampleChunks::new(8);
        single.push_sample(0.5);
        let ptr = single.chunks[0].as_ptr();
        let taken = single.take();
        assert_eq!((taken.as_ptr(), taken), (ptr, vec![0.5]));
    }

    /// 已是 16kHz 的錄音停止時直接交出原 Vec，不另外複製一份。
    #[test]
    fn native_16k_recording_is_handed_over_without_copy() {
        let native = vec![0.25_f32; 1600];
        let ptr = native.as_ptr();
        let out = native_to_16k(native, TARGET_RATE).unwrap();
        assert_eq!((out.as_ptr(), out.len()), (ptr, 1600));
    }

    /// 麥克風測試只看音量：開再久都不留樣本（持續模式可能開好幾分鐘），
    /// 停止時沒有東西要接段、重採樣，開始聽寫先停測試才不會被拖慢。
    #[test]
    fn level_monitor_keeps_the_level_but_no_samples() {
        let samples = Mutex::new(SampleChunks::discarding());
        let level = AtomicLevel::default();
        for _ in 0..100 {
            push_mono(&[0.5; 4_800], 1, &samples, &level);
        }
        assert!(level.get() > 0.4, "音量照常更新");
        let mut chunks = samples.lock().unwrap();
        assert!(chunks.chunks.iter().all(|chunk| chunk.capacity() == 0));
        assert!(chunks.take().is_empty());
    }

    #[test]
    fn realtime_downmix_paths_do_not_need_temporary_buffers() {
        let f32_out = Mutex::new(Vec::new());
        let f32_level = AtomicLevel::default();
        push_mono(&[1.0, -1.0, 0.5, 0.5], 2, &f32_out, &f32_level);
        assert_eq!(*f32_out.lock().unwrap(), vec![0.0, 0.5]);

        let i16_out = Mutex::new(Vec::new());
        let i16_level = AtomicLevel::default();
        push_i16_mono(&[32767, 32767, -32768, -32768], 2, &i16_out, &i16_level);
        let samples = i16_out.lock().unwrap();
        assert_eq!(samples.len(), 2);
        assert!(samples[0] > 0.99);
        assert_eq!(samples[1], -1.0);
    }

    #[test]
    fn normalize_scales_peak_to_095() {
        let out = normalize(vec![0.1, -0.5, 0.25]);
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.95).abs() < 1e-6);
    }

    #[test]
    fn normalize_leaves_near_silence_untouched() {
        let out = normalize(vec![0.0005, -0.0002]);
        assert_eq!(out, vec![0.0005, -0.0002]);
    }

    #[test]
    fn validate_rejects_short_and_silent() {
        // 0.2s @16k → 太短
        let short = vec![0.5f32; (TARGET_RATE as f64 * 0.2) as usize];
        assert_eq!(validate(&short, TARGET_RATE), Err(AudioGuard::TooShort));
        // 1s 靜音
        let silent = vec![0.001f32; TARGET_RATE as usize];
        assert_eq!(validate(&silent, TARGET_RATE), Err(AudioGuard::Silent));
        // 1s 有聲
        let ok = vec![0.5f32; TARGET_RATE as usize];
        assert_eq!(validate(&ok, TARGET_RATE), Ok(()));
    }

    #[test]
    fn long_pause_with_short_speech_is_not_silent_but_a_single_click_is() {
        // 免持：講 0.5 秒、停 20 秒（整段平均遠低於門檻）。
        let mut speech = vec![0.05f32; TARGET_RATE as usize / 2];
        speech.extend(vec![0.0005f32; TARGET_RATE as usize * 20]);
        assert!(rms(&speech) < SILENCE_RMS);
        assert_eq!(validate(&speech, TARGET_RATE), Ok(()));
        // 只有一個 100ms 的敲擊聲：仍算沒聲音。
        let mut click = vec![0.0005f32; TARGET_RATE as usize * 5];
        click[..TARGET_RATE as usize / 10].fill(0.02);
        assert!(rms(&click) < SILENCE_RMS);
        assert_eq!(validate(&click, TARGET_RATE), Err(AudioGuard::Silent));
    }

    #[test]
    fn multichannel_interface_with_one_live_input_keeps_full_level() {
        // 4 軌介面，只有第 2 軌接麥克風：不可被空軌平均成 1/4。
        let data: Vec<f32> = (0..400)
            .flat_map(|i| {
                let v = if i % 2 == 0 { 0.2 } else { -0.2 };
                [0.0, v, 0.0, 0.0]
            })
            .collect();
        let out = Mutex::new(Vec::new());
        push_mono(&data, 4, &out, &AtomicLevel::default());
        let out = out.lock().unwrap();
        assert_eq!(out.len(), 400);
        assert!((rms(&out) - 0.2).abs() < 1e-6);
        assert!((probe_rms(&data, 4, |s| s) - 0.2).abs() < 1e-6);
        // 兩軌是同一支麥克風：一般平均，不會變兩倍。
        let stereo: Vec<f32> = [0.3f32, 0.3, -0.3, -0.3].repeat(50);
        let out = Mutex::new(Vec::new());
        push_mono(&stereo, 2, &out, &AtomicLevel::default());
        assert!((rms(&out.lock().unwrap()) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn resample_48k_to_16k_produces_expected_length() {
        // 1 秒 440Hz 正弦 @48k
        let src: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin())
            .collect();
        let out = resample_to_16k(&src, 48_000).unwrap();
        let expected = 16_000f64;
        let got = out.len() as f64;
        assert!(
            (got - expected).abs() / expected < 0.02,
            "expected ~16000 samples, got {got}"
        );
        // 能量沒有消失
        assert!(rms(&out) > 0.5);
    }

    #[test]
    fn resample_16k_is_identity() {
        let src = vec![0.1f32; 1600];
        let out = resample_to_16k(&src, 16_000).unwrap();
        assert_eq!(out, src);
    }

    #[test]
    fn explicit_stop_keeps_bounded_post_roll_but_disconnect_does_not() {
        let delay = post_roll_duration(true);
        assert!((180..=220).contains(&delay.as_millis()));
        assert_eq!(post_roll_duration(false), Duration::ZERO);
    }

    #[test]
    fn named_microphone_skips_same_named_output_only_device() {
        let names = [Some("USB Audio".to_string()), Some("USB Audio".to_string())];
        let flags = [
            ("USB Audio".to_string(), false),
            ("USB Audio".to_string(), true),
        ];
        assert_eq!(
            choose_input_device(&names, Some(&flags), "USB Audio"),
            Some(1)
        );
        // 只有輸出：寧可退回系統預設，也不開喇叭。
        let flags = [
            ("USB Audio".to_string(), false),
            ("USB Audio".to_string(), false),
        ];
        assert_eq!(choose_input_device(&names, Some(&flags), "USB Audio"), None);
        // 兩份清單對不上（剛好插拔）或讀不到 metadata：沿用第一個同名裝置。
        assert_eq!(
            choose_input_device(&names, Some(&flags[..1]), "USB Audio"),
            Some(0)
        );
        assert_eq!(choose_input_device(&names, None, "USB Audio"), Some(0));
        assert_eq!(choose_input_device(&names, None, "Other"), None);
    }
}
