/// 程序收尾旗標：RunEvent::ExitRequested 第一步就設起。所有「背景載入模型」的路徑
/// （STT 預載/回載、LLM 冷生成載入）都必須先看它——否則 exit handler 卸載
/// 完成後，還在等鎖的背景執行緒會把 Metal 模型又載回來，atexit teardown
/// 再度 ggml_abort（review 抓到的競態）。
pub static SHUTTING_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
mod app_menu;
pub mod audio;
pub mod audio_recovery;
pub mod codex;
pub mod context;
mod diagnostics;
pub mod edit_learning;
pub mod feedback;
pub mod hardware;
pub mod history;
pub mod hotkey;
pub mod inject;
pub mod llm;
#[cfg(target_os = "macos")]
mod macos_quit;
mod microphone_candidates;
mod microphone_hint;
pub mod microphone_permission;
mod microphone_ranking;
pub mod models;
pub mod overlay_client;
pub mod pipeline;
pub mod polish;
mod practice_target;
mod private_file;
pub mod recording_feedback;
pub mod recordings;
mod renamed;
pub mod secrets;
pub mod settings;
pub mod state_machine;
pub mod stt;
pub(crate) mod sync_util;
#[cfg(test)]
mod test_support;
pub mod textproc;
pub mod typing_hint;
pub mod typing_hint_keys;
mod typing_hint_monitor;
pub mod update_install;
pub mod updates;

use crate::sync_util::LockRecover;
use std::collections::{hash_map::Entry, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

use crate::audio::CaptureHandle;
use crate::state_machine::State;
use crate::stt::registry;

struct AppState {
    typing_hint: Mutex<Option<typing_hint_monitor::Monitor>>,
    core: Arc<pipeline::Core>,
    /// STT 與 LLM 共用同一下載閘門，避免兩個大型檔案同時通過各自的磁碟預檢。
    download_gate: Arc<Mutex<Option<&'static str>>>,
    downloading: Arc<Mutex<Option<&'static str>>>,
    llm_downloading: Arc<Mutex<Option<&'static str>>>,
    /// 使用者按下取消時設起；下載迴圈在每個 chunk 前檢查。STT 與 LLM 共用一支，
    /// 因為 download_gate 已保證同時只有一個下載在跑。
    download_cancel: Arc<AtomicBool>,
    mic_test: Arc<Mutex<Option<CaptureHandle>>>,
    mic_test_passed: Arc<AtomicBool>,
    mic_test_generation: Arc<AtomicU64>,
    /// 目前這輪收音測試是否持續（選擇麥克風視窗）；背景迴圈每輪讀。
    mic_test_continuous: Arc<AtomicBool>,
    /// Codex 自我測試使用 request-scoped cancel handle；不可碰正式聽寫的全域
    /// policy generation 或 active process group。
    codex_test_cancellations: Arc<Mutex<CodexTestCancellationRegistry>>,
}

const MAX_CODEX_TEST_CANCEL_TOMBSTONES: usize = 128;

enum CodexTestCancellation {
    Active(Arc<AtomicBool>),
    CancelledBeforeStart,
}

#[derive(Default)]
struct CodexTestCancellationRegistry {
    entries: HashMap<u64, CodexTestCancellation>,
    tombstone_order: VecDeque<u64>,
}

fn accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_accessibility_client::accessibility::application_is_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

// ─── 狀態 ─────────────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct Status {
    model_id: String,
    model_label: String,
    model_present: bool,
    stt_ready: bool,
    stt_provider: String,
    stt_label: String,
    /// 這次聽寫實際會先走的路線（`local` 或雲端服務 id）；暫停換手後可能與 `stt_provider` 不同。
    /// 前端判斷資料去向看這個欄位，不看 `stt_label` 的文字。
    stt_effective_route: String,
    /// 第一家失敗時依序可能接手的服務（含本機備援）；隱私揭露用，暫停中的也列入。
    stt_fallbacks: Vec<String>,
    /// 已啟用、已同意且有金鑰的雲端辨識服務，不論是否暫停中。路線暫時改走本機時，
    /// 暫停可能在錄音途中結束、錄完重新規劃後音訊就送到這些服務；隱私文案據此判斷能不能說「不會送出」。
    stt_cloud_allowed: Vec<String>,
    accessibility: bool,
    hotkey_active: bool,
    hotkey_disabled_actions: Vec<hotkey::DisabledAction>,
    /// 排名第一的具名裝置（第一項是「自動」時為 None）；首次設定的下拉選單用。
    input_device: Option<String>,
    default_input: Option<String>,
    input_devices: Vec<String>,
    /// 麥克風排名、目前接上的裝置（含類型）、現在開始錄音會用哪一支。
    microphones: MicrophonesView,
    dictation_state: &'static str,
    context_enabled: bool,
    hotkey: String,
    paste_last_hotkey: String,
    revert_raw_hotkey: String,
    rewrite_hotkey: String,
    translate_hotkey: String,
    target_language: String,
    setup_completed: bool,
    /// 設定檔存在但讀不到：目前是唯讀的保守預設值（不存歷史、不讀畫面），設定也存不進去。
    config_error: bool,
    successful_pastes_this_launch: u64,
    history_enabled: bool,
    typing_speed_cpm: f64,
    history_retention: String,
    mute_while_recording: bool,
    recording_sounds: bool,
    typing_hint_enabled: bool,
    autostart: bool,
    mic_test_passed_this_launch: bool,
    microphone_permission: microphone_permission::MicrophonePermission,
    /// 以下欄位讓首頁不必從 provider 名稱猜測隱私狀態；全部由 runtime gate 推導。
    polish_mode: settings::PolishMode,
    effective_mode: settings::PolishMode,
    llm_provider: String,
    local_only: bool,
    execution_location: polish::ExecutionLocation,
    endpoint_origin: Option<String>,
    blocked_reason: Option<String>,
}

#[tauri::command]
async fn get_status(
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<Status, String> {
    let spec = *state.core.active_model.lock().unwrap();
    let dictation_state = match state.core.sm.lock_or_recover().state() {
        State::Idle => "idle",
        State::Hold | State::Handsfree => "recording",
        State::Processing => "processing",
    };
    let settings = settings::Settings::load();
    // 狀態列顯示實際會先用的服務（已考慮暫停）；`stt_provider` 仍是使用者排的第一家。
    let local_ready = registry::model_is_verified(spec);
    let plan = stt::plan(&settings, chrono::Utc::now(), local_ready);
    let route = plan.route;
    let stt_fallbacks = stt_fallback_labels(
        route,
        plan.chain.iter().map(|candidate| candidate.id),
        local_ready,
    );
    let stt_cloud_allowed =
        stt_cloud_allowed_labels(&settings, &|id| stt::cloud_ready(&settings, id));
    let microphones = microphones_view(state.core.resolve_microphone());
    Ok(Status {
        model_id: spec.id.to_string(),
        model_label: spec.label.to_string(),
        model_present: local_ready,
        stt_ready: match route {
            stt::provider::ProviderId::Local => local_ready,
            cloud => stt::cloud_ready(&settings, cloud),
        },
        stt_provider: settings.stt_route().as_str().into(),
        stt_label: route
            .cloud_label(settings.stt_model_for(route))
            .unwrap_or_else(|| format!("本機 · {}", spec.label)),
        stt_effective_route: route.as_str().into(),
        stt_fallbacks,
        stt_cloud_allowed,
        accessibility: accessibility_trusted(),
        hotkey_active: HOTKEY_ACTIVE.load(Ordering::SeqCst),
        hotkey_disabled_actions: HOTKEY_DISABLED_ACTIONS.lock().unwrap().clone(),
        input_device: microphones
            .ranking
            .first()
            .filter(|item| *item != microphone_ranking::AUTO)
            .cloned(),
        default_input: audio::default_input_name(),
        input_devices: audio::list_input_devices(),
        microphones,
        dictation_state,
        context_enabled: settings.context_enabled(),
        hotkey: settings.hotkey_combo(),
        paste_last_hotkey: settings.action_hotkey("paste_last_hotkey"),
        revert_raw_hotkey: settings.action_hotkey("revert_raw_hotkey"),
        rewrite_hotkey: settings.action_hotkey("rewrite_hotkey"),
        translate_hotkey: settings.action_hotkey("translate_hotkey"),
        target_language: settings.target_language().to_owned(),
        setup_completed: settings.setup_completed(),
        config_error: settings.config_unreadable(),
        successful_pastes_this_launch: state.core.successful_pastes.load(Ordering::SeqCst),
        history_enabled: settings.history_enabled(),
        typing_speed_cpm: settings.typing_speed_cpm(),
        history_retention: settings.history_retention().into(),
        mute_while_recording: settings.mute_while_recording(),
        recording_sounds: settings.recording_sounds(),
        typing_hint_enabled: settings.typing_hint_enabled(),
        autostart: {
            use tauri_plugin_autostart::ManagerExt;
            app.autolaunch().is_enabled().unwrap_or(false)
        },
        mic_test_passed_this_launch: state.mic_test_passed.load(Ordering::SeqCst),
        microphone_permission: microphone_permission::status(),
        polish_mode: settings.polish_mode(),
        effective_mode: polish::effective_mode(&settings),
        llm_provider: settings.llm_provider(),
        local_only: settings.local_only(),
        execution_location: polish::execution_location(&settings),
        endpoint_origin: polish::endpoint_origin(&settings),
        blocked_reason: polish::blocked_reason(&settings).map(str::to_string),
    })
}

// ─── 語音辨識服務清單（設定頁的服務順序） ─────────────────────────────

#[derive(serde::Serialize)]
struct SttServiceView {
    id: &'static str,
    name: &'static str,
    model_label: Option<&'static str>,
    host: Option<&'static str>,
    enabled: bool,
    has_key: bool,
    consented: bool,
    /// 這把金鑰也給 AI 整理用（移除或更換時要提醒）。
    shares_polish_key: bool,
    /// 只有 ElevenLabs 有的選項；其他服務為 None，介面就不顯示。
    no_verbatim: Option<bool>,
    use_keyterms: Option<bool>,
    /// 可選模型；只有一個時介面不顯示模型列。
    models: Vec<SttModelView>,
    /// 目前選用的模型代號。
    selected_model: Option<&'static str>,
    /// 暫停狀態："quota_exhausted" | "busy" | "needs_attention"；沒有暫停為 None。
    health: Option<&'static str>,
    /// 額度恢復時間（ISO 8601 UTC）；只有額度用完時有值。
    health_until: Option<String>,
    /// true＝`health_until` 只是下次試探時間（沒有額度重置依據）；false＝服務的實際重置時間。
    health_retry: bool,
    /// 需要處理的原因："auth" | "permission"。
    health_reason: Option<&'static str>,
    /// 最近查到的剩餘額度；這家不能查或這次執行還沒查過為 None。
    quota: Option<SttQuotaSnapshotView>,
    /// 最近一次查不到額度的原因（例如 "no_permission"：金鑰沒開查詢權限）。
    quota_error: Option<stt::quota::QuotaError>,
}

#[derive(serde::Serialize)]
struct SttQuotaSnapshotView {
    remaining: f64,
    limit: Option<f64>,
    unit: stt::quota::QuotaUnit,
    /// 下次重置（ISO 8601 UTC）；不會自動重置為 None。
    resets_at: Option<String>,
}

#[derive(serde::Serialize)]
struct SttModelView {
    id: &'static str,
    label: &'static str,
    description: &'static str,
    recommended: bool,
    free_quota: Option<SttQuotaView>,
    /// 這台 Mac 最近成功聽寫的辨識耗時中位數；沒用過為 None。準確度尚無評測資料，介面固定顯示「尚未評測」。
    median_ms: Option<u64>,
    samples: usize,
}

#[derive(serde::Serialize)]
struct SttQuotaView {
    level: &'static str,
    source: &'static str,
    warn: bool,
}

/// 從歷史紀錄統計各服務、各模型最近的辨識耗時（只讀時間欄位，不讀文字內容）。
/// 只看最近 500 筆成功貼上的紀錄，讓數字反映目前網路與服務狀況。
fn stt_speed_samples() -> std::collections::HashMap<(String, String), Vec<u64>> {
    stt_speed_samples_from(&history::history_path())
}

/// 歷史預設永久保留、可達數十 MB：只從檔尾讀最後 500 行，不整檔讀進來。
fn stt_speed_samples_from(
    path: &std::path::Path,
) -> std::collections::HashMap<(String, String), Vec<u64>> {
    let mut out: std::collections::HashMap<(String, String), Vec<u64>> = Default::default();
    let Ok(text) = history::read_tail(500, path) else {
        return out;
    };
    for line in text.lines().rev().take(500) {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if entry["status"] != "pasted" {
            continue;
        }
        let t = &entry["timings"];
        if let (Some(p), Some(m), Some(ms)) = (
            t["stt_provider"].as_str(),
            t["stt_model"].as_str(),
            t["stt_ms"].as_u64(),
        ) {
            out.entry((p.to_string(), m.to_string()))
                .or_default()
                .push(ms);
        }
    }
    out
}

fn median(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2
    } else {
        values[mid]
    })
}

#[derive(serde::Serialize)]
struct SttServicesView {
    services: Vec<SttServiceView>,
    /// 「加入雲端服務」面板：每家免費額度、資料用途與官方來源（stt/guide.rs）。
    guide: Vec<GuideView>,
    /// 面板資料最後對照官方頁面的日期（YYYY-MM-DD）。
    guide_verified_on: &'static str,
    /// 目前實際會先用的服務（"local" 或雲端代號）；已考慮暫停狀態。
    active: &'static str,
    /// 使用者是否已確認「失敗時自動換下一個」會把音訊送到其他服務。
    failover_ack: bool,
    last_error: Option<String>,
}

#[derive(serde::Serialize)]
struct GuideRowView {
    label: &'static str,
    value: &'static str,
    warn: bool,
}

#[derive(serde::Serialize)]
struct GuideView {
    id: &'static str,
    name: &'static str,
    free: bool,
    summary: &'static str,
    shared: Option<&'static str>,
    rows: Vec<GuideRowView>,
    /// 官方來源的名稱；開啟時只傳索引，由後端查固定網址。
    sources: Vec<&'static str>,
}

fn guide_views() -> Vec<GuideView> {
    stt::guide::GUIDE
        .iter()
        .map(|g| GuideView {
            id: g.id.as_str(),
            name: g.id.info().display_name,
            free: g.free,
            summary: g.summary,
            shared: g.shared,
            rows: g
                .rows
                .iter()
                .map(|r| GuideRowView {
                    label: r.label,
                    value: r.value,
                    warn: r.warn,
                })
                .collect(),
            sources: g.sources.iter().map(|s| s.label).collect(),
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct SttServiceEntry {
    id: String,
    enabled: bool,
}

/// 先用的服務失敗時，依序可能接手的服務名稱。雲端換手只在候選裡；候選都失敗後
/// 退回本機，所以本機模型就緒時列在最後。暫停中的服務仍列入：暫停結束就可能收到音訊。
fn stt_fallback_labels(
    route: stt::provider::ProviderId,
    chain: impl Iterator<Item = stt::provider::ProviderId>,
    local_ready: bool,
) -> Vec<String> {
    let mut labels: Vec<String> = chain
        .filter(|id| *id != route)
        .map(|id| id.info().display_name.to_string())
        .collect();
    if route.is_cloud() && local_ready {
        labels.push("本機".to_string());
    }
    labels
}

/// 可能收到音訊的雲端服務名稱：換手候選（已啟用、就緒、在確認範圍內），不看暫停。
/// 使用者選本機時為空——這時雲端一律不送。
fn stt_cloud_allowed_labels(
    settings: &settings::Settings,
    ready: &dyn Fn(stt::provider::ProviderId) -> bool,
) -> Vec<String> {
    stt::candidates_with(settings, ready)
        .into_iter()
        .map(|candidate| candidate.id.info().display_name.to_string())
        .collect()
}

fn local_stt_ready(settings: &settings::Settings) -> bool {
    registry::ready_for_route(registry::resolve(&settings.whisper_model()))
}

fn stt_services_view(settings: &settings::Settings) -> SttServicesView {
    stt_services_view_with(
        settings,
        stt::health::global(),
        chrono::Utc::now(),
        &stt::has_key,
        local_stt_ready(settings),
    )
}

/// 健康狀態、時間與金鑰檢查皆由呼叫端注入，方便測試。
fn stt_services_view_with(
    settings: &settings::Settings,
    health: &stt::health::Health,
    now: chrono::DateTime<chrono::Utc>,
    has_key: &dyn Fn(stt::provider::ProviderId) -> bool,
    local_ready: bool,
) -> SttServicesView {
    use stt::failure::FailureKind;
    use stt::health::HealthStatus;
    use stt::provider::ProviderId;
    let ready = |id: ProviderId| settings.stt_consent_for(id) && has_key(id);
    let mut speed = stt_speed_samples();
    let services = settings
        .stt_services()
        .into_iter()
        .map(|(id, enabled)| {
            let info = id.info();
            let selected = settings.stt_model(id);
            let status = selected.and_then(|m| health.status(id, m.id, now));
            let quota_state = health.quota_state(id).map(|q| q.result);
            let snapshot = quota_state.as_ref().and_then(|r| r.as_ref().ok());
            // 暫停到查到的重置時間＝服務的實際重置，不是「再試」。看暫停本身記的旗標，
            // 重開 App（額度快取是空的）或之後查詢失敗都不影響。
            let exact_reset = selected.is_some_and(|m| health.pause_is_exact_reset(id, m.id, now));
            let (health_tag, health_until, health_reason) = match status {
                Some(HealthStatus::QuotaExhausted { until }) => (
                    Some("quota_exhausted"),
                    until.map(|u| u.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                    None,
                ),
                Some(HealthStatus::Busy) => (Some("busy"), None, None),
                Some(HealthStatus::NeedsAttention(kind)) => (
                    Some("needs_attention"),
                    None,
                    Some(if kind == FailureKind::Permission {
                        "permission"
                    } else {
                        "auth"
                    }),
                ),
                None => (None, None, None),
            };
            let models = info
                .models
                .iter()
                .map(|m| {
                    let mut samples = speed
                        .remove(&(id.as_str().to_string(), m.id.to_string()))
                        .unwrap_or_default();
                    SttModelView {
                        id: m.id,
                        label: m.label,
                        description: m.description,
                        recommended: m.recommended,
                        free_quota: m.free_quota.as_ref().map(|q| SttQuotaView {
                            level: q.level,
                            source: q.source,
                            warn: q.warn,
                        }),
                        median_ms: median(&mut samples),
                        samples: samples.len(),
                    }
                })
                .collect();
            SttServiceView {
                id: id.as_str(),
                name: info.display_name,
                model_label: selected.map(|m| m.label),
                models,
                selected_model: selected.map(|m| m.id),
                host: info.host,
                enabled: enabled && ready(id),
                has_key: has_key(id),
                health: health_tag,
                health_until,
                // 沒登記重置方式（None）時暫停期限只是 1 小時後再試，同樣算「再試」。
                health_retry: !exact_reset
                    && matches!(
                        info.quota_reset,
                        Some(stt::provider::QuotaReset::ProbeAfter(_)) | None
                    ),
                health_reason,
                quota: snapshot.map(|s| SttQuotaSnapshotView {
                    remaining: s.remaining,
                    limit: s.limit,
                    unit: s.unit,
                    resets_at: s
                        .resets_at
                        .map(|r| r.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                }),
                quota_error: quota_state.and_then(|r| r.err()),
                consented: settings.stt_consent_for(id),
                shares_polish_key: polish::shares_key_with_polish(id),
                no_verbatim: info
                    .capabilities
                    .native_filler_removal
                    .then(|| settings.stt_no_verbatim()),
                use_keyterms: takes_terms(id).then(|| settings.stt_keyterms_for(id)),
            }
        })
        .collect();
    SttServicesView {
        services,
        guide: guide_views(),
        guide_verified_on: stt::guide::VERIFIED_ON,
        active: stt::effective_route_with(settings, health, now, &ready, local_ready).as_str(),
        failover_ack: settings.stt_failover_ack(),
        last_error: stt::last_error(),
    }
}

/// 雲端服務能不能送字典詞彙（ElevenLabs、Groq、Deepgram、OpenAI、Mistral）。
fn takes_terms(id: stt::provider::ProviderId) -> bool {
    !matches!(
        id.info().capabilities.vocab_bias,
        stt::provider::VocabBias::None | stt::provider::VocabBias::InitialPrompt
    )
}

fn parse_cloud_service(id: &str) -> Result<stt::provider::ProviderId, String> {
    stt::provider::ProviderId::parse(id)
        .filter(|id| id.is_cloud())
        .ok_or_else(|| "未知的辨識服務".to_string())
}

fn invalidate_stt_retries(
    recovery: &audio_recovery::AudioRecovery,
    recordings: &recordings::Recordings,
) {
    recovery.clear();
    recordings.cancel_retry();
}

/// 所有服務設定變更的共同出口：只在閒置時改、寫入設定後依清單重新決定使用哪一家，
/// 每次交易都作廢失敗音訊與重試（包含同一家換模型、金鑰或選項）。
async fn mutate_stt_services(
    core: Arc<pipeline::Core>,
    mutate: impl FnOnce(&settings::Settings) -> Result<Vec<(String, serde_json::Value)>, String>
        + Send
        + 'static,
) -> Result<SttServicesView, String> {
    off_main(move || {
        let gate = core.audio_start_gate.lock().unwrap();
        if core.sm.lock_or_recover().state() != State::Idle {
            return Err("請等這次聽寫結束後再更改辨識服務。".into());
        }
        let before = settings::Settings::load();
        let pairs = mutate(&before)?;
        invalidate_stt_retries(&core.audio_recovery, &core.recordings);
        let (after, pairs, route) = apply_stt_service_change(&before, pairs, stt::has_key);
        save_keys(pairs)?;
        if route != before.stt_route() {
            stt::set_last_error(None);
            if route.is_cloud() {
                core.engine.lock().unwrap().unload();
            }
        }
        // 回傳的清單只是給前端顯示的快照：先放開開麥閘門再組（會讀歷史算速度），
        // 剛改完設定就按熱鍵時不必等它。
        drop(gate);
        Ok(stt_services_view(&after))
    })
    .await?
}

/// 在記憶體套用服務設定的改動，依改動後的清單補上正規化後的清單（含自動補上的使用中服務）
/// 與實際使用的服務。回傳套用後的設定、要一次寫入的全部鍵值與使用的服務：一次寫完就不會
/// 只寫了一半（例如清單已存、使用的服務還停在暫設的本機）。
fn apply_stt_service_change(
    before: &settings::Settings,
    mut pairs: Vec<(String, serde_json::Value)>,
    has_key: impl Fn(stt::provider::ProviderId) -> bool,
) -> (
    settings::Settings,
    Vec<(String, serde_json::Value)>,
    stt::provider::ProviderId,
) {
    let mut after = settings::Settings {
        raw: before.raw.clone(),
    };
    after.raw.extend(pairs.iter().cloned());
    let services = after.stt_services();
    let route = stt::first_ready(&services, |id| after.stt_consent_for(id) && has_key(id));
    let normalized = [
        (
            "stt_services".to_string(),
            settings::stt_services_value(&services),
        ),
        ("stt_provider".to_string(), route.as_str().into()),
    ];
    after.raw.extend(normalized.iter().cloned());
    pairs.extend(normalized);
    (after, pairs, route)
}

/// 讀鑰匙圈（可能停在授權視窗）的指令一律 async＋spawn_blocking：
/// 同步 Tauri 指令跑在主執行緒，等授權時整個主視窗會卡住。
async fn off_main<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())
}

/// 換用語音模型，並在 `swap_model` 的提交步驟把選擇寫進設定（`whisper_model`）。
fn swap_and_save_model(
    core: &pipeline::Core,
    spec: &'static stt::registry::ModelSpec,
) -> Result<(), pipeline::ModelSwapError> {
    core.swap_model(spec, || {
        settings::update_config_key(
            &settings::config_path(),
            "whisper_model",
            serde_json::Value::String(spec.id.to_string()),
        )
    })
}

/// 寫入設定檔的一個鍵（其他鍵保留）；失敗時回給前端顯示的錯誤文字。
fn save_key(key: &str, value: serde_json::Value) -> Result<(), String> {
    settings::update_config_key(&settings::config_path(), key, value).map_err(|e| e.to_string())
}

/// 一次寫入多個設定鍵（同一次寫回，不會留下只改一半的狀態）。
fn save_keys(pairs: Vec<(String, serde_json::Value)>) -> Result<(), String> {
    settings::update_config_keys(&settings::config_path(), pairs).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_stt_services() -> Result<SttServicesView, String> {
    off_main(|| stt_services_view(&settings::Settings::load())).await
}

/// 設定頁打開時更新剩餘額度：只查能查的服務（ElevenLabs、Deepgram），只用這次執行
/// 已讀過的金鑰（不跳鑰匙圈），同一家 10 分鐘內查過就不查。不送音訊、不扣額度。
#[tauri::command]
async fn refresh_stt_quota() -> SttServicesView {
    let settings = settings::Settings::load();
    let ids: Vec<_> = settings
        .stt_services()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| stt::quota::allowed(&settings, *id))
        .collect();
    // 每家送出前 `refresh` 會再確認一次（等前一家時使用者可能已移除這家）。
    for id in ids {
        stt::quota::refresh(id, stt::health::global(), stt::quota::Trigger::Settings).await;
    }
    stt_services_view(&settings::Settings::load())
}

/// 新增、移除、排序與啟用都走這裡：傳入完整清單（不含本機）。
/// 未就緒（缺金鑰或同意）的服務一律存成停用。
#[tauri::command]
async fn update_stt_services(
    services: Vec<SttServiceEntry>,
    state: tauri::State<'_, AppState>,
) -> Result<SttServicesView, String> {
    let core = state.core.clone();
    mutate_stt_services(core, move |current| {
        let mut list = Vec::new();
        let mut removed_consent = Vec::new();
        let previous = current.stt_services();
        for entry in &services {
            let id = parse_cloud_service(&entry.id)?;
            if list.iter().any(|(seen, _)| *seen == id) {
                continue;
            }
            let on = entry.enabled && stt::cloud_ready(current, id);
            // 重新啟用（原本停用、現在啟用）時清掉暫停，讓使用者可立刻再試。
            if on && !previous.iter().any(|(p, was)| *p == id && *was) {
                stt::health::global().clear_provider(id);
            }
            list.push((id, on));
        }
        // 從清單移除的服務一併撤回外送同意；金鑰保留在鑰匙圈，重新加入時仍需再次同意。
        for (id, _) in previous {
            if !list.iter().any(|(kept, _)| *kept == id) {
                removed_consent.push((settings::stt_consent_key(id).to_string(), false.into()));
            }
        }
        let mut pairs = vec![(
            "stt_services".to_string(),
            settings::stt_services_value(&list),
        )];
        // 讓清單成為權威：先把 stt_provider 設為本機，再由共同出口依清單決定。
        pairs.push(("stt_provider".into(), "local".into()));
        pairs.extend(removed_consent);
        Ok(pairs)
    })
    .await
}

/// 使用者確認「失敗時自動換下一個」會把音訊送到其他已同意的服務。
#[tauri::command]
fn ack_stt_failover() -> Result<(), String> {
    save_keys(vec![("stt_failover_ack".into(), true.into())])
}

#[cfg(test)]
mod stt_service_tests {
    use super::*;
    use stt::provider::ProviderId::{ElevenLabs, Gemini};

    /// 速度統計只看最後 500 行；檔案不存在就是沒有資料。
    #[test]
    fn speed_samples_use_only_the_last_500_lines() {
        let dir = crate::test_support::TempDir::new("shuotype-speed");
        let path = dir.join("history.jsonl");
        assert!(stt_speed_samples_from(&path).is_empty());
        let mut content = String::new();
        for i in 0..1200u64 {
            content.push_str(&format!(
                "{{\"status\":\"pasted\",\"timings\":{{\"stt_provider\":\"groq\",\"stt_model\":\"m\",\"stt_ms\":{i}}}}}\n"
            ));
        }
        std::fs::write(&path, content).unwrap();
        let samples = stt_speed_samples_from(&path);
        let ms = &samples[&("groq".to_string(), "m".to_string())];
        assert_eq!(ms.len(), 500);
        assert_eq!((ms[0], ms[499]), (1199, 700));
    }

    fn with(raw: serde_json::Value) -> settings::Settings {
        settings::Settings {
            raw: raw.as_object().cloned().unwrap(),
        }
    }
    fn enabled_of(pairs: &[(String, serde_json::Value)], id: &str) -> bool {
        pairs[0]
            .1
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .unwrap()["enabled"]
            .as_bool()
            .unwrap()
    }

    /// 換了模型才解除「模型無法使用」與收起卡片；選回同一個（含未設定時的推薦模型）不算。
    #[test]
    fn model_selection_reports_change_only_for_a_different_model() {
        let s = with(serde_json::json!({"stt_models": {"groq": "whisper-large-v3-turbo"}}));
        let (_, changed) = stt_model_selection(&s, Gemini, "gemini-3.5-flash-lite").unwrap();
        assert!(!changed, "未設定時用的就是推薦模型");
        let (pairs, changed) = stt_model_selection(&s, Gemini, "gemini-3.8-flash").unwrap();
        assert!(changed);
        assert_eq!(
            pairs,
            vec![(
                "stt_models".to_string(),
                serde_json::json!({"groq": "whisper-large-v3-turbo", "gemini": "gemini-3.8-flash"})
            )]
        );
        let (_, changed) = stt_model_selection(
            &s,
            stt::provider::ProviderId::Groq,
            "whisper-large-v3-turbo",
        )
        .unwrap();
        assert!(!changed);
        assert!(stt_model_selection(&s, Gemini, "not-a-model").is_err());
    }

    #[test]
    fn model_change_holds_retry_gate_through_verification_and_commit() {
        let gate = Mutex::new(());
        let recovery = audio_recovery::AudioRecovery::default();
        let store = recordings::Recordings::new();
        with_stt_model_change(&gate, &recovery, &store, || {
            assert!(
                gate.try_lock().is_err(),
                "retry begin/publication must be excluded until commit"
            );
        });
        assert!(gate.try_lock().is_ok());
    }

    #[test]
    fn recordings_overview_uses_paused_route_for_confirmation() {
        let s = with(
            serde_json::json!({"stt_provider":"gemini", "stt_failover_ack":true,
            "stt_services":[{"id":"gemini","enabled":true},{"id":"elevenlabs","enabled":true}]}),
        );
        let h = stt::health::Health::new();
        let now = chrono::Utc::now();
        h.record_failure(
            Gemini,
            s.stt_model(Gemini).unwrap().id,
            &fail(stt::failure::FailureKind::Auth),
            now,
        );
        assert_eq!(
            stt::effective_route_with(&s, &h, now, &|_| true, true),
            ElevenLabs
        );
        h.record_failure(
            ElevenLabs,
            s.stt_model(ElevenLabs).unwrap().id,
            &fail(stt::failure::FailureKind::Auth),
            now,
        );
        assert_eq!(
            stt::effective_route_with(&s, &h, now, &|_| true, true),
            stt::provider::ProviderId::Local
        );
    }

    #[test]
    fn quick_retry_rejects_route_other_than_confirmed_provider() {
        let s = with(serde_json::json!({"stt_provider":"elevenlabs"}));
        let recovery = audio_recovery::AudioRecovery::default();
        recovery.retain(vec![0.25; 160], vec![], vec![]);
        // 確認提示顯示 Gemini，後端此刻算出 ElevenLabs：拒絕、不開始重試。
        let error = check_recovery_route(&s, ElevenLabs, "gemini", true, &recovery).unwrap_err();
        assert!(error.contains("辨識服務已變更"));
        assert!(!recovery.status().unwrap().running);
        assert!(check_recovery_route(&s, ElevenLabs, "elevenlabs", true, &recovery).is_ok());
    }

    #[test]
    fn quick_retry_allows_local_route_only_when_card_said_local_and_model_ready() {
        use stt::provider::ProviderId::Local;
        let s = with(serde_json::json!({"stt_provider":"local"}));
        let recovery = audio_recovery::AudioRecovery::default();
        recovery.retain(vec![0.25; 160], vec![], vec![]);
        assert!(check_recovery_route(&s, Local, "local", true, &recovery).is_ok());
        assert!(recovery.status().is_some());
        // 卡片寫的是雲端、此刻路線退到本機：不靜默改走本機；雲端路線也不代替本機。
        assert!(check_recovery_route(&s, Local, "gemini", true, &recovery).is_err());
        recovery.retain(vec![0.25; 160], vec![], vec![]);
        let error = check_recovery_route(&s, ElevenLabs, "local", true, &recovery).unwrap_err();
        assert!(error.contains("辨識服務已變更"));
        // 本機模型未就緒：維持錯誤。
        assert!(check_recovery_route(&s, Local, "local", false, &recovery).is_err());
    }

    struct RetryEngine {
        loaded: bool,
        reply: Result<&'static str, &'static str>,
    }
    impl stt::SttEngine for RetryEngine {
        fn id(&self) -> &str {
            "retry-test"
        }
        fn is_loaded(&self) -> bool {
            self.loaded
        }
        fn load(&mut self) -> anyhow::Result<()> {
            self.loaded = true;
            Ok(())
        }
        fn unload(&mut self) {
            self.loaded = false;
        }
        fn transcribe(&mut self, req: &stt::SttRequest) -> anyhow::Result<String> {
            assert_eq!(req.language, Some("zh"));
            assert_eq!(req.initial_prompt, None);
            self.reply
                .map(str::to_string)
                .map_err(|message| anyhow::anyhow!(message))
        }
    }

    #[test]
    fn quick_retry_reports_transcription_failure_kind_only() {
        assert_eq!(retry_failure_outcome("ok"), None);
        assert_eq!(retry_failure_outcome("unreachable"), Some("unreachable"));
        assert_eq!(retry_failure_outcome("timeout"), Some("timeout"));
        // 路線檢查等還沒辨識的失敗沒有類型。
        assert_eq!(
            RetryFailure::from("請等目前聽寫結束後再重試。").outcome,
            None
        );
    }

    #[test]
    fn local_retry_transcribes_without_cloud_receipt() {
        use stt::provider::ProviderId::Local;
        let run = |reply, cancelled| {
            let engine: Mutex<Box<dyn stt::SttEngine>> = Mutex::new(Box::new(RetryEngine {
                loaded: false,
                reply,
            }));
            retry_transcribe_locally(
                &engine,
                &[0.25; 160],
                &AtomicBool::new(cancelled),
                Local,
                "test-model",
            )
        };
        let (result, attempt) = run(Ok("文字"), false);
        assert_eq!(result.unwrap(), "文字");
        assert_eq!(
            (attempt.id, attempt.model, attempt.outcome, attempt.sent),
            (Local, "test-model", "ok", false)
        );
        let (result, attempt) = run(Err("模型失敗"), false);
        assert!(result.is_err());
        assert_eq!((attempt.outcome, attempt.sent), ("rejected", false));
        let (result, attempt) = run(Ok("不該用到"), true);
        assert!(result.is_err());
        assert_eq!((attempt.outcome, attempt.sent), ("cancelled", false));
    }

    #[test]
    fn same_provider_settings_change_cancels_both_retry_tokens() {
        let recovery = audio_recovery::AudioRecovery::default();
        recovery.retain(vec![0.25; 160], vec![], vec![]);
        let job = recovery.begin(recovery.status().unwrap().id).unwrap();
        let store = recordings::Recordings::new();
        let id = store
            .save(&[0.25; 160], "gemini", &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        let history_job = store.begin(&id, 7).unwrap();
        invalidate_stt_retries(&recovery, &store);
        assert!(job.cancel.load(Ordering::SeqCst));
        assert!(history_job.cancel.load(Ordering::SeqCst));
        assert!(history_job
            .publish::<()>(|| panic!("stale history result"))
            .is_err());
        assert!(!recovery.finish(job.id, || panic!("stale text")));
        store.delete(&id).unwrap();
    }

    #[test]
    fn auto_enable_only_on_transition_and_disables_when_not_ready() {
        let s = with(serde_json::json!({"stt_services": [
            {"id": "elevenlabs", "enabled": true}, {"id": "gemini", "enabled": false}]}));
        // 剛變成就緒 → 啟用
        assert!(enabled_of(&auto_enable(&s, Gemini, false, true), "gemini"));
        // 原本就就緒、使用者關掉了 → 更換金鑰不擅自重開
        assert!(!enabled_of(&auto_enable(&s, Gemini, true, true), "gemini"));
        // 不再就緒（撤回同意或移除金鑰）→ 停用
        assert!(!enabled_of(
            &auto_enable(&s, ElevenLabs, true, false),
            "elevenlabs"
        ));
        // 其他服務不受影響
        assert!(enabled_of(
            &auto_enable(&s, Gemini, false, true),
            "elevenlabs"
        ));
    }

    #[test]
    fn cloud_allowed_lists_paused_services_even_when_route_falls_back_to_local() {
        let s = with(
            serde_json::json!({"stt_provider":"gemini", "stt_failover_ack":true,
            "stt_services":[{"id":"gemini","enabled":true},{"id":"elevenlabs","enabled":true},{"id":"groq","enabled":false}]}),
        );
        let h = stt::health::Health::new();
        let now = chrono::Utc::now();
        for (id, model) in [
            (Gemini, s.stt_model(Gemini).unwrap().id),
            (ElevenLabs, s.stt_model(ElevenLabs).unwrap().id),
        ] {
            h.record_failure(
                id,
                model,
                &fail(stt::failure::FailureKind::QuotaExhausted),
                now,
            );
        }
        // 兩家都暫停、本機就緒：這次先走本機，但暫停結束後仍可能送出。
        let plan = stt::plan_with(&s, &h, now, &|_| true, true);
        assert_eq!(plan.route, stt::provider::ProviderId::Local);
        assert!(plan.chain.is_empty());
        assert_eq!(
            stt_cloud_allowed_labels(&s, &|_| true),
            vec!["Google Gemini", "ElevenLabs"]
        );
        // 沒同意或沒金鑰的不列；未確認換手時只列第一家。
        assert_eq!(
            stt_cloud_allowed_labels(&s, &|id| id == ElevenLabs),
            vec!["ElevenLabs"]
        );
        let unacked = with(
            serde_json::json!({"stt_provider":"gemini", "stt_failover_ack":false,
            "stt_services":[{"id":"gemini","enabled":true},{"id":"elevenlabs","enabled":true}]}),
        );
        assert_eq!(
            stt_cloud_allowed_labels(&unacked, &|_| true),
            vec!["Google Gemini"]
        );
        // 使用者選本機：雲端一律不送。
        let local = with(
            serde_json::json!({"stt_provider":"local", "stt_failover_ack":true,
            "stt_services":[{"id":"gemini","enabled":true}]}),
        );
        assert!(stt_cloud_allowed_labels(&local, &|_| true).is_empty());
    }

    fn fail(kind: stt::failure::FailureKind) -> stt::failure::SttFailure {
        crate::stt::http::failure(kind, "", true)
    }

    #[test]
    fn view_reports_health_for_paused_model() {
        use stt::failure::FailureKind;
        let now = chrono::Utc::now();
        let s = with(
            serde_json::json!({"stt_provider": "gemini", "elevenlabs_consent": true,
            "gemini_stt_consent": true, "stt_failover_ack": false, "stt_services": [
            {"id": "gemini", "enabled": true}, {"id": "elevenlabs", "enabled": true}]}),
        );
        let health = stt::health::Health::new();
        let model = s.stt_model(Gemini).unwrap().id;
        health.record_failure(Gemini, model, &fail(FailureKind::QuotaExhausted), now);
        health.record_failure(
            ElevenLabs,
            s.stt_model(ElevenLabs).unwrap().id,
            &fail(FailureKind::Auth),
            now,
        );
        let view = stt_services_view_with(&s, &health, now, &|_| true, true);
        let g = view.services.iter().find(|v| v.id == "gemini").unwrap();
        assert_eq!(g.health, Some("quota_exhausted"));
        assert!(g.health_until.as_deref().is_some_and(|u| u.ends_with('Z')));
        let e = view.services.iter().find(|v| v.id == "elevenlabs").unwrap();
        assert_eq!(e.health, Some("needs_attention"));
        assert_eq!(e.health_reason, Some("auth"));
        assert!(!view.failover_ack);
        // 兩家皆暫停（或僅第一家候選暫停）→ 實際使用本機
        assert_eq!(view.active, "local");
    }

    #[test]
    fn quota_view_tells_reset_from_retry() {
        use stt::failure::FailureKind;
        let now = chrono::Utc::now();
        let s = with(
            serde_json::json!({"stt_provider": "gemini", "gemini_stt_consent": true,
            "groq_stt_consent": true, "stt_services": [
            {"id": "gemini", "enabled": true}, {"id": "groq", "enabled": true}]}),
        );
        let health = stt::health::Health::new();
        for id in [Gemini, stt::provider::ProviderId::Groq] {
            let model = s.stt_model(id).unwrap().id;
            health.record_failure(id, model, &fail(FailureKind::QuotaExhausted), now);
        }
        let view = stt_services_view_with(&s, &health, now, &|_| true, true);
        let of = |n: &str| view.services.iter().find(|v| v.id == n).unwrap();
        // Gemini 每日重置（真的重置時間）；Groq 只是探測間隔（再試時間）。
        assert!(!of("gemini").health_retry);
        assert!(of("groq").health_retry);
        assert!(of("groq").health_until.is_some());
    }

    #[test]
    fn view_without_pause_has_no_health_and_active_is_first() {
        let now = chrono::Utc::now();
        let s = with(
            serde_json::json!({"stt_provider": "elevenlabs", "elevenlabs_consent": true,
            "stt_services": [{"id": "elevenlabs", "enabled": true}]}),
        );
        let view = stt_services_view_with(&s, &stt::health::Health::new(), now, &|_| true, true);
        assert!(view.services[0].health.is_none());
        assert_eq!(view.active, "elevenlabs");
        assert!(view.failover_ack);
    }

    #[test]
    fn keyterm_option_is_per_service() {
        use stt::provider::ProviderId::{Groq, OpenAI};
        let s = with(
            serde_json::json!({"stt_keyterms": {"openai": false, "mistral": true},
            "elevenlabs_keyterms": true}),
        );
        // 只改 groq：其他服務既有項目原樣保留
        let merged = s.stt_keyterms_with(Groq, true);
        assert_eq!(
            merged,
            serde_json::json!({"openai": false, "mistral": true, "groq": true})
        );
        let after = with(serde_json::json!({"stt_keyterms": merged, "elevenlabs_keyterms": true}));
        assert!(after.stt_keyterms_for(Groq));
        assert!(!after.stt_keyterms_for(OpenAI));
        assert!(after.stt_keyterms());
        // 原本沒有物件時也能建立
        assert_eq!(
            with(serde_json::json!({})).stt_keyterms_with(Groq, true),
            serde_json::json!({"groq": true})
        );
    }

    #[test]
    fn view_exposes_keyterms_for_new_services_not_gemini() {
        let now = chrono::Utc::now();
        let s = with(serde_json::json!({"stt_keyterms": {"groq": true},
            "stt_services": [{"id": "groq", "enabled": true}, {"id": "gemini", "enabled": true},
            {"id": "deepgram", "enabled": true}, {"id": "elevenlabs", "enabled": true}]}));
        let view = stt_services_view_with(&s, &stt::health::Health::new(), now, &|_| true, true);
        let find = |id: &str| view.services.iter().find(|v| v.id == id).unwrap();
        assert_eq!(find("groq").use_keyterms, Some(true));
        assert_eq!(find("deepgram").use_keyterms, Some(false));
        assert_eq!(find("elevenlabs").use_keyterms, Some(false));
        assert_eq!(find("gemini").use_keyterms, None);
        assert_eq!(find("groq").no_verbatim, None);
    }

    #[test]
    fn key_change_clears_needs_attention() {
        use stt::failure::FailureKind;
        let now = chrono::Utc::now();
        let health = stt::health::Health::new();
        health.record_failure(Gemini, "m", &fail(FailureKind::Auth), now);
        assert!(health.status(Gemini, "m", now).is_some());
        health.clear_provider(Gemini);
        assert!(health.status(Gemini, "m", now).is_none());
    }

    #[test]
    fn service_change_is_written_once_together_with_the_route_it_implies() {
        use stt::provider::ProviderId::Groq;
        let dir = crate::test_support::TempDir::new("shuotype-stt-change");
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            r#"{"stt_provider":"gemini","gemini_stt_consent":true,"groq_stt_consent":true,
            "stt_services":[{"id":"gemini","enabled":true},{"id":"groq","enabled":true}]}"#,
        )
        .unwrap();
        let before = settings::Settings::from_path(&path);
        // 同 update_stt_services：移除 Gemini（撤回同意）並暫設本機，由清單決定使用哪一家。
        let pairs = vec![
            (
                "stt_services".to_string(),
                settings::stt_services_value(&[(Groq, true)]),
            ),
            ("stt_provider".to_string(), "local".into()),
            ("gemini_stt_consent".to_string(), false.into()),
        ];
        let (after, pairs, route) = apply_stt_service_change(&before, pairs, |_| true);
        assert_eq!(route, Groq);
        settings::update_config_keys(&path, pairs).unwrap();
        let saved = settings::Settings::from_path(&path);
        assert_eq!(saved.stt_route(), Groq);
        assert_eq!(saved.stt_services(), vec![(Groq, true)]);
        assert!(!saved.stt_consent_for(Gemini));
        // 回傳給前端的快照與存檔一致。
        assert_eq!(after.stt_route(), saved.stt_route());
        assert_eq!(after.stt_services(), saved.stt_services());
        // 沒有金鑰：退回本機。
        let (_, _, route) = apply_stt_service_change(&saved, Vec::new(), |_| false);
        assert_eq!(route, stt::provider::ProviderId::Local);
    }

    #[test]
    fn median_handles_odd_even_and_empty() {
        assert_eq!(median(&mut []), None);
        assert_eq!(median(&mut [3000, 1000, 2000]), Some(2000));
        assert_eq!(median(&mut [4000, 1000, 2000, 3000]), Some(2500));
    }

    #[test]
    fn only_cloud_services_are_accepted() {
        assert!(parse_cloud_service("gemini").is_ok());
        assert!(parse_cloud_service("elevenlabs").is_ok());
        assert!(parse_cloud_service("local").is_err());
        assert!(parse_cloud_service("https://evil.example").is_err());
        assert_eq!(settings::stt_consent_key(Gemini), "gemini_stt_consent");
        assert_eq!(settings::stt_consent_key(ElevenLabs), "elevenlabs_consent");
        for (id, key) in [
            ("groq", "groq_stt_consent"),
            ("deepgram", "deepgram_stt_consent"),
            ("openai", "openai_stt_consent"),
            ("mistral", "mistral_stt_consent"),
        ] {
            assert_eq!(
                settings::stt_consent_key(parse_cloud_service(id).unwrap()),
                key
            );
        }
    }
}

/// 儲存或移除（空字串）金鑰；移除時順便停用該服務。
#[tauri::command]
async fn set_stt_service_key(
    id: String,
    key: String,
    state: tauri::State<'_, AppState>,
) -> Result<SttServicesView, String> {
    let core = state.core.clone();
    let saved_key = !key.trim().is_empty();
    let provider = parse_cloud_service(&id)?;
    let view = mutate_stt_services(core.clone(), move |current| {
        let id = provider;
        let was_ready = stt::cloud_ready(current, id);
        stt::set_key(id, &key).map_err(|e| e.to_string())?;
        stt::health::global().clear_provider(id);
        let now_ready = !key.trim().is_empty() && current.stt_consent_for(id);
        Ok(auto_enable(current, id, was_ready, now_ready))
    })
    .await?;
    // 移除金鑰不算修好。
    if saved_key {
        pipeline::clear_speech_settings_card(&core, provider);
    }
    Ok(view)
}

#[tauri::command]
async fn set_stt_service_consent(
    id: String,
    consented: bool,
    state: tauri::State<'_, AppState>,
) -> Result<SttServicesView, String> {
    let core = state.core.clone();
    mutate_stt_services(core, move |current| {
        let id = parse_cloud_service(&id)?;
        let was_ready = stt::cloud_ready(current, id);
        stt::health::global().clear_provider(id);
        let mut pairs = vec![(settings::stt_consent_key(id).to_string(), consented.into())];
        pairs.extend(auto_enable(
            current,
            id,
            was_ready,
            consented && stt::has_key(id),
        ));
        Ok(pairs)
    })
    .await
}

/// 金鑰與同意剛好都齊全時自動啟用；任一被撤回時停用。其餘情況不動使用者的選擇
/// （例如替已停用的服務更換金鑰，不會擅自重新啟用）。
fn auto_enable(
    current: &settings::Settings,
    id: stt::provider::ProviderId,
    was_ready: bool,
    now_ready: bool,
) -> Vec<(String, serde_json::Value)> {
    let list: Vec<_> = current
        .stt_services()
        .into_iter()
        .map(|(sid, enabled)| {
            let enabled = if sid != id {
                enabled
            } else if !now_ready {
                false
            } else if !was_ready {
                true
            } else {
                enabled
            };
            (sid, enabled)
        })
        .collect();
    vec![("stt_services".into(), settings::stt_services_value(&list))]
}

/// 選擇服務的辨識模型；只接受服務表裡登記過的模型。
#[tauri::command]
async fn set_stt_service_model(
    id: String,
    model: String,
    state: tauri::State<'_, AppState>,
) -> Result<SttServicesView, String> {
    let core = state.core.clone();
    let provider = parse_cloud_service(&id)?;
    let changed = Arc::new(AtomicBool::new(false));
    let changed_in_mutation = changed.clone();
    let view = mutate_stt_services(core.clone(), move |current| {
        let (pairs, model_changed) = stt_model_selection(current, provider, &model)?;
        // 換了模型：之前因「模型無法使用」而起的「需要處理」解除，下一次聽寫用新模型再試。
        if model_changed {
            stt::health::global().clear_permission_attention(provider);
            changed_in_mutation.store(true, Ordering::SeqCst);
        }
        Ok(pairs)
    })
    .await?;
    // 同 set_stt_service_key：設定寫好後收起這家的「打開設定」卡片，不留已處理的提示。
    if changed.load(Ordering::SeqCst) {
        pipeline::clear_speech_settings_card(&core, provider);
    }
    Ok(view)
}

/// 換模型要寫回的設定，以及模型是否真的換了（選回同一個不算處理過）。
/// 只接受服務表裡登記過的模型。
fn stt_model_selection(
    current: &settings::Settings,
    id: stt::provider::ProviderId,
    model: &str,
) -> Result<(Vec<(String, serde_json::Value)>, bool), String> {
    let model = id
        .find_model(model)
        .ok_or_else(|| "這個服務沒有此模型".to_string())?;
    let changed = current.stt_model(id).map(|m| m.id) != Some(model.id);
    Ok((
        vec![("stt_models".into(), current.stt_models_with(id, model.id))],
        changed,
    ))
}

/// 「去除口語贅詞」只有 ElevenLabs；「使用字典詞彙」ElevenLabs 與 Groq、Deepgram、OpenAI、Mistral 都有。
#[tauri::command]
async fn set_stt_service_option(
    id: String,
    option: String,
    value: bool,
    state: tauri::State<'_, AppState>,
) -> Result<SttServicesView, String> {
    let core = state.core.clone();
    mutate_stt_services(core, move |before| {
        let provider = parse_cloud_service(&id)?;
        match option.as_str() {
            "no_verbatim" if provider.info().capabilities.native_filler_removal => {
                Ok(vec![("elevenlabs_no_verbatim".to_string(), value.into())])
            }
            // 合併進既有物件，只改這一家，不動其他服務的設定。
            "use_keyterms" if takes_terms(provider) => {
                Ok(before.stt_keyterms_pairs(provider, value))
            }
            "no_verbatim" | "use_keyterms" => Err("這個服務沒有此選項".into()),
            _ => Err("未知的選項".into()),
        }
    })
    .await
}

/// 只檢查連線與金鑰，不傳音訊。
#[tauri::command]
async fn check_stt_service(
    id: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let provider = parse_cloud_service(&id)?;
    let model = settings::Settings::load()
        .stt_model(provider)
        .map(|model| model.id)
        .unwrap_or_default();
    let result = stt::check::check(provider, model).await;
    // 只記判讀後的說明文字（ShuoType 自己寫的），不含金鑰與服務回應內容；回報問題時才看得出原因。
    match &result {
        Ok(probe) => tracing::info!(
            "connection check {}: ok ({:?}) — {}",
            provider.as_str(),
            probe.verified,
            probe.message
        ),
        Err(error) => tracing::warn!("connection check {}: failed — {error}", provider.as_str()),
    }
    // 確認到辨識權限＝使用者已在服務網站修好金鑰／權限：解除這家的「需要處理」與它的卡片。
    // 只確認到金鑰有效（服務忙碌、回應看不出原因）：只解除「金鑰無效」，卡片留著。
    // 額度暫停一律不動。
    match result.as_ref().map(|probe| probe.verified) {
        Ok(stt::check::Verified::Transcription) => {
            stt::health::global().clear_attention(provider);
            pipeline::clear_speech_settings_card(&state.core, provider);
        }
        Ok(stt::check::Verified::KeyOnly) => stt::health::global().clear_auth_attention(provider),
        Err(_) => {}
    }
    // ElevenLabs 額度看方案用量：使用者儲值或升級後按連線測試，就解除「額度用完」。
    let mut note = None;
    if provider == stt::provider::ProviderId::ElevenLabs {
        let sub = tokio::task::spawn_blocking(stt::elevenlabs::diagnose_subscription)
            .await
            .unwrap_or(Err(stt::quota::QuotaError::Unavailable));
        match sub {
            Ok(s) if !s.exhausted() => stt::health::global().clear_quota(provider),
            Ok(_) => {}
            // 金鑰沒開「User」讀取權限：查不到額度，額度用完時只能一小時後再試。
            Err(stt::quota::QuotaError::NoPermission) => {
                note = Some(stt::elevenlabs::SUBSCRIPTION_PERMISSION_HINT)
            }
            Err(_) => {}
        }
    }
    result
        .map(|probe| match note {
            Some(n) => format!("{}{n}", probe.message),
            None => probe.message,
        })
        .map_err(|e| e.to_string())
}

/// 打開網頁失敗時給使用者看的文字。
const BROWSER_FAILED: &str = "無法打開瀏覽器";

/// 用系統預設程式打開網址（瀏覽器或系統設定）；網址一律由後端決定，前端不能指定。
/// 打不開時回 `failed`；None 沿用 opener 本身的錯誤訊息。
fn open_url(
    app: &tauri::AppHandle,
    url: impl Into<String>,
    failed: Option<&str>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<String>)
        .map_err(|error| failed.map_or_else(|| error.to_string(), str::to_string))
}

/// 執行 `/usr/bin/open <args>`；啟動不了或結束碼不是 0 都回 `failed`。
fn run_open(args: &[&str], failed: &str) -> Result<(), String> {
    std::process::Command::new("/usr/bin/open")
        .args(args)
        .status()
        .ok()
        .filter(std::process::ExitStatus::success)
        .map(|_| ())
        .ok_or_else(|| failed.to_string())
}

#[tauri::command]
fn open_stt_key_page(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let url = parse_cloud_service(&id)?
        .info()
        .key_url
        .ok_or_else(|| "這個服務沒有金鑰頁面".to_string())?;
    open_url(&app, url, Some(BROWSER_FAILED))
}

/// 開啟面板裡某家的官方來源（定價、條款）。前端只傳服務代號與索引，網址由後端固定。
#[tauri::command]
fn open_stt_guide_source(app: tauri::AppHandle, id: String, index: usize) -> Result<(), String> {
    let provider = parse_cloud_service(&id)?;
    let url = stt::guide::guide(provider)
        .and_then(|g| g.sources.get(index))
        .map(|s| s.url)
        .ok_or_else(|| "找不到這個來源".to_string())?;
    open_url(&app, url, Some(BROWSER_FAILED))
}

#[tauri::command]
fn get_audio_recovery(state: tauri::State<AppState>) -> Option<audio_recovery::RecoveryStatus> {
    state.core.audio_recovery.status()
}

#[tauri::command]
fn discard_audio_recovery(id: u64, state: tauri::State<AppState>) {
    state.core.audio_recovery.clear_id(id);
}

/// 快速重試只送往使用者在確認提示看到的服務：兩次 IPC 之間暫停到期等原因
/// 使路線改變時，要求重新確認，不改送另一家。卡片寫明「用本機重新辨識」時，
/// 本機模型就緒才放行。
fn check_recovery_route(
    settings: &settings::Settings,
    route: stt::provider::ProviderId,
    expected_provider: &str,
    local_ready: bool,
    recovery: &audio_recovery::AudioRecovery,
) -> Result<(), String> {
    if !route.is_cloud() {
        if local_ready && route.as_str() == expected_provider {
            return Ok(());
        }
        if stt::candidates(settings).is_empty() {
            recovery.clear();
            return Err("辨識服務設定已變更，請重新說一次。".into());
        }
        return Err("辨識服務暫時無法使用，請稍後再試。".into());
    }
    if route.as_str() != expected_provider {
        return Err("辨識服務已變更，請重新確認重試。".into());
    }
    Ok(())
}

#[tauri::command]
async fn retry_audio_recovery(
    id: u64,
    expected_provider: String,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        retry_audio_recovery_blocking(&core, id, &expected_provider)
            .map_err(|failure| failure.message)
    })
    .await
    .map_err(|_| "重試工作未能完成，請再試一次。".to_string())?
}

/// 快速重試失敗。`outcome` 是這次辨識的失敗類型（`Attempt.outcome` 同格式）；
/// 路線檢查、音訊過期等沒有辨識失敗可報的情況為 None。
pub(crate) struct RetryFailure {
    pub message: String,
    pub outcome: Option<&'static str>,
}

impl From<String> for RetryFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            outcome: None,
        }
    }
}

impl From<&str> for RetryFailure {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

/// 辨識本身成功、只是文字不能用（空白）時沒有失敗類型可報。
fn retry_failure_outcome(attempt_outcome: &'static str) -> Option<&'static str> {
    (attempt_outcome != "ok").then_some(attempt_outcome)
}

/// 快速重試（復原視窗與膠囊卡片的「重試」共用）：用記憶體裡的同一段音訊重送
/// `expected_provider`，結果放進待取佇列（manual_retry），不自動貼上。
pub(crate) fn retry_audio_recovery_blocking(
    core: &Arc<pipeline::Core>,
    id: u64,
    expected_provider: &str,
) -> Result<(), RetryFailure> {
    let (job, settings, route, local_model, audit) = {
        let _gate = core.audio_start_gate.lock().unwrap();
        if core.sm.lock_or_recover().state() != State::Idle {
            return Err("請等目前聽寫結束後再重試。".into());
        }
        if core.recordings.active_retry().is_some() {
            return Err("歷史錄音正在重新辨識，請先完成或取消。".into());
        }
        let settings = settings::Settings::load();
        let spec = *core.active_model.lock().unwrap();
        let local_ready = registry::ready_for_route(spec);
        let route = stt::effective_route(&settings, chrono::Utc::now(), local_ready);
        check_recovery_route(
            &settings,
            route,
            expected_provider,
            local_ready,
            &core.audio_recovery,
        )?;
        let audit = stt::retry::History::new(None);
        (
            core.audio_recovery.begin(id)?,
            settings,
            route,
            spec.id,
            audit,
        )
    };
    // 不重新擷取畫面；只重送原本詞彙，並依目前同意縮減。
    let terms = if route == stt::provider::ProviderId::ElevenLabs {
        if settings.stt_keyterms() {
            job.terms.clone()
        } else {
            Vec::new()
        }
    } else if settings.stt_keyterms_for(route) {
        // 新服務只重送個人詞彙，不含畫面詞彙；各家再套自己的上限。
        job.personal_terms.clone()
    } else {
        Vec::new()
    };
    let (raw_result, attempt) = retry_transcribe(
        core,
        route,
        &job.samples,
        &terms,
        &settings,
        &job.cancel,
        local_model,
    );
    if !route.is_cloud() {
        core.touch_stt();
    }
    let result = (|| -> anyhow::Result<stt::retry::RetryText> {
        let raw = raw_result?;
        if raw.trim().is_empty() {
            anyhow::bail!("沒有辨識到文字，請清除音訊後重新說一次。");
        }
        // 與一般聽寫同順序：先繁化與標點，再套字典——字典詞多以繁體輸入，
        // 先套字典會對不上本機 Whisper／Gemini 等回傳的簡體。
        let (raw, text) = recovered_texts(&raw, &core.dict.lock().unwrap());
        if raw.trim().is_empty() {
            anyhow::bail!("辨識只回傳空白標記，請檢查收音後再試。");
        }
        let delivery_id = history::next_delivery_id();
        let _gate = core.audio_start_gate.lock().unwrap();
        if !core.audio_recovery.finish(job.id, || {
            push_manual_retry_result(core, &raw, &text, delivery_id);
        }) {
            anyhow::bail!("音訊已清除、過期或取消，未採用重試結果。");
        }
        Ok(stt::retry::RetryText {
            raw,
            text,
            delivery_id,
        })
    })();
    if result.is_err() {
        core.audio_recovery.failed(job.id);
    }
    let keyterms = if settings.stt_keyterms_for(route) {
        stt::adapter::cloud(route).map_or(0, |a| a.terms_sent(attempt.model, &terms))
    } else {
        0
    };
    audit.record(
        &result,
        &attempt,
        job.samples.len() as f64 / 16000.0,
        keyterms,
        &settings,
        &job.cancel,
    );
    let outcome = retry_failure_outcome(attempt.outcome);
    match &result {
        Ok(_) => stt::set_last_error(None),
        // 「辨識服務需要處理」卡片要顯示這次的原因，不是上一次的。
        Err(error) if route.is_cloud() && outcome.is_some_and(|o| o != "cancelled") => {
            stt::set_last_error(Some(error.to_string()));
        }
        Err(_) => {}
    }
    result.map(|_| ()).map_err(|error| RetryFailure {
        message: error.to_string(),
        outcome,
    })
}

#[tauri::command]
fn get_vocabulary() -> Vec<String> {
    settings::Settings::load()
        .raw
        .get("vocabulary")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

#[tauri::command]
fn get_edit_learning() -> edit_learning::LearningStatus {
    edit_learning::status()
}

#[tauri::command]
fn set_edit_learning(enabled: bool) -> Result<edit_learning::LearningStatus, String> {
    edit_learning::set_enabled(enabled).map_err(|_| "無法儲存學習設定，請重試。".to_string())?;
    Ok(edit_learning::status())
}

#[tauri::command]
fn manage_learned_term(
    term: String,
    action: String,
) -> Result<edit_learning::LearningStatus, String> {
    edit_learning::manage(&term, &action)
        .inspect_err(|error| tracing::warn!(%error, "dictionary learning change failed"))
        .map_err(|e| e.to_string())?;
    Ok(edit_learning::status())
}

#[tauri::command]
fn set_vocabulary(terms: Vec<String>) -> Result<(), CommandError> {
    if terms.len() > 1000
        || terms
            .iter()
            .any(|s| s.chars().count() > 200 || s.chars().any(|c| c.is_control()))
    {
        return Err(CommandError::new(
            "vocabulary_limit",
            "最多保存 1000 個詞，每個詞最多 200 字，不能包含控制字元。",
        ));
    }
    let mut unique = Vec::new();
    for term in terms {
        let term = term.trim().to_string();
        if !term.is_empty() && !unique.contains(&term) {
            unique.push(term);
        }
    }
    save_key("vocabulary", serde_json::json!(unique))
        .inspect_err(|error| tracing::warn!(%error, "dictionary vocabulary save failed"))
        .map_err(|e| CommandError::new("save_failed", e))
}

// ─── 輸入裝置與麥克風測試 ────────────────────────────────────────────────────

#[tauri::command]
fn request_microphone_permission() -> Result<(), String> {
    microphone_permission::request()
}

/// 收走正在跑的麥克風測試：換世代、立刻停裝置並通知前端已停止。沒有在測就什麼都不做。
/// 開始聽寫與主視窗失焦共用（失焦時呼叫端先拿 audio gate）。
fn stop_running_mic_test(
    app: &tauri::AppHandle,
    slot: &Mutex<Option<CaptureHandle>>,
    generation: &AtomicU64,
    passed: &AtomicBool,
) {
    let handle = slot.lock().unwrap().take();
    if let Some(handle) = handle {
        let current_generation = generation.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = handle.stop_immediately();
        emit_mic_inactive(app, current_generation, passed.load(Ordering::SeqCst));
    }
}

fn emit_mic_inactive(app: &tauri::AppHandle, generation: u64, passed: bool) {
    let _ = app.emit(
        "mic-level",
        MicLevel {
            level: 0.0,
            active: false,
            generation,
            passed,
            timed_out: false,
        },
    );
}

/// 設定頁與狀態列看到的麥克風資訊。
#[derive(Serialize)]
struct MicrophonesView {
    ranking: Vec<String>,
    /// 目前接上、有輸入的裝置；同名的只列一次（`ambiguous`＝有同名裝置，不會被選用）。
    devices: Vec<MicrophoneDeviceView>,
    /// 命中的排名項目（裝置名稱或 "auto"）；None＝都找不到，用系統預設。
    current_item: Option<String>,
    /// 現在開始錄音會用的裝置；None＝系統預設。
    current_device: Option<String>,
}

#[derive(Serialize)]
struct MicrophoneDeviceView {
    name: String,
    kind: microphone_ranking::MicKind,
    ambiguous: bool,
}

fn microphones_view(snapshot: pipeline::MicrophoneSnapshot) -> MicrophonesView {
    let mut devices: Vec<MicrophoneDeviceView> = Vec::new();
    for device in &snapshot.devices {
        if let Some(existing) = devices.iter_mut().find(|d| d.name == device.name) {
            existing.ambiguous = true;
            continue;
        }
        devices.push(MicrophoneDeviceView {
            name: device.name.clone(),
            kind: device.kind,
            ambiguous: false,
        });
    }
    MicrophonesView {
        ranking: snapshot.ranking,
        devices,
        current_item: snapshot.resolution.item,
        current_device: snapshot.resolution.device,
    }
}

/// 存檔成功才改執行中的排名並停掉麥克風測試；存檔失敗什麼都不動。
fn commit_microphone_ranking(
    save: impl FnOnce() -> Result<(), String>,
    invalidate_test: impl FnOnce(),
) -> Result<(), String> {
    save()?;
    invalidate_test();
    Ok(())
}

fn stop_mic_test_for_device_change(app: &tauri::AppHandle, state: &AppState) {
    let generation = state.mic_test_generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(handle) = state.mic_test.lock().unwrap().take() {
        let _ = handle.stop_immediately();
    }
    state.mic_test_passed.store(false, Ordering::SeqCst);
    emit_mic_inactive(app, generation, false);
}

/// 設定頁的麥克風排名（整份清單）。
#[tauri::command]
fn set_microphone_ranking(
    ranking: Vec<String>,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let _audio_gate = state.core.audio_start_gate.lock().unwrap();
    commit_microphone_ranking(
        || {
            state
                .core
                .update_microphone_ranking(|_| ranking)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        || stop_mic_test_for_device_change(&app, &state),
    )
}

/// 首次設定的下拉選單：選一支＝排到第一；選「系統預設／自動」＝把「自動」排到第一。
#[tauri::command]
fn set_input_device(
    name: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let _audio_gate = state.core.audio_start_gate.lock().unwrap();
    let item = if name.trim().is_empty() {
        microphone_ranking::AUTO.to_string()
    } else {
        name
    };
    commit_microphone_ranking(
        || {
            state
                .core
                .update_microphone_ranking(|ranking| microphone_ranking::promote(ranking, &item))
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        || stop_mic_test_for_device_change(&app, &state),
    )
}

#[derive(Serialize, Clone)]
struct MicLevel {
    level: f32,
    active: bool,
    generation: u64,
    passed: bool,
    timed_out: bool,
}

/// 單次測試（首次設定）30 秒都沒聽到聲音就停。
const MIC_TEST_SILENCE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
/// 持續測試（選擇麥克風視窗）照 macOS「聲音→輸入」一直顯示音量，只留這個安全上限：
/// 視窗開著忘了關，也不會一直佔著麥克風。
const MIC_TEST_CONTINUOUS_LIMIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

fn mic_test_limit(continuous: bool) -> std::time::Duration {
    if continuous {
        MIC_TEST_CONTINUOUS_LIMIT
    } else {
        MIC_TEST_SILENCE_LIMIT
    }
}

/// 收音測試背景迴圈用到的共享狀態（借用 AppState／Core 的欄位；抽出來才測得到）。
struct MicTestShared<'a, H> {
    gate: &'a Mutex<()>,
    slot: &'a Mutex<Option<H>>,
    generation: &'a AtomicU64,
    continuous: &'a AtomicBool,
    passed: &'a AtomicBool,
}

impl<H> MicTestShared<'_, H> {
    /// 在 audio gate 內停掉自己這一輪的裝置；開始聽寫要等它停完才開麥。
    /// 世代號都在 audio gate 內改，所以在這裡比對：已經開始的下一輪測試不會被舊迴圈停掉。
    fn release(&self, mine: u64, stop: &impl Fn(H)) {
        let _gate = self.gate.lock().unwrap();
        if self.generation.load(Ordering::SeqCst) != mine {
            return;
        }
        let handle = self.slot.lock().unwrap().take();
        if let Some(handle) = handle {
            stop(handle);
        }
    }
}

/// 收音測試的背景迴圈：每輪讀一次音量送給前端，回傳 (聽到過聲音, 自己停下)；
/// 自己停下＝到時間上限或裝置斷線，前端照「逾時」顯示「再測一次」。
/// 開始聽寫、`mic_test_stop`、換裝置與視窗失焦都在 audio gate 內換世代並收走裝置，
/// 迴圈下一輪看到就結束，不會再碰裝置；它只有到時間上限、裝置斷線或單次測試聽到聲音時
/// 才短暫拿 audio gate 停掉自己的裝置。
#[allow(clippy::too_many_arguments)]
fn run_mic_test_loop<H>(
    shared: &MicTestShared<'_, H>,
    mine: u64,
    level: impl Fn() -> f32,
    failed: impl Fn() -> bool,
    elapsed: impl Fn() -> std::time::Duration,
    mut emit: impl FnMut(f32, bool),
    stop: impl Fn(H),
    mut pause: impl FnMut(),
) -> (bool, bool) {
    let current = || shared.generation.load(Ordering::SeqCst) == mine;
    let mut passed = false;
    loop {
        if !current() || shared.slot.lock().unwrap().is_none() {
            return (passed, false);
        }
        // 測試中拔掉 USB 麥克風、藍牙斷開：擷取已經停了，音量停在最後一刻。
        // 不再當成收音正常繼續送（持續測試最長會送 10 分鐘），放掉裝置收尾。
        if failed() {
            shared.release(mine, &stop);
            return (passed, true);
        }
        if elapsed() >= mic_test_limit(shared.continuous.load(Ordering::SeqCst)) {
            shared.release(mine, &stop);
            return (passed, true);
        }
        let current_level = level();
        if current_level > 0.01 && current() {
            shared.passed.store(true, Ordering::SeqCst);
            passed = true;
            if !current() {
                shared.passed.store(false, Ordering::SeqCst);
                passed = false;
            }
        }
        if !current() {
            return (passed, false);
        }
        emit(current_level, passed);
        // 單次測試一確認收音就自動釋放裝置，避免使用者切到 TextEdit 做首次聽寫時
        // mic test 與正式錄音同時佔用 USB／Bluetooth input stream。
        // 持續測試聽到聲音後照樣送音量，直到被停掉或到上限。
        if passed && !shared.continuous.load(Ordering::SeqCst) {
            shared.release(mine, &stop);
            return (passed, false);
        }
        pause();
    }
}

/// `continuous`：選擇麥克風視窗用，聽到聲音後不放掉裝置、一直送音量；
/// 首次設定不帶（單次），聽到聲音就放掉。
#[tauri::command]
fn mic_test_start(
    continuous: Option<bool>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let continuous = continuous.unwrap_or(false);
    // 持續測試只在視窗在前景時開：切到別的 App、按關閉鈕藏起來時 Focused(false) 已放掉麥克風，
    // 之後在別的 App 聽寫完、前端跟著狀態重開測試，也不可在背景佔著麥克風；回到視窗前端會再開。
    // 在 audio gate 外問：視窗狀態要到主執行緒取，不可拿著 gate 等主執行緒。
    if continuous && !window.is_focused().unwrap_or(false) {
        return Ok(());
    }
    let _audio_gate = state.core.audio_start_gate.lock().unwrap();
    if state.core.sm.lock_or_recover().state() != State::Idle {
        return Err("聽寫進行中，無法測試麥克風".into());
    }
    let mut guard = state.mic_test.lock().unwrap();
    if guard.is_some() {
        // 首次設定的單次測試還在跑時打開選擇麥克風視窗：改成持續。反過來不改，
        // 持續測試會在關窗時停掉。
        if continuous {
            state.mic_test_continuous.store(true, Ordering::SeqCst);
        }
        return Ok(());
    }
    let device = state.core.resolve_microphone().resolution.device;
    let handle = audio::start_level_monitor(device).map_err(|e| e.to_string())?;
    let level = handle.level_handle();
    let failed = handle.failed_handle();
    let mic_test_passed = state.mic_test_passed.clone();
    mic_test_passed.store(false, Ordering::SeqCst);
    let mic_test_continuous = state.mic_test_continuous.clone();
    mic_test_continuous.store(continuous, Ordering::SeqCst);
    let mic_test_generation = state.mic_test_generation.clone();
    let generation = mic_test_generation.fetch_add(1, Ordering::SeqCst) + 1;
    *guard = Some(handle);
    drop(guard);

    let mic_test = state.mic_test.clone();
    let core = state.core.clone();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let shared = MicTestShared {
            gate: &core.audio_start_gate,
            slot: &mic_test,
            generation: &mic_test_generation,
            continuous: &mic_test_continuous,
            passed: &mic_test_passed,
        };
        let (passed, timed_out) = run_mic_test_loop(
            &shared,
            generation,
            || level.get(),
            failed,
            || started.elapsed(),
            |current_level, passed| {
                let _ = app.emit(
                    "mic-level",
                    MicLevel {
                        level: current_level,
                        active: true,
                        generation,
                        passed,
                        timed_out: false,
                    },
                );
            },
            |handle: CaptureHandle| {
                let _ = handle.stop_immediately();
            },
            || std::thread::sleep(std::time::Duration::from_millis(50)),
        );
        let _ = app.emit(
            "mic-level",
            MicLevel {
                level: 0.0,
                active: false,
                generation,
                passed,
                timed_out,
            },
        );
    });
    Ok(())
}

#[tauri::command]
fn mic_test_stop(app: tauri::AppHandle, state: tauri::State<AppState>) {
    let _audio_gate = state.core.audio_start_gate.lock().unwrap();
    let generation = state.mic_test_generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(h) = state.mic_test.lock().unwrap().take() {
        let _ = h.stop_immediately();
    }
    emit_mic_inactive(
        &app,
        generation,
        state.mic_test_passed.load(Ordering::SeqCst),
    );
}

// ─── 模型管理 ─────────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct ModelInfo {
    id: &'static str,
    label: &'static str,
    desc: &'static str,
    size_mb: u64,
    recommended: bool,
    preview: bool,
    available: bool,
    downloaded: bool,
    active: bool,
    downloading: bool,
}

/// 「已下載」要通過 SHA-256：App 更新後第一次（校驗記錄綁版本）或檔案變動時要整檔
/// hash 數 GB，也可能在等背景預校驗的同檔鎖。同步指令跑在主執行緒，會讓整個視窗卡住，
/// 所以放到背景執行緒。
#[tauri::command]
async fn list_models(state: tauri::State<'_, AppState>) -> Result<Vec<ModelInfo>, String> {
    let core = state.core.clone();
    let downloading = state.downloading.clone();
    off_main(move || {
        let active = core.active_model.lock().unwrap().id;
        let downloading = *downloading.lock().unwrap();
        let recommended = hardware::profile(polish::apple_status()).recommended_stt;
        registry::MODELS
            .iter()
            .map(|m| ModelInfo {
                id: m.id,
                label: m.label,
                desc: m.desc,
                size_mb: m.approx_bytes / 1_048_576,
                recommended: m.id == recommended,
                preview: m.preview,
                available: m.available,
                downloaded: registry::model_is_verified(m),
                active: m.id == active,
                downloading: downloading == Some(m.id),
            })
            .collect()
    })
    .await
}

#[tauri::command]
fn get_hardware_profile() -> hardware::HardwareProfile {
    hardware::profile(polish::apple_status())
}

#[derive(Serialize, Clone)]
struct DownloadProgress {
    model_id: &'static str,
    downloaded_mb: u64,
    total_mb: Option<u64>,
    done: bool,
    downloaded: bool,
    activation_status: &'static str,
    error: Option<String>,
    /// 使用者主動取消（不是失敗）；`error` 仍帶文案供顯示。
    cancelled: bool,
}

impl DownloadProgress {
    /// 下載中（尚未完成、沒有錯誤）；其他事件在這個基礎上改幾個欄位。
    fn new(model_id: &'static str) -> Self {
        Self {
            model_id,
            downloaded_mb: 0,
            total_mb: None,
            done: false,
            downloaded: false,
            activation_status: "none",
            error: None,
            cancelled: false,
        }
    }

    fn progress(model_id: &'static str, progress: &models::Progress) -> Self {
        Self {
            downloaded_mb: progress.downloaded / 1_048_576,
            total_mb: progress.total.map(|t| t / 1_048_576),
            ..Self::new(model_id)
        }
    }

    /// 下載完成且通過校驗。
    fn finished(model_id: &'static str) -> Self {
        Self {
            done: true,
            downloaded: true,
            ..Self::new(model_id)
        }
    }

    fn failed(model_id: &'static str, error: &anyhow::Error) -> Self {
        Self {
            error: Some(error.to_string()),
            cancelled: models::is_cancelled(error),
            ..Self::new(model_id)
        }
    }
}

fn reserve_download(gate: &Mutex<Option<&'static str>>, id: &'static str) -> Result<(), String> {
    let mut active = gate.lock().unwrap();
    if active.is_some() {
        return Err("已有另一個模型在下載中，完成後再試".into());
    }
    *active = Some(id);
    Ok(())
}

fn release_download(gate: &Mutex<Option<&'static str>>) {
    *gate.lock().unwrap() = None;
}

/// 下載進行中。聽寫仍須可用（STT 會照常重載），但內建 LLM 潤飾會讓路——
/// 兩個模型加上下載寫入與整檔 sha256，在 16GB 機器上足以讓 WebKit renderer
/// 被記憶體壓力殺掉（主進程存活，使用者看到的就是白屏）。
pub static DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);

const DOWNLOAD_PREPARE_RETRY: std::time::Duration = std::time::Duration::from_millis(25);

/// 等待模型資源讓出時仍要能回應「取消」。`Mutex::lock()` 無法被 AtomicBool
/// 中斷，因此用有上限的 park 週期搭配 try_lock；沒有持續佔用 CPU 的 busy spin。
fn wait_for_download_resource(
    cancel: &AtomicBool,
    mut try_prepare: impl FnMut() -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(models::DownloadCancelled.into());
        }
        if try_prepare()? {
            return Ok(());
        }
        std::thread::park_timeout(DOWNLOAD_PREPARE_RETRY);
    }
}

/// 下載期間的狀態持有者。用 Drop 收尾，背景執行緒即使 panic（例如 mutex
/// poisoned）也不會把 downloading／gate 永久卡住而必須重開 app。
struct DownloadSession {
    slot: Arc<Mutex<Option<&'static str>>>,
    gate: Arc<Mutex<Option<&'static str>>>,
    active: &'static AtomicBool,
}

impl DownloadSession {
    fn new(slot: Arc<Mutex<Option<&'static str>>>, gate: Arc<Mutex<Option<&'static str>>>) -> Self {
        Self::with_active(slot, gate, &DOWNLOAD_ACTIVE)
    }

    fn with_active(
        slot: Arc<Mutex<Option<&'static str>>>,
        gate: Arc<Mutex<Option<&'static str>>>,
        active: &'static AtomicBool,
    ) -> Self {
        active.store(true, Ordering::SeqCst);
        Self { slot, gate, active }
    }

    /// 下載前卸載大型模型。等待推論／轉錄釋放鎖的期間可以取消；一旦拿到鎖，
    /// 實際的 Metal drop/unload 仍須完整做完，不能在資源析構中途硬切。
    fn prepare(&self, core: &Arc<pipeline::Core>, cancel: &AtomicBool) -> anyhow::Result<()> {
        wait_for_download_resource(cancel, llm::try_unload_for_download)?;
        wait_for_download_resource(cancel, || match core.engine.try_lock() {
            Ok(mut engine) => {
                if engine.is_loaded() {
                    engine.unload();
                    tracing::info!("unloaded STT before model download to reduce memory pressure");
                }
                Ok(true)
            }
            Err(std::sync::TryLockError::WouldBlock) => Ok(false),
            Err(std::sync::TryLockError::Poisoned(_)) => {
                anyhow::bail!("語音模型狀態異常，請重新啟動 ShuoType")
            }
        })?;
        if cancel.load(Ordering::SeqCst) {
            return Err(models::DownloadCancelled.into());
        }
        Ok(())
    }

    /// final event 必須在 Drop 清除 downloading、共用 gate 與
    /// DOWNLOAD_ACTIVE 之後送出，讓事件處理器立即 refetch 時讀到權威狀態。
    fn finish(self, emit: impl FnOnce()) {
        drop(self);
        emit();
    }
}

impl Drop for DownloadSession {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = None;
        self.slot.clear_poison();
        drop(slot);

        // gate 最後釋放：下一個 session 只能在這個 session 的 active/slot
        // 都清理完成後開始，避免舊 Drop 把新 session 的狀態覆寫掉。
        let mut gate = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *gate = None;
        self.gate.clear_poison();
    }
}

/// 取消進行中的下載。`.partial` 會保留，下次點下載自動續傳。
#[tauri::command]
fn cancel_download(state: tauri::State<AppState>) -> Result<(), String> {
    state.download_cancel.store(true, Ordering::SeqCst);
    Ok(())
}

/// 使用者在 UI 明確點擊後才會呼叫（絕不自動下載，SPEC §6）
#[tauri::command]
fn download_model(
    id: String,
    activate: Option<bool>,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let spec = registry::find(&id).ok_or("未知的模型")?;
    if !spec.available {
        return Err("此模型仍在做長音訊與台灣語料驗證，目前僅供離線評測".into());
    }
    reserve_download(&state.download_gate, spec.id)?;
    if let Err(error) =
        models::ensure_download_capacity(&registry::model_path(spec), spec.approx_bytes)
    {
        release_download(&state.download_gate);
        return Err(error.to_string());
    }
    {
        let mut guard = state.downloading.lock().unwrap();
        if guard.is_some() {
            drop(guard);
            release_download(&state.download_gate);
            return Err("已有模型在下載中".into());
        }
        *guard = Some(spec.id);
    }
    let downloading = state.downloading.clone();
    let download_gate = state.download_gate.clone();
    let core = state.core.clone();
    let cancel = state.download_cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let activate_after_download = activate.unwrap_or(false);
    std::thread::spawn(move || {
        // 下載會寫入數 GB 並在結尾整檔 hash；常駐的 STT/LLM 若同時佔著數 GB，
        // WebKit renderer 會被系統以記憶體壓力殺掉（使用者實測踩過：白屏）。
        // 先讓出記憶體，下載結束後照原本的用時載入路徑自然回來。
        let session = DownloadSession::new(downloading, download_gate);
        let dest = registry::model_path(spec);
        let result = session.prepare(&core, &cancel).and_then(|()| {
            models::download(spec.url, &dest, spec.sha256, &cancel, |p| {
                let _ = app.emit("model-download", DownloadProgress::progress(spec.id, &p));
            })
        });
        let payload = match result {
            Ok(()) if activate_after_download => match with_stt_model_change(
                &core.audio_start_gate,
                &core.audio_recovery,
                &core.recordings,
                || {
                    if !registry::model_is_verified(spec) {
                        return Err(pipeline::ModelSwapError::Failed(anyhow::anyhow!(
                            "模型檔案已變更，請重新下載後再試。"
                        )));
                    }
                    swap_and_save_model(&core, spec)
                },
            ) {
                Ok(()) => DownloadProgress::finished(spec.id),
                Err(error) => {
                    let activation_status = if error.is_busy() {
                        "waiting_for_idle"
                    } else {
                        "retry_required"
                    };
                    DownloadProgress {
                        activation_status,
                        error: Some(error.to_string()),
                        ..DownloadProgress::finished(spec.id)
                    }
                }
            },
            Ok(()) => DownloadProgress::finished(spec.id),
            Err(e) => DownloadProgress::failed(spec.id, &e),
        };
        session.finish(|| {
            let _ = app.emit("model-download", payload);
        });
    });
    Ok(())
}

/// 切換使用中的模型（需已下載）；引擎熱換、背景預載、寫回 config。
fn with_stt_model_change<T>(
    gate: &Mutex<()>,
    recovery: &audio_recovery::AudioRecovery,
    recordings: &recordings::Recordings,
    change: impl FnOnce() -> T,
) -> T {
    let _gate = gate.lock().unwrap();
    invalidate_stt_retries(recovery, recordings);
    change()
}

/// 切換模型要等引擎鎖（可能正在辨識）、校驗並載入數 GB 的模型：放到背景執行緒，
/// 不卡住主執行緒（視窗、選單列）。
#[tauri::command]
async fn set_model(id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let core = state.core.clone();
    off_main(move || {
        with_stt_model_change(
            &core.audio_start_gate,
            &core.audio_recovery,
            &core.recordings,
            || {
                let spec = registry::find(&id).ok_or("未知的模型")?;
                if !spec.available {
                    return Err("此模型仍在做長音訊與台灣語料驗證，目前不可使用".into());
                }
                models::verify_model_file(&registry::model_path(spec), spec.sha256)
                    .map_err(|e| format!("請先下載完整且驗證通過的模型：{e}"))?;
                if !registry::model_is_verified(spec) {
                    return Err("模型檔案已變更，請重新下載後再試。".into());
                }
                swap_and_save_model(&core, spec).map_err(|e| e.to_string())
            },
        )
    })
    .await?
}

/// 刪除已下載的模型檔（使用中的不可刪）。
#[tauri::command]
fn delete_model(id: String, state: tauri::State<AppState>) -> Result<(), String> {
    let spec = registry::find(&id).ok_or("未知的模型")?;
    // 與 set_model 的切換交易互斥：切換中 active_model 還沒 commit，
    // 只看它會誤放行「刪掉正在載入的模型檔」
    let Some(_switch) = state.core.try_model_switch_gate() else {
        return Err("模型切換進行中，稍後再刪除".into());
    };
    if state.core.active_model.lock().unwrap().id == spec.id {
        return Err("使用中的模型不能刪除，先切換到其他模型".into());
    }
    std::fs::remove_file(registry::model_path(spec)).map_err(|e| e.to_string())
}

// ─── LLM 潤飾設定 ─────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct LlmConfig {
    provider: String,
    model: String,
    base_url: String,
    has_key: bool,
    /// Apple Intelligence 可用性：0=可用 1=裝置不支援 2=未開啟 3=模型下載中 4=系統過舊 5=其他
    apple_status: i32,
    polish_mode: settings::PolishMode,
    effective_mode: settings::PolishMode,
    local_only: bool,
    organize_consent_valid: bool,
    natural_consent_valid: bool,
    intent_consent_valid: bool,
    rewrite_consent_valid: bool,
    intent_cursor_context: bool,
    correct_consent_valid: bool,
    cloud_consent_valid: bool,
    execution_location: polish::ExecutionLocation,
    endpoint_origin: Option<String>,
    destination_label: Option<String>,
    codex_consent_valid: bool,
    codex_context_consent_valid: bool,
    codex_share_context_terms: bool,
    codex_correction_preferences: String,
    blocked_reason: Option<String>,
    /// 與語音辨識共用金鑰的服務 id（gemini／openai）；其他相容服務為 None。
    shared_key_service: Option<&'static str>,
}

fn llm_config_from_settings(s: &settings::Settings) -> LlmConfig {
    LlmConfig {
        provider: s.llm_provider(),
        model: s.llm_model(),
        base_url: s.llm_base_url(),
        has_key: polish::has_api_key_for(&s.llm_base_url()),
        shared_key_service: polish::shared_key_service(&s.llm_base_url()).map(|id| id.as_str()),
        apple_status: polish::apple_status(),
        polish_mode: s.polish_mode(),
        effective_mode: polish::effective_mode(s),
        local_only: s.local_only(),
        organize_consent_valid: s.organize_consent_valid(),
        natural_consent_valid: s.natural_consent_valid(),
        intent_consent_valid: s.intent_consent_valid(),
        rewrite_consent_valid: s.rewrite_consent_valid(),
        intent_cursor_context: s.intent_cursor_context(),
        correct_consent_valid: s.correct_consent_valid(),
        cloud_consent_valid: s.cloud_consent_valid(),
        execution_location: polish::execution_location(s),
        endpoint_origin: polish::endpoint_origin(s),
        destination_label: polish::destination_label(s),
        codex_consent_valid: s.llm_provider() == "codex" && s.cloud_consent_valid(),
        codex_context_consent_valid: s.codex_context_consent_valid(),
        codex_share_context_terms: s.codex_share_context_terms(),
        codex_correction_preferences: s.codex_correction_preferences(),
        blocked_reason: polish::blocked_reason(s).map(str::to_string),
    }
}

#[tauri::command]
async fn get_llm_config() -> Result<LlmConfig, String> {
    off_main(llm_config_now).await
}

/// 含金鑰是否存在（讀鑰匙圈屬性）：只能在背景執行緒呼叫，見 [`off_main`]。
fn llm_config_now() -> LlmConfig {
    llm_config_from_settings(&settings::Settings::load())
}

/// 本機 LLM 服務（Ollama/LM Studio）目前可用的模型清單；連不上回 Err。
#[tauri::command]
async fn list_provider_models(provider: String) -> Result<Vec<String>, String> {
    off_main(move || polish::list_local_models(&provider).map_err(|e| e.to_string())).await?
}

// ─── 內建 LLM 模型管理 ───────────────────────────────────────────────────────

#[derive(Serialize)]
struct BuiltinLlmInfo {
    id: &'static str,
    label: &'static str,
    desc: &'static str,
    size_mb: u64,
    recommended: bool,
    preview: bool,
    available: bool,
    downloaded: bool,
    active: bool,
    downloading: bool,
}

/// 同 `list_models`：「已下載」可能要整檔 hash，放到背景執行緒。
#[tauri::command]
async fn list_builtin_llms(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BuiltinLlmInfo>, String> {
    let downloading = state.llm_downloading.clone();
    off_main(move || {
        let s = settings::Settings::load();
        let active = if s.llm_provider() == "builtin" {
            let m = s.llm_model();
            if m.is_empty() {
                llm::DEFAULT_MODEL_ID.to_string()
            } else {
                m
            }
        } else {
            String::new()
        };
        let downloading = *downloading.lock().unwrap();
        llm::LLM_MODELS
            .iter()
            .map(|m| BuiltinLlmInfo {
                id: m.id,
                label: m.label,
                desc: m.desc,
                size_mb: m.approx_bytes / 1_048_576,
                recommended: m.recommended,
                preview: false,
                available: true,
                downloaded: llm::model_is_verified(m),
                active: m.id == active,
                downloading: downloading == Some(m.id),
            })
            .collect()
    })
    .await
}

/// 使用者在 UI 明確點擊後才會呼叫（絕不自動下載，SPEC §6）。
/// 進度走 "llm-model-download" 事件（與 whisper 的 "model-download" 分流）。
#[tauri::command]
fn download_builtin_llm(
    id: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let spec = llm::find(&id).ok_or("未知的內建模型")?;
    reserve_download(&state.download_gate, spec.id)?;
    if let Err(error) = models::ensure_download_capacity(&llm::model_path(spec), spec.approx_bytes)
    {
        release_download(&state.download_gate);
        return Err(error.to_string());
    }
    {
        let mut guard = state.llm_downloading.lock().unwrap();
        if guard.is_some() {
            drop(guard);
            release_download(&state.download_gate);
            return Err("已有模型在下載中".into());
        }
        *guard = Some(spec.id);
    }
    let downloading = state.llm_downloading.clone();
    let download_gate = state.download_gate.clone();
    let core = state.core.clone();
    let cancel = state.download_cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let session = DownloadSession::new(downloading, download_gate);
        let dest = llm::model_path(spec);
        let result = session.prepare(&core, &cancel).and_then(|()| {
            models::download(spec.url, &dest, spec.sha256, &cancel, |p| {
                let _ = app.emit(
                    "llm-model-download",
                    DownloadProgress::progress(spec.id, &p),
                );
            })
        });
        let payload = match result {
            Ok(()) => DownloadProgress::finished(spec.id),
            Err(e) => DownloadProgress::failed(spec.id, &e),
        };
        session.finish(|| {
            let _ = app.emit("llm-model-download", payload);
        });
    });
    Ok(())
}

#[tauri::command]
fn delete_builtin_llm(id: String) -> Result<(), String> {
    let spec = llm::find(&id).ok_or("未知的內建模型")?;
    let s = settings::Settings::load();
    if s.llm_provider() == "builtin" {
        // 與 from_settings 同語意：model 未設定時實際使用的是預設模型
        let active = {
            let m = s.llm_model();
            if m.is_empty() {
                llm::DEFAULT_MODEL_ID.to_string()
            } else {
                m
            }
        };
        if active == spec.id {
            return Err("使用中的模型不能刪除，先切換潤飾引擎或模型".into());
        }
    }
    llm::unload_now();
    std::fs::remove_file(llm::model_path(spec)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_llm_config(
    provider: String,
    model: String,
    base_url: String,
    confirmed: bool,
) -> Result<LlmConfig, String> {
    off_main(move || set_llm_config_blocking(provider, model, base_url, confirmed)).await?
}

fn set_llm_config_blocking(
    provider: String,
    model: String,
    base_url: String,
    confirmed: bool,
) -> Result<LlmConfig, String> {
    if ![
        "off", "apple", "builtin", "ollama", "lmstudio", "codex", "custom",
    ]
    .contains(&provider.as_str())
    {
        return Err("未知的處理引擎".into());
    }
    // confirmed 保留在 command contract，讓 UI 能明確表達敏感操作；雲端權限
    // 只允許由 set_local_only 寫入，單純改 provider/URL 絕不順便解除隱私 gate。
    let _ = confirmed;
    codex::with_policy_change(|| {
        // provider 必須在 policy gate 內重讀；否則延遲中的 Codex enable
        // 可能超車 gate 外快照，讓這次設定變更漏掉 epoch invalidation。
        let current = settings::Settings::load();
        let mut pairs = vec![
            ("llm_provider".into(), provider.clone().into()),
            ("llm_polish_model".into(), model.into()),
            ("llm_base_url".into(), base_url.into()),
        ];
        // 下拉選到 Codex 只表示「想設定」；真正雲端同意只能由專用 panel寫入。
        if provider == "codex" && current.llm_provider() != "codex" {
            // 只把同意版本歸零（同意即失效），不像其他撤回一併清掉 cloud_consent_origin。
            pairs.extend([
                ("local_only".into(), true.into()),
                ("cloud_consent_version".into(), 0.into()),
                ("cloud_consent_target".into(), serde_json::Value::Null),
            ]);
            pairs.extend(settings::codex_context_consent_revoked());
        } else if current.llm_provider() == "codex" && provider != "codex" {
            pairs.extend(settings::codex_context_consent_revoked());
            if current.polish_mode() == settings::PolishMode::Correct {
                // CORRECT 目前需要 Codex 的結構化 proposal。離開 Codex 時
                // 原子地回到 CLEAN，避免普通 provider 被 UI 誤標成專業校字。
                pairs.push(("polish_mode".into(), "clean".into()));
            }
        }
        save_keys(pairs)
    })?;
    Ok(llm_config_now())
}

#[tauri::command]
async fn set_polish_mode(mode: String, confirmed: bool) -> Result<LlmConfig, String> {
    off_main(move || set_polish_mode_blocking(mode, confirmed)).await?
}

fn set_polish_mode_blocking(mode: String, confirmed: bool) -> Result<LlmConfig, String> {
    let mode = mode.parse::<settings::PolishMode>()?;
    codex::with_policy_change(|| {
        let current = settings::Settings::load();
        validate_polish_mode_provider(mode, &current.llm_provider())?;
        let consent = validate_polish_mode_consent(mode, &current, confirmed)?;
        let mut pairs = vec![("polish_mode".into(), mode.as_str().into())];
        pairs.extend(consent);
        save_keys(pairs)
    })?;
    Ok(llm_config_now())
}

#[tauri::command]
async fn set_intent_cursor_context(enabled: bool) -> Result<LlmConfig, String> {
    off_main(move || set_intent_cursor_context_blocking(enabled)).await?
}

fn set_intent_cursor_context_blocking(enabled: bool) -> Result<LlmConfig, String> {
    codex::with_policy_change(|| {
        save_keys(vec![("intent_cursor_context".into(), enabled.into())])
    })?;
    Ok(llm_config_now())
}

#[tauri::command]
async fn set_rewrite_consent(confirmed: bool) -> Result<LlmConfig, String> {
    off_main(move || set_rewrite_consent_blocking(confirmed)).await?
}

fn set_rewrite_consent_blocking(confirmed: bool) -> Result<LlmConfig, String> {
    let settings = settings::Settings::load();
    let origin = polish::endpoint_origin(&settings).ok_or("請先設定 AI 整理雲端端點")?;
    if !settings.cloud_consent_valid() {
        return Err("請先確認 AI 整理雲端傳送".into());
    }
    save_keys(vec![
        (
            "rewrite_consent_version".into(),
            (if confirmed {
                settings::REWRITE_CONSENT_VERSION
            } else {
                0
            })
            .into(),
        ),
        (
            "rewrite_consent_origin".into(),
            if confirmed {
                origin.into()
            } else {
                serde_json::Value::Null
            },
        ),
    ])?;
    Ok(llm_config_now())
}

#[tauri::command]
fn set_target_language(language: String) -> Result<(), String> {
    if !settings::TARGET_LANGUAGES.contains(&language.as_str()) {
        return Err("不支援的翻譯語言".into());
    }
    save_key("target_language", language.into())
}

fn validate_polish_mode_provider(mode: settings::PolishMode, provider: &str) -> Result<(), String> {
    match (mode, provider) {
        (settings::PolishMode::Raw, _) => Ok(()),
        (settings::PolishMode::Correct, "codex") => Ok(()),
        (settings::PolishMode::Correct, _) => {
            Err("專業校字目前只支援 Codex；請先選擇 Codex".into())
        }
        (
            settings::PolishMode::Clean
            | settings::PolishMode::Organize
            | settings::PolishMode::Natural
            | settings::PolishMode::Intent,
            "codex",
        ) => Err("Codex 目前只支援專業校字；請先選擇其他整理引擎".into()),
        _ => Ok(()),
    }
}

/// 開啟前要先確認的整理模式：是否已同意、確認後寫入的同意版本鍵與版本、沒確認時的訊息。
struct ModeConsent {
    mode: settings::PolishMode,
    valid: fn(&settings::Settings) -> bool,
    key: &'static str,
    version: u64,
    unconfirmed: &'static str,
}

const MODE_CONSENTS: [ModeConsent; 4] = [
    ModeConsent {
        mode: settings::PolishMode::Natural,
        valid: settings::Settings::natural_consent_valid,
        key: "natural_consent_version",
        version: settings::NATURAL_CONSENT_VERSION,
        unconfirmed: "啟用日常整理前，請確認它可以調整一般措辭與句子。",
    },
    ModeConsent {
        mode: settings::PolishMode::Intent,
        valid: settings::Settings::intent_consent_valid,
        key: "intent_consent_version",
        version: settings::INTENT_CONSENT_VERSION,
        unconfirmed: "開啟 AI 整理前，請確認可能會改寫文字。",
    },
    ModeConsent {
        mode: settings::PolishMode::Correct,
        valid: settings::Settings::correct_consent_valid,
        key: "correct_consent_version",
        version: settings::CORRECT_CONSENT_VERSION,
        unconfirmed: "啟用 CORRECT 前必須明確確認它會調整授權詞彙的拼法格式",
    },
    ModeConsent {
        mode: settings::PolishMode::Organize,
        valid: settings::Settings::organize_consent_valid,
        key: "organize_consent_version",
        version: settings::ORGANIZE_CONSENT_VERSION,
        unconfirmed: "啟用 ORGANIZE 前必須明確確認它會重排句序與段落",
    },
];

/// 切到 `mode` 前的同意檢查：沒同意過又沒確認就擋下；這次確認了就回傳要寫入的同意版本。
fn validate_polish_mode_consent(
    mode: settings::PolishMode,
    current: &settings::Settings,
    confirmed: bool,
) -> Result<Option<(String, serde_json::Value)>, String> {
    let Some(gate) = MODE_CONSENTS.iter().find(|gate| gate.mode == mode) else {
        return Ok(None);
    };
    if confirmed {
        Ok(Some((gate.key.into(), gate.version.into())))
    } else if (gate.valid)(current) {
        Ok(None)
    } else {
        Err(gate.unconfirmed.into())
    }
}

#[tauri::command]
async fn set_local_only(enabled: bool, confirmed: bool) -> Result<LlmConfig, String> {
    off_main(move || set_local_only_blocking(enabled, confirmed)).await?
}

fn set_local_only_blocking(enabled: bool, confirmed: bool) -> Result<LlmConfig, String> {
    codex::with_policy_change(|| {
        let current = settings::Settings::load();
        if !enabled && current.llm_provider() == "codex" {
            return Err("Codex 的雲端同意必須從「Codex 專業拼法」面板重新確認".into());
        }
        if !enabled && current.local_only() && !confirmed {
            return Err("關閉「僅限本機」前必須明確確認雲端資料傳送".into());
        }
        let mut pairs = vec![("local_only".into(), enabled.into())];
        if enabled {
            pairs.extend(settings::cloud_consent_revoked());
            pairs.extend(settings::codex_context_consent_revoked());
        }
        if !enabled && confirmed {
            let target = polish::cloud_consent_target(&current);
            pairs.push((
                "cloud_consent_version".into(),
                settings::CLOUD_CONSENT_VERSION.into(),
            ));
            pairs.push((
                "cloud_consent_origin".into(),
                polish::endpoint_origin(&current)
                    .map(serde_json::Value::String)
                    .unwrap_or(serde_json::Value::Null),
            ));
            pairs.push((
                "cloud_consent_target".into(),
                target
                    .map(serde_json::Value::String)
                    .unwrap_or(serde_json::Value::Null),
            ));
        }
        save_keys(pairs)
    })?;
    Ok(llm_config_now())
}

#[tauri::command]
async fn get_codex_status() -> codex::CodexStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let (current, policy_epoch) = codex::policy_snapshot(settings::Settings::load);
        let mut result = codex::probe(current.codex_cli_path().as_deref());
        if current.llm_provider() == "codex" {
            let auth_changed = result.availability == codex::CodexAvailability::Ready
                && result.auth_mode != current.codex_auth_mode();
            let contract_changed = result.availability == codex::CodexAvailability::Ready
                && result
                    .contract
                    .as_ref()
                    .is_none_or(|contract| !current.codex_contract_matches(contract));
            let explicitly_unusable = matches!(
                result.availability,
                codex::CodexAvailability::NotInstalled
                    | codex::CodexAvailability::NotAuthenticated
                    | codex::CodexAvailability::Unsupported
                    | codex::CodexAvailability::MissingCapability
            );
            if auth_changed || contract_changed || explicitly_unusable {
                let auth_value = result
                    .auth_mode
                    .map(|auth_mode| serde_json::Value::String(auth_mode.as_str().into()))
                    .unwrap_or(serde_json::Value::Null);
                let version_value = result
                    .version
                    .clone()
                    .map(serde_json::Value::String)
                    .unwrap_or(serde_json::Value::Null);
                let executable_path_value = result
                    .executable_path
                    .clone()
                    .map(serde_json::Value::String)
                    .unwrap_or(serde_json::Value::Null);
                let raw_version_value = result
                    .contract
                    .as_ref()
                    .map(|contract| serde_json::Value::String(contract.raw_version.clone()))
                    .unwrap_or(serde_json::Value::Null);
                let executable_sha256_value = result
                    .contract
                    .as_ref()
                    .map(|contract| serde_json::Value::String(contract.executable_sha256.clone()))
                    .unwrap_or(serde_json::Value::Null);
                let capability_fingerprint_value = result
                    .contract
                    .as_ref()
                    .map(|contract| {
                        serde_json::Value::String(contract.capability_fingerprint.clone())
                    })
                    .unwrap_or(serde_json::Value::Null);
                if let Err(_error) = codex::with_policy_change_if(policy_epoch, || {
                    if settings::Settings::load().llm_provider() != "codex" {
                        return Err("codex_request_stale".into());
                    }
                    let mut pairs = vec![
                        ("local_only".into(), true.into()),
                        ("codex_auth_kind".into(), auth_value),
                        ("codex_cli_path".into(), executable_path_value),
                        ("codex_cli_version".into(), version_value),
                        ("codex_cli_raw_version".into(), raw_version_value),
                        ("codex_executable_sha256".into(), executable_sha256_value),
                        (
                            "codex_capability_fingerprint".into(),
                            capability_fingerprint_value,
                        ),
                    ];
                    pairs.extend(settings::cloud_consent_revoked());
                    pairs.extend(settings::codex_context_consent_revoked());
                    save_keys(pairs)
                }) {
                    tracing::error!("failed to persist Codex safety revocation: [details omitted]");
                    result.availability = codex::CodexAvailability::ProbeFailed;
                    result.error_code = Some("policy_update_failed".into());
                }
            }
        }
        result
    })
    .await
    .unwrap_or_else(|_| codex::CodexStatus {
        availability: codex::CodexAvailability::ProbeFailed,
        version: None,
        auth_mode: None,
        executable_path: None,
        error_code: Some("probe_join_failed".into()),
        contract: None,
    })
}

#[tauri::command]
async fn enable_codex_provider(
    share_context_terms: bool,
    confirmed: bool,
) -> Result<LlmConfig, String> {
    off_main(move || {
        if !confirmed {
            return Err("啟用 Codex 前必須明確確認校字與雲端資料傳送".into());
        }
        let (current, policy_epoch) = codex::policy_snapshot(settings::Settings::load);
        if current.llm_provider() != "codex" {
            return Err("codex_request_stale".into());
        }
        if share_context_terms && !current.context_enabled() {
            return Err("螢幕上下文已關閉，無法啟用畫面詞彙分享".into());
        }
        let probe = codex::probe(current.codex_cli_path().as_deref());
        if probe.availability != codex::CodexAvailability::Ready {
            return Err(match probe.availability {
                codex::CodexAvailability::NotInstalled => "codex_not_installed",
                codex::CodexAvailability::NotAuthenticated => "codex_auth_required",
                codex::CodexAvailability::Unsupported
                | codex::CodexAvailability::MissingCapability => "codex_unsupported",
                _ => "codex_unavailable",
            }
            .into());
        }
        let auth_mode = probe.auth_mode.ok_or("codex_auth_required")?;
        let contract = probe.contract.as_ref().ok_or("codex_unsupported")?;
        let target = codex::contract_consent_target(auth_mode, contract);
        let context_target = format!("{target}:context-terms-v1");
        let cli_version = contract.version.clone();
        let raw_version = contract.raw_version.clone();
        let executable_sha256 = contract.executable_sha256.clone();
        let capability_fingerprint = contract.capability_fingerprint.clone();
        codex::with_policy_change_if(policy_epoch, || {
            let latest = settings::Settings::load();
            if latest.llm_provider() != "codex" {
                return Err("codex_request_stale".into());
            }
            save_keys(vec![
                ("llm_provider".into(), "codex".into()),
                ("polish_mode".into(), "correct".into()),
                ("local_only".into(), false.into()),
                (
                    "correct_consent_version".into(),
                    settings::CORRECT_CONSENT_VERSION.into(),
                ),
                (
                    "codex_auth_kind".into(),
                    serde_json::Value::String(auth_mode.as_str().into()),
                ),
                (
                    "codex_cli_path".into(),
                    probe
                        .executable_path
                        .map(serde_json::Value::String)
                        .unwrap_or(serde_json::Value::Null),
                ),
                (
                    "codex_cli_version".into(),
                    serde_json::Value::String(cli_version),
                ),
                (
                    "codex_cli_raw_version".into(),
                    serde_json::Value::String(raw_version),
                ),
                (
                    "codex_executable_sha256".into(),
                    serde_json::Value::String(executable_sha256),
                ),
                (
                    "codex_capability_fingerprint".into(),
                    serde_json::Value::String(capability_fingerprint),
                ),
                (
                    "cloud_consent_version".into(),
                    settings::CLOUD_CONSENT_VERSION.into(),
                ),
                (
                    "cloud_consent_target".into(),
                    serde_json::Value::String(target),
                ),
                ("cloud_consent_origin".into(), serde_json::Value::Null),
                (
                    "codex_share_context_terms".into(),
                    share_context_terms.into(),
                ),
                (
                    "codex_context_consent_version".into(),
                    if share_context_terms {
                        settings::CODEX_CONTEXT_CONSENT_VERSION.into()
                    } else {
                        0.into()
                    },
                ),
                (
                    "codex_context_consent_target".into(),
                    if share_context_terms {
                        serde_json::Value::String(context_target)
                    } else {
                        serde_json::Value::Null
                    },
                ),
            ])
        })?;
        Ok(llm_config_now())
    })
    .await?
}

#[tauri::command]
async fn set_codex_correction_preferences(
    correction_preferences: String,
) -> Result<LlmConfig, String> {
    off_main(move || set_codex_correction_preferences_blocking(correction_preferences)).await?
}

fn set_codex_correction_preferences_blocking(
    correction_preferences: String,
) -> Result<LlmConfig, String> {
    let (current, policy_epoch) = codex::policy_snapshot(settings::Settings::load);
    if current.llm_provider() != "codex" {
        return Err("目前未選擇 Codex".into());
    }
    let correction_preferences = correction_preferences.trim().to_string();
    if correction_preferences.chars().count() > settings::CODEX_CORRECTION_PREFERENCES_MAX_CHARS {
        return Err("校字偏好最多 1000 字".into());
    }
    codex::with_policy_change_if(policy_epoch, || {
        if settings::Settings::load().llm_provider() != "codex" {
            return Err("codex_request_stale".into());
        }
        save_key(
            "codex_correction_preferences",
            correction_preferences.into(),
        )
    })?;
    Ok(llm_config_now())
}

#[tauri::command]
async fn set_codex_context_terms_enabled(
    enabled: bool,
    confirmed: bool,
) -> Result<LlmConfig, String> {
    off_main(move || set_codex_context_terms_enabled_blocking(enabled, confirmed)).await?
}

fn set_codex_context_terms_enabled_blocking(
    enabled: bool,
    confirmed: bool,
) -> Result<LlmConfig, String> {
    let (current, policy_epoch) = codex::policy_snapshot(settings::Settings::load);
    if current.llm_provider() != "codex" {
        return Err("目前未選擇 Codex".into());
    }
    let share_context_terms = enabled;
    if share_context_terms && !current.context_enabled() {
        return Err("螢幕上下文已關閉，無法啟用畫面詞彙分享".into());
    }
    if share_context_terms && !current.codex_context_consent_valid() && !confirmed {
        return Err("啟用畫面詞彙分享前必須明確確認資料傳送".into());
    }
    let context_target = format!(
        "{}:context-terms-v1",
        current
            .codex_consent_target()
            .ok_or("codex_consent_required")?
    );
    codex::with_policy_change_if(policy_epoch, || {
        if settings::Settings::load().llm_provider() != "codex" {
            return Err("codex_request_stale".into());
        }
        save_keys(vec![
            (
                "codex_share_context_terms".into(),
                share_context_terms.into(),
            ),
            (
                "codex_context_consent_version".into(),
                if share_context_terms {
                    settings::CODEX_CONTEXT_CONSENT_VERSION.into()
                } else {
                    0.into()
                },
            ),
            (
                "codex_context_consent_target".into(),
                if share_context_terms {
                    serde_json::Value::String(context_target)
                } else {
                    serde_json::Value::Null
                },
            ),
        ])
    })?;
    Ok(llm_config_now())
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CodexTestFailureReason {
    Timeout,
    RateLimited,
    AuthRequired,
    ConsentChanged,
    Unavailable,
    OutputRejected,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum CodexTestResult {
    Success { input: String, output: String },
    Failed { reason: CodexTestFailureReason },
    Cancelled,
}

fn codex_test_failure(reason: Option<polish::PolishFallbackReason>) -> CodexTestResult {
    use polish::PolishFallbackReason;
    match reason {
        Some(PolishFallbackReason::CodexCancelled) => CodexTestResult::Cancelled,
        Some(PolishFallbackReason::CodexTimeout) => CodexTestResult::Failed {
            reason: CodexTestFailureReason::Timeout,
        },
        Some(PolishFallbackReason::CodexUsageLimited) => CodexTestResult::Failed {
            reason: CodexTestFailureReason::RateLimited,
        },
        Some(PolishFallbackReason::CodexAuthRequired) => CodexTestResult::Failed {
            reason: CodexTestFailureReason::AuthRequired,
        },
        Some(PolishFallbackReason::CloudConsentRequired) => CodexTestResult::Failed {
            reason: CodexTestFailureReason::ConsentChanged,
        },
        Some(PolishFallbackReason::CodexInvalidOutput)
        | Some(PolishFallbackReason::CodexOutputRejected) => CodexTestResult::Failed {
            reason: CodexTestFailureReason::OutputRejected,
        },
        _ => CodexTestResult::Failed {
            reason: CodexTestFailureReason::Unavailable,
        },
    }
}

#[tauri::command]
async fn test_codex_polish(
    request_id: u64,
    state: tauri::State<'_, AppState>,
) -> Result<CodexTestResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    register_codex_test_request(&state.codex_test_cancellations, request_id, cancel.clone())?;
    let worker_cancel = cancel.clone();
    let result = off_main(move || {
        if worker_cancel.load(Ordering::SeqCst) {
            return CodexTestResult::Cancelled;
        }
        let settings = settings::Settings::load();
        if settings.llm_provider() != "codex" {
            return CodexTestResult::Failed {
                reason: CodexTestFailureReason::Unavailable,
            };
        }
        let input = "今天用 Clau-de 跑 training，版本是 2.7.1，不要升級到 3.0。".to_string();
        let local_terms = vec!["Claude".to_string()];
        let result = polish::transform_with_cancel_and_terms(
            &settings,
            &input,
            "",
            &local_terms,
            &[],
            &worker_cancel,
        );
        if result.metadata.outcome == polish::PolishOutcome::Fallback {
            return codex_test_failure(result.metadata.fallback_reason);
        }
        if !result.text.contains("Claude")
            || result.text.contains("Clau-de")
            || !result.text.contains("2.7.1")
            || !result.text.contains("不要")
            || !result.text.contains("3.0")
        {
            return CodexTestResult::Failed {
                reason: CodexTestFailureReason::OutputRejected,
            };
        }
        CodexTestResult::Success {
            input,
            output: result.text,
        }
    })
    .await;
    finish_codex_test_request(&state.codex_test_cancellations, request_id, &cancel);
    result
}

#[tauri::command]
fn cancel_codex_test(request_id: u64, state: tauri::State<'_, AppState>) -> bool {
    cancel_codex_test_request(&state.codex_test_cancellations, request_id)
}

fn cancel_codex_test_request(
    registry: &Mutex<CodexTestCancellationRegistry>,
    request_id: u64,
) -> bool {
    let mut registry = registry.lock().unwrap();
    match registry.entries.entry(request_id) {
        Entry::Occupied(entry) => {
            if let CodexTestCancellation::Active(cancel) = entry.get() {
                codex::cancel_request(cancel);
            }
            true
        }
        Entry::Vacant(entry) => {
            entry.insert(CodexTestCancellation::CancelledBeforeStart);
            registry.tombstone_order.push_back(request_id);
            while registry.tombstone_order.len() > MAX_CODEX_TEST_CANCEL_TOMBSTONES {
                if let Some(expired) = registry.tombstone_order.pop_front() {
                    if matches!(
                        registry.entries.get(&expired),
                        Some(CodexTestCancellation::CancelledBeforeStart)
                    ) {
                        registry.entries.remove(&expired);
                    }
                }
            }
            true
        }
    }
}

fn register_codex_test_request(
    registry: &Mutex<CodexTestCancellationRegistry>,
    request_id: u64,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    let mut registry = registry.lock().unwrap();
    match registry.entries.entry(request_id) {
        Entry::Occupied(mut entry) => match entry.get() {
            CodexTestCancellation::Active(_) => Err("codex_test_duplicate".into()),
            CodexTestCancellation::CancelledBeforeStart => {
                cancel.store(true, Ordering::SeqCst);
                entry.insert(CodexTestCancellation::Active(cancel));
                registry
                    .tombstone_order
                    .retain(|existing| *existing != request_id);
                Ok(())
            }
        },
        Entry::Vacant(entry) => {
            entry.insert(CodexTestCancellation::Active(cancel));
            Ok(())
        }
    }
}

fn finish_codex_test_request(
    registry: &Mutex<CodexTestCancellationRegistry>,
    request_id: u64,
    cancel: &Arc<AtomicBool>,
) {
    let mut registry = registry.lock().unwrap();
    let owns_entry = matches!(
        registry.entries.get(&request_id),
        Some(CodexTestCancellation::Active(active)) if Arc::ptr_eq(active, cancel)
    );
    if owns_entry {
        registry.entries.remove(&request_id);
    }
}

#[tauri::command]
async fn set_llm_key(key: String) -> Result<(), String> {
    off_main(move || {
        let base_url = settings::Settings::load().llm_base_url();
        polish::set_api_key_for(&base_url, &key).map_err(|e| e.to_string())?;
        if let Some(id) = polish::shared_key_service(&base_url) {
            // 與語音辨識同一把：換金鑰後解除該服務因舊金鑰而起的暫停。
            stt::health::global().clear_provider(id);
        }
        Ok(())
    })
    .await?
}

/// 命令失敗的結構化回傳：前端依 `code` 分類，`message` 只負責顯示，
/// 不再拿中文句子做比對（i18n 遷移第一步）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct CommandError {
    code: &'static str,
    message: String,
}

impl CommandError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// 用固定樣例測潤飾設定；回傳整理後文字。
/// 失敗時 `code` 為 `HttpFailureKind` 的英文碼（auth／model_not_found／…）
/// 或 raw_mode／blocked／fallback／internal。
#[tauri::command]
async fn test_polish(state: tauri::State<'_, AppState>) -> Result<String, CommandError> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let settings = settings::Settings::load();
        if settings.polish_mode() == settings::PolishMode::Raw {
            return Err(CommandError::new(
                "raw_mode",
                "RAW 模式不會呼叫整理引擎；請先選擇 CLEAN 或 ORGANIZE",
            ));
        }
        if let Some(reason) = polish::blocked_reason(&settings) {
            return Err(CommandError::new(
                "blocked",
                format!("目前安全退回 RAW：{reason}"),
            ));
        }
        // 8–12 GB 與 Intel Mac 不讓 Whisper 與 4B LLM 同時駐留（同聽寫的交接規則）。
        // 只在閒置且 STT 沒被占用時卸載，不讓設定頁測試卡在正在進行的本機轉錄後面。
        let low_memory_builtin =
            hardware::low_memory_mode() && settings.llm_provider() == "builtin";
        if low_memory_builtin && core.sm.lock_or_recover().state() == State::Idle {
            if let Ok(mut engine) = core.engine.try_lock() {
                if engine.is_loaded() {
                    engine.unload();
                }
            }
        }
        let result = polish::transform(
            &settings,
            "嗯我們用 PyTorch，那個，跑訓練",
            "PyTorch training pipeline",
        );
        // 測完就卸 LLM：低記憶體機每段聽寫整理完本來就會卸，保持熱載沒有好處。
        if low_memory_builtin {
            llm::unload_blocking();
        }
        if result.metadata.outcome == polish::PolishOutcome::Fallback {
            if let Some(detail) = result.metadata.fallback_detail {
                return Err(CommandError::new(detail.as_str(), detail.user_message()));
            }
            return Err(CommandError::new(
                "fallback",
                format!(
                    "整理失敗，已安全退回原文：{:?}",
                    result.metadata.fallback_reason
                ),
            ));
        }
        Ok(result.text)
    })
    .await
    .map_err(|e| CommandError::new("internal", e.to_string()))?
}

// ─── 字典與上下文 ────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
struct DictEntry {
    from: String,
    to: String,
}

#[tauri::command]
fn get_dictionary() -> Vec<DictEntry> {
    settings::Settings::load()
        .dictionary()
        .into_iter()
        .map(|(from, to)| DictEntry { from, to })
        .collect()
}

/// Merge one explicitly confirmed correction without replacing other saved terms.
#[tauri::command]
fn add_dictionary_entry(
    from: String,
    to: String,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let from = from.trim();
    let to = to.trim();
    if from.is_empty()
        || to.is_empty()
        || from == to
        || from.chars().count() > 200
        || to.chars().count() > 200
    {
        return Err("請填寫「常被聽成」和「應該是」，兩格不能一樣，每格最多 200 字。".into());
    }
    codex::with_policy_change(|| {
        let mut entries = settings::Settings::load().dictionary();
        if let Some((_, existing)) = entries.iter().find(|(source, _)| source == from) {
            if existing != to {
                return Err(
                    "字典裡已經有這個「常被聽成」，但「應該是」不一樣；請到「字典」確認後再改。"
                        .into(),
                );
            }
            return Ok(());
        }
        entries.push((from.to_string(), to.to_string()));
        let map: serde_json::Map<String, serde_json::Value> = entries
            .iter()
            .map(|(source, target)| (source.clone(), target.clone().into()))
            .collect();
        save_key("dictionary", map.into())?;
        *state.core.dict.lock().unwrap() = entries;
        Ok(())
    })
}

/// 整份覆寫字典（UI 是小清單，整存最單純）；同步熱更新 pipeline。
#[tauri::command]
fn set_dictionary(
    entries: Vec<DictEntry>,
    state: tauri::State<AppState>,
) -> Result<(), CommandError> {
    let mut map = serde_json::Map::new();
    for e in &entries {
        let from = e.from.trim();
        let to = e.to.trim();
        if !from.is_empty() && !to.is_empty() {
            if map
                .get(from)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|existing| existing != to)
            {
                return Err(CommandError::new(
                    "rule_conflict",
                    "同一個「常被聽成」有兩個不同的「應該是」，請只留一個再儲存。",
                ));
            }
            map.insert(from.to_string(), serde_json::Value::String(to.to_string()));
        }
    }
    let update = || {
        save_key("dictionary", serde_json::Value::Object(map))
            .inspect_err(|error| tracing::warn!(%error, "dictionary replacement save failed"))?;
        *state.core.dict.lock().unwrap() = settings::Settings::load().dictionary();
        Ok(())
    };
    codex::with_policy_change(update).map_err(|e| CommandError::new("save_failed", e))
}

#[tauri::command]
fn set_context_enabled(enabled: bool, state: tauri::State<AppState>) -> Result<(), String> {
    state.core.audio_recovery.clear();
    let update = || {
        if !enabled {
            *state.core.last_context.lock().unwrap() = None;
            *state.core.context_capture.lock().unwrap() = None;
            let mut pairs = vec![("context_enabled".into(), false.into())];
            pairs.extend(settings::codex_context_consent_revoked());
            save_keys(pairs)
        } else {
            save_key("context_enabled", serde_json::Value::Bool(true))
        }
    };
    codex::with_policy_change(update)
}

#[tauri::command]
fn get_context_audit(state: tauri::State<AppState>) -> Option<context::ContextSnapshot> {
    state.core.last_context.lock().unwrap().clone()
}

#[tauri::command]
fn clear_context_audit(state: tauri::State<AppState>) {
    *state.core.last_context.lock().unwrap() = None;
}

/// 首次設定的持久化完成點。前端只會在本次麥克風測試通過後呼叫；
/// 後端再獨立驗證輔助使用／熱鍵與模型完整性，不接受單純的 UI 旗標。
/// `skipped_practice`：使用者在「試說一句」按了略過（例如外接鍵盤沒有 fn 鍵、稍後再試），
/// 只免除「完成一次貼上」這一項，其餘檢查照舊。
#[tauri::command]
async fn complete_setup(
    skipped_practice: Option<bool>,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let core = state.core.clone();
    let mic_test_passed = state.mic_test_passed.clone();
    off_main(move || {
        microphone_permission::status().ensure_authorized()?;
        if !accessibility_trusted() || !HOTKEY_ACTIVE.load(Ordering::SeqCst) {
            return Err("輔助使用權限或快捷鍵尚未就緒".into());
        }
        let spec = *core.active_model.lock().unwrap();
        let current = settings::Settings::load();
        if !stt::ready(&current, registry::model_is_verified(spec)) {
            return Err("辨識服務尚未就緒，請檢查金鑰與傳送同意，或下載本地模型。".into());
        }
        if !current.setup_completed() && !mic_test_passed.load(Ordering::SeqCst) {
            return Err("本次尚未完成麥克風收音測試".into());
        }
        if !current.setup_completed()
            && !skipped_practice.unwrap_or(false)
            && core.successful_pastes.load(Ordering::SeqCst) == 0
        {
            return Err("請先在任意輸入框完成一次真正的聽寫與貼上".into());
        }
        save_key("setup_completed", serde_json::Value::Bool(true))
    })
    .await?
}

// ─── 歷史與剪貼簿 ────────────────────────────────────────────────────────────

/// 歷史頁一次最多讀幾筆（前端同一個數字）。
const HISTORY_PAGE_MAX: usize = 5000;

/// 讀整個歷史檔並逐行解析（還會先依保留期限整理），檔案大時要一段時間：
/// 放到背景執行緒，不卡住主執行緒。
#[tauri::command]
async fn get_history(n: usize, query: Option<String>) -> Result<Vec<serde_json::Value>, String> {
    // 歷史頁「載入更多」每次多要 200 筆；搜尋本來就掃全部紀錄，只限制回傳筆數。
    let limit = n.min(HISTORY_PAGE_MAX);
    off_main(move || {
        history::search_recent(limit, query.as_deref(), &history::history_path())
            .map_err(|error| error.to_string())
    })
    .await?
}

#[derive(Serialize)]
struct ReportInfo {
    os_version: String,
    architecture: String,
    memory_gb: u64,
    log_tail: String,
}

/// 回報問題預覽：只有系統資訊與診斷 log（不含聽寫內容），由使用者看過後自己送出。
#[tauri::command]
async fn get_report_info() -> Result<ReportInfo, String> {
    off_main(|| {
        let os_version = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "未知".into());
        // 只取架構與記憶體，不需要查 Apple Intelligence。
        let profile = hardware::profile(0);
        let home = dirs::home_dir();
        let log_tail = home
            .as_ref()
            .map(|home| {
                diagnostics::report_tail(&home.join("Library/Logs/ShuoType"), Some(home), 60)
            })
            .unwrap_or_default();
        ReportInfo {
            os_version,
            architecture: profile.architecture,
            memory_gb: profile.memory_gb,
            log_tail,
        }
    })
    .await
}

#[tauri::command]
async fn get_usage_stats() -> Result<history::UsageStats, String> {
    off_main(|| history::usage_stats(&history::history_path()).map_err(|error| error.to_string()))
        .await?
}

#[tauri::command]
fn get_pending_result(state: tauri::State<AppState>) -> Option<pipeline::PendingResult> {
    state.core.pending_results.lock().unwrap().front().cloned()
}

#[tauri::command]
fn clear_pending_result(recovery_id: u64, state: tauri::State<AppState>) -> bool {
    pipeline::discard_pending_result(&state.core.pending_results, recovery_id)
}

/// 會等歷史與錄音的檔案鎖（可能正在寫長錄音），不在主執行緒做。
#[tauri::command]
async fn clear_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let core = state.core.clone();
    off_main(move || {
        stt::retry::clear_history(|| {
            core.recordings.clear().map_err(|error| error.to_string())?;
            core.audio_recovery.clear();
            crate::edit_learning::cancel();
            core.delivery.clear();
            history::clear(&history::history_path()).map_err(|error| error.to_string())?;
            core.pending_results.lock().unwrap().clear();
            pipeline::clear_history_cards(&core);
            Ok(())
        })
    })
    .await?
}

/// 刪除歷史單筆，連同跟它綁在一起的：沒有其他紀錄共用的錄音、記憶體裡同一筆交付
/// （⌃⌘V／⌃⌘Z、待取的「複製」卡片）。錄音與交付由呼叫端給，方便測試。
fn delete_history_entry_at(
    path: &std::path::Path,
    id: &str,
    recordings: &recordings::Recordings,
    forget_delivery: impl FnOnce(u64),
) -> Result<(), String> {
    let deleted = history::delete_entry(id, path).map_err(|error| error.to_string())?;
    if let Some(delivery_id) = deleted.delivery_id {
        forget_delivery(delivery_id);
    }
    if let Some(recording) = deleted.orphaned_recording {
        recordings
            .delete(&recording)
            .map_err(|_| "紀錄已刪除，但錄音沒能刪掉，請在這一列再刪一次錄音。".to_string())?;
    }
    Ok(())
}

/// 歷史頁刪除單筆。持清除世代鎖（不遞增，同清除歷史）做完：正在收尾的聽寫要嘛整組寫完
/// （歷史、⌃⌘V 記憶、待取結果）才輪到刪除，要嘛等刪完才寫；檔案改寫與 append 共用
/// history.rs 的鎖，同時寫入的新紀錄不會遺失。
#[tauri::command]
async fn delete_history_entry(id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let core = state.core.clone();
    off_main(move || {
        stt::retry::with_current_history(stt::retry::history_generation(), || {
            delete_history_entry_at(
                &history::history_path(),
                &id,
                &core.recordings,
                |delivery_id| pipeline::forget_delivery(&core, delivery_id),
            )
        })
        // 剛好被「清除歷史」搶先：這筆已經不在了。
        .unwrap_or_else(|| Err(history::DELETE_NOT_FOUND.into()))
    })
    .await?
}

/// 確認對話框問：刪這筆會不會連錄音一起刪。後端看整個歷史檔判斷（歷史頁只載入搜尋結果或
/// 最近一頁，看不到共用同一段錄音的另一筆），與 `delete_history_entry` 同一套規則。
#[tauri::command]
async fn history_entry_deletes_recording(id: String) -> Result<bool, String> {
    off_main(move || {
        history::deletes_recording(&id, &history::history_path()).map_err(|error| error.to_string())
    })
    .await?
}

#[tauri::command]
fn set_history_enabled(enabled: bool, state: tauri::State<AppState>) -> Result<(), String> {
    state.core.recordings.cancel_retry();
    state.core.recordings.invalidate_pending_writes();
    save_key("history_enabled", serde_json::Value::Bool(enabled))
}

#[tauri::command]
fn set_recording_feedback(key: String, enabled: bool) -> Result<(), String> {
    if !matches!(key.as_str(), "mute_while_recording" | "recording_sounds") {
        return Err("未知的聲音設定".into());
    }
    save_key(&key, enabled.into())
}

#[derive(Serialize)]
struct UpdateView {
    current: &'static str,
    latest: Option<String>,
    newer: bool,
    skipped: bool,
    enabled: bool,
    /// 這個版本能不能在 App 內直接更新（只有發布流程編出的版本可以）。
    can_install: bool,
    error: Option<String>,
}

/// 有新版通知。force=false（啟動與定時）在關閉檢查時不連網、24 小時內沿用上次結果；
/// force=true 是使用者在關於頁按「檢查更新」。
#[tauri::command]
async fn check_for_update(app: tauri::AppHandle, force: bool) -> Result<UpdateView, String> {
    let can_install = update_install::configured(app.config());
    let loaded = off_main(move || {
        let settings = settings::Settings::load();
        let enabled = settings.update_check_enabled();
        let view = UpdateView {
            current: updates::CURRENT,
            latest: None,
            newer: false,
            skipped: false,
            enabled,
            can_install,
            error: None,
        };
        (view, settings.update_skipped_version())
    })
    .await;
    let (mut view, skipped_version) = loaded?;
    if !force && !view.enabled {
        return Ok(view);
    }
    let latest = match off_main(move || updates::cached(force)).await? {
        Some(latest) => Ok(latest),
        None => {
            // 能在 App 內更新的版本讀 latest.json，其餘查 GitHub API。
            let fetched = if can_install {
                update_install::feed_latest(&app).await
            } else {
                off_main(|| updates::fetch_latest(updates::REPO)).await?
            };
            if let Ok(latest) = &fetched {
                let latest = latest.clone();
                off_main(move || updates::remember(&latest)).await?;
            }
            fetched
        }
    };
    match latest {
        Ok(Some(release)) => {
            view.newer = updates::is_newer(updates::CURRENT, &release.version);
            view.skipped =
                view.newer && skipped_version.as_deref() == Some(release.version.as_str());
            view.latest = Some(release.version);
        }
        Ok(None) => {}
        Err(error) => view.error = Some(error.to_string()),
    }
    Ok(view)
}

#[tauri::command]
fn set_update_check_enabled(enabled: bool) -> Result<(), String> {
    save_key("update_check_enabled", enabled.into())
}

#[tauri::command]
fn skip_update_version(version: String) -> Result<(), String> {
    save_key("update_skipped_version", version.into())
}

/// 使用者按下「更新」：下載新版、驗證更新簽章、替換 App，再重新啟動。
/// 進度經 `update-install` 事件送到前端；聽寫或模型下載進行中不開始。
#[tauri::command]
async fn install_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), update_install::InstallError> {
    let core = state.core.clone();
    let idle_core = core.clone();
    let downloads = [state.downloading.clone(), state.llm_downloading.clone()];
    update_install::run(
        app,
        move || {
            if core.sm.lock_or_recover().state() != State::Idle {
                Some("聽寫進行中，結束後再更新。")
            } else if downloads
                .iter()
                .any(|slot| slot.lock_or_recover().is_some())
            {
                Some("模型下載中，完成或取消後再更新。")
            } else {
                None
            }
        },
        move || idle_core.sm.lock_or_recover().state() == State::Idle,
    )
    .await
}

/// 只打開這個 repo 的 Releases 頁（網址來自 GitHub 回應並經白名單檢查，前端不能指定）。
#[tauri::command]
fn open_release_page(app: tauri::AppHandle) -> Result<(), String> {
    let release = updates::cached_release().ok_or("尚未取得新版資訊")?;
    if !updates::release_page_allowed(updates::REPO, &release.url) {
        return Err("新版網址不正確".into());
    }
    open_url(&app, release.url, Some(BROWSER_FAILED))
}

/// 只打開這個 repo 的 GitHub 首頁（網址由後端決定，前端不能指定）。
#[tauri::command]
fn open_project_page(app: tauri::AppHandle) -> Result<(), String> {
    open_url(&app, updates::project_url(), Some(BROWSER_FAILED))
}

/// 打開這個 repo 的「新增 issue」頁（回報問題用；網址由後端決定）。
#[tauri::command]
fn open_issue_page(app: tauri::AppHandle) -> Result<(), String> {
    open_url(
        &app,
        format!("{}/issues/new", updates::project_url()),
        Some(BROWSER_FAILED),
    )
}

#[tauri::command]
fn set_typing_hint_enabled(enabled: bool, state: tauri::State<AppState>) -> Result<(), String> {
    let mut monitor = state.typing_hint.lock().unwrap();
    save_key("typing_hint_enabled", enabled.into())?;
    if let Some(mut old) = monitor.take() {
        old.stop();
    }
    if enabled && !SHUTTING_DOWN.load(Ordering::SeqCst) {
        *monitor = Some(typing_hint_monitor::Monitor::start(state.core.clone()));
    }
    Ok(())
}

#[tauri::command]
fn set_typing_speed_cpm(value: f64) -> Result<(), String> {
    if !value.is_finite() || value <= 0.0 || value > 1000.0 {
        return Err("打字速度需介於 1–1000 字／分鐘".into());
    }
    save_key("typing_speed_cpm", value.into())
}

#[tauri::command]
fn set_autostart(enabled: bool, app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|error| error.to_string())
}

/// 改成 `value` 會刪掉幾筆既有歷史文字（設定頁先確認用；不改檔案）。
#[tauri::command]
async fn count_history_to_prune(value: String) -> Result<usize, String> {
    off_main(move || {
        history::count_pruned(&history::history_path(), &value).map_err(|error| error.to_string())
    })
    .await?
}

#[tauri::command]
async fn set_history_retention(
    value: String,
    confirmed_clear: bool,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    if !matches!(value.as_str(), "forever" | "30d" | "7d" | "24h" | "none") {
        return Err("未知的保留期限".into());
    }
    if value == "none" && !confirmed_clear {
        return Err("請先確認清除既有紀錄與錄音".into());
    }
    let core = state.core.clone();
    off_main(move || {
        core.recordings.cancel_retry();
        core.recordings.invalidate_pending_writes();
        save_key("history_retention", value.clone().into())?;
        if value == "none" {
            history::clear(&history::history_path()).map_err(|error| error.to_string())?;
            core.recordings.clear().map_err(|error| error.to_string())?;
        } else {
            history::prune(&history::history_path(), &value).map_err(|error| error.to_string())?;
            core.recordings
                .cleanup(settings::Settings::load().recording_retention_days())
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    })
    .await?
}

#[derive(Serialize)]
struct RecordingsOverview {
    entries: Vec<recordings::Recording>,
    history_enabled: bool,
    provider: String,
    running_id: Option<String>,
}

/// 手動重試的辨識（快速重試與歷史錄音共用）：雲端走 `stt::retry::transcribe`，本機走
/// [`retry_transcribe_locally`]。要不要 `touch_stt` 兩條路徑規則不同，由呼叫端決定。
fn retry_transcribe(
    core: &pipeline::Core,
    route: stt::provider::ProviderId,
    samples: &[f32],
    terms: &[String],
    settings: &settings::Settings,
    cancel: &AtomicBool,
    local_model: &'static str,
) -> (anyhow::Result<String>, stt::failover::Attempt) {
    if route.is_cloud() {
        let outcome = stt::retry::transcribe(
            route,
            samples,
            terms,
            settings,
            cancel,
            &core.audio_start_gate,
        );
        (outcome.result.map_err(anyhow::Error::from), outcome.attempt)
    } else {
        retry_transcribe_locally(&core.engine, samples, cancel, route, local_model)
    }
}

/// 手動重試的結果放進待取佇列最前面（結果走複製卡片，不自動貼上）。
fn push_manual_retry_result(core: &pipeline::Core, raw: &str, text: &str, delivery_id: u64) {
    core.pending_results
        .lock()
        .unwrap()
        .push_front(pipeline::PendingResult::new(
            raw.to_owned(),
            text.to_owned(),
            "manual_retry",
            Some(delivery_id),
        ));
}

/// 手動重試的本機路線（歷史錄音與快速重試共用）：不加詞彙，音訊不出機器，
/// 稽核欄位與雲端重試同格式。
fn retry_transcribe_locally(
    engine: &Mutex<Box<dyn stt::SttEngine>>,
    samples: &[f32],
    cancel: &AtomicBool,
    route: stt::provider::ProviderId,
    model: &'static str,
) -> (anyhow::Result<String>, stt::failover::Attempt) {
    let started = std::time::Instant::now();
    // 低記憶體機先清掉內建 LLM 再補載 STT；音訊復原與歷史重試共用這條規則。
    if hardware::low_memory_mode() {
        llm::unload_blocking();
    }
    let result = (|| -> anyhow::Result<String> {
        let mut engine = engine.lock().unwrap();
        if cancel.load(Ordering::SeqCst) || SHUTTING_DOWN.load(Ordering::SeqCst) {
            anyhow::bail!("重試已取消。");
        }
        if !engine.is_loaded() {
            engine.load()?;
        }
        // 取消重試或結束 App 時中止解碼，不讓下一段聽寫等它跑完。
        engine.transcribe_cancellable(
            &stt::SttRequest {
                audio: samples,
                language: Some("zh"),
                initial_prompt: None,
            },
            cancel,
        )
    })();
    let outcome = if result.is_ok() {
        "ok"
    } else if cancel.load(Ordering::SeqCst) {
        "cancelled"
    } else {
        "rejected"
    };
    (
        result,
        stt::failover::Attempt {
            id: route,
            model,
            outcome,
            ms: started.elapsed().as_millis() as u64,
            sent: false,
        },
    )
}

#[tauri::command]
async fn get_recordings(state: tauri::State<'_, AppState>) -> Result<RecordingsOverview, String> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let settings = settings::Settings::load();
        Ok(RecordingsOverview {
            entries: core
                .recordings
                .cleanup(settings.recording_retention_days())
                .map_err(|e| e.to_string())?,
            history_enabled: settings.history_enabled(),
            provider: core.route_now(&settings).as_str().into(),
            running_id: core.recordings.active_retry(),
        })
    })
    .await
    .map_err(|_| "無法讀取錄音。".to_string())?
}

#[tauri::command]
async fn delete_recording(id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let store = state.core.recordings.clone();
    tauri::async_runtime::spawn_blocking(move || store.delete(&id).map_err(|e| e.to_string()))
        .await
        .map_err(|_| "無法刪除錄音。".to_string())?
}

#[tauri::command]
fn cancel_recording_retry(state: tauri::State<AppState>) {
    state.core.recordings.cancel_retry();
}

#[tauri::command]
async fn retry_recording(
    id: String,
    provider: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<String> {
        let (job, settings, route, local_model, audit) = {
            let _gate = core.audio_start_gate.lock().unwrap();
            if core.sm.lock_or_recover().state() != State::Idle {
                anyhow::bail!("請等目前聽寫結束後再重試。");
            }
            if core
                .audio_recovery
                .status()
                .is_some_and(|clip| clip.running)
            {
                anyhow::bail!("上一段音訊正在重新辨識，請先完成或取消。");
            }
            let settings = settings::Settings::load();
            let spec = *core.active_model.lock().unwrap();
            let route = stt::effective_route(
                &settings,
                chrono::Utc::now(),
                registry::ready_for_route(spec),
            );
            if provider != route.as_str() {
                anyhow::bail!("辨識服務已變更，請重新確認重試。");
            }
            let audit = stt::retry::History::new(Some(&id));
            (
                core.recordings
                    .begin(&id, settings.recording_retention_days())?,
                settings,
                route,
                spec.id,
                audit,
            )
        };
        // 歷史重試只送音訊，不擷取畫面、不加詞彙、不潤飾或自動貼上。
        let (raw_result, attempt) = retry_transcribe(
            &core,
            route,
            &job.samples,
            &[],
            &settings,
            &job.cancel,
            local_model,
        );
        if raw_result.is_ok() {
            core.touch_stt();
        }
        let result = (|| -> anyhow::Result<stt::retry::RetryText> {
            let raw = raw_result?;
            let (raw, text) = recovered_texts(&raw, &core.dict.lock().unwrap());
            if raw.trim().is_empty() {
                anyhow::bail!("辨識沒有回傳文字，錄音仍保留，可檢查服務後再試。");
            }
            let _gate = core.audio_start_gate.lock().unwrap();
            job.publish(|| {
                let delivery_id = history::next_delivery_id();
                push_manual_retry_result(&core, &raw, &text, delivery_id);
                Ok(stt::retry::RetryText {
                    raw,
                    text,
                    delivery_id,
                })
            })
        })();
        audit.record(
            &result,
            &attempt,
            job.samples.len() as f64 / 16000.0,
            0,
            &settings,
            &job.cancel,
        );
        result.map(|text| text.text)
    })
    .await
    .map_err(|_| "重新辨識未能完成；錄音仍可從歷史取回。".to_string())?
    .map_err(|error| error.to_string())
}

/// 兩條重試路徑共用的後處理，回傳（原文, 套字典後文字）。順序與一般聽寫一致：
/// 先繁化與統一標點，再套字典——字典多以繁體輸入，先套字典會對不上本機 Whisper、
/// Gemini 等回傳的簡體。
fn recovered_texts(raw: &str, dict: &[(String, String)]) -> (String, String) {
    let raw = textproc::base_text(raw);
    let text = textproc::normalize_cjk_punct(&textproc::apply_dict(&raw, dict));
    (raw, text)
}

#[cfg(test)]
mod recovered_texts_tests {
    #[test]
    fn simplified_transcript_matches_traditional_dictionary() {
        let dict = vec![("克勞德".to_string(), "Claude".to_string())];
        let (raw, text) = super::recovered_texts("我用克劳德写程式,很方便", &dict);
        assert_eq!(raw, "我用克勞德寫程式，很方便");
        assert_eq!(text, "我用Claude寫程式，很方便");
    }
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    inject::copy_to_clipboard(&text).map_err(|e| e.to_string())
}

// ─── 熱鍵 ─────────────────────────────────────────────────────────────────────

static HOTKEY_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOTKEY_WIRING: Mutex<()> = Mutex::new(());
static HOTKEY_DISABLED_ACTIONS: Mutex<Vec<hotkey::DisabledAction>> = Mutex::new(Vec::new());

fn wire_hotkey(core: &Arc<pipeline::Core>) -> Result<(), String> {
    // Background permission polling and the UI retry can arrive together.
    // Register one listener only; duplicate listeners can emit duplicate key events.
    let _registration = HOTKEY_WIRING.lock().unwrap();
    if HOTKEY_ACTIVE.load(Ordering::SeqCst) {
        return Ok(());
    }
    let (bindings, mut disabled) = settings::Settings::load()
        .usable_hotkey_bindings()
        .map_err(|e| e.to_string())?;
    let service = hotkey::start(bindings).map_err(|e| e.to_string())?;
    disabled.extend(service.disabled_actions.iter().cloned());
    *HOTKEY_DISABLED_ACTIONS.lock().unwrap() = disabled;
    HOTKEY_ACTIVE.store(true, Ordering::SeqCst);
    let tx = core.msg_tx.clone();
    let events = service.events;
    std::thread::spawn(move || {
        for ev in events {
            if tx.send(pipeline::Msg::Hotkey(ev)).is_err() {
                break;
            }
        }
        HOTKEY_ACTIVE.store(false, Ordering::SeqCst);
    });
    *core.esc_ctl.lock().unwrap() = service.esc_ctl;
    Ok(())
}

fn apply_bindings(core: &pipeline::Core, bindings: hotkey::Bindings) -> Result<(), String> {
    if !HOTKEY_ACTIVE.load(Ordering::SeqCst) {
        return Ok(());
    }
    let (reply, rx) = crossbeam_channel::bounded(1);
    core.esc_ctl
        .lock()
        .unwrap()
        .send(hotkey::Ctl::SetBindings(bindings, reply))
        .map_err(|_| "快捷鍵服務已停止".to_string())?;
    rx.recv().map_err(|_| "快捷鍵服務已停止".to_string())?
}

#[tauri::command]
fn set_action_hotkey(
    action: String,
    combo: String,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    if !matches!(
        action.as_str(),
        "hotkey"
            | "paste_last_hotkey"
            | "revert_raw_hotkey"
            | "rewrite_hotkey"
            | "translate_hotkey"
    ) {
        return Err("未知的快捷鍵動作".into());
    }
    let _guard = HOTKEY_WIRING.lock().unwrap();
    let mut settings = settings::Settings::load();
    let (previous, previously_disabled) = settings
        .usable_hotkey_bindings()
        .map_err(|e| e.to_string())?;
    if action == "hotkey" && combo.trim().is_empty() {
        return Err("聽寫快捷鍵不能關閉".into());
    }
    settings.raw.insert(action.clone(), combo.clone().into());
    let (bindings, disabled) = settings
        .usable_hotkey_bindings()
        .map_err(|e| format!("無效的快捷鍵：{e}"))?;
    if action != "hotkey" {
        if let Some(reason) = disabled.iter().find(|item| item.action == action) {
            return Err(reason.message.clone());
        }
    } else if disabled.iter().any(|item| {
        !previously_disabled
            .iter()
            .any(|old| old.action == item.action)
    }) {
        return Err("聽寫快捷鍵與動作衝突，請先更換動作快捷鍵".into());
    }
    // 正在按住舊鍵時先讓 dispatcher 收尾，避免 release 遺失。
    if action == "hotkey" {
        let session = state.core.sm.lock_or_recover().session();
        let _ = state.core.msg_tx.send(pipeline::Msg::ForceStop(session));
    }
    apply_bindings(&state.core, bindings)?;
    if let Err(error) = save_key(&action, combo.into()) {
        let _ = apply_bindings(&state.core, previous);
        return Err(error);
    }
    *HOTKEY_DISABLED_ACTIONS.lock().unwrap() = disabled;
    Ok(())
}

/// 首次設定練習框 focus／blur 時呼叫；只接受主視窗，旗標只在記憶體並會逾時。
#[tauri::command]
fn set_practice_target(window: tauri::Window, state: tauri::State<AppState>, active: bool) {
    let accepted = practice_target::accepts_window(window.label());
    state
        .core
        .practice_target
        .set(active && accepted, std::time::Instant::now());
}

#[tauri::command]
fn open_dictation_practice() -> Result<(), String> {
    run_open(
        &["-a", "TextEdit"],
        "無法打開 TextEdit，請手動打開任意文字編輯器。",
    )
}

/// 打開 系統設定 → 隱私與安全性 → 輔助使用（授權引導用）
#[tauri::command]
fn open_accessibility_settings(app: tauri::AppHandle) -> Result<(), String> {
    open_url(
        &app,
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        None,
    )
}

/// 「系統設定 → 隱私權與安全性 → 麥克風」；設定頁按鈕與麥克風卡片共用。
pub(crate) const MICROPHONE_PRIVACY_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

#[tauri::command]
fn open_microphone_settings(app: tauri::AppHandle) -> Result<(), String> {
    open_url(&app, MICROPHONE_PRIVACY_URL, None)
}

/// macOS 13 起的「系統設定 → 鍵盤」。主聽寫鍵是 Fn 時，引導使用者把
/// 「按下 🌐 鍵時」改成「不執行任何動作」，否則按 Fn 會跳表情符號或系統聽寫。
const KEYBOARD_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.Keyboard-Settings.extension";

#[tauri::command]
fn open_keyboard_settings() -> Result<(), String> {
    run_open(
        &[KEYBOARD_SETTINGS_URL],
        "無法打開鍵盤設定，請手動前往「系統設定 → 鍵盤」。",
    )
}

fn current_app_path() -> Result<std::path::PathBuf, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .unwrap_or(&executable)
        .to_path_buf())
}

#[derive(Serialize)]
struct PermissionDiagnostics {
    app_path: String,
    bundle_id: String,
    ad_hoc: bool,
}

#[tauri::command]
async fn get_permission_diagnostics(
    app: tauri::AppHandle,
) -> Result<PermissionDiagnostics, String> {
    off_main(move || {
        let path = current_app_path()?;
        let ad_hoc = std::process::Command::new("/usr/bin/codesign")
            .args(["-dv", "--verbose=2"])
            .arg(&path)
            .output()
            .ok()
            .is_some_and(|out| String::from_utf8_lossy(&out.stderr).contains("Signature=adhoc"));
        Ok(PermissionDiagnostics {
            app_path: path.display().to_string(),
            bundle_id: app.config().identifier.clone(),
            ad_hoc,
        })
    })
    .await?
}

#[tauri::command]
fn reveal_current_app(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(current_app_path()?)
        .map_err(|e| e.to_string())
}

/// 「已勾選卻仍顯示未啟用」的解法：無正式簽章的 app 每次重建簽章雜湊都變，
/// macOS 的輔助使用授權綁簽章——舊條目看似勾選、實際對新版無效，重新勾選
/// 也救不回來。tccutil 清掉本 app 的舊條目後重新觸發系統詢問；授權後
/// init_core 的輪詢執行緒會自動接上熱鍵，不用重開 app。
#[tauri::command]
fn reset_accessibility(app: tauri::AppHandle) -> Result<(), String> {
    let id = app.config().identifier.clone();
    let out = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", "Accessibility", &id])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    #[cfg(target_os = "macos")]
    let _ = macos_accessibility_client::accessibility::application_is_trusted_with_prompt();
    Ok(())
}

/// 使用者授予輔助使用權限後，不用重啟就能啟用熱鍵。
#[tauri::command]
fn retry_hotkey(state: tauri::State<AppState>) -> Result<bool, String> {
    if !accessibility_trusted() {
        return Ok(false);
    }
    wire_hotkey(&state.core)?;
    Ok(true)
}

// ─── 進入點 ───────────────────────────────────────────────────────────────────

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[derive(Default)]
struct RecoveryNotice(Mutex<Option<pipeline::DictationEvent>>);

#[tauri::command]
fn get_recovery_notice(state: tauri::State<RecoveryNotice>) -> Option<pipeline::DictationEvent> {
    state.0.lock().unwrap().clone()
}

#[tauri::command]
fn dismiss_recovery(app: tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("recovery") {
        let _ = window.hide();
    }
}

#[tauri::command]
fn open_recovery_settings(app: tauri::AppHandle) {
    show_main_window(&app);
    let _ = app.emit("navigate-page", "speech");
    dismiss_recovery(app);
}

/// 復原視窗只給規則表的 A 級（SPEC D19）；不搶使用者正在輸入的視窗。
fn dictation_event_requires_attention(event: &pipeline::DictationEvent) -> bool {
    event.phase == "finished" && event.outcome.is_some_and(feedback::needs_recovery_window)
}

fn requested_page(argv: &[String]) -> Option<&'static str> {
    argv.iter().find_map(|arg| match arg.as_str() {
        "--history" => Some("history"),
        "--settings" => Some("settings"),
        _ => None,
    })
}

/// 啟動時 Codex probe 暫時失敗（例如登入時負載高、2 秒的 probe 逾時）後的重試間隔。
/// 前端已不再呼叫 get_codex_status／enable_codex_provider，不重試的話直到重開 App 都沒有
/// contract：聽寫照樣 fail closed、不走 Codex，歷史卻一直記成「尚未確認雲端資料傳送」。
const CODEX_STARTUP_RETRY_DELAYS: [std::time::Duration; 3] = [
    std::time::Duration::from_secs(5),
    std::time::Duration::from_secs(30),
    std::time::Duration::from_secs(120),
];

/// 啟動 probe 結果該怎麼處理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodexStartupAction {
    /// 已就緒且 contract 與同意相符，或已不用 Codex：什麼都不做。
    Keep,
    /// CLI 漂移或確定不能用：撤銷同意。
    Revoke,
    /// probe 暫時失敗：同意不動、不發布 contract（維持 fail closed），稍後再試。
    Retry,
}

fn codex_startup_action(
    current: &settings::Settings,
    status: &codex::CodexStatus,
) -> CodexStartupAction {
    let ready_contract_changed = status.availability == codex::CodexAvailability::Ready
        && (status.auth_mode != current.codex_auth_mode()
            || status
                .contract
                .as_ref()
                .is_none_or(|contract| !current.codex_contract_matches(contract)));
    let explicitly_unusable = matches!(
        status.availability,
        codex::CodexAvailability::NotInstalled
            | codex::CodexAvailability::NotAuthenticated
            | codex::CodexAvailability::Unsupported
            | codex::CodexAvailability::MissingCapability
    );
    if ready_contract_changed || explicitly_unusable {
        CodexStartupAction::Revoke
    } else if status.availability == codex::CodexAvailability::ProbeFailed {
        CodexStartupAction::Retry
    } else {
        CodexStartupAction::Keep
    }
}

fn refresh_codex_contract_on_startup() {
    retry_codex_startup_probe(
        &CODEX_STARTUP_RETRY_DELAYS,
        refresh_codex_contract_once,
        sleep_unless_shutting_down,
    );
}

/// 第一次立刻試；暫時失敗就依 `delays` 等一段再試，`wait` 回 false（App 正在結束）就停。
/// 回傳試了幾次。
fn retry_codex_startup_probe(
    delays: &[std::time::Duration],
    mut attempt: impl FnMut() -> CodexStartupAction,
    mut wait: impl FnMut(std::time::Duration) -> bool,
) -> usize {
    let mut attempts = 0;
    let mut delays = delays.iter();
    loop {
        attempts += 1;
        if attempt() != CodexStartupAction::Retry {
            return attempts;
        }
        let Some(&delay) = delays.next() else {
            tracing::warn!(
                "Codex startup probe still failing after {attempts} attempts; Codex stays off until restart"
            );
            return attempts;
        };
        if !wait(delay) {
            return attempts;
        }
    }
}

/// 等 `delay`；App 開始結束（SHUTTING_DOWN）就提早回 false。
fn sleep_unless_shutting_down(delay: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + delay;
    loop {
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return false;
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(std::time::Duration::from_millis(200)));
    }
}

/// 每次都重讀設定：等待期間使用者改用別的整理服務，就不再 probe（回 Keep）。
fn refresh_codex_contract_once() -> CodexStartupAction {
    let (current, policy_epoch) = codex::policy_snapshot(settings::Settings::load);
    if current.llm_provider() != "codex" {
        return CodexStartupAction::Keep;
    }
    let status = codex::probe(current.codex_cli_path().as_deref());
    let action = codex_startup_action(&current, &status);
    if action != CodexStartupAction::Revoke {
        return action;
    }
    if let Err(_error) = codex::with_policy_change_if(policy_epoch, || {
        if settings::Settings::load().llm_provider() != "codex" {
            return Err("codex_request_stale".into());
        }
        let mut pairs = vec![("local_only".into(), true.into())];
        pairs.extend(settings::cloud_consent_revoked());
        pairs.extend(settings::codex_context_consent_revoked());
        save_keys(pairs)
    }) {
        tracing::error!("failed to revoke stale Codex consent during startup: [details omitted]");
    }
    action
}

#[cfg(test)]
mod codex_startup_tests {
    use super::*;
    use codex::CodexAvailability::*;
    use std::time::Duration;

    fn consented() -> settings::Settings {
        settings::Settings {
            raw: serde_json::json!({
                "llm_provider": "codex",
                "codex_auth_kind": "chat_gpt",
                "codex_cli_path": "/opt/codex",
                "codex_cli_version": "0.145.0",
                "codex_cli_raw_version": "codex-cli 0.145.0",
                "codex_executable_sha256": "abc",
                "codex_capability_fingerprint": "fp",
            })
            .as_object()
            .cloned()
            .unwrap(),
        }
    }

    fn status(availability: codex::CodexAvailability, sha256: &str) -> codex::CodexStatus {
        codex::CodexStatus {
            availability,
            version: Some("0.145.0".into()),
            auth_mode: Some(codex::CodexAuthMode::ChatGpt),
            executable_path: Some("/opt/codex".into()),
            error_code: None,
            contract: (availability == Ready).then(|| codex::CodexCapabilityContract {
                raw_version: "codex-cli 0.145.0".into(),
                version: "0.145.0".into(),
                executable_path: "/opt/codex".into(),
                executable_sha256: sha256.into(),
                fast_identity: String::new(),
                capability_fingerprint: "fp".into(),
                disabled_features: Vec::new(),
            }),
        }
    }

    /// 暫時失敗只重試、絕不撤銷同意；確定不能用或 CLI 漂移才撤銷。
    #[test]
    fn transient_probe_failure_retries_without_revoking_consent() {
        let s = consented();
        assert_eq!(
            codex_startup_action(&s, &status(ProbeFailed, "abc")),
            CodexStartupAction::Retry
        );
        assert_eq!(
            codex_startup_action(&s, &status(Ready, "abc")),
            CodexStartupAction::Keep
        );
        assert_eq!(
            codex_startup_action(&s, &status(Ready, "changed")),
            CodexStartupAction::Revoke
        );
        for unusable in [
            NotInstalled,
            NotAuthenticated,
            Unsupported,
            MissingCapability,
        ] {
            assert_eq!(
                codex_startup_action(&s, &status(unusable, "abc")),
                CodexStartupAction::Revoke
            );
        }
    }

    #[test]
    fn startup_probe_backs_off_until_it_settles() {
        let mut results = vec![
            CodexStartupAction::Keep,
            CodexStartupAction::Retry,
            CodexStartupAction::Retry,
        ];
        let mut waits = Vec::new();
        let attempts = retry_codex_startup_probe(
            &CODEX_STARTUP_RETRY_DELAYS,
            || results.pop().unwrap(),
            |delay| {
                waits.push(delay);
                true
            },
        );
        assert_eq!(attempts, 3);
        assert_eq!(waits, [Duration::from_secs(5), Duration::from_secs(30)]);
    }

    #[test]
    fn startup_probe_gives_up_after_the_last_delay() {
        let mut waits = Vec::new();
        let attempts = retry_codex_startup_probe(
            &CODEX_STARTUP_RETRY_DELAYS,
            || CodexStartupAction::Retry,
            |delay| {
                waits.push(delay);
                true
            },
        );
        assert_eq!(attempts, 4);
        assert_eq!(waits, CODEX_STARTUP_RETRY_DELAYS);
    }

    /// App 正在結束：不再 probe。
    #[test]
    fn startup_probe_stops_when_shutting_down() {
        let mut calls = 0;
        let attempts = retry_codex_startup_probe(
            &CODEX_STARTUP_RETRY_DELAYS,
            || {
                calls += 1;
                CodexStartupAction::Retry
            },
            |_| false,
        );
        assert_eq!((attempts, calls), (1, 1));
    }
}

/// 所有重初始化（引擎、overlay、熱鍵、預載）都在這裡——
/// 必須在 single-instance 檢查之後才跑，第二個實例才不會 spawn 任何東西。
fn init_core(app: &tauri::AppHandle) {
    let cfg = settings::Settings::load();
    let spec = registry::resolve(&cfg.whisper_model());
    tracing::info!("ShuoType starting — STT model: {}", spec.id);

    // 正式聽寫 hot path 只接受本次 process 已完成的 capability contract。
    // 啟動時背景重建快取；CLI path、raw version、bytes 或 features 漂移時
    // 先撤銷同意，絕不把第一段 transcript 當 capability probe。
    std::thread::spawn(refresh_codex_contract_on_startup);
    // 簡轉繁字典先在背景建好，第一次聽寫不必等它。
    std::thread::spawn(textproc::warm_up);

    #[cfg(target_os = "macos")]
    let engine: Box<dyn stt::SttEngine> = Box::new(stt::transcribe::TranscribeEngine::new(
        spec,
        registry::model_path(spec),
    ));
    #[cfg(not(target_os = "macos"))]
    let engine: Box<dyn stt::SttEngine> = unimplemented!("M1 is macOS-only");

    let overlay = overlay_client::OverlayClient::start();
    let (msg_tx, msg_rx) = crossbeam_channel::unbounded::<pipeline::Msg>();
    {
        let tx = msg_tx.clone();
        let app = app.clone();
        overlay.set_button_handler(move |button| {
            if let overlay_client::OverlayButton::OpenPage(page) = button {
                show_main_window(&app);
                let _ = app.emit("navigate-page", page);
            } else {
                let _ = tx.send(pipeline::Msg::OverlayButton(button));
            }
        });
    }
    let (dummy_esc, _keep) = crossbeam_channel::unbounded();
    std::mem::forget(_keep); // 佔位 receiver；wire_hotkey 成功後會被真的 sender 換掉

    let mic_test: Arc<Mutex<Option<CaptureHandle>>> = Arc::new(Mutex::new(None));
    let mic_test_passed = Arc::new(AtomicBool::new(false));
    let mic_test_generation = Arc::new(AtomicU64::new(0));
    let stop_mic_test = {
        let mic_test = mic_test.clone();
        let passed = mic_test_passed.clone();
        let generation = mic_test_generation.clone();
        let app = app.clone();
        Box::new(move || stop_running_mic_test(&app, &mic_test, &generation, &passed))
            as Box<dyn Fn() + Send + Sync>
    };

    let core = Arc::new(pipeline::Core::new(
        engine,
        spec,
        overlay,
        Box::new(inject::MacPasteInjector),
        stop_mic_test,
        dummy_esc,
        msg_tx.clone(),
        microphone_ranking::from_config(&cfg.raw),
        {
            let app = app.clone();
            Arc::new(move |event: pipeline::DictationEvent| {
                if dictation_event_requires_attention(&event) {
                    *app.state::<RecoveryNotice>().0.lock().unwrap() = Some(event.clone());
                    if let Some(window) = app.get_webview_window("recovery") {
                        let _ = window.show();
                    } else {
                        show_main_window(&app);
                    }
                } else if event.phase == "processing" {
                    dismiss_recovery(app.clone());
                }
                let _ = app.emit("dictation-status", event);
            })
        },
    ));

    {
        let core = core.clone();
        std::thread::spawn(move || {
            core.overlay.connect_when_ready();
            // 選單列「麥克風」子選單一開始就要有資料。
            core.publish_microphone_status();
        });
    }
    {
        let app = app.clone();
        *core.polished_delivery.lock().unwrap() = Some(Arc::new(move |changed| {
            // 不叫出主視窗：剛貼上的目標 App 必須保有焦點。
            if changed {
                let _ = app.emit("delivery-notice", "可在歷史紀錄換回原文");
            }
        }));
    }
    {
        // 修正學習學到或提出新詞：開著的字典頁收到就重讀（不叫出主視窗、不搶焦點）。
        let app = app.clone();
        edit_learning::on_learned(move || {
            let _ = app.emit("dictionary-changed", ());
        });
    }
    {
        let app = app.clone();
        *core.delivery_notice.lock().unwrap() = Some(Arc::new(move |message| {
            let _ = app.emit("delivery-notice", message);
        }));
    }
    {
        let app = app.clone();
        *core.voice_task_settings.lock().unwrap() = Some(Arc::new(move |request| {
            show_main_window(&app);
            let _ = app.emit("navigate-page", request);
        }));
    }
    if let Err(_e) = wire_hotkey(&core) {
        tracing::warn!("hotkey unavailable ([details omitted]) — prompting for Accessibility");
        // 明確告訴使用者發生什麼：跳系統授權提示（只在未授權時出現一次）
        #[cfg(target_os = "macos")]
        if !accessibility_trusted() {
            let _ = macos_accessibility_client::accessibility::application_is_trusted_with_prompt();
        }
        // 授權後自動啟用，不需要使用者回設定頁按「重試」
        let core = core.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            if HOTKEY_ACTIVE.load(Ordering::SeqCst) {
                break;
            }
            if accessibility_trusted() {
                match wire_hotkey(&core) {
                    Ok(()) => {
                        tracing::info!("accessibility granted — hotkey now active");
                        break;
                    }
                    Err(_e) => tracing::warn!("hotkey retry failed: [details omitted]"),
                }
            }
        });
    }

    {
        let core = core.clone();
        std::thread::spawn(move || pipeline::run_dispatcher(core, msg_rx));
    }

    // 模型預載（啟動即背景載入，首次聽寫不用等）；
    // 之後交給閒置看門狗——5 分鐘沒聽寫就卸載（待機記憶體預算，SPEC §12），
    // 下次錄音開始時邊錄邊回載
    {
        let core = core.clone();
        std::thread::spawn(move || {
            if !settings::Settings::load().cloud_stt() && registry::model_is_verified(spec) {
                // 校驗完成後，ensure_stt_loaded 在 engine lock 內重驗退出旗標。
                core.ensure_stt_loaded();
            } else {
                tracing::info!(
                    "model missing or failed integrity verification — open the ShuoType window to download"
                );
            }
        });
    }
    pipeline::spawn_stt_idle_watcher(core.clone());

    // 模型檔背景預校驗：還沒有持久 marker 的既有模型檔（升級後第一次啟動、
    // 或校驗器版本變更）第一次 verify 要整檔 SHA-256，數 GB 會卡住第一個
    // 碰到它的路徑——聽寫中載入內建 LLM、設定頁模型列表都會扛到。
    // 啟動時先在背景把所有已下載模型的 marker 補齊；之後的 verify 都是
    // 讀 marker 的 O(1)。上面 whisper 預載已順路校驗使用中模型，這裡補
    // 內建 LLM 與其餘已下載的 whisper 變體。
    std::thread::spawn(|| {
        for spec in llm::LLM_MODELS {
            let path = llm::model_path(spec);
            if path.exists() && !models::model_file_is_verified(&path, spec.sha256) {
                tracing::warn!("llm model failed integrity pre-verification: {}", spec.id);
            }
        }
        for spec in registry::MODELS {
            let path = registry::model_path(spec);
            if path.exists() && !registry::model_is_verified(spec) {
                tracing::warn!("stt model failed integrity pre-verification: {}", spec.id);
            }
        }
    });

    // SIGTERM/SIGINT：走 AppHandle::exit 優雅收場（直接 exit 會觸發 crash reporter）
    {
        let core = core.clone();
        let handle = app.clone();
        if let Err(_e) = ctrlc::set_handler(move || {
            core.overlay.stop();
            handle.exit(0);
        }) {
            tracing::warn!("signal handler setup failed: [details omitted]");
        }
    }

    let typing_hint = if cfg.typing_hint_enabled() {
        Some(typing_hint_monitor::Monitor::start(core.clone()))
    } else {
        None
    };
    app.manage(AppState {
        typing_hint: Mutex::new(typing_hint),
        core,
        download_gate: Arc::new(Mutex::new(None)),
        downloading: Arc::new(Mutex::new(None)),
        llm_downloading: Arc::new(Mutex::new(None)),
        download_cancel: Arc::new(AtomicBool::new(false)),
        mic_test,
        mic_test_passed,
        mic_test_generation,
        mic_test_continuous: Arc::new(AtomicBool::new(false)),
        codex_test_cancellations: Arc::new(Mutex::new(CodexTestCancellationRegistry::default())),
    });
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod product_gate_tests {
    #[test]
    fn fallback_labels_list_other_cloud_services_then_local() {
        use crate::stt::provider::ProviderId::*;
        assert_eq!(
            super::stt_fallback_labels(
                ElevenLabs,
                [ElevenLabs, Gemini, Groq, Deepgram].into_iter(),
                true
            ),
            vec!["Google Gemini", "Groq", "Deepgram", "本機"]
        );
        // 第一家暫停時先用第二家；排在前面的第一家仍可能在暫停結束後接手。
        assert_eq!(
            super::stt_fallback_labels(Gemini, [ElevenLabs, Gemini].into_iter(), false),
            vec!["ElevenLabs"]
        );
        // 本機路線不會換到雲端；本機未就緒時不列本機。
        assert!(super::stt_fallback_labels(Local, std::iter::empty(), true).is_empty());
        assert_eq!(
            super::stt_fallback_labels(Groq, [Groq].into_iter(), false),
            Vec::<String>::new()
        );
    }

    use super::*;

    #[test]
    fn menu_bar_history_argument_routes_to_in_app_history() {
        assert_eq!(
            requested_page(&["ShuoType".into(), "--history".into()]),
            Some("history")
        );
        assert_eq!(
            requested_page(&["ShuoType".into(), "--settings".into()]),
            Some("settings")
        );
        assert_eq!(requested_page(&["ShuoType".into()]), None);
    }

    #[test]
    fn dictation_failure_raises_recovery_but_success_and_cancel_stay_background() {
        let event = |phase, outcome, recovery_available| pipeline::DictationEvent {
            session: 1,
            phase,
            outcome,
            recovery_available,
        };

        // 沒貼上改由膠囊「複製最後的轉錄」卡片處理，不開復原視窗。
        assert!(!dictation_event_requires_attention(&event(
            "finished",
            Some("paste_failed"),
            true,
        )));
        // 辨識失敗也改由膠囊卡片（重試／打開設定），不開復原視窗。
        assert!(!dictation_event_requires_attention(&event(
            "finished",
            Some("stt_failed"),
            false,
        )));
        assert!(!dictation_event_requires_attention(&event(
            "processing",
            None,
            false,
        )));
        assert!(!dictation_event_requires_attention(&event(
            "finished",
            Some("pasted"),
            false,
        )));
        assert!(!dictation_event_requires_attention(&event(
            "finished",
            Some("cancelled"),
            false,
        )));
        // C 級（重講即可）與 B 級（退回原文）不彈視窗。
        for outcome in [
            "too_short",
            "silent",
            "empty_transcript",
            "translate_failed",
            "rewrite_failed",
        ] {
            assert!(
                !dictation_event_requires_attention(&event("finished", Some(outcome), false,)),
                "{outcome}"
            );
        }
        assert!(!dictation_event_requires_attention(&event(
            "finished", None, false
        )));
    }

    #[test]
    fn fresh_user_can_choose_raw_or_clean_before_provider_is_ready() {
        let fresh = settings::Settings {
            raw: serde_json::Map::new(),
        };
        assert!(validate_polish_mode_consent(settings::PolishMode::Raw, &fresh, false).is_ok());
        assert!(validate_polish_mode_consent(settings::PolishMode::Clean, &fresh, false).is_ok());
        assert!(
            validate_polish_mode_consent(settings::PolishMode::Correct, &fresh, false).is_err()
        );
        assert!(
            validate_polish_mode_consent(settings::PolishMode::Organize, &fresh, false).is_err()
        );
    }

    #[test]
    fn mode_consent_writes_version_only_when_confirmed_and_keeps_messages() {
        use settings::PolishMode::{Clean, Intent, Natural, Organize};
        let fresh = settings::Settings {
            raw: serde_json::Map::new(),
        };
        assert_eq!(
            validate_polish_mode_consent(Natural, &fresh, true),
            Ok(Some((
                "natural_consent_version".to_string(),
                settings::NATURAL_CONSENT_VERSION.into()
            )))
        );
        assert_eq!(
            validate_polish_mode_consent(Intent, &fresh, false),
            Err("開啟 AI 整理前，請確認可能會改寫文字。".to_string())
        );
        assert_eq!(validate_polish_mode_consent(Clean, &fresh, true), Ok(None));
        // 已同意過：不必再確認，也不重寫同意版本。
        let consented = settings::Settings {
            raw:
                serde_json::json!({"organize_consent_version": settings::ORGANIZE_CONSENT_VERSION})
                    .as_object()
                    .cloned()
                    .unwrap(),
        };
        assert_eq!(
            validate_polish_mode_consent(Organize, &consented, false),
            Ok(None)
        );
    }

    #[test]
    fn polish_mode_provider_contract_rejects_incompatible_combinations() {
        assert!(validate_polish_mode_provider(settings::PolishMode::Raw, "codex").is_ok());
        assert!(validate_polish_mode_provider(settings::PolishMode::Correct, "codex").is_ok());
        assert!(validate_polish_mode_provider(settings::PolishMode::Correct, "apple").is_err());
        assert!(validate_polish_mode_provider(settings::PolishMode::Clean, "codex").is_err());
        assert!(validate_polish_mode_provider(settings::PolishMode::Organize, "codex").is_err());
        assert!(validate_polish_mode_provider(settings::PolishMode::Clean, "off").is_ok());
    }

    #[test]
    fn download_progress_events_keep_their_payload_fields() {
        let json = |p: DownloadProgress| serde_json::to_value(p).unwrap();
        assert_eq!(
            json(DownloadProgress::progress(
                "m",
                &models::Progress {
                    downloaded: 3 * 1_048_576,
                    total: Some(10 * 1_048_576),
                },
            )),
            serde_json::json!({"model_id":"m","downloaded_mb":3,"total_mb":10,"done":false,
                "downloaded":false,"activation_status":"none","error":null,"cancelled":false})
        );
        assert_eq!(
            json(DownloadProgress::finished("m")),
            serde_json::json!({"model_id":"m","downloaded_mb":0,"total_mb":null,"done":true,
                "downloaded":true,"activation_status":"none","error":null,"cancelled":false})
        );
        let cancelled = anyhow::Error::from(models::DownloadCancelled);
        let failed = json(DownloadProgress::failed("m", &cancelled));
        assert_eq!(failed["done"], false);
        assert_eq!(failed["downloaded"], false);
        assert_eq!(failed["cancelled"], true);
        assert_eq!(failed["error"], cancelled.to_string());
        let other = json(DownloadProgress::failed("m", &anyhow::anyhow!("網路中斷")));
        assert_eq!(other["cancelled"], false);
        assert_eq!(other["error"], "網路中斷");
    }

    #[test]
    fn failed_microphone_ranking_save_keeps_mic_test_running() {
        let generation = AtomicU64::new(7);
        assert!(commit_microphone_ranking(
            || Err("disk full".into()),
            || {
                generation.fetch_add(1, Ordering::SeqCst);
            }
        )
        .is_err());
        assert_eq!(generation.load(Ordering::SeqCst), 7);
        commit_microphone_ranking(
            || Ok(()),
            || {
                generation.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap();
        assert_eq!(generation.load(Ordering::SeqCst), 8);
    }

    /// 收音測試背景迴圈的替身：每一輪 50ms，音量依輪次給；不開裝置、不送事件。
    struct MicTestRig {
        gate: Mutex<()>,
        slot: Mutex<Option<u32>>,
        generation: AtomicU64,
        continuous: AtomicBool,
        passed: AtomicBool,
    }

    struct MicTestRun {
        passed: bool,
        timed_out: bool,
        /// 每次送出的 (輪次, 是否已聽到聲音)。
        emitted: Vec<(u32, bool)>,
        /// 迴圈自己停掉的裝置。
        stopped: Vec<u32>,
        ticks: u32,
    }

    impl MicTestRig {
        fn new(continuous: bool) -> Self {
            Self {
                gate: Mutex::new(()),
                slot: Mutex::new(Some(1)),
                generation: AtomicU64::new(1),
                continuous: AtomicBool::new(continuous),
                passed: AtomicBool::new(false),
            }
        }

        fn run(&self, level: impl Fn(u32) -> f32, on_emit: impl Fn(u32, &Self)) -> MicTestRun {
            self.run_with_failure(level, |_| false, on_emit)
        }

        /// `failed`：裝置在第幾輪起斷線（拔掉 USB、藍牙斷開）。
        fn run_with_failure(
            &self,
            level: impl Fn(u32) -> f32,
            failed: impl Fn(u32) -> bool,
            on_emit: impl Fn(u32, &Self),
        ) -> MicTestRun {
            let tick = std::cell::Cell::new(0u32);
            let emitted = std::cell::RefCell::new(Vec::new());
            let stopped = std::cell::RefCell::new(Vec::new());
            let shared = MicTestShared {
                gate: &self.gate,
                slot: &self.slot,
                generation: &self.generation,
                continuous: &self.continuous,
                passed: &self.passed,
            };
            let (passed, timed_out) = run_mic_test_loop(
                &shared,
                1,
                || level(tick.get()),
                || failed(tick.get()),
                || std::time::Duration::from_millis(50) * tick.get(),
                |_, heard| {
                    emitted.borrow_mut().push((tick.get(), heard));
                    on_emit(tick.get(), self);
                },
                |handle| stopped.borrow_mut().push(handle),
                || tick.set(tick.get() + 1),
            );
            MicTestRun {
                passed,
                timed_out,
                emitted: emitted.into_inner(),
                stopped: stopped.into_inner(),
                ticks: tick.get(),
            }
        }

        /// 開始聽寫（`stop_mic_test`）、關窗、換裝置：在 audio gate 內換世代並收走裝置。
        fn stop_from_outside(&self) {
            let _gate = self.gate.lock().unwrap();
            self.generation.fetch_add(1, Ordering::SeqCst);
            self.slot.lock().unwrap().take();
        }
    }

    #[test]
    fn one_shot_mic_test_releases_the_device_once_heard() {
        let rig = MicTestRig::new(false);
        let run = rig.run(|tick| if tick >= 10 { 0.2 } else { 0.0 }, |_, _| {});
        assert!(run.passed && !run.timed_out);
        assert_eq!(run.emitted.last(), Some(&(10, true)));
        assert_eq!(run.emitted.len(), 11);
        assert_eq!(run.stopped, vec![1]);
        assert!(rig.slot.lock().unwrap().is_none());
    }

    #[test]
    fn one_shot_mic_test_gives_up_after_thirty_silent_seconds() {
        let rig = MicTestRig::new(false);
        let run = rig.run(|_| 0.0, |_, _| {});
        assert!(!run.passed && run.timed_out);
        assert_eq!(run.ticks, 600);
        assert_eq!(run.stopped, vec![1]);
    }

    /// 選擇麥克風視窗：聽到聲音後照樣一直送音量，直到開始聽寫（或關窗、換裝置）
    /// 從外面收走裝置；迴圈不會自己再碰裝置。
    #[test]
    fn continuous_mic_test_keeps_sending_levels_until_stopped_from_outside() {
        let rig = MicTestRig::new(true);
        let run = rig.run(
            |tick| if tick == 2 { 0.3 } else { 0.0 },
            |tick, rig| {
                if tick == 1_000 {
                    rig.stop_from_outside();
                }
            },
        );
        assert!(run.passed && !run.timed_out);
        assert_eq!(run.emitted.len(), 1_001);
        assert!(run.emitted[2..].iter().all(|(_, heard)| *heard));
        assert!(run.stopped.is_empty(), "裝置由開始聽寫的那一方停掉");
        assert!(rig.passed.load(Ordering::SeqCst));
    }

    #[test]
    fn continuous_mic_test_stops_itself_only_at_the_safety_cap() {
        for level in [0.0, 0.3] {
            let rig = MicTestRig::new(true);
            let run = rig.run(|_| level, |_, _| {});
            assert!(run.timed_out);
            assert_eq!(
                std::time::Duration::from_millis(50) * run.ticks,
                MIC_TEST_CONTINUOUS_LIMIT
            );
            assert_eq!(run.stopped, vec![1]);
        }
    }

    /// 首次設定開著單次測試時打開選擇麥克風視窗：改成持續，聽到聲音也不放掉。
    #[test]
    fn running_one_shot_mic_test_can_be_switched_to_continuous() {
        let rig = MicTestRig::new(false);
        let run = rig.run(
            |tick| if tick >= 5 { 0.3 } else { 0.0 },
            |tick, rig| {
                if tick == 3 {
                    rig.continuous.store(true, Ordering::SeqCst);
                }
                if tick == 200 {
                    rig.stop_from_outside();
                }
            },
        );
        assert_eq!(run.emitted.len(), 201);
        assert!(run.stopped.is_empty());
    }

    /// 舊一輪的迴圈收尾時，下一輪測試已經開始：不可把新的裝置停掉。
    #[test]
    fn finished_mic_test_never_stops_the_next_test() {
        let rig = MicTestRig::new(false);
        let run = rig.run(
            |_| 0.3,
            |_, rig| {
                rig.stop_from_outside();
                *rig.slot.lock().unwrap() = Some(2);
            },
        );
        assert!(run.stopped.is_empty());
        assert_eq!(*rig.slot.lock().unwrap(), Some(2));
    }

    /// 持續測試中拔掉麥克風：擷取已經停了、音量停在最後一刻；不可再當成收音正常
    /// 繼續送，要放掉裝置並以「自己停下」收尾（選擇視窗顯示「測試已停止。再測一次」）。
    #[test]
    fn continuous_mic_test_stops_when_the_device_disconnects() {
        let rig = MicTestRig::new(true);
        let run = rig.run_with_failure(|_| 0.3, |tick| tick >= 40, |_, _| {});
        assert!(run.passed && run.timed_out);
        assert_eq!(run.emitted.len(), 40, "斷線後不再送凍住的音量");
        assert_eq!(run.stopped, vec![1]);
        assert!(rig.slot.lock().unwrap().is_none());
    }

    /// 首次設定的單次測試還沒聽到聲音就斷線：不必等滿 30 秒才提示檢查裝置。
    #[test]
    fn one_shot_mic_test_stops_when_the_device_disconnects_before_hearing() {
        let rig = MicTestRig::new(false);
        let run = rig.run_with_failure(|_| 0.0, |tick| tick >= 3, |_, _| {});
        assert!(!run.passed && run.timed_out);
        assert_eq!(run.ticks, 3);
        assert_eq!(run.stopped, vec![1]);
    }

    #[test]
    fn microphones_view_lists_duplicate_names_once_and_marks_them() {
        use microphone_ranking::{MicDevice, MicKind, Resolution};
        let view = microphones_view(pipeline::MicrophoneSnapshot {
            ranking: vec!["auto".into()],
            devices: vec![
                MicDevice {
                    name: "Headset".into(),
                    kind: MicKind::Bluetooth,
                },
                MicDevice {
                    name: "Headset".into(),
                    kind: MicKind::Usb,
                },
                MicDevice {
                    name: "MacBook".into(),
                    kind: MicKind::BuiltIn,
                },
            ],
            resolution: Resolution {
                item: Some("auto".into()),
                device: Some("MacBook".into()),
                kind: Some(MicKind::BuiltIn),
            },
        });
        assert_eq!(view.devices.len(), 2);
        assert!(view.devices[0].ambiguous);
        assert!(!view.devices[1].ambiguous);
        assert_eq!(view.devices[1].kind, MicKind::BuiltIn);
        assert_eq!(view.current_device.as_deref(), Some("MacBook"));
    }

    #[test]
    fn model_downloads_share_one_global_gate() {
        let gate = Mutex::new(None);
        assert!(reserve_download(&gate, "stt").is_ok());
        assert!(reserve_download(&gate, "llm").is_err());
        release_download(&gate);
        assert!(reserve_download(&gate, "llm").is_ok());
    }

    #[test]
    fn final_download_event_observes_authoritative_idle_state() {
        static TEST_DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);

        let downloading = Arc::new(Mutex::new(Some("stt")));
        let gate = Arc::new(Mutex::new(Some("stt")));
        let session =
            DownloadSession::with_active(downloading.clone(), gate.clone(), &TEST_DOWNLOAD_ACTIVE);
        assert!(TEST_DOWNLOAD_ACTIVE.load(Ordering::SeqCst));

        let mut emitted = false;
        session.finish(|| {
            assert_eq!(*downloading.lock().unwrap(), None);
            assert_eq!(*gate.lock().unwrap(), None);
            assert!(!TEST_DOWNLOAD_ACTIVE.load(Ordering::SeqCst));
            emitted = true;
        });

        assert!(emitted);
    }

    #[test]
    fn cancelling_download_interrupts_resource_wait() {
        use std::sync::mpsc;

        let resource = Arc::new(Mutex::new(()));
        let held = resource.lock().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let waiter_resource = resource.clone();
        let waiter_cancel = cancel.clone();
        let (attempt_tx, attempt_rx) = mpsc::channel();

        let waiter = std::thread::spawn(move || {
            let mut announced = false;
            wait_for_download_resource(&waiter_cancel, || {
                if !announced {
                    attempt_tx.send(()).unwrap();
                    announced = true;
                }
                Ok(waiter_resource.try_lock().is_ok())
            })
        });

        attempt_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("waiter should try the held resource");
        cancel.store(true, Ordering::SeqCst);
        let result = waiter.join().expect("waiter should not panic");
        assert!(models::is_cancelled(&result.unwrap_err()));
        drop(held);
    }

    #[test]
    fn codex_test_cancel_is_request_scoped_and_does_not_touch_dictation() {
        let active = Mutex::new(CodexTestCancellationRegistry::default());
        let first_test = Arc::new(AtomicBool::new(false));
        let second_test = Arc::new(AtomicBool::new(false));
        let formal_dictation = AtomicBool::new(false);
        register_codex_test_request(&active, 41, first_test.clone()).unwrap();
        register_codex_test_request(&active, 42, second_test.clone()).unwrap();

        assert!(cancel_codex_test_request(&active, 41));
        assert!(first_test.load(Ordering::SeqCst));
        assert!(!second_test.load(Ordering::SeqCst));
        assert!(!formal_dictation.load(Ordering::SeqCst));
        assert!(cancel_codex_test_request(&active, 99));
    }

    #[test]
    fn codex_test_duplicate_does_not_overwrite_the_original_cancel_handle() {
        let registry = Mutex::new(CodexTestCancellationRegistry::default());
        let original = Arc::new(AtomicBool::new(false));
        let duplicate = Arc::new(AtomicBool::new(false));
        register_codex_test_request(&registry, 7, original.clone()).unwrap();

        assert_eq!(
            register_codex_test_request(&registry, 7, duplicate.clone()),
            Err("codex_test_duplicate".into())
        );
        assert!(cancel_codex_test_request(&registry, 7));
        assert!(original.load(Ordering::SeqCst));
        assert!(!duplicate.load(Ordering::SeqCst));
    }

    #[test]
    fn codex_test_cancel_before_start_is_consumed_and_tombstones_are_bounded() {
        let registry = Mutex::new(CodexTestCancellationRegistry::default());
        assert!(cancel_codex_test_request(&registry, 55));
        let late = Arc::new(AtomicBool::new(false));
        register_codex_test_request(&registry, 55, late.clone()).unwrap();
        assert!(late.load(Ordering::SeqCst));
        finish_codex_test_request(&registry, 55, &late);

        for request_id in 1_000..(1_000 + MAX_CODEX_TEST_CANCEL_TOMBSTONES as u64 + 5) {
            assert!(cancel_codex_test_request(&registry, request_id));
        }
        let registry = registry.lock().unwrap();
        assert_eq!(
            registry.tombstone_order.len(),
            MAX_CODEX_TEST_CANCEL_TOMBSTONES
        );
        assert_eq!(
            registry
                .entries
                .values()
                .filter(|value| matches!(value, CodexTestCancellation::CancelledBeforeStart))
                .count(),
            MAX_CODEX_TEST_CANCEL_TOMBSTONES
        );
    }

    #[test]
    fn codex_test_failures_use_the_typed_ui_contract() {
        assert_eq!(
            codex_test_failure(Some(polish::PolishFallbackReason::CodexTimeout)),
            CodexTestResult::Failed {
                reason: CodexTestFailureReason::Timeout,
            }
        );
        assert_eq!(
            codex_test_failure(Some(polish::PolishFallbackReason::CodexOutputRejected)),
            CodexTestResult::Failed {
                reason: CodexTestFailureReason::OutputRejected,
            }
        );
        assert_eq!(
            codex_test_failure(Some(polish::PolishFallbackReason::CodexCancelled)),
            CodexTestResult::Cancelled
        );
        assert_eq!(
            codex_test_failure(Some(polish::PolishFallbackReason::CloudConsentRequired)),
            CodexTestResult::Failed {
                reason: CodexTestFailureReason::ConsentChanged,
            }
        );
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 舊名稱留下的資料要先搬好，後面才讀得到設定與紀錄。
    renamed::adopt_previous_data();
    diagnostics::init();

    tauri::Builder::default()
        // 防雙開（雙實例會雙重貼上）；二度啟動時喚出既有視窗。必須是第一個 plugin。
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            show_main_window(app);
            if let Some(page) = requested_page(&argv) {
                let _ = app.emit("navigate-page", page);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            get_audio_recovery,
            discard_audio_recovery,
            retry_audio_recovery,
            get_stt_services,
            refresh_stt_quota,
            update_stt_services,
            ack_stt_failover,
            set_stt_service_key,
            set_stt_service_consent,
            set_stt_service_option,
            set_stt_service_model,
            check_stt_service,
            open_stt_key_page,
            open_stt_guide_source,
            get_vocabulary,
            get_edit_learning,
            set_edit_learning,
            manage_learned_term,
            set_vocabulary,
            get_status,
            get_hardware_profile,
            set_input_device,
            set_microphone_ranking,
            mic_test_start,
            request_microphone_permission,
            mic_test_stop,
            list_models,
            download_model,
            cancel_download,
            set_model,
            delete_model,
            get_llm_config,
            set_llm_config,
            set_polish_mode,
            set_intent_cursor_context,
            set_rewrite_consent,
            set_target_language,
            set_local_only,
            get_codex_status,
            enable_codex_provider,
            set_codex_correction_preferences,
            set_codex_context_terms_enabled,
            test_codex_polish,
            cancel_codex_test,
            set_llm_key,
            list_provider_models,
            test_polish,
            get_dictionary,
            add_dictionary_entry,
            get_recovery_notice,
            dismiss_recovery,
            open_recovery_settings,
            set_dictionary,
            set_context_enabled,
            get_context_audit,
            clear_context_audit,
            complete_setup,
            list_builtin_llms,
            download_builtin_llm,
            delete_builtin_llm,
            set_action_hotkey,
            open_accessibility_settings,
            open_dictation_practice,
            open_microphone_settings,
            open_keyboard_settings,
            set_practice_target,
            reset_accessibility,
            get_permission_diagnostics,
            reveal_current_app,
            get_history,
            get_recordings,
            delete_recording,
            retry_recording,
            cancel_recording_retry,
            get_usage_stats,
            get_report_info,
            get_pending_result,
            clear_pending_result,
            clear_history,
            delete_history_entry,
            history_entry_deletes_recording,
            set_history_enabled,
            set_recording_feedback,
            set_autostart,
            set_typing_hint_enabled,
            check_for_update,
            set_update_check_enabled,
            install_update,
            skip_update_version,
            open_release_page,
            open_project_page,
            open_issue_page,
            set_typing_speed_cpm,
            set_history_retention,
            count_history_to_prune,
            copy_text,
            retry_hotkey
        ])
        .setup(|app| {
            // App 內更新只在發布流程編出的版本啟用（設定裡有 plugins.updater 才掛上）。
            if update_install::configured(app.config()) {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            #[cfg(target_os = "macos")]
            if let Err(_error) = macos_quit::install(app.handle().clone()) {
                tracing::warn!("standard Quit handler unavailable: [details omitted]");
            }
            #[cfg(target_os = "macos")]
            match app_menu::build(app.handle()) {
                Ok(menu) => {
                    if app.set_menu(menu).is_err() {
                        tracing::warn!("app menu unavailable: [details omitted]");
                    }
                    app.on_menu_event(|app, event| {
                        app_menu::handle_event(app, event.id().as_ref(), || show_main_window(app));
                    });
                }
                Err(_error) => tracing::warn!("app menu unavailable: [details omitted]"),
            }
            #[cfg(target_os = "macos")]
            app.manage(Mutex::new(Some(
                typing_hint_keys::KeyboardLayoutObserver::start(
                    objc2::MainThreadMarker::new().expect("Tauri setup must run on main"),
                ),
            )));
            recording_feedback::recover();
            // 網路中斷後一直沒續傳的半截下載可達數 GB：放超過 7 天就清掉。
            std::thread::spawn(|| {
                for dir in [stt::registry::models_dir(), llm::models_dir()] {
                    let removed = models::prune_stale_partials(&dir, models::STALE_PARTIAL_AGE);
                    if removed > 0 {
                        tracing::info!(removed, "removed stale partial downloads");
                    }
                }
            });
            // 一次性遷移：換手確認旗標（鍵不存在才寫）。
            if let Some(ack) = stt::migrate_failover_ack(&settings::Settings::load()) {
                if settings::update_config_keys(
                    &settings::config_path(),
                    vec![("stt_failover_ack".to_string(), ack.into())],
                )
                .is_err()
                {
                    tracing::warn!("failover ack migration failed: [details omitted]");
                }
            }
            // 一次性遷移：停用舊的 ElevenLabs 畫面候選詞分享（設定鍵保留讀取相容）。
            if settings::Settings::load().legacy_screen_terms_needs_reset()
                && settings::update_config_keys(
                    &settings::config_path(),
                    vec![("elevenlabs_screen_terms".to_string(), false.into())],
                )
                .is_err()
            {
                tracing::warn!("screen terms migration failed: [details omitted]");
            }
            let retention = settings::Settings::load().history_retention().to_string();
            if let Err(_error) = history::prune(&history::history_path(), &retention) {
                tracing::warn!("history pruning failed: [details omitted]");
            }
            app.manage(RecoveryNotice::default());
            // A real window keeps selectable text and keyboard-accessible actions.
            // It starts hidden and never calls set_focus when a dictation fails.
            if let Err(_error) = tauri::WebviewWindowBuilder::new(
                app,
                "recovery",
                tauri::WebviewUrl::App("index.html#recovery".into()),
            )
            .title("ShuoType · 聽寫復原")
            .inner_size(460.0, 430.0)
            .min_inner_size(380.0, 300.0)
            .visible(false)
            .focused(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .build()
            {
                tracing::warn!("recovery window unavailable: [details omitted]");
            }
            init_core(app.handle());
            // 正式版預設沒有 Web Inspector；debug build 或加 `--features devtools` 才有。
            #[cfg(any(debug_assertions, feature = "devtools"))]
            if std::env::var("SHUOTYPE_DEVTOOLS").as_deref() == Ok("1") {
                if let Some(w) = app.get_webview_window("main") {
                    w.open_devtools();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            match event {
                // 關視窗只是隱藏；結束 App 一律走 ExitRequested。
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let _ = window.hide();
                    api.prevent_close();
                }
                tauri::WindowEvent::Focused(false) => {
                    // 首次設定會請使用者切到 TextEdit 試聽寫；視窗失焦時先釋放
                    // mic test，避免正式錄音與測試同時佔用 USB／Bluetooth 裝置。
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        let _audio_gate = state.core.audio_start_gate.lock().unwrap();
                        stop_running_mic_test(
                            window.app_handle(),
                            &state.mic_test,
                            &state.mic_test_generation,
                            &state.mic_test_passed,
                        );
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |app, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_main_window(app),
            // Dock／Apple Event 的 Quit 與選單列 SIGTERM 都先釋放 Metal 資源。
            tauri::RunEvent::ExitRequested { code, .. } => {
                tracing::info!(
                    ?code,
                    "Quit accepted; unloading engines before runtime exit"
                );
                // 先立旗再卸載：擋住所有還在排隊的背景載入（見 SHUTTING_DOWN 註解）
                crate::SHUTTING_DOWN.store(true, std::sync::atomic::Ordering::SeqCst);
                recording_feedback::restore_on_exit();
                #[cfg(target_os = "macos")]
                if let Some(observer) =
                    app.try_state::<Mutex<Option<typing_hint_keys::KeyboardLayoutObserver>>>()
                {
                    observer.lock().unwrap().take();
                }
                let _ = codex::cancel_active_and_wait();
                if let Some(state) = app.try_state::<AppState>() {
                    if let Some(mut monitor) = state.typing_hint.lock().unwrap().take() {
                        monitor.stop();
                    }
                    state.core.recordings.cancel_retry();
                    state.core.overlay.stop();
                    // 主動釋放 whisper/llama 的 Metal 資源：留給 atexit teardown 會
                    // ggml_abort（SIGABRT + crash report）。進行中的本機解碼看到上面立起的
                    // SHUTTING_DOWN 會自行中止（stt/transcribe.rs），通常很快放掉引擎鎖；
                    // 背景載入／潤飾仍可能占著鎖，最多等 3s；還是拿不到就跳過 atexit
                    // 直接收場（_exit），寧可少跑 teardown 也不要給使用者一個 crash 對話框。
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                    let mut whisper_done = false;
                    loop {
                        if !whisper_done {
                            if let Ok(mut engine) = state.core.engine.try_lock() {
                                engine.unload();
                                whisper_done = true;
                            }
                        }
                        let llm_done = whisper_done && llm::unload_now();
                        if llm_done {
                            break;
                        }
                        if std::time::Instant::now() >= deadline {
                            tracing::warn!(
                                "engine busy at exit — fast-exit to skip Metal teardown"
                            );
                            unsafe { libc::_exit(0) };
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                tracing::info!("safe Quit teardown complete");
            }
            _ => {}
        });
}
