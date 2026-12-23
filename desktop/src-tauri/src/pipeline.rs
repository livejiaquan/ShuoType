//! 單次聽寫 session 的編排（SPEC §3）。
//! 結構移植 prototype：熱鍵事件由單一 dispatcher 執行緒序列化餵狀態機
//! （keyDown/keyUp 亂序會卡死錄音——prototype 踩過的坑）；
//! 錄音、轉錄各自在背景執行緒；每個處理 session 有自己的取消旗標。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::audio::{self, CaptureHandle};
use crate::history::{self, NewEntry};
use crate::hotkey::{Ctl, HotkeyMsg};
use crate::inject::TextInjector;
use crate::overlay_client::OverlayClient;
use crate::polish;
use crate::settings::{PolishMode, Settings};
use crate::state_machine::{DictationStateMachine, SmAction, State};
use crate::stt::failover::{Attempt, ChainResult};
use crate::stt::provider::{ProviderId, VocabBias};
use crate::stt::registry::ModelSpec;
use crate::stt::SttEngine;
use crate::sync_util::LockRecover;
use crate::textproc;

/// 送進 initial_prompt 的候選詞上限。真正的天花板是 `build_initial_prompt`
/// 的 token 預算（Whisper 硬限 223 token）；這個數字只是避免無謂地掃過長的
/// 畫面文字，取得比預算略寬即可。
const PROMPT_TERM_LIMIT: usize = 48;

/// 只有雲端服務、且請求確實送出時才有收據；服務名稱與網域取自服務表。
fn stt_data_receipt(
    provider: ProviderId,
    sent: bool,
    duration_s: f64,
    keyterms: usize,
) -> serde_json::Value {
    let info = provider.info();
    let Some(host) = info.host.filter(|_| sent) else {
        return json!([]);
    };
    let mut fields = vec!["audio"];
    if keyterms > 0 {
        fields.push("keyterms");
    }
    json!([{"service":info.display_name, "host":host, "fields":fields,
        "audio_ms":(duration_s * 1000.0).round() as u64, "keyterms":keyterms}])
}

/// 新服務（Groq、Deepgram、OpenAI、Mistral）實際送出的個人詞彙數：
/// 該服務的字典開關關閉、或不吃詞彙時為 0，否則與請求共用同一條過濾／截斷路徑，
/// 依該次嘗試實際用的模型計算。ElevenLabs 另有含畫面詞彙的專屬清單，不經此函式。
pub(crate) fn personal_terms_sent(
    id: ProviderId,
    model: &str,
    settings: &Settings,
    terms: &[String],
) -> usize {
    // ElevenLabs（KeyTerms）的詞數另記在 keyterms（含畫面詞彙），不算在個人詞彙。
    if matches!(
        id.info().capabilities.vocab_bias,
        VocabBias::KeyTerms { .. }
    ) || !settings.stt_keyterms_for(id)
    {
        return 0;
    }
    crate::stt::adapter::cloud(id).map_or(0, |a| a.terms_sent(model, terms))
}

/// 每個確實送出音訊的雲端嘗試各記一筆收據；詞彙數記該服務實際送出的數量
/// （由 `terms_sent` 依服務回答，沒送或不吃詞彙的服務回 0）。
pub(crate) fn stt_receipts(
    attempts: &[Attempt],
    duration_s: f64,
    terms_sent: impl Fn(ProviderId, &str) -> usize,
) -> Vec<serde_json::Value> {
    attempts
        .iter()
        .filter(|a| a.sent)
        .flat_map(|a| {
            let serde_json::Value::Array(mut entries) =
                stt_data_receipt(a.id, true, duration_s, terms_sent(a.id, a.model))
            else {
                return Vec::new();
            };
            // 換手時每一家用的模型與語言不同；逐筆記下實際送出的值。
            for entry in entries.iter_mut().filter_map(|e| e.as_object_mut()) {
                entry.insert("model".into(), a.model.into());
                entry.insert(
                    "stt_language".into(),
                    crate::stt::request_language(a.id, a.model).into(),
                );
            }
            entries
        })
        .collect()
}

/// 辨識階段各種詞彙數（只記數量，不記詞彙內容）。
#[derive(Clone, Copy, Default)]
struct SttTermCounts {
    /// 送給 ElevenLabs 的 keyterms 數。
    keyterms: usize,
    /// keyterms 中來自畫面、而非個人字典的數量。
    screen_keyterms: usize,
    /// 本機 Whisper initial_prompt 的詞數（非 Whisper 為 0）。
    prompt_terms: usize,
    /// 本機上下文詞數。
    context_terms: usize,
    /// 實際產出文字的新服務（Groq、Deepgram、OpenAI、Mistral）送出的個人詞彙數。
    personal: usize,
}

/// ElevenLabs 每次嘗試送的詞表：畫面詞彙分享已停用，只送個人詞彙。
/// `cloud_terms` 為空表示開始時就沒開詞彙，維持不送。
fn elevenlabs_attempt_terms<'a>(
    cloud_terms: &'a [String],
    personal_terms: &'a [String],
) -> &'a [String] {
    if cloud_terms.is_empty() {
        cloud_terms
    } else {
        personal_terms
    }
}

/// 歷史紀錄的辨識模型與家族。雲端服務在第一次嘗試前就被取消時沒有 `used_model`，
/// 改記該服務目前選用的模型，避免雲端服務搭配本機模型代號。
fn stt_model_and_family(
    used: ProviderId,
    used_model: Option<&'static str>,
    settings: &Settings,
    local_id: &'static str,
    local_family: String,
) -> (&'static str, String) {
    if used.is_cloud() {
        let model = used_model.or_else(|| settings.stt_model(used).map(|m| m.id));
        if let Some(model) = model {
            return (model, used.info().display_name.to_string());
        }
    }
    (local_id, local_family)
}

/// 失敗或空白辨識後是否保留音訊供重試：沒被取消，且真的嘗試過雲端服務，
/// 或路線原本是雲端、只因服務暫停才改走本機（`diverted`）——暫停結束後可再送一次。
/// 翻譯／改寫（`voice_task`）不保留：重試只會把指令轉成文字，選取與目標語言已不在，
/// 任務做不完；卡片改請使用者再說一次。
fn should_retain_audio(
    attempts: &[Attempt],
    cancelled: bool,
    diverted: bool,
    voice_task: bool,
) -> bool {
    !cancelled && !voice_task && (!attempts.is_empty() || diverted)
}

/// 依「實際產出文字（或最後嘗試）」的服務產生歷史欄位；換手後不一定是第一家。
fn stt_history_fields(
    used: ProviderId,
    model: &str,
    family: &str,
    attempts: &[Attempt],
    no_verbatim: bool,
    counts: SttTermCounts,
) -> serde_json::Map<String, serde_json::Value> {
    let caps = &used.info().capabilities;
    let (prompt_term_count, context_term_count) = match caps.vocab_bias {
        VocabBias::KeyTerms { .. } => (counts.keyterms, counts.screen_keyterms),
        VocabBias::InitialPrompt => (counts.prompt_terms, counts.context_terms),
        // 新服務只送個人詞彙，沒有畫面詞彙。
        VocabBias::Prompt | VocabBias::KeywordList { .. } => (counts.personal, 0),
        VocabBias::None => (0, 0),
    };
    let stt_attempts: Vec<serde_json::Value> = attempts
        .iter()
        .map(|a| json!({"provider": a.id.as_str(), "model": a.model, "outcome": a.outcome, "ms": a.ms}))
        .collect();
    let fields = json!({
        "stt_model": model,
        "stt_family": family,
        "stt_provider": used.as_str(),
        "audio_destination": used.audio_destination(),
        "stt_language": crate::stt::request_language(used, model),
        "stt_no_verbatim": caps.native_filler_removal && no_verbatim,
        "prompt_term_count": prompt_term_count,
        "context_term_count": context_term_count,
        "stt_attempts": stt_attempts,
        // 換手或退本機：第一個嘗試的服務不是最後產出文字的那家。
        "stt_switched_from": attempts
            .first()
            .filter(|a| a.id != used)
            .map(|a| a.id.as_str()),
    });
    match fields {
        serde_json::Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

/// 換手重試前的等待；每 50 毫秒檢查一次取消，被取消回 false。
fn cancellable_sleep(wait: Duration, cancel: &AtomicBool) -> bool {
    let end = Instant::now() + wait;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= end {
            return true;
        }
        std::thread::sleep((end - now).min(Duration::from_millis(50)));
    }
}

pub enum Msg {
    Hotkey(HotkeyMsg),
    ForceStop(u64),
    CaptureFailed(u64),
    OverlayButton(crate::overlay_client::OverlayButton),
    RecordingTick(u64, Duration),
    /// 這段聽寫已貼上：可以問麥克風提示了（帶場次）。
    MicrophonePrompt(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceTaskKind {
    Rewrite,
    Translate,
}

/// 錄音中膠囊的模式標籤：翻譯「→ 英文」（依當次目標語言）、改寫「改寫」。聽寫不送。
fn voice_task_capsule_label(kind: VoiceTaskKind, target_language: &str) -> String {
    match kind {
        VoiceTaskKind::Rewrite => "改寫".into(),
        VoiceTaskKind::Translate => format!(
            "→ {}",
            crate::settings::target_language_name(target_language)
        ),
    }
}

/// 翻譯／改寫第二階段的膠囊階段字。
fn voice_task_stage(kind: VoiceTaskKind) -> &'static str {
    match kind {
        VoiceTaskKind::Rewrite => "改寫中…",
        VoiceTaskKind::Translate => "翻譯中…",
    }
}

/// 沿用 navigate-page 的設定入口；只含導頁資訊，不含聽寫文字。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTaskSettingsRequest {
    pub page: &'static str,
    pub focus_target: &'static str,
    pub notice: String,
}

fn authorize_voice_task_start(
    settings: &Settings,
    kind: VoiceTaskKind,
    open_settings: impl FnOnce(VoiceTaskSettingsRequest),
) -> bool {
    let rewrite = kind == VoiceTaskKind::Rewrite;
    if polish::task_cloud_ready(settings, rewrite) {
        return true;
    }
    let mut missing = Vec::new();
    // 設定頁開啟 AI 整理時一併同意傳送，對使用者來說是同一步。
    if settings.llm_provider() != "custom"
        || !settings.intent_consent_valid()
        || settings.llm_model().trim().is_empty()
        || polish::endpoint_origin(settings).is_none()
        || settings.local_only()
        || !settings.cloud_consent_valid()
    {
        missing.push("AI 整理");
    }
    if rewrite && !settings.rewrite_consent_valid() {
        missing.push("「用語音改寫選取的文字」");
    }
    // 包含不合法的服務網址等設定問題；仍導向同一個 AI 整理入口。
    if missing.is_empty() {
        missing.push("AI 整理");
    }
    let last = missing.pop().unwrap();
    let items = if missing.is_empty() {
        last.to_owned()
    } else {
        format!("{}與{last}", missing.join("、"))
    };
    open_settings(VoiceTaskSettingsRequest {
        page: "polish",
        focus_target: "ai",
        notice: format!(
            "{}需要先開啟{space}{items}。",
            if rewrite {
                "改寫選取文字"
            } else {
                "翻譯"
            },
            space = if items.starts_with("AI") { " " } else { "" }
        ),
    });
    false
}

struct VoiceTask {
    kind: VoiceTaskKind,
    selected: String,
    rewrite: Option<crate::inject::PreparedRewrite>,
    target_language: &'static str,
}

/// 改寫或翻譯快捷鍵（按下或放開）對應的語音任務；其他熱鍵事件不會進來。
fn voice_task_kind(hotkey: HotkeyMsg) -> VoiceTaskKind {
    if matches!(hotkey, HotkeyMsg::RewriteDown(_) | HotkeyMsg::RewriteUp(_)) {
        VoiceTaskKind::Rewrite
    } else {
        VoiceTaskKind::Translate
    }
}

/// 任務槽裡是不是這一場、同一種任務（不取走）。
fn voice_task_matches(
    slot: &Mutex<Option<(u64, VoiceTask)>>,
    session: u64,
    kind: VoiceTaskKind,
) -> bool {
    slot.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(id, task)| *id == session && task.kind == kind)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PendingResult {
    pub recovery_id: u64,
    pub raw: String,
    pub text: String,
    pub reason: &'static str,
    #[serde(skip)]
    pub delivery_id: Option<u64>,
}

impl PendingResult {
    pub fn new(raw: String, text: String, reason: &'static str, delivery_id: Option<u64>) -> Self {
        Self {
            recovery_id: history::next_delivery_id(),
            raw,
            text,
            reason,
            delivery_id,
        }
    }
}

pub fn discard_pending_result(queue: &Mutex<VecDeque<PendingResult>>, recovery_id: u64) -> bool {
    let mut queue = queue.lock().unwrap();
    if let Some(index) = queue
        .iter()
        .position(|result| result.recovery_id == recovery_id)
    {
        queue.remove(index);
        true
    } else {
        false
    }
}

/// 單次聽寫的即時 UI 事件。文字本身不放進 event；需要救援時由 UI
/// 透過既有的 `get_pending_result` 取回，避免把完整 transcript 複製到多條通道。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DictationEvent {
    pub session: u64,
    pub phase: &'static str,
    pub outcome: Option<&'static str>,
    pub recovery_available: bool,
}

pub type DeliveryNoticeSink = Arc<dyn Fn(&'static str) + Send + Sync>;
pub type VoiceTaskSettingsSink = Arc<dyn Fn(VoiceTaskSettingsRequest) + Send + Sync>;
/// 一般聽寫 Intent 整理貼上後通知前端；參數是整理有沒有改動文字。
pub type PolishedDeliverySink = Arc<dyn Fn(bool) + Send + Sync>;

pub type DictationEventSink = Arc<dyn Fn(DictationEvent) + Send + Sync>;

/// 成功貼上只累加成功次數，不得清掉較早尚未由使用者處理的救援文字。
fn record_success(successful_pastes: &AtomicU64) {
    successful_pastes.fetch_add(1, Ordering::SeqCst);
}

fn enqueue_pending_result(queue: &Mutex<VecDeque<PendingResult>>, result: PendingResult) {
    // 同時只留最新一則（「複製最後的轉錄」），卡片才不會堆疊；較舊的仍在歷史紀錄。
    let mut queue = queue.lock().unwrap();
    queue.clear();
    queue.push_front(result);
}

/// 膠囊提示卡片按下主要按鈕時要做的事。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardAction {
    /// 「複製最後的轉錄」：複製待取佇列裡這個 recovery id 的完整文字。
    CopyPending(u64),
    /// 辨識失敗：用記憶體裡的同一段音訊重送卡片上寫的服務（不改送別家）。
    RetryAudio { audio_id: u64, provider: String },
    /// 打開 ShuoType 設定的語音辨識頁（金鑰、額度），notice 是要顯示的原因；
    /// provider 是出問題的服務，只有它的問題解除時才收起卡片（不明時任一家修好都收）。
    OpenSpeechSettings {
        notice: String,
        provider: Option<ProviderId>,
    },
    /// 打開系統設定的麥克風權限。
    OpenMicrophonePrivacy,
    /// 「偵測到 X」：主要按鈕把它排到第一；× 或逾時記成已見過（放到「自動」之後，之後不再問）。
    NewMicrophone(String),
    /// 「偵測到更好的麥克風」：主要按鈕把它排到第一；× 不改排名。
    BetterMicrophone(String),
    /// 藍牙麥克風提醒：打開設定頁的麥克風區。
    OpenMicrophoneSettings,
    /// 指定的麥克風錄到靜音：主要按鈕讓下一次錄音改用這支（一次性，不改排名）。
    UseMicrophoneOnce(String),
    /// 只有 ×。
    Dismiss,
}

/// 聽寫結束後才問的麥克風提示（不在錄音中打擾）。膠囊上已有別的卡片（錯誤、複製）時
/// 不蓋掉，延到下次聽寫結束。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MicPrompts {
    new_microphone: Option<String>,
    better_microphone: Option<String>,
    bluetooth: bool,
}

impl MicPrompts {
    /// 一次只出一張：新麥克風 > 更好的麥克風 > 藍牙提醒。
    fn take_next(&mut self) -> Option<CardAction> {
        if let Some(name) = self.new_microphone.take() {
            return Some(CardAction::NewMicrophone(name));
        }
        if let Some(name) = self.better_microphone.take() {
            return Some(CardAction::BetterMicrophone(name));
        }
        std::mem::take(&mut self.bluetooth).then_some(CardAction::OpenMicrophoneSettings)
    }
}

/// 麥克風卡片的文案（標題、說明、按鈕）。
fn microphone_card_copy(action: &CardAction) -> Option<(String, String, &'static str)> {
    match action {
        CardAction::NewMicrophone(name) => Some((
            format!("偵測到 {name}"),
            "要改用這支麥克風聽寫嗎？之後可在設定調整順序。".into(),
            "改用",
        )),
        CardAction::BetterMicrophone(name) => Some((
            "偵測到更好的麥克風".into(),
            format!("{name} 收音比較清楚，要改用嗎？"),
            "改用",
        )),
        CardAction::OpenMicrophoneSettings => Some((
            "正在使用藍牙麥克風".into(),
            "藍牙麥克風可能較慢、辨識較差，也會讓耳機音質變差。".into(),
            "換麥克風",
        )),
        _ => None,
    }
}

/// 「下一次改用」的一次性麥克風覆寫，只在記憶體（App 重啟即消失）。開始錄音時取走；
/// 使用者在設定、選單列或卡片改排名時清掉。
#[derive(Debug, Default)]
pub struct MicOverride(Mutex<Option<String>>);

impl MicOverride {
    fn set(&self, name: String) {
        *self.0.lock().unwrap() = Some(name);
    }

    /// 取走（用完即清）。
    fn take(&self) -> Option<String> {
        self.0.lock().unwrap().take()
    }

    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

/// 這次錄音的麥克風選擇，供靜音時判斷要不要建議改用別支。
#[derive(Debug, Clone)]
struct MicSession {
    session: u64,
    resolution: crate::microphone_ranking::Resolution,
    /// 實際開到的裝置名稱。
    opened: Option<String>,
    /// 這次用的是「下一次改用」的覆寫：已經是建議過的替代，不再追問。
    overridden: bool,
}

/// 按鈕最多 24 字（`overlay_client::card`）；裝置名稱太長就截短加「…」。
fn use_microphone_button(name: &str) -> String {
    const PREFIX: &str = "下一次改用 ";
    let budget = 24 - PREFIX.chars().count();
    let name = if name.chars().count() > budget {
        let mut short: String = name.chars().take(budget - 1).collect();
        short.push('…');
        short
    } else {
        name.to_string()
    };
    format!("{PREFIX}{name}")
}

/// 靜音卡片要建議的替代裝置：這次是使用者指定的麥克風、不是覆寫、而且現在有別支可用。
fn silent_microphone_suggestion(
    record: Option<&MicSession>,
    session: u64,
    devices: &[crate::microphone_ranking::MicDevice],
    clamshell_closed: &mut dyn FnMut() -> bool,
) -> Option<(String, String)> {
    let record = record.filter(|record| record.session == session && !record.overridden)?;
    let used = record.resolution.device.clone()?;
    let alternative = crate::microphone_ranking::silent_alternative(
        &record.resolution,
        record.opened.as_deref(),
        devices,
        clamshell_closed,
    )?;
    Some((used, alternative.name.clone()))
}

/// 錄到靜音：使用者指定的麥克風沒收到聲音、而且有別支可用時出卡片建議下一次改用；
/// 回傳 false 表示不符合條件，照舊只顯示「沒有收到聲音」。
fn show_silent_microphone_card(core: &Core, session: u64) -> bool {
    let record = core.mic_session.lock().unwrap().clone();
    if record
        .as_ref()
        .is_none_or(|record| record.session != session)
    {
        return false;
    }
    let devices = crate::microphone_candidates::input_devices().unwrap_or_default();
    let Some((used, alternative)) = silent_microphone_suggestion(
        record.as_ref(),
        session,
        &devices,
        &mut crate::microphone_candidates::clamshell_closed,
    ) else {
        return false;
    };
    let title = format!("{used} 沒有收到聲音");
    let button = use_microphone_button(&alternative);
    show_card(
        core,
        CardAction::UseMicrophoneOnce(alternative),
        crate::overlay_client::Card {
            error: true,
            seconds: 20,
            icon: "mic.slash",
            title: &title,
            body: "發射器或麥克風可能沒開",
            button: Some(&button),
            lines: 2,
            ..Default::default()
        },
    );
    true
}

/// 聽寫已貼上之後：成功圖示播完再出麥克風卡片。只在仍是同一場次、閒置、
/// 而且膠囊上沒有別的卡片時才出；檢查與送出都在 sm 鎖內，新錄音插不進中間。
fn show_microphone_prompt_later(core: &Arc<Core>, session: u64) {
    if *core.mic_prompts.lock().unwrap() == MicPrompts::default() {
        return;
    }
    let core = core.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let sm = core.sm.lock_or_recover();
        if !idle_in_session(&sm, session) || core.card.lock().unwrap().is_some() {
            return;
        }
        let Some(action) = core.mic_prompts.lock().unwrap().take_next() else {
            return;
        };
        let Some((title, body, button)) = microphone_card_copy(&action) else {
            return;
        };
        let bluetooth = action == CardAction::OpenMicrophoneSettings;
        show_card(
            &core,
            action,
            crate::overlay_client::Card {
                error: false,
                seconds: 20,
                icon: if bluetooth { "headphones" } else { "mic" },
                title: &title,
                body: &body,
                button: Some(button),
                lines: 2,
                ..Default::default()
            },
        );
        drop(sm);
        if bluetooth {
            let now = unix_now();
            let _ = crate::settings::update_config_key(
                &crate::settings::config_path(),
                crate::microphone_ranking::BLUETOOTH_REMINDER_KEY,
                now.into(),
            );
        }
    });
}

use crate::hotkey::unix_now;

/// 仍是這一場、而且閒置（之後沒有開始新錄音）。卡片「重試」結束、快捷鍵結果與聽寫後的
/// 麥克風卡片都只在這時動膠囊，不蓋掉新錄音。
fn idle_in_session(sm: &DictationStateMachine, session: u64) -> bool {
    sm.state() == State::Idle && sm.session() == session
}

/// 卡片重試送任何膠囊指令（處理中、結果卡片）前的共同檢查：按下重試時的場次仍是目前
/// 場次且閒置（沒有開始新錄音），而且期間沒有清除歷史。檢查與送出都在 sm 鎖與清除世代鎖
/// 之內，熱鍵與「清除歷史」都插不進中間。回傳是否送出。
fn with_retry_capsule(
    sm: &Mutex<DictationStateMachine>,
    started_session: u64,
    history_generation: u64,
    send: impl FnOnce(),
) -> bool {
    let sm = sm.lock_or_recover();
    idle_in_session(&sm, started_session)
        && crate::stt::retry::with_current_history(history_generation, send).is_some()
}

/// 同一時間只有一張卡片；按鈕只認目前這張的 id，舊卡片晚到的點擊不動作。
fn take_card(slot: &Mutex<Option<(u64, CardAction)>>, id: u64) -> Option<CardAction> {
    take_session_slot(slot, id)
}

/// 目前這張若是 `fixed` 這家的「打開設定」卡片就取走並回傳 id；別家的卡片與其他卡片不動。
fn take_speech_settings_card(
    slot: &Mutex<Option<(u64, CardAction)>>,
    fixed: ProviderId,
) -> Option<u64> {
    take_slot_if(slot, |_, action| {
        matches!(action, CardAction::OpenSpeechSettings { provider, .. }
            if provider.is_none_or(|p| p == fixed))
    })
    .map(|(id, _)| id)
}

/// 清除歷史會一併清掉待取結果與重試音訊：膠囊上的「複製最後的轉錄」與「重試」卡片
/// 已沒有東西可做，取走並回傳 id（其他卡片不動）。
fn take_history_card(slot: &Mutex<Option<(u64, CardAction)>>) -> Option<u64> {
    take_slot_if(slot, |_, action| {
        matches!(
            action,
            CardAction::CopyPending(_) | CardAction::RetryAudio { .. }
        )
    })
    .map(|(id, _)| id)
}

/// 清除歷史後收起已失效的卡片，避免按「複製」顯示已複製卻什麼都沒複製。
pub fn clear_history_cards(core: &Core) {
    if let Some(id) = take_history_card(&core.card) {
        core.overlay.clear_card(Some(id));
    }
}

/// 歷史刪掉這筆交付後，待取佇列裡同一筆也拿掉；目前的「複製」卡片若指向被拿掉的那筆，
/// 取走並回傳卡片 id 讓呼叫端收起膠囊（不然按「複製」會複製已刪的文字）。
fn discard_pending_for_delivery(
    queue: &Mutex<VecDeque<PendingResult>>,
    card: &Mutex<Option<(u64, CardAction)>>,
    delivery_id: u64,
) -> Option<u64> {
    let removed: Vec<u64> = {
        let mut queue = queue.lock().unwrap();
        let removed = queue
            .iter()
            .filter(|result| result.delivery_id == Some(delivery_id))
            .map(|result| result.recovery_id)
            .collect();
        queue.retain(|result| result.delivery_id != Some(delivery_id));
        removed
    };
    take_slot_if(card, |_, action| {
        matches!(action, CardAction::CopyPending(recovery_id) if removed.contains(recovery_id))
    })
    .map(|(id, _)| id)
}

/// 使用者從歷史刪掉一筆交付：「貼上上一筆 ⌃⌘V」「換回原文 ⌃⌘Z」與待取的「複製」卡片
/// 都不再拿到這段文字。記憶體裡清掉後，⌃⌘V 會像重開 App 一樣改從歷史找最後一筆成功的。
pub fn forget_delivery(core: &Core, delivery_id: u64) {
    core.delivery.forget(delivery_id);
    if let Some(card_id) =
        discard_pending_for_delivery(&core.pending_results, &core.card, delivery_id)
    {
        core.overlay.clear_card(Some(card_id));
    }
}

/// 使用者到設定修好金鑰或連線後收起「辨識服務需要處理」，不用等 24 小時逾時。
pub fn clear_speech_settings_card(core: &Core, fixed: ProviderId) {
    if let Some(id) = take_speech_settings_card(&core.card, fixed) {
        core.overlay.clear_card(Some(id));
    }
}

/// 複製待取佇列裡的完整文字（卡片上只顯示截短的一行），成功才移出佇列（文字仍在歷史紀錄）。
fn copy_pending(
    queue: &Mutex<VecDeque<PendingResult>>,
    recovery_id: u64,
    copy: &dyn Fn(&str) -> anyhow::Result<()>,
) -> bool {
    let text = queue
        .lock()
        .unwrap()
        .iter()
        .find(|result| result.recovery_id == recovery_id)
        .map(|result| result.text.clone());
    let Some(text) = text else { return false };
    if copy(&text).is_err() {
        tracing::warn!("card: clipboard write failed");
        return false;
    }
    discard_pending_result(queue, recovery_id);
    true
}

fn show_card(core: &Core, action: CardAction, mut card: crate::overlay_client::Card<'_>) {
    let id = history::next_delivery_id();
    card.id = id;
    *core.card.lock().unwrap() = Some((id, action));
    core.overlay.card(&card);
}

/// 「複製最後的轉錄」卡片：引號內一行、「複製」→「已複製」，停 999 秒（等使用者處理，不自動消失）。
fn show_copy_card(core: &Core, result: &PendingResult) {
    let preview = format!(
        "“{}”",
        result.text.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    show_card(
        core,
        CardAction::CopyPending(result.recovery_id),
        crate::overlay_client::Card {
            error: false,
            seconds: 999,
            icon: "doc.on.clipboard",
            title: "複製最後的聽寫文字",
            body: &preview,
            button: Some("複製"),
            pressed: Some("已複製"),
            lines: 1,
            ..Default::default()
        },
    );
}

/// `failure` 是 `Attempt.outcome`（`kind_slug`）；回傳卡片標題與原因。
fn stt_failure_copy(failure: Option<&str>) -> (&'static str, &'static str) {
    match failure {
        Some("unreachable") => ("無法連接到網路", "請檢查網路連線。"),
        Some("timeout" | "transient" | "rate_limited") => ("不穩定的網路連線", "無法完成辨識。"),
        _ => ("發生錯誤", "無法完成辨識。"),
    }
}

/// 辨識失敗卡片：依失敗類型給標題（無法連接到網路／不穩定的網路連線／發生錯誤），
/// 音訊還在就附「重試」並寫明會再送到哪一家；金鑰或額度問題改附「打開設定」。
fn show_stt_failure_card(core: &Core, failure: Option<&str>, provider: Option<ProviderId>) {
    if matches!(failure, Some("auth" | "permission" | "quota_exhausted")) {
        let reason = crate::stt::last_error()
            .filter(|message| !message.is_empty())
            .unwrap_or_else(|| "辨識服務的金鑰或額度有問題，請到設定檢查。".into());
        show_card(
            core,
            CardAction::OpenSpeechSettings {
                notice: reason.clone(),
                provider,
            },
            crate::overlay_client::Card {
                error: true,
                seconds: 24 * 60 * 60,
                icon: "exclamationmark.circle",
                title: "辨識服務需要處理",
                body: &reason,
                button: Some("打開設定"),
                lines: 2,
                ..Default::default()
            },
        );
        return;
    }
    let (title, reason) = stt_failure_copy(failure);
    let audio = core
        .audio_recovery
        .status()
        .filter(|status| !status.running && status.seconds_left > 1);
    match audio {
        Some(audio) => {
            let route = core.route_now(&Settings::load());
            let body = if route.is_cloud() {
                format!(
                    "{reason}按「重試」會再送一次到 {}。",
                    route.info().display_name
                )
            } else {
                format!("{reason}按「重試」用本機重新辨識。")
            };
            show_card(
                core,
                CardAction::RetryAudio {
                    audio_id: audio.id,
                    provider: route.as_str().to_string(),
                },
                crate::overlay_client::Card {
                    error: true,
                    seconds: audio.seconds_left,
                    icon: "exclamationmark.circle",
                    title,
                    body: &body,
                    button: Some("重試"),
                    lines: 2,
                    ..Default::default()
                },
            );
        }
        None => {
            let body = format!("{reason}請再說一次。");
            show_card(
                core,
                CardAction::Dismiss,
                crate::overlay_client::Card {
                    error: true,
                    seconds: 10,
                    icon: "exclamationmark.circle",
                    title,
                    body: &body,
                    button: None,
                    lines: 2,
                    ..Default::default()
                },
            );
        }
    }
}

/// 麥克風卡片：沒權限時附「打開系統設定」；裝置不可用只說明原因。
fn show_microphone_card(core: &Core) {
    use crate::microphone_permission::MicrophonePermission as Permission;
    match crate::microphone_permission::status() {
        Permission::Denied | Permission::Restricted => show_card(
            core,
            CardAction::OpenMicrophonePrivacy,
            crate::overlay_client::Card {
                error: true,
                seconds: 9999,
                icon: "mic.slash",
                title: "需要麥克風權限",
                body: "ShuoType 需要麥克風權限才能運作。按「打開系統設定」重新開啟。",
                button: Some("打開系統設定"),
                lines: 2,
                ..Default::default()
            },
        ),
        _ => show_card(
            core,
            CardAction::Dismiss,
            crate::overlay_client::Card {
                error: true,
                seconds: 10,
                icon: "mic.slash",
                title: "麥克風不可用",
                body: "可能是其他 App 正在使用麥克風，或裝置已中斷。",
                button: None,
                lines: 2,
                ..Default::default()
            },
        ),
    }
}

/// 卡片按鈕：主要按鈕依卡片動作執行；× 或逾時只收起（複製卡片同時移出待取佇列）。
fn handle_card_button(core: &Arc<Core>, button: crate::overlay_client::OverlayButton) {
    use crate::overlay_client::OverlayButton;
    match button {
        OverlayButton::Action(id) => {
            let Some(action) = take_card(&core.card, id) else {
                return;
            };
            match action {
                CardAction::CopyPending(recovery_id) => {
                    if !copy_pending(&core.pending_results, recovery_id, &|text| {
                        crate::inject::copy_to_clipboard(text)
                    }) {
                        // 寫入失敗：保留卡片動作，讓使用者再按一次。
                        *core.card.lock().unwrap() = Some((id, action));
                    }
                }
                CardAction::RetryAudio { audio_id, provider } => {
                    // 在 dispatcher 上（按下的當下）記錄場次與清除世代；若到重試執行緒才取，
                    // 使用者緊接著開始的新錄音會被當成「重試的場次」。
                    let started_session = core.sm.lock_or_recover().session();
                    let generation = crate::stt::retry::history_generation();
                    let core = core.clone();
                    std::thread::spawn(move || {
                        with_retry_capsule(&core.sm, started_session, generation, || {
                            core.overlay.send("processing")
                        });
                        let result =
                            crate::retry_audio_recovery_blocking(&core, audio_id, &provider);
                        // 重試期間使用者開始了新錄音：結果只留在待取佇列（選單列與 ⌃⌘V 取得到），
                        // 不可動到新場次的膠囊（處理中、成功、卡片）。期間清除了歷史就不顯示
                        // 已刪文字的預覽。
                        let touched =
                            with_retry_capsule(&core.sm, started_session, generation, || {
                                match result {
                                    Ok(()) => {
                                        let front =
                                            core.pending_results.lock().unwrap().front().cloned();
                                        match front {
                                            Some(result) => show_copy_card(&core, &result),
                                            None => core.overlay.send("hide"),
                                        }
                                    }
                                    Err(failure) => show_stt_failure_card(
                                        &core,
                                        failure.outcome,
                                        ProviderId::parse(&provider),
                                    ),
                                }
                            });
                        if !touched {
                            tracing::info!(
                                "card retry finished after a new recording or history clear; capsule left alone"
                            );
                        }
                    });
                }
                CardAction::OpenSpeechSettings { notice, .. } => {
                    if let Some(sink) = core.voice_task_settings.lock().unwrap().as_ref() {
                        sink(VoiceTaskSettingsRequest {
                            page: "speech",
                            focus_target: "",
                            notice,
                        });
                    }
                }
                CardAction::OpenMicrophonePrivacy => {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .arg(crate::MICROPHONE_PRIVACY_URL)
                        .spawn();
                }
                CardAction::NewMicrophone(name) | CardAction::BetterMicrophone(name) => {
                    promote_microphone_in_background(core, name);
                }
                CardAction::OpenMicrophoneSettings => {
                    if let Some(sink) = core.voice_task_settings.lock().unwrap().as_ref() {
                        sink(VoiceTaskSettingsRequest {
                            page: "microphone",
                            focus_target: "microphone",
                            notice: String::new(),
                        });
                    }
                }
                CardAction::UseMicrophoneOnce(name) => {
                    let notice = format!("下一次改用 {name}");
                    core.mic_override.set(name);
                    // 按下時卡片已收起；只在閒置時短暫顯示確認，不蓋掉剛開始的新錄音。
                    let sm = core.sm.lock_or_recover();
                    if sm.state() == State::Idle {
                        core.overlay.notice(&notice);
                    }
                }
                CardAction::Dismiss => {}
            }
        }
        OverlayButton::Dismiss(id) => match take_card(&core.card, id) {
            Some(CardAction::CopyPending(recovery_id)) => {
                discard_pending_result(&core.pending_results, recovery_id);
            }
            // 這次不要：記成已見過，之後不再問。
            Some(CardAction::NewMicrophone(name)) => {
                let core = core.clone();
                std::thread::spawn(move || {
                    let _ = core.record_seen_microphones(|ranking| {
                        crate::microphone_ranking::mark_seen(ranking, &name)
                    });
                });
            }
            _ => {}
        },
        _ => {}
    }
}

/// 使用者選了這支麥克風（卡片「改用」、選單列）：排到第一。設定 I/O 不放在 dispatcher 上。
fn promote_microphone_in_background(core: &Arc<Core>, name: String) {
    let core = core.clone();
    std::thread::spawn(move || {
        if core
            .update_microphone_ranking(|ranking| crate::microphone_ranking::promote(ranking, &name))
            .is_err()
        {
            tracing::warn!("microphone ranking save failed");
        }
    });
}

fn codex_adoption_policy_is_current(metadata: &polish::PolishMetadata) -> Result<(), String> {
    let current = Settings::load();
    if current.llm_provider() != "codex"
        || current.polish_mode() != PolishMode::Correct
        || polish::blocked_reason(&current).is_some()
        || (metadata.codex_context_used
            && (!current.context_enabled()
                || !current.codex_share_context_terms()
                || !current.codex_context_consent_valid()))
    {
        Err("codex_policy_changed".into())
    } else {
        Ok(())
    }
}

/// Codex 結果在真正貼上前若因取消或焦點切換而要提早持久化，history／pending
/// 也屬於「採用」行為。必須與撤銷共用 policy gate；若已失效，只保存本機
/// deterministic base text，不能留下晚到的雲端改字。
/// 回傳是否真的保留了結果（清除歷史前開始的聽寫不寫回，回傳 false），
/// 呼叫端據此告訴 UI 是否還有可取回的文字。
#[allow(clippy::too_many_arguments)]
fn persist_pre_paste_result(
    pending_results: &Mutex<VecDeque<PendingResult>>,
    raw: &str,
    base_text: &str,
    candidate_text: &str,
    duration_s: f64,
    status: &'static str,
    timings: &serde_json::Value,
    metadata: &polish::PolishMetadata,
    pending_reason: Option<&'static str>,
    http_policy: Option<(&Settings, u64)>,
    history_generation: u64,
    history_path: &std::path::Path,
) -> bool {
    let mut timings = timings.clone();
    let id = timings["delivery_id"]
        .as_u64()
        .unwrap_or_else(history::next_delivery_id);
    timings["delivery_id"] = json!(id);
    let persist = |text: &str, polish_metadata: &polish::PolishMetadata| {
        // 清除歷史前開始的聽寫：歷史與待取結果都不寫回。
        crate::stt::retry::with_current_history(history_generation, || {
            let _ = history::append_entry(
                NewEntry {
                    raw,
                    text,
                    duration_s,
                    status,
                    timings: Some(timings.clone()),
                    polish: Some(polish_metadata.clone()),
                },
                history_path,
            );
            if let Some(reason) = pending_reason {
                enqueue_pending_result(
                    pending_results,
                    PendingResult::new(raw.to_string(), text.to_string(), reason, Some(id)),
                );
            }
        })
        .is_some()
    };

    if let Some(epoch) = metadata
        .codex_policy_epoch
        .or(http_policy.map(|(_, epoch)| epoch))
    {
        let adopted = crate::codex::with_policy_permit(epoch, || {
            if metadata.codex_policy_epoch.is_some() {
                codex_adoption_policy_is_current(metadata)?;
            } else if http_policy
                .is_none_or(|(initial, _)| !polish::policy_is_current(initial, &Settings::load()))
            {
                return Err("codex_policy_changed".into());
            }
            Ok(persist(candidate_text, metadata))
        });
        if let Ok(kept) = adopted {
            return kept;
        }

        let mut fallback_metadata = metadata.clone();
        let fallback_text = fall_back_to_base(base_text, &mut fallback_metadata);
        return persist(&fallback_text, &fallback_metadata);
    }

    persist(candidate_text, metadata)
}

/// 雲端整理結果在採用前被撤銷（同意或設定改變、Codex 取消）：改用本機 deterministic
/// base text，metadata 標成退回原文並清掉 Codex 欄位。回傳要貼上／保存的文字。
fn fall_back_to_base(base_text: &str, metadata: &mut polish::PolishMetadata) -> String {
    metadata.changed = false;
    metadata.outcome = polish::PolishOutcome::Fallback;
    metadata.fallback_reason = Some(if metadata.codex_policy_epoch.is_some() {
        polish::PolishFallbackReason::CodexCancelled
    } else {
        polish::PolishFallbackReason::CloudConsentRequired
    });
    metadata.codex_policy_epoch = None;
    metadata.codex_context_used = false;
    textproc::normalize_cjk_punct(&textproc::to_traditional(base_text))
}

/// 共享槽只交給建立它的 session。舊 processing thread 不可先 take 再比較，
/// 否則 Esc 後立刻開始的新 session 會被舊 thread 偷走 target/context。
/// 槽裡是不是這一場的東西（不取走）。
fn session_slot_matches<T>(slot: &Mutex<Option<(u64, T)>>, session: u64) -> bool {
    slot.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(captured_session, _)| *captured_session == session)
}

fn take_session_slot<T>(slot: &Mutex<Option<(u64, T)>>, session: u64) -> Option<T> {
    take_slot_if(slot, |captured_session, _| captured_session == session).map(|(_, value)| value)
}

/// 槽裡的東西符合條件就取走（連同 id）；判斷與取走在同一把鎖內。
fn take_slot_if<T>(
    slot: &Mutex<Option<(u64, T)>>,
    matches: impl FnOnce(u64, &T) -> bool,
) -> Option<(u64, T)> {
    let mut slot = slot.lock().unwrap();
    if slot.as_ref().is_some_and(|(id, value)| matches(*id, value)) {
        slot.take()
    } else {
        None
    }
}

fn recv_before<T>(rx: crossbeam_channel::Receiver<T>, deadline: Instant) -> Option<T> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        rx.try_recv().ok()
    } else {
        rx.recv_timeout(remaining).ok()
    }
}

fn context_wait_deadline(cloud: bool) -> Instant {
    Instant::now()
        + if cloud {
            Duration::ZERO
        } else {
            Duration::from_millis(250)
        }
}

fn force_stop_session(sm: &mut DictationStateMachine, session: u64) -> SmAction {
    if sm.session() == session {
        sm.force_stop()
    } else {
        SmAction::None
    }
}

/// Session/state gate prevents a queued tick from changing a later recording
/// or reintroducing a countdown after stop/cancel.
fn recording_tick(
    sm: &mut DictationStateMachine,
    session: u64,
    elapsed: Duration,
) -> (SmAction, Option<String>) {
    if sm.session() != session || !matches!(sm.state(), State::Hold | State::Handsfree) {
        return (SmAction::None, None);
    }
    if audio::recording_limit_reached(elapsed) {
        (sm.force_stop(), None)
    } else {
        (SmAction::None, audio::recording_countdown(elapsed))
    }
}

/// 麥克風排名、目前接上的裝置與「現在開始錄音會用哪一支」。
#[derive(Debug, Clone, serde::Serialize)]
pub struct MicrophoneSnapshot {
    pub ranking: Vec<String>,
    pub devices: Vec<crate::microphone_ranking::MicDevice>,
    pub resolution: crate::microphone_ranking::Resolution,
}

/// 寫入排名；`clear_override` 有值（使用者改的）就先清掉一次性覆寫。
fn change_microphone_ranking(
    path: &std::path::Path,
    clear_override: Option<&MicOverride>,
    change: impl FnOnce(Vec<String>) -> Vec<String>,
) -> anyhow::Result<Vec<String>> {
    if let Some(mic_override) = clear_override {
        mic_override.clear();
    }
    crate::microphone_ranking::update(path, change)
}

pub struct Core {
    pub sm: Mutex<DictationStateMachine>,
    pub engine: Mutex<Box<dyn SttEngine>>,
    /// UI 顯示與模型管理用的「使用中模型」（與 engine 分開，避免轉錄中卡 get_status）
    pub active_model: Mutex<&'static ModelSpec>,
    /// 將模型載入、設定寫回與 active_model 更新序列化；避免兩次切換互相覆蓋。
    model_switch_gate: Mutex<()>,
    /// 載入模型可能數秒；dispatcher 看到 true 時丟棄熱鍵事件，不能等載入後再
    /// 用舊 timestamp 開麥或誤判成免持。
    model_switching: AtomicBool,
    /// 錄音開始的背景預載正在載入本機模型（持有引擎鎖期間）。處理階段拿不到引擎鎖時
    /// 靠它分辨「還在載模型」與「引擎正被別處使用」，膠囊才顯示「載入本機模型…」。
    stt_loading: AtomicBool,
    pub overlay: OverlayClient,
    pub injector: Arc<dyn TextInjector>,
    pub delivery: crate::inject::DeliveryMemory,
    pub delivery_notice: Mutex<Option<DeliveryNoticeSink>>,
    pub voice_task_settings: Mutex<Option<VoiceTaskSettingsSink>>,
    /// 目前膠囊上的提示卡片（id 與主要按鈕的動作）；同時只有一張。
    pub card: Mutex<Option<(u64, CardAction)>>,
    pub polished_delivery: Mutex<Option<PolishedDeliverySink>>,
    /// 正式錄音前停止 onboarding mic test，避免同一 input device 同時開兩條 stream。
    stop_mic_test: Box<dyn Fn() + Send + Sync>,
    /// mic test 與正式錄音共用的 start lease；避免兩邊各自先看 Idle 再同時開 stream。
    pub(crate) audio_start_gate: Mutex<()>,
    /// 個人字典（設定 UI 可即時更新）
    pub dict: Mutex<Vec<(String, String)>>,
    /// 熱鍵服務可能在授權後重試重建，所以是 Mutex
    pub esc_ctl: Mutex<crossbeam_channel::Sender<Ctl>>,
    pub msg_tx: crossbeam_channel::Sender<Msg>,
    /// 麥克風排名（設定 `microphone_ranking`）；設定 UI、選單列、卡片即時更新。
    pub microphone_ranking: Mutex<Vec<String>>,
    /// 最近一次錄音實際用的裝置：自動規則同一順位有多支時優先選它。
    pub microphone_last_used: Mutex<Option<String>>,
    /// 聽寫結束後才問的麥克風提示。
    pub mic_prompts: Mutex<MicPrompts>,
    /// 靜音卡片「下一次改用」的一次性覆寫（只在記憶體）。
    pub mic_override: MicOverride,
    /// 最近一次錄音的麥克風選擇（靜音卡片用）。
    mic_session: Mutex<Option<MicSession>>,
    /// 本次 app 啟動後真正完成 paste 的次數；onboarding 只接受實際成功，
    /// 不讓單純按按鈕把首次設定標成完成。
    pub successful_pastes: AtomicU64,
    /// 一般聽寫已送出 Cmd+V、狀態已回到閒置，但還沒記住這次交付（剪貼簿還原、寫歷史中）
    /// 的筆數。這段期間「貼上上一筆」「換回原文」會拿到更早一筆，照舊請使用者稍後再試。
    delivery_in_flight: AtomicUsize,
    /// 首次設定練習框有焦點時，聽寫結果可貼進 ShuoType 自己（記憶體、會逾時）。
    pub practice_target: crate::practice_target::PracticeTarget,
    /// keyDown 時建立的 session-bound context；放開後不再重新抓別的 App。
    pub(crate) context_capture: Mutex<
        Option<(
            u64,
            crossbeam_channel::Receiver<Option<crate::context::ContextSnapshot>>,
        )>,
    >,
    /// keyDown 當下先用 NSWorkspace 固定 App id、開啟麥克風，再做有界指紋擷取。
    /// 與 context 文字分開：Context 仍綁定錄音當下的目標；真正貼上前會重新
    /// 取得目前焦點，讓使用者處理期間切到另一個輸入框時，結果仍能直接貼上。
    target_capture: Mutex<Option<(u64, Option<crate::context::PasteTarget>)>>,
    voice_task: Mutex<Option<(u64, VoiceTask)>>,
    /// 只存在記憶體，供設定頁稽核；永不寫入 history/config。
    pub last_context: Mutex<Option<crate::context::ContextSnapshot>>,
    /// History 關閉或落盤失敗時的救援文字；只存在本次程序記憶體。
    pub pending_results: Mutex<VecDeque<PendingResult>>,
    pub audio_recovery: Arc<crate::audio_recovery::AudioRecovery>,
    pub recordings: Arc<crate::recordings::Recordings>,
    /// 由 Tauri runtime 接上的即時聽寫 UI event sink；pipeline 本身不依賴 AppHandle。
    pub dictation_event_sink: DictationEventSink,

    capture: Mutex<Option<CaptureHandle>>,
    recording_flag: Arc<AtomicBool>,
    cancel: Mutex<Arc<AtomicBool>>,
    /// STT 最後使用時間——閒置看門狗據此卸載（精準度模型常駐可達數 GB，
    /// 是待機記憶體的大頭；SPEC §12 待機 <300MB）
    stt_last_used: Mutex<Instant>,
}

#[derive(Debug)]
pub enum ModelSwapError {
    Busy,
    Failed(anyhow::Error),
}

impl ModelSwapError {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
    }
}

impl std::fmt::Display for ModelSwapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => write!(f, "聽寫進行中，稍後再切換"),
            Self::Failed(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for ModelSwapError {}

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        engine: Box<dyn SttEngine>,
        active_model: &'static ModelSpec,
        overlay: OverlayClient,
        injector: Box<dyn TextInjector>,
        stop_mic_test: Box<dyn Fn() + Send + Sync>,
        esc_ctl: crossbeam_channel::Sender<Ctl>,
        msg_tx: crossbeam_channel::Sender<Msg>,
        microphone_ranking: Vec<String>,
        dictation_event_sink: DictationEventSink,
    ) -> Self {
        Self {
            sm: Mutex::new(DictationStateMachine::new()),
            engine: Mutex::new(engine),
            active_model: Mutex::new(active_model),
            model_switch_gate: Mutex::new(()),
            model_switching: AtomicBool::new(false),
            stt_loading: AtomicBool::new(false),
            overlay,
            injector: Arc::from(injector),
            delivery: crate::inject::DeliveryMemory::default(),
            delivery_notice: Mutex::new(None),
            voice_task_settings: Mutex::new(None),
            card: Mutex::new(None),
            polished_delivery: Mutex::new(None),
            stop_mic_test,
            audio_start_gate: Mutex::new(()),
            dict: Mutex::new(Settings::load().dictionary()),
            esc_ctl: Mutex::new(esc_ctl),
            msg_tx,
            microphone_ranking: Mutex::new(microphone_ranking),
            microphone_last_used: Mutex::new(None),
            mic_prompts: Mutex::new(MicPrompts::default()),
            mic_override: MicOverride::default(),
            mic_session: Mutex::new(None),
            successful_pastes: AtomicU64::new(0),
            delivery_in_flight: AtomicUsize::new(0),
            practice_target: Default::default(),
            context_capture: Mutex::new(None),
            target_capture: Mutex::new(None),
            voice_task: Mutex::new(None),
            last_context: Mutex::new(None),
            pending_results: Mutex::new(VecDeque::new()),
            audio_recovery: crate::audio_recovery::AudioRecovery::new(),
            recordings: crate::recordings::Recordings::new(),
            dictation_event_sink,
            capture: Mutex::new(None),
            recording_flag: Arc::new(AtomicBool::new(false)),
            cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
            stt_last_used: Mutex::new(Instant::now()),
        }
    }

    /// 現在開始錄音會用哪一支（只讀 CoreAudio metadata，不開裝置）。
    pub fn resolve_microphone(&self) -> MicrophoneSnapshot {
        self.resolve_microphone_from(crate::microphone_candidates::input_devices())
    }

    /// 同 `resolve_microphone`，另外帶回同一次列舉的 CoreAudio 對位清單，開麥時不必再列舉。
    fn resolve_microphone_with_flags(&self) -> (MicrophoneSnapshot, audio::InputFlags) {
        let (devices, flags) = crate::microphone_candidates::input_devices_and_flags();
        (
            self.resolve_microphone_from(devices),
            audio::InputFlags::Known(flags),
        )
    }

    fn resolve_microphone_from(
        &self,
        devices: Option<Vec<crate::microphone_ranking::MicDevice>>,
    ) -> MicrophoneSnapshot {
        let devices = devices.unwrap_or_default();
        let ranking = self.microphone_ranking.lock().unwrap().clone();
        let last_used = self.microphone_last_used.lock().unwrap().clone();
        let resolution = crate::microphone_ranking::resolve(
            &ranking,
            &devices,
            last_used.as_deref(),
            crate::microphone_candidates::clamshell_closed,
        );
        MicrophoneSnapshot {
            ranking,
            devices,
            resolution,
        }
    }

    /// 使用者改排名（設定頁、選單列、卡片「改用」）：寫入設定（在設定寫入鎖內讀改寫）後
    /// 更新記憶體與選單列，並清掉「下一次改用」的一次性覆寫——使用者已自己選了麥克風。
    pub fn update_microphone_ranking(
        &self,
        change: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> anyhow::Result<Vec<String>> {
        self.save_microphone_ranking(Some(&self.mic_override), change)
    }

    /// 自動把裝置記成「已見過」：不是使用者換麥克風，不動一次性覆寫。
    fn record_seen_microphones(
        &self,
        change: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> anyhow::Result<Vec<String>> {
        self.save_microphone_ranking(None, change)
    }

    fn save_microphone_ranking(
        &self,
        clear_override: Option<&MicOverride>,
        change: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> anyhow::Result<Vec<String>> {
        let next =
            change_microphone_ranking(&crate::settings::config_path(), clear_override, change)?;
        *self.microphone_ranking.lock().unwrap() = next.clone();
        self.publish_microphone_status();
        Ok(next)
    }

    /// 送最新的麥克風狀態給選單列的「麥克風」子選單。
    pub fn publish_microphone_status(&self) {
        let snapshot = self.resolve_microphone();
        let mut names: Vec<String> = Vec::new();
        for device in &snapshot.devices {
            if !names.contains(&device.name) {
                names.push(device.name.clone());
            }
        }
        self.overlay.microphone_status(
            snapshot.resolution.item.as_deref().unwrap_or(""),
            snapshot.resolution.device.as_deref(),
            &names,
        );
    }

    pub(crate) fn touch_stt(&self) {
        *self.stt_last_used.lock().unwrap() = Instant::now();
    }

    /// 模型檔刪除等外部操作用：切換交易進行中時回 None（review 發現：
    /// set_model 正在載入 B 時 delete_model(B) 只看 active_model 擋不住，
    /// 會刪掉正在 commit 的模型檔）。拿到 guard 期間切換也進不來。
    pub fn try_model_switch_gate(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.model_switch_gate.try_lock().ok()
    }

    /// 這次聽寫會不會先走本機辨識：看實際路線（雲端都暫停而退回本機也算），
    /// 不是使用者排的第一家。只看校驗快取，不在這裡算 hash。
    fn local_route_expected(&self) -> bool {
        let settings = Settings::load();
        local_route_expected(
            &settings,
            crate::stt::health::global(),
            chrono::Utc::now(),
            &|id| crate::stt::cloud_ready(&settings, id),
            self.local_stt_ready(),
        )
    }

    /// 目前選用的本機模型能不能當路線（只看校驗快取，不在這裡算 hash）。
    pub fn local_stt_ready(&self) -> bool {
        crate::stt::registry::ready_for_route(*self.active_model.lock().unwrap())
    }

    /// 現在開始聽寫會先用哪一家（雲端都暫停或未就緒時是本機）。
    pub fn route_now(&self, settings: &Settings) -> ProviderId {
        crate::stt::effective_route(settings, chrono::Utc::now(), self.local_stt_ready())
    }

    /// 確保 STT 引擎已載入（閒置卸載後的回載）。錄音一開始就在背景先跑，
    /// 載入時間被使用者說話的時間蓋掉。
    pub fn ensure_stt_loaded(&self) {
        if !self.local_route_expected() {
            return;
        }
        self.load_stt();
    }

    fn load_stt(&self) {
        let _ = load_stt_marked(&self.engine, &crate::SHUTTING_DOWN, &self.stt_loading)
            .map_err(|_| tracing::warn!("stt reload skipped or failed: [details omitted]"));
    }

    /// 依狀態機現況同步 Esc 的攔截（非 IDLE 才攔，對應 prototype 條件式攔截）
    fn sync_esc(&self) {
        // 讀狀態與送出在同一把 sm 鎖內：處理執行緒貼上後回到閒置時，dispatcher 可能正好
        // 開始下一段錄音；舊的「解除攔截」不能晚於新錄音的「攔截」送達。
        let sm = self.sm.lock_or_recover();
        let state = sm.state();
        let _ = self
            .esc_ctl
            .lock_or_recover()
            .send(if state == State::Idle {
                Ctl::DisarmEsc
            } else {
                Ctl::ArmEsc
            });
    }

    /// 原子切換 STT 模型：舊引擎先卸載以避免兩份大型 Metal 模型同時駐留，
    /// 但只有候選模型成功載入、設定也成功寫回後，才更新 active_model。
    /// 任一步失敗都嘗試把原引擎回載，讓失敗不會把下一次聽寫弄壞。
    pub fn swap_model<F>(&self, spec: &'static ModelSpec, commit: F) -> Result<(), ModelSwapError>
    where
        F: FnOnce() -> anyhow::Result<()>,
    {
        let _switch = self.model_switch_gate.lock().unwrap();
        let _switching = begin_model_switch(&self.sm, &self.model_switching)?;

        let mut engine = self.engine.lock().unwrap();
        if crate::SHUTTING_DOWN.load(Ordering::SeqCst) {
            return Err(ModelSwapError::Failed(anyhow::anyhow!("app shutting down")));
        }
        let candidate: Box<dyn SttEngine> =
            Box::new(crate::stt::transcribe::TranscribeEngine::new(
                spec,
                crate::stt::registry::model_path(spec),
            ));
        replace_engine_atomically(&mut engine, candidate, commit)
            .map_err(ModelSwapError::Failed)?;
        *self.active_model.lock().unwrap() = spec;
        self.touch_stt();
        Ok(())
    }
}

/// 錄音開始的本機預載與 `process_session` 用同一套路線規則（`stt::plan`）。
fn local_route_expected(
    settings: &Settings,
    health: &crate::stt::health::Health,
    now: chrono::DateTime<chrono::Utc>,
    ready: &dyn Fn(ProviderId) -> bool,
    local_ready: bool,
) -> bool {
    !crate::stt::effective_route_with(settings, health, now, ready, local_ready).is_cloud()
}

pub(crate) fn with_running_engine<T>(
    engine: &Mutex<Box<dyn SttEngine>>,
    shutting_down: &AtomicBool,
    action: impl FnOnce(&mut dyn SttEngine) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let mut engine = engine.lock().unwrap();
    anyhow::ensure!(!shutting_down.load(Ordering::SeqCst), "app shutting down");
    action(engine.as_mut())
}

/// 預載本機模型；真的要載入時，載入期間把 `loading` 設為 true。旗標在引擎鎖內清除，
/// 鎖一放開旗標就已是 false，不會把已載入誤報成載入中。
fn load_stt_marked(
    engine: &Mutex<Box<dyn SttEngine>>,
    shutting_down: &AtomicBool,
    loading: &AtomicBool,
) -> anyhow::Result<()> {
    with_running_engine(engine, shutting_down, |eng| {
        if !eng.is_loaded() {
            let _loading = ModelSwitchingGuard::new(loading);
            let t = Instant::now();
            eng.load()?;
            tracing::info!("stt engine reloaded in {:.1}s", t.elapsed().as_secs_f32());
        }
        Ok(())
    })
}

/// 處理階段判斷本機模型是否已載入（決定膠囊顯示「載入本機模型…」）。拿得到引擎鎖就照實看；
/// 拿不到時，背景預載正在載入才算未載入，其他情況（解碼、重試佔用）當作已載入、不誤報。
fn stt_loaded_for_stage(engine: &Mutex<Box<dyn SttEngine>>, loading: &AtomicBool) -> bool {
    match engine.try_lock() {
        Ok(eng) => eng.is_loaded(),
        Err(_) => !loading.load(Ordering::SeqCst),
    }
}

/// 本機辨識。等引擎鎖期間本次若已取消（Esc 後又錄下一段），拿到鎖後直接回取消，
/// 不載入也不辨識；不可中斷的載入返回後再檢查一次。解碼中途取消（或 App 結束）
/// 會中止解碼、放掉引擎鎖，下一段聽寫的預載與辨識、換模型、結束 App 不必等它跑完。
fn transcribe_locally(
    engine: &Mutex<Box<dyn SttEngine>>,
    shutting_down: &AtomicBool,
    cancel: &AtomicBool,
    req: &crate::stt::SttRequest<'_>,
) -> anyhow::Result<String> {
    with_running_engine(engine, shutting_down, |eng| {
        anyhow::ensure!(!cancel.load(Ordering::SeqCst), "已取消");
        if !eng.is_loaded() {
            eng.load()?;
        }
        anyhow::ensure!(!cancel.load(Ordering::SeqCst), "已取消");
        eng.transcribe_cancellable(req, cancel)
    })
}

struct ModelSwitchingGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> ModelSwitchingGuard<'a> {
    fn new(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::SeqCst);
        Self { flag }
    }
}

impl Drop for ModelSwitchingGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// state check 與 switching=true 必須在同一把 sm lock 內線性化。若先抬旗標再
/// 發現正在錄音，dispatcher 可能吞掉用來停止錄音的 Up／Esc。
fn begin_model_switch<'a>(
    sm: &Mutex<DictationStateMachine>,
    flag: &'a AtomicBool,
) -> Result<ModelSwitchingGuard<'a>, ModelSwapError> {
    let sm = sm.lock_or_recover();
    if sm.state() != State::Idle {
        return Err(ModelSwapError::Busy);
    }
    let guard = ModelSwitchingGuard::new(flag);
    drop(sm);
    Ok(guard)
}

/// 低記憶體安全的 engine replacement。候選模型失敗或 commit 失敗時，
/// `current` 仍是原引擎；若切換前已載入，就在回傳錯誤前嘗試回載。
fn replace_engine_atomically<F>(
    current: &mut Box<dyn SttEngine>,
    mut candidate: Box<dyn SttEngine>,
    commit: F,
) -> anyhow::Result<()>
where
    F: FnOnce() -> anyhow::Result<()>,
{
    let previous_was_loaded = current.is_loaded();
    current.unload();

    if let Err(candidate_error) = candidate.load() {
        return Err(restore_previous_engine(
            current,
            previous_was_loaded,
            candidate_error,
            "新模型載入失敗",
        ));
    }

    if let Err(commit_error) = commit() {
        drop(candidate);
        return Err(restore_previous_engine(
            current,
            previous_was_loaded,
            commit_error,
            "模型設定寫入失敗",
        ));
    }

    *current = candidate;
    Ok(())
}

/// 換模型失敗：切換前已載入就回載原引擎；錯誤訊息以 `stage`（哪一步失敗）開頭，
/// 並註明原模型是否保住。
fn restore_previous_engine(
    current: &mut Box<dyn SttEngine>,
    previous_was_loaded: bool,
    error: anyhow::Error,
    stage: &str,
) -> anyhow::Error {
    match previous_was_loaded.then(|| current.load()).transpose() {
        Ok(_) => error.context(format!("{stage}，已保留原模型")),
        Err(rollback_error) => {
            anyhow::anyhow!("{stage}：{error:#}；原模型回載也失敗：{rollback_error:#}")
        }
    }
}

/// STT 閒置卸載門檻（秒）。與 llm.rs 同款政策（閒置 5 分鐘）；
/// 驗證時可用環境變數縮短，不必等真的五分鐘。
fn stt_idle_secs() -> u64 {
    std::env::var("SHUOTYPE_STT_IDLE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300)
}

/// STT 閒置看門狗：每 10s 檢查，IDLE 且閒置超過門檻就卸載引擎。
/// 只在狀態機 IDLE 時動手；engine 用 try_lock，轉錄中直接跳過這一輪。
/// 回載由 start_recording 的背景預載與 process_session 的同步補載負責。
pub fn spawn_stt_idle_watcher(core: Arc<Core>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        if core.sm.lock_or_recover().state() != State::Idle {
            continue;
        }
        let idle = core.stt_last_used.lock().unwrap().elapsed();
        if idle.as_secs() < stt_idle_secs() {
            continue;
        }
        if let Ok(mut eng) = core.engine.try_lock() {
            if eng.is_loaded() {
                eng.unload();
                tracing::info!("stt engine unloaded after {}s idle", idle.as_secs());
            }
        }
    });
}

fn apply_hotkey_transition(
    sm: &Mutex<DictationStateMachine>,
    model_switching: &AtomicBool,
    message: HotkeyMsg,
) -> SmAction {
    let mut sm = sm.lock_or_recover();
    if model_switching.load(Ordering::SeqCst) {
        return SmAction::None;
    }
    match message {
        HotkeyMsg::Down(ts) => sm.hotkey_down(ts),
        HotkeyMsg::Up(ts) => sm.hotkey_up(ts),
        HotkeyMsg::Interrupt => sm.interrupt(),
        HotkeyMsg::Esc => sm.esc(),
        HotkeyMsg::PasteLast
        | HotkeyMsg::RevertRaw
        | HotkeyMsg::RewriteDown(_)
        | HotkeyMsg::RewriteUp(_)
        | HotkeyMsg::TranslateDown(_)
        | HotkeyMsg::TranslateUp(_) => SmAction::None,
    }
}

/// 免持膠囊按鈕只在免持錄音中有效：點擊從膠囊送來有延遲，
/// 若狀態已進入處理中，過期的「取消」絕不能被當成 Esc 取消處理。
fn overlay_button_transition(
    sm: &Mutex<DictationStateMachine>,
    model_switching: &AtomicBool,
    button: crate::overlay_client::OverlayButton,
) -> SmAction {
    let mut sm = sm.lock_or_recover();
    let (session, done) = match button {
        crate::overlay_client::OverlayButton::Cancel(session) => (session, false),
        crate::overlay_client::OverlayButton::Done(session) => (session, true),
        // 複製卡片的按鈕不影響錄音狀態，由 dispatcher 另外處理。
        _ => return SmAction::None,
    };
    if model_switching.load(Ordering::SeqCst)
        || sm.state() != State::Handsfree
        || sm.session() != session
    {
        return SmAction::None;
    }
    if done {
        sm.hotkey_down(crate::hotkey::now_ts())
    } else {
        sm.esc()
    }
}

/// dispatcher 主迴圈：在專屬執行緒上跑，直到 msg channel 關閉。
pub fn run_dispatcher(core: Arc<Core>, rx: crossbeam_channel::Receiver<Msg>) {
    for msg in rx {
        // 單一事件處理 panic 不可讓 dispatcher 執行緒結束（之後熱鍵會全部失效到重啟）。
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch_one(&core, msg)))
            .is_err()
        {
            tracing::error!("hotkey dispatcher event failed unexpectedly; continuing");
        }
    }
}

fn dispatch_one(core: &Arc<Core>, msg: Msg) {
    let core = core.clone();
    match msg {
        Msg::Hotkey(HotkeyMsg::Down(ts)) => {
            if core.sm.lock_or_recover().state() == State::Idle {
                *core.voice_task.lock_or_recover() = None;
            }
            let action =
                apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Down(ts));
            match action {
                SmAction::StartRecording => start_recording(&core),
                SmAction::ShowProcessingWait => core.overlay.processing_wait(),
                SmAction::StopAndProcess => start_processing(&core, ts),
                _ => {}
            }
            core.sync_esc();
        }
        Msg::Hotkey(HotkeyMsg::Up(ts)) => {
            let action =
                apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Up(ts));
            match action {
                SmAction::EnterHandsfree => {
                    core.overlay.send("handsfree");
                    tracing::info!("hands-free mode (press hotkey again to stop)");
                }
                SmAction::StopAndProcess => start_processing(&core, ts),
                _ => {}
            }
            core.sync_esc();
        }
        Msg::Hotkey(hotkey @ (HotkeyMsg::RewriteDown(ts) | HotkeyMsg::TranslateDown(ts))) => {
            let kind = voice_task_kind(hotkey);
            let state = core.sm.lock_or_recover().state();
            if state == State::Handsfree {
                let session = core.sm.lock_or_recover().session();
                if voice_task_matches(&core.voice_task, session, kind)
                    && apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Down(ts))
                        == SmAction::StopAndProcess
                {
                    start_processing(&core, ts);
                    core.sync_esc();
                }
                return;
            }
            if state != State::Idle {
                return;
            }
            let settings = Settings::load();
            if !authorize_voice_task_start(&settings, kind, |request| {
                if let Some(sink) = core.voice_task_settings.lock().unwrap().as_ref() {
                    sink(request);
                }
            }) {
                return;
            }
            let (selected, rewrite) = if kind == VoiceTaskKind::Rewrite {
                match crate::inject::prepare_rewrite() {
                    // 這個服務一次改寫不完的長度：錄音前就說，不讓使用者白講一次。
                    Ok((text, _))
                        if text.chars().count() > polish::rewrite_char_limit(&settings) =>
                    {
                        notify_delivery(&core, "選取文字太長，這個 AI 服務一次改寫不完");
                        return;
                    }
                    Ok((text, handle)) => (text, Some(handle)),
                    Err(true) => {
                        notify_delivery(&core, "選取文字超過 5,000 字");
                        return;
                    }
                    Err(false) => {
                        notify_delivery(&core, "請先選取要改寫的文字");
                        return;
                    }
                }
            } else {
                (String::new(), None)
            };
            let action =
                apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Down(ts));
            if action == SmAction::StartRecording {
                let session = core.sm.lock_or_recover().session();
                *core.voice_task.lock_or_recover() = Some((
                    session,
                    VoiceTask {
                        kind,
                        selected,
                        rewrite,
                        target_language: settings.target_language(),
                    },
                ));
                start_recording(&core);
                core.overlay
                    .mode(&voice_task_capsule_label(kind, settings.target_language()));
            }
            core.sync_esc();
        }
        Msg::Hotkey(hotkey @ (HotkeyMsg::RewriteUp(ts) | HotkeyMsg::TranslateUp(ts))) => {
            let kind = voice_task_kind(hotkey);
            let session = core.sm.lock_or_recover().session();
            if !voice_task_matches(&core.voice_task, session, kind) {
                return;
            }
            let action =
                apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Up(ts));
            match action {
                SmAction::EnterHandsfree => core.overlay.send("handsfree"),
                SmAction::StopAndProcess => start_processing(&core, ts),
                _ => {}
            }
            core.sync_esc();
        }
        Msg::Hotkey(HotkeyMsg::Interrupt) => {
            // Fn+Delete、Fn+方向鍵：按住期間按了別的鍵，不是要聽寫。
            let action =
                apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Interrupt);
            if action == SmAction::CancelRecording {
                *core.voice_task.lock_or_recover() = None;
                cancel_recording(&core);
                tracing::info!("recording discarded: another key pressed while holding");
            }
            core.sync_esc();
        }
        Msg::Hotkey(HotkeyMsg::Esc) => {
            crate::edit_learning::cancel();
            let action = apply_hotkey_transition(&core.sm, &core.model_switching, HotkeyMsg::Esc);
            match action {
                SmAction::CancelRecording => {
                    *core.voice_task.lock_or_recover() = None;
                    cancel_recording(&core);
                }
                SmAction::CancelProcessing => {
                    core.cancel.lock_or_recover().store(true, Ordering::SeqCst);
                    // Codex writer 另以 policy gate 保護 stdin；同步推進 generation，
                    // 避免 Esc 正好落在 session cancel check 與第一個 byte 之間。
                    crate::codex::cancel_active();
                    core.overlay.send("cancel");
                    tracing::info!("cancelled (processing result goes to history only)");
                }
                _ => {}
            }
            core.sync_esc();
        }
        Msg::Hotkey(HotkeyMsg::PasteLast | HotkeyMsg::RevertRaw)
        | Msg::OverlayButton(crate::overlay_client::OverlayButton::PasteLast) => {
            // 快捷鍵結果走膠囊（規則表 C／B 級），不叫出主視窗搶走目標 App 焦點；
            // 主視窗 toast 只在視窗可見時由前端顯示。
            // 一般聽寫貼上後雖已回到閒置，還沒記住這次交付前「上一筆」仍是更早那筆。
            let session = {
                let sm = core.sm.lock_or_recover();
                if sm.state() != State::Idle
                    || core.model_switching.load(Ordering::SeqCst)
                    || core.delivery_in_flight.load(Ordering::SeqCst) > 0
                {
                    drop(sm);
                    core.overlay.hint("聽寫結束後再試一次");
                    notify_delivery(&core, "聽寫結束後再試一次");
                    return;
                }
                sm.session()
            };
            let revert = matches!(msg, Msg::Hotkey(HotkeyMsg::RevertRaw));
            // 等剪貼簿、送 Cmd+V、驗證替換最多約一秒：交給專屬執行緒依序做，dispatcher
            // 不被佔住，期間按下聽寫鍵立刻開始錄音、不漏掉開頭。貼上仍由剪貼簿交易鎖排序。
            let worker = core.clone();
            run_delivery_shortcut(move || {
                let result = if revert {
                    worker.delivery.revert(worker.injector.clone())
                } else {
                    paste_last(&worker)
                };
                let message = match result {
                    Ok(message) => {
                        show_shortcut_result(&worker, session, |overlay| overlay.notice(message));
                        message
                    }
                    Err(_) => {
                        let message = "操作失敗，請到歷史紀錄複製文字";
                        show_shortcut_result(&worker, session, |overlay| {
                            overlay.error(Some(message))
                        });
                        message
                    }
                };
                notify_delivery(&worker, message);
            });
        }
        Msg::OverlayButton(
            button @ (crate::overlay_client::OverlayButton::Action(_)
            | crate::overlay_client::OverlayButton::Dismiss(_)),
        ) => handle_card_button(&core, button),
        // 選單列「麥克風」子選單：設定 I/O 不放在 dispatcher 上。
        Msg::OverlayButton(crate::overlay_client::OverlayButton::Microphone(item)) => {
            promote_microphone_in_background(&core, item);
        }
        Msg::MicrophonePrompt(session) => show_microphone_prompt_later(&core, session),
        Msg::OverlayButton(crate::overlay_client::OverlayButton::MicrophoneRefresh) => {
            let core = core.clone();
            std::thread::spawn(move || core.publish_microphone_status());
        }
        Msg::OverlayButton(button) => {
            match overlay_button_transition(&core.sm, &core.model_switching, button) {
                SmAction::CancelRecording => {
                    crate::edit_learning::cancel();
                    *core.voice_task.lock_or_recover() = None;
                    cancel_recording(&core);
                }
                SmAction::StopAndProcess => start_processing(&core, crate::hotkey::now_ts()),
                _ => {}
            }
            core.sync_esc();
        }
        Msg::RecordingTick(session, elapsed) => {
            let (action, countdown) =
                recording_tick(&mut core.sm.lock_or_recover(), session, elapsed);
            if action == SmAction::StopAndProcess {
                start_processing(&core, crate::hotkey::now_ts());
                core.sync_esc();
            } else if let Some(text) = countdown {
                core.overlay.countdown(&text);
            }
        }
        Msg::ForceStop(session) | Msg::CaptureFailed(session) => {
            let action = force_stop_session(&mut core.sm.lock_or_recover(), session);
            if action == SmAction::StopAndProcess {
                start_processing(&core, crate::hotkey::now_ts());
            }
            core.sync_esc();
        }
    }
}

/// ⌃⌘V／⌃⌘Z 的交付工作：單一執行緒依按鍵順序執行（與原本在 dispatcher 上的先後相同），
/// 單一工作 panic 不影響之後的快捷鍵。
fn run_delivery_shortcut(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static WORKER: std::sync::OnceLock<crossbeam_channel::Sender<Job>> = std::sync::OnceLock::new();
    let tx = WORKER.get_or_init(spawn_ordered_worker);
    if let Err(crossbeam_channel::SendError(job)) = tx.send(Box::new(job)) {
        // 執行緒建立失敗（極少見）：退回在呼叫端執行，快捷鍵仍可用。
        job();
    }
}

fn spawn_ordered_worker() -> crossbeam_channel::Sender<Box<dyn FnOnce() + Send>> {
    let (tx, rx) = crossbeam_channel::unbounded::<Box<dyn FnOnce() + Send>>();
    let spawned = std::thread::Builder::new()
        .name("delivery-shortcuts".into())
        .spawn(move || {
            for job in rx {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    tracing::error!("delivery shortcut failed unexpectedly; continuing");
                }
            }
        });
    if spawned.is_err() {
        tracing::error!("could not start delivery shortcut worker");
    }
    tx
}

/// 快捷鍵結果的膠囊提示：交付期間使用者可能已開始下一段聽寫，膠囊正顯示錄音中，
/// 這時不蓋掉它（主視窗 toast 照送）。核對與送出在同一把 sm 鎖內。
fn show_shortcut_result(
    core: &Core,
    session: u64,
    show: impl FnOnce(&crate::overlay_client::OverlayClient),
) {
    let sm = core.sm.lock_or_recover();
    if idle_in_session(&sm, session) {
        show(&core.overlay);
    }
}

/// 主視窗 toast（前端只在視窗可見時顯示），不叫出主視窗、不搶目標 App 焦點。
/// 快捷鍵結果與改寫／翻譯的短提示都走這裡；膠囊文字另外送（改寫／翻譯由
/// `DictationFeedback::finish` 依規則表送）。
fn notify_delivery(core: &Core, message: &'static str) {
    if let Some(sink) = core.delivery_notice.lock().unwrap().as_ref() {
        sink(message);
    }
}

fn replay_text(
    pending: Option<PendingResult>,
    previous: Option<crate::inject::DeliveredText>,
) -> Option<crate::inject::DeliveredText> {
    pending
        .map(|pending| crate::inject::DeliveredText {
            raw: pending.raw,
            text: pending.text,
            id: pending.delivery_id.unwrap_or(0),
        })
        .or(previous)
        .filter(|result| !result.text.is_empty())
}

fn paste_last(core: &Arc<Core>) -> anyhow::Result<&'static str> {
    let pending = core.pending_results.lock().unwrap().front().cloned();
    let pending_id = pending.as_ref().map(|result| result.recovery_id);
    let previous = match core.delivery.last_result() {
        Some(previous) => Some(previous),
        None if pending.is_none() => history::last_successful(&history::history_path())?,
        None => None,
    };
    let Some(crate::inject::DeliveredText { raw, text, id }) = replay_text(pending, previous)
    else {
        return Ok("目前沒有可貼上的結果");
    };
    crate::edit_learning::finish_previous();
    // 不擷取螢幕 Context；AX 欄位僅供本次交付的記憶體 anchor。
    let prepared = (raw != text)
        .then(crate::inject::prepare_delivery)
        .flatten();
    let outcome = core.injector.inject(&text, &|paste| {
        anyhow::ensure!(
            paste_destination_available(crate::context::current_app_id().as_deref()),
            "paste destination unavailable"
        );
        paste()
    })?;
    crate::inject::remember_delivery(
        &core.delivery,
        prepared,
        crate::inject::DeliveredText { raw, text, id },
    );
    record_success(&core.successful_pastes);
    if let Some(id) = pending_id {
        // 用 ⌃⌘V 貼出待取結果就算處理完：收起膠囊卡片（已處理就不再提示）。
        discard_pending_result(&core.pending_results, id);
        let mut card = core.card.lock().unwrap();
        if let Some((card_id, CardAction::CopyPending(recovery_id))) = card.as_ref() {
            if *recovery_id == id {
                core.overlay.clear_card(Some(*card_id));
                *card = None;
            }
        }
    }
    Ok(match outcome {
        crate::inject::PasteOutcome::Clean => "已貼上上一筆",
        crate::inject::PasteOutcome::ClipboardNotRestored => "已貼上上一筆；剪貼簿未能還原",
    })
}

fn with_recording_esc<T>(
    ctl: &Mutex<crossbeam_channel::Sender<Ctl>>,
    start: impl FnOnce() -> T,
) -> T {
    let _ = ctl.lock().unwrap().send(Ctl::ArmEsc);
    start()
}

fn start_recording(core: &Arc<Core>) {
    with_recording_esc(&core.esc_ctl, || start_recording_armed(core));
}

fn start_recording_armed(core: &Arc<Core>) {
    // 開始新錄音就收起提示卡片與「複製最後的轉錄」；文字仍在歷史紀錄。
    core.pending_results.lock().unwrap().clear();
    *core.card.lock().unwrap() = None;
    core.audio_recovery.clear();
    crate::stt::set_last_error(None);
    let audio_gate = core.audio_start_gate.lock().unwrap();
    // 在 audio gate 內取消：歷史重試在同一把鎖內開始並登記，不會有剛開始、
    // 還沒登記的重試漏掉取消。只取 retry 小鎖，不等上一段錄音寫檔。
    core.recordings.cancel_retry();
    (core.stop_mic_test)();
    let session = core.sm.lock_or_recover().session();
    // 依排名決定這次用哪一支（只讀 CoreAudio metadata；錄音中接上新的麥克風下次才換）。
    let (mut microphone, input_flags) = core.resolve_microphone_with_flags();
    // 靜音卡片「下一次改用」：只這一次，取走就清掉（裝置已不在就照排名）。
    let mic_override = core.mic_override.take();
    let (resolution, overridden) = crate::microphone_ranking::with_override(
        std::mem::take(&mut microphone.resolution),
        &microphone.devices,
        mic_override.as_deref(),
    );
    microphone.resolution = resolution;
    *core.mic_session.lock().unwrap() = None;
    let device = microphone.resolution.device.clone();
    // 麥克風裝置初始化與最小 AX target seed 並行。AX 最壞約 50ms，不能讓它
    // 排在開麥前切掉按下即說的第一個音節；seed 仍在 keyDown dispatcher 尚未
    // 處理下一事件時固定，可辨識同一 App 內的欄位切換。
    let mic_requested_at = Instant::now();
    let (capture_tx, capture_rx) = crossbeam_channel::bounded(1);
    let error_tx = core.msg_tx.clone();
    std::thread::spawn(move || {
        let _ = capture_tx.send(audio::start_capture_with_error(
            device,
            input_flags,
            move || {
                let _ = error_tx.send(Msg::CaptureFailed(session));
            },
        ));
    });
    let target_seed = crate::context::begin_paste_target_capture();
    let capture_result = capture_rx
        .recv_timeout(Duration::from_secs(4))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("audio thread did not start in time")));
    drop(audio_gate);
    // 停掉上一筆的修正學習放在開麥之後：它的背景執行緒可能正拿著 POLICY 鎖讀目標欄位
    // （AX）或重寫歷史檔，排在開麥前會延後收音、切掉按下即說的第一個字。開麥成功或
    // 失敗都會走到這裡，且仍在 dispatcher 上同步執行，下一次貼上一定排在它之後。
    crate::edit_learning::finish_previous();
    match capture_result {
        Ok(handle) => {
            crate::recording_feedback::start();
            tracing::info!(
                "microphone stream ready in {}ms",
                mic_requested_at.elapsed().as_millis()
            );
            core.recording_flag.store(true, Ordering::SeqCst);
            // 說話的這段時間先把辨識服務的連線建好（不帶金鑰與內容），放開後的請求直接沿用。
            // 讀設定與查金鑰都在背景執行緒，不佔熱鍵執行緒。
            let warm_token = crate::stt::warm::begin();
            let warm_core = core.clone();
            std::thread::spawn(move || {
                crate::stt::warm::keep_warm(
                    warm_token,
                    warm_targets(&warm_core, crate::stt::warm::When::Recording),
                );
            });
            let level = handle.level_handle();
            let started = Instant::now() - handle.elapsed();
            let flag = core.recording_flag.clone();
            let overlay_core = core.clone();
            // The clock never does socket I/O: a stalled overlay must not delay
            // the 9-minute stop. Dispatcher rechecks both session and state.
            let clock_core = core.clone();
            std::thread::spawn(move || loop {
                let current = {
                    let sm = clock_core.sm.lock_or_recover();
                    sm.session() == session
                        && matches!(sm.state(), State::Hold | State::Handsfree)
                        && clock_core.recording_flag.load(Ordering::SeqCst)
                };
                if !current {
                    break;
                }
                let elapsed = started.elapsed();
                if clock_core
                    .msg_tx
                    .send(Msg::RecordingTick(session, elapsed))
                    .is_err()
                    || audio::recording_limit_reached(elapsed)
                {
                    break;
                }
                let next = Duration::from_secs(elapsed.as_secs() + 1);
                std::thread::sleep(next.saturating_sub(started.elapsed()));
            });
            // level poller（音量更新獨立於錄音計時）
            std::thread::spawn(move || {
                while flag.load(Ordering::SeqCst) {
                    // overlay socket 可能阻塞/重連（500ms timeout）——絕不能在
                    // sm 鎖內做 I/O，否則熱鍵 Up/Esc/ForceStop 全排在後面
                    // （review 發現）。鎖內只判定，送資料在鎖外。
                    let current = {
                        let sm = overlay_core.sm.lock_or_recover();
                        sm.session() == session && flag.load(Ordering::SeqCst)
                    };
                    if !current {
                        break;
                    }
                    overlay_core
                        .overlay
                        .send(&format!("level {:.4}", level.get()));
                    std::thread::sleep(Duration::from_millis(30));
                }
            });
            core.overlay.send(&format!("recording {session}"));
            let hint_core = core.clone();
            handle.suggest_better_microphone(move |name| {
                hint_core
                    .overlay
                    .microphone_hint(session, &crate::microphone_hint::hint_text(&name));
                // 錄音中只顯示文字；「改用」等聽寫結束後用卡片問。
                hint_core.mic_prompts.lock().unwrap().better_microphone = Some(name);
            });
            let opened = handle.device_name().map(str::to_string);
            *core.mic_session.lock().unwrap() = Some(MicSession {
                session,
                resolution: microphone.resolution.clone(),
                opened: opened.clone(),
                overridden,
            });
            let mic_core = core.clone();
            std::thread::spawn(move || after_microphone_opened(&mic_core, microphone, opened));
            *core.capture.lock().unwrap() = Some(handle);
            // 麥克風已開始收音後才做 bounded AX fingerprint；既不漏掉開頭語音，
            // 也把 target 固定在 dispatcher 尚未處理下一個熱鍵事件的時間點。
            let target = target_seed.and_then(crate::context::finish_paste_target_capture);
            *core.target_capture.lock().unwrap() = Some((session, target.clone()));
            // 設定讀檔也放在 audio start 之後，檔案系統壓力不可拖慢開麥。
            let context_enabled = Settings::load().context_enabled()
                && core
                    .voice_task
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_none_or(|(id, _)| *id != session);
            let context_tx = if context_enabled {
                let (tx, rx) = crossbeam_channel::bounded(1);
                *core.context_capture.lock().unwrap() = Some((session, rx));
                Some(tx)
            } else {
                *core.context_capture.lock().unwrap() = None;
                *core.last_context.lock().unwrap() = None;
                None
            };
            // Context 針對同一個完整 fingerprint 擷取；同 App 切視窗／欄位時
            // 會 fail closed，而且 worker 自身有約 250ms 的總預算。
            std::thread::spawn(move || {
                if let Some(tx) = context_tx {
                    let snapshot = target
                        .as_ref()
                        .and_then(crate::context::capture_snapshot_for_target);
                    let _ = tx.send(snapshot);
                }
            });
            // 閒置卸載後的回載：邊錄邊載，載入時間被說話時間蓋掉
            core.touch_stt();
            let preload = core.clone();
            std::thread::spawn(move || {
                // 依實際路線判斷：雲端都暫停時這次會改走本機，也要邊錄邊載。
                if !preload.local_route_expected() {
                    return;
                }
                if crate::hardware::low_memory_mode() {
                    crate::llm::unload_blocking();
                    tracing::info!("low-memory handoff: unloaded builtin LLM before STT preload");
                }
                preload.load_stt();
            });
            tracing::info!("recording... (release to paste, esc to cancel)");
        }
        Err(_e) => {
            tracing::error!("audio input failed: [details omitted]");
            let _ = take_session_slot(&core.voice_task, session);
            show_microphone_card(core);
            append_mic_unavailable_entry();
            // 錄不了音：把狀態機拉回 IDLE（沿用 esc 語意）
            let _ = core.sm.lock_or_recover().esc();
            emit_dictation_event(core, session, "finished", Some("mic_unavailable"), false);
        }
    }
}

/// 麥克風打不開或收音失敗：歷史留一筆空白的 `mic_unavailable`。
fn append_mic_unavailable_entry() {
    let _ = history::append_entry(
        NewEntry {
            raw: "",
            text: "",
            duration_s: 0.0,
            status: "mic_unavailable",
            timings: None,
            polish: None,
        },
        &history::history_path(),
    );
}

/// 開麥之後（不拖慢開麥）：記下實際用的裝置、把沒見過的裝置記進排名或排進待問、
/// 藍牙麥克風每天提醒一次；最後更新選單列。
fn after_microphone_opened(core: &Core, microphone: MicrophoneSnapshot, opened: Option<String>) {
    use crate::microphone_ranking as ranking;
    if let Some(name) = &opened {
        *core.microphone_last_used.lock().unwrap() = Some(name.clone());
    }
    let found = ranking::discover(&microphone.ranking, &microphone.devices, opened.as_deref());
    if !found.seen.is_empty() {
        let seen = found.seen.clone();
        if core
            .record_seen_microphones(|mut list| {
                for name in &seen {
                    list = ranking::mark_seen(list, name);
                }
                list
            })
            .is_err()
        {
            tracing::warn!("microphone ranking save failed");
        }
    } else {
        core.publish_microphone_status();
    }
    let bluetooth = opened
        .as_deref()
        .and_then(|name| ranking::unambiguous(&microphone.devices, name))
        .is_some_and(|device| device.kind.is_bluetooth());
    let reminder_due = bluetooth
        && ranking::bluetooth_reminder_due(
            unix_now(),
            Settings::load()
                .raw
                .get(ranking::BLUETOOTH_REMINDER_KEY)
                .and_then(serde_json::Value::as_u64),
        );
    let mut prompts = core.mic_prompts.lock().unwrap();
    if let Some(name) = found.ask {
        prompts.new_microphone = Some(name);
    }
    prompts.bluetooth = reminder_due;
}

/// 在 dispatcher thread 同步把本次 handle 從共享槽取走，避免 Esc 後快速開始
/// 下一段時，舊 processing/cancel thread 誤拿新 session 的麥克風。
/// 這次聽寫會送資料過去的服務（第一家辨識服務、整理端點）裡，該在 `when` 預先連線的。
/// 換手才會用到的後幾家不預先連。
fn warm_targets(core: &Core, when: crate::stt::warm::When) -> Vec<crate::stt::warm::Target> {
    let settings = Settings::load();
    let plan = crate::stt::plan(&settings, chrono::Utc::now(), core.local_stt_ready());
    plan.chain
        .first()
        .and_then(|first| crate::stt::warm::stt_target(first.id))
        .into_iter()
        .chain(polish::warm_target(&settings))
        .filter(|target| target.when == when)
        .collect()
}

fn detach_capture(core: &Arc<Core>, end_cue: bool) -> Option<CaptureHandle> {
    core.recording_flag.store(false, Ordering::SeqCst);
    crate::stt::warm::end();
    let handle = core.capture.lock().unwrap().take();
    if let Some(handle) = &handle {
        handle.cancel_comparison();
    }
    crate::recording_feedback::stop(
        end_cue && handle.as_ref().is_some_and(|handle| !handle.has_failed()),
    );
    handle
}

struct CollectedAudio {
    samples: Vec<f32>,
    /// 正規化前的實際輸入電平；可用來判斷麥克風太小聲，不能用 peak-normalized
    /// samples 回推。
    input_rms: f32,
    clipped_ratio: f32,
}

/// Preserve the actual failure category for recovery UI (not a generic error).
fn collect_audio(
    core: &Arc<Core>,
    handle: Option<CaptureHandle>,
    cancelled: bool,
    cancel: Option<&AtomicBool>,
) -> Result<CollectedAudio, &'static str> {
    let handle = handle.ok_or("mic_unavailable")?;
    let stop_immediately = cancelled || cancel.is_some_and(|flag| flag.load(Ordering::SeqCst));
    let samples = match if stop_immediately {
        handle.stop_immediately()
    } else {
        handle.stop()
    } {
        Ok(s) => s,
        Err(_e) => {
            tracing::error!("audio capture failed: [details omitted]");
            let was_cancelled = cancelled || cancel.is_some_and(|flag| flag.load(Ordering::SeqCst));
            if !was_cancelled {
                append_mic_unavailable_entry();
            }
            return Err(if was_cancelled {
                "cancelled"
            } else {
                "mic_unavailable"
            });
        }
    };
    if let Err(guard) = audio::validate(&samples, audio::TARGET_RATE) {
        let dur = samples.len() as f64 / audio::TARGET_RATE as f64;
        let was_cancelled = cancelled || cancel.is_some_and(|flag| flag.load(Ordering::SeqCst));
        let status = if was_cancelled {
            "cancelled"
        } else {
            match guard {
                audio::AudioGuard::TooShort => "too_short",
                audio::AudioGuard::Silent => "silent",
            }
        };
        let mut recording_save_failed = false;
        let recording_id = if !was_cancelled {
            core.recordings
                .save(
                    &samples,
                    Settings::load().stt_route().as_str(),
                    cancel.unwrap_or(&AtomicBool::new(false)),
                )
                .unwrap_or_else(|_| {
                    recording_save_failed = true;
                    tracing::warn!("recording retention failed; transcription remains available");
                    None
                })
        } else {
            None
        };
        if let Some(id) = &recording_id {
            let _ = core.recordings.set_status(id, status);
        }
        let _ = history::append_entry(
            NewEntry {
                raw: "",
                text: "",
                duration_s: dur,
                status,
                timings: Some(
                    json!({"recording_id": recording_id, "recording_save_failed": recording_save_failed}),
                ),
                polish: None,
            },
            &history::history_path(),
        );
        return Err(status);
    }
    let input_rms = audio::rms(&samples);
    let clipped_ratio =
        samples.iter().filter(|sample| sample.abs() >= 0.99).count() as f32 / samples.len() as f32;
    Ok(CollectedAudio {
        samples: audio::normalize(samples),
        input_rms,
        clipped_ratio,
    })
}

fn start_processing(core: &Arc<Core>, event_ts: f64) {
    // hotkey release 進入 processing 的線性化點。此時計時可涵蓋 post-roll、
    // Context 收尾、STT、整理、焦點重驗與實際貼上，而不是只量模型函式。
    let dispatch_delay = (crate::hotkey::now_ts() - event_ts).clamp(0.0, 60.0);
    let release_started = Instant::now() - Duration::from_secs_f64(dispatch_delay);
    // 每個 session 配發自己的取消旗標（prototype：不洗掉上一段還沒檢查到的取消）
    let cancel = Arc::new(AtomicBool::new(false));
    *core.cancel.lock_or_recover() = cancel.clone();
    let session = core.sm.lock_or_recover().session();
    emit_dictation_event(core, session, "processing", None, false);
    // Visible feedback must precede post-roll and capture-thread teardown.
    send_overlay_for_session(core, session, &cancel, "processing");
    let stop_to_processing_ms = release_started.elapsed().as_millis() as u64;
    let capture = detach_capture(core, true);
    let core = core.clone();

    // 撐不住閒置的辨識服務與整理端點在放開的同時連線，和收尾音、編碼同時進行。
    let warm_core = core.clone();
    std::thread::spawn(move || {
        crate::stt::warm::connect_once(warm_targets(&warm_core, crate::stt::warm::When::Release));
    });

    std::thread::spawn(move || {
        // A provider panic must not leave the hotkey state stuck in Processing.
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            process_session(
                &core,
                session,
                &cancel,
                capture,
                release_started,
                stop_to_processing_ms,
            );
        }))
        .is_err()
        {
            tracing::error!("dictation worker failed unexpectedly; resetting session state");
        }
        core.sm.lock_or_recover().processing_finished(session);
        let _ = take_session_slot(&core.voice_task, session);
        core.sync_esc();
    });
}

/// 貼上跟隨 Cmd+V 當下的前景 App。這裡刻意不要求 AX 視窗／欄位 metadata：
/// WebView、Electron 與部分原生輸入框常不提供可區分的 identifier/title，若把
/// 完整焦點指紋當成「可否貼上」條件，會把真正可輸入的目前欄位誤判成不存在。
/// Context 仍使用嚴格 PasteTarget 綁定；只有交付文字改採前景 App 的寬容 gate。
fn paste_destination_available(current_app: Option<&str>) -> bool {
    current_app.is_some_and(|app_id| app_id != crate::context::SHUOTYPE_BUNDLE_ID)
}

/// 一般聽寫的貼上 gate：外部 App 照常；ShuoType 自己只在首次設定練習框有焦點時例外。
/// 貼上上一筆、翻譯、改寫不走這個例外。
fn dictation_destination_available(
    current_app: Option<&str>,
    practice: &crate::practice_target::PracticeTarget,
    now: Instant,
) -> bool {
    paste_destination_available(current_app) || practice.allows(current_app, now)
}

fn context_matches_target(
    expected: Option<&crate::context::PasteTarget>,
    snapshot: &crate::context::ContextSnapshot,
) -> bool {
    expected.is_some_and(|target| target == &snapshot.target)
}

fn async_feedback_allowed(core: &Core, session: u64, cancel: &AtomicBool) -> bool {
    !crate::SHUTTING_DOWN.load(Ordering::SeqCst)
        && !cancel.load(Ordering::SeqCst)
        && core.sm.lock_or_recover().session() == session
}

fn emit_dictation_event(
    core: &Core,
    session: u64,
    phase: &'static str,
    outcome: Option<&'static str>,
    recovery_available: bool,
) {
    (core.dictation_event_sink)(DictationEvent {
        session,
        phase,
        outcome,
        recovery_available,
    });
}

/// 保證即使 processing thread 遇到未預期的 early return 或 panic，UI 也會收到
/// 一個 terminal event，不會永久停在「處理中」或完全沒有回饋。
struct DictationFeedback<'a> {
    core: &'a Core,
    session: u64,
    cancel: &'a AtomicBool,
    finished: bool,
    recording_id: Option<String>,
    recording_task: Option<crate::recordings::SaveTask>,
    recording_save_ms: u64,
    recording_save_failed: bool,
    /// 貼上後的提示（換手、剪貼簿未還原、整理退回原文），或未貼上時取代
    /// 規則表預設文案的更具體錯誤文字（改寫／翻譯）。
    notice: Option<String>,
    /// 辨識最終失敗時最後一次嘗試的失敗類型（`unreachable`、`timeout`…），決定卡片標題與按鈕。
    stt_failure: Option<&'static str>,
    /// 最後失敗的雲端服務（卡片只在這家修好時收起）。
    stt_failure_provider: Option<ProviderId>,
    /// 開始處理時（放開熱鍵／按完成，不是開始錄音時）取得的清除世代：之後清除歷史，
    /// 這段聽寫就不再寫回歷史、待取結果或最後交付。免持錄音中清除、再按完成，
    /// 視為清除後才決定交付的新結果，照常寫入。
    history_generation: u64,
}

impl<'a> DictationFeedback<'a> {
    fn new(core: &'a Core, session: u64, cancel: &'a AtomicBool) -> Self {
        Self {
            core,
            session,
            cancel,
            finished: false,
            recording_id: None,
            recording_task: None,
            recording_save_ms: 0,
            recording_save_failed: false,
            notice: None,
            stt_failure: None,
            stt_failure_provider: None,
            history_generation: crate::stt::retry::history_generation(),
        }
    }

    /// 第一次寫歷史前才等存錄音，把錄音欄位補進 timings（之後重複呼叫結果相同）。
    fn fill_recording(&mut self, timings: &mut serde_json::Value) {
        self.wait_recording();
        if let Some(map) = timings.as_object_mut() {
            map.insert("recording_id".into(), json!(self.recording_id));
            map.insert(
                "recording_save_failed".into(),
                json!(self.recording_save_failed),
            );
            map.insert("recording_save_ms".into(), json!(self.recording_save_ms));
        }
    }

    fn wait_recording(&mut self) {
        if let Some(task) = self.recording_task.take() {
            match task.join() {
                Ok(Ok((id, elapsed))) => {
                    self.recording_id = id;
                    self.recording_save_ms = elapsed;
                }
                _ => {
                    self.recording_save_failed = true;
                    tracing::warn!("recording retention failed; transcription remains available");
                }
            }
        }
    }

    /// 沒取消、而且仍是這一場（沒開始新錄音）才送膠囊。Drop 也會走到這裡：
    /// 鎖被 poison 時不 panic，只是當成不是這一場、不送膠囊。
    fn still_current(&self) -> bool {
        !self.cancel.load(Ordering::SeqCst)
            && self
                .core
                .sm
                .lock()
                .map(|sm| sm.session() == self.session)
                .unwrap_or(false)
    }

    fn finish(&mut self, outcome: &'static str, recovery_available: bool) {
        if self.finished {
            return;
        }
        self.finished = true;
        emit_dictation_event(
            self.core,
            self.session,
            "finished",
            Some(outcome),
            recovery_available,
        );
        // 規則表（SPEC D19）：已貼上→提示態文字；取消→取消當下已有圖示；
        // 其他終態→錯誤態帶一行文字（語音任務可帶更具體的文案）。
        let notice = self.notice.take();
        match outcome {
            "pasted" => {
                if let Some(notice) = notice {
                    // 一般聽寫貼上後已回到閒置，下一段錄音可能已開始：只在仍是同一場次時
                    // 顯示；核對與送出在同一把 sm 鎖內，不會蓋掉新錄音的膠囊。
                    let sm = self.core.sm.lock_or_recover();
                    if sm.session() == self.session {
                        self.core.overlay.notice(&notice);
                    }
                } else if !self.cancel.load(Ordering::SeqCst) {
                    // 換手等提示優先；麥克風卡片延到下次。
                    let _ = self.core.msg_tx.send(Msg::MicrophonePrompt(self.session));
                }
            }
            "cancelled" => {}
            // 指定的麥克風錄到靜音而且有別支可用：卡片建議下一次改用（例如無線麥發射器沒開）。
            "silent"
                if notice.is_none()
                    && self.still_current()
                    && show_silent_microphone_card(self.core, self.session) => {}
            // 沒貼上的文字改由膠囊「複製最後的轉錄」卡片處理，不開復原視窗。
            "paste_failed" | "focus_changed"
                if self
                    .core
                    .pending_results
                    .lock()
                    .map(|queue| queue.front().is_some())
                    .unwrap_or(false) =>
            {
                let front = self.core.pending_results.lock().unwrap().front().cloned();
                if let Some(result) = front {
                    show_copy_card(self.core, &result);
                }
            }
            // 辨識失敗、其他錯誤改用卡片（重試／打開設定），不開復原視窗。
            "stt_failed" | "error" => {
                if self.still_current() {
                    show_stt_failure_card(self.core, self.stt_failure, self.stt_failure_provider);
                }
            }
            _ => {
                if let Some(text) = notice
                    .as_deref()
                    .or_else(|| crate::feedback::failure_cue(outcome))
                {
                    if self.still_current() {
                        self.core.overlay.error(Some(text));
                    }
                }
            }
        }
        // 膠囊與事件先送，最後才等存錄音並寫入錄音狀態（會 fsync）。
        self.wait_recording();
        if let Some(id) = &self.recording_id {
            if let Err(_error) = self.core.recordings.set_status(id, outcome) {
                tracing::warn!("recording outcome update failed: [details omitted]");
            }
        }
    }
}

impl Drop for DictationFeedback<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let outcome = if self.cancel.load(Ordering::SeqCst) {
            "cancelled"
        } else {
            "error"
        };
        self.finish(outcome, false);
    }
}

fn ensure_paste_session(
    sm: &DictationStateMachine,
    cancel: &AtomicBool,
    session: u64,
) -> anyhow::Result<()> {
    if crate::SHUTTING_DOWN.load(Ordering::SeqCst)
        || cancel.load(Ordering::SeqCst)
        || sm.session() != session
        || sm.state() != State::Processing
    {
        anyhow::bail!("paste session changed before Cmd+V");
    }
    Ok(())
}

fn commit_paste_for_session(
    sm: &Mutex<DictationStateMachine>,
    cancel: &AtomicBool,
    session: u64,
    paste: &dyn Fn() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let sm = sm.lock_or_recover();
    ensure_paste_session(&sm, cancel, session)?;
    paste()
}

/// 一般聽寫：Cmd+V 送出後在同一把 state-machine lock 內就回到閒置。之後的剪貼簿還原
/// （等目標 App 讀完約 300ms）與寫歷史在處理執行緒背景完成，期間按下熱鍵可直接開始下一段
/// 錄音，不會被當成「處理中」吞掉；下一次貼上仍由剪貼簿交易鎖排在這次還原之後。
/// 翻譯／改寫收尾仍要核對處理中狀態，不走這裡。
fn commit_paste_and_finish_session(
    sm: &Mutex<DictationStateMachine>,
    cancel: &AtomicBool,
    session: u64,
    in_flight: &DeliveryInFlight<'_>,
    paste: &dyn Fn() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut sm = sm.lock_or_recover();
    ensure_paste_session(&sm, cancel, session)?;
    paste()?;
    // 先標記「交付還沒記住」再回到閒置：看到閒置的「貼上上一筆」一定也看得到標記。
    in_flight.begin();
    sm.processing_finished(session);
    Ok(())
}

/// 一般聽寫交付前的兩個欄位擷取（換回原文、修正學習）。兩者先同時開始，注入器在 Cmd+V 前
/// 呼叫 `wait`，各自從開始擷取起最多等 350ms；沒等到（例如貼上前就失敗）的直接丟棄＝取消。
struct PasteCaptures {
    delivery: Mutex<Option<crate::inject::PendingDelivery>>,
    edit: Mutex<Option<crate::edit_learning::Pending>>,
    ready_delivery: Mutex<Option<crate::inject::PreparedDelivery>>,
    ready_edit: Mutex<Option<crate::edit_learning::Prepared>>,
}

impl PasteCaptures {
    fn new(
        delivery: Option<crate::inject::PendingDelivery>,
        edit: Option<crate::edit_learning::Pending>,
    ) -> Self {
        Self {
            delivery: Mutex::new(delivery),
            edit: Mutex::new(edit),
            ready_delivery: Mutex::new(None),
            ready_edit: Mutex::new(None),
        }
    }

    fn wait(&self) {
        if let Some(pending) = self.delivery.lock_or_recover().take() {
            *self.ready_delivery.lock_or_recover() = pending.ready();
        }
        if let Some(pending) = self.edit.lock_or_recover().take() {
            *self.ready_edit.lock_or_recover() = pending.ready();
        }
    }

    /// 改貼別的文字：修正學習要重新擷取（舊的丟棄＝取消）。
    fn restart_edit(&self, edit: Option<crate::edit_learning::Pending>) {
        *self.edit.lock_or_recover() = edit;
        *self.ready_edit.lock_or_recover() = None;
    }

    fn into_ready(
        self,
    ) -> (
        Option<crate::inject::PreparedDelivery>,
        Option<crate::edit_learning::Prepared>,
    ) {
        (
            self.ready_delivery
                .into_inner()
                .unwrap_or_else(|e| e.into_inner()),
            self.ready_edit
                .into_inner()
                .unwrap_or_else(|e| e.into_inner()),
        )
    }
}

/// 一般聽寫 Cmd+V 之後到記住這次交付之前的標記（`Core::delivery_in_flight`）；
/// 不論正常結束、提早返回或 panic，離開作用域都會撤掉。
struct DeliveryInFlight<'a> {
    count: &'a AtomicUsize,
    begun: AtomicBool,
}

impl<'a> DeliveryInFlight<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        Self {
            count,
            begun: AtomicBool::new(false),
        }
    }

    fn begin(&self) {
        if !self.begun.swap(true, Ordering::SeqCst) {
            self.count.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Drop for DeliveryInFlight<'_> {
    fn drop(&mut self) {
        if *self.begun.get_mut() {
            self.count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// 將 session check 與 overlay write 放在同一個 state-machine lock 內，建立明確順序：
/// 舊 session 若先送，新 recording 必在其後覆蓋；新 session 若先建立，舊送出會被拒絕。
/// 雲端嘗試開始時的處理中文字：第一家「X 辨識中…」，換手時說明上一家為什麼失敗。
fn cloud_stage_text(id: ProviderId, previous: Option<(ProviderId, &'static str)>) -> String {
    let name = id.info().display_name;
    match previous {
        // 同一家重試（忙碌／故障重試一次）：不寫「X 暫時忙碌，改用 X」。
        Some((prev, reason)) if prev == id => format!("{name} {reason}，重試中…"),
        Some((prev, reason)) => format!("{} {reason}，改用 {name}…", prev.info().display_name),
        None => format!("{name} 辨識中…"),
    }
}

/// 服務回空字串時的換手原因（執行器會換下一家，不算失敗、不暫停）。
const EMPTY_STAGE_REASON: &str = "沒有辨識到文字";

/// 這次嘗試沒被採用的原因（失敗或回空字串）；成功或取消回 None。
fn unused_attempt_reason(
    r: &Result<String, crate::stt::failure::SttFailure>,
) -> Option<&'static str> {
    match r {
        Err(f) if f.kind == crate::stt::failure::FailureKind::Cancelled => None,
        Err(f) => Some(crate::stt::failover::failure_label(f.kind)),
        Ok(text) if text.trim().is_empty() => Some(EMPTY_STAGE_REASON),
        Ok(_) => None,
    }
}

/// 雲端失敗改走本機、本機又沒辨識出文字：膠囊先講沒有辨識出文字，再接換手提示。
/// 換手提示不能直接丟掉——執行器已把這段暫停的提示用掉，之後不會再提示。
fn empty_transcript_notice(failover: Option<String>) -> Option<String> {
    let cue = crate::feedback::failure_cue("empty_transcript").unwrap_or("沒有辨識出文字");
    failover.map(|notice| format!("{cue}；{notice}"))
}

/// 改走本機時的處理中文字；本機路線且模型已載入就維持原本的「辨識中…」。
fn local_stage_text(from_cloud: bool, loaded: bool) -> Option<&'static str> {
    match (from_cloud, loaded) {
        (_, false) => Some("載入本機模型…"),
        (true, true) => Some("改用本機辨識…"),
        (false, true) => None,
    }
}

/// 處理超過這個時間就在階段字後面補「比平常久」（6 秒＋每 30 秒錄音 0.5 秒：短暫延遲不打擾，長錄音本來就要多等）。
fn taking_longer_after(audio_secs: f32) -> Duration {
    Duration::from_secs(6) + Duration::from_secs_f32(0.5 * (audio_secs.max(0.0) / 30.0))
}

fn taking_longer_text(stage: &str) -> String {
    format!("{}，比平常久…", stage.trim_end_matches('…'))
}

/// 辨識階段的膠囊文字：換階段立刻更新，同一階段等太久補「比平常久」。
/// 膠囊本身在處理滿 3 秒前不顯示文字，短句不受影響。
struct StageWatch {
    current: Arc<Mutex<(String, Instant)>>,
    done: Arc<AtomicBool>,
    core: Arc<Core>,
    session: u64,
    cancel: Arc<AtomicBool>,
}

impl StageWatch {
    fn start(
        core: &Arc<Core>,
        session: u64,
        cancel: &Arc<AtomicBool>,
        audio_secs: f32,
        first: &str,
    ) -> Self {
        let watch = Self {
            current: Arc::new(Mutex::new((first.to_string(), Instant::now()))),
            done: Arc::new(AtomicBool::new(false)),
            core: core.clone(),
            session,
            cancel: cancel.clone(),
        };
        watch.send(first);
        let (current, done) = (watch.current.clone(), watch.done.clone());
        let (core, cancel) = (core.clone(), cancel.clone());
        let limit = taking_longer_after(audio_secs);
        std::thread::spawn(move || {
            let mut warned_for: Option<String> = None;
            while !done.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(250));
                let (text, since) = current.lock().unwrap().clone();
                if since.elapsed() >= limit && warned_for.as_deref() != Some(text.as_str()) {
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    send_overlay_for_session(
                        &core,
                        session,
                        &cancel,
                        &crate::overlay_client::processing_stage_command(&taking_longer_text(
                            &text,
                        )),
                    );
                    warned_for = Some(text);
                }
            }
        });
        watch
    }

    fn send(&self, text: &str) {
        send_overlay_for_session(
            &self.core,
            self.session,
            &self.cancel,
            &crate::overlay_client::processing_stage_command(text),
        );
    }

    fn set(&self, text: String) {
        self.send(&text);
        *self.current.lock().unwrap() = (text, Instant::now());
    }

    fn finish(&self) {
        self.done.store(true, Ordering::SeqCst);
    }
}

impl Drop for StageWatch {
    fn drop(&mut self) {
        self.finish();
    }
}

fn send_overlay_for_session(core: &Core, session: u64, cancel: &AtomicBool, message: &str) {
    if cancel.load(Ordering::SeqCst) {
        return;
    }
    let sm = core.sm.lock_or_recover();
    if !cancel.load(Ordering::SeqCst) && sm.session() == session {
        core.overlay.send(message);
    }
}

fn process_session(
    core: &Arc<Core>,
    session: u64,
    cancel: &Arc<AtomicBool>,
    capture: Option<CaptureHandle>,
    release_started: Instant,
    stop_to_processing_ms: u64,
) {
    let mut feedback = DictationFeedback::new(core, session, cancel);
    let captured_audio = match collect_audio(core, capture, false, Some(cancel)) {
        Ok(audio) => audio,
        Err(reason) => {
            feedback.finish(reason, false);
            return;
        }
    };
    let CollectedAudio {
        samples,
        input_rms,
        clipped_ratio,
    } = captured_audio;
    let samples = Arc::new(samples);
    let dur = samples.len() as f64 / audio::TARGET_RATE as f64;
    // Keep the generation from before STT: revoking and re-enabling consent
    // must not revive this session's captured context or pending polish.
    let (settings, polish_policy_epoch) = crate::codex::policy_snapshot(Settings::load);
    // 這次聽寫先用的辨識服務（使用者順序中第一個未暫停者，否則本機）；錄音標記、
    // 上下文等待與記憶體策略以它為準。換手後實際產出文字的服務記在 `used`。
    // 本機未校驗或檔案已變更時仍試暫停雲端；路線只看校驗快取，不在此計算 hash。
    let mut plan = crate::stt::plan(&settings, chrono::Utc::now(), core.local_stt_ready());
    let route = plan.route;
    // 可換手的雲端候選；本機路線為空，不送任何雲端。
    let chain = std::mem::take(&mut plan.chain);

    // Disk retention runs alongside ASR and never delays request preparation.
    feedback.recording_task = Some(core.recordings.spawn_save(
        samples.clone(),
        route.as_str().into(),
        cancel.clone(),
    ));

    // 若錄音太短、背景 preload 尚未完成，這裡會同步補載 STT；低記憶體機
    // 仍先清掉上一輪內建 LLM，確保不會在補載路徑重新造成雙駐留。
    if !route.is_cloud() && crate::hardware::low_memory_mode() {
        crate::llm::unload_blocking();
    }

    // 貼上目標與 context 文字分離。前者在 context 關閉、敏感 App 或 AX 失敗時
    // 仍然存在，避免處理期間切 App 後誤貼。
    let target_app_id = take_session_slot(&core.target_capture, session).flatten();
    if target_app_id.is_none() {
        tracing::warn!("recording target unavailable — this result will not auto-paste");
    }

    // Cloud requests use context already available at stop; slow AX capture must
    // not hold up batch transcription. Local models retain their bounded wait.
    let capture_deadline = context_wait_deadline(route.is_cloud());
    let snapshot = if settings.context_enabled() {
        let receiver = take_session_slot(&core.context_capture, session);
        receiver
            .and_then(|rx| recv_before(rx, capture_deadline))
            .flatten()
    } else {
        None
    };
    // 只接受和本次 target 完整一致的 snapshot（App + window + focused element）。
    // 若背景執行緒排到時使用者已切同 App 的文件／欄位，Context 也必須丟棄。
    let snapshot = snapshot.filter(|captured| {
        let same_target = context_matches_target(target_app_id.as_ref(), captured);
        if !same_target {
            tracing::warn!("captured context does not match recording target — discarding context");
        }
        same_target
    });
    let _ = crate::codex::with_policy_permit(polish_policy_epoch, || {
        if polish::policy_is_current(&settings, &Settings::load())
            && core.sm.lock_or_recover().session() == session
        {
            *core.last_context.lock().unwrap() = snapshot.clone();
        }
        Ok(())
    });
    let screen_ctx = snapshot
        .as_ref()
        .map(|captured| captured.text.clone())
        .unwrap_or_default();

    let t0 = Instant::now();
    let dict_pairs = core.dict.lock().unwrap().clone();
    // 偏置詞來自兩處：只做偏置的詞彙表，以及字典的 canonical 值（字典另外負責
    // 事後替換）。實際能塞多少由 build_initial_prompt 的 token 預算決定，這裡
    // 的上限只是避免無謂地掃過長的畫面文字。
    let mut bias_terms = settings.vocabulary();
    bias_terms.extend(dict_pairs.iter().map(|(_, right)| right.clone()));
    // Codex 的雲端資料界線需要能區分「使用者明確建立的本機正確詞」與
    // 「當前畫面臨時萃取詞」。STT 仍使用合併後清單，但雲端路徑分欄傳遞，
    // 畫面詞只有第二層同意有效時才會送出。
    let mut correction_terms = settings.manual_vocabulary();
    correction_terms.extend(dict_pairs.iter().map(|(_, right)| right.clone()));
    let local_terms = crate::context::context_terms(&correction_terms, "", PROMPT_TERM_LIMIT);
    // Codex 的畫面詞彙同意不涵蓋 raw App 名或視窗標題；雲端候選必須走
    // 保留 provenance 的專用 extractor。本機 Whisper prompt 仍可使用完整 context。
    let screen_terms = snapshot
        .as_ref()
        .map(|captured| crate::context::codex_screen_terms(captured, PROMPT_TERM_LIMIT))
        .unwrap_or_default();
    // 超長詞與 Whisper 特殊 token 字面先拿掉：前者會清空整個 prompt，後者讓本機辨識整次被拒。
    let terms = crate::stt::local_prompt_terms(crate::context::context_terms(
        &bias_terms,
        &screen_ctx,
        PROMPT_TERM_LIMIT,
    ));
    // 只有支援獨立詞彙清單的服務（ElevenLabs keyterms）才會送詞彙；
    // 候選中有這類服務（不論排第幾）就先備好。
    // 新服務只送個人詞彙（不含畫面詞彙），各家再套自己的上限。
    let personal_terms = crate::stt::clean_terms(&bias_terms);
    let cloud_terms = if chain.iter().any(|c| {
        matches!(
            c.id.info().capabilities.vocab_bias,
            VocabBias::KeyTerms { .. }
        )
    }) && settings.stt_keyterms()
    {
        crate::stt::elevenlabs::keyterms(&bias_terms)
    } else {
        Vec::new()
    };
    let local_model = *core.active_model.lock().unwrap();
    let term_counts = SttTermCounts {
        keyterms: cloud_terms.len(),
        screen_keyterms: {
            // 只算畫面候選、排除個人字典已提供的詞；不記詞彙本身。
            cloud_terms
                .iter()
                .filter(|term| !personal_terms.contains(term))
                .count()
        },
        prompt_terms: matches!(
            local_model.family,
            crate::stt::registry::ModelFamily::Whisper
        )
        // 記實際放進 initial_prompt 的詞數（超過 token 預算的前段詞不算）。
        .then_some(crate::stt::prompt_terms(&terms).len())
        .unwrap_or(0),
        context_terms: terms.len(),
        personal: 0,
    };
    let stop_to_stt_start_ms = release_started.elapsed().as_millis() as u64;
    let stage = StageWatch::start(core, session, cancel, dur as f32, "辨識中…");
    let mut request_started = None;
    // 實際產出文字（或最後嘗試）的服務與模型；換手時不一定是 route。
    let mut used = route;
    let mut used_model: Option<&'static str> = None;
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut chain_cancelled = false;
    // 雲端都失敗、本機也無法辨識時，顯示最後一個雲端錯誤比本機訊息更有用。
    let mut last_cloud_error: Option<String> = None;
    let raw = {
        let req = crate::stt::SttRequest {
            audio: &samples,
            // 台灣中文是目前產品預設。auto 與 zh 的合成 smoke 無差異，
            // 在真人短句／混語 corpus 完成前不把未證實的 auto 當準確度修正。
            language: Some("zh"),
            initial_prompt: crate::stt::build_initial_prompt(&terms),
        };
        let mut cloud_res: Option<anyhow::Result<String>> = None;
        if route.is_cloud() {
            // 上一次嘗試的服務與沒採用的原因（失敗類型或回空字串），給膠囊顯示換手原因。
            let mut previous: Option<(ProviderId, &'static str)> = None;
            let mut attempt = |c: &crate::stt::failover::Candidate, timeout: Duration| {
                stage.set(cloud_stage_text(c.id, previous));
                let mut started = None;
                // 新服務各自的字典開關決定送不送個人詞彙。
                let no_terms: [String; 0] = [];
                let terms_for = |id: ProviderId| -> &[String] {
                    if settings.stt_keyterms_for(id) {
                        &personal_terms
                    } else {
                        &no_terms
                    }
                };
                // ElevenLabs（KeyTerms）另有畫面詞彙的同意，詞彙清單與其他家不同。
                let call_terms = if matches!(
                    c.id.info().capabilities.vocab_bias,
                    VocabBias::KeyTerms { .. }
                ) {
                    elevenlabs_attempt_terms(&cloud_terms, &personal_terms)
                } else {
                    terms_for(c.id)
                };
                let r = crate::stt::adapter::cloud(c.id)
                    .expect("雲端候選不含本機")
                    .transcribe_timed(
                        &samples,
                        call_terms,
                        &settings,
                        cancel,
                        timeout,
                        &mut started,
                    );
                // 「停止到送出」記第一個真的送出的請求。
                if request_started.is_none() {
                    request_started = started;
                }
                if let Err(f) = &r {
                    if f.kind != crate::stt::failure::FailureKind::Cancelled {
                        last_cloud_error = Some(f.user_message.clone());
                    }
                }
                // 回空字串執行器也會換下一家：原因跟著更新，不沿用更早一家的失敗。
                if let Some(reason) = unused_attempt_reason(&r) {
                    previous = Some((c.id, reason));
                }
                r
            };
            let outcome = crate::stt::failover::run(
                &chain,
                plan.try_paused,
                dur as f32,
                cancel,
                crate::stt::health::global(),
                &chrono::Utc::now,
                &cancellable_sleep,
                &mut attempt,
            );
            attempts = outcome.attempts;
            crate::stt::quota::refresh_after_attempts(&attempts);
            feedback.notice = outcome.notice;
            match outcome.result {
                ChainResult::Text { id, model, text } => {
                    used = id;
                    used_model = Some(model);
                    cloud_res = Some(Ok(text));
                }
                ChainResult::Cancelled => {
                    chain_cancelled = true;
                    if let Some(last) = attempts.last() {
                        used = last.id;
                        used_model = Some(last.model);
                    }
                    cloud_res = Some(Err(anyhow::anyhow!("已取消")));
                }
                ChainResult::FallBackToLocal => {}
            }
        }
        let res = cloud_res.unwrap_or_else(|| {
            used = ProviderId::Local;
            // 雲端換手退回本機：低記憶體機同樣先清掉內建 LLM 再補載 STT。
            if route.is_cloud() && crate::hardware::low_memory_mode() {
                crate::llm::unload_blocking();
            }
            // 背景預載還拿著鎖在載模型時顯示「載入本機模型…」；被別處佔用則當作已載入。
            let loaded = stt_loaded_for_stage(&core.engine, &core.stt_loading);
            if let Some(text) = local_stage_text(route.is_cloud(), loaded) {
                stage.set(text.to_string());
            }
            transcribe_locally(&core.engine, &crate::SHUTTING_DOWN, cancel, &req)
        });
        stage.finish();
        core.touch_stt();
        res
    };
    let (stt_model, stt_family) = stt_model_and_family(
        used,
        used_model,
        &settings,
        local_model.id,
        format!("{:?}", local_model.family),
    );
    let stt_fields = stt_history_fields(
        used,
        stt_model,
        &stt_family,
        &attempts,
        settings.stt_no_verbatim(),
        SttTermCounts {
            personal: personal_terms_sent(used, stt_model, &settings, &personal_terms),
            ..term_counts
        },
    );
    let stt_receipt = stt_receipts(&attempts, dur, |id, model| {
        match id.info().capabilities.vocab_bias {
            VocabBias::KeyTerms { .. } => cloud_terms.len(),
            _ => personal_terms_sent(id, model, &settings, &personal_terms),
        }
    });
    let stt_ms = t0.elapsed().as_millis() as u64;
    let stop_to_request_ms =
        request_started.map(|time| time.duration_since(release_started).as_millis() as u64);
    // 錄音與辨識欄位：辨識失敗、沒有文字、語音任務與一般聽寫的歷史 timings 都從這份開始。
    // 錄音欄位（recording_id 等）在第一次寫歷史前才由 `fill_recording` 補上。
    let mut timings = json!({
        "stop_to_request_ms": stop_to_request_ms,
        "stop_to_processing_ms": stop_to_processing_ms,
        "stop_to_stt_start_ms": stop_to_stt_start_ms,
        "stt_ms": stt_ms,
    });
    // 辨識服務、模型、詞彙數與每次嘗試，依實際產出文字的服務記錄。
    if let Some(map) = timings.as_object_mut() {
        map.extend(stt_fields);
    }
    let history_generation = feedback.history_generation;
    // 辨識失敗或沒有文字時保留音訊供重試（條件見 `should_retain_audio`）。
    let retain_audio_for_retry = |cancelled: bool| {
        // 先看任務槽再拿 sm 鎖：dispatcher 會先鎖任務槽再碰 sm，反過來會鎖順序相反。
        let voice_task = session_slot_matches(&core.voice_task, session);
        // Serialize retention with a new session so an old failed request cannot
        // resurrect audio after the user has already started another recording.
        let sm = core.sm.lock_or_recover();
        if should_retain_audio(&attempts, cancelled, plan.diverted, voice_task)
            && sm.session() == session
        {
            crate::stt::retry::with_current_history(history_generation, || {
                core.audio_recovery
                    .retain(samples.clone(), cloud_terms, personal_terms)
            });
        }
    };
    let raw = match raw {
        Ok(t) => t,
        Err(_) => {
            tracing::error!("transcription failed: [details omitted]");
            // 結束 App 會中止本機解碼（見 `transcribe_locally`），同樣算取消、不算辨識失敗。
            let cancelled = cancel.load(Ordering::SeqCst)
                || chain_cancelled
                || crate::SHUTTING_DOWN.load(Ordering::SeqCst);
            // 只有最終仍失敗才設定錯誤；換手成功或取消都不設。
            if !cancelled {
                crate::stt::set_last_error(Some(
                    last_cloud_error
                        .clone()
                        .filter(|m| !m.is_empty())
                        // 因暫停改走本機又失敗：暫停原因比本機模型錯誤更可操作。
                        .or_else(|| plan.paused_reason.clone())
                        .unwrap_or_else(|| {
                            "本機模型未能完成辨識，請到「設定 → 辨識與 AI 整理」檢查模型。".into()
                        }),
                ));
            }
            let status = if cancelled { "cancelled" } else { "stt_failed" };
            timings["data_receipt"] = json!(stt_receipt);
            feedback.fill_recording(&mut timings);
            append_textless_entry(history_generation, dur, status, timings);
            retain_audio_for_retry(cancelled);
            feedback.stt_failure = attempts.last().map(|attempt| attempt.outcome);
            feedback.stt_failure_provider = attempts.last().map(|attempt| attempt.id);
            feedback.finish(status, false);
            return;
        }
    };

    let raw = textproc::base_text(&raw);
    if raw.is_empty() {
        let cancelled = cancel.load(Ordering::SeqCst);
        // Valid speech samples with an empty ASR response are retryable; do not
        // mislabel a provider's empty response as microphone silence.
        let outcome = if cancelled {
            "cancelled"
        } else {
            "empty_transcript"
        };
        retain_audio_for_retry(cancelled);
        timings["data_receipt"] = json!(stt_receipt);
        feedback.fill_recording(&mut timings);
        append_textless_entry(history_generation, dur, outcome, timings);
        if outcome == "empty_transcript" {
            feedback.notice = empty_transcript_notice(feedback.notice.take());
        }
        // recovery_available refers to this session's retained TEXT, not audio.
        feedback.finish(outcome, false);
        return;
    }
    // 有文字之後不再用到音訊（重試保留與存錄音各自持有 Arc）：整理與貼上期間不必留著。
    drop(samples);

    // 個人字典對翻譯／改寫指令同樣適用：專有名詞先修正再交給模型，失敗退回時貼出的也是修正後文字。
    let base_text = textproc::apply_dict(&raw, &dict_pairs);

    if let Some(task) = take_session_slot(&core.voice_task, session) {
        // 錄音與辨識欄位與一般聽寫相同：歷史列才連得到這段錄音（前端不再另補一列空白的
        // 「重新辨識」），也看得到辨識服務、嘗試與換手。
        process_voice_task(
            core,
            session,
            cancel,
            &settings,
            task,
            &base_text,
            dur,
            target_app_id.as_ref(),
            snapshot.as_ref(),
            &mut feedback,
            stt_receipt,
            timings,
        );
        return;
    }

    // 8–12 GB 與 Intel Mac 不讓 Whisper 與 4B LLM 同時駐留。
    // 下一次錄音開始會邊錄邊重新載入 STT，因此不增加後續首字延遲。
    let low_memory_builtin = builtin_llm_handoff_needed(
        crate::hardware::low_memory_mode(),
        async_feedback_allowed(core, session, cancel),
        || {
            settings.llm_provider() == "builtin"
                && polish::effective_mode(&settings) != PolishMode::Raw
        },
    );
    if low_memory_builtin {
        let mut engine = core.engine.lock().unwrap();
        if engine.is_loaded() {
            engine.unload();
            tracing::info!("low-memory handoff: unloaded STT before builtin LLM");
        }
    }

    // RAW / CLEAN / CORRECT / ORGANIZE 共用同一入口。provider 不可用、未同意或 guard
    // 拒絕時 transform 一律回 deterministic base text，並留下可稽核 metadata。
    if polish::effective_mode(&settings) != PolishMode::Raw {
        send_overlay_for_session(
            core,
            session,
            cancel,
            &crate::overlay_client::processing_stage_command("整理中…"),
        );
    }
    let t1 = Instant::now();
    let intent_context = if settings.polish_mode() == PolishMode::Intent {
        let surface = snapshot.as_ref().map(|s| s.surface).unwrap_or_else(|| {
            crate::context::classify_surface(
                "",
                target_app_id
                    .as_ref()
                    .map(|target| target.app_id.as_str())
                    .unwrap_or(""),
                "",
            )
        });
        let before = snapshot
            .as_ref()
            .filter(|_| settings.intent_cursor_context())
            .map(|s| s.cursor_before.as_str())
            .unwrap_or("");
        format!("{surface}\n{before}")
    } else {
        screen_ctx.clone()
    };
    let polish::PolishResult {
        text: mut output,
        metadata: mut polish_metadata,
    } = polish::transform_with_optional_policy(
        &settings,
        &base_text,
        &intent_context,
        &local_terms,
        &screen_terms,
        cancel,
        Some(polish_policy_epoch),
    );
    output = dictation_polish_output(polish_metadata.outcome, &base_text, &output);
    if low_memory_builtin {
        crate::llm::unload_blocking();
        tracing::info!("low-memory handoff: unloaded builtin LLM after polishing");
    }
    let polish_ms =
        (settings.polish_mode() != PolishMode::Raw).then(|| t1.elapsed().as_millis() as u64);
    let mut text = textproc::normalize_cjk_punct(&textproc::to_traditional(&output));

    // 只記錄除錯所需的模型／解碼 profile 與聚合音量，不保存 Context 詞彙內容。
    // 讓未來的準確率回報能分辨「哪個模型」與「是否有詞彙偏置」，不再盲猜。
    timings["polish_ms"] = json!(polish_ms);
    timings["audio_input_rms"] = json!((input_rms * 10_000.0).round() / 10_000.0);
    timings["audio_clipped_ratio"] = json!((clipped_ratio * 10_000.0).round() / 10_000.0);
    let mut receipt = stt_receipt;
    if polish_metadata.http_request_started {
        let host = match settings.llm_provider().as_str() {
            "ollama" => "localhost:11434".to_string(),
            "lmstudio" => "localhost:1234".to_string(),
            _ => endpoint_host(&settings),
        };
        let mut fields = vec!["transcript"];
        let mut context_chars = 0;
        if settings.polish_mode() == PolishMode::Intent {
            fields.push("app_category");
            context_chars = intent_context
                .split_once('\n')
                .map(|(category, _)| category.chars().count())
                .unwrap_or(0);
            if settings.intent_cursor_context() {
                let before_chars = intent_context
                    .split_once('\n')
                    .map(|(_, before)| before.chars().count())
                    .unwrap_or(0);
                context_chars += before_chars;
                if before_chars > 0 {
                    fields.push("cursor_before");
                }
            }
        } else if settings.polish_mode() == PolishMode::Organize && !screen_ctx.is_empty() {
            fields.push("screen_context");
            context_chars = screen_ctx.chars().count();
        }
        let service = if settings.llm_provider() == "custom"
            && settings.llm_model().trim().starts_with("gemini-")
            && host == "generativelanguage.googleapis.com"
        {
            "Gemini"
        } else {
            "custom"
        };
        let service = if matches!(settings.llm_provider().as_str(), "ollama" | "lmstudio") {
            settings.llm_provider()
        } else {
            service.to_string()
        };
        receipt.push(json!({"service":service, "host":host,
            "fields":fields, "chars":base_text.chars().count() + context_chars, "keyterms":0}));
    }
    timings["data_receipt"] = json!(receipt);
    if settings.polish_mode() == PolishMode::Intent
        && polish_metadata.outcome != polish::PolishOutcome::Fallback
    {
        let report = polish::anchor_report(&base_text, &text);
        timings["intent_anchors"] = json!({"added":report.added.iter().map(|c| c.count).sum::<usize>(),
            "removed":report.removed.iter().map(|c| c.count).sum::<usize>()});
    }

    // 貼上前就結束（取消、沒有可貼上的地方、貼上失敗）時保存結果；文字、timings 與
    // metadata 途中可能更新，每次呼叫時傳入。
    let http_policy = polish_metadata
        .http_request_started
        .then_some((&settings, polish_policy_epoch));
    let persist = |text: &str,
                   timings: &serde_json::Value,
                   metadata: &polish::PolishMetadata,
                   status: &'static str,
                   pending_reason: Option<&'static str>| {
        persist_pre_paste_result(
            &core.pending_results,
            &raw,
            &base_text,
            text,
            dur,
            status,
            timings,
            metadata,
            pending_reason,
            http_policy,
            history_generation,
            &history::history_path(),
        )
    };

    if !async_feedback_allowed(core, session, cancel) {
        feedback.fill_recording(&mut timings);
        persist(&text, &timings, &polish_metadata, "cancelled", None);
        feedback.finish("cancelled", false);
        return;
    }

    let focus_guard_started = Instant::now();
    // Context remains session-bound, but Cmd+V follows the foreground App's current
    // focus. Switching from Mail to Slack (or to another field) is intentional;
    // only an unavailable external App should enter recovery.
    let current_app = crate::context::current_app_id();
    // Esc 或新 session 可能在查詢前景 App 期間發生；貼上前必須再檢查一次。
    if !async_feedback_allowed(core, session, cancel) {
        feedback.fill_recording(&mut timings);
        persist(&text, &timings, &polish_metadata, "cancelled", None);
        feedback.finish("cancelled", false);
        return;
    }

    if !dictation_destination_available(
        current_app.as_deref(),
        &core.practice_target,
        Instant::now(),
    ) {
        tracing::warn!("paste destination unavailable — preserving result in history");
        // 一律保留於 process-memory queue：處理途中切換 history 開關、磁碟滿或
        // 寫入失敗都不能形成沒有落盤、也沒有救援副本的資料遺失窗口。
        feedback.fill_recording(&mut timings);
        let kept = persist(
            &text,
            &timings,
            &polish_metadata,
            "focus_changed",
            Some("focus_changed"),
        );
        feedback.finish("focus_changed", kept);
        return;
    }

    let focus_guard_ms = focus_guard_started.elapsed().as_millis();
    let codex_policy_epoch = polish_metadata.codex_policy_epoch.or_else(|| {
        polish_metadata
            .http_request_started
            .then_some(polish_policy_epoch)
    });
    let in_flight = DeliveryInFlight::new(&core.delivery_in_flight);
    let success_sent = AtomicBool::new(false);
    let pre_paste_commit = |paste: &dyn Fn() -> anyhow::Result<()>| -> anyhow::Result<()> {
        let current_app = crate::context::current_app_id();
        if !dictation_destination_available(
            current_app.as_deref(),
            &core.practice_target,
            Instant::now(),
        ) {
            anyhow::bail!("paste destination unavailable before Cmd+V");
        }
        // 持有 state-machine lock 到 Cmd+V 完成；Esc／新 session 只能在線性化點
        // 之前先讓本次失敗，或在本次貼上完成後才生效，不能插入兩者之間。
        // 貼上後即回到閒置（Esc 不再攔截），剪貼簿還原與寫歷史在背景完成。
        commit_paste_and_finish_session(&core.sm, cancel, session, &in_flight, paste)?;
        core.sync_esc();
        // Cmd+V 已送出：不等剪貼簿還原（約 300ms）就顯示成功；鎖已放掉。
        send_overlay_for_session(core, session, cancel, "success");
        success_sent.store(true, Ordering::SeqCst);
        Ok(())
    };
    let delivery_id = history::next_delivery_id();
    timings["delivery_id"] = json!(delivery_id);
    // 換回原文與修正學習的欄位擷取同時開始，在 Cmd+V 前才等（與剪貼簿備份、settle 重疊）。
    let captures = PasteCaptures::new(
        (raw != text)
            .then(crate::inject::start_delivery_capture)
            .flatten(),
        crate::edit_learning::start(&text, delivery_id),
    );
    let wait_captures = || captures.wait();
    let inject_started = Instant::now();
    let inject_result = if let Some(epoch) = codex_policy_epoch {
        match crate::codex::with_policy_permit(epoch, || {
            if polish_metadata.codex_policy_epoch.is_some() {
                codex_adoption_policy_is_current(&polish_metadata)?;
            } else if !polish::policy_is_current(&settings, &Settings::load()) {
                return Err("codex_policy_changed".into());
            }
            core.injector
                .inject_after(&text, &wait_captures, &pre_paste_commit)
                .map_err(|error| error.to_string())
        }) {
            Ok(outcome) => Ok(outcome),
            Err(reason)
                if reason == "codex_policy_changed"
                    && crate::SHUTTING_DOWN.load(Ordering::SeqCst) =>
            {
                text = fall_back_to_base(&base_text, &mut polish_metadata);
                Err(anyhow::Error::msg("app_shutting_down"))
            }
            Err(reason) if reason == "codex_policy_changed" => {
                // 撤銷先線性化：Codex text 尚未進剪貼簿，改貼 deterministic
                // 本機 base text；history/pending 也不得保留已撤銷的晚到結果。
                text = fall_back_to_base(&base_text, &mut polish_metadata);
                captures.restart_edit(crate::edit_learning::start(&text, delivery_id));
                core.injector
                    .inject_after(&text, &wait_captures, &pre_paste_commit)
            }
            Err(reason) => Err(anyhow::Error::msg(reason)),
        }
    } else {
        core.injector
            .inject_after(&text, &wait_captures, &pre_paste_commit)
    };
    let (prepared_delivery, learned_edit) = captures.into_ready();
    timings["focus_guard_ms"] = json!(focus_guard_ms.min(u64::MAX as u128) as u64);
    timings["inject_ms"] = json!(inject_started.elapsed().as_millis().min(u64::MAX as u128) as u64);
    let paste_outcome = match inject_result {
        Ok(outcome) => outcome,
        Err(_e) => {
            tracing::error!("paste failed: [details omitted]");
            if !async_feedback_allowed(core, session, cancel) {
                feedback.fill_recording(&mut timings);
                persist(&text, &timings, &polish_metadata, "cancelled", None);
                feedback.finish("cancelled", false);
                return;
            }
            feedback.fill_recording(&mut timings);
            let kept = persist(
                &text,
                &timings,
                &polish_metadata,
                "paste_failed",
                Some("paste_failed"),
            );
            feedback.finish("paste_failed", kept);
            return;
        }
    };
    // 正常情況已在 Cmd+V 後送過；注入器沒經過貼上前確認時才在這裡補送。
    if !success_sent.load(Ordering::SeqCst) {
        send_overlay_for_session(core, session, cancel, "success");
    }
    record_success(&core.successful_pastes);
    if settings.polish_mode() == PolishMode::Intent
        && polish_metadata.outcome != polish::PolishOutcome::Fallback
    {
        if let Some(sink) = core.polished_delivery.lock().unwrap().as_ref() {
            sink(polish_metadata.changed);
        }
    }
    timings["release_to_paste_ms"] =
        json!(release_started.elapsed().as_millis().min(u64::MAX as u128) as u64);
    // 歷史列額外標籤的 key（規則表 B 級）；前端只負責畫。
    let polish_fallback_reason = polish_metadata.fallback_reason;
    timings["notices"] = json!(crate::feedback::history_notices(
        timings["stt_switched_from"].is_string(),
        paste_outcome,
        polish_fallback_reason,
    ));
    feedback.fill_recording(&mut timings);
    crate::stt::retry::with_current_history(feedback.history_generation, || {
        let _ = history::append_entry(
            NewEntry {
                raw: &raw,
                text: &text,
                duration_s: dur,
                status: "pasted",
                timings: Some(timings),
                polish: Some(polish_metadata),
            },
            &history::history_path(),
        );
        // 已回到閒置：下一筆可能先記住了交付，不蓋回較舊的這筆。
        crate::inject::remember_delivery_unless_superseded(
            &core.delivery,
            prepared_delivery,
            crate::inject::DeliveredText {
                raw,
                text,
                id: delivery_id,
            },
        );
    });
    drop(in_flight);
    if let Some(tracker) = learned_edit {
        tracker.finish(true);
    }
    feedback.notice = crate::feedback::post_paste_notice(
        feedback.notice.take(),
        paste_outcome,
        crate::feedback::polish_fallback_notice(polish_fallback_reason),
    );
    feedback.finish("pasted", false);
}

/// 沒有文字的一筆歷史（辨識失敗、取消、沒有辨識出文字）；清除歷史前開始的不寫回。
fn append_textless_entry(
    history_generation: u64,
    duration_s: f64,
    status: &'static str,
    timings: serde_json::Value,
) {
    let _ = crate::stt::retry::with_current_history(history_generation, || {
        history::append_entry(
            NewEntry {
                raw: "",
                text: "",
                duration_s,
                status,
                timings: Some(timings),
                polish: None,
            },
            &history::history_path(),
        )
    });
}

/// 低記憶體機用內建 LLM 整理前要先卸載 STT。這次已取消（Esc 後可能已開始下一段、
/// 正在邊錄邊預載 STT）就不卸載：整理會直接跳過，卸掉只會讓下一段放開後重新載入。
fn builtin_llm_handoff_needed(
    low_memory: bool,
    current: bool,
    builtin_polish: impl FnOnce() -> bool,
) -> bool {
    low_memory && current && builtin_polish()
}

fn dictation_polish_output(outcome: polish::PolishOutcome, base: &str, output: &str) -> String {
    if outcome == polish::PolishOutcome::Fallback {
        base.to_owned()
    } else {
        output.to_owned()
    }
}

fn retain_voice_task_result(
    queue: &Mutex<VecDeque<PendingResult>>,
    delivered: bool,
    result: &str,
    delivery_id: u64,
    reason: &'static str,
) -> bool {
    if delivered || result.is_empty() {
        return false;
    }
    enqueue_pending_result(
        queue,
        PendingResult::new(
            result.to_owned(),
            result.to_owned(),
            reason,
            Some(delivery_id),
        ),
    );
    true
}

fn complete_voice_delivery(
    sm: &Mutex<DictationStateMachine>,
    cancel: &AtomicBool,
    session: u64,
    delivered: bool,
    copy: impl FnOnce() -> anyhow::Result<()>,
    finish: impl FnOnce(bool),
) -> Result<(), &'static str> {
    // 已貼出（或已替換選取）：文字已在欄位裡，之後才按的 Esc 或下一段錄音都不改變這件事，
    // 照實寫歷史、記交付。膠囊與歷史另有 session／清除世代把關（見 `finish`）。
    if delivered {
        finish(false);
        return Ok(());
    }
    let current = |sm: &DictationStateMachine| {
        !crate::SHUTTING_DOWN.load(Ordering::SeqCst)
            && !cancel.load(Ordering::SeqCst)
            && sm.session() == session
            && sm.state() == State::Processing
    };
    if !current(&sm.lock_or_recover()) {
        return Err("cancelled");
    }
    // Copy acquires clipboard before re-entering the session gate, matching inject.
    let copied = copy().is_ok();
    // 重驗完就放掉 gate：`finish` 會寫歷史、送膠囊，`DictationFeedback::finish` 還會
    // 自己鎖 `sm` 核對 session——持鎖呼叫會對同一把鎖上鎖兩次，把處理執行緒與
    // dispatcher 一起卡死（翻譯／改寫失敗時）。一般聽寫的收尾同樣不持鎖。
    if !current(&sm.lock_or_recover()) {
        return Err("cancelled");
    }
    finish(copied);
    Ok(())
}

enum TranslationDeliveryError {
    ConsentChanged,
    PasteFailed,
}

struct TranslationDelivery {
    text: String,
    delivered: bool,
    translation_failed: bool,
    /// 貼出後剪貼簿有沒有還原；沒貼出時為 `Clean`。
    paste_outcome: crate::inject::PasteOutcome,
}

/// 沒有採用譯文時絕不進 injector；只將原文交給歷史與記憶體救援。
fn deliver_translation(
    adopted: Option<String>,
    source: &str,
    inject: impl FnOnce(&str) -> Result<crate::inject::PasteOutcome, TranslationDeliveryError>,
) -> TranslationDelivery {
    let clean = crate::inject::PasteOutcome::Clean;
    let Some(text) = adopted else {
        return TranslationDelivery {
            text: source.to_owned(),
            delivered: false,
            translation_failed: true,
            paste_outcome: clean,
        };
    };
    match inject(&text) {
        Ok(paste_outcome) => TranslationDelivery {
            text,
            delivered: true,
            translation_failed: false,
            paste_outcome,
        },
        Err(TranslationDeliveryError::ConsentChanged) => TranslationDelivery {
            text: source.to_owned(),
            delivered: false,
            translation_failed: true,
            paste_outcome: clean,
        },
        Err(TranslationDeliveryError::PasteFailed) => TranslationDelivery {
            text,
            delivered: false,
            translation_failed: false,
            paste_outcome: clean,
        },
    }
}

/// 翻譯／改寫收尾的膠囊提示。任務失敗：失敗文案在前、辨識換手提示接在後；成功（或沒有
/// 失敗文案）：與一般聽寫相同，換手與「剪貼簿未能還原」依序併成一行。換手提示不能被蓋掉——
/// 執行器已把這段暫停的提示用掉，之後不會再提示。
fn voice_task_notice(
    failover: Option<String>,
    failure: Option<&str>,
    paste_outcome: crate::inject::PasteOutcome,
) -> Option<String> {
    match failure {
        Some(failure) => Some(match failover {
            Some(failover) => format!("{failure}；{failover}"),
            None => failure.to_owned(),
        }),
        None => crate::feedback::post_paste_notice(failover, paste_outcome, None),
    }
}

/// 把錄音與辨識欄位併進語音任務的 timings；同名欄位以語音任務自己的為準。
fn merge_base_timings(timings: &mut serde_json::Value, base: serde_json::Value) {
    if let (Some(map), serde_json::Value::Object(base)) = (timings.as_object_mut(), base) {
        for (key, value) in base {
            map.entry(key).or_insert(value);
        }
    }
}

fn voice_task_failure_notice(
    rewrite: bool,
    fallback: bool,
    delivered: bool,
    copied: bool,
) -> Option<&'static str> {
    if rewrite && fallback {
        Some("改寫失敗，選取文字未變動")
    } else if rewrite && !delivered {
        Some(if copied {
            "選取已變動，結果已複製"
        } else {
            "選取已變動，請到歷史紀錄複製結果"
        })
    } else if !rewrite && fallback {
        Some("翻譯失敗，原文已保留在歷史，可複製")
    } else {
        None
    }
}

/// 語音任務開始時的設定到 `latest` 仍可用：任務仍可走雲端，而且服務網址的 origin 沒變。
fn voice_task_settings_current(initial: &Settings, latest: &Settings, rewrite: bool) -> bool {
    polish::task_cloud_ready(latest, rewrite)
        && polish::endpoint_origin(initial) == polish::endpoint_origin(latest)
}

/// 資料收據用的 AI 整理服務網域（origin 去掉 scheme）；網址無效時為空字串。
fn endpoint_host(settings: &Settings) -> String {
    polish::endpoint_origin(settings)
        .and_then(|origin| origin.split_once("://").map(|(_, host)| host.to_owned()))
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn process_voice_task(
    core: &Arc<Core>,
    session: u64,
    cancel: &Arc<AtomicBool>,
    settings: &Settings,
    task: VoiceTask,
    instruction: &str,
    duration: f64,
    target: Option<&crate::context::PasteTarget>,
    snapshot: Option<&crate::context::ContextSnapshot>,
    feedback: &mut DictationFeedback<'_>,
    // 辨識階段的資料收據（每個實際收到音訊的雲端嘗試各一筆）。
    stt_receipt: Vec<serde_json::Value>,
    // 錄音與辨識欄位（stt_provider、stt_switched_from…），併進歷史 timings；
    // 錄音欄位（recording_id…）在這裡、第一次寫歷史前才補上。
    mut base_timings: serde_json::Value,
) {
    let rewrite = task.kind == VoiceTaskKind::Rewrite;
    let mode = if rewrite { "rewrite" } else { "translate" };
    let surface = snapshot.map(|s| s.surface).unwrap_or_else(|| {
        crate::context::classify_surface("", target.map(|t| t.app_id.as_str()).unwrap_or(""), "")
    });
    send_overlay_for_session(
        core,
        session,
        cancel,
        &crate::overlay_client::processing_stage_command(voice_task_stage(task.kind)),
    );
    let current_settings = Settings::load();
    let cloud_ready = polish::task_cloud_ready(settings, rewrite)
        && voice_task_settings_current(settings, &current_settings, rewrite)
        && async_feedback_allowed(core, session, cancel);
    let generated = if cloud_ready {
        Some(polish::generate_voice_task(
            &current_settings,
            rewrite,
            instruction,
            &task.selected,
            task.target_language,
            surface,
            cancel,
        ))
    } else {
        None
    };
    let http_request_started = generated.as_ref().is_some_and(polish::http_request_started);
    let fallback_detail = generated.as_ref().and_then(polish::http_fallback_detail);
    // A settings or consent change while the request is in flight also prevents adoption.
    let adopted = generated
        .and_then(Result::ok)
        .filter(|_| voice_task_settings_current(settings, &Settings::load(), rewrite));
    let mut fallback = adopted.is_none();
    let mut result = adopted.clone().unwrap_or_default();
    let host = endpoint_host(settings);
    let mut receipt = stt_receipt;
    if http_request_started {
        let fields = if rewrite {
            vec!["instruction", "selected_text"]
        } else {
            vec!["transcript", "app_category"]
        };
        receipt.push(json!({"service":"AI 整理", "host":host, "fields":fields,
            "chars": instruction.chars().count() + if rewrite {task.selected.chars().count()} else {surface.chars().count()},
            "instruction_chars":instruction.chars().count(), "selected_text_chars":if rewrite {task.selected.chars().count()} else {0}, "keyterms":0}));
    }
    let delivery_id = history::next_delivery_id();
    let mut timings = json!({"mode":mode, "target_language":if rewrite {None} else {Some(task.target_language)},
        "data_receipt":receipt, "delivery_id":delivery_id, "fallback":fallback,
        "fallback_detail":fallback_detail});
    feedback.fill_recording(&mut base_timings);
    merge_base_timings(&mut timings, base_timings);
    let history_generation = feedback.history_generation;
    // 交付前取消（Esc、新錄音、結束 App）：比照一般聽寫，結果只進歷史、不貼上、不放待取；
    // 音訊與文字可能已送出，資料收據一定要留下。
    let record_cancelled = |text: &str, timings: &serde_json::Value| {
        record_cancelled_voice_task(
            history_generation,
            instruction,
            text,
            duration,
            timings,
            &history::history_path(),
        )
    };
    if !async_feedback_allowed(core, session, cancel) {
        record_cancelled(&result, &timings);
        feedback.finish("cancelled", false);
        return;
    }
    let mut paste_outcome = crate::inject::PasteOutcome::Clean;
    // Cmd+V 一送出就顯示成功（不等剪貼簿還原）；收尾時已送過就不重送。
    let success_sent = AtomicBool::new(false);
    let delivered = if rewrite {
        if fallback {
            false
        } else {
            let outcome = task
                .rewrite
                .map(|prepared| {
                    prepared.replace(&result, core.injector.clone(), cancel.clone(), || {
                        send_overlay_for_session(core, session, cancel, "success");
                        success_sent.store(true, Ordering::SeqCst);
                    })
                })
                .unwrap_or(crate::inject::RewriteOutcome::SelectionChanged);
            if outcome == crate::inject::RewriteOutcome::Cancelled {
                record_cancelled(&result, &timings);
                feedback.finish("cancelled", false);
                return;
            }
            if let crate::inject::RewriteOutcome::Delivered(outcome) = outcome {
                paste_outcome = outcome;
                true
            } else {
                false
            }
        }
    } else {
        let revoked = AtomicBool::new(false);
        let delivery = deliver_translation(adopted, instruction, |text| {
            // 在 injector 前及真正貼上前都重驗；等待剪貼簿期間撤回也不得貼上。
            let policy_current = || voice_task_settings_current(settings, &Settings::load(), false);
            if !policy_current() {
                return Err(TranslationDeliveryError::ConsentChanged);
            }
            core.injector
                .inject(text, &|paste| {
                    if !policy_current() {
                        revoked.store(true, Ordering::SeqCst);
                        anyhow::bail!("translation consent changed");
                    }
                    anyhow::ensure!(
                        paste_destination_available(crate::context::current_app_id().as_deref()),
                        "paste destination unavailable"
                    );
                    commit_paste_for_session(&core.sm, cancel, session, paste)?;
                    send_overlay_for_session(core, session, cancel, "success");
                    success_sent.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .map_err(|_| {
                    if revoked.load(Ordering::SeqCst) {
                        TranslationDeliveryError::ConsentChanged
                    } else {
                        TranslationDeliveryError::PasteFailed
                    }
                })
        });
        result = delivery.text;
        fallback = delivery.translation_failed;
        paste_outcome = delivery.paste_outcome;
        delivery.delivered
    };
    timings["fallback"] = json!(fallback);
    // 歷史列額外標籤（換手、剪貼簿未還原），與一般聽寫相同。
    timings["notices"] = json!(crate::feedback::history_notices(
        timings["stt_switched_from"].is_string(),
        paste_outcome,
        None,
    ));
    let cancelled_timings = timings.clone();
    // 清除歷史前開始的語音任務：不寫回歷史、待取結果或最後交付。
    let completed = complete_voice_delivery(
        &core.sm,
        cancel,
        session,
        delivered,
        || {
            anyhow::ensure!(rewrite && !fallback, "no clipboard fallback");
            crate::inject::copy_to_clipboard_with_commit(&result, &|copy| {
                commit_paste_for_session(&core.sm, cancel, session, copy)
            })
        },
        |copied| {
            // 改寫退回時選取文字沒變、沒有東西要救，與「貼上失敗」分開（規則表 B 級）。
            let status = if !rewrite && fallback {
                "translate_failed"
            } else if rewrite && fallback {
                "rewrite_failed"
            } else if delivered {
                "pasted"
            } else {
                "paste_failed"
            };
            let recovery = crate::stt::retry::with_current_history(history_generation, || {
                retain_voice_task_result(
                    &core.pending_results,
                    delivered,
                    &result,
                    delivery_id,
                    status,
                )
            })
            .unwrap_or(false);
            if delivered {
                if !success_sent.load(Ordering::SeqCst) {
                    send_overlay_for_session(core, session, cancel, "success");
                }
                record_success(&core.successful_pastes);
                // A new delivery supersedes the previous anchor. This job does not retain
                // selected source text for automatic revert.
                crate::stt::retry::with_current_history(history_generation, || {
                    crate::inject::remember_delivery(
                        &core.delivery,
                        None,
                        crate::inject::DeliveredText {
                            raw: result.clone(),
                            text: result.clone(),
                            id: delivery_id,
                        },
                    )
                });
            }
            let _ = crate::stt::retry::with_current_history(history_generation, || {
                history::append_entry(
                    NewEntry {
                        raw: instruction,
                        text: &result,
                        duration_s: duration,
                        status,
                        timings: Some(timings),
                        polish: None,
                    },
                    &history::history_path(),
                )
            });
            let notice = voice_task_failure_notice(rewrite, fallback, delivered, copied);
            feedback.notice = voice_task_notice(feedback.notice.take(), notice, paste_outcome);
            feedback.finish(status, recovery);
            if let Some(notice) = notice {
                notify_delivery(core, notice);
            }
        },
    );
    if completed.is_err() {
        record_cancelled(&result, &cancelled_timings);
        feedback.finish("cancelled", false);
    }
}

/// 語音任務取消時寫一筆 `cancelled` 歷史（含資料收據）；清除歷史前開始的不寫回。
fn record_cancelled_voice_task(
    history_generation: u64,
    instruction: &str,
    text: &str,
    duration_s: f64,
    timings: &serde_json::Value,
    history_path: &std::path::Path,
) {
    let _ = crate::stt::retry::with_current_history(history_generation, || {
        history::append_entry(
            NewEntry {
                raw: instruction,
                text,
                duration_s,
                status: "cancelled",
                timings: Some(timings.clone()),
                polish: None,
            },
            history_path,
        )
    });
}

/// Esc 丟棄錄音，不啟動 ASR；已送出的雲端請求只能中止等待，無法撤回資料。
fn cancel_recording(core: &Arc<Core>) {
    core.overlay.send("cancel");
    let capture = detach_capture(core, false);
    *core.context_capture.lock().unwrap() = None;
    *core.target_capture.lock().unwrap() = None;
    std::thread::spawn(move || {
        if let Some(handle) = capture {
            let _ = handle.stop_immediately();
        }
    });
}

#[cfg(test)]
mod card_retry_session_tests {
    use super::*;

    #[test]
    fn clearing_history_takes_copy_and_retry_cards_only() {
        let slot = Mutex::new(Some((5, CardAction::CopyPending(9))));
        assert_eq!(take_history_card(&slot), Some(5));
        assert!(slot.lock().unwrap().is_none());
        *slot.lock().unwrap() = Some((
            6,
            CardAction::RetryAudio {
                audio_id: 1,
                provider: "groq".into(),
            },
        ));
        assert_eq!(take_history_card(&slot), Some(6));
        *slot.lock().unwrap() = Some((7, CardAction::OpenMicrophonePrivacy));
        assert_eq!(take_history_card(&slot), None);
        assert!(slot.lock().unwrap().is_some());
    }

    /// 歷史刪掉一筆：待取佇列裡同一筆交付拿掉（⌃⌘V 不會貼出），「複製」卡片若指向它就收起；
    /// 別筆的待取結果與其他卡片不動。
    #[test]
    fn deleting_history_drops_the_matching_pending_result_and_its_copy_card() {
        let pending = |recovery_id, delivery_id| PendingResult {
            recovery_id,
            raw: "原文".into(),
            text: "結果".into(),
            reason: "paste_failed",
            delivery_id,
        };
        let queue = Mutex::new(VecDeque::from([
            pending(1, Some(10)),
            pending(2, Some(20)),
            pending(3, None),
        ]));
        let slot = Mutex::new(Some((5, CardAction::CopyPending(2))));
        // 刪的是別筆：佇列與卡片都不動。
        assert_eq!(discard_pending_for_delivery(&queue, &slot, 99), None);
        assert_eq!(queue.lock().unwrap().len(), 3);
        assert_eq!(discard_pending_for_delivery(&queue, &slot, 10), None);
        assert!(slot.lock().unwrap().is_some());
        assert_eq!(discard_pending_for_delivery(&queue, &slot, 20), Some(5));
        assert!(slot.lock().unwrap().is_none());
        let left: Vec<_> = queue
            .lock()
            .unwrap()
            .iter()
            .map(|result| result.recovery_id)
            .collect();
        assert_eq!(left, [3]);
        // 「重新辨識」卡片沒有文字，不受影響。
        *slot.lock().unwrap() = Some((
            6,
            CardAction::RetryAudio {
                audio_id: 1,
                provider: "groq".into(),
            },
        ));
        queue.lock().unwrap().push_front(pending(4, Some(30)));
        assert_eq!(discard_pending_for_delivery(&queue, &slot, 30), None);
        assert!(slot.lock().unwrap().is_some());
        assert_eq!(queue.lock().unwrap().len(), 1);
    }

    #[test]
    fn retry_capsule_gate_checks_session_and_history_generation() {
        let _serial = crate::stt::retry::CLEAR_TEST_GATE.lock().unwrap();
        let sm = Mutex::new(DictationStateMachine::new());
        // 按下重試當下記錄的場次與清除世代。
        let started = sm.lock().unwrap().session();
        let generation = crate::stt::retry::history_generation();
        assert!(with_retry_capsule(&sm, started, generation, || ()));
        // 按下重試後立刻開始錄音：不可送 processing 蓋掉錄音中的膠囊。
        sm.lock().unwrap().hotkey_down(0.0);
        assert!(!with_retry_capsule(&sm, started, generation, || panic!(
            "touched"
        )));
        sm.lock().unwrap().esc();
        let sm = Mutex::new(DictationStateMachine::new());
        let started = sm.lock().unwrap().session();
        // 重試完成前清除歷史：不可再顯示已刪文字的卡片。
        crate::stt::retry::clear_history(|| Ok::<(), ()>(())).unwrap();
        assert!(!with_retry_capsule(&sm, started, generation, || panic!(
            "touched"
        )));
    }

    #[test]
    fn retry_result_never_touches_a_newer_recording_capsule() {
        let mut sm = DictationStateMachine::new();
        let started = sm.session();
        assert!(idle_in_session(&sm, started));
        // 重試期間開始新錄音：錄音中、處理中、結束後都不可動膠囊。
        sm.hotkey_down(0.0);
        assert!(!idle_in_session(&sm, started));
        sm.hotkey_up(1.0);
        assert!(!idle_in_session(&sm, started));
        let session = sm.session();
        sm.processing_finished(session);
        assert_eq!(sm.state(), State::Idle);
        assert!(!idle_in_session(&sm, started));
    }
}

#[cfg(test)]
mod stt_chain_tests {
    use super::*;

    fn attempt(id: ProviderId, model: &'static str, outcome: &'static str, sent: bool) -> Attempt {
        Attempt {
            id,
            model,
            outcome,
            ms: 1200,
            sent,
        }
    }

    #[test]
    fn legacy_screen_terms_setting_never_sends_screen_candidates() {
        let personal = vec!["ShuoType".to_string()];
        let cloud = vec!["ShuoType".to_string(), "畫面獨有詞".to_string()];
        // 舊設定 elevenlabs_screen_terms=true 已停用（F08）：只送個人詞彙。
        assert_eq!(
            elevenlabs_attempt_terms(&cloud, &personal),
            personal.as_slice()
        );
        // 個人詞彙開關在這次聽寫開始時已關：不多送。
        assert!(elevenlabs_attempt_terms(&[], &personal).is_empty());
    }

    #[test]
    fn cancelled_before_first_attempt_records_selected_cloud_model() {
        let s = Settings {
            raw: serde_json::json!({"stt_models": {"gemini": "gemini-3.5-flash-lite"}})
                .as_object()
                .cloned()
                .unwrap(),
        };
        let (m, fam) = stt_model_and_family(
            ProviderId::Gemini,
            None,
            &s,
            "large-v3-turbo",
            "Whisper".into(),
        );
        assert_eq!(m, s.stt_model(ProviderId::Gemini).unwrap().id);
        assert_ne!(m, "large-v3-turbo");
        assert_eq!(fam, ProviderId::Gemini.info().display_name);
        // 本機與已有模型的情況不變
        let (m, fam) = stt_model_and_family(
            ProviderId::Local,
            None,
            &s,
            "large-v3-turbo",
            "Whisper".into(),
        );
        assert_eq!((m, fam.as_str()), ("large-v3-turbo", "Whisper"));
        let (m, _) = stt_model_and_family(
            ProviderId::ElevenLabs,
            Some("scribe_v2"),
            &s,
            "x",
            "y".into(),
        );
        assert_eq!(m, "scribe_v2");
    }

    #[test]
    fn audio_retained_only_after_a_cloud_attempt() {
        let tried = [attempt(
            ProviderId::ElevenLabs,
            "scribe_v2",
            "transient",
            true,
        )];
        assert!(should_retain_audio(&tried, false, false, false));
        assert!(!should_retain_audio(&tried, true, false, false));
        assert!(!should_retain_audio(&[], false, false, false));
        // 翻譯／改寫辨識失敗：重試做不完任務，不保留、不給重試。
        assert!(!should_retain_audio(&tried, false, false, true));
        assert!(!should_retain_audio(&[], false, true, true));
        // 路線原本是雲端、因暫停改走本機：本機失敗也保留，暫停結束後可重試
        assert!(should_retain_audio(&[], false, true, false));
        assert!(!should_retain_audio(&[], true, true, false));
    }

    #[test]
    fn receipts_cover_every_sent_attempt() {
        let attempts = [
            attempt(ProviderId::ElevenLabs, "scribe_v2", "transient", true),
            attempt(
                ProviderId::Gemini,
                "gemini-3.5-flash-lite",
                "transient",
                false,
            ),
            attempt(ProviderId::Gemini, "gemini-3.5-flash-lite", "ok", true),
        ];
        let r = stt_receipts(&attempts, 1.2, |id, _| {
            usize::from(id == ProviderId::ElevenLabs) * 3
        });
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["host"], "api.elevenlabs.io");
        assert_eq!(r[0]["keyterms"], 3);
        assert_eq!(r[0]["fields"], json!(["audio", "keyterms"]));
        assert_eq!(r[1]["service"], ProviderId::Gemini.info().display_name);
        assert_eq!(r[1]["host"], ProviderId::Gemini.info().host.unwrap());
        // 每筆收據記自己實際送出的模型與語言。
        assert_eq!(r[0]["model"], "scribe_v2");
        assert_eq!(r[0]["stt_language"], "auto");
        assert_eq!(r[1]["model"], "gemini-3.5-flash-lite");
        let switched = stt_receipts(
            &[
                attempt(ProviderId::Deepgram, "nova-3", "empty", true),
                attempt(ProviderId::OpenAI, "gpt-transcribe", "ok", true),
            ],
            1.2,
            |_, _| 0,
        );
        assert_eq!(switched[0]["stt_language"], "multi(zh,en)");
        assert_eq!(switched[1]["stt_language"], "zh+en");
        assert_eq!(switched[1]["model"], "gpt-transcribe");
        // Gemini 不送詞彙清單
        assert_eq!(r[1]["keyterms"], 0);
        assert_eq!(r[1]["fields"], json!(["audio"]));
        // 都沒送出（例如離線）就沒有收據
        assert!(stt_receipts(&attempts[1..2], 1.2, |_, _| 3).is_empty());
        assert!(stt_receipts(&[], 1.2, |_, _| 3).is_empty());
    }

    #[test]
    fn receipts_count_terms_per_service() {
        let attempts = [
            attempt(ProviderId::Groq, "whisper-large-v3", "rate_limited", true),
            attempt(ProviderId::Gemini, "gemini-3.5-flash-lite", "ok", true),
        ];
        let r = stt_receipts(
            &attempts,
            2.0,
            |id, _| {
                if id == ProviderId::Groq {
                    3
                } else {
                    0
                }
            },
        );
        assert_eq!(r[0]["keyterms"], 3);
        assert_eq!(r[1]["keyterms"], 0);
        assert_eq!(r[0]["host"], "api.groq.com");
    }

    #[test]
    fn personal_terms_sent_follows_toggle_model_and_filters() {
        let on = Settings {
            raw: json!({"stt_keyterms": {"deepgram": true, "groq": true, "openai": true}})
                .as_object()
                .cloned()
                .unwrap(),
        };
        let t = |n: usize| (0..n).map(|i| format!("詞{i}")).collect::<Vec<_>>();
        assert_eq!(
            personal_terms_sent(ProviderId::Deepgram, "nova-3", &on, &t(80)),
            50
        );
        assert_eq!(
            personal_terms_sent(ProviderId::OpenAI, "gpt-transcribe", &on, &t(150)),
            100
        );
        // Groq 走 prompt：超過 token 預算時少於全部，且等於 prompt 裡的詞數
        let many = t(150);
        let n = personal_terms_sent(ProviderId::Groq, "whisper-large-v3", &on, &many);
        assert!(n > 0 && n < many.len());
        let prompt = crate::stt::build_initial_prompt(&many).unwrap();
        assert_eq!(n, prompt.trim_end_matches('。').split('、').count());
        // gpt-transcribe 排除含 < > 換行的詞
        let mixed = vec!["好詞".to_string(), "<bad>".to_string(), "a\nb".to_string()];
        assert_eq!(
            personal_terms_sent(ProviderId::OpenAI, "gpt-transcribe", &on, &mixed),
            1
        );
        // 開關關閉、或服務不吃詞彙
        assert_eq!(
            personal_terms_sent(
                ProviderId::Mistral,
                "voxtral-mini-transcribe-latest",
                &on,
                &t(80)
            ),
            0
        );
        assert_eq!(personal_terms_sent(ProviderId::Gemini, "m", &on, &t(80)), 0);
    }

    #[test]
    fn history_fields_for_new_provider() {
        let attempts = [attempt(ProviderId::Deepgram, "nova-3", "ok", true)];
        let counts = SttTermCounts {
            keyterms: 5,
            screen_keyterms: 2,
            prompt_terms: 7,
            context_terms: 9,
            personal: 4,
        };
        let f = stt_history_fields(
            ProviderId::Deepgram,
            "nova-3",
            "Deepgram",
            &attempts,
            true,
            counts,
        );
        assert_eq!(f["stt_provider"], "deepgram");
        assert_eq!(
            f["audio_destination"],
            ProviderId::Deepgram.audio_destination()
        );
        // 收據記實際送出的語言參數，不是籠統的 auto。
        assert_eq!(f["stt_language"], "multi(zh,en)");
        assert_eq!(f["prompt_term_count"], 4);
        assert_eq!(f["context_term_count"], 0);
    }

    #[test]
    fn history_fields_follow_used_provider() {
        let attempts = [
            attempt(ProviderId::ElevenLabs, "scribe_v2", "quota_exhausted", true),
            attempt(ProviderId::Gemini, "gemini-3.5-flash-lite", "ok", true),
        ];
        let counts = SttTermCounts {
            keyterms: 5,
            screen_keyterms: 2,
            prompt_terms: 7,
            context_terms: 9,
            personal: 4,
        };
        let f = stt_history_fields(
            ProviderId::Gemini,
            "gemini-3.5-flash-lite",
            "Gemini",
            &attempts,
            true,
            counts,
        );
        assert_eq!(f["stt_provider"], "gemini");
        assert_eq!(f["stt_model"], "gemini-3.5-flash-lite");
        assert_eq!(
            f["audio_destination"],
            ProviderId::Gemini.audio_destination()
        );
        assert_eq!(f["stt_language"], "auto");
        // 實際用的 Gemini 沒有詞彙偏置：不沿用 ElevenLabs 的詞數
        assert_eq!(f["prompt_term_count"], 0);
        assert_eq!(f["context_term_count"], 0);
        assert_eq!(
            f["stt_attempts"],
            json!([
                {"provider": "elevenlabs", "model": "scribe_v2", "outcome": "quota_exhausted", "ms": 1200},
                {"provider": "gemini", "model": "gemini-3.5-flash-lite", "outcome": "ok", "ms": 1200},
            ])
        );
        // 歷史列「已換手」標籤的依據。
        assert_eq!(f["stt_switched_from"], "elevenlabs");

        let f = stt_history_fields(
            ProviderId::ElevenLabs,
            "scribe_v2",
            "ElevenLabs",
            &[],
            true,
            counts,
        );
        assert_eq!(f["prompt_term_count"], 5);
        assert_eq!(f["context_term_count"], 2);
        assert!(f["stt_switched_from"].is_null());
        assert_eq!(
            f["stt_no_verbatim"],
            ProviderId::ElevenLabs
                .info()
                .capabilities
                .native_filler_removal
        );

        // 雲端都失敗、改用本機
        let f = stt_history_fields(
            ProviderId::Local,
            "large-v3-turbo",
            "Whisper",
            &attempts[..1],
            true,
            counts,
        );
        assert_eq!(f["stt_provider"], "local");
        assert_eq!(f["stt_switched_from"], "elevenlabs");
        assert_eq!(f["stt_language"], "zh");
        assert_eq!(f["stt_no_verbatim"], false);
        assert_eq!(f["prompt_term_count"], 7);
        assert_eq!(f["context_term_count"], 9);
        assert_eq!(f["stt_attempts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn cancellable_sleep_stops_on_cancel() {
        let cancel = AtomicBool::new(true);
        assert!(!cancellable_sleep(Duration::from_secs(5), &cancel));
        let cancel = AtomicBool::new(false);
        assert!(cancellable_sleep(Duration::from_millis(1), &cancel));
    }
}

#[cfg(test)]
mod target_tests {
    #[test]
    fn receipt_records_only_stt_fields_and_counts() {
        use crate::stt::provider::ProviderId;
        assert_eq!(
            super::stt_data_receipt(ProviderId::ElevenLabs, false, 1.2, 3),
            serde_json::json!([])
        );
        // 本機永遠沒有外送收據，即使呼叫端誤傳 sent=true。
        assert_eq!(
            super::stt_data_receipt(ProviderId::Local, true, 1.2, 3),
            serde_json::json!([])
        );
        let receipt = super::stt_data_receipt(ProviderId::ElevenLabs, true, 1.2, 3);
        // 服務名稱與網域沿用泛化前寫死的值。
        assert_eq!(receipt[0]["service"], "ElevenLabs");
        assert_eq!(receipt[0]["host"], "api.elevenlabs.io");
        assert_eq!(receipt[0]["audio_ms"], 1200);
        assert_eq!(receipt[0]["keyterms"], 3);
        assert_eq!(
            receipt[0]["fields"],
            serde_json::json!(["audio", "keyterms"])
        );
        assert!(!receipt.to_string().contains("transcript"));
    }
    #[test]
    fn replay_prefers_pending_recovery_and_keeps_the_delivery_identity() {
        let last = crate::inject::DeliveredText {
            raw: "原文".into(),
            text: "結果".into(),
            id: 8,
        };
        let pending = PendingResult {
            recovery_id: crate::history::next_delivery_id(),
            raw: "救援原文".into(),
            text: "救援结果".into(),
            reason: "paste_failed",
            delivery_id: Some(9),
        };
        let recovered = super::replay_text(Some(pending), Some(last.clone())).unwrap();
        assert_eq!(recovered.id, 9);
        assert_eq!(recovered.text, "救援结果");
        assert_eq!(super::replay_text(None, Some(last)).unwrap().id, 8);
        assert!(super::replay_text(None, None).is_none());
    }

    #[test]
    fn cloud_context_does_not_wait_for_unfinished_capture() {
        let (_sender, receiver) = crossbeam_channel::bounded::<usize>(1);
        let started = std::time::Instant::now();
        assert!(super::recv_before(receiver, super::context_wait_deadline(true)).is_none());
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
        let (sender, receiver) = crossbeam_channel::bounded(1);
        sender.send(42).unwrap();
        assert_eq!(
            super::recv_before(receiver, super::context_wait_deadline(true)),
            Some(42)
        );
    }
    use super::{
        apply_hotkey_transition, begin_model_switch, commit_paste_for_session,
        context_matches_target, enqueue_pending_result, force_stop_session,
        overlay_button_transition, paste_destination_available, record_success,
        replace_engine_atomically, take_session_slot, PendingResult,
    };
    use crate::context::{ContextSnapshot, PasteTarget};
    use crate::state_machine::{DictationStateMachine, SmAction, State};
    use crate::stt::{SttEngine, SttRequest};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct FakeEngine {
        id: &'static str,
        loaded: bool,
        fail_load: bool,
        loads: Arc<AtomicUsize>,
    }

    impl FakeEngine {
        fn boxed(
            id: &'static str,
            loaded: bool,
            fail_load: bool,
            loads: Arc<AtomicUsize>,
        ) -> Box<dyn SttEngine> {
            Box::new(Self {
                id,
                loaded,
                fail_load,
                loads,
            })
        }
    }

    impl SttEngine for FakeEngine {
        fn id(&self) -> &str {
            self.id
        }

        fn is_loaded(&self) -> bool {
            self.loaded
        }

        fn load(&mut self) -> anyhow::Result<()> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            if self.fail_load {
                anyhow::bail!("fake load failed");
            }
            self.loaded = true;
            Ok(())
        }

        fn unload(&mut self) {
            self.loaded = false;
        }

        fn transcribe(&mut self, _req: &SttRequest<'_>) -> anyhow::Result<String> {
            unreachable!("model-swap tests do not transcribe")
        }
    }

    #[test]
    fn esc_is_armed_before_blocking_microphone_initialization() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let ctl = Mutex::new(tx);
        let mut sm = DictationStateMachine::new();
        sm.hotkey_down(1.0);
        super::with_recording_esc(&ctl, || {
            assert!(matches!(rx.try_recv(), Ok(crate::hotkey::Ctl::ArmEsc)));
            // Esc received while the opener is blocked is queued for the dispatcher.
            assert_eq!(sm.esc(), SmAction::CancelRecording);
        });
        assert_eq!(sm.state(), State::Idle);
    }

    #[test]
    fn intent_failure_keeps_personal_dictionary_replacement() {
        let raw = "用 GBT 跑測試";
        let base = crate::textproc::apply_dict(raw, &[("GBT".into(), "GPT".into())]);
        let output =
            super::dictation_polish_output(crate::polish::PolishOutcome::Fallback, &base, raw);
        assert_eq!(output, "用 GPT 跑測試");
    }

    #[test]
    fn shutdown_during_engine_lock_wait_prevents_reload() {
        let loads = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(Mutex::new(FakeEngine::boxed(
            "old",
            false,
            false,
            loads.clone(),
        )));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let guard = engine.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = {
            let engine = engine.clone();
            let flag = shutting_down.clone();
            std::thread::spawn(move || {
                tx.send(()).unwrap();
                super::with_running_engine(&engine, &flag, |eng| eng.load())
            })
        };
        rx.recv().unwrap();
        shutting_down.store(true, Ordering::SeqCst);
        drop(guard);
        assert!(worker.join().unwrap().is_err());
        assert_eq!(loads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn dictation_started_before_history_clear_does_not_write_back() {
        // 只寫暫存目錄：即使 gate 退化，也只會讓測試失敗，不會碰使用者的歷史。
        let _serial = crate::stt::retry::CLEAR_TEST_GATE.lock().unwrap();
        let root =
            std::env::temp_dir().join(format!("shuotype-pre-paste-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("history.jsonl");
        let metadata = crate::polish::PolishMetadata {
            mode: crate::settings::PolishMode::Raw,
            provider: None,
            changed: false,
            outcome: crate::polish::PolishOutcome::Fallback,
            fallback_reason: None,
            fallback_detail: None,
            codex_payload_started: None,
            codex_policy_epoch: None,
            codex_context_used: false,
            http_request_started: false,
        };
        let queue = Mutex::new(VecDeque::new());
        let persist = |generation: u64| {
            super::persist_pre_paste_result(
                &queue,
                "舊文字",
                "舊文字",
                "舊文字",
                1.0,
                "paste_failed",
                &serde_json::json!({}),
                &metadata,
                Some("paste_failed"),
                None,
                generation,
                &path,
            )
        };
        // 清除前開始的聽寫：不寫歷史、不留待取結果，並如實回報沒有可取回的文字。
        let stale = crate::stt::retry::history_generation().wrapping_sub(1);
        assert!(!persist(stale));
        assert!(queue.lock().unwrap().is_empty());
        assert!(!path.exists());
        // 語音任務的待取結果同樣不寫回。
        assert!(!crate::stt::retry::with_current_history(stale, || {
            super::retain_voice_task_result(&queue, false, "舊文字", 7, "paste_failed")
        })
        .unwrap_or(false));
        assert!(queue.lock().unwrap().is_empty());
        // 世代仍有效：照常保留，回報可取回。
        assert!(persist(crate::stt::retry::history_generation()));
        assert_eq!(queue.lock().unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 撤銷後退回本機 base text：metadata 標成退回原文並清掉 Codex 欄位；原因依是否為 Codex 結果。
    #[test]
    fn fall_back_to_base_marks_metadata_and_returns_base_text() {
        use crate::polish::{PolishFallbackReason, PolishOutcome};
        let changed = crate::polish::PolishMetadata {
            mode: crate::settings::PolishMode::Correct,
            provider: None,
            changed: true,
            outcome: PolishOutcome::Changed,
            fallback_reason: None,
            fallback_detail: None,
            codex_payload_started: Some(true),
            codex_policy_epoch: Some(3),
            codex_context_used: true,
            http_request_started: false,
        };
        let mut codex = changed.clone();
        assert_eq!(super::fall_back_to_base("这个", &mut codex), "這個");
        assert!(!codex.changed);
        assert_eq!(codex.outcome, PolishOutcome::Fallback);
        assert_eq!(
            codex.fallback_reason,
            Some(PolishFallbackReason::CodexCancelled)
        );
        assert_eq!(codex.codex_policy_epoch, None);
        assert!(!codex.codex_context_used);
        assert_eq!(codex.codex_payload_started, Some(true));
        let mut http = crate::polish::PolishMetadata {
            codex_policy_epoch: None,
            http_request_started: true,
            ..changed
        };
        super::fall_back_to_base("这个", &mut http);
        assert_eq!(
            http.fallback_reason,
            Some(PolishFallbackReason::CloudConsentRequired)
        );
        assert!(http.http_request_started);
    }

    /// 背景預載拿著引擎鎖載模型時，處理階段要看得出「還在載入」；鎖被解碼佔用則當作已載入。
    #[test]
    fn stage_sees_background_preload_while_it_holds_the_engine_lock() {
        let loads = Arc::new(AtomicUsize::new(0));
        let engine = Mutex::new(FakeEngine::boxed("local", false, false, loads.clone()));
        let loading = AtomicBool::new(false);
        assert!(!super::stt_loaded_for_stage(&engine, &loading));
        {
            let _held = engine.lock().unwrap();
            // 鎖被佔用但不是在載入（例如解碼中）：維持當作已載入。
            assert!(super::stt_loaded_for_stage(&engine, &loading));
            let _preloading = super::ModelSwitchingGuard::new(&loading);
            assert!(!super::stt_loaded_for_stage(&engine, &loading));
        }
        super::load_stt_marked(&engine, &AtomicBool::new(false), &loading).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(!loading.load(Ordering::SeqCst));
        assert!(super::stt_loaded_for_stage(&engine, &loading));
        // 載入失敗也要清旗標。
        let failing = Mutex::new(FakeEngine::boxed("local", false, true, loads));
        assert!(super::load_stt_marked(&failing, &AtomicBool::new(false), &loading).is_err());
        assert!(!loading.load(Ordering::SeqCst));
    }

    #[test]
    fn cancel_during_engine_lock_wait_skips_local_transcription() {
        // 已取消的本機辨識排隊等鎖：拿到鎖後不得載入或辨識（FakeEngine 的
        // transcribe 是 unreachable，被呼叫就會 panic）。
        let loads = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(Mutex::new(FakeEngine::boxed(
            "local",
            false,
            false,
            loads.clone(),
        )));
        let cancel = Arc::new(AtomicBool::new(false));
        let guard = engine.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = {
            let engine = engine.clone();
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                tx.send(()).unwrap();
                let audio = [0.0f32; 160];
                let req = SttRequest {
                    audio: &audio,
                    language: Some("zh"),
                    initial_prompt: None,
                };
                super::transcribe_locally(&engine, &AtomicBool::new(false), &cancel, &req)
                    .map_err(|error| error.to_string())
            })
        };
        rx.recv().unwrap();
        cancel.store(true, Ordering::SeqCst);
        drop(guard);
        assert_eq!(worker.join().unwrap().unwrap_err(), "已取消");
        assert_eq!(loads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn cancel_during_uninterruptible_load_skips_transcription() {
        struct CancelOnLoad(Arc<AtomicBool>);
        impl SttEngine for CancelOnLoad {
            fn id(&self) -> &str {
                "local"
            }
            fn is_loaded(&self) -> bool {
                false
            }
            fn load(&mut self) -> anyhow::Result<()> {
                self.0.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn unload(&mut self) {}
            fn transcribe(&mut self, _req: &SttRequest<'_>) -> anyhow::Result<String> {
                unreachable!("cancelled work must not transcribe")
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let engine: Mutex<Box<dyn SttEngine>> = Mutex::new(Box::new(CancelOnLoad(cancel.clone())));
        let audio = [0.0f32; 160];
        let req = SttRequest {
            audio: &audio,
            language: Some("zh"),
            initial_prompt: None,
        };
        assert!(
            super::transcribe_locally(&engine, &AtomicBool::new(false), &cancel, &req).is_err()
        );
    }

    /// Esc 在本機解碼途中按下：引擎拿到的是這次聽寫的取消旗標，中止後放掉引擎鎖，
    /// 下一段聽寫（或換模型、結束 App）不用等舊的解碼跑完。
    #[test]
    fn cancel_during_local_decode_reaches_engine_and_releases_lock() {
        struct LongDecode;
        impl SttEngine for LongDecode {
            fn id(&self) -> &str {
                "local"
            }
            fn is_loaded(&self) -> bool {
                true
            }
            fn load(&mut self) -> anyhow::Result<()> {
                Ok(())
            }
            fn unload(&mut self) {}
            fn transcribe(&mut self, _req: &SttRequest<'_>) -> anyhow::Result<String> {
                unreachable!("dictation must use the cancellable decode")
            }
            fn transcribe_cancellable(
                &mut self,
                _req: &SttRequest<'_>,
                cancel: &AtomicBool,
            ) -> anyhow::Result<String> {
                let started = std::time::Instant::now();
                while !cancel.load(Ordering::SeqCst) {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "cancel never seen"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
                anyhow::bail!("已取消")
            }
        }
        let engine: Arc<Mutex<Box<dyn SttEngine>>> = Arc::new(Mutex::new(Box::new(LongDecode)));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = {
            let engine = engine.clone();
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                let audio = [0.0f32; 160];
                let req = SttRequest {
                    audio: &audio,
                    language: Some("zh"),
                    initial_prompt: None,
                };
                super::transcribe_locally(&engine, &AtomicBool::new(false), &cancel, &req)
                    .map_err(|error| error.to_string())
            })
        };
        // 解碼已開始（引擎鎖被占住）後才按 Esc。
        let started = std::time::Instant::now();
        while engine.try_lock().is_ok() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(worker.join().unwrap().unwrap_err(), "已取消");
        assert!(engine.try_lock().is_ok());
    }

    /// 雲端都暫停、這次會改走本機時，錄音一開始就要預載本機模型；
    /// 只看使用者排的第一家（`cloud_stt()`）會漏掉，放開後才同步載入、超過 1.5 秒。
    #[test]
    fn preload_follows_effective_route_when_cloud_is_paused() {
        use crate::stt::provider::ProviderId;
        let settings = crate::settings::Settings {
            raw: serde_json::json!({"stt_provider": "elevenlabs", "stt_services": [
                {"id": "elevenlabs", "enabled": true}]})
            .as_object()
            .unwrap()
            .clone(),
        };
        assert!(settings.cloud_stt());
        let health = crate::stt::health::Health::new();
        let now = chrono::Utc::now();
        // 沒暫停：走雲端，不預載本機。
        assert!(!super::local_route_expected(
            &settings,
            &health,
            now,
            &|_| true,
            true
        ));
        let busy = crate::stt::failure::SttFailure {
            http_status: Some(429),
            ..crate::stt::http::failure(crate::stt::failure::FailureKind::RateLimited, "", true)
        };
        let model = settings.stt_model(ProviderId::ElevenLabs).unwrap().id;
        health.record_failure(ProviderId::ElevenLabs, model, &busy, now);
        // 暫停且本機就緒：這次走本機，要預載。
        assert!(super::local_route_expected(
            &settings,
            &health,
            now,
            &|_| true,
            true
        ));
        // 本機未就緒：仍試暫停中的雲端，不預載。
        assert!(!super::local_route_expected(
            &settings,
            &health,
            now,
            &|_| true,
            false
        ));
        // 雲端沒有金鑰或同意：走本機。
        assert!(super::local_route_expected(
            &settings,
            &crate::stt::health::Health::new(),
            now,
            &|_| false,
            true
        ));
    }

    #[test]
    fn cancelled_session_skips_low_memory_stt_unload() {
        assert!(super::builtin_llm_handoff_needed(true, true, || true));
        // 已取消：不卸載 STT，也不必再查整理設定（內建模型校驗可能要 hash）。
        assert!(!super::builtin_llm_handoff_needed(true, false, || {
            panic!("cancelled session must not evaluate polish settings")
        }));
        assert!(!super::builtin_llm_handoff_needed(false, true, || true));
        assert!(!super::builtin_llm_handoff_needed(true, true, || false));
    }

    /// ⌃⌘V／⌃⌘Z 交付最多約一秒：送出端（dispatcher）不能被佔住，工作依按鍵順序執行，
    /// 其中一個 panic 不影響之後的快捷鍵。
    #[test]
    fn delivery_shortcuts_run_in_order_off_the_dispatcher() {
        let tx = super::spawn_ordered_worker();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let dispatcher = std::thread::current().id();
        let first_done = done_tx.clone();
        tx.send(Box::new(move || {
            assert_ne!(std::thread::current().id(), dispatcher);
            // 模擬慢的交付：卡住直到測試放行。
            release_rx.recv().unwrap();
            first_done.send(1).unwrap();
        }))
        .unwrap();
        tx.send(Box::new(|| panic!("one shortcut failed"))).unwrap();
        let second_done = done_tx.clone();
        tx.send(Box::new(move || second_done.send(2).unwrap()))
            .unwrap();
        // 送出端沒有被卡住：工作還沒放行就已回到這裡。
        assert!(done_rx.try_recv().is_err());
        release_tx.send(()).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
    }

    #[test]
    fn shortcut_result_does_not_cover_a_new_recording() {
        let mut sm = DictationStateMachine::new();
        let session = sm.session();
        assert!(super::idle_in_session(&sm, session));
        // 交付期間開始下一段聽寫：膠囊正在錄音，不蓋掉。
        sm.hotkey_down(1.0);
        assert!(!super::idle_in_session(&sm, session));
        sm.esc();
        assert!(!super::idle_in_session(&sm, session));
    }

    fn task_settings() -> crate::settings::Settings {
        crate::settings::Settings { raw: serde_json::json!({"llm_provider":"custom", "llm_base_url":"https://example.com/v1", "llm_polish_model":"model", "local_only":false,
            "cloud_consent_version":crate::settings::CLOUD_CONSENT_VERSION, "cloud_consent_origin":"https://example.com", "intent_consent_version":crate::settings::INTENT_CONSENT_VERSION})
            .as_object().unwrap().clone() }
    }

    #[test]
    fn unready_voice_task_opens_settings_instead_of_recording() {
        let settings = task_settings();
        let mut requests = Vec::new();
        let mut recordings = 0;
        if super::authorize_voice_task_start(&settings, super::VoiceTaskKind::Rewrite, |request| {
            requests.push(request)
        }) {
            recordings += 1;
        }
        assert_eq!(recordings, 0);
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.page, "polish");
        assert_eq!(request.focus_target, "ai");
        assert_eq!(
            request.notice,
            "改寫選取文字需要先開啟「用語音改寫選取的文字」。"
        );
        assert!(super::authorize_voice_task_start(
            &settings,
            super::VoiceTaskKind::Translate,
            |_| panic!("ready task must not navigate")
        ));
        let mut missing = settings;
        missing
            .raw
            .insert("local_only".into(), serde_json::json!(true));
        missing.raw.remove("intent_consent_version");
        assert!(!super::authorize_voice_task_start(
            &missing,
            super::VoiceTaskKind::Translate,
            |request| assert_eq!(request.notice, "翻譯需要先開啟 AI 整理。")
        ));
        assert!(!super::authorize_voice_task_start(
            &missing,
            super::VoiceTaskKind::Rewrite,
            |request| assert_eq!(
                request.notice,
                "改寫選取文字需要先開啟 AI 整理與「用語音改寫選取的文字」。"
            )
        ));
    }

    /// 翻譯／改寫中按 Esc：寫一筆 cancelled（含資料收據）；清除歷史前開始的不寫回。
    #[test]
    fn cancelled_voice_task_keeps_its_data_receipt_in_history() {
        let _serial = crate::stt::retry::CLEAR_TEST_GATE.lock().unwrap();
        let dir = crate::test_support::TempDir::new("shuotype-voice-cancel");
        let path = dir.join("history.jsonl");
        let timings = serde_json::json!({
            "mode": "translate",
            "data_receipt": [{"service": "AI 整理", "fields": ["transcript"]}],
        });
        let stale = crate::stt::retry::history_generation().wrapping_sub(1);
        super::record_cancelled_voice_task(stale, "明天三點開會", "", 1.0, &timings, &path);
        assert!(!path.exists());
        super::record_cancelled_voice_task(
            crate::stt::retry::history_generation(),
            "明天三點開會",
            "Meeting at three tomorrow",
            1.0,
            &timings,
            &path,
        );
        let line = std::fs::read_to_string(&path).unwrap();
        let entry: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(entry["status"], "cancelled");
        assert_eq!(entry["raw"], "明天三點開會");
        assert_eq!(entry["text"], "Meeting at three tomorrow");
        assert_eq!(entry["data_receipt"][0]["service"], "AI 整理");
    }

    /// 翻譯／改寫的歷史列要帶這段錄音與辨識欄位；語音任務自己的欄位不被蓋掉。
    #[test]
    fn voice_task_history_keeps_recording_and_stt_fields() {
        let mut timings = serde_json::json!({"mode": "translate", "fallback": false});
        super::merge_base_timings(
            &mut timings,
            serde_json::json!({
                "recording_id": "rec-1",
                "stt_provider": "groq",
                "stt_switched_from": "elevenlabs",
                "mode": "dictation",
            }),
        );
        assert_eq!(timings["recording_id"], "rec-1");
        assert_eq!(timings["stt_provider"], "groq");
        assert_eq!(timings["stt_switched_from"], "elevenlabs");
        assert_eq!(timings["mode"], "translate");
        assert_eq!(timings["fallback"], false);
    }

    #[test]
    fn failed_translation_skips_injector_and_retains_source_without_history() {
        let calls = AtomicUsize::new(0);
        let delivery = super::deliver_translation(None, "中文原文", |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(crate::inject::PasteOutcome::Clean)
        });
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(!delivery.delivered);
        assert!(delivery.translation_failed);
        assert_eq!(delivery.text, "中文原文");
        let queue = Mutex::new(VecDeque::new());
        assert!(super::retain_voice_task_result(
            &queue,
            false,
            &delivery.text,
            42,
            "translate_failed"
        ));
        let pending = queue.lock().unwrap().front().unwrap().clone();
        assert_eq!(pending.reason, "translate_failed");
        assert_eq!(pending.text, "中文原文");
        assert_eq!(pending.raw, pending.text);
        assert_eq!(
            super::voice_task_failure_notice(false, true, false, false),
            Some("翻譯失敗，原文已保留在歷史，可複製")
        );
    }

    #[test]
    fn translation_success_and_delivery_consent_withdrawal() {
        let success = super::deliver_translation(Some("English".into()), "中文", |text| {
            assert_eq!(text, "English");
            Ok(crate::inject::PasteOutcome::ClipboardNotRestored)
        });
        assert!(success.delivered);
        // 剪貼簿沒還原要帶回來，膠囊才提示。
        assert_eq!(
            success.paste_outcome,
            crate::inject::PasteOutcome::ClipboardNotRestored
        );
        assert!(!success.translation_failed);
        assert_eq!(success.text, "English");
        let revoked = super::deliver_translation(Some("English".into()), "中文", |_| {
            Err(super::TranslationDeliveryError::ConsentChanged)
        });
        assert!(!revoked.delivered);
        assert!(revoked.translation_failed);
        assert_eq!(revoked.text, "中文");
        let paste_failed = super::deliver_translation(Some("English".into()), "中文", |_| {
            Err(super::TranslationDeliveryError::PasteFailed)
        });
        assert!(!paste_failed.delivered);
        assert!(!paste_failed.translation_failed);
        assert_eq!(paste_failed.text, "English");
        assert_eq!(
            paste_failed.paste_outcome,
            crate::inject::PasteOutcome::Clean
        );
    }

    /// 翻譯／改寫收尾不吃掉辨識換手提示與「剪貼簿未能還原」。
    #[test]
    fn voice_task_notice_keeps_failover_and_clipboard_notices() {
        use crate::inject::PasteOutcome::{Clean, ClipboardNotRestored};
        let switched = || Some("ElevenLabs 額度用完，已改用 Groq".to_string());
        assert_eq!(super::voice_task_notice(None, None, Clean), None);
        assert_eq!(
            super::voice_task_notice(switched(), None, Clean).as_deref(),
            Some("ElevenLabs 額度用完，已改用 Groq")
        );
        assert_eq!(
            super::voice_task_notice(None, None, ClipboardNotRestored).as_deref(),
            Some("已貼上；剪貼簿未能還原")
        );
        assert_eq!(
            super::voice_task_notice(switched(), None, ClipboardNotRestored).as_deref(),
            Some("ElevenLabs 額度用完，已改用 Groq；剪貼簿未能還原")
        );
        // 任務失敗：失敗文案在前，換手提示接在後面。
        assert_eq!(
            super::voice_task_notice(switched(), Some("改寫失敗，選取文字未變動"), Clean)
                .as_deref(),
            Some("改寫失敗，選取文字未變動；ElevenLabs 額度用完，已改用 Groq")
        );
        assert_eq!(
            super::voice_task_notice(None, Some("改寫失敗，選取文字未變動"), Clean).as_deref(),
            Some("改寫失敗，選取文字未變動")
        );
    }

    #[test]
    fn failed_voice_delivery_keeps_result_without_selected_source() {
        let queue = Mutex::new(VecDeque::new());
        for (delivered, result) in [
            (false, "翻譯結果"),
            (false, "改寫結果"),
            (false, "複製結果"),
        ] {
            assert!(super::retain_voice_task_result(
                &queue,
                delivered,
                result,
                42,
                "paste_failed"
            ));
            let result = queue.lock().unwrap().front().unwrap().clone();
            assert_eq!(result.raw, result.text);
            assert_eq!(result.delivery_id, Some(42));
        }
        assert_eq!(queue.lock().unwrap().len(), 1);
        assert!(!super::retain_voice_task_result(
            &queue,
            false,
            "",
            43,
            "paste_failed"
        ));
        assert!(!super::retain_voice_task_result(
            &queue,
            true,
            "已貼上",
            44,
            "paste_failed"
        ));
        // 只留最新一則，空字串與已貼上的都不入列。
        assert_eq!(queue.lock().unwrap().len(), 1);
        assert_eq!(queue.lock().unwrap().front().unwrap().text, "複製結果");
    }

    #[test]
    fn rewrite_fallback_does_not_hold_session_while_waiting_for_clipboard() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        machine.esc();
        machine.hotkey_down(3.0);
        machine.hotkey_up(4.0);
        let sm = Arc::new(Mutex::new(machine));
        let clipboard = Arc::new(Mutex::new(()));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (copy_tx, copy_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let old = {
            let sm = sm.clone();
            let clipboard = clipboard.clone();
            std::thread::spawn(move || {
                let _clipboard = clipboard.lock().unwrap();
                held_tx.send(()).unwrap();
                copy_rx.recv().unwrap();
                assert!(super::commit_paste_for_session(
                    &sm,
                    &AtomicBool::new(true),
                    1,
                    &|| Ok(())
                )
                .is_err());
            })
        };
        held_rx.recv().unwrap();
        let current = {
            let sm = sm.clone();
            let clipboard = clipboard.clone();
            std::thread::spawn(move || {
                let cancel = AtomicBool::new(false);
                super::complete_voice_delivery(
                    &sm,
                    &cancel,
                    2,
                    false,
                    || {
                        copy_tx.send(()).unwrap();
                        let _clipboard = clipboard.lock().unwrap();
                        super::commit_paste_for_session(&sm, &cancel, 2, &|| Ok(()))
                    },
                    |copied| {
                        assert!(copied);
                    },
                )
                .unwrap();
                done_tx.send(()).unwrap();
            })
        };
        assert!(
            done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "clipboard/session lock inversion"
        );
        old.join().unwrap();
        current.join().unwrap();
    }

    /// 收尾（`DictationFeedback::finish`）會自己鎖 `sm` 核對 session；翻譯／改寫失敗時
    /// 若仍持有 session gate 就會對同一把鎖上鎖兩次，處理執行緒與 dispatcher 一起卡死。
    #[test]
    fn voice_delivery_finish_runs_outside_the_session_gate() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        let sm = Arc::new(Mutex::new(machine));
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = {
            let sm = sm.clone();
            std::thread::spawn(move || {
                let cancel = AtomicBool::new(false);
                let completed = super::complete_voice_delivery(
                    &sm,
                    &cancel,
                    1,
                    false,
                    || anyhow::bail!("no clipboard fallback"),
                    |_| {
                        // 與 `DictationFeedback::finish` 的失敗分支相同的重驗。
                        assert_eq!(sm.lock().unwrap().session(), 1);
                    },
                );
                done_tx.send(completed.is_ok()).unwrap();
            })
        };
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(2)),
            Ok(true),
            "finish re-entered the session gate"
        );
        worker.join().unwrap();
    }

    #[test]
    fn cancelled_rewrite_cannot_copy_or_notify_old_session() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        let sm = Mutex::new(machine);
        let cancel = AtomicBool::new(false);
        let copies = AtomicUsize::new(0);
        let notices = AtomicUsize::new(0);
        // Cancellation after the last caller check, before the replacement worker.
        cancel.store(true, Ordering::SeqCst);
        assert!(super::complete_voice_delivery(
            &sm,
            &cancel,
            1,
            false,
            || {
                copies.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |_| {
                notices.fetch_add(1, Ordering::SeqCst);
            }
        )
        .is_err());
        cancel.store(false, Ordering::SeqCst);
        sm.lock().unwrap().esc();
        sm.lock().unwrap().hotkey_down(3.0);
        assert!(super::complete_voice_delivery(
            &sm,
            &cancel,
            1,
            false,
            || {
                copies.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |_| {
                notices.fetch_add(1, Ordering::SeqCst);
            }
        )
        .is_err());
        assert_eq!(copies.load(Ordering::SeqCst), 0);
        assert_eq!(notices.load(Ordering::SeqCst), 0);
    }

    /// 譯文已貼出後（等剪貼簿還原那段）才按 Esc、甚至已開始下一段：文字已在欄位裡，
    /// 照實收尾（寫歷史、記交付），不當成取消；也不再走複製備援。
    #[test]
    fn delivered_voice_task_finishes_even_if_esc_lands_after_paste() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        let sm = Mutex::new(machine);
        let cancel = AtomicBool::new(false);
        // Cmd+V 已送出，接著 Esc 取消、又按下一段。
        cancel.store(true, Ordering::SeqCst);
        sm.lock().unwrap().esc();
        sm.lock().unwrap().hotkey_down(3.0);
        let copies = AtomicUsize::new(0);
        let finished = std::cell::Cell::new(None);
        assert!(super::complete_voice_delivery(
            &sm,
            &cancel,
            1,
            true,
            || {
                copies.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |copied| finished.set(Some(copied)),
        )
        .is_ok());
        assert_eq!(finished.get(), Some(false));
        assert_eq!(copies.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn hotkey_pair_during_model_load_is_dropped_instead_of_replayed() {
        let sm = Mutex::new(DictationStateMachine::new());
        let switching = AtomicBool::new(true);

        assert_eq!(
            apply_hotkey_transition(&sm, &switching, crate::hotkey::HotkeyMsg::Down(1.0)),
            SmAction::None
        );
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, crate::hotkey::HotkeyMsg::Up(1.1)),
            SmAction::None
        );
        assert_eq!(sm.lock().unwrap().state(), State::Idle);

        switching.store(false, Ordering::SeqCst);
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, crate::hotkey::HotkeyMsg::Down(2.0)),
            SmAction::StartRecording
        );
    }

    #[test]
    fn stale_overlay_buttons_cannot_stop_or_cancel_new_session() {
        use crate::overlay_client::OverlayButton;
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(1.1);
        machine.esc();
        machine.hotkey_down(2.0);
        machine.hotkey_up(2.1);
        let sm = Mutex::new(machine);
        let switching = AtomicBool::new(false);
        for button in [OverlayButton::Cancel(1), OverlayButton::Done(1)] {
            assert_eq!(
                overlay_button_transition(&sm, &switching, button),
                SmAction::None
            );
            assert_eq!(sm.lock().unwrap().state(), State::Handsfree);
        }
        assert_eq!(
            overlay_button_transition(&sm, &switching, OverlayButton::Done(2)),
            SmAction::StopAndProcess
        );
    }

    #[test]
    fn other_key_while_holding_discards_the_recording_instead_of_handsfree() {
        use crate::hotkey::HotkeyMsg;
        let sm = Mutex::new(DictationStateMachine::new());
        let switching = AtomicBool::new(false);
        // Fn+Delete 快按：Fn 按下 → Delete → Fn 在 tap 門檻內放開。
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, HotkeyMsg::Down(1.0)),
            SmAction::StartRecording
        );
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, HotkeyMsg::Interrupt),
            SmAction::CancelRecording
        );
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, HotkeyMsg::Up(1.1)),
            SmAction::None
        );
        assert_eq!(sm.lock().unwrap().state(), State::Idle);
        // 免持錄音中打字不算中斷。
        apply_hotkey_transition(&sm, &switching, HotkeyMsg::Down(2.0));
        apply_hotkey_transition(&sm, &switching, HotkeyMsg::Up(2.1));
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, HotkeyMsg::Interrupt),
            SmAction::None
        );
        assert_eq!(sm.lock().unwrap().state(), State::Handsfree);
    }

    #[test]
    fn overlay_buttons_act_only_during_handsfree() {
        use crate::overlay_client::OverlayButton;
        let switching = AtomicBool::new(false);
        let handsfree = || {
            let mut machine = DictationStateMachine::new();
            machine.hotkey_down(1.0);
            assert_eq!(machine.hotkey_up(1.1), SmAction::EnterHandsfree);
            Mutex::new(machine)
        };

        let sm = handsfree();
        assert_eq!(
            overlay_button_transition(&sm, &switching, OverlayButton::Cancel(1)),
            SmAction::CancelRecording
        );
        assert_eq!(sm.lock().unwrap().state(), State::Idle);

        let sm = handsfree();
        assert_eq!(
            overlay_button_transition(&sm, &switching, OverlayButton::Done(1)),
            SmAction::StopAndProcess
        );
        // 已在處理中：延遲送到的取消不可變成 Esc 取消處理。
        assert_eq!(
            overlay_button_transition(&sm, &switching, OverlayButton::Cancel(1)),
            SmAction::None
        );
        assert_eq!(sm.lock().unwrap().state(), State::Processing);

        // 按住錄音（非免持）時沒有按鈕，事件一律忽略。
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        let sm = Mutex::new(machine);
        assert_eq!(
            overlay_button_transition(&sm, &switching, OverlayButton::Done(1)),
            SmAction::None
        );
        assert_eq!(sm.lock().unwrap().state(), State::Hold);
    }

    #[test]
    fn failed_switch_while_recording_never_raises_drop_hotkeys_flag() {
        let mut machine = DictationStateMachine::new();
        assert_eq!(machine.hotkey_down(1.0), SmAction::StartRecording);
        let sm = Mutex::new(machine);
        let switching = AtomicBool::new(false);

        assert!(begin_model_switch(&sm, &switching).is_err());
        assert!(!switching.load(Ordering::SeqCst));
        assert_eq!(
            apply_hotkey_transition(&sm, &switching, crate::hotkey::HotkeyMsg::Up(2.0)),
            SmAction::StopAndProcess
        );
    }

    #[test]
    fn model_swap_commits_only_after_candidate_loads() {
        let old_loads = Arc::new(AtomicUsize::new(0));
        let new_loads = Arc::new(AtomicUsize::new(0));
        let committed = AtomicBool::new(false);
        let mut current = FakeEngine::boxed("old", true, false, old_loads.clone());
        let candidate = FakeEngine::boxed("new", false, false, new_loads.clone());

        replace_engine_atomically(&mut current, candidate, || {
            committed.store(true, Ordering::SeqCst);
            Ok(())
        })
        .unwrap();

        assert_eq!(current.id(), "new");
        assert!(current.is_loaded());
        assert!(committed.load(Ordering::SeqCst));
        assert_eq!(new_loads.load(Ordering::SeqCst), 1);
        assert_eq!(old_loads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn model_swap_rolls_back_when_candidate_load_fails() {
        let old_loads = Arc::new(AtomicUsize::new(0));
        let mut current = FakeEngine::boxed("old", true, false, old_loads.clone());
        let candidate = FakeEngine::boxed("new", false, true, Arc::new(AtomicUsize::new(0)));

        let error = replace_engine_atomically(&mut current, candidate, || Ok(())).unwrap_err();

        assert!(error.to_string().contains("新模型載入失敗"));
        assert_eq!(current.id(), "old");
        assert!(current.is_loaded());
        assert_eq!(old_loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn model_swap_rolls_back_when_config_commit_fails() {
        let old_loads = Arc::new(AtomicUsize::new(0));
        let mut current = FakeEngine::boxed("old", true, false, old_loads.clone());
        let candidate = FakeEngine::boxed("new", false, false, Arc::new(AtomicUsize::new(0)));

        let error =
            replace_engine_atomically(&mut current, candidate, || anyhow::bail!("disk full"))
                .unwrap_err();

        assert!(error.to_string().contains("模型設定寫入失敗"));
        assert_eq!(current.id(), "old");
        assert!(current.is_loaded());
        assert_eq!(old_loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn paste_follows_any_current_external_app_without_ax_metadata() {
        assert!(paste_destination_available(Some("com.apple.TextEdit")));
        assert!(paste_destination_available(Some("com.google.Chrome")));
        assert!(paste_destination_available(Some(
            "com.tinyspeck.slackmacgap"
        )));
        assert!(!paste_destination_available(Some(
            "io.github.livejiaquan.shuotype"
        )));
        assert!(!paste_destination_available(None));
    }

    #[test]
    fn dictation_pastes_into_shuotype_only_while_practice_box_is_armed() {
        use crate::practice_target::{PracticeTarget, PRACTICE_TARGET_TTL};
        let shuotype = Some("io.github.livejiaquan.shuotype");
        let practice = PracticeTarget::default();
        let now = std::time::Instant::now();
        assert!(!super::dictation_destination_available(
            shuotype, &practice, now
        ));
        assert!(super::dictation_destination_available(
            Some("com.apple.TextEdit"),
            &practice,
            now
        ));
        practice.set(true, now);
        assert!(super::dictation_destination_available(
            shuotype, &practice, now
        ));
        // 外部 App 不受旗標影響；沒有前景 App 仍不貼。
        assert!(super::dictation_destination_available(
            Some("com.apple.TextEdit"),
            &practice,
            now
        ));
        assert!(!super::dictation_destination_available(
            None, &practice, now
        ));
        assert!(!super::dictation_destination_available(
            shuotype,
            &practice,
            now + PRACTICE_TARGET_TTL + std::time::Duration::from_secs(1)
        ));
        practice.set(true, now);
        practice.set(false, now);
        assert!(!super::dictation_destination_available(
            shuotype, &practice, now
        ));
    }

    #[test]
    fn context_requires_same_window_and_focus_fingerprint() {
        let expected = PasteTarget {
            app_id: "com.tinyspeck.slackmacgap".into(),
            window_hash: [4; 32],
            focus_hash: [5; 32],
        };
        let mut snapshot = ContextSnapshot {
            text: "Visible: 私密頻道".into(),
            app_id: expected.app_id.clone(),
            app_name: "Slack".into(),
            surface: "message",
            cursor_before: String::new(),
            content_text: "私密頻道".into(),
            fields: Default::default(),
            target: expected.clone(),
        };
        assert!(context_matches_target(Some(&expected), &snapshot));
        snapshot.target.focus_hash = [6; 32];
        assert!(!context_matches_target(Some(&expected), &snapshot));
        assert!(!context_matches_target(None, &snapshot));
    }

    #[test]
    fn discard_pending_by_id_preserves_unseen_newer_result() {
        let queue = Mutex::new(VecDeque::new());
        enqueue_pending_result(
            &queue,
            PendingResult::new("A".into(), "A".into(), "paste_failed", None),
        );
        let id = queue.lock().unwrap().front().unwrap().recovery_id;
        enqueue_pending_result(
            &queue,
            PendingResult::new("B".into(), "B".into(), "paste_failed", None),
        );
        // 舊卡片晚到的關閉／複製只認自己的 id，不會收掉較新的一則。
        assert!(!super::discard_pending_result(&queue, id));
        let queue = queue.lock().unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.front().unwrap().text, "B");
        assert_ne!(queue.front().unwrap().recovery_id, id);
        assert!(serde_json::to_value(queue.front().unwrap()).unwrap()["recovery_id"].is_u64());
    }

    #[test]
    fn successful_paste_keeps_older_pending_result() {
        let pending = Mutex::new(VecDeque::from([PendingResult {
            recovery_id: crate::history::next_delivery_id(),
            raw: "原始救援文字".into(),
            text: "尚未取回的救援文字。".into(),
            reason: "paste_failed",
            delivery_id: None,
        }]));
        let successful_pastes = AtomicU64::new(0);

        record_success(&successful_pastes);

        assert_eq!(successful_pastes.load(Ordering::SeqCst), 1);
        let saved = pending.lock().unwrap();
        assert_eq!(saved.front().unwrap().text, "尚未取回的救援文字。");
    }

    #[test]
    fn fixed_settings_only_clear_the_open_settings_card() {
        use super::{take_speech_settings_card, CardAction};
        use crate::stt::provider::ProviderId;
        let card = |provider| CardAction::OpenSpeechSettings {
            notice: "金鑰無效".into(),
            provider,
        };
        let slot = Mutex::new(Some((9, card(Some(ProviderId::ElevenLabs)))));
        // 修好別家：ElevenLabs 的卡片留著。
        assert_eq!(take_speech_settings_card(&slot, ProviderId::Groq), None);
        assert!(slot.lock().unwrap().is_some());
        assert_eq!(
            take_speech_settings_card(&slot, ProviderId::ElevenLabs),
            Some(9)
        );
        assert!(slot.lock().unwrap().is_none());
        assert_eq!(
            take_speech_settings_card(&slot, ProviderId::ElevenLabs),
            None
        );
        // 不知道是哪家的卡片：任一家修好都收起。
        let slot = Mutex::new(Some((9, card(None))));
        assert_eq!(take_speech_settings_card(&slot, ProviderId::Groq), Some(9));

        for action in [
            CardAction::CopyPending(1),
            CardAction::RetryAudio {
                audio_id: 2,
                provider: "gemini".into(),
            },
            CardAction::OpenMicrophonePrivacy,
            CardAction::Dismiss,
        ] {
            let slot = Mutex::new(Some((9, action.clone())));
            assert_eq!(take_speech_settings_card(&slot, ProviderId::Gemini), None);
            assert_eq!(*slot.lock().unwrap(), Some((9, action)));
        }
    }

    #[test]
    fn retry_failure_kind_picks_card_title() {
        for (outcome, title) in [
            (Some("unreachable"), "無法連接到網路"),
            (Some("timeout"), "不穩定的網路連線"),
            (Some("transient"), "不穩定的網路連線"),
            (Some("rate_limited"), "不穩定的網路連線"),
            (Some("rejected"), "發生錯誤"),
            (None, "發生錯誤"),
        ] {
            assert_eq!(super::stt_failure_copy(outcome).0, title);
        }
    }

    #[test]
    fn cards_only_answer_their_own_id_and_copy_the_full_pending_text() {
        let slot = Mutex::new(Some((7, super::CardAction::CopyPending(1))));
        // 舊卡片晚到的點擊不動作，也不清掉目前這張。
        assert_eq!(super::take_card(&slot, 6), None);
        assert!(slot.lock().unwrap().is_some());
        assert_eq!(
            super::take_card(&slot, 7),
            Some(super::CardAction::CopyPending(1))
        );
        assert!(slot.lock().unwrap().is_none());

        let queue = Mutex::new(VecDeque::new());
        enqueue_pending_result(
            &queue,
            PendingResult::new(
                "raw".into(),
                "第一行\n第二行完整文字".into(),
                "focus_changed",
                None,
            ),
        );
        let id = queue.lock().unwrap().front().unwrap().recovery_id;
        let copied = Mutex::new(Vec::<String>::new());
        let copy = |text: &str| {
            copied.lock().unwrap().push(text.to_string());
            Ok(())
        };
        assert!(!super::copy_pending(&queue, id + 1, &copy));
        assert!(copied.lock().unwrap().is_empty());
        // 寫入剪貼簿失敗就保留，讓使用者能再按一次。
        assert!(!super::copy_pending(&queue, id, &|_| anyhow::bail!(
            "no clipboard"
        )));
        assert_eq!(queue.lock().unwrap().len(), 1);
        assert!(super::copy_pending(&queue, id, &copy));
        assert_eq!(
            copied.lock().unwrap().as_slice(),
            ["第一行\n第二行完整文字"]
        );
        assert!(queue.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_results_keep_only_the_newest() {
        let queue = Mutex::new(VecDeque::new());
        for text in ["第一段", "第二段"] {
            enqueue_pending_result(
                &queue,
                PendingResult {
                    recovery_id: crate::history::next_delivery_id(),
                    raw: text.into(),
                    text: text.into(),
                    reason: "focus_changed",
                    delivery_id: None,
                },
            );
        }
        // 「複製最後的轉錄」只留最新一則；較舊的仍在歷史紀錄。
        let saved = queue.lock().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved.front().unwrap().text, "第二段");
    }

    #[test]
    fn stale_session_cannot_take_new_session_slot() {
        let slot = Mutex::new(Some((2_u64, "session-2")));
        assert!(!super::session_slot_matches(&slot, 1));
        assert!(super::session_slot_matches(&slot, 2));
        assert_eq!(take_session_slot(&slot, 1), None);
        assert_eq!(take_session_slot(&slot, 2), Some("session-2"));
        assert!(!super::session_slot_matches(&slot, 2));
        assert!(slot.lock().unwrap().is_none());
    }

    #[test]
    fn stale_watchdog_cannot_stop_new_recording() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.hotkey_down(1.0), SmAction::StartRecording);
        let old_session = sm.session();
        assert_eq!(sm.esc(), SmAction::CancelRecording);
        assert_eq!(sm.hotkey_down(2.0), SmAction::StartRecording);
        assert_ne!(sm.session(), old_session);

        assert_eq!(force_stop_session(&mut sm, old_session), SmAction::None);
        assert_eq!(sm.state(), State::Hold);
    }

    #[test]
    fn recording_clock_counts_down_then_processes_once_for_hold_and_handsfree() {
        for handsfree in [false, true] {
            let mut sm = DictationStateMachine::new();
            sm.hotkey_down(1.0);
            if handsfree {
                sm.hotkey_up(1.1);
            }
            let session = sm.session();
            assert_eq!(
                super::recording_tick(&mut sm, session, Duration::from_secs(479)),
                (SmAction::None, None)
            );
            assert_eq!(
                super::recording_tick(&mut sm, session, Duration::from_secs(480)),
                (SmAction::None, Some("01:00".into()))
            );
            assert_eq!(
                super::recording_tick(&mut sm, session, Duration::from_secs(539)),
                (SmAction::None, Some("00:01".into()))
            );
            assert_eq!(
                super::recording_tick(&mut sm, session, Duration::from_secs(540)),
                (SmAction::StopAndProcess, None)
            );
            assert_eq!(sm.state(), State::Processing);
            assert_eq!(
                super::recording_tick(&mut sm, session, Duration::from_secs(541)),
                (SmAction::None, None)
            );
            assert_eq!(sm.hotkey_up(542.0), SmAction::None);
        }
    }

    #[test]
    fn cancelled_or_stale_clock_cannot_show_countdown_or_stop_new_session() {
        let mut sm = DictationStateMachine::new();
        sm.hotkey_down(1.0);
        let old = sm.session();
        sm.esc();
        assert_eq!(
            super::recording_tick(&mut sm, old, Duration::from_secs(480)),
            (SmAction::None, None)
        );
        sm.hotkey_down(2.0);
        for elapsed in [480, 540] {
            assert_eq!(
                super::recording_tick(&mut sm, old, Duration::from_secs(elapsed)),
                (SmAction::None, None)
            );
        }
        assert_eq!(sm.state(), State::Hold);
    }

    /// Cmd+V 送出後還要等剪貼簿還原（約 300ms）與寫歷史；這段期間按下熱鍵不能被當成
    /// 「處理中請稍候」吞掉，否則使用者接著說的下一句整句遺失。
    #[test]
    fn dictation_paste_returns_to_idle_so_next_press_starts_recording() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        let session = machine.session();
        let sm = Mutex::new(machine);
        let cancel = AtomicBool::new(false);
        let count = AtomicUsize::new(0);
        let in_flight = super::DeliveryInFlight::new(&count);
        super::commit_paste_and_finish_session(&sm, &cancel, session, &in_flight, &|| Ok(()))
            .unwrap();
        assert_eq!(sm.lock().unwrap().state(), State::Idle);
        // 還沒記住這次交付：「貼上上一筆」「換回原文」要看得到標記。
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(
            sm.lock().unwrap().hotkey_down(2.5),
            SmAction::StartRecording
        );
        // 舊處理執行緒稍後的收尾不影響新場次。
        sm.lock().unwrap().processing_finished(session);
        assert_eq!(sm.lock().unwrap().state(), State::Hold);
        drop(in_flight);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn failed_cancelled_or_stale_dictation_paste_keeps_session_state() {
        let mut machine = DictationStateMachine::new();
        machine.hotkey_down(1.0);
        machine.hotkey_up(2.0);
        let session = machine.session();
        let sm = Mutex::new(machine);
        let cancel = AtomicBool::new(false);
        let count = AtomicUsize::new(0);
        let in_flight = super::DeliveryInFlight::new(&count);
        // Cmd+V 失敗：仍在處理中，由 paste_failed 路徑收尾。
        assert!(
            super::commit_paste_and_finish_session(&sm, &cancel, session, &in_flight, &|| {
                anyhow::bail!("paste failed")
            })
            .is_err()
        );
        assert_eq!(sm.lock().unwrap().state(), State::Processing);
        // 舊場次或已取消：不送 Cmd+V，也不動狀態。
        let pasted = AtomicBool::new(false);
        let paste = || {
            pasted.store(true, Ordering::SeqCst);
            Ok(())
        };
        assert!(super::commit_paste_and_finish_session(
            &sm,
            &cancel,
            session + 1,
            &in_flight,
            &paste
        )
        .is_err());
        cancel.store(true, Ordering::SeqCst);
        assert!(
            super::commit_paste_and_finish_session(&sm, &cancel, session, &in_flight, &paste)
                .is_err()
        );
        assert!(!pasted.load(Ordering::SeqCst));
        assert_eq!(sm.lock().unwrap().state(), State::Processing);
        // 沒貼出去就不標記「交付還沒記住」，貼上上一筆照常可用。
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn esc_cannot_interleave_after_commit_gate_before_paste_returns() {
        let mut machine = DictationStateMachine::new();
        assert_eq!(machine.hotkey_down(1.0), SmAction::StartRecording);
        assert_eq!(machine.hotkey_up(2.0), SmAction::StopAndProcess);
        let session = machine.session();
        let sm = Arc::new(Mutex::new(machine));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();

        let paste_sm = sm.clone();
        let paste_cancel = cancel.clone();
        let paste_thread = std::thread::spawn(move || {
            commit_paste_for_session(&paste_sm, &paste_cancel, session, &|| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
        });
        entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();

        let esc_sm = sm.clone();
        let (esc_attempt_tx, esc_attempt_rx) = std::sync::mpsc::channel();
        let (esc_done_tx, esc_done_rx) = std::sync::mpsc::channel();
        let esc_thread = std::thread::spawn(move || {
            esc_attempt_tx.send(()).unwrap();
            let action = esc_sm.lock().unwrap().esc();
            esc_done_tx.send(action).unwrap();
        });
        esc_attempt_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(esc_done_rx.recv_timeout(Duration::from_millis(25)).is_err());

        release_tx.send(()).unwrap();
        paste_thread.join().unwrap().unwrap();
        assert_eq!(
            esc_done_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            SmAction::CancelProcessing
        );
        esc_thread.join().unwrap();
    }
}

#[cfg(test)]
mod capsule_label_tests {
    #[test]
    fn voice_task_kind_follows_the_shortcut() {
        use super::{voice_task_kind, VoiceTaskKind};
        use crate::hotkey::HotkeyMsg;
        assert!(voice_task_kind(HotkeyMsg::RewriteDown(1.0)) == VoiceTaskKind::Rewrite);
        assert!(voice_task_kind(HotkeyMsg::RewriteUp(1.0)) == VoiceTaskKind::Rewrite);
        assert!(voice_task_kind(HotkeyMsg::TranslateDown(1.0)) == VoiceTaskKind::Translate);
        assert!(voice_task_kind(HotkeyMsg::TranslateUp(1.0)) == VoiceTaskKind::Translate);
    }

    /// 只認同一場、同一種任務；檢查不取走任務。
    #[test]
    fn voice_task_slot_matches_session_and_kind_without_taking() {
        use super::{voice_task_matches, VoiceTask, VoiceTaskKind};
        use std::sync::Mutex;
        let slot = Mutex::new(Some((
            3,
            VoiceTask {
                kind: VoiceTaskKind::Rewrite,
                selected: String::new(),
                rewrite: None,
                target_language: "en",
            },
        )));
        assert!(voice_task_matches(&slot, 3, VoiceTaskKind::Rewrite));
        assert!(!voice_task_matches(&slot, 3, VoiceTaskKind::Translate));
        assert!(!voice_task_matches(&slot, 2, VoiceTaskKind::Rewrite));
        assert!(slot.lock().unwrap().is_some());
        assert!(!voice_task_matches(
            &Mutex::new(None),
            3,
            VoiceTaskKind::Rewrite
        ));
    }

    #[test]
    fn stage_text_names_service_and_switch_reason() {
        use super::*;
        use crate::stt::failover::failure_label;
        use crate::stt::failure::FailureKind;
        assert_eq!(
            cloud_stage_text(ProviderId::ElevenLabs, None),
            "ElevenLabs 辨識中…"
        );
        assert_eq!(
            cloud_stage_text(
                ProviderId::Deepgram,
                Some((
                    ProviderId::ElevenLabs,
                    failure_label(FailureKind::QuotaExhausted)
                ))
            ),
            "ElevenLabs 額度用完，改用 Deepgram…"
        );
        // 同一家重試：不寫「Gemini 暫時忙碌，改用 Gemini」。
        assert_eq!(
            cloud_stage_text(
                ProviderId::Gemini,
                Some((ProviderId::Gemini, failure_label(FailureKind::Transient)))
            ),
            "Google Gemini 暫時忙碌，重試中…"
        );
        // 上一家回空字串：原因寫空白，不沿用更早一家的失敗。
        assert_eq!(
            cloud_stage_text(
                ProviderId::Groq,
                Some((ProviderId::Deepgram, EMPTY_STAGE_REASON))
            ),
            "Deepgram 沒有辨識到文字，改用 Groq…"
        );
        assert_eq!(
            unused_attempt_reason(&Ok(" ".into())),
            Some(EMPTY_STAGE_REASON)
        );
        assert_eq!(unused_attempt_reason(&Ok("好".into())), None);
        assert_eq!(empty_transcript_notice(None), None);
        assert_eq!(
            empty_transcript_notice(Some("雲端暫時無法使用，已改用本機".into())).as_deref(),
            Some("沒有辨識出文字；雲端暫時無法使用，已改用本機")
        );
        assert_eq!(local_stage_text(true, false), Some("載入本機模型…"));
        assert_eq!(local_stage_text(false, false), Some("載入本機模型…"));
        assert_eq!(local_stage_text(true, true), Some("改用本機辨識…"));
        assert_eq!(local_stage_text(false, true), None);
    }

    #[test]
    fn taking_longer_delay_grows_with_audio_length() {
        use super::*;
        assert_eq!(taking_longer_after(0.0), Duration::from_secs(6));
        assert_eq!(taking_longer_after(60.0), Duration::from_secs(7));
        assert_eq!(
            taking_longer_text("ElevenLabs 辨識中…"),
            "ElevenLabs 辨識中，比平常久…"
        );
    }

    use super::*;

    #[test]
    fn translate_names_the_target_language_and_rewrite_says_rewrite() {
        assert_eq!(
            voice_task_capsule_label(VoiceTaskKind::Translate, "en"),
            "→ 英文"
        );
        assert_eq!(
            voice_task_capsule_label(VoiceTaskKind::Translate, "zh-CN"),
            "→ 簡體中文"
        );
        assert_eq!(
            voice_task_capsule_label(VoiceTaskKind::Rewrite, "ja"),
            "改寫"
        );
        assert_eq!(voice_task_stage(VoiceTaskKind::Translate), "翻譯中…");
        assert_eq!(voice_task_stage(VoiceTaskKind::Rewrite), "改寫中…");
    }
}

#[cfg(test)]
mod microphone_prompt_tests {
    use super::{microphone_card_copy, CardAction, MicPrompts};

    #[test]
    fn one_microphone_card_at_a_time_in_priority_order() {
        let mut prompts = MicPrompts {
            new_microphone: Some("Rode".into()),
            better_microphone: Some("USB".into()),
            bluetooth: true,
        };
        assert_eq!(
            prompts.take_next(),
            Some(CardAction::NewMicrophone("Rode".into()))
        );
        assert_eq!(
            prompts.take_next(),
            Some(CardAction::BetterMicrophone("USB".into()))
        );
        assert_eq!(
            prompts.take_next(),
            Some(CardAction::OpenMicrophoneSettings)
        );
        assert_eq!(prompts.take_next(), None);
        assert_eq!(prompts, MicPrompts::default());
    }

    #[test]
    fn microphone_cards_use_plain_traditional_chinese_copy() {
        let (title, body, button) =
            microphone_card_copy(&CardAction::NewMicrophone("DJI Mic 2".into())).unwrap();
        assert_eq!(title, "偵測到 DJI Mic 2");
        assert!(body.contains("改用"));
        assert_eq!(button, "改用");
        let (title, body, button) =
            microphone_card_copy(&CardAction::OpenMicrophoneSettings).unwrap();
        assert_eq!(title, "正在使用藍牙麥克風");
        assert_eq!(body, "藍牙麥克風可能較慢、辨識較差，也會讓耳機音質變差。");
        assert_eq!(button, "換麥克風");
        assert!(microphone_card_copy(&CardAction::Dismiss).is_none());
    }
}

#[cfg(test)]
mod silent_microphone_tests {
    use super::{
        change_microphone_ranking, silent_microphone_suggestion, use_microphone_button,
        MicOverride, MicSession,
    };
    use crate::microphone_ranking::{resolve, with_override, MicDevice, MicKind};

    fn dev(name: &str, kind: MicKind) -> MicDevice {
        MicDevice {
            name: name.into(),
            kind,
        }
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn record(ranking: &[&str], devices: &[MicDevice], overridden: bool) -> MicSession {
        let resolution = resolve(&s(ranking), devices, None, || false);
        MicSession {
            session: 7,
            opened: resolution.device.clone(),
            resolution,
            overridden,
        }
    }

    #[test]
    fn silent_card_needs_explicit_choice_current_session_and_alternative() {
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
        ];
        let explicit = record(&["DJI Mic", "auto"], &devices, false);
        assert_eq!(
            silent_microphone_suggestion(Some(&explicit), 7, &devices, &mut || false),
            Some(("DJI Mic".into(), "MacBook 麥克風".into()))
        );
        // 別的場次、沒有紀錄：不出卡。
        assert!(
            silent_microphone_suggestion(Some(&explicit), 8, &devices, &mut || false).is_none()
        );
        assert!(silent_microphone_suggestion(None, 7, &devices, &mut || false).is_none());
        // 自動規則選中：不出卡。
        let auto = record(&["auto", "DJI Mic"], &devices, false);
        assert!(silent_microphone_suggestion(Some(&auto), 7, &devices, &mut || false).is_none());
        // 這次已經是覆寫的替代裝置：不再追問。
        let overridden = record(&["DJI Mic", "auto"], &devices, true);
        assert!(
            silent_microphone_suggestion(Some(&overridden), 7, &devices, &mut || false).is_none()
        );
        // 沒有替代（只剩虛擬裝置）：不出卡。
        let lonely = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("BlackHole", MicKind::Virtual),
        ];
        let explicit = record(&["DJI Mic", "auto"], &lonely, false);
        assert!(silent_microphone_suggestion(Some(&explicit), 7, &lonely, &mut || false).is_none());
    }

    #[test]
    fn override_is_used_once() {
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
        ];
        let ranking = s(&["DJI Mic", "auto"]);
        let mic_override = MicOverride::default();
        mic_override.set("MacBook 麥克風".into());
        // 第一次錄音：取走覆寫，改用替代裝置。
        let normal = resolve(&ranking, &devices, None, || false);
        let (first, overridden) =
            with_override(normal.clone(), &devices, mic_override.take().as_deref());
        assert!(overridden);
        assert_eq!(first.device.as_deref(), Some("MacBook 麥克風"));
        // 第二次：覆寫已用掉，回到排名。
        let (second, overridden) =
            with_override(normal.clone(), &devices, mic_override.take().as_deref());
        assert!(!overridden);
        assert_eq!(second.device.as_deref(), Some("DJI Mic"));
    }

    #[test]
    fn user_ranking_change_clears_override_but_auto_seen_does_not() {
        let dir = crate::test_support::TempDir::new("shuotype-mic-override");
        let path = dir.join("config.json");
        let mic_override = MicOverride::default();
        mic_override.set("MacBook 麥克風".into());
        // 自動記成已見過：不是使用者換麥克風，覆寫留著。
        change_microphone_ranking(&path, None, |ranking| {
            crate::microphone_ranking::mark_seen(ranking, "AirPods")
        })
        .unwrap();
        assert_eq!(mic_override.take().as_deref(), Some("MacBook 麥克風"));
        // 使用者在設定或選單列改排名：清掉覆寫。
        mic_override.set("MacBook 麥克風".into());
        let next = change_microphone_ranking(&path, Some(&mic_override), |ranking| {
            crate::microphone_ranking::promote(ranking, "DJI Mic")
        })
        .unwrap();
        assert_eq!(next[0], "DJI Mic");
        assert_eq!(mic_override.take(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn button_text_fits_card_limit() {
        assert_eq!(
            use_microphone_button("MacBook Air的麥克風"),
            "下一次改用 MacBook Air的麥克風"
        );
        let long = use_microphone_button("一支名字非常非常非常非常長的外接麥克風");
        assert_eq!(long.chars().count(), 24);
        assert!(long.ends_with('…'));
    }
}
