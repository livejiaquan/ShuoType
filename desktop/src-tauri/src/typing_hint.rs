//! Count-only typing policy. No platform APIs, characters, or key codes.

use std::collections::VecDeque;

#[derive(Default)]
pub struct TypingHint {
    timestamps: VecDeque<u64>,
    pid: Option<i32>,
}

impl TypingHint {
    pub fn clear(&mut self) {
        self.timestamps.clear();
    }

    /// `now` is monotonic milliseconds, not wall time (cooldown uses Unix seconds).
    pub fn observe(
        &mut self,
        now: u64,
        qualified: bool,
        pid: Option<i32>,
        editable: bool,
        idle: bool,
    ) -> bool {
        if self.pid != pid || !idle {
            self.clear();
        }
        self.pid = pid;
        self.timestamps
            .retain(|ts| now.saturating_sub(*ts) < 60_000);
        if !idle || !editable || !qualified {
            return false;
        }
        self.timestamps.push_back(now);
        if self.timestamps.len() > 60 {
            self.clear();
            return true;
        }
        false
    }
}

/// 一個合格按鍵。只用前景 App（`pid`、`app_allowed`：不是 ShuoType 自己或敏感 App，
/// 由 NSWorkspace 判斷、不碰 AX）計數；數到門檻才呼叫 `verify_focus` 查一次 AX，
/// 確認焦點仍在同一 App 的可編輯欄位才回 true。打字時每個鍵都會進來，跨行程的
/// AX 查詢不能放在每個鍵上。
pub fn observe_key(
    policy: &mut TypingHint,
    now: u64,
    pid: Option<i32>,
    app_allowed: bool,
    idle: bool,
    verify_focus: impl FnOnce() -> (Option<i32>, bool),
) -> bool {
    if !policy.observe(now, true, pid, app_allowed, idle) {
        return false;
    }
    let (focus_pid, editable) = verify_focus();
    editable && focus_pid == pid
}

const COOLDOWN_SECS: u64 = 48 * 60 * 60;

/// 冷卻還剩幾秒（Unix 秒）；0 表示可以再提醒。與 `attempt` 的判斷一致：
/// 未來的時間戳記（時鐘被調回）也算冷卻中。
pub fn cooldown_left(now: u64, last_attempt: Option<u64>) -> u64 {
    last_attempt.map_or(0, |last| {
        last.saturating_add(COOLDOWN_SECS).saturating_sub(now)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Attempt {
    Cooldown,
    NoHotkey,
    Show(String),
}

/// Separate closures make the required persist-before-hotkey order explicit.
pub fn attempt(
    now: u64,
    last_attempt: Option<u64>,
    persist: impl FnOnce(u64) -> Result<(), String>,
    hotkey: impl FnOnce() -> String,
) -> Result<Attempt, String> {
    if cooldown_left(now, last_attempt) > 0 {
        return Ok(Attempt::Cooldown);
    }
    persist(now)?;
    let hotkey = hotkey();
    if hotkey.trim().is_empty() {
        Ok(Attempt::NoHotkey)
    } else {
        Ok(Attempt::Show(hotkey))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn fill(policy: &mut TypingHint, now: u64) -> bool {
        (0..61).fold(false, |_, _| policy.observe(now, true, Some(1), true, true))
    }

    #[test]
    fn sixty_does_not_trigger_sixty_one_triggers_and_clears() {
        let mut p = TypingHint::default();
        for _ in 0..60 {
            assert!(!p.observe(0, true, Some(1), true, true));
        }
        assert!(p.observe(0, true, Some(1), true, true));
        assert!(p.timestamps.is_empty());
        assert!(!p.observe(1, true, Some(1), true, true));
    }

    #[test]
    fn events_exactly_sixty_seconds_old_expire() {
        let mut p = TypingHint::default();
        for _ in 0..60 {
            p.observe(0, true, Some(1), true, true);
        }
        assert!(!p.observe(60_000, true, Some(1), true, true));
        assert_eq!(p.timestamps.len(), 1);
    }

    #[test]
    fn events_inside_window_remain() {
        let mut p = TypingHint::default();
        for _ in 0..60 {
            p.observe(0, true, Some(1), true, true);
        }
        assert!(p.observe(59_999, true, Some(1), true, true));
    }

    #[test]
    fn changing_app_clears_even_without_key() {
        let mut p = TypingHint::default();
        for _ in 0..60 {
            p.observe(0, true, Some(1), true, true);
        }
        p.observe(1, false, Some(2), true, true);
        assert!(!p.observe(2, true, Some(2), true, true));
        assert_eq!(p.timestamps.len(), 1);
    }

    #[test]
    fn non_idle_clears_and_does_not_count() {
        let mut p = TypingHint::default();
        for _ in 0..60 {
            p.observe(0, true, Some(1), true, true);
        }
        assert!(!p.observe(1, true, Some(1), true, false));
        assert!(p.timestamps.is_empty());
        assert!(!p.observe(2, true, Some(1), true, true));
    }

    #[test]
    fn ineligible_and_noneditable_do_not_count() {
        let mut p = TypingHint::default();
        for _ in 0..100 {
            assert!(!p.observe(0, false, Some(1), true, true));
            assert!(!p.observe(0, true, Some(1), false, true));
        }
        assert!(p.timestamps.is_empty());
    }

    #[test]
    fn cooldown_suppresses_but_trigger_still_clears() {
        let mut p = TypingHint::default();
        assert!(fill(&mut p, 0));
        assert_eq!(
            attempt(100, Some(99), |_| panic!("write"), || panic!("hotkey")),
            Ok(Attempt::Cooldown)
        );
        assert!(p.timestamps.is_empty());
        assert!(!p.observe(1, true, Some(1), true, true));
    }

    #[test]
    fn persists_before_hotkey_and_empty_hotkey_consumes_cooldown() {
        let saved = Cell::new(None);
        assert_eq!(
            attempt(
                200,
                None,
                |ts| {
                    saved.set(Some(ts));
                    Ok(())
                },
                || {
                    assert_eq!(saved.get(), Some(200));
                    "".into()
                }
            ),
            Ok(Attempt::NoHotkey)
        );
        assert_eq!(
            attempt(201, saved.get(), |_| panic!("write"), || panic!("hotkey")),
            Ok(Attempt::Cooldown)
        );
    }

    #[test]
    fn exactly_forty_eight_hours_allows_and_future_timestamp_suppresses() {
        assert_eq!(
            attempt(172_801, Some(1), |_| Ok(()), || "fn".into()),
            Ok(Attempt::Show("fn".into()))
        );
        assert_eq!(
            attempt(10, Some(20), |_| panic!("write"), || panic!("hotkey")),
            Ok(Attempt::Cooldown)
        );
    }

    #[test]
    fn cooldown_left_matches_attempt_including_future_timestamps() {
        let hours = 60 * 60;
        assert_eq!(cooldown_left(100, None), 0);
        assert_eq!(cooldown_left(1 + 48 * hours, Some(1)), 0);
        assert_eq!(cooldown_left(48 * hours, Some(1)), 1);
        assert_eq!(cooldown_left(10, Some(20)), 10 + 48 * hours);
        assert!(cooldown_left(0, Some(u64::MAX)) > 0);
        for (now, last) in [
            (100, Some(99)),
            (172_801, Some(1)),
            (10, Some(20)),
            (5, None),
        ] {
            let cooling = cooldown_left(now, last) > 0;
            let result = attempt(now, last, |_| Ok(()), || "fn".into());
            assert_eq!(cooling, result == Ok(Attempt::Cooldown), "{now} {last:?}");
        }
    }

    #[test]
    fn keys_are_counted_per_app_and_focus_is_verified_only_at_the_threshold() {
        let mut p = TypingHint::default();
        let verified = Cell::new(0);
        let verify = |result: (Option<i32>, bool)| {
            verified.set(verified.get() + 1);
            result
        };
        for _ in 0..60 {
            assert!(!observe_key(&mut p, 0, Some(1), true, true, || verify((
                Some(1),
                true
            ))));
        }
        assert_eq!(verified.get(), 0, "no focus query below the threshold");
        assert!(observe_key(&mut p, 0, Some(1), true, true, || verify((
            Some(1),
            true
        ))));
        assert_eq!(verified.get(), 1);

        // 門檻時焦點已不是可編輯欄位（或已換 App）：不觸發，重新計數。
        for _ in 0..60 {
            observe_key(&mut p, 1, Some(1), true, true, || verify((Some(1), true)));
        }
        assert!(!observe_key(&mut p, 1, Some(1), true, true, || verify((
            Some(1),
            false
        ))));
        assert!(p.timestamps.is_empty());
        for _ in 0..60 {
            observe_key(&mut p, 2, Some(1), true, true, || verify((Some(1), true)));
        }
        assert!(!observe_key(&mut p, 2, Some(1), true, true, || verify((
            Some(2),
            true
        ))));

        // ShuoType 自己、敏感 App 的按鍵不計，也不查焦點。
        let before = verified.get();
        for _ in 0..100 {
            assert!(!observe_key(&mut p, 3, Some(3), false, true, || verify((
                Some(3),
                true
            ))));
        }
        assert_eq!(verified.get(), before);
    }

    #[test]
    fn persistence_failure_never_reads_hotkey_or_shows() {
        assert_eq!(
            attempt(100, None, |_| Err("disk".into()), || panic!("hotkey")),
            Err("disk".into())
        );
    }
}
