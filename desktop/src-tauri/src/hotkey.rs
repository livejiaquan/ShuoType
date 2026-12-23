//! 全域熱鍵（SPEC D7：handy-keys，blocking 模式）。
//! 主聽寫鍵（新安裝預設 Fn）常駐註冊（吞掉不外漏，同 prototype CGEventTap 行為）；
//! Esc 只在非 IDLE 時動態註冊（錄音/處理中吞掉、閒置時放行——
//! 對應 prototype「state 不是 IDLE 才攔 Esc」的條件式攔截）。
//!
//! HotkeyManager 內含 mpsc::Receiver（!Sync），整個生命週期關在專屬執行緒，
//! 以 try_recv + 短輪詢同時處理鍵盤事件與 arm/disarm 命令。

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use handy_keys::{Hotkey, HotkeyId, HotkeyManager, HotkeyState, Key, Modifiers};
use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub enum HotkeyMsg {
    Down(f64),
    Up(f64),
    /// 按住純修飾鍵熱鍵期間又按了別的鍵（見 `HoldGuard`）
    Interrupt,
    Esc,
    PasteLast,
    RevertRaw,
    RewriteDown(f64),
    RewriteUp(f64),
    TranslateDown(f64),
    TranslateUp(f64),
}

#[derive(Debug, Clone)]
pub enum Ctl {
    ArmEsc,
    DisarmEsc,
    /// 換快捷鍵：註冊成功才卸舊鍵，回覆結果後才保存設定
    SetBindings(Bindings, Sender<std::result::Result<(), String>>),
}

/// 新安裝的預設主熱鍵（Fn 單鍵：一隻手指就能按住，也少和 App 快捷鍵衝突）；
/// config `hotkey` 鍵可覆寫（見 settings::hotkey_combo）
pub const DEFAULT_COMBO: &str = "Fn";
/// 2026-11 以前的預設。既有設定檔缺 `hotkey` 鍵時沿用它，舊使用者不被換鍵。
pub const LEGACY_DEFAULT_COMBO: &str = "Opt+Shift+C";

pub const PASTE_LAST_COMBO: &str = "Ctrl+Cmd+V";
pub const REVERT_RAW_COMBO: &str = "Ctrl+Cmd+Z";
pub const REWRITE_COMBO: &str = "Ctrl+Option+Space";
pub const TRANSLATE_COMBO: &str = "Ctrl+Option+T";
pub const ACTION_NAMES: [&str; 4] = ["貼上上一筆", "換回原文", "改寫選取文字", "翻譯"];
/// 與 ACTION_NAMES 同序的 config 鍵名；前端與 `set_action_hotkey` 都用它比對動作。
pub const ACTION_IDS: [&str; 4] = [
    "paste_last_hotkey",
    "revert_raw_hotkey",
    "rewrite_hotkey",
    "translate_hotkey",
];

/// 被停用的選用快捷鍵。`action` 供程式比對，`message` 只負責顯示
/// （仍含「動作名稱：原因」整句），前端不再從文字解析動作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DisabledAction {
    pub action: &'static str,
    pub message: String,
}

impl DisabledAction {
    fn new(index: usize, message: String) -> Self {
        Self {
            action: ACTION_IDS[index],
            message,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Bindings {
    pub main: Hotkey,
    pub paste_last: Option<Hotkey>,
    pub revert_raw: Option<Hotkey>,
    pub rewrite: Option<Hotkey>,
    pub translate: Option<Hotkey>,
}

impl Bindings {
    /// 讀取既有設定時逐一略過壞掉的選用鍵，主聽寫仍可啟動。
    pub fn parse_resilient(
        main: &str,
        paste_last: &str,
        revert_raw: &str,
        rewrite: &str,
        translate: &str,
    ) -> Result<(Self, Vec<DisabledAction>)> {
        let main: Hotkey = main.parse()?;
        let esc = Hotkey::new(Modifiers::empty(), Key::Escape)?;
        let paste = Hotkey::new(Modifiers::CMD, Key::V)?;
        anyhow::ensure!(
            ![esc, paste].iter().any(|key| overlaps(main, *key)),
            "聽寫快捷鍵衝突"
        );
        let mut accepted = vec![main];
        let mut disabled = Vec::new();
        let mut keys = [None; 4];
        for (index, combo) in [paste_last, revert_raw, rewrite, translate]
            .iter()
            .enumerate()
        {
            if combo.trim().is_empty() {
                continue;
            }
            match combo.parse::<Hotkey>() {
                Err(_) => disabled.push(DisabledAction::new(
                    index,
                    format!("{}：無法辨識快捷鍵，請在設定中更換", ACTION_NAMES[index]),
                )),
                Ok(key) => {
                    let reason = if index < 2 && key.key.is_none() {
                        Some("需包含一般按鍵")
                    } else if overlaps(key, esc)
                        || overlaps(key, paste)
                        || accepted.iter().any(|other| overlaps(key, *other))
                    {
                        Some("與其他快捷鍵衝突")
                    } else {
                        None
                    };
                    if let Some(reason) = reason {
                        disabled.push(DisabledAction::new(
                            index,
                            format!("{}：{reason}，請在設定中更換", ACTION_NAMES[index]),
                        ));
                    } else {
                        keys[index] = Some(key);
                        accepted.push(key);
                    }
                }
            }
        }
        Ok((
            Self {
                main,
                paste_last: keys[0],
                revert_raw: keys[1],
                rewrite: keys[2],
                translate: keys[3],
            },
            disabled,
        ))
    }

    fn slots(self) -> [Option<Hotkey>; 5] {
        [
            Some(self.main),
            self.paste_last,
            self.revert_raw,
            self.rewrite,
            self.translate,
        ]
    }
}

fn overlaps(a: Hotkey, b: Hotkey) -> bool {
    // modifier-only Fn fires as soon as Fn goes down; Fn+Shift cannot wait
    // for Shift without first starting the Fn dictation action.
    if (a.key.is_none() && a.modifiers == Modifiers::FN && b.modifiers.contains(Modifiers::FN))
        || (b.key.is_none() && b.modifiers == Modifiers::FN && a.modifiers.contains(Modifiers::FN))
    {
        return true;
    }
    let modifiers = a.modifiers | b.modifiers;
    (a.key == b.key || a.key.is_none() || b.key.is_none())
        && a.modifiers.matches(modifiers)
        && b.modifiers.matches(modifiers)
}

pub fn conflicts_with_main(main: &str, action: &str) -> bool {
    match (main.parse::<Hotkey>(), action.parse::<Hotkey>()) {
        (Ok(main), Ok(action)) => overlaps(main, action),
        _ => false,
    }
}

type RegisteredBindings = (Vec<(Hotkey, HotkeyId)>, Vec<DisabledAction>);

fn register_bindings(
    manager: &HotkeyManager,
    old: &[(Hotkey, HotkeyId)],
    bindings: Bindings,
    tolerant: bool,
) -> Result<RegisteredBindings> {
    let mut next = Vec::new();
    let mut added = Vec::new();
    let mut disabled = Vec::new();
    for (index, key) in bindings.slots().into_iter().enumerate() {
        let Some(key) = key else { continue };
        let id = if let Some((_, id)) = old.iter().find(|(k, _)| *k == key) {
            *id
        } else {
            match manager.register(key) {
                Ok(id) => {
                    added.push(id);
                    id
                }
                Err(error) => {
                    if tolerant && index > 0 {
                        disabled.push(DisabledAction::new(
                            index - 1,
                            format!(
                                "{}：無法註冊（{error}），請在設定中更換",
                                ACTION_NAMES[index - 1]
                            ),
                        ));
                        continue;
                    }
                    for id in added {
                        let _ = manager.unregister(id);
                    }
                    return Err(error.into());
                }
            }
        };
        next.push((key, id));
    }
    for (_, id) in old {
        if !next.iter().any(|(_, new)| new == id) {
            let _ = manager.unregister(*id);
        }
    }
    Ok((next, disabled))
}

/// 視窗伺服器啟動以來的 KeyDown 事件數。修飾鍵（含 Fn）走 FlagsChanged，不計入。
/// 只讀一個計數，不知道按了哪個鍵，也不需要額外的事件監聽。
fn key_down_count() -> u32 {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceCounterForEventType(state_id: i32, event_type: u32) -> u32;
    }
    const COMBINED_SESSION_STATE: i32 = 0;
    const KEY_DOWN: u32 = 10;
    // SAFETY: 純查詢，無指標參數；兩個常數是 CGEventSourceStateID／CGEventType 的公開值。
    unsafe { CGEventSourceCounterForEventType(COMBINED_SESSION_STATE, KEY_DOWN) }
}

/// 純修飾鍵的按住式熱鍵（Fn、右 ⌘…）同時也是系統組合鍵的前半：Fn+Delete、
/// Fn+方向鍵、Fn+F 鍵。按住期間只要出現任何 KeyDown，就回報一次中斷，讓這次錄音
/// 被丟棄，而不是進免持或把鍵盤聲送去辨識。含一般按鍵的組合（⌥⇧C）不需要：
/// 它自己的按鍵與自動重複就會讓計數增加，而且不是其他快捷鍵的前半。
#[derive(Debug, Default)]
struct HoldGuard {
    baseline: Option<u32>,
}

impl HoldGuard {
    fn pressed(&mut self, modifier_only: bool, count: u32) {
        self.baseline = modifier_only.then_some(count);
    }

    /// 正在按住純修飾鍵熱鍵、需要輪詢計數器。
    fn active(&self) -> bool {
        self.baseline.is_some()
    }

    /// 按住期間輪詢；回傳 true 只會有一次。
    fn interrupted(&mut self, count: u32) -> bool {
        match self.baseline {
            Some(baseline) if baseline != count => {
                self.baseline = None;
                true
            }
            _ => false,
        }
    }

    /// 放開時最後核對一次：別的鍵與放開落在同一輪輪詢時，中斷必須排在放開之前。
    fn released(&mut self, count: u32) -> bool {
        let hit = self.interrupted(count);
        self.baseline = None;
        hit
    }
}

/// 熱鍵執行緒沒有事件時的輪詢間隔。閒置時 15ms（按下熱鍵最多晚 15ms 開始處理）；
/// 按住熱鍵或 Esc 攔截中維持 5ms，放開、Esc 與 Fn 組合鍵中斷要即時。
fn poll_interval(key_held: bool, esc_armed: bool) -> Duration {
    if key_held || esc_armed {
        Duration::from_millis(5)
    } else {
        Duration::from_millis(15)
    }
}

/// 單調時鐘秒數（給狀態機的 tap 判定）
pub fn now_ts() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// 牆鐘 Unix 秒（冷卻、每日提醒、更新檢查的時間戳記）；時鐘早於 1970 時回 0。
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct HotkeyService {
    pub events: Receiver<HotkeyMsg>,
    pub esc_ctl: Sender<Ctl>,
    pub disabled_actions: Vec<DisabledAction>,
}

/// 錄音／處理中攔截 Esc 的修飾鍵組合。handy-keys 的 Fn 是精確比對：按住 fn 錄音時
/// 按 Esc 帶著 Fn 旗標，只註冊無修飾鍵的 Esc 會漏給前景 App（例如關掉對話框）。
fn esc_modifiers() -> [Modifiers; 2] {
    [Modifiers::empty(), Modifiers::FN]
}

/// 啟動熱鍵執行緒。Accessibility 未授權時 HotkeyManager::new_with_blocking 會失敗。
pub fn start(bindings: Bindings) -> Result<HotkeyService> {
    let (event_tx, event_rx) = unbounded::<HotkeyMsg>();
    let (ctl_tx, ctl_rx) = unbounded::<Ctl>();
    let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<Vec<DisabledAction>>>(1);

    std::thread::spawn(move || {
        let manager = match HotkeyManager::new_with_blocking() {
            Ok(m) => m,
            Err(e) => {
                let _ = ready_tx.send(Err(anyhow::anyhow!("hotkey manager: {e}")));
                return;
            }
        };
        let mut bindings = bindings;
        let mut registered =
            match register_bindings(&manager, &[], bindings, true).context("register hotkeys") {
                Ok((keys, disabled)) => {
                    let _ = ready_tx.send(Ok(disabled));
                    keys
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };

        let mut esc_ids: Vec<HotkeyId> = Vec::new();
        let mut hold_guard = HoldGuard::default();
        // 正在按住的聽寫／改寫／翻譯鍵（最多三個），決定輪詢間隔。
        let mut held: Vec<HotkeyId> = Vec::new();
        loop {
            // 控制命令：Esc 攔截開關／換主熱鍵
            while let Ok(cmd) = ctl_rx.try_recv() {
                match cmd {
                    Ctl::ArmEsc if esc_ids.is_empty() => {
                        for modifiers in esc_modifiers() {
                            match Hotkey::new(modifiers, Key::Escape)
                                .map_err(anyhow::Error::from)
                                .and_then(|hk| manager.register(hk).map_err(anyhow::Error::from))
                            {
                                Ok(id) => esc_ids.push(id),
                                Err(_e) => tracing::warn!("arm esc failed: [details omitted]"),
                            }
                        }
                    }
                    Ctl::DisarmEsc => {
                        for id in esc_ids.drain(..) {
                            let _ = manager.unregister(id);
                        }
                    }
                    Ctl::SetBindings(next, reply) => {
                        let result = register_bindings(&manager, &registered, next, false)
                            .map(|(keys, _)| {
                                registered = keys;
                                bindings = next;
                                held.retain(|id| registered.iter().any(|(_, r)| r == id));
                            })
                            .map_err(|e| format!("快捷鍵無法註冊：{e}"));
                        let _ = reply.send(result);
                    }
                    _ => {}
                }
            }

            // 鍵盤事件
            let mut got = false;
            while let Some(ev) = manager.try_recv() {
                got = true;
                let ts = now_ts();
                let key = registered
                    .iter()
                    .find(|(_, id)| *id == ev.id)
                    .map(|(key, _)| *key);
                let hold_key = key.filter(|key| {
                    *key == bindings.main
                        || Some(*key) == bindings.rewrite
                        || Some(*key) == bindings.translate
                });
                if let Some(hold_key) = hold_key {
                    match ev.state {
                        HotkeyState::Pressed => {
                            if !held.contains(&ev.id) {
                                held.push(ev.id);
                            }
                            hold_guard.pressed(hold_key.key.is_none(), key_down_count())
                        }
                        HotkeyState::Released => {
                            held.retain(|id| *id != ev.id);
                            if hold_guard.released(key_down_count())
                                && event_tx.send(HotkeyMsg::Interrupt).is_err()
                            {
                                return;
                            }
                        }
                    }
                }
                let msg = if key == Some(bindings.main) {
                    match ev.state {
                        HotkeyState::Pressed => Some(HotkeyMsg::Down(ts)),
                        HotkeyState::Released => Some(HotkeyMsg::Up(ts)),
                    }
                } else if key.is_some() && key == bindings.paste_last {
                    matches!(ev.state, HotkeyState::Pressed).then_some(HotkeyMsg::PasteLast)
                } else if key.is_some() && key == bindings.revert_raw {
                    matches!(ev.state, HotkeyState::Pressed).then_some(HotkeyMsg::RevertRaw)
                } else if key.is_some() && key == bindings.rewrite {
                    Some(match ev.state {
                        HotkeyState::Pressed => HotkeyMsg::RewriteDown(ts),
                        HotkeyState::Released => HotkeyMsg::RewriteUp(ts),
                    })
                } else if key.is_some() && key == bindings.translate {
                    Some(match ev.state {
                        HotkeyState::Pressed => HotkeyMsg::TranslateDown(ts),
                        HotkeyState::Released => HotkeyMsg::TranslateUp(ts),
                    })
                } else if esc_ids.contains(&ev.id) {
                    matches!(ev.state, HotkeyState::Pressed).then_some(HotkeyMsg::Esc)
                } else {
                    None
                };
                if let Some(m) = msg {
                    if event_tx.send(m).is_err() {
                        return; // pipeline 收攤，跟著退出
                    }
                }
            }
            // 計數器只在按住純修飾鍵熱鍵時才讀：閒置時不必每輪查視窗伺服器。
            if hold_guard.active()
                && hold_guard.interrupted(key_down_count())
                && event_tx.send(HotkeyMsg::Interrupt).is_err()
            {
                return;
            }
            if !got {
                std::thread::sleep(poll_interval(!held.is_empty(), !esc_ids.is_empty()));
            }
        }
    });

    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(disabled_actions)) => Ok(HotkeyService {
            events: event_rx,
            esc_ctl: ctl_tx,
            disabled_actions,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(anyhow::anyhow!("hotkey thread did not start")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_conflicts_and_disabled_bindings() {
        // 讀設定走 parse_resilient：衝突或無效的動作鍵被停用（或主鍵本身被拒）就不算全部接受。
        let rejected = |main, paste_last, revert_raw, rewrite, translate| {
            Bindings::parse_resilient(main, paste_last, revert_raw, rewrite, translate)
                .map_or(true, |(_, disabled)| !disabled.is_empty())
        };
        assert!(!rejected(
            DEFAULT_COMBO,
            PASTE_LAST_COMBO,
            REVERT_RAW_COMBO,
            REWRITE_COMBO,
            TRANSLATE_COMBO
        ));
        assert!(Bindings::parse_resilient(DEFAULT_COMBO, "", "", "", "")
            .unwrap()
            .0
            .paste_last
            .is_none());
        assert!(rejected("Ctrl+Cmd+V", "Cmd+Ctrl+V", "", "", ""));
        assert!(rejected(DEFAULT_COMBO, "Escape", "", "", ""));
        assert!(rejected(DEFAULT_COMBO, "bogus", "", "", ""));
        assert!(rejected(DEFAULT_COMBO, "Cmd+V", "", "", ""));
        assert!(rejected(DEFAULT_COMBO, "CmdRight", "", "", ""));
        assert!(rejected("CtrlLeft+CmdLeft+V", PASTE_LAST_COMBO, "", "", ""));
        assert!(rejected(
            DEFAULT_COMBO,
            "",
            "",
            REWRITE_COMBO,
            REWRITE_COMBO
        ));
        assert!(REWRITE_COMBO.parse::<Hotkey>().is_ok());
        assert!(TRANSLATE_COMBO.parse::<Hotkey>().is_ok());
    }

    #[test]
    fn hold_guard_reports_other_keys_once_and_only_for_modifier_only_hotkeys() {
        // Fn 按住、沒按別的鍵：不中斷。
        let mut guard = HoldGuard::default();
        guard.pressed(true, 100);
        assert!(!guard.interrupted(100));
        assert!(!guard.released(100));
        // Fn+Delete：按住期間計數增加，只回報一次；放開時不再重複。
        guard.pressed(true, 100);
        assert!(guard.interrupted(101));
        assert!(!guard.interrupted(102));
        assert!(!guard.released(103));
        // 別的鍵與放開落在同一輪輪詢：放開時補報。
        guard.pressed(true, 200);
        assert!(guard.released(201));
        assert!(!guard.interrupted(202));
        // 計數器繞回也算變動。
        guard.pressed(true, u32::MAX);
        assert!(guard.interrupted(0));
        // ⌥⇧C 這類含一般按鍵的組合不看計數。
        guard.pressed(false, 300);
        assert!(!guard.interrupted(350));
        assert!(!guard.released(400));
        // 沒有按住任何熱鍵時，平常打字不會產生中斷。
        assert!(!HoldGuard::default().interrupted(1));
    }

    #[test]
    fn idle_polls_slower_and_skips_the_key_counter() {
        // 閒置：不讀計數器、15ms 一輪；按住熱鍵或 Esc 攔截中維持 5ms。
        let mut guard = HoldGuard::default();
        assert!(!guard.active());
        assert_eq!(poll_interval(false, false), Duration::from_millis(15));
        assert_eq!(poll_interval(true, false), Duration::from_millis(5));
        assert_eq!(poll_interval(false, true), Duration::from_millis(5));
        guard.pressed(true, 10);
        assert!(guard.active());
        assert!(!guard.released(10));
        assert!(!guard.active());
        guard.pressed(false, 10);
        assert!(
            !guard.active(),
            "combos with a regular key do not need the counter"
        );
    }

    #[test]
    fn esc_is_caught_with_and_without_fn_held() {
        let event_with_fn = Modifiers::FN;
        assert!(esc_modifiers().iter().any(|m| m.matches(event_with_fn)));
        assert!(esc_modifiers()
            .iter()
            .any(|m| m.matches(Modifiers::empty())));
        // 其他修飾鍵（⌘Esc 等系統組合）不攔。
        assert!(!esc_modifiers()
            .iter()
            .any(|m| m.matches(Modifiers::CMD_LEFT)));
    }

    #[test]
    fn ui_presets_all_parse() {
        // 設定頁提供的每個 preset 都必須能解析（與 Settings.tsx 同步維護）
        for combo in ["Opt+Shift+C", "CmdRight", "OptRight", "Fn", "F5"] {
            assert!(combo.parse::<Hotkey>().is_ok(), "preset {combo} must parse");
        }
    }

    #[test]
    fn fn_main_keeps_valid_actions_when_legacy_job_five_actions_conflict() {
        let (bindings, disabled) =
            Bindings::parse_resilient("Fn", "Ctrl+Cmd+V", "Ctrl+Cmd+Z", "Fn+Space", "Fn+Shift")
                .unwrap();
        assert_eq!(bindings.main, "Fn".parse().unwrap());
        assert!(bindings.paste_last.is_some());
        assert!(bindings.revert_raw.is_some());
        assert!(bindings.rewrite.is_none());
        assert!(bindings.translate.is_none());
        assert_eq!(disabled.len(), 2);
        assert_eq!(disabled[0].action, "rewrite_hotkey");
        assert!(disabled[0].message.starts_with("改寫選取文字："));
        assert_eq!(disabled[1].action, "translate_hotkey");
        assert!(disabled[1].message.starts_with("翻譯："));
        assert!(
            Bindings::parse_resilient("Fn", "bogus", "Ctrl+Cmd+Z", "", "")
                .unwrap()
                .0
                .revert_raw
                .is_some()
        );
    }
}
