//! 設定檔讀寫，自 prototype/config.py 移植。
//! M1 沿用 prototype 的扁平 schema（whisper_model / llm_model / llm_enabled），
//! 未知欄位一律保留（merge over defaults）；schema 分節化與遷移在 M2（SPEC §14）。

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::stt::provider::ProviderId;

pub const ORGANIZE_CONSENT_VERSION: u64 = 1;
pub const NATURAL_CONSENT_VERSION: u64 = 1;
pub const INTENT_CONSENT_VERSION: u64 = 1;
pub const REWRITE_CONSENT_VERSION: u64 = 1;
pub const TARGET_LANGUAGES: [&str; 8] = ["en", "ja", "ko", "zh-CN", "zh-TW", "es", "fr", "de"];

/// 翻譯目標語言的中文名稱，與前端 `src/languages.ts` 一致（測試會比對）。
/// 用在錄音膠囊的模式標籤「→ 英文」。
pub fn target_language_name(code: &str) -> &'static str {
    match code {
        "ja" => "日文",
        "ko" => "韓文",
        "zh-CN" => "簡體中文",
        "zh-TW" => "繁體中文",
        "es" => "西班牙文",
        "fr" => "法文",
        "de" => "德文",
        _ => "英文",
    }
}
pub const CORRECT_CONSENT_VERSION: u64 = 1;
// v2：同意由單純 custom origin 擴充成「provider + destination + auth + contract」
// 目標。舊版同意保留在檔案中但不自動套用到 Codex。
pub const CLOUD_CONSENT_VERSION: u64 = 2;
pub const CODEX_CONTEXT_CONSENT_VERSION: u64 = 1;
pub const CODEX_CORRECTION_PREFERENCES_MAX_CHARS: usize = 1_000;
const DICTIONARY_DEFAULTS_VERSION: u64 = 1;

/// 只看實體記憶體與架構（執行期間不會變）；每次讀設定都會用到，算一次就記住，不必每次查 sysctl。
fn default_stt_model() -> &'static str {
    static MODEL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    MODEL.get_or_init(crate::hardware::recommended_stt)
}

/// 聽寫後處理模式。模式與 LLM provider 分離；新安裝預設 Raw，
/// provider=off 時 pipeline 仍會安全退回 deterministic base text。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PolishMode {
    Raw,
    #[default]
    Clean,
    Correct,
    Organize,
    Natural,
    Intent,
}

impl PolishMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Clean => "clean",
            Self::Correct => "correct",
            Self::Organize => "organize",
            Self::Natural => "natural",
            Self::Intent => "intent",
        }
    }
}

impl FromStr for PolishMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "raw" => Ok(Self::Raw),
            "clean" => Ok(Self::Clean),
            "correct" => Ok(Self::Correct),
            "organize" => Ok(Self::Organize),
            "natural" => Ok(Self::Natural),
            "intent" => Ok(Self::Intent),
            _ => Err(format!("未知的潤飾模式：{value}")),
        }
    }
}

pub fn default_config() -> Map<String, Value> {
    let stt_model = default_stt_model();
    let Value::Object(mut m) = json!({
        "whisper_model": stt_model,
        "stt_provider": "local",
        "elevenlabs_consent": false,
        "elevenlabs_keyterms": false,
        "elevenlabs_no_verbatim": true,
        "edit_learning_enabled": false,
        "elevenlabs_screen_terms": false,
        "llm_model": "mlx-community/Qwen2.5-7B-Instruct-4bit",
        "llm_enabled": true,
        // 文字整理是選用能力。新安裝預設 RAW，先讓第一次聽寫只有 STT 與貼上兩個
        // 必要環節；使用者看過行為界線後才自行開啟 CLEAN／ORGANIZE／CORRECT。
        "polish_mode": "raw",
        "intent_cursor_context": false,
        "intent_consent_version": 0,
        // 預設硬斷自訂雲端潤飾；只允許使用者經明確同意解除。
        "local_only": true,
        // CORRECT 可替換使用者授權的英文字詞，須獨立於格式整理與雲端傳送同意。
        "correct_consent_version": 0,
        "organize_consent_version": 0,
        "cloud_consent_version": 0,
        // 雲端同意綁定到當時確認的 scheme + authority；改端點後必須重新確認。
        "cloud_consent_origin": null,
        // v2 統一同意目標；Codex 還會綁登入類型與 runner contract 版本。
        "cloud_consent_target": null,
        // 必須完成權限、本次麥克風測試與模型檢查才由 UI 寫入。
        "setup_completed": false,
        // 本地聽寫歷史預設開啟；可由使用者關閉並清除。
        "history_enabled": true,
        "typing_speed_cpm": 40,
        "history_retention": "forever",
        "mute_while_recording": true,
        "recording_sounds": true,
        // Legacy key remains an upper bound; recordings never outlive seven days.
        "recording_retention_days": 7,
        // 主熱鍵（handy-keys 字串格式，如 "Fn"、"Opt+Shift+C"、"CmdRight"）
        "hotkey": crate::hotkey::DEFAULT_COMBO,
        "paste_last_hotkey": crate::hotkey::PASTE_LAST_COMBO,
        "revert_raw_hotkey": crate::hotkey::REVERT_RAW_COMBO,
        // 個人字典必須由使用者明確建立；通用預設替換可能改變合法縮寫的意思。
        "dictionary": {},
        "dictionary_defaults_version": DICTIONARY_DEFAULTS_VERSION,
        // 螢幕上下文（AX）：抓前景視窗詞彙給辨識與潤飾；內容永不落盤
        "context_enabled": true,
        // Codex CORRECT 的使用者偏好與額外螢幕詞彙分享皆預設關閉／空白。
        "codex_correction_preferences": "",
        "codex_share_context_terms": false,
        "codex_context_consent_version": 0,
        "codex_context_consent_target": null,
        "codex_auth_kind": null,
        // contract-v2 同時綁 raw version、launcher bytes 與完整 feature
        // capability；任一項更新都必須重新驗證與同意。
        "codex_cli_version": "",
        "codex_cli_raw_version": "",
        "codex_executable_sha256": "",
        "codex_capability_fingerprint": "",
        // 進階救援欄位；UI 不要求一般使用者自行找路徑。
        "codex_cli_path": "",
    }) else {
        unreachable!()
    };
    m.insert("typing_hint_enabled".into(), json!(true));
    m.insert("gemini_stt_consent".into(), json!(false));
    m.insert("groq_stt_consent".into(), json!(false));
    m.insert("deepgram_stt_consent".into(), json!(false));
    m.insert("openai_stt_consent".into(), json!(false));
    m.insert("mistral_stt_consent".into(), json!(false));
    m.insert("typing_hint_last_attempt".into(), Value::Null);
    m.insert("microphone_hint_last_attempt".into(), Value::Null);
    m.insert("rewrite_consent_version".into(), json!(0));
    m.insert("rewrite_consent_origin".into(), Value::Null);
    m.insert("target_language".into(), json!("en"));
    m.insert("rewrite_hotkey".into(), json!(crate::hotkey::REWRITE_COMBO));
    m.insert(
        "translate_hotkey".into(),
        json!(crate::hotkey::TRANSLATE_COMBO),
    );
    m
}

pub fn config_path() -> PathBuf {
    #[cfg(test)]
    {
        test_config_root().join("config.json")
    }
    #[cfg(not(test))]
    dirs::home_dir()
        .expect("no home dir")
        .join(".shuotype")
        .join("config.json")
}

/// 測試時的設定資料夾：整個測試 process 共用一個，每輪都是新名字——只用 PID 命名的話，
/// PID 被回收時會讀到上一輪留下的 config.json。static 不會 drop，改在 process 結束時刪掉
/// （測試全過或有失敗都會走 exit，跑 atexit）。
#[cfg(test)]
fn test_config_root() -> &'static Path {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        extern "C" fn remove_root() {
            if let Some(root) = ROOT.get() {
                let _ = fs::remove_dir_all(root);
            }
        }
        // SAFETY: 註冊的是不會 panic、不帶狀態的 extern "C" fn；只在第一次取路徑時註冊一次。
        unsafe {
            libc::atexit(remove_root);
        }
        crate::test_support::unique_temp_path("shuotype-test-config")
    })
}

/// 首次建檔：先完整寫進暫存檔再以 hard link 就位。寫到一半當機不會留下半份 JSON
/// （那會讓之後每次啟動都讀不到設定）；正式檔已存在時 link 失敗，不覆寫。
fn write_defaults(path: &Path) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        crate::private_file::ensure_private_dir(dir)?;
    }
    let tmp = path.with_extension("json.new");
    let _ = fs::remove_file(&tmp);
    let written = (|| -> anyhow::Result<()> {
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
        let mut s = serde_json::to_string_pretty(&Value::Object(default_config()))?;
        s.push('\n');
        f.write_all(s.as_bytes())?;
        f.sync_all()?;
        fs::hard_link(&tmp, path)?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    written
}

/// 讀不到設定時放進唯讀快照的內部標記。不會寫回磁碟：所有寫入都走 `read_config`，
/// 讀不到就整個拒絕。
const UNREADABLE_MARKER: &str = "__config_unreadable";

/// 設定檔讀不到（損毀、權限錯誤）時的唯讀快照。讀不到使用者的選擇，就不能假設他同意
/// 把聽寫文字與錄音寫進磁碟、或讀取畫面文字——這兩項的一般預設是開。
/// 雲端同意類欄位的預設本來就是關。只影響新寫入，不刪既有歷史。
fn unreadable_config_snapshot() -> Map<String, Value> {
    let mut cfg = default_config();
    cfg.insert("history_enabled".into(), false.into());
    cfg.insert("context_enabled".into(), false.into());
    cfg.insert(UNREADABLE_MARKER.into(), true.into());
    cfg
}

/// Read errors and invalid JSON must never become a writable defaults snapshot.
/// Missing files alone may start from defaults. Permission repair is required
/// before returning existing settings, including restored backups.
pub(crate) fn read_config(path: &Path) -> anyhow::Result<Map<String, Value>> {
    use anyhow::Context;
    let Some(content) = crate::private_file::read_optional(path)
        .context("無法讀取既有設定，請確認權限後重試；原檔未被覆寫。")?
    else {
        return Ok(default_config());
    };
    if let Some(dir) = path.parent() {
        ensure_mode(dir, 0o700).context("無法修復設定目錄權限")?;
    }
    ensure_mode(path, 0o600).context("無法修復設定檔權限")?;
    let Value::Object(mut data) =
        serde_json::from_str(&content).context("設定檔無法解析，請修復後重試；原檔未被覆寫。")?
    else {
        anyhow::bail!("設定檔必須是 JSON object；原檔未被覆寫。");
    };
    migrate_legacy_dictionary(&mut data);
    // 新安裝預設改成 Fn 之前就存在的設定檔，缺鍵時沿用舊預設，不替使用者換鍵。
    data.entry("hotkey")
        .or_insert_with(|| Value::from(crate::hotkey::LEGACY_DEFAULT_COMBO));
    let mut cfg = default_config();
    cfg.extend(data);
    Ok(cfg)
}

/// 權限不對才 chmod：chmod 即使值相同也會更新 ctime（一次中繼資料寫入），
/// 而設定每次聽寫要讀好幾次。
fn ensure_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    if fs::metadata(path)?.permissions().mode() & 0o777 == mode {
        return Ok(());
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Read-only callers may use defaults on error; mutations use read_config directly.
pub fn load_config(path: &Path) -> Map<String, Value> {
    if fs::metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        && write_defaults(path).is_err()
    {
        tracing::warn!("could not write default config");
    }
    read_config(path).unwrap_or_else(|_error| {
        tracing::warn!("could not load or secure config, using read-only privacy-safe defaults");
        unreadable_config_snapshot()
    })
}

/// 早期版本未經同意內建 `GBT→GPT`、`My Torch→PyTorch`。只有 dictionary
/// **完全等於**這組舊預設且尚無 migration marker 時才移除；任何新增、刪除或
/// 修改都視為使用者資料，原樣保留。回傳 map 會在下一次正常設定寫入時持久化。
fn migrate_legacy_dictionary(data: &mut Map<String, Value>) {
    if data
        .get("dictionary_defaults_version")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        >= DICTIONARY_DEFAULTS_VERSION
    {
        return;
    }
    let legacy = json!({ "GBT": "GPT", "My Torch": "PyTorch" });
    if data.get("dictionary") == Some(&legacy) {
        data.insert("dictionary".into(), json!({}));
        tracing::info!("removed unsafe legacy built-in dictionary defaults");
    }
    data.insert(
        "dictionary_defaults_version".into(),
        Value::from(DICTIONARY_DEFAULTS_VERSION),
    );
}

/// 型別化存取（讀不到就退預設值）
pub struct Settings {
    pub raw: Map<String, Value>,
}

impl Settings {
    /// 布林設定；缺鍵或型別不對時用 `default`。
    fn bool_or(&self, key: &str, default: bool) -> bool {
        self.raw
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    /// 字串設定；缺鍵或型別不對時為 None。
    fn str_of(&self, key: &str) -> Option<&str> {
        self.raw.get(key).and_then(Value::as_str)
    }

    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.str_of(key).unwrap_or(default)
    }

    /// 同意版本是否正好是 `version`（舊版本、缺鍵或型別不對都算沒同意）。
    fn version_is(&self, key: &str, version: u64) -> bool {
        self.raw.get(key).and_then(Value::as_u64) == Some(version)
    }

    /// Preserve an explicitly empty main shortcut for the no-hotkey cooldown rule.
    pub fn typing_hint_hotkey(&self) -> &str {
        self.str_or("hotkey", crate::hotkey::DEFAULT_COMBO)
    }

    /// 有新版通知：只向 GitHub 查版本號。預設開，可關。
    pub fn update_check_enabled(&self) -> bool {
        self.bool_or("update_check_enabled", true)
    }

    /// 使用者按過「略過這版」的版本號；更新的版本推出後照常提示。
    pub fn update_skipped_version(&self) -> Option<String> {
        self.str_of("update_skipped_version").map(str::to_string)
    }

    pub fn typing_hint_enabled(&self) -> bool {
        self.bool_or("typing_hint_enabled", true)
    }

    pub fn typing_hint_last_attempt(&self) -> Option<u64> {
        self.raw
            .get("typing_hint_last_attempt")
            .and_then(Value::as_u64)
    }

    /// 僅用於首頁節省時間估算，不影響聽寫管線。
    pub fn typing_speed_cpm(&self) -> f64 {
        self.raw
            .get("typing_speed_cpm")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(40.0)
    }

    pub fn load() -> Self {
        static HOTKEYS_MIGRATED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        Self::load_with_migration(&config_path(), &HOTKEYS_MIGRATED)
    }

    /// 舊設定的動作快捷鍵與主鍵衝突時改回預設。執行期間的換鍵都會先檢查衝突
    /// （`set_action_hotkey`），所以每個行程只需成功遷移一次，不必每次 load 都多讀
    /// 一次設定；讀不到設定等失敗不算完成，下次 load 再試。
    fn load_with_migration(path: &Path, migrated: &std::sync::atomic::AtomicBool) -> Self {
        use std::sync::atomic::Ordering;
        if !migrated.load(Ordering::Acquire) {
            match migrate_conflicting_hotkeys(path) {
                Ok(()) => migrated.store(true, Ordering::Release),
                Err(_error) => {
                    tracing::warn!("could not migrate conflicting hotkeys: [details omitted]")
                }
            }
        }
        Self {
            raw: load_config(path),
        }
    }

    pub fn from_path(path: &Path) -> Self {
        Self {
            raw: load_config(path),
        }
    }

    /// 這次聽寫使用的服務。尚未實作自動換下一家，因此固定取順序的第一家。
    pub fn stt_route(&self) -> ProviderId {
        self.str_of("stt_provider")
            .and_then(ProviderId::parse)
            .unwrap_or(ProviderId::Local)
    }

    pub fn cloud_stt(&self) -> bool {
        self.stt_route().is_cloud()
    }

    /// 失敗換手是否已獲使用者確認。鍵缺省（遷移前）時與遷移同一規則：
    /// 已啟用雲端服務少於 2 家不需確認，2 家以上視為尚未確認。
    pub fn stt_failover_ack(&self) -> bool {
        match self.raw.get("stt_failover_ack") {
            // 只有明確的 true 才算確認過；手改設定檔留下的 null、字串等一律當成還沒確認，
            // 不能因為型別不對就把音訊送到第二家。
            Some(v) => v.as_bool() == Some(true),
            None => {
                self.stt_services()
                    .iter()
                    .filter(|(id, on)| *on && id.is_cloud())
                    .count()
                    < 2
            }
        }
    }

    /// 使用者加入的雲端辨識服務（依序、是否啟用）；本機不在清單內，永遠在最後。
    /// 首次設定等其他入口可能只寫了 `stt_provider`：清單裡沒有它時補在最前面並視為啟用。
    pub fn stt_services(&self) -> Vec<(ProviderId, bool)> {
        let mut out: Vec<(ProviderId, bool)> = Vec::new();
        if let Some(list) = self.raw.get("stt_services").and_then(Value::as_array) {
            for item in list {
                let Some(id) = item
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(ProviderId::parse)
                else {
                    continue;
                };
                if id == ProviderId::Local || out.iter().any(|(seen, _)| *seen == id) {
                    continue;
                }
                let enabled = item.get("enabled").and_then(Value::as_bool) == Some(true);
                out.push((id, enabled));
            }
        }
        let route = self.stt_route();
        if route.is_cloud() && !out.iter().any(|(id, _)| *id == route) {
            out.insert(0, (route, true));
        }
        out
    }

    /// 依服務代號存的物件設定（`stt_models`、`stt_keyterms`）裡這家的值。
    fn per_service(&self, key: &str, id: ProviderId) -> Option<&Value> {
        self.raw
            .get(key)
            .and_then(Value::as_object)
            .and_then(|m| m.get(id.as_str()))
    }

    /// 依服務代號存的物件設定改動一家後的樣子：保留其他服務的既有項目，只設這一家。
    fn per_service_with(&self, key: &str, id: ProviderId, value: Value) -> Value {
        let mut map = self
            .raw
            .get(key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        map.insert(id.as_str().into(), value);
        Value::Object(map)
    }

    /// 使用者為該服務選的模型代號（`stt_models` 物件，依服務代號存）。
    /// 只回傳原始字串；是否仍在清單內由 `ProviderId::model_for` 判斷並退回預設。
    pub fn stt_model_for(&self, id: ProviderId) -> Option<&str> {
        self.per_service("stt_models", id).and_then(Value::as_str)
    }

    /// `stt_models` 物件在這家改選 `model` 後的樣子。
    pub fn stt_models_with(&self, id: ProviderId, model: &str) -> Value {
        self.per_service_with("stt_models", id, model.into())
    }

    /// 該服務實際要用的模型；本機為 None。
    pub fn stt_model(&self, id: ProviderId) -> Option<&'static crate::stt::provider::ModelOption> {
        id.model_for(self.stt_model_for(id))
    }

    /// 該服務的音訊外送同意；本機不需要同意。
    pub fn stt_consent_for(&self, id: ProviderId) -> bool {
        id == ProviderId::Local || self.bool_or(stt_consent_key(id), false)
    }

    /// 該服務是否送個人詞彙：ElevenLabs 沿用 `elevenlabs_keyterms`，新服務看 `stt_keyterms.<id>`。
    pub fn stt_keyterms_for(&self, id: ProviderId) -> bool {
        match id {
            ProviderId::ElevenLabs => self.stt_keyterms(),
            ProviderId::Groq | ProviderId::Deepgram | ProviderId::OpenAI | ProviderId::Mistral => {
                self.per_service("stt_keyterms", id)
                    .and_then(Value::as_bool)
                    == Some(true)
            }
            ProviderId::Local | ProviderId::Gemini => false,
        }
    }

    /// `stt_keyterms` 物件在改動單一服務後的樣子：保留其他服務的既有項目，只設這一家。
    pub fn stt_keyterms_with(&self, id: ProviderId, value: bool) -> Value {
        self.per_service_with("stt_keyterms", id, Value::Bool(value))
    }

    /// 改動該服務「送個人詞彙」開關要寫入的設定鍵；與 `stt_keyterms_for` 讀取的鍵成對。
    /// ElevenLabs 關閉時一併寫回舊的畫面詞彙鍵；不吃詞彙的服務沒有要寫的鍵。
    pub fn stt_keyterms_pairs(&self, id: ProviderId, value: bool) -> Vec<(String, Value)> {
        match id {
            ProviderId::ElevenLabs => {
                let mut pairs = vec![("elevenlabs_keyterms".to_string(), value.into())];
                if !value {
                    pairs.push(("elevenlabs_screen_terms".to_string(), false.into()));
                }
                pairs
            }
            ProviderId::Groq | ProviderId::Deepgram | ProviderId::OpenAI | ProviderId::Mistral => {
                vec![(
                    "stt_keyterms".to_string(),
                    self.stt_keyterms_with(id, value),
                )]
            }
            ProviderId::Local | ProviderId::Gemini => Vec::new(),
        }
    }

    pub fn stt_keyterms(&self) -> bool {
        self.bool_or("elevenlabs_keyterms", false)
    }

    pub fn stt_no_verbatim(&self) -> bool {
        self.bool_or("elevenlabs_no_verbatim", true)
    }

    /// ElevenLabs 不再送畫面候選詞（2026-10-18 決定停用），舊鍵 `elevenlabs_screen_terms`
    /// 不再生效。一次性遷移：舊設定仍留著 `elevenlabs_screen_terms=true` 時需寫回 false。
    pub fn legacy_screen_terms_needs_reset(&self) -> bool {
        self.bool_or("elevenlabs_screen_terms", false)
    }

    pub fn whisper_model(&self) -> String {
        self.str_or("whisper_model", default_stt_model())
            .to_string()
    }

    /// 潤飾 provider："off"（預設）| "ollama" | "custom"。
    /// 注意：prototype 的 llm_enabled/llm_model 是 MLX 語意，desktop 不沿用，
    /// 未明確設定 llm_provider 一律視為 off（不悄悄外連）。
    pub fn llm_provider(&self) -> String {
        self.str_or("llm_provider", "off").to_string()
    }

    pub fn llm_model(&self) -> String {
        self.str_or("llm_polish_model", "").to_string()
    }

    pub fn llm_base_url(&self) -> String {
        self.str_or("llm_base_url", "").to_string()
    }

    /// RAW / CLEAN / CORRECT / ORGANIZE。未知或損壞值一律安全退回 RAW；
    /// 缺值採用產品安全預設 RAW。
    pub fn polish_mode(&self) -> PolishMode {
        match self.str_of("polish_mode") {
            None => PolishMode::Raw,
            Some(value) => PolishMode::from_str(value).unwrap_or_else(|_| {
                tracing::warn!("unknown polish_mode, falling back to raw");
                PolishMode::Raw
            }),
        }
    }

    /// 隱私預設：禁止自訂雲端 provider 發送任何請求。
    pub fn local_only(&self) -> bool {
        self.bool_or("local_only", true)
    }

    pub fn organize_consent_valid(&self) -> bool {
        self.version_is("organize_consent_version", ORGANIZE_CONSENT_VERSION)
    }

    pub fn correct_consent_valid(&self) -> bool {
        self.version_is("correct_consent_version", CORRECT_CONSENT_VERSION)
    }

    pub fn cloud_consent_valid(&self) -> bool {
        if !self.version_is("cloud_consent_version", CLOUD_CONSENT_VERSION) {
            return false;
        }

        if self.llm_provider() == "codex" {
            return self.codex_consent_target().is_some_and(|current_target| {
                self.str_of("cloud_consent_target")
                    .is_some_and(|target| target == current_target)
            });
        }

        let Some(current_target) = crate::polish::cloud_consent_target(self) else {
            return true;
        };
        if self.str_of("cloud_consent_target").is_some_and(|target| {
            target == current_target
                    // 舊版存的 custom:{origin} 可能是大寫主機或帶預設 port。
                    || matches!(
                        (target.strip_prefix("custom:"), current_target.strip_prefix("custom:")),
                        (Some(stored), Some(current)) if crate::polish::same_origin(stored, current)
                    )
        }) {
            return true;
        }

        // custom origin 是 v1 已有的精確目標，v2 過渡期仍接受「使用目前
        // CLOUD_CONSENT_VERSION 寫入的 exact origin」；Codex 沒有此後門。
        if self.llm_provider() == "custom" {
            let current_origin = crate::polish::custom_endpoint_origin(&self.llm_base_url());
            let consented_origin = self.str_of("cloud_consent_origin");
            return current_origin.as_deref().is_some_and(|origin| {
                consented_origin.is_some_and(|stored| crate::polish::same_origin(stored, origin))
            });
        }
        false
    }

    pub fn natural_consent_valid(&self) -> bool {
        self.version_is("natural_consent_version", NATURAL_CONSENT_VERSION)
    }

    pub fn intent_consent_valid(&self) -> bool {
        self.version_is("intent_consent_version", INTENT_CONSENT_VERSION)
    }

    pub fn rewrite_consent_valid(&self) -> bool {
        self.version_is("rewrite_consent_version", REWRITE_CONSENT_VERSION)
            && match (
                self.str_of("rewrite_consent_origin"),
                crate::polish::endpoint_origin(self),
            ) {
                (Some(stored), Some(current)) => crate::polish::same_origin(stored, &current),
                (None, None) => true,
                _ => false,
            }
            && self.cloud_consent_valid()
    }

    pub fn target_language(&self) -> &'static str {
        let value = self.str_or("target_language", "en");
        TARGET_LANGUAGES
            .into_iter()
            .find(|language| *language == value)
            .unwrap_or("en")
    }

    pub fn intent_cursor_context(&self) -> bool {
        self.context_enabled() && self.bool_or("intent_cursor_context", false)
    }

    /// 手動與已採用詞彙供辨識偏置，不建立強制替換；偏置仍需真人誤辨識評測。
    pub fn vocabulary(&self) -> Vec<String> {
        let mut terms = self.manual_vocabulary();
        for term in crate::edit_learning::active_terms(&self.raw) {
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
        terms
    }

    /// Automatic learning is scoped to ASR; it does not silently expand Codex payloads.
    pub fn manual_vocabulary(&self) -> Vec<String> {
        self.raw
            .get("vocabulary")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| {
                        let term = v.as_str()?.trim();
                        (!term.is_empty()).then(|| term.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// CORRECT 的使用者偏好。讀取時以 Unicode scalar value 截到固定上限，
    /// 避免舊版或手動修改的 config 把任意長文字送進後續 provider。
    pub fn codex_correction_preferences(&self) -> String {
        self.str_or("codex_correction_preferences", "")
            .chars()
            .take(CODEX_CORRECTION_PREFERENCES_MAX_CHARS)
            .collect()
    }

    /// 是否允許把本機抽取、清理且有界的候選詞另行提供給 Codex。
    /// 這只是資料範圍選項，不取代獨立的同意 gate。
    pub fn codex_share_context_terms(&self) -> bool {
        self.bool_or("codex_share_context_terms", false)
    }

    pub fn codex_auth_mode(&self) -> Option<crate::codex::CodexAuthMode> {
        match self.str_of("codex_auth_kind") {
            Some("chat_gpt") => Some(crate::codex::CodexAuthMode::ChatGpt),
            Some("api_key") => Some(crate::codex::CodexAuthMode::ApiKey),
            _ => None,
        }
    }

    pub fn codex_cli_path(&self) -> Option<String> {
        self.nonempty_string("codex_cli_path")
    }

    pub fn codex_cli_version(&self) -> Option<String> {
        self.nonempty_string("codex_cli_version")
    }

    pub fn codex_cli_raw_version(&self) -> Option<String> {
        self.nonempty_string("codex_cli_raw_version")
    }

    pub fn codex_executable_sha256(&self) -> Option<String> {
        self.nonempty_string("codex_executable_sha256")
    }

    pub fn codex_capability_fingerprint(&self) -> Option<String> {
        self.nonempty_string("codex_capability_fingerprint")
    }

    fn nonempty_string(&self, key: &str) -> Option<String> {
        self.str_of(key)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }

    pub fn codex_consent_target(&self) -> Option<String> {
        Some(crate::codex::contract_consent_target_values(
            self.codex_auth_mode()?,
            &self.codex_cli_version()?,
            &self.codex_cli_raw_version()?,
            &self.codex_cli_path()?,
            &self.codex_executable_sha256()?,
            &self.codex_capability_fingerprint()?,
        ))
    }

    pub fn codex_contract_matches(&self, contract: &crate::codex::CodexCapabilityContract) -> bool {
        self.codex_cli_path().as_deref() == Some(contract.executable_path.as_str())
            && self.codex_cli_version().as_deref() == Some(contract.version.as_str())
            && self.codex_cli_raw_version().as_deref() == Some(contract.raw_version.as_str())
            && self.codex_executable_sha256().as_deref()
                == Some(contract.executable_sha256.as_str())
            && self.codex_capability_fingerprint().as_deref()
                == Some(contract.capability_fingerprint.as_str())
    }

    pub fn codex_context_consent_valid(&self) -> bool {
        let Some(target) = self.codex_consent_target() else {
            return false;
        };
        let target = format!("{target}:context-terms-v1");
        self.version_is(
            "codex_context_consent_version",
            CODEX_CONTEXT_CONSENT_VERSION,
        ) && self
            .str_of("codex_context_consent_target")
            .is_some_and(|consented| consented == target)
    }

    /// 個人字典（誤認詞 → 正確詞）。config 缺鍵時回預設字典。
    pub fn dictionary(&self) -> Vec<(String, String)> {
        self.raw
            .get("dictionary")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| {
                        let to = v.as_str()?.trim();
                        let from = k.trim();
                        (!from.is_empty() && !to.is_empty())
                            .then(|| (from.to_string(), to.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 螢幕上下文擷取開關（預設開；內容只在記憶體，永不落盤）
    pub fn context_enabled(&self) -> bool {
        self.bool_or("context_enabled", true)
    }

    /// 設定檔存在但讀不到：目前跑的是唯讀的保守預設值，任何設定都存不進去。
    pub fn config_unreadable(&self) -> bool {
        self.bool_or(UNREADABLE_MARKER, false)
    }

    pub fn setup_completed(&self) -> bool {
        self.bool_or("setup_completed", false)
    }

    pub fn history_enabled(&self) -> bool {
        self.bool_or("history_enabled", true)
    }

    pub fn history_retention(&self) -> &str {
        match self.str_of("history_retention") {
            Some(value @ ("forever" | "30d" | "7d" | "24h" | "none")) => value,
            _ => "forever",
        }
    }

    pub fn mute_while_recording(&self) -> bool {
        self.bool_or("mute_while_recording", true)
    }

    pub fn recording_sounds(&self) -> bool {
        self.bool_or("recording_sounds", true)
    }

    pub fn recording_retention_days(&self) -> u64 {
        let history_days = match self.history_retention() {
            "none" => 0,
            "24h" => 1,
            _ => 7,
        };
        history_days.min(
            self.raw
                .get("recording_retention_days")
                .and_then(Value::as_u64)
                .unwrap_or(7),
        )
    }

    /// 空字串停用；舊 config 缺欄位時使用預設。
    pub fn action_hotkey(&self, key: &str) -> String {
        self.str_or(
            key,
            match key {
                "paste_last_hotkey" => crate::hotkey::PASTE_LAST_COMBO,
                "revert_raw_hotkey" => crate::hotkey::REVERT_RAW_COMBO,
                "rewrite_hotkey" => crate::hotkey::REWRITE_COMBO,
                "translate_hotkey" => crate::hotkey::TRANSLATE_COMBO,
                _ => "",
            },
        )
        .to_owned()
    }

    pub fn usable_hotkey_bindings(
        &self,
    ) -> anyhow::Result<(crate::hotkey::Bindings, Vec<crate::hotkey::DisabledAction>)> {
        crate::hotkey::Bindings::parse_resilient(
            &self.hotkey_combo(),
            &self.action_hotkey("paste_last_hotkey"),
            &self.action_hotkey("revert_raw_hotkey"),
            &self.action_hotkey("rewrite_hotkey"),
            &self.action_hotkey("translate_hotkey"),
        )
    }

    /// 主熱鍵組合字串（handy-keys 格式）；缺省用預設
    pub fn hotkey_combo(&self) -> String {
        self.str_of("hotkey")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(crate::hotkey::DEFAULT_COMBO)
            .to_string()
    }
}

/// 雲端辨識服務的音訊外送同意鍵；ElevenLabs 沿用最早的 `elevenlabs_consent`。
/// 本機不需要同意（`stt_consent_for` 直接放行），這裡沿用 ElevenLabs 的鍵只為了回傳型別一致。
pub fn stt_consent_key(id: ProviderId) -> &'static str {
    match id {
        ProviderId::Gemini => "gemini_stt_consent",
        ProviderId::Groq => "groq_stt_consent",
        ProviderId::Deepgram => "deepgram_stt_consent",
        ProviderId::OpenAI => "openai_stt_consent",
        ProviderId::Mistral => "mistral_stt_consent",
        ProviderId::ElevenLabs | ProviderId::Local => "elevenlabs_consent",
    }
}

/// `stt_services` 的存檔格式（`Settings::stt_services` 讀回的就是這份清單）。
pub fn stt_services_value(services: &[(ProviderId, bool)]) -> Value {
    Value::Array(
        services
            .iter()
            .map(|(id, enabled)| json!({"id": id.as_str(), "enabled": enabled}))
            .collect(),
    )
}

fn migrate_conflicting_hotkeys(path: &Path) -> anyhow::Result<()> {
    // 讀不到設定就無從判斷是否衝突：回報失敗，讓下次 load 再試。
    let cfg = read_config(path)?;
    let main = cfg
        .get("hotkey")
        .and_then(Value::as_str)
        .unwrap_or(crate::hotkey::DEFAULT_COMBO);
    let changes: Vec<_> = [
        ("rewrite_hotkey", crate::hotkey::REWRITE_COMBO),
        ("translate_hotkey", crate::hotkey::TRANSLATE_COMBO),
    ]
    .into_iter()
    .filter_map(|(key, default)| {
        let saved = cfg.get(key).and_then(Value::as_str)?;
        crate::hotkey::conflicts_with_main(main, saved)
            .then(|| (key.to_string(), Value::from(default)))
    })
    .collect();
    if !changes.is_empty() {
        update_config_keys(path, changes)?;
    }
    Ok(())
}

/// 撤回 AI 整理的雲端傳送同意（版本、端點、目標三個鍵一起清）。
pub fn cloud_consent_revoked() -> [(String, Value); 3] {
    [
        ("cloud_consent_version".into(), 0.into()),
        ("cloud_consent_origin".into(), Value::Null),
        ("cloud_consent_target".into(), Value::Null),
    ]
}

/// 撤回 Codex 畫面詞彙分享（開關、同意版本、同意目標三個鍵一起清）。
pub fn codex_context_consent_revoked() -> [(String, Value); 3] {
    [
        ("codex_share_context_terms".into(), false.into()),
        ("codex_context_consent_version".into(), 0.into()),
        ("codex_context_consent_target".into(), Value::Null),
    ]
}

/// 更新單一設定鍵並寫回（保留未知欄位、0600）。
pub fn update_config_key(path: &Path, key: &str, value: Value) -> anyhow::Result<()> {
    update_config_keys(path, vec![(key.to_string(), value)])
}

/// 全域寫入鎖：多個 Tauri command 併發 read-modify-write 會互相蓋寫
/// （改輸入裝置後馬上切上下文開關，後寫者可能帶著舊快照覆蓋前者）
static CONFIG_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 一次更新多個設定鍵、單次寫回——多鍵設定（如 LLM provider/model/base_url）
/// 必須原子成組寫入，分次寫會在連續操作時留下混搭的中間狀態。
///
/// 落盤走 temp＋rename（review 發現：原本直接 truncate 正式檔，讀者不持
/// 寫入鎖，truncate 到寫完之間讀到空檔/半份 JSON 會退回預設值——
/// context_enabled 之類的隱私選項會因此短暫「重新打開」；程序在該窗口
/// 被 _exit/斷電更會把損壞留到下次啟動）。rename 同目錄是原子的，
/// 讀者永遠只看到舊完整檔或新完整檔。
pub fn update_config_keys(path: &Path, pairs: Vec<(String, Value)>) -> anyhow::Result<()> {
    mutate_config(path, |cfg| {
        let dictionary_requested = pairs.iter().any(|(key, _)| key == "dictionary");
        for (key, value) in pairs {
            cfg.insert(key, value);
        }
        if dictionary_requested {
            validate_dictionary(cfg)?;
        }
        Ok(())
    })
}

/// Match the replacement engine: optional Unicode whitespace and per-character
/// lowercase comparison. Keep character boundaries (e.g. İ differs from i + dot).
fn validate_dictionary(cfg: &Map<String, Value>) -> anyhow::Result<()> {
    let mut targets = std::collections::HashMap::new();
    if let Some(dictionary) = cfg.get("dictionary").and_then(Value::as_object) {
        for (source, target) in dictionary {
            let Some(target) = target.as_str() else {
                continue;
            };
            let key: Vec<String> = source
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| c.to_lowercase().collect())
                .collect();
            if targets
                .insert(key, target)
                .is_some_and(|previous| previous != target)
            {
                anyhow::bail!(
                    "字典裡已經有只差在大小寫或空格的「常被聽成」，但「應該是」不一樣；請到「字典」確認後再改。"
                );
            }
        }
    }
    Ok(())
}

/// Serialize the entire read-modify-write transaction, including learned terms.
pub fn mutate_config<T>(
    path: &Path,
    change: impl FnOnce(&mut Map<String, Value>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let _g = CONFIG_WRITE_LOCK.lock().unwrap();
    let mut cfg = read_config(path)?;
    let original_dictionary = cfg.get("dictionary").cloned();
    let result = change(&mut cfg)?;
    if cfg.get("dictionary") != original_dictionary.as_ref() {
        validate_dictionary(&cfg)?;
    }
    if let Some(dir) = path.parent() {
        crate::private_file::ensure_private_dir(dir)?;
    }
    let mut s = serde_json::to_string_pretty(&Value::Object(cfg))?;
    s.push('\n');
    crate::private_file::write_atomic(path, "json.tmp", s.as_bytes())?;
    Ok(result)
}

#[cfg(test)]
mod tests {

    /// 迴歸（2026-11-21 審查）：設定檔損毀時，使用者關掉的「保存歷史」「畫面上下文」
    /// 不可因為退回一般預設值而自己變回開。
    #[test]
    fn unreadable_config_fails_closed_for_local_privacy_switches() {
        let dir = tempdir();
        let path = dir.join("config.json");
        for broken in ["{broken", "", "[]", "null"] {
            fs::write(&path, broken).unwrap();
            let settings = Settings::from_path(&path);
            assert!(settings.config_unreadable(), "{broken:?}");
            assert!(!settings.history_enabled(), "{broken:?}");
            assert!(!settings.context_enabled(), "{broken:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), broken, "原檔不可被覆寫");
        }
        // 讀得到的設定與全新安裝不受影響。
        fs::write(&path, r#"{"history_enabled":true}"#).unwrap();
        let settings = Settings::from_path(&path);
        assert!(!settings.config_unreadable());
        assert!(settings.history_enabled());
        assert!(settings.context_enabled());
        fs::remove_file(&path).unwrap();
        let fresh = Settings::from_path(&path);
        assert!(!fresh.config_unreadable());
        assert!(fresh.history_enabled());
        // 首次建檔是完整的 JSON、權限 0600，且不留暫存檔。
        let created: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(created.is_object());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!path.with_extension("json.new").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn p01_failed_config_reads_never_mutate_or_replace_existing_data() {
        let dir = tempdir();
        let path = dir.join("config.json");
        let original = r#"{"dictionary":{"from":"to"},"context_enabled":false,"unknown":17}"#;
        fs::write(&path, original).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let result = update_config_key(&path, "recording_sounds", json!(false));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        for original in ["{broken", "[]", "null"] {
            fs::write(&path, original).unwrap();
            let mut called = false;
            let result = mutate_config(&path, |_| {
                called = true;
                Ok(())
            });
            assert!(result.is_err(), "must refuse invalid config: {original}");
            assert!(!called);
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
        }
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let mut called = false;
        assert!(mutate_config(&path, |_| {
            called = true;
            Ok(())
        })
        .is_err());
        assert!(!called, "I/O error must not run mutation");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn p06_dictionary_save_rejects_equivalent_sources_with_conflicting_targets() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"dictionary":{},"future":17}"#).unwrap();
        let original = fs::read(&path).unwrap();
        for dictionary in [
            json!({"foo":"First","FOO":"Second"}),
            json!({"My Torch":"First","mytorch":"Second"}),
        ] {
            // 歷史的「記住正確用語…」會把這段原樣顯示給使用者：用字典頁的欄位名稱，
            // 而且那張表單只有一組欄位、刪不到另一筆，要指到「字典」頁去處理。
            let message = update_config_key(&path, "dictionary", dictionary)
                .unwrap_err()
                .to_string();
            assert!(
                message.contains("「常被聽成」") && message.contains("「應該是」"),
                "{message}"
            );
            assert!(message.contains("請到「字典」"), "{message}");
            assert!(!message.contains("誤認詞"), "{message}");
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        update_config_key(&path, "dictionary", json!({"foo":"Same","FOO":"Same"})).unwrap();
        let legacy = json!({"dictionary":{"foo":"First","FOO":"Second"},"future":17});
        fs::write(&path, legacy.to_string()).unwrap();
        let original = fs::read(&path).unwrap();
        assert!(update_config_key(&path, "dictionary", legacy["dictionary"].clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        update_config_key(&path, "recording_sounds", json!(false)).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn p07_loading_existing_config_repairs_private_permissions() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"context_enabled":false,"future":17}"#).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg["context_enabled"], false);
        assert_eq!(cfg["future"], 17);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// 權限已正確時讀設定不再 chmod：chmod 即使值相同也會更新 ctime（一次中繼資料寫入），
    /// 而設定每次聽寫要讀好幾次。
    #[test]
    fn reading_config_with_private_permissions_does_not_touch_metadata() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"context_enabled":false}"#).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let ctime = |p: &Path| {
            let m = fs::metadata(p).unwrap();
            (m.ctime(), m.ctime_nsec())
        };
        let (file_before, dir_before) = (ctime(&path), ctime(&dir));
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(read_config(&path).unwrap()["context_enabled"], false);
        assert_eq!(load_config(&path)["context_enabled"], false);
        assert_eq!(ctime(&path), file_before);
        assert_eq!(ctime(&dir), dir_before);
        fs::remove_dir_all(dir).unwrap();
    }

    /// 熱鍵衝突遷移每個行程只需成功一次：之後的 load 不再為它多讀一次設定或寫檔。
    #[test]
    fn hotkey_migration_runs_until_it_succeeds_once() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = tempdir();
        let path = dir.join("config.json");
        let conflicting = r#"{"hotkey":"Fn","rewrite_hotkey":"Fn+Space"}"#;
        fs::write(&path, conflicting).unwrap();
        let migrated = AtomicBool::new(false);
        let settings = Settings::load_with_migration(&path, &migrated);
        assert!(migrated.load(Ordering::SeqCst));
        assert_eq!(
            settings.action_hotkey("rewrite_hotkey"),
            crate::hotkey::REWRITE_COMBO
        );
        // 已遷移過：之後即使設定檔被外部改回衝突，也只讀、不寫。
        fs::write(&path, conflicting).unwrap();
        let settings = Settings::load_with_migration(&path, &migrated);
        assert_eq!(settings.action_hotkey("rewrite_hotkey"), "Fn+Space");
        assert_eq!(fs::read_to_string(&path).unwrap(), conflicting);
        // 遷移失敗（讀不到設定）不算完成，下次 load 再試。
        fs::write(&path, "{broken").unwrap();
        let retry = AtomicBool::new(false);
        let _ = Settings::load_with_migration(&path, &retry);
        assert!(!retry.load(Ordering::SeqCst));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn batch_d_recordings_keep_shortest_retention() {
        for (history, expected) in [
            ("none", 0),
            ("24h", 1),
            ("7d", 7),
            ("30d", 7),
            ("forever", 7),
        ] {
            for legacy in [None, Some(0), Some(1), Some(7), Some(30)] {
                let mut raw = serde_json::json!({"history_retention":history});
                if let Some(days) = legacy {
                    raw["recording_retention_days"] = days.into();
                }
                let settings = Settings {
                    raw: raw.as_object().unwrap().clone(),
                };
                assert_eq!(
                    settings.recording_retention_days(),
                    expected.min(legacy.unwrap_or(7)),
                    "{history} {legacy:?}"
                );
                assert_eq!(settings.history_retention(), history);
            }
        }
    }

    #[test]
    fn conflicting_job_five_hotkeys_migrate_atomically_with_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::TempDir::new("shuotype-hotkey-test");
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"hotkey":"Fn","paste_last_hotkey":"Ctrl+Cmd+V","revert_raw_hotkey":"Ctrl+Cmd+Z","rewrite_hotkey":"Fn+Space","translate_hotkey":"Fn+Shift","unknown":17}"#).unwrap();
        super::migrate_conflicting_hotkeys(&path).unwrap();
        let settings = super::Settings::from_path(&path);
        assert_eq!(
            settings.action_hotkey("rewrite_hotkey"),
            crate::hotkey::REWRITE_COMBO
        );
        assert_eq!(
            settings.action_hotkey("translate_hotkey"),
            crate::hotkey::TRANSLATE_COMBO
        );
        assert_eq!(settings.action_hotkey("paste_last_hotkey"), "Ctrl+Cmd+V");
        assert_eq!(settings.action_hotkey("revert_raw_hotkey"), "Ctrl+Cmd+Z");
        assert_eq!(settings.raw.get("unknown"), Some(&serde_json::json!(17)));
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(settings.usable_hotkey_bindings().unwrap().1.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nonconflicting_saved_action_hotkeys_are_left_unchanged() {
        let dir = crate::test_support::TempDir::new("shuotype-hotkey-test");
        let path = dir.join("config.json");
        let original =
            r#"{"hotkey":"F5","rewrite_hotkey":"Fn+Space","translate_hotkey":"Fn+Shift"}"#;
        std::fs::write(&path, original).unwrap();
        super::migrate_conflicting_hotkeys(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn target_language_names_match_frontend() {
        let frontend = include_str!("../../src/languages.ts");
        for code in TARGET_LANGUAGES {
            let key = if code.contains('-') {
                format!("\"{code}\"")
            } else {
                code.to_string()
            };
            let entry = format!("{key}: \"{}\"", target_language_name(code));
            assert!(frontend.contains(&entry), "languages.ts 缺 {entry}");
        }
    }
    #[test]
    fn new_install_defaults_main_hotkey_to_fn() {
        let dir = tempdir();
        let path = dir.join("config.json");
        let settings = Settings::from_path(&path);
        assert_eq!(settings.hotkey_combo(), "Fn");
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["hotkey"], "Fn");
        let (bindings, disabled) = settings.usable_hotkey_bindings().unwrap();
        assert_eq!(bindings.main, "Fn".parse().unwrap());
        assert!(
            disabled.is_empty(),
            "預設動作鍵不得與 Fn 衝突：{disabled:?}"
        );
    }
    #[test]
    fn existing_config_keeps_its_main_hotkey() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"hotkey":"Opt+Shift+C"}"#).unwrap();
        assert_eq!(Settings::from_path(&path).hotkey_combo(), "Opt+Shift+C");
        // 預設改 Fn 之前的設定檔若缺鍵，沿用當時的預設而不是換成 Fn。
        fs::write(&path, r#"{"history_enabled":true}"#).unwrap();
        assert_eq!(Settings::from_path(&path).hotkey_combo(), "Opt+Shift+C");
        super::migrate_conflicting_hotkeys(&path).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            r#"{"history_enabled":true}"#
        );
    }
    #[test]
    fn old_config_keeps_raw_and_intent_sharing_off() {
        let settings = super::Settings {
            raw: serde_json::from_value(
                serde_json::json!({"stt_provider":"elevenlabs","polish_mode":"natural"}),
            )
            .unwrap(),
        };
        assert_eq!(settings.polish_mode(), super::PolishMode::Natural);
        assert!(!settings.intent_consent_valid());
        assert!(!settings.intent_cursor_context());
        let empty = super::Settings {
            raw: serde_json::Map::new(),
        };
        assert_eq!(empty.polish_mode(), super::PolishMode::Raw);
        assert_eq!(settings.raw.get("stt_provider").unwrap(), "elevenlabs");
    }
    #[test]
    fn action_hotkeys_default_for_old_config_and_round_trip_disabled_values() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"hotkey":"F5","unknown":17}"#).unwrap();
        let settings = Settings::from_path(&path);
        assert_eq!(
            settings.action_hotkey("paste_last_hotkey"),
            crate::hotkey::PASTE_LAST_COMBO
        );
        assert_eq!(
            settings.action_hotkey("revert_raw_hotkey"),
            crate::hotkey::REVERT_RAW_COMBO
        );
        update_config_key(&path, "paste_last_hotkey", "".into()).unwrap();
        update_config_key(&path, "revert_raw_hotkey", "Ctrl+Cmd+R".into()).unwrap();
        let settings = Settings::from_path(&path);
        assert_eq!(settings.action_hotkey("paste_last_hotkey"), "");
        assert_eq!(settings.action_hotkey("revert_raw_hotkey"), "Ctrl+Cmd+R");
        assert_eq!(settings.raw["unknown"], 17);
        assert!(settings
            .usable_hotkey_bindings()
            .unwrap()
            .0
            .paste_last
            .is_none());
        assert_eq!(
            settings.action_hotkey("rewrite_hotkey"),
            crate::hotkey::REWRITE_COMBO
        );
        assert_eq!(
            settings.action_hotkey("translate_hotkey"),
            crate::hotkey::TRANSLATE_COMBO
        );
        assert_eq!(settings.target_language(), "en");
        update_config_key(&path, "target_language", "ja".into()).unwrap();
        let started = Settings::from_path(&path).target_language();
        update_config_key(&path, "target_language", "fr".into()).unwrap();
        assert_eq!(started, "ja");
        assert_eq!(Settings::from_path(&path).target_language(), "fr");
    }

    #[test]
    fn automatic_terms_only_expand_asr_vocabulary() {
        let raw = serde_json::from_value(serde_json::json!({
            "vocabulary":["Manual"],
            "learned_vocabulary":[
                {"from":"Cloude","term":"Claude","observations":2,"active":true,"dismissed":false},
                {"from":"Fliyter","term":"Flutter","observations":1,"active":false,"dismissed":false}
            ]
        })).unwrap();
        let settings = super::Settings { raw };
        assert_eq!(settings.manual_vocabulary(), vec!["Manual"]);
        assert_eq!(settings.vocabulary(), vec!["Manual", "Claude"]);
    }
    use super::*;

    #[test]
    fn no_verbatim_defaults_on_for_existing_configs_and_preserves_opt_out() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{"stt_provider":"elevenlabs","dictionary":{"fed average":"FedAvg"}}"#,
        )
        .unwrap();
        assert!(Settings::from_path(&path).stt_no_verbatim());
        update_config_keys(&path, vec![("elevenlabs_no_verbatim".into(), false.into())]).unwrap();
        let settings = Settings::from_path(&path);
        assert!(!settings.stt_no_verbatim());
        assert!(settings.cloud_stt());
        assert_eq!(settings.raw["dictionary"]["fed average"], "FedAvg");
    }

    #[test]
    fn service_list_and_per_service_values_round_trip() {
        use crate::stt::provider::ProviderId::{ElevenLabs, Gemini, Groq};
        let services = vec![(Gemini, true), (ElevenLabs, false)];
        let s = Settings {
            raw: json!({
                "stt_services": stt_services_value(&services),
                "stt_models": {"elevenlabs": "kept"},
                "stt_keyterms": {"deepgram": true},
            })
            .as_object()
            .cloned()
            .unwrap(),
        };
        assert_eq!(s.stt_services(), services);
        // 只改這一家，其他服務的既有項目保留。
        assert_eq!(
            s.stt_models_with(Gemini, "gemini-3.8-flash"),
            json!({"elevenlabs": "kept", "gemini": "gemini-3.8-flash"})
        );
        assert_eq!(
            s.stt_keyterms_with(Groq, false),
            json!({"deepgram": true, "groq": false})
        );
        assert_eq!(s.stt_model_for(ElevenLabs), Some("kept"));
        assert_eq!(s.stt_model_for(Gemini), None);
    }

    #[test]
    fn keyterms_toggle_is_per_service() {
        let with = |raw: Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        let s = with(json!({"stt_keyterms": {"groq": true}, "elevenlabs_keyterms": false}));
        assert!(s.stt_keyterms_for(ProviderId::Groq));
        assert!(!s.stt_keyterms_for(ProviderId::OpenAI));
        assert!(!s.stt_keyterms_for(ProviderId::ElevenLabs));
        assert!(with(json!({"elevenlabs_keyterms": true})).stt_keyterms_for(ProviderId::ElevenLabs));
        assert!(!s.stt_keyterms_for(ProviderId::Gemini));
    }

    #[test]
    fn typed_getters_fall_back_on_missing_or_mistyped_values() {
        let s = Settings {
            raw: json!({"on": true, "off": false, "text": "x", "number": 1, "version": 2})
                .as_object()
                .cloned()
                .unwrap(),
        };
        assert!(s.bool_or("on", false));
        assert!(!s.bool_or("off", true));
        assert!(s.bool_or("missing", true));
        assert!(!s.bool_or("text", false), "型別不對用預設");
        assert_eq!(s.str_of("text"), Some("x"));
        assert_eq!(s.str_of("number"), None);
        assert_eq!(s.str_or("missing", "default"), "default");
        assert_eq!(s.str_or("on", "default"), "default");
        assert!(s.version_is("version", 2));
        assert!(!s.version_is("version", 1));
        assert!(!s.version_is("text", 2));
        assert!(!s.version_is("missing", 0));
    }

    #[test]
    fn consent_is_per_service() {
        let with = |raw: Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        let s = with(json!({"groq_stt_consent": true}));
        assert!(s.stt_consent_for(ProviderId::Groq));
        assert!(!s.stt_consent_for(ProviderId::Deepgram));
        assert!(!s.stt_consent_for(ProviderId::OpenAI));
        assert!(!s.stt_consent_for(ProviderId::Mistral));
    }

    #[test]
    fn legacy_elevenlabs_screen_terms_no_longer_take_effect() {
        let with = |raw: Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        let legacy = with(
            json!({"stt_provider": "elevenlabs", "elevenlabs_consent": true,
            "elevenlabs_keyterms": true, "elevenlabs_screen_terms": true, "context_enabled": true}),
        );
        assert!(legacy.legacy_screen_terms_needs_reset());
        // 已遷移或從未開啟：不需再寫。
        assert!(!with(json!({"elevenlabs_screen_terms": false})).legacy_screen_terms_needs_reset());
        assert!(!with(json!({})).legacy_screen_terms_needs_reset());
    }

    #[test]
    fn failover_ack_missing_key_follows_migration_rule() {
        let with = |raw: Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        let two = json!([{"id": "elevenlabs", "enabled": true}, {"id": "gemini", "enabled": true}]);
        // 缺鍵：已啟用雲端少於 2 家才視為已確認，與遷移同一規則。
        assert!(with(json!({})).stt_failover_ack());
        assert!(
            with(json!({"stt_services": [{"id": "gemini", "enabled": true}]})).stt_failover_ack()
        );
        assert!(!with(json!({"stt_services": two.clone()})).stt_failover_ack());
        // 有鍵時照值。
        assert!(
            with(json!({"stt_services": two.clone(), "stt_failover_ack": true})).stt_failover_ack()
        );
        assert!(!with(json!({"stt_failover_ack": false})).stt_failover_ack());
        for odd in [json!(null), json!("false"), json!("true"), json!(1)] {
            assert!(!with(json!({"stt_failover_ack": odd})).stt_failover_ack());
        }
    }

    #[test]
    fn stt_chain_is_derived_from_legacy_provider_key() {
        use crate::stt::provider::ProviderId::{ElevenLabs, Local};
        let with = |raw: Value| Settings {
            raw: raw.as_object().cloned().unwrap(),
        };
        // 舊設定選 ElevenLabs → ElevenLabs 在前、本機備援；只用第一家。
        let el = with(json!({"stt_provider": "elevenlabs"}));
        assert_eq!(el.stt_route(), ElevenLabs);
        assert!(el.cloud_stt());
        // 服務清單：去重、忽略本機與未知值；目前使用中的雲端服務若不在清單內就補上。
        let list = with(json!({"stt_provider": "local", "stt_services": [
            {"id": "gemini", "enabled": true}, {"id": "local", "enabled": true},
            {"id": "unknown-service", "enabled": true}, {"id": "gemini", "enabled": false},
            {"id": "elevenlabs"}]}));
        assert_eq!(
            list.stt_services(),
            vec![
                (crate::stt::provider::ProviderId::Gemini, true),
                (ElevenLabs, false)
            ]
        );
        assert_eq!(el.stt_services(), vec![(ElevenLabs, true)]);
        assert!(with(json!({})).stt_services().is_empty());

        let gm = with(json!({"stt_provider": "gemini"}));
        assert_eq!(gm.stt_route(), crate::stt::provider::ProviderId::Gemini);
        assert!(gm.cloud_stt());
        assert!(!gm.stt_consent_for(crate::stt::provider::ProviderId::Gemini));
        // 本機、缺鍵、未知值、型別錯誤：一律只有本機，與泛化前「不是 elevenlabs 就是本機」相同。
        for raw in [
            json!({"stt_provider": "local"}),
            json!({}),
            json!({"stt_provider": "unknown-service"}),
            json!({"stt_provider": 1}),
        ] {
            let s = with(raw);
            assert_eq!(s.stt_route(), Local);
            assert!(!s.cloud_stt());
        }
    }

    // 對應 prototype/tests/test_config.py::test_missing_file_creates_defaults_with_private_mode
    #[test]
    fn missing_file_creates_defaults_with_private_mode() {
        let dir = tempdir();
        let path = dir.join("cfg").join("config.json");
        let cfg = load_config(&path);
        assert_eq!(cfg.get("whisper_model").unwrap(), default_stt_model());
        assert_eq!(
            cfg.get("setup_completed").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(cfg.get("dictionary"), Some(&json!({})));
        assert_eq!(
            cfg.get("correct_consent_version").and_then(Value::as_u64),
            Some(0)
        );
        assert_eq!(
            cfg.get("codex_correction_preferences")
                .and_then(Value::as_str),
            Some("")
        );
        assert_eq!(
            cfg.get("codex_share_context_terms")
                .and_then(Value::as_bool),
            Some(false)
        );
        assert!(path.exists());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dmode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dmode, 0o700);
    }

    #[test]
    fn typing_speed_is_optional_positive_and_preserved_with_other_settings() {
        assert_eq!(default_config()["typing_speed_cpm"], 40);
        for (value, expected) in [
            (Value::Null, 40.0),
            (json!(0), 40.0),
            (json!(-5), 40.0),
            (json!("fast"), 40.0),
            (json!(65.5), 65.5),
        ] {
            let settings = Settings {
                raw: Map::from_iter([("typing_speed_cpm".into(), value)]),
            };
            assert_eq!(settings.typing_speed_cpm(), expected);
        }
        let dir = tempdir();
        let path = dir.join("typing.json");
        fs::write(&path, r#"{"typing_speed_cpm":65.5}"#).unwrap();
        update_config_key(&path, "history_enabled", json!(false)).unwrap();
        assert_eq!(Settings::from_path(&path).typing_speed_cpm(), 65.5);
    }

    // 對應 test_valid_file_overrides_defaults
    #[test]
    fn valid_file_overrides_defaults() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"whisper_model": "small", "llm_enabled": false}"#).unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.get("whisper_model").unwrap(), "small");
        assert_eq!(cfg.get("llm_enabled").unwrap(), false);
        // 未指定的鍵保留預設
        assert!(cfg
            .get("llm_model")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("Qwen"));
        let settings = Settings::from_path(&path);
        assert_eq!(settings.history_retention(), "forever");
        assert!(settings.mute_while_recording());
        assert!(settings.recording_sounds());
    }

    #[test]
    fn exact_legacy_builtin_dictionary_is_removed_but_custom_data_is_preserved() {
        let dir = tempdir();
        let legacy_path = dir.join("legacy.json");
        fs::write(
            &legacy_path,
            r#"{"dictionary":{"GBT":"GPT","My Torch":"PyTorch"}}"#,
        )
        .unwrap();
        let migrated = load_config(&legacy_path);
        assert_eq!(migrated.get("dictionary"), Some(&json!({})));
        assert_eq!(
            migrated
                .get("dictionary_defaults_version")
                .and_then(Value::as_u64),
            Some(DICTIONARY_DEFAULTS_VERSION)
        );

        let custom_path = dir.join("custom.json");
        fs::write(
            &custom_path,
            r#"{"dictionary":{"GBT":"GPT","My Torch":"PyTorch","克拉洛":"ShuoType"}}"#,
        )
        .unwrap();
        let preserved = load_config(&custom_path);
        assert_eq!(preserved["dictionary"]["克拉洛"], "ShuoType");
        assert_eq!(preserved["dictionary"]["GBT"], "GPT");
    }

    // 對應 test_corrupt_json_returns_defaults_without_exception
    #[test]
    fn corrupt_json_returns_defaults_without_exception() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, "{not json!!").unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.get("whisper_model").unwrap(), default_stt_model());
    }

    // update_config_key：改一鍵、留其餘（含未知鍵）、權限 0600
    #[test]
    fn update_config_key_preserves_other_fields() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"future_field": 42, "llm_enabled": false}"#).unwrap();
        update_config_key(
            &path,
            "input_device",
            serde_json::json!("MacBook Pro麥克風"),
        )
        .unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.get("input_device").unwrap(), "MacBook Pro麥克風");
        assert_eq!(cfg.get("future_field").unwrap(), 42);
        assert_eq!(cfg.get("llm_enabled").unwrap(), false);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 對應 test_unknown_keys_are_preserved_in_returned_config
    #[test]
    fn unknown_keys_are_preserved_in_returned_config() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"future_field": {"a": 1}}"#).unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.get("future_field").unwrap()["a"], 1);
        assert_eq!(cfg.get("whisper_model").unwrap(), default_stt_model());
    }

    // JSON root 不是 object → 退預設值
    #[test]
    fn non_object_root_returns_defaults() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, "[1,2,3]").unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.get("whisper_model").unwrap(), default_stt_model());
    }

    #[test]
    fn polish_mode_defaults_raw_and_unknown_is_safe_raw() {
        let dir = tempdir();
        let missing = dir.join("missing.json");
        let defaults = Settings::from_path(&missing);
        assert_eq!(defaults.polish_mode(), PolishMode::Raw);
        assert!(defaults.local_only());

        let invalid = dir.join("invalid-mode.json");
        fs::write(&invalid, r#"{"polish_mode":"surprise"}"#).unwrap();
        assert_eq!(Settings::from_path(&invalid).polish_mode(), PolishMode::Raw);
    }

    #[test]
    fn all_polish_modes_round_trip_and_consent_versions_are_exact() {
        for (raw, expected) in [
            ("raw", PolishMode::Raw),
            ("clean", PolishMode::Clean),
            ("correct", PolishMode::Correct),
            ("organize", PolishMode::Organize),
        ] {
            assert_eq!(PolishMode::from_str(raw).unwrap(), expected);
            assert_eq!(expected.as_str(), raw);
        }

        let dir = tempdir();
        let path = dir.join("consent.json");
        fs::write(
            &path,
            format!(
                r#"{{"correct_consent_version":{},"organize_consent_version":{},"cloud_consent_version":{}}}"#,
                CORRECT_CONSENT_VERSION, ORGANIZE_CONSENT_VERSION, CLOUD_CONSENT_VERSION
            ),
        )
        .unwrap();
        let settings = Settings::from_path(&path);
        assert!(settings.correct_consent_valid());
        assert!(settings.organize_consent_valid());
        assert!(settings.cloud_consent_valid());

        update_config_key(
            &path,
            "correct_consent_version",
            Value::from(CORRECT_CONSENT_VERSION + 1),
        )
        .unwrap();
        assert!(!Settings::from_path(&path).correct_consent_valid());
    }

    #[test]
    fn codex_correction_preferences_are_bounded_and_context_terms_default_off() {
        let dir = tempdir();
        let defaults = Settings::from_path(&dir.join("defaults.json"));
        assert_eq!(defaults.codex_correction_preferences(), "");
        assert!(!defaults.codex_share_context_terms());
        assert!(!defaults.correct_consent_valid());

        let path = dir.join("codex-preferences.json");
        let preferences = format!("{}🧪不應讀到", "a".repeat(999));
        fs::write(
            &path,
            json!({
                "codex_correction_preferences": preferences,
                "codex_share_context_terms": true,
            })
            .to_string(),
        )
        .unwrap();
        let settings = Settings::from_path(&path);
        let bounded = settings.codex_correction_preferences();
        assert_eq!(
            bounded.chars().count(),
            CODEX_CORRECTION_PREFERENCES_MAX_CHARS
        );
        assert!(bounded.ends_with('🧪'));
        assert!(!bounded.contains("不應讀到"));
        assert!(settings.codex_share_context_terms());
    }

    #[test]
    fn revoked_consent_pairs_clear_cloud_and_codex_context_consent() {
        let mut raw = json!({
            "llm_provider": "custom",
            "llm_base_url": "https://api.example.com/v1",
            "cloud_consent_version": CLOUD_CONSENT_VERSION,
            "cloud_consent_origin": "https://api.example.com",
            "cloud_consent_target": "custom:https://api.example.com",
            "codex_share_context_terms": true,
            "codex_context_consent_version": CODEX_CONTEXT_CONSENT_VERSION,
            "codex_context_consent_target": "target:context-terms-v1",
        })
        .as_object()
        .cloned()
        .unwrap();
        assert!(Settings { raw: raw.clone() }.cloud_consent_valid());
        raw.extend(cloud_consent_revoked());
        raw.extend(codex_context_consent_revoked());
        let revoked = Settings { raw };
        assert!(!revoked.cloud_consent_valid());
        assert!(!revoked.codex_share_context_terms());
        for key in [
            "cloud_consent_origin",
            "cloud_consent_target",
            "codex_context_consent_target",
        ] {
            assert_eq!(revoked.raw[key], Value::Null, "{key}");
        }
        assert_eq!(revoked.raw["codex_context_consent_version"], 0);
    }

    #[test]
    fn remote_cloud_consent_is_bound_to_the_exact_origin() {
        let dir = tempdir();
        let path = dir.join("cloud-consent.json");
        fs::write(
            &path,
            format!(
                r#"{{"llm_provider":"custom","llm_base_url":"https://api.example.com/v1","cloud_consent_version":{},"cloud_consent_origin":"https://api.example.com"}}"#,
                CLOUD_CONSENT_VERSION
            ),
        )
        .unwrap();
        assert!(Settings::from_path(&path).cloud_consent_valid());

        update_config_key(
            &path,
            "llm_base_url",
            Value::String("https://other.example.com/v1".into()),
        )
        .unwrap();
        assert!(!Settings::from_path(&path).cloud_consent_valid());
    }

    #[test]
    fn codex_consent_is_bound_to_auth_contract_and_separate_context_scope() {
        let dir = tempdir();
        let path = dir.join("codex-consent.json");
        let chat_target = crate::codex::contract_consent_target_values(
            crate::codex::CodexAuthMode::ChatGpt,
            "0.145.0",
            "codex-cli 0.145.0",
            "/test/codex",
            "executable-hash",
            "capability-hash",
        );
        fs::write(
            &path,
            json!({
                "llm_provider": "codex",
                "local_only": false,
                "codex_auth_kind": "chat_gpt",
                "codex_cli_version": "0.145.0",
                "codex_cli_raw_version": "codex-cli 0.145.0",
                "codex_cli_path": "/test/codex",
                "codex_executable_sha256": "executable-hash",
                "codex_capability_fingerprint": "capability-hash",
                "cloud_consent_version": CLOUD_CONSENT_VERSION,
                "cloud_consent_target": chat_target,
                "codex_context_consent_version": CODEX_CONTEXT_CONSENT_VERSION,
                "codex_context_consent_target": format!("{chat_target}:context-terms-v1"),
            })
            .to_string(),
        )
        .unwrap();
        let settings = Settings::from_path(&path);
        assert!(settings.cloud_consent_valid());
        assert!(settings.codex_context_consent_valid());

        update_config_key(&path, "codex_cli_version", Value::String("0.146.0".into())).unwrap();
        let changed_version = Settings::from_path(&path);
        assert!(!changed_version.cloud_consent_valid());
        assert!(!changed_version.codex_context_consent_valid());

        update_config_key(&path, "codex_cli_version", Value::String("0.145.0".into())).unwrap();
        update_config_key(
            &path,
            "codex_capability_fingerprint",
            Value::String("changed-capability".into()),
        )
        .unwrap();
        let changed_capability = Settings::from_path(&path);
        assert!(!changed_capability.cloud_consent_valid());
        assert!(!changed_capability.codex_context_consent_valid());

        update_config_key(
            &path,
            "codex_capability_fingerprint",
            Value::String("capability-hash".into()),
        )
        .unwrap();
        update_config_key(
            &path,
            "codex_cli_path",
            Value::String("/different/codex".into()),
        )
        .unwrap();
        let changed_path = Settings::from_path(&path);
        assert!(!changed_path.cloud_consent_valid());
        assert!(!changed_path.codex_context_consent_valid());

        update_config_key(&path, "codex_cli_path", Value::String("/test/codex".into())).unwrap();
        update_config_key(&path, "codex_auth_kind", Value::String("api_key".into())).unwrap();
        let changed_auth = Settings::from_path(&path);
        assert!(!changed_auth.cloud_consent_valid());
        assert!(!changed_auth.codex_context_consent_valid());

        // 任何 custom provider 的 version/origin 同意都不可變成 Codex 同意。
        update_config_keys(
            &path,
            vec![
                ("codex_auth_kind".into(), "chat_gpt".into()),
                (
                    "cloud_consent_target".into(),
                    "custom:https://api.example.com".into(),
                ),
                (
                    "cloud_consent_origin".into(),
                    "https://api.example.com".into(),
                ),
            ],
        )
        .unwrap();
        assert!(!Settings::from_path(&path).cloud_consent_valid());
    }

    /// 離開測試（含失敗）就刪掉。
    fn tempdir() -> crate::test_support::TempDir {
        crate::test_support::TempDir::new("shuotype-test")
    }
}

#[cfg(test)]
mod typing_hint_tests {
    use super::*;
    #[test]
    fn typing_hint_defaults_enabled_and_has_no_attempt() {
        let cfg = Settings {
            raw: default_config(),
        };
        assert!(cfg.typing_hint_enabled());
        assert_eq!(cfg.typing_hint_last_attempt(), None);
        assert_eq!(cfg.typing_hint_hotkey(), crate::hotkey::DEFAULT_COMBO);
    }
    #[test]
    fn typing_hint_explicit_disable_and_unix_attempt_are_read_without_personal_config() {
        let cfg = Settings {
            raw: serde_json::from_value(
                json!({"typing_hint_enabled":false, "typing_hint_last_attempt":172801, "hotkey":""}),
            )
            .unwrap(),
        };
        assert!(!cfg.typing_hint_enabled());
        assert_eq!(cfg.typing_hint_last_attempt(), Some(172801));
        assert_eq!(cfg.typing_hint_hotkey(), "");
    }
}
