//! 首次設定「試說一句」練習框的貼上例外。
//!
//! 平常聽寫結果不貼進 ShuoType 自己的視窗（前景是 ShuoType 時改走「複製最後的轉錄」卡片）。
//! 唯一例外：首次設定頁的練習框正有焦點。前端在練習框 focus 時設旗標、blur／離開
//! 步驟／卸載時清除，焦點期間定期刷新；旗標只在記憶體、不落盤，逾時自動失效，
//! 避免前端當掉或漏送 blur 時卡在允許狀態。
//!
//! 不用 AX 比對焦點元件：ShuoType 的 WKWebView accessibility 必須留在 WebKit 主執行緒，
//! 背景執行緒一律不碰自己的 AX tree（見 `context::should_skip_background_context`）。
//! 練習框焦點改由同一個行程裡的 WebView 回報，只接受主視窗。

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 前端每 20 秒刷新一次；超過 60 秒沒刷新就視為失效。
pub const PRACTICE_TARGET_TTL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct PracticeTarget {
    armed_at: Mutex<Option<Instant>>,
}

impl PracticeTarget {
    pub fn set(&self, active: bool, now: Instant) {
        *self.armed_at.lock().unwrap() = active.then_some(now);
    }

    /// 旗標是否仍有效；逾時就順手清掉。
    pub fn is_armed(&self, now: Instant) -> bool {
        let mut armed_at = self.armed_at.lock().unwrap();
        let fresh = armed_at.is_some_and(|at| armed_fresh(at, now));
        if !fresh {
            *armed_at = None;
        }
        fresh
    }

    /// 聽寫結果能不能貼進 ShuoType 自己：旗標有效且前景 App 確實是 ShuoType。
    pub fn allows(&self, current_app: Option<&str>, now: Instant) -> bool {
        practice_paste_allowed(self.is_armed(now), current_app)
    }
}

fn armed_fresh(armed_at: Instant, now: Instant) -> bool {
    now.checked_duration_since(armed_at)
        .is_some_and(|elapsed| elapsed <= PRACTICE_TARGET_TTL)
}

/// 只放行「前景就是 ShuoType」這一種情況；外部 App 本來就走一般 gate，
/// 沒有前景 App 或其他 App 一律不因練習旗標改變結果。
pub fn practice_paste_allowed(armed: bool, current_app: Option<&str>) -> bool {
    armed && current_app == Some(crate::context::SHUOTYPE_BUNDLE_ID)
}

/// 只接受主視窗設定旗標；復原視窗等其他 webview 不能打開例外。
pub fn accepts_window(label: &str) -> bool {
    label == "main"
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHUOTYPE: &str = "io.github.livejiaquan.shuotype";

    #[test]
    fn requires_flag_and_shuotype_in_front() {
        assert!(practice_paste_allowed(true, Some(SHUOTYPE)));
        assert!(!practice_paste_allowed(false, Some(SHUOTYPE)));
        assert!(!practice_paste_allowed(true, None));
        assert!(!practice_paste_allowed(true, Some("com.apple.TextEdit")));
        // 相似 bundle（helper、大小寫不同）不能沾光。
        assert!(!practice_paste_allowed(
            true,
            Some("io.github.livejiaquan.shuotype.helper")
        ));
        assert!(!practice_paste_allowed(
            true,
            Some("IO.GITHUB.LIVEJIAQUAN.SHUOTYPE")
        ));
    }

    #[test]
    fn flag_expires_without_refresh_and_refresh_extends_it() {
        let target = PracticeTarget::default();
        let start = Instant::now();
        assert!(!target.allows(Some(SHUOTYPE), start));
        target.set(true, start);
        assert!(target.allows(Some(SHUOTYPE), start + Duration::from_secs(30)));
        assert!(target.allows(Some(SHUOTYPE), start + PRACTICE_TARGET_TTL));
        assert!(!target.allows(
            Some(SHUOTYPE),
            start + PRACTICE_TARGET_TTL + Duration::from_millis(1)
        ));
        // 逾時後清掉，不會因時間倒退或之後再查而復活。
        assert!(!target.is_armed(start));

        let refreshed = start + Duration::from_secs(50);
        target.set(true, start);
        target.set(true, refreshed);
        assert!(target.allows(Some(SHUOTYPE), refreshed + Duration::from_secs(59)));
    }

    #[test]
    fn clearing_the_flag_closes_the_exception_immediately() {
        let target = PracticeTarget::default();
        let now = Instant::now();
        target.set(true, now);
        target.set(false, now);
        assert!(!target.allows(Some(SHUOTYPE), now));
    }

    #[test]
    fn a_flag_from_the_future_is_not_trusted() {
        let target = PracticeTarget::default();
        let now = Instant::now();
        target.set(true, now + Duration::from_secs(5));
        assert!(!target.is_armed(now));
    }

    #[test]
    fn only_the_main_window_may_arm_the_exception() {
        assert!(accepts_window("main"));
        assert!(!accepts_window("recovery"));
        assert!(!accepts_window(""));
    }
}
