//! Passive macOS observer. Only timestamps and dictation generations cross the channel.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::JoinHandle;

pub struct Monitor {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(core: Arc<crate::pipeline::Core>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        Self {
            stop,
            thread: Some(std::thread::spawn(move || run(core, worker_stop))),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            // 冷卻期間 worker 停在 park_timeout，叫醒它才不必等到下一次逾時。
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "macos")]
fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::SeqCst) || crate::SHUTTING_DOWN.load(Ordering::SeqCst)
}

/// 開關由 `set_typing_hint_enabled` 停止／重建這個 monitor，不必每秒讀設定。
/// 48 小時冷卻期間不建鍵盤 tap、不查 AX，只每秒醒來看停止旗標與時間；
/// 冷卻結束才進入計數階段，提醒過（冷卻重新開始）就回到等待。
#[cfg(target_os = "macos")]
fn run(core: Arc<crate::pipeline::Core>, stop: Arc<AtomicBool>) {
    use crate::{hotkey::unix_now, settings::Settings, typing_hint::cooldown_left};
    use std::time::Duration;
    while !stopped(&stop) {
        let cfg = Settings::load();
        if !cfg.typing_hint_enabled() {
            break;
        }
        let last_attempt = cfg.typing_hint_last_attempt();
        loop {
            let left = cooldown_left(unix_now(), last_attempt);
            if left == 0 || stopped(&stop) {
                break;
            }
            std::thread::park_timeout(Duration::from_secs(left.min(1)));
        }
        if stopped(&stop) || !count_until_attempt(&core, &stop) {
            break;
        }
    }
}

/// 計數階段：回傳 true 表示已嘗試提醒（冷卻寫入），false 表示 monitor 要結束。
#[cfg(target_os = "macos")]
fn count_until_attempt(core: &Arc<crate::pipeline::Core>, stop: &AtomicBool) -> bool {
    use crate::{
        context::{typing_focus, typing_focus_app},
        hotkey::unix_now,
        settings::{self, Settings},
        state_machine::State,
        typing_hint::{attempt, observe_key, Attempt, TypingHint},
        typing_hint_keys::hotkey_text,
    };
    use std::time::{Duration, Instant};
    let (tx, rx) = crossbeam_channel::bounded(128);
    let tap_stop = Arc::new(AtomicBool::new(false));
    let tap = {
        let tap_stop = tap_stop.clone();
        let weak = Arc::downgrade(core);
        std::thread::spawn(move || run_tap(weak, tx, tap_stop))
    };
    let epoch = Instant::now();
    let mut policy = TypingHint::default();
    let mut focus = crate::context::TypingFocus {
        pid: None,
        editable: false,
    };
    let mut next_focus = epoch;
    let mut previous_session = None;
    let attempted = loop {
        if stopped(stop) {
            break false;
        }
        if Instant::now() >= next_focus {
            next_focus = Instant::now() + Duration::from_secs(1);
            focus = typing_focus_app();
        }
        // Sample dictation state after waiting, so an arriving key cannot use stale idle state.
        let event = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(event) => Some(event),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break false,
        };
        let (idle, session) = {
            let sm = core.sm.lock().unwrap();
            (sm.state() == State::Idle, sm.session())
        };
        if previous_session != Some(session) {
            policy.clear();
            previous_session = Some(session);
        }
        policy.observe(
            epoch.elapsed().as_millis() as u64,
            false,
            focus.pid,
            focus.editable,
            idle,
        );
        let Some((at, event_session)) = event else {
            continue;
        };
        if event_session != session {
            continue;
        }
        // The periodic sample is only for idle cleanup. Each key is counted against
        // the fresh frontmost App; the AX focus (another App or secure field cannot
        // trigger) is checked once, when the count reaches the threshold.
        focus = typing_focus_app();
        if !observe_key(
            &mut policy,
            at.saturating_duration_since(epoch).as_millis() as u64,
            focus.pid,
            focus.editable,
            idle,
            || {
                let latest = typing_focus();
                (latest.pid, latest.editable)
            },
        ) {
            continue;
        }
        let cfg = Settings::load();
        if !cfg.typing_hint_enabled() || stopped(stop) {
            break false;
        }
        // Recheck before persisting the 48-hour cooldown, not just before display.
        // A pending card (copy／retry) owns the capsule and Swift drops the hint, so
        // attempting now would burn the cooldown without showing anything.
        let current = {
            let sm = core.sm.lock().unwrap();
            sm.state() == State::Idle && sm.session() == session
        } && core.card.lock().unwrap().is_none();
        if !current || stopped(stop) {
            policy.clear();
            continue;
        }
        let result = attempt(
            unix_now(),
            cfg.typing_hint_last_attempt(),
            |ts| {
                settings::update_config_key(
                    &settings::config_path(),
                    "typing_hint_last_attempt",
                    ts.into(),
                )
                .map_err(|_| "persistence".into())
            },
            || hotkey_text(Settings::load().typing_hint_hotkey()),
        );
        match result {
            Ok(Attempt::Cooldown) => tracing::info!("typing hint suppressed (cooldown)"),
            Ok(Attempt::NoHotkey) => tracing::info!("typing hint suppressed (no_hotkey)"),
            Ok(Attempt::Show(hotkey)) => {
                let sm = core.sm.lock().unwrap();
                let current = sm.state() == State::Idle && sm.session() == session;
                drop(sm);
                let latest_focus = typing_focus();
                if current
                    && latest_focus.editable
                    && latest_focus.pid == focus.pid
                    && !stopped(stop)
                {
                    core.overlay.hint(&format!("按下 {hotkey} 以隨時口述"));
                    tracing::info!("typing hint shown");
                }
            }
            // Fail closed on config write errors and keep counting; never log input or
            // settings contents.
            Err(_) => continue,
        }
        break true;
    };
    tap_stop.store(true, Ordering::SeqCst);
    let _ = tap.join();
    attempted
}

#[cfg(target_os = "macos")]
fn run_tap(
    core: std::sync::Weak<crate::pipeline::Core>,
    tx: crossbeam_channel::Sender<(std::time::Instant, u64)>,
    stop: Arc<AtomicBool>,
) {
    use core_foundation::runloop::{kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop};
    use core_graphics::event::{
        CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
        CGEventType, CallbackResult, EventField,
    };
    use std::time::{Duration, Instant};
    while !stopped(&stop) {
        // Reuse AX trust. Never prompt for an additional permission from the observer.
        if !macos_accessibility_client::accessibility::application_is_trusted() {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let reenable = Arc::new(AtomicBool::new(false));
        let disabled = reenable.clone();
        let callback_stop = stop.clone();
        let tx = tx.clone();
        let core = core.clone();
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
            vec![CGEventType::KeyDown],
            move |_, kind, event| {
                if matches!(
                    kind,
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
                ) {
                    disabled.store(true, Ordering::Relaxed);
                    return CallbackResult::Keep;
                }
                if !matches!(kind, CGEventType::KeyDown) || callback_stop.load(Ordering::Relaxed) {
                    return CallbackResult::Keep;
                }
                let flags = event.get_flags();
                let repeat =
                    event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
                let command = flags.contains(CGEventFlags::CGEventFlagCommand);
                let control = flags.contains(CGEventFlags::CGEventFlagControl);
                if repeat || command || control {
                    return CallbackResult::Keep;
                }
                let Some(core) = core.upgrade() else {
                    return CallbackResult::Keep;
                };
                let Ok(sm) = core.sm.try_lock() else {
                    return CallbackResult::Keep;
                };
                if sm.state() != crate::state_machine::State::Idle {
                    return CallbackResult::Keep;
                }
                let session = sm.session();
                drop(sm);
                let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
                // 重複鍵、⌘、⌃ 已在上面排除。
                let qualified = crate::typing_hint_keys::current_layout_name(code)
                    .is_some_and(|name| crate::typing_hint_keys::qualified_name(&name));
                if qualified {
                    let _ = tx.try_send((Instant::now(), session));
                }
                CallbackResult::Keep
            },
        );
        let Ok(tap) = tap else {
            tracing::info!("typing hint tap start unavailable");
            // Retry without a busy loop, while allowing fast shutdown.
            for _ in 0..20 {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            continue;
        };
        let Ok(source) = tap.mach_port().create_runloop_source(0) else {
            return;
        };
        let runloop = CFRunLoop::get_current();
        runloop.add_source(&source, unsafe { kCFRunLoopCommonModes });
        tap.enable();
        tracing::info!("typing hint tap started");
        while !stopped(&stop) {
            if reenable.swap(false, Ordering::Relaxed) {
                tap.enable();
            }
            CFRunLoop::run_in_mode(
                unsafe { kCFRunLoopDefaultMode },
                Duration::from_millis(50),
                false,
            );
        }
        runloop.remove_source(&source, unsafe { kCFRunLoopCommonModes });
        drop(source);
        drop(tap); // CGEventTap::drop invalidates its CFMachPort on this owning thread.
        tracing::info!("typing hint tap stopped");
    }
}

#[cfg(not(target_os = "macos"))]
fn run(_core: Arc<crate::pipeline::Core>, _stop: Arc<AtomicBool>) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker() -> (Monitor, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker_finished = finished.clone();
        let thread = std::thread::spawn(move || {
            while !worker_stop.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            worker_finished.store(true, Ordering::SeqCst);
        });
        (
            Monitor {
                stop,
                thread: Some(thread),
            },
            finished,
        )
    }

    #[test]
    fn stopping_monitor_joins_worker_and_is_idempotent() {
        let (mut monitor, finished) = worker();
        monitor.stop();
        assert!(finished.load(Ordering::SeqCst));
        assert!(monitor.thread.is_none());
        monitor.stop();
    }

    #[test]
    fn dropping_monitor_stops_and_joins_worker() {
        let (monitor, finished) = worker();
        drop(monitor);
        assert!(finished.load(Ordering::SeqCst));
    }
}
