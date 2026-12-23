//! 純邏輯狀態機：吃鍵盤事件、吐動作。不碰音訊/UI，方便測試。
//! 自 prototype/state_machine.py 逐行移植，語意不得偏離；
//! 測試與 prototype/tests/test_state_machine.py 逐案對應。

/// 快點（tap）與長按（hold）的分界秒數
pub const TAP_THRESHOLD_S: f64 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    /// 錄音中，熱鍵按住
    Hold,
    /// 錄音中，免持
    Handsfree,
    /// 轉錄/潤飾中
    Processing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmAction {
    None,
    StartRecording,
    EnterHandsfree,
    ShowProcessingWait,
    StopAndProcess,
    CancelRecording,
    CancelProcessing,
}

pub struct DictationStateMachine {
    state: State,
    down_ts: f64,
    session: u64,
}

impl Default for DictationStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl DictationStateMachine {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            down_ts: 0.0,
            session: 0,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn session(&self) -> u64 {
        self.session
    }

    pub fn hotkey_down(&mut self, ts: f64) -> SmAction {
        match self.state {
            State::Idle => {
                self.session += 1;
                self.state = State::Hold;
                self.down_ts = ts;
                SmAction::StartRecording
            }
            State::Handsfree => {
                self.state = State::Processing;
                SmAction::StopAndProcess
            }
            State::Processing => SmAction::ShowProcessingWait,
            State::Hold => SmAction::None,
        }
    }

    pub fn hotkey_up(&mut self, ts: f64) -> SmAction {
        if self.state != State::Hold {
            return SmAction::None;
        }
        if ts - self.down_ts < TAP_THRESHOLD_S {
            self.state = State::Handsfree;
            SmAction::EnterHandsfree
        } else {
            self.state = State::Processing;
            SmAction::StopAndProcess
        }
    }

    pub fn esc(&mut self) -> SmAction {
        match self.state {
            State::Hold | State::Handsfree => {
                self.state = State::Idle;
                SmAction::CancelRecording
            }
            State::Processing => {
                self.state = State::Idle;
                SmAction::CancelProcessing
            }
            State::Idle => SmAction::None,
        }
    }

    /// 按住純修飾鍵熱鍵（Fn、右 ⌘…）期間又按了別的鍵：使用者在打系統組合鍵
    /// （Fn+Delete、Fn+方向鍵），不是要聽寫，丟棄這次錄音。之後放開熱鍵落在 Idle，
    /// 不會進免持也不會送辨識。免持與處理中不受打字影響。
    /// （prototype 沒有這個轉移；預設鍵改成 Fn 之後才需要。）
    pub fn interrupt(&mut self) -> SmAction {
        if self.state == State::Hold {
            self.state = State::Idle;
            SmAction::CancelRecording
        } else {
            SmAction::None
        }
    }

    pub fn force_stop(&mut self) -> SmAction {
        match self.state {
            State::Hold | State::Handsfree => {
                self.state = State::Processing;
                SmAction::StopAndProcess
            }
            _ => SmAction::None,
        }
    }

    pub fn processing_finished(&mut self, session: u64) {
        if self.state == State::Processing && self.session == session {
            self.state = State::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make() -> DictationStateMachine {
        DictationStateMachine::new()
    }

    #[test]
    fn other_key_during_hold_discards_and_release_does_nothing() {
        // Fn+Delete 快按：以前放開時落在 tap 門檻內，會進免持一直錄。
        let mut sm = make();
        assert_eq!(sm.hotkey_down(1.0), SmAction::StartRecording);
        assert_eq!(sm.interrupt(), SmAction::CancelRecording);
        assert_eq!(sm.state(), State::Idle);
        assert_eq!(sm.hotkey_up(1.1), SmAction::None);
        assert_eq!(sm.state(), State::Idle);
        // Fn+方向鍵按久一點：放開時也不送辨識。
        assert_eq!(sm.hotkey_down(2.0), SmAction::StartRecording);
        assert_eq!(sm.interrupt(), SmAction::CancelRecording);
        assert_eq!(sm.hotkey_up(5.0), SmAction::None);
        // 之後正常按住說話不受影響，session 照常遞增。
        let before = sm.session();
        assert_eq!(sm.hotkey_down(6.0), SmAction::StartRecording);
        assert_eq!(sm.session(), before + 1);
        assert_eq!(sm.hotkey_up(7.0), SmAction::StopAndProcess);
    }

    #[test]
    fn typing_never_interrupts_idle_handsfree_or_processing() {
        let mut sm = make();
        assert_eq!(sm.interrupt(), SmAction::None);
        sm.hotkey_down(1.0);
        sm.hotkey_up(1.1);
        assert_eq!(sm.state(), State::Handsfree);
        assert_eq!(sm.interrupt(), SmAction::None);
        assert_eq!(sm.state(), State::Handsfree);
        sm.hotkey_down(3.0);
        assert_eq!(sm.state(), State::Processing);
        assert_eq!(sm.interrupt(), SmAction::None);
        assert_eq!(sm.state(), State::Processing);
    }

    #[test]
    fn processing_press_reports_busy_without_starting_a_session() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        sm.hotkey_up(11.0);
        let session = sm.session();
        assert_eq!(sm.hotkey_down(12.0), SmAction::ShowProcessingWait);
        assert_eq!(sm.state(), State::Processing);
        assert_eq!(sm.session(), session);
        assert_eq!(sm.hotkey_up(12.1), SmAction::None);
    }

    #[test]
    fn idle_keydown_starts_recording() {
        let mut sm = make();
        assert_eq!(sm.hotkey_down(10.0), SmAction::StartRecording);
        assert_eq!(sm.state(), State::Hold);
    }

    #[test]
    fn long_hold_release_stops_and_processes() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        assert_eq!(
            sm.hotkey_up(10.0 + TAP_THRESHOLD_S + 0.1),
            SmAction::StopAndProcess
        );
        assert_eq!(sm.state(), State::Processing);
    }

    #[test]
    fn quick_tap_enters_handsfree() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        assert_eq!(sm.hotkey_up(10.1), SmAction::EnterHandsfree);
        assert_eq!(sm.state(), State::Handsfree);
    }

    #[test]
    fn handsfree_second_press_stops() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        sm.hotkey_up(10.1);
        assert_eq!(sm.hotkey_down(15.0), SmAction::StopAndProcess);
        assert_eq!(sm.state(), State::Processing);
        // 第二次按鍵的 keyUp 不應該有作用
        assert_eq!(sm.hotkey_up(15.2), SmAction::None);
        assert_eq!(sm.state(), State::Processing);
    }

    #[test]
    fn esc_cancels_recording_hold_and_handsfree() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        assert_eq!(sm.esc(), SmAction::CancelRecording);
        assert_eq!(sm.state(), State::Idle);

        sm.hotkey_down(20.0);
        sm.hotkey_up(20.1);
        assert_eq!(sm.esc(), SmAction::CancelRecording);
        assert_eq!(sm.state(), State::Idle);
    }

    #[test]
    fn esc_during_processing_cancels_processing() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        sm.hotkey_up(11.0);
        assert_eq!(sm.esc(), SmAction::CancelProcessing);
        assert_eq!(sm.state(), State::Idle);
    }

    #[test]
    fn processing_finished_returns_to_idle() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        sm.hotkey_up(11.0);
        let session = sm.session();
        sm.processing_finished(session);
        assert_eq!(sm.state(), State::Idle);
    }

    #[test]
    fn processing_finished_ignores_stale_session_id() {
        let mut sm = make();
        sm.hotkey_down(10.0);
        let old_session = sm.session();
        sm.hotkey_up(11.0);
        assert_eq!(sm.esc(), SmAction::CancelProcessing);

        sm.hotkey_down(20.0);
        let current_session = sm.session();
        sm.hotkey_up(21.0);
        assert_eq!(sm.state(), State::Processing);
        sm.processing_finished(old_session);
        assert_eq!(sm.state(), State::Processing);
        sm.processing_finished(current_session);
        assert_eq!(sm.state(), State::Idle);
    }

    #[test]
    fn force_stop_moves_recording_to_processing_only() {
        let mut sm = make();
        assert_eq!(sm.force_stop(), SmAction::None);
        assert_eq!(sm.state(), State::Idle);

        sm.hotkey_down(10.0);
        assert_eq!(sm.force_stop(), SmAction::StopAndProcess);
        assert_eq!(sm.state(), State::Processing);

        let mut sm = make();
        sm.hotkey_down(20.0);
        sm.hotkey_up(20.1);
        assert_eq!(sm.force_stop(), SmAction::StopAndProcess);
        assert_eq!(sm.state(), State::Processing);
    }

    #[test]
    fn ignored_events() {
        let mut sm = make();
        assert_eq!(sm.hotkey_up(10.0), SmAction::None); // idle 收到 keyUp
        assert_eq!(sm.esc(), SmAction::None); // idle 收到 esc
        sm.hotkey_down(10.0);
        assert_eq!(sm.hotkey_down(10.2), SmAction::None); // HOLD 中重複 keyDown
    }
}
