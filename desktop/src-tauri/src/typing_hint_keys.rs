//! Transient key-name classification for the typing hint (no key names are stored).

pub fn qwerty_fallback(code: u16) -> Option<&'static str> {
    Some(match code {
        0 => "A",
        1 => "S",
        2 => "D",
        3 => "F",
        4 => "H",
        5 => "G",
        6 => "Z",
        7 => "X",
        8 => "C",
        9 => "V",
        11 => "B",
        12 => "Q",
        13 => "W",
        14 => "E",
        15 => "R",
        16 => "Y",
        17 => "T",
        18 => "1",
        19 => "2",
        20 => "3",
        21 => "4",
        22 => "6",
        23 => "5",
        24 => "=",
        25 => "9",
        26 => "7",
        27 => "-",
        28 => "8",
        29 => "0",
        30 => "]",
        31 => "O",
        32 => "U",
        33 => "[",
        34 => "I",
        35 => "P",
        37 => "L",
        38 => "J",
        39 => "'",
        40 => "K",
        41 => ";",
        42 => "\\",
        43 => ",",
        44 => "/",
        45 => "N",
        46 => "M",
        47 => ".",
        50 => "`",
        _ => return None,
    })
}

pub fn key_name(code: u16, translation: Option<&str>) -> Option<String> {
    if code == 49 {
        return Some("Space".into());
    }
    let fallback = qwerty_fallback(code)?;
    Some(
        translation
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_uppercase(),
    )
}

pub fn qualified_name(name: &str) -> bool {
    name == "Space"
        || (name.len() == 1
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"[]\\;',.-=/".contains(&c)))
}

/// Keep in sync with desktop/src/hotkeyText.ts.
pub fn hotkey_text(combo: &str) -> String {
    combo
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|part| match part.to_lowercase().as_str() {
            "opt" | "option" | "alt" => "⌥".into(),
            "optright" => "右⌥".into(),
            "optleft" => "左⌥".into(),
            "shift" => "⇧".into(),
            "cmd" | "command" => "⌘".into(),
            "cmdright" => "右⌘".into(),
            "cmdleft" => "左⌘".into(),
            "ctrl" | "control" => "⌃".into(),
            "fn" => "fn".into(),
            "space" => "␣".into(),
            _ => part.to_uppercase(),
        })
        .collect()
}

#[cfg(target_os = "macos")]
mod layout {
    use super::{key_name, qwerty_fallback};
    use core_foundation::{
        base::{CFRelease, CFTypeRef},
        data::{CFDataGetBytePtr, CFDataGetLength},
        string::CFStringRef,
    };
    use std::{ffi::c_void, sync::RwLock};

    // Static input-source metadata, never per-key text. u32 storage keeps UCKeyboardLayout aligned.
    pub(super) struct Snapshot {
        words: Vec<u32>,
        keyboard_type: u32,
    }
    static CURRENT: RwLock<Option<Snapshot>> = RwLock::new(None);
    static OBSERVER: u8 = 0;

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
        fn TISGetInputSourceProperty(source: CFTypeRef, property: CFStringRef) -> *const c_void;
        static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
        static kTISNotifySelectedKeyboardInputSourceChanged: CFStringRef;
        fn LMGetKbdType() -> u8;
        fn UCKeyTranslate(
            layout: *const c_void,
            code: u16,
            action: u16,
            modifiers: u32,
            keyboard_type: u32,
            options: u32,
            dead_key: *mut u32,
            max_len: usize,
            actual_len: *mut usize,
            output: *mut u16,
        ) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> *const c_void;
        fn CFNotificationCenterAddObserver(
            center: *const c_void,
            observer: *const c_void,
            callback: extern "C" fn(
                *const c_void,
                *mut c_void,
                CFStringRef,
                *const c_void,
                *const c_void,
            ),
            name: CFStringRef,
            object: *const c_void,
            behavior: isize,
        );
        fn CFNotificationCenterRemoveObserver(
            center: *const c_void,
            observer: *const c_void,
            name: CFStringRef,
            object: *const c_void,
        );
    }

    /// UI apps must call TIS/LMGetKbdType on main. The ignored CLI test has no UI loop.
    /// 取「目前使用的鍵盤配置」而不是目前輸入來源：注音、拼音等輸入法本身沒有
    /// kTISPropertyUnicodeKeyLayoutData，讀輸入來源會拿到 None，Dvorak 使用者貼上時
    /// 就退回 QWERTY 的 9。配置來源在輸入法啟用時是它底下的那個配置。
    pub(super) fn read_current() -> Option<Snapshot> {
        unsafe {
            let source = TISCopyCurrentKeyboardLayoutInputSource();
            if source.is_null() {
                return None;
            }
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            let snapshot = if data.is_null() {
                None
            } else {
                let length = CFDataGetLength(data.cast()).max(0) as usize;
                if length == 0 {
                    None
                } else {
                    let mut words = vec![0u32; length.div_ceil(4)];
                    std::ptr::copy_nonoverlapping(
                        CFDataGetBytePtr(data.cast()),
                        words.as_mut_ptr().cast(),
                        length,
                    );
                    Some(Snapshot {
                        words,
                        keyboard_type: LMGetKbdType() as u32,
                    })
                }
            };
            CFRelease(source);
            snapshot
        }
    }

    pub(super) fn translate(snapshot: Option<&Snapshot>, code: u16) -> Option<String> {
        if qwerty_fallback(code).is_none() {
            return key_name(code, None);
        }
        let translated = snapshot.and_then(|snapshot| uc_translate(snapshot, code, 0, 0));
        key_name(code, translated.as_deref())
    }

    /// 用鍵盤配置把鍵碼翻成字（keyDown）。`modifiers` 是 Carbon modifiers >> 8；
    /// 成功且得到 1–4 個 UTF-16 單位才回傳。
    fn uc_translate(
        snapshot: &Snapshot,
        code: u16,
        modifiers: u32,
        options: u32,
    ) -> Option<String> {
        unsafe {
            let mut output = [0u16; 4];
            let mut actual = 0usize;
            let mut dead = 0;
            let status = UCKeyTranslate(
                snapshot.words.as_ptr().cast(),
                code,
                0,
                modifiers,
                snapshot.keyboard_type,
                options,
                &mut dead,
                4,
                &mut actual,
                output.as_mut_ptr(),
            );
            (status == 0 && (1..=4).contains(&actual))
                .then(|| String::from_utf16_lossy(&output[..actual]))
        }
    }

    extern "C" fn source_changed(
        _: *const c_void,
        _: *mut c_void,
        _: CFStringRef,
        _: *const c_void,
        _: *const c_void,
    ) {
        // Distributed-center notifications are delivered on the main run loop.
        // Do not wait for workers here, and never dispatch synchronously back to main.
        if objc2::MainThreadMarker::new().is_some() {
            let snapshot = read_current();
            if let Ok(mut current) = CURRENT.write() {
                *current = snapshot;
            }
        }
    }

    pub struct Observer;
    impl Observer {
        /// Called only from Tauri setup, after the single-instance check.
        pub fn start(_main: objc2::MainThreadMarker) -> Self {
            unsafe {
                CFNotificationCenterAddObserver(
                    CFNotificationCenterGetDistributedCenter(),
                    (&OBSERVER as *const u8).cast(),
                    source_changed,
                    kTISNotifySelectedKeyboardInputSourceChanged,
                    std::ptr::null(),
                    4,
                );
            }
            let snapshot = read_current();
            *CURRENT.write().unwrap() = snapshot;
            Self
        }
    }
    impl Drop for Observer {
        fn drop(&mut self) {
            unsafe {
                CFNotificationCenterRemoveObserver(
                    CFNotificationCenterGetDistributedCenter(),
                    (&OBSERVER as *const u8).cast(),
                    kTISNotifySelectedKeyboardInputSourceChanged,
                    std::ptr::null(),
                );
            }
        }
    }

    /// 按住 ⌘ 時這個鍵碼打出的字（「Dvorak - QWERTY ⌘」這類配置按 ⌘ 時會換回 QWERTY）。
    fn command_char(snapshot: &Snapshot, code: u16) -> Option<String> {
        // UCKeyTranslate 的修飾鍵是 Carbon modifiers >> 8；cmdKey = 0x100。
        const CMD: u32 = 0x100 >> 8;
        const NO_DEAD_KEYS: u32 = 1; // kUCKeyTranslateNoDeadKeysMask
        uc_translate(snapshot, code, CMD, NO_DEAD_KEYS)
    }

    pub(super) fn cached_command_code(wanted: &str) -> Option<u16> {
        let snapshot = CURRENT.try_read().ok()?;
        let snapshot = snapshot.as_ref()?;
        super::find_command_code(wanted, |code| command_char(snapshot, code))
    }

    pub(super) fn cached_name(code: u16) -> Option<String> {
        // Never block a tap callback during an input-source update.
        let snapshot = CURRENT.try_read().ok()?;
        translate(snapshot.as_ref(), code)
    }
}

#[cfg(target_os = "macos")]
pub use layout::Observer as KeyboardLayoutObserver;
#[cfg(target_os = "macos")]
pub fn current_layout_name(code: u16) -> Option<String> {
    layout::cached_name(code)
}

/// 找出按住 ⌘ 時打出 `wanted` 的鍵碼；先試 QWERTY 位置（多數配置一次就中）。
/// 大小寫不分；找不到（例如讀不到鍵盤配置資料）回 None。
fn find_command_code(wanted: &str, command_char: impl Fn(u16) -> Option<String>) -> Option<u16> {
    let qwerty = (0u16..128)
        .find(|&code| qwerty_fallback(code).is_some_and(|name| name.eq_ignore_ascii_case(wanted)));
    qwerty
        .into_iter()
        .chain(0u16..128)
        .find(|&code| command_char(code).is_some_and(|text| text.eq_ignore_ascii_case(wanted)))
}

/// 合成 ⌘V 要用的鍵碼：依目前鍵盤配置找打出 "v" 的鍵；找不到才退回 QWERTY 的 9。
/// Dvorak 等配置下固定送 9 會變成 ⌘K 之類的別的快捷鍵。
pub fn paste_v_keycode() -> u16 {
    const QWERTY_V: u16 = 9;
    #[cfg(target_os = "macos")]
    {
        layout::cached_command_code("v").unwrap_or(QWERTY_V)
    }
    #[cfg(not(target_os = "macos"))]
    {
        QWERTY_V
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_key_follows_the_layout_and_prefers_the_qwerty_position() {
        // Dvorak：QWERTY 的 9 打出 k，"v" 在 QWERTY 的 47（. 鍵）。
        let dvorak = |code: u16| {
            Some(match code {
                9 => "k".to_string(),
                47 => "v".to_string(),
                _ => "x".to_string(),
            })
        };
        assert_eq!(find_command_code("v", dvorak), Some(47));
        // QWERTY 或「Dvorak - QWERTY ⌘」：9 就是 v，不必再找。
        let qwerty = |code: u16| (code == 9).then(|| "V".to_string());
        assert_eq!(find_command_code("v", qwerty), Some(9));
        // 沒有任何鍵打出 v（讀不到配置）：交給呼叫端退回 9。
        assert_eq!(find_command_code("v", |_| None), None);
    }

    #[test]
    fn qwerty_fallback_covers_exactly_forty_seven_layout_keys() {
        let expected = [
            (0, "A"),
            (1, "S"),
            (2, "D"),
            (3, "F"),
            (4, "H"),
            (5, "G"),
            (6, "Z"),
            (7, "X"),
            (8, "C"),
            (9, "V"),
            (11, "B"),
            (12, "Q"),
            (13, "W"),
            (14, "E"),
            (15, "R"),
            (16, "Y"),
            (17, "T"),
            (18, "1"),
            (19, "2"),
            (20, "3"),
            (21, "4"),
            (22, "6"),
            (23, "5"),
            (24, "="),
            (25, "9"),
            (26, "7"),
            (27, "-"),
            (28, "8"),
            (29, "0"),
            (30, "]"),
            (31, "O"),
            (32, "U"),
            (33, "["),
            (34, "I"),
            (35, "P"),
            (37, "L"),
            (38, "J"),
            (39, "'"),
            (40, "K"),
            (41, ";"),
            (42, "\\"),
            (43, ","),
            (44, "/"),
            (45, "N"),
            (46, "M"),
            (47, "."),
            (50, "`"),
        ];
        assert_eq!(expected.len(), 47);
        for (code, name) in expected {
            assert_eq!(qwerty_fallback(code), Some(name));
        }
        for code in [10, 36, 48, 49, 51, 53, 65, 82, 123] {
            assert_eq!(qwerty_fallback(code), None);
        }
    }

    #[test]
    fn layout_success_uppercases_and_never_falls_back_for_non_ascii() {
        assert_eq!(key_name(0, Some("a")), Some("A".into()));
        assert_eq!(key_name(0, Some("ㄅ")), Some("ㄅ".into()));
        assert!(!qualified_name(&key_name(0, Some("ㄅ")).unwrap()));
        assert!(!qualified_name(&key_name(0, Some("ab")).unwrap()));
    }

    #[test]
    fn missing_or_empty_translation_falls_back_and_space_is_fixed() {
        assert_eq!(key_name(11, None), Some("B".into()));
        assert_eq!(key_name(41, Some("")), Some(";".into()));
        assert_eq!(key_name(49, Some("ㄅ")), Some("Space".into()));
        assert_eq!(key_name(82, Some("0")), None);
    }

    #[test]
    fn eligible_names_are_single_printable_keys_or_space() {
        for c in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789[]\\;',.-=/".chars()
        {
            assert!(qualified_name(&c.to_string()));
        }
        assert!(qualified_name("Space"));
        for name in [
            "", "`", "Enter", "Delete", "Tab", "Numpad0", "ㄅ", " ", "AB", "é", "!",
        ] {
            assert!(!qualified_name(name), "{name}");
        }
    }

    #[test]
    fn shortcut_format_matches_frontend_symbols_aliases_and_whitespace() {
        for (combo, want) in [
            ("Opt+Shift+C", "⌥⇧C"),
            ("fn", "fn"),
            ("OptRight", "右⌥"),
            (" alt + control + Space ", "⌥⌃␣"),
            ("cmd+command+CmdRight+CmdLeft+OptLeft", "⌘⌘右⌘左⌘左⌥"),
            ("option+ctrl+F5", "⌥⌃F5"),
            (" + + ", ""),
        ] {
            assert_eq!(hotkey_text(combo), want);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "Read-only current input-source translation; run manually on macOS"]
fn current_layout_translation_read_only() {
    let snapshot = layout::read_current();
    // 鍵盤配置來源一定帶配置資料；切到注音、拼音等輸入法時跑這個測試也要拿得到，
    // 否則貼上會退回 QWERTY 的 9。
    assert!(snapshot.is_some());
    for code in [0, 11, 12, 18, 41, 49, 50] {
        assert!(layout::translate(snapshot.as_ref(), code).is_some());
    }
}
