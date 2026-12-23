//! 麥克風排名（設定鍵 `microphone_ranking`）：有序清單，元素是裝置名稱或 `"auto"`。
//! 每次開始錄音時依序找第一個「目前接上且有輸入」的項目；遇到 `"auto"` 用自動規則
//! （有線外接 → 內建（螢幕闔上時跳過）→ 藍牙／無線接續互通／不明；永不自動選虛擬與聚合裝置）。
//! 全部找不到就用系統預設。裝置資訊一律來自 CoreAudio metadata（不開裝置）。
//!
//! 這裡只放純邏輯與設定讀寫，方便用假裝置清單測試；列舉裝置在 `microphone_candidates`。

use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;

pub const AUTO: &str = "auto";
pub const KEY: &str = "microphone_ranking";
/// 上次提醒「藍牙麥克風可能較慢」的時間（Unix 秒）。
pub const BLUETOOTH_REMINDER_KEY: &str = "bluetooth_mic_reminder_last";
/// 清單上限：記成「已見過」的裝置會一直累積，超過就丟掉最尾端的。
const MAX_ITEMS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicKind {
    BuiltIn,
    Usb,
    Thunderbolt,
    FireWire,
    Pci,
    Avb,
    Hdmi,
    DisplayPort,
    /// 有線接上的 iPhone（接續互通相機／麥克風）。
    ContinuityWired,
    /// 藍牙（含 BLE）。
    Bluetooth,
    /// 無線接續互通（附近的 iPhone）。
    ContinuityWireless,
    Virtual,
    Aggregate,
    Unknown,
}

impl MicKind {
    pub fn is_wired_external(self) -> bool {
        matches!(
            self,
            Self::Usb
                | Self::Thunderbolt
                | Self::FireWire
                | Self::Pci
                | Self::Avb
                | Self::Hdmi
                | Self::DisplayPort
                | Self::ContinuityWired
        )
    }

    pub fn is_bluetooth(self) -> bool {
        self == Self::Bluetooth
    }

    /// 自動規則的順位（小者優先）；虛擬與聚合裝置不參加。
    fn auto_tier(self) -> Option<u8> {
        match self {
            kind if kind.is_wired_external() => Some(0),
            Self::BuiltIn => Some(1),
            Self::Bluetooth | Self::ContinuityWireless | Self::Unknown => Some(2),
            _ => None,
        }
    }
}

/// 目前接上、有輸入的一個裝置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MicDevice {
    pub name: String,
    pub kind: MicKind,
}

/// 這次錄音要用哪一支。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Resolution {
    /// 命中的排名項目（裝置名稱或 `"auto"`）；None＝全部找不到，用系統預設。
    pub item: Option<String>,
    /// 要開的裝置名稱；None＝系統預設。
    pub device: Option<String>,
    pub kind: Option<MicKind>,
}

/// 清理：去空白與重複、確保剛好一個 `"auto"`（缺了補在最後）、限制長度。
pub fn normalize(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let item = item.trim().to_string();
        if item.is_empty() || out.contains(&item) {
            continue;
        }
        out.push(item);
    }
    if !out.iter().any(|item| item == AUTO) {
        out.push(AUTO.into());
    }
    if out.len() > MAX_ITEMS {
        // 先拿出 "auto"、丟掉超出的尾端，再把 "auto" 放回原位（原位已被截掉就放最後）。
        let auto_at = out.iter().position(|item| item == AUTO).unwrap();
        out.remove(auto_at);
        out.truncate(MAX_ITEMS - 1);
        out.insert(auto_at.min(out.len()), AUTO.into());
    }
    out
}

/// 從設定讀出排名。新鍵不存在（或格式不對）時由舊鍵遷移：
/// `input_device` 有值 → `[input_device, "auto"]`；沒有 → `["auto"]`。
pub fn from_config(cfg: &Map<String, Value>) -> Vec<String> {
    if let Some(items) = cfg.get(KEY).and_then(Value::as_array) {
        let names: Option<Vec<String>> = items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect();
        if let Some(names) = names {
            return normalize(names);
        }
    }
    let legacy = cfg
        .get("input_device")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    normalize(legacy.map(str::to_string))
}

/// 讀、改、寫排名（在設定寫入鎖內）；回傳寫入後的排名。舊鍵 `input_device` 不動。
pub fn update(
    path: &Path,
    change: impl FnOnce(Vec<String>) -> Vec<String>,
) -> anyhow::Result<Vec<String>> {
    crate::settings::mutate_config(path, |cfg| {
        let next = normalize(change(from_config(cfg)));
        cfg.insert(
            KEY.into(),
            Value::Array(next.iter().cloned().map(Value::String).collect()),
        );
        Ok(next)
    })
}

/// 排到第一（選單列、卡片「改用」、設定頁「設為第一」）。
pub fn promote(ranking: Vec<String>, item: &str) -> Vec<String> {
    let item = item.trim();
    if item.is_empty() {
        return normalize(ranking);
    }
    normalize(
        std::iter::once(item.to_string()).chain(ranking.into_iter().filter(|other| other != item)),
    )
}

/// 記成「已見過」：放到 `"auto"` 之後（清單尾端），已在清單裡就不動。
pub fn mark_seen(ranking: Vec<String>, name: &str) -> Vec<String> {
    if ranking.iter().any(|item| item == name) {
        return ranking;
    }
    normalize(ranking.into_iter().chain(std::iter::once(name.to_string())))
}

/// 同名裝置有兩個以上時分不出是哪一支（例如同名的藍牙與 USB），一律不選。
pub(crate) fn unambiguous<'a>(devices: &'a [MicDevice], name: &str) -> Option<&'a MicDevice> {
    let mut matches = devices.iter().filter(|device| device.name == name);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

/// 自動規則：有線外接 → 內建（螢幕闔上時跳過）→ 藍牙／無線接續互通／不明。
/// 同一順位有多支時：上次用過的那支優先，否則依名稱排序取第一支（穩定，不隨列舉順序跳動）。
pub fn auto_pick<'a>(
    devices: &'a [MicDevice],
    last_used: Option<&str>,
    clamshell_closed: &mut dyn FnMut() -> bool,
) -> Option<&'a MicDevice> {
    let mut candidates: Vec<(u8, &MicDevice)> = devices
        .iter()
        .filter(|device| unambiguous(devices, &device.name).is_some())
        .filter_map(|device| device.kind.auto_tier().map(|tier| (tier, device)))
        .collect();
    candidates.sort_by(|(ta, a), (tb, b)| ta.cmp(tb).then_with(|| a.name.cmp(&b.name)));
    let mut closed = None;
    for tier in 0..=2 {
        let in_tier: Vec<&MicDevice> = candidates
            .iter()
            .filter(|(t, _)| *t == tier)
            .map(|(_, device)| *device)
            .collect();
        if in_tier.is_empty() {
            continue;
        }
        if tier == 1 && *closed.get_or_insert_with(&mut *clamshell_closed) {
            continue;
        }
        let preferred = last_used.and_then(|last| in_tier.iter().find(|d| d.name == last));
        return Some(preferred.copied().unwrap_or(in_tier[0]));
    }
    None
}

/// 依排名決定這次錄音的麥克風。`clamshell_closed` 只在真的要考慮內建麥克風時才呼叫。
pub fn resolve(
    ranking: &[String],
    devices: &[MicDevice],
    last_used: Option<&str>,
    mut clamshell_closed: impl FnMut() -> bool,
) -> Resolution {
    for item in ranking {
        let found = if item == AUTO {
            auto_pick(devices, last_used, &mut clamshell_closed)
        } else {
            unambiguous(devices, item)
        };
        if let Some(device) = found {
            return Resolution {
                item: Some(item.clone()),
                device: Some(device.name.clone()),
                kind: Some(device.kind),
            };
        }
    }
    Resolution::default()
}

/// 使用者明確指定的麥克風錄到靜音時，建議下一次改用哪一支（例如無線麥的 USB 接收器插著、
/// 發射器沒開）。只有這次是由排名裡的具名項目選出（不是 `"auto"`），而且實際開到的就是那支，
/// 才找替代：把那支排除後套自動規則（同樣不選虛擬與聚合裝置）。
pub fn silent_alternative<'a>(
    used: &Resolution,
    opened: Option<&str>,
    devices: &'a [MicDevice],
    clamshell_closed: &mut dyn FnMut() -> bool,
) -> Option<&'a MicDevice> {
    let item = used.item.as_deref().filter(|item| *item != AUTO)?;
    let device = used.device.as_deref()?;
    if item != device || opened != Some(device) {
        return None;
    }
    let others: Vec<MicDevice> = devices
        .iter()
        .filter(|candidate| candidate.name != device)
        .cloned()
        .collect();
    let name = auto_pick(&others, None, clamshell_closed)?.name.clone();
    devices.iter().find(|candidate| candidate.name == name)
}

/// 「下一次改用」的一次性覆寫：只影響下一次錄音（開始錄音時取走），只在記憶體，不改排名。
/// 指定的裝置到時已不在就照排名選。
pub fn with_override(
    resolution: Resolution,
    devices: &[MicDevice],
    name: Option<&str>,
) -> (Resolution, bool) {
    match name.and_then(|name| unambiguous(devices, name)) {
        Some(device) => (
            Resolution {
                item: Some(device.name.clone()),
                device: Some(device.name.clone()),
                kind: Some(device.kind),
            },
            true,
        ),
        None => (resolution, false),
    }
}

/// 開始錄音後檢查有沒有沒見過的裝置。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    /// 要靜默記成「已見過」的裝置（內建、藍牙、無線、不明，或這次已經在用的那支）。
    pub seen: Vec<String>,
    /// 要在聽寫結束後詢問「改用」的有線外接麥克風（一次只問一支）。
    pub ask: Option<String>,
}

/// `in_use` 是這次實際在用的裝置：自動規則已經選中它就不必再問。
/// 虛擬與聚合裝置不記也不問；同名多裝置分不出身分，先不處理。
pub fn discover(ranking: &[String], devices: &[MicDevice], in_use: Option<&str>) -> Discovery {
    let mut found = Discovery::default();
    let mut unseen: Vec<&MicDevice> = devices
        .iter()
        .filter(|device| !ranking.contains(&device.name))
        .filter(|device| unambiguous(devices, &device.name).is_some())
        .filter(|device| !matches!(device.kind, MicKind::Virtual | MicKind::Aggregate))
        .collect();
    unseen.sort_by(|a, b| a.name.cmp(&b.name));
    for device in unseen {
        if device.kind.is_wired_external() && in_use != Some(device.name.as_str()) {
            if found.ask.is_none() {
                found.ask = Some(device.name.clone());
            }
        } else {
            found.seen.push(device.name.clone());
        }
    }
    found
}

/// 藍牙提醒最多每 24 小時一次；時鐘倒退時不提醒（與更好麥克風提示同一套節流）。
pub fn bluetooth_reminder_due(now: u64, last: Option<u64>) -> bool {
    crate::microphone_hint::attempt_due(now, last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dev(name: &str, kind: MicKind) -> MicDevice {
        MicDevice {
            name: name.into(),
            kind,
        }
    }
    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }
    fn open() -> impl FnMut() -> bool {
        || false
    }

    #[test]
    fn migration_from_legacy_input_device() {
        let cfg = json!({"input_device": "DJI Mic"});
        assert_eq!(
            from_config(cfg.as_object().unwrap()),
            s(&["DJI Mic", "auto"])
        );
        for legacy in [
            json!({"input_device": ""}),
            json!({}),
            json!({"input_device": null}),
        ] {
            assert_eq!(from_config(legacy.as_object().unwrap()), s(&["auto"]));
        }
        // 新鍵優先；舊鍵只在新鍵缺席或格式錯誤時參考。
        let cfg = json!({"input_device": "Old", "microphone_ranking": ["auto", "USB"]});
        assert_eq!(from_config(cfg.as_object().unwrap()), s(&["auto", "USB"]));
        let broken = json!({"input_device": "Old", "microphone_ranking": ["USB", 3]});
        assert_eq!(
            from_config(broken.as_object().unwrap()),
            s(&["Old", "auto"])
        );
    }

    #[test]
    fn normalize_dedupes_trims_and_keeps_exactly_one_auto() {
        assert_eq!(
            normalize(s(&[" USB ", "USB", "", "auto", "auto"])),
            s(&["USB", "auto"])
        );
        assert_eq!(normalize(s(&["USB"])), s(&["USB", "auto"]));
        let many: Vec<String> = (0..60).map(|i| format!("Mic {i:02}")).collect();
        let capped = normalize(std::iter::once("auto".to_string()).chain(many));
        assert_eq!(capped.len(), MAX_ITEMS);
        assert_eq!(capped[0], "auto");
    }

    #[test]
    fn capping_keeps_auto_in_place_or_moves_it_to_the_end_when_cut_off() {
        let names = |range: std::ops::Range<usize>| range.map(|i| format!("Mic {i:02}"));
        let middle = normalize(
            names(0..10)
                .chain(std::iter::once("auto".to_string()))
                .chain(names(10..60)),
        );
        assert_eq!(middle.len(), MAX_ITEMS);
        assert_eq!(middle[10], "auto");
        assert_eq!(middle[9], "Mic 09");
        assert_eq!(middle[11], "Mic 10");
        assert_eq!(middle[MAX_ITEMS - 1], "Mic 38");
        let late = normalize(names(0..50).chain(std::iter::once("auto".to_string())));
        assert_eq!(late.len(), MAX_ITEMS);
        assert_eq!(late[MAX_ITEMS - 1], "auto");
        assert_eq!(late[MAX_ITEMS - 2], "Mic 38");
    }

    #[test]
    fn update_writes_new_key_and_keeps_legacy_key_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::TempDir::new("shuotype-mic-ranking");
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"input_device":"DJI Mic","future":1}"#).unwrap();
        let next = update(&path, |ranking| promote(ranking, "USB Mic")).unwrap();
        assert_eq!(next, s(&["USB Mic", "DJI Mic", "auto"]));
        let cfg = crate::settings::load_config(&path);
        assert_eq!(cfg[KEY], json!(["USB Mic", "DJI Mic", "auto"]));
        assert_eq!(cfg["input_device"], "DJI Mic");
        assert_eq!(cfg["future"], 1);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn promote_and_mark_seen() {
        assert_eq!(promote(s(&["A", "auto", "B"]), "B"), s(&["B", "A", "auto"]));
        assert_eq!(promote(s(&["A", "auto"]), "auto"), s(&["auto", "A"]));
        assert_eq!(promote(s(&["A", "auto"]), "New"), s(&["New", "A", "auto"]));
        assert_eq!(mark_seen(s(&["auto", "A"]), "B"), s(&["auto", "A", "B"]));
        assert_eq!(mark_seen(s(&["B", "auto"]), "B"), s(&["B", "auto"]));
    }

    #[test]
    fn ranked_device_wins_when_connected_otherwise_falls_through() {
        let devices = [
            dev("MacBook Air 麥克風", MicKind::BuiltIn),
            dev("DJI Mic", MicKind::Usb),
        ];
        let ranking = s(&["Rode", "auto"]);
        let r = resolve(&ranking, &devices, None, open());
        assert_eq!(r.item.as_deref(), Some("auto"));
        assert_eq!(r.device.as_deref(), Some("DJI Mic"));
        let ranking = s(&["MacBook Air 麥克風", "auto"]);
        assert_eq!(
            resolve(&ranking, &devices, None, open()).device.as_deref(),
            Some("MacBook Air 麥克風")
        );
        // 全部找不到 → 系統預設。
        assert_eq!(
            resolve(&s(&["Rode", "auto"]), &[], None, open()),
            Resolution::default()
        );
    }

    #[test]
    fn auto_prefers_wired_then_builtin_then_wireless_and_never_virtual() {
        let builtin = dev("MacBook 麥克風", MicKind::BuiltIn);
        let airpods = dev("AirPods", MicKind::Bluetooth);
        let iphone = dev("iPhone 麥克風", MicKind::ContinuityWireless);
        let usb = dev("USB Mic", MicKind::Usb);
        let teams = dev("Microsoft Teams Audio", MicKind::Virtual);
        let eshare = dev("EShareAudio", MicKind::Aggregate);
        let auto = s(&["auto"]);
        let all = [
            teams.clone(),
            airpods.clone(),
            builtin.clone(),
            usb.clone(),
            eshare.clone(),
        ];
        assert_eq!(
            resolve(&auto, &all, None, open()).device.as_deref(),
            Some("USB Mic")
        );
        let no_usb = [
            teams.clone(),
            airpods.clone(),
            builtin.clone(),
            iphone.clone(),
        ];
        assert_eq!(
            resolve(&auto, &no_usb, None, open()).device.as_deref(),
            Some("MacBook 麥克風")
        );
        // 螢幕闔上：跳過內建，改用藍牙／無線。
        let r = resolve(&auto, &no_usb, None, || true);
        assert_eq!(r.device.as_deref(), Some("AirPods"));
        assert_eq!(r.kind, Some(MicKind::Bluetooth));
        // 只有虛擬／聚合裝置 → 系統預設。
        assert_eq!(
            resolve(&auto, &[teams.clone(), eshare.clone()], None, open()).device,
            None
        );
        // 但使用者明確排進清單的虛擬裝置照用。
        assert_eq!(
            resolve(&s(&["Microsoft Teams Audio", "auto"]), &all, None, open())
                .device
                .as_deref(),
            Some("Microsoft Teams Audio")
        );
    }

    #[test]
    fn clamshell_is_only_checked_when_builtin_would_be_chosen() {
        let mut calls = 0;
        let devices = [
            dev("USB Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
        ];
        resolve(&s(&["auto"]), &devices, None, || {
            calls += 1;
            true
        });
        assert_eq!(calls, 0);
        let devices = [dev("MacBook 麥克風", MicKind::BuiltIn)];
        let r = resolve(&s(&["auto"]), &devices, None, || {
            calls += 1;
            true
        });
        assert_eq!(calls, 1);
        assert_eq!(
            r,
            Resolution::default(),
            "lid closed and nothing else: system default"
        );
    }

    #[test]
    fn same_tier_is_stable_and_remembers_last_used() {
        let devices = [dev("Zoom H1", MicKind::Usb), dev("Blue Yeti", MicKind::Usb)];
        let auto = s(&["auto"]);
        assert_eq!(
            resolve(&auto, &devices, None, open()).device.as_deref(),
            Some("Blue Yeti")
        );
        assert_eq!(
            resolve(&auto, &devices, Some("Zoom H1"), open())
                .device
                .as_deref(),
            Some("Zoom H1")
        );
        // 上次用的不在這一順位就不影響。
        assert_eq!(
            resolve(&auto, &devices, Some("AirPods"), open())
                .device
                .as_deref(),
            Some("Blue Yeti")
        );
    }

    #[test]
    fn duplicate_names_are_never_chosen() {
        let devices = [
            dev("Headset", MicKind::Bluetooth),
            dev("Headset", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
        ];
        assert_eq!(
            resolve(&s(&["Headset", "auto"]), &devices, None, open())
                .device
                .as_deref(),
            Some("MacBook 麥克風")
        );
        assert_eq!(discover(&s(&["auto"]), &devices, None).ask, None);
    }

    #[test]
    fn discovery_asks_only_for_unused_wired_external_mics() {
        let devices = [
            dev("MacBook 麥克風", MicKind::BuiltIn),
            dev("AirPods", MicKind::Bluetooth),
            dev("Teams Audio", MicKind::Virtual),
            dev("Rode", MicKind::Usb),
            dev("DJI Mic", MicKind::Usb),
            dev("Known", MicKind::Usb),
        ];
        let ranking = s(&["Known", "auto"]);
        let found = discover(&ranking, &devices, Some("Known"));
        assert_eq!(found.ask.as_deref(), Some("DJI Mic"));
        assert_eq!(found.seen, s(&["AirPods", "MacBook 麥克風"]));
        // 自動規則已經在用的新麥克風不問，直接記成已見過。
        let found = discover(&s(&["auto"]), &devices[3..4], Some("Rode"));
        assert_eq!(
            found,
            Discovery {
                seen: s(&["Rode"]),
                ask: None
            }
        );
        // 全部都見過了：什麼都不做。
        let ranking = s(&[
            "auto",
            "MacBook 麥克風",
            "AirPods",
            "Rode",
            "DJI Mic",
            "Known",
        ]);
        assert_eq!(discover(&ranking, &devices, None), Discovery::default());
    }

    #[test]
    fn bluetooth_reminder_is_daily_and_clock_rollback_safe() {
        assert!(bluetooth_reminder_due(100, None));
        assert!(!bluetooth_reminder_due(100 + 86_399, Some(100)));
        assert!(bluetooth_reminder_due(100 + 86_400, Some(100)));
        assert!(!bluetooth_reminder_due(50, Some(100)));
    }

    fn resolution_for(ranking: &[String], devices: &[MicDevice]) -> Resolution {
        resolve(ranking, devices, None, open())
    }

    #[test]
    fn silent_alternative_only_for_explicit_choice_with_a_real_alternative() {
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
            dev("Loopback", MicKind::Virtual),
        ];
        // 使用者把 DJI 排第一：建議改用自動規則排除 DJI 後的那支。
        let used = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        let alt = silent_alternative(&used, Some("DJI Mic"), &devices, &mut open());
        assert_eq!(alt.map(|d| d.name.as_str()), Some("MacBook 麥克風"));
        // 自動規則選中的不出卡。
        let used = resolution_for(&s(&["auto", "DJI Mic"]), &devices);
        assert_eq!(used.device.as_deref(), Some("DJI Mic"));
        assert!(silent_alternative(&used, Some("DJI Mic"), &devices, &mut open()).is_none());
        // 實際開到的不是指定的那支（或不知道開到哪支）：不出卡。
        let used = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        assert!(silent_alternative(&used, Some("MacBook 麥克風"), &devices, &mut open()).is_none());
        assert!(silent_alternative(&used, None, &devices, &mut open()).is_none());
        // 全部找不到、用系統預設：不出卡。
        assert!(silent_alternative(&Resolution::default(), None, &devices, &mut open()).is_none());
    }

    #[test]
    fn silent_alternative_skips_virtual_and_closed_lid() {
        // 只剩虛擬裝置：沒有替代，不出卡。
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("Loopback", MicKind::Virtual),
        ];
        let used = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        assert!(silent_alternative(&used, Some("DJI Mic"), &devices, &mut open()).is_none());
        // 螢幕闔上時不建議內建麥克風，改建議藍牙。
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
            dev("AirPods", MicKind::Bluetooth),
        ];
        let used = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        let alt = silent_alternative(&used, Some("DJI Mic"), &devices, &mut || true);
        assert_eq!(alt.map(|d| d.name.as_str()), Some("AirPods"));
        // 有另一支有線外接時優先建議它。
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
            dev("Rode", MicKind::Usb),
        ];
        let used = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        let alt = silent_alternative(&used, Some("DJI Mic"), &devices, &mut open());
        assert_eq!(alt.map(|d| d.name.as_str()), Some("Rode"));
    }

    #[test]
    fn override_applies_only_when_device_is_present() {
        let devices = vec![
            dev("DJI Mic", MicKind::Usb),
            dev("MacBook 麥克風", MicKind::BuiltIn),
        ];
        let normal = resolution_for(&s(&["DJI Mic", "auto"]), &devices);
        let (used, overridden) = with_override(normal.clone(), &devices, Some("MacBook 麥克風"));
        assert!(overridden);
        assert_eq!(used.device.as_deref(), Some("MacBook 麥克風"));
        assert_eq!(used.kind, Some(MicKind::BuiltIn));
        // 拔掉了：照排名選。
        let (used, overridden) = with_override(normal.clone(), &devices, Some("AirPods"));
        assert!(!overridden);
        assert_eq!(used, normal);
        assert_eq!(
            with_override(normal.clone(), &devices, None),
            (normal, false)
        );
    }
}
