//! 換手執行器（失敗換手 §4）：決定一次聽寫依序試哪些雲端服務、每次等多久、
//! 何時重試、何時放棄改用本機。純邏輯：嘗試函式、時鐘與等待都由呼叫端注入。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};

use super::failure::{kind_slug, FailureKind, SttFailure};
use super::health::{Health, HealthStatus};
use super::provider::{AttemptBudget, ProviderId};

/// 一個可嘗試的雲端服務（已啟用、已就緒，依使用者順序）。
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: ProviderId,
    pub model: &'static str,
    pub budget: AttemptBudget,
}

/// 一次實際呼叫的紀錄（歷史 `stt_attempts` 與資料收據用；只有 metadata）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub id: ProviderId,
    pub model: &'static str,
    /// "ok" 或 `kind_slug`。
    pub outcome: &'static str,
    pub ms: u64,
    /// 音訊是否已送出。
    pub sent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainResult {
    Text {
        id: ProviderId,
        model: &'static str,
        text: String,
    },
    FallBackToLocal,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ChainOutcome {
    pub result: ChainResult,
    pub attempts: Vec<Attempt>,
    /// 貼上後在膠囊顯示的換手提示。
    pub notice: Option<String>,
}

/// 忙碌／暫時故障重試前的最短等待；服務回報要等更久時以服務為準。
const RETRY_WAIT: Duration = Duration::from_millis(1500);
/// 服務要求的等待上限（防異常的超大 Retry-After）；實際仍受本次總時間限制。
const MAX_RETRY_WAIT: Duration = Duration::from_secs(86_400);
/// 服務回應成功但沒有文字的嘗試紀錄。
pub const EMPTY_OUTCOME: &str = "empty";
/// 雲端都失敗、改用本機時的提示。
const FALLBACK_NOTICE: &str = "雲端暫時無法使用，已改用本機";

/// 依序嘗試雲端服務。總上限＝第一個可用（未暫停）服務的 `hard_cap`；每次上限＝最後一家
/// 可用的服務用 `hard_cap`、否則 `for_audio` 並保留下一家的 `base`（至少給這一家自己的
/// `base`），再與總上限剩餘取小；剩餘不足 `base` 就改用本機。
/// RateLimited／已送出的 Transient 先等 1.5 秒重試同一家一次（剩餘時間足夠才重試）；
/// 連線失敗（未送出）不重試，連線逾時（Unreachable）更直接放棄其餘雲端、改用本機。
/// 健康狀態只記每家「最後一次」失敗。
///
/// `try_paused`（`CloudPlan::try_paused`）為真時暫停中的服務也照順序嘗試：本機未就緒、
/// 候選又有暫停時沒有別路可走（部分暫停時 `plan` 已把暫停中的排到最後），暫停只為省時間，
/// 不該讓這次聽寫直接失敗。失敗照樣記入健康狀態。
#[allow(clippy::too_many_arguments)]
pub fn run(
    candidates: &[Candidate],
    try_paused: bool,
    audio_secs: f32,
    cancel: &AtomicBool,
    health: &Health,
    clock: &dyn Fn() -> DateTime<Utc>,
    sleep: &dyn Fn(Duration, &AtomicBool) -> bool,
    attempt: &mut dyn FnMut(&Candidate, Duration) -> Result<String, SttFailure>,
) -> ChainOutcome {
    let mut attempts = Vec::new();
    // 第一個回空文字的服務：其他家都沒結果時，以它的空結果收尾。
    let mut first_empty: Option<(ProviderId, &'static str)> = None;
    // 第一個（重試後仍）失敗的服務與分類，決定提示文案。
    let mut first_failure: Option<(usize, FailureKind)> = None;
    let finish = |result, attempts, notice| ChainOutcome {
        result,
        attempts,
        notice,
    };
    let usable = |c: &Candidate, now| try_paused || health.available(c.id, c.model, now);
    let start = clock();
    let Some(first) = candidates.iter().find(|c| usable(c, start)) else {
        return finish(ChainResult::FallBackToLocal, attempts, None);
    };
    let total = first.budget.hard_cap;
    let remaining = |now: DateTime<Utc>| {
        let elapsed = (now - start).to_std().unwrap_or(Duration::ZERO);
        total.saturating_sub(elapsed)
    };

    'providers: for (i, c) in candidates.iter().enumerate() {
        if !usable(c, clock()) {
            continue;
        }
        let mut retried = false;
        // 等待重試中的失敗：重試前時間就用完，也要照樣記進健康狀態與提示。
        let mut pending: Option<SttFailure> = None;
        loop {
            if cancel.load(Ordering::SeqCst) {
                // 等重試時取消：服務剛回報的失敗仍要記下（例如限流），下一次聽寫才會避開。
                if let Some(f) = pending.take() {
                    health.record_failure(c.id, c.model, &f, clock());
                }
                return finish(ChainResult::Cancelled, attempts, None);
            }
            let now = clock();
            let left = remaining(now);
            if left < c.budget.base {
                if let Some(f) = pending.take() {
                    health.record_failure(c.id, c.model, &f, now);
                    first_failure.get_or_insert((i, f.kind));
                }
                break 'providers;
            }
            let limit = match candidates[i + 1..].iter().find(|n| usable(n, now)) {
                // 最後一家可用的雲端：用自己的長上限。
                None => c.budget.hard_cap.min(left),
                // 後面還有別家：留下下一家最低一次嘗試（base）的時間，長錄音逾時後才不會
                // 輪不到下一家；剩餘不夠同時保留時，先照使用者的順序，這一家至少拿到自己的 base。
                Some(next) => c
                    .budget
                    .for_audio(audio_secs)
                    .min(left.saturating_sub(next.budget.base))
                    .max(c.budget.base)
                    .min(left),
            };
            let result = attempt(c, limit);
            let end = clock();
            let ms = u64::try_from((end - now).num_milliseconds()).unwrap_or(0);
            let f = match result {
                Ok(text) => {
                    let empty = text.trim().is_empty();
                    attempts.push(Attempt {
                        id: c.id,
                        model: c.model,
                        outcome: if empty { EMPTY_OUTCOME } else { "ok" },
                        ms,
                        sent: true,
                    });
                    health.record_success(c.id, c.model);
                    // 服務正常回應但沒有文字（例如 Deepgram 收到它不支援的語言）：服務本身沒壞，
                    // 不暫停；換下一家試。全部都沒有文字時才回空結果，不改走本機。
                    if empty {
                        first_empty.get_or_insert((c.id, c.model));
                        break;
                    }
                    let notice = (i != 0)
                        .then(|| switch_notice(candidates, first_failure, c, health, end))
                        .flatten();
                    let result = ChainResult::Text {
                        id: c.id,
                        model: c.model,
                        text,
                    };
                    return finish(result, attempts, notice);
                }
                Err(f) => f,
            };
            attempts.push(Attempt {
                id: c.id,
                model: c.model,
                outcome: kind_slug(f.kind),
                ms,
                sent: f.sent,
            });
            tracing::info!(
                target: "stt_failover",
                provider = c.id.as_str(),
                model = c.model,
                status = f.http_status,
                code = f.code.as_deref(),
                kind = kind_slug(f.kind),
            );
            // 重試沒拿到服務的新回應（途中取消、連不上、根本沒送出）：前一次的忙碌仍是最新
            // 資訊，照樣記下，下一次聽寫才會避開。重試已被服務收下時以最後一次為準。
            if f.kind == FailureKind::Cancelled || f.kind == FailureKind::Unreachable || !f.sent {
                if let Some(p) = pending.take() {
                    health.record_failure(c.id, c.model, &p, end);
                }
            }
            if f.kind == FailureKind::Cancelled {
                return finish(ChainResult::Cancelled, attempts, None);
            }
            // 連線逾時：網路多半整個不通，其餘雲端也只會白等，直接改用本機。
            if f.kind == FailureKind::Unreachable {
                first_failure.get_or_insert((i, f.kind));
                break 'providers;
            }
            // 未送出的暫時故障（連線被拒等）不重試同一家；忙碌與已送出的故障才重試。
            let retryable =
                f.kind == FailureKind::RateLimited || (f.kind == FailureKind::Transient && f.sent);
            // 服務要求等更久（Retry-After／retryDelay）：後面還有別家可換就不等，直接換；
            // 只剩這一家時才照它的時間等，等不起也放棄。暫停中的服務（本機未就緒時排在最後
            // 當退路）不算「別家」：它多半也會失敗，不該為了它放棄等這一家。
            let others_left = candidates[i + 1..]
                .iter()
                .any(|n| health.available(n.id, n.model, end));
            let wait = match f.retry_after {
                Some(d) if d > RETRY_WAIT && others_left => None,
                Some(d) => Some(d.clamp(RETRY_WAIT, MAX_RETRY_WAIT)),
                None => Some(RETRY_WAIT),
            };
            if let Some(wait) = wait.filter(|w| {
                retryable && !retried && remaining(end) >= w.saturating_add(c.budget.base)
            }) {
                retried = true;
                if !sleep(wait, cancel) {
                    health.record_failure(c.id, c.model, &f, clock());
                    return finish(ChainResult::Cancelled, attempts, None);
                }
                pending = Some(f);
                continue;
            }
            health.record_failure(c.id, c.model, &f, end);
            first_failure.get_or_insert((i, f.kind));
            break;
        }
    }

    // 最後一家失敗後才按取消：不可再跑本機辨識。
    if cancel.load(Ordering::SeqCst) {
        return finish(ChainResult::Cancelled, attempts, None);
    }
    // 全部都回空才以空結果收尾；空結果混著失敗（例如 A 空、B 金鑰無效）時照常改用本機，
    // 失敗的原因也照樣提示。
    if let Some((id, model)) = first_empty.filter(|_| first_failure.is_none()) {
        let result = ChainResult::Text {
            id,
            model,
            text: String::new(),
        };
        return finish(result, attempts, None);
    }
    // 雲端都失敗、都在暫停或時間用完：改用本機；這次真的有失敗才提示。
    let notice = first_failure.map(|(i, _)| {
        let a = &candidates[i];
        // 消耗這段暫停的提示，避免之後換手時重複提示同一件事。
        health.take_notice(a.id, a.model, clock());
        FALLBACK_NOTICE.to_string()
    });
    finish(ChainResult::FallBackToLocal, attempts, notice)
}

/// 換到後面服務時的提示：會暫停的分類同一段暫停只提示一次；
/// 不暫停的分類（逾時、暫時故障、拒絕）每次換手都是獨立事件，照常提示。
fn switch_notice(
    candidates: &[Candidate],
    first_failure: Option<(usize, FailureKind)>,
    winner: &Candidate,
    health: &Health,
    now: DateTime<Utc>,
) -> Option<String> {
    let (i, kind) = first_failure?;
    let a = &candidates[i];
    let pauses = matches!(
        kind,
        FailureKind::QuotaExhausted
            | FailureKind::RateLimited
            | FailureKind::Auth
            | FailureKind::Permission
    );
    if !health.take_notice(a.id, a.model, now) && pauses {
        return None;
    }
    let what = failure_label(kind);
    Some(format!(
        "{} {what}，已改用 {}",
        a.id.info().display_name,
        winner.id.info().display_name
    ))
}

/// 失敗原因的短標籤（換手提示與處理中膠囊共用）。
pub fn failure_label(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::QuotaExhausted => "額度用完",
        FailureKind::Auth => "金鑰無效",
        FailureKind::Permission => "權限不足",
        FailureKind::Timeout => "回應太慢",
        FailureKind::Rejected => "無法處理這段錄音",
        FailureKind::Unreachable => "無法連線",
        FailureKind::RateLimited | FailureKind::Transient | FailureKind::Cancelled => "暫時忙碌",
    }
}

/// 服務暫停中、這次聽寫因此改走本機又失敗時顯示的原因；沒有暫停回 None。
pub fn pause_message(c: &Candidate, health: &Health, now: DateTime<Utc>) -> Option<String> {
    let what = match health.status(c.id, c.model, now)? {
        HealthStatus::QuotaExhausted { .. } => "額度用完，請稍後再試。",
        HealthStatus::Busy => "暫時忙碌，請稍後再試。",
        HealthStatus::NeedsAttention(FailureKind::Permission) => "權限不足，請到服務網站調整。",
        HealthStatus::NeedsAttention(_) => "金鑰無效，請更換後再試。",
    };
    Some(format!("{} {what}", c.id.info().display_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::provider::{ELEVENLABS_BUDGET, GEMINI_BUDGET};
    use chrono::TimeZone;
    use std::cell::{Cell, RefCell};

    const EL: Candidate = Candidate {
        id: ProviderId::ElevenLabs,
        model: "scribe_v2",
        budget: ELEVENLABS_BUDGET,
    };
    const GM: Candidate = Candidate {
        id: ProviderId::Gemini,
        model: "gemini-3.5-flash-lite",
        budget: GEMINI_BUDGET,
    };
    const SECS: f32 = 4.0;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 16, 10, 0, 0).unwrap()
    }

    fn fail(kind: FailureKind, sent: bool) -> SttFailure {
        crate::stt::http::failure(kind, "", sent)
    }

    #[test]
    fn empty_text_moves_to_next_provider_without_pausing() {
        let sim = Sim::new();
        let health = Health::new();
        let out = sim.run(
            &[EL, GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Ok("  ")), (1, Ok("你好"))],
        );
        assert_eq!(
            out.result,
            ChainResult::Text {
                id: ProviderId::Gemini,
                model: GM.model,
                text: "你好".into()
            }
        );
        assert_eq!(out.attempts[0].outcome, EMPTY_OUTCOME);
        assert!(health.available(EL.id, EL.model, sim.now.get()));
        assert!(sim.sleeps.borrow().is_empty());
    }

    #[test]
    fn all_empty_returns_empty_text_not_local() {
        let sim = Sim::new();
        let health = Health::new();
        let out = sim.run(
            &[EL, GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Ok("")), (1, Ok(""))],
        );
        assert_eq!(
            out.result,
            ChainResult::Text {
                id: ProviderId::ElevenLabs,
                model: EL.model,
                text: String::new()
            }
        );
        assert!(out.notice.is_none());
    }

    #[test]
    fn empty_mixed_with_failure_falls_back_to_local() {
        let sim = Sim::new();
        let health = Health::new();
        let out = sim.run(
            &[EL, GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Ok("")), (1, Err(fail(FailureKind::Auth, true)))],
        );
        assert_eq!(out.result, ChainResult::FallBackToLocal);
        assert!(out.notice.is_some());
    }

    #[test]
    fn retry_waits_for_provider_retry_after() {
        let sim = Sim::new();
        let health = Health::new();
        let mut busy = fail(FailureKind::RateLimited, true);
        busy.retry_after = Some(Duration::from_secs(3));
        let out = sim.run(
            &[GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Err(busy)), (1, Ok("好"))],
        );
        assert!(matches!(out.result, ChainResult::Text { .. }));
        assert_eq!(*sim.sleeps.borrow(), vec![Duration::from_secs(3)]);
    }

    #[test]
    fn long_retry_after_switches_when_another_provider_is_available() {
        let sim = Sim::new();
        let health = Health::new();
        let mut busy = fail(FailureKind::RateLimited, true);
        busy.retry_after = Some(Duration::from_secs(27));
        let out = sim.run(
            &[GM, EL],
            &health,
            &AtomicBool::new(false),
            vec![(1, Err(busy)), (1, Ok("好"))],
        );
        assert!(sim.sleeps.borrow().is_empty());
        assert!(matches!(
            out.result,
            ChainResult::Text {
                id: ProviderId::ElevenLabs,
                ..
            }
        ));
    }

    #[test]
    fn huge_retry_after_does_not_overflow() {
        let sim = Sim::new();
        let health = Health::new();
        let mut busy = fail(FailureKind::RateLimited, true);
        busy.retry_after = Some(Duration::MAX);
        let out = sim.run(
            &[GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Err(busy))],
        );
        assert_eq!(out.result, ChainResult::FallBackToLocal);
        assert!(sim.sleeps.borrow().is_empty());
    }

    #[test]
    fn retry_after_longer_than_budget_switches_instead_of_waiting() {
        let sim = Sim::new();
        let health = Health::new();
        let mut busy = fail(FailureKind::RateLimited, true);
        busy.retry_after = Some(Duration::from_secs(600));
        let out = sim.run(
            &[EL, GM],
            &health,
            &AtomicBool::new(false),
            vec![(1, Err(busy)), (1, Ok("好"))],
        );
        assert!(sim.sleeps.borrow().is_empty());
        assert_eq!(
            sim.called(),
            vec![ProviderId::ElevenLabs, ProviderId::Gemini]
        );
        assert!(matches!(
            out.result,
            ChainResult::Text {
                id: ProviderId::Gemini,
                ..
            }
        ));
    }

    /// 一步腳本：耗時幾秒、回什麼。
    type Step = (u64, Result<&'static str, SttFailure>);

    struct Sim {
        now: Cell<DateTime<Utc>>,
        sleeps: RefCell<Vec<Duration>>,
        /// 每次呼叫收到的（服務，上限）。
        calls: RefCell<Vec<(ProviderId, Duration)>>,
        /// 等待時模擬使用者取消。
        cancel_on_sleep: bool,
    }

    impl Sim {
        fn new() -> Self {
            Self {
                now: Cell::new(t0()),
                sleeps: RefCell::new(Vec::new()),
                calls: RefCell::new(Vec::new()),
                cancel_on_sleep: false,
            }
        }

        fn elapsed(&self) -> Duration {
            (self.now.get() - t0()).to_std().unwrap()
        }

        fn run(
            &self,
            cands: &[Candidate],
            health: &Health,
            cancel: &AtomicBool,
            steps: Vec<Step>,
        ) -> ChainOutcome {
            self.run_secs(cands, SECS, health, cancel, steps)
        }

        /// 同 `run`，可指定錄音長度。
        fn run_secs(
            &self,
            cands: &[Candidate],
            audio_secs: f32,
            health: &Health,
            cancel: &AtomicBool,
            steps: Vec<Step>,
        ) -> ChainOutcome {
            let mut steps = steps.into_iter();
            let clock = || self.now.get();
            let sleep = |d: Duration, c: &AtomicBool| {
                self.sleeps.borrow_mut().push(d);
                self.now
                    .set(self.now.get() + chrono::Duration::from_std(d).unwrap());
                if self.cancel_on_sleep {
                    c.store(true, Ordering::SeqCst);
                    return false;
                }
                true
            };
            let mut attempt = |c: &Candidate, limit: Duration| {
                self.calls.borrow_mut().push((c.id, limit));
                let (secs, r) = steps.next().expect("腳本外的多餘呼叫");
                self.now
                    .set(self.now.get() + chrono::Duration::seconds(secs as i64));
                r.map(str::to_string)
            };
            run(
                cands,
                false,
                audio_secs,
                cancel,
                health,
                &clock,
                &sleep,
                &mut attempt,
            )
        }

        fn called(&self) -> Vec<ProviderId> {
            self.calls.borrow().iter().map(|(id, _)| *id).collect()
        }
    }

    fn outcomes(o: &ChainOutcome) -> Vec<(ProviderId, &'static str, bool)> {
        o.attempts
            .iter()
            .map(|a| (a.id, a.outcome, a.sent))
            .collect()
    }

    fn text(id: ProviderId, model: &'static str, s: &str) -> ChainResult {
        ChainResult::Text {
            id,
            model,
            text: s.into(),
        }
    }

    #[test]
    fn first_success_stops() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(&[EL, GM], &h, &c, vec![(2, Ok("你好"))]);
        assert_eq!(o.result, text(EL.id, EL.model, "你好"));
        assert_eq!(outcomes(&o), vec![(EL.id, "ok", true)]);
        assert_eq!(o.attempts[0].ms, 2000);
        assert_eq!(sim.called(), vec![EL.id]);
        // 後面還有別家：上限＝10 + 0.75 × 4 秒
        assert_eq!(sim.calls.borrow()[0].1, Duration::from_secs(13));
        assert_eq!(o.notice, None);
    }

    #[test]
    fn quota_then_next_succeeds_with_notice() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![
                (1, Err(fail(FailureKind::QuotaExhausted, true))),
                (1, Ok("嗨")),
            ],
        );
        assert_eq!(o.result, text(GM.id, GM.model, "嗨"));
        assert_eq!(
            outcomes(&o),
            vec![(EL.id, "quota_exhausted", true), (GM.id, "ok", true)]
        );
        assert_eq!(
            o.notice.as_deref(),
            Some("ElevenLabs 額度用完，已改用 Google Gemini")
        );
        assert!(!h.available(EL.id, EL.model, sim.now.get()));
        // 同一段暫停：下一次聽寫直接跳過，不再提示
        let sim2 = Sim::new();
        sim2.now.set(sim.now.get());
        let o = sim2.run(&[EL, GM], &h, &c, vec![(1, Ok("再一次"))]);
        assert_eq!(sim2.called(), vec![GM.id]);
        assert_eq!(o.notice, None);
    }

    #[test]
    fn busy_retries_same_provider_once_before_switching() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![
                (1, Err(fail(FailureKind::RateLimited, true))),
                (1, Ok("好")),
            ],
        );
        assert_eq!(o.result, text(EL.id, EL.model, "好"));
        assert_eq!(
            outcomes(&o),
            vec![(EL.id, "rate_limited", true), (EL.id, "ok", true)]
        );
        assert_eq!(*sim.sleeps.borrow(), vec![Duration::from_millis(1500)]);
        // 重試成功：第一次失敗不記入健康狀態
        assert!(h.available(EL.id, EL.model, sim.now.get()));
        assert_eq!(o.notice, None);

        // 重試仍失敗才換下一家，並只記一次失敗
        let (sim, h) = (Sim::new(), Health::new());
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![
                (1, Err(fail(FailureKind::Transient, true))),
                (1, Err(fail(FailureKind::RateLimited, true))),
                (1, Ok("換了")),
            ],
        );
        assert_eq!(sim.called(), vec![EL.id, EL.id, GM.id]);
        assert_eq!(o.result, text(GM.id, GM.model, "換了"));
        assert_eq!(
            h.status(EL.id, EL.model, sim.now.get()),
            Some(HealthStatus::Busy)
        );
        assert_eq!(
            o.notice.as_deref(),
            Some("ElevenLabs 暫時忙碌，已改用 Google Gemini")
        );
    }

    #[test]
    fn timeout_and_auth_do_not_retry() {
        let c = AtomicBool::new(false);
        for (kind, copy) in [
            (
                FailureKind::Timeout,
                "ElevenLabs 回應太慢，已改用 Google Gemini",
            ),
            (
                FailureKind::Auth,
                "ElevenLabs 金鑰無效，已改用 Google Gemini",
            ),
            (
                FailureKind::Permission,
                "ElevenLabs 權限不足，已改用 Google Gemini",
            ),
            (
                FailureKind::QuotaExhausted,
                "ElevenLabs 額度用完，已改用 Google Gemini",
            ),
            (
                FailureKind::Rejected,
                "ElevenLabs 無法處理這段錄音，已改用 Google Gemini",
            ),
        ] {
            let (sim, h) = (Sim::new(), Health::new());
            let o = sim.run(
                &[EL, GM],
                &h,
                &c,
                vec![(13, Err(fail(kind, true))), (1, Ok("文字"))],
            );
            assert_eq!(sim.called(), vec![EL.id, GM.id], "{kind:?}");
            assert!(sim.sleeps.borrow().is_empty(), "{kind:?}");
            assert_eq!(o.notice.as_deref(), Some(copy), "{kind:?}");
        }
    }

    #[test]
    fn paused_provider_is_skipped_without_sending() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        h.record_failure(
            EL.id,
            EL.model,
            &fail(FailureKind::QuotaExhausted, true),
            t0(),
        );
        let o = sim.run(&[EL, GM], &h, &c, vec![(1, Ok("文字"))]);
        assert_eq!(sim.called(), vec![GM.id]);
        assert_eq!(outcomes(&o), vec![(GM.id, "ok", true)]);
        // Gemini 已是最後一家可用的雲端：用它自己的長上限
        assert_eq!(sim.calls.borrow()[0].1, Duration::from_secs(60));
        assert_eq!(o.notice, None);

        // 全部暫停：不送任何一家，直接用本機，不提示
        let (sim, h) = (Sim::new(), Health::new());
        h.record_failure(EL.id, EL.model, &fail(FailureKind::Auth, true), t0());
        h.record_failure(
            GM.id,
            GM.model,
            &fail(FailureKind::QuotaExhausted, true),
            t0(),
        );
        let o = sim.run(&[EL, GM], &h, &c, vec![]);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert!(o.attempts.is_empty());
        assert_eq!(o.notice, None);
    }

    #[test]
    fn empty_success_as_last_candidate_returns_empty() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(&[EL], &h, &c, vec![(1, Ok(""))]);
        assert_eq!(o.result, text(EL.id, EL.model, ""));
        assert_eq!(sim.called(), vec![EL.id]);
        assert_eq!(o.notice, None);
    }

    #[test]
    fn cancel_during_retry_wait_stops() {
        let (mut sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        sim.cancel_on_sleep = true;
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![(1, Err(fail(FailureKind::Transient, true)))],
        );
        assert_eq!(o.result, ChainResult::Cancelled);
        assert_eq!(sim.called(), vec![EL.id]);
        assert_eq!(o.notice, None);

        // 開始前已取消：一家都不送
        let (sim, c) = (Sim::new(), AtomicBool::new(true));
        let o = sim.run(&[EL, GM], &h, &c, vec![]);
        assert_eq!(o.result, ChainResult::Cancelled);
        assert!(o.attempts.is_empty());

        // 嘗試本身回報取消：不換下一家
        let (sim, c) = (Sim::new(), AtomicBool::new(false));
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![(1, Err(fail(FailureKind::Cancelled, true)))],
        );
        assert_eq!(o.result, ChainResult::Cancelled);
        assert_eq!(outcomes(&o), vec![(EL.id, "cancelled", true)]);
        assert_eq!(o.notice, None);
    }

    #[test]
    fn retry_without_new_server_answer_still_records_rate_limit() {
        // 429 後重試的請求途中按 Esc、連不上或根本沒送出：沒拿到服務的新回應，
        // 剛才的忙碌仍是最新資訊，要記入健康狀態。
        for retry in [
            fail(FailureKind::Cancelled, true),
            fail(FailureKind::Unreachable, false),
            fail(FailureKind::Transient, false),
        ] {
            let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
            let kind = retry.kind;
            sim.run(
                &[EL],
                &h,
                &c,
                vec![
                    (1, Err(fail(FailureKind::RateLimited, true))),
                    (1, Err(retry)),
                ],
            );
            assert_eq!(
                h.status(EL.id, EL.model, sim.now.get()),
                Some(HealthStatus::Busy),
                "{kind:?}"
            );
        }
        // 重試已被服務收下（例如逾時）：以最後一次為準，不補記忙碌
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        sim.run(
            &[EL],
            &h,
            &c,
            vec![
                (1, Err(fail(FailureKind::RateLimited, true))),
                (1, Err(fail(FailureKind::Timeout, true))),
            ],
        );
        assert_eq!(h.status(EL.id, EL.model, sim.now.get()), None);
    }

    #[test]
    fn cancel_during_retry_wait_still_records_rate_limit() {
        // 等重試時按 Esc：服務剛說忙碌是真的，仍要記入健康狀態，下一次聽寫才不會馬上又撞上。
        let (mut sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        sim.cancel_on_sleep = true;
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![(1, Err(fail(FailureKind::RateLimited, true)))],
        );
        assert_eq!(o.result, ChainResult::Cancelled);
        assert_eq!(
            h.status(EL.id, EL.model, sim.now.get()),
            Some(HealthStatus::Busy)
        );

        // 等待結束、還沒重試就取消：同樣記下。
        let (h, c) = (Health::new(), AtomicBool::new(false));
        let now = Cell::new(t0());
        let clock = || now.get();
        let sleep = |d: Duration, flag: &AtomicBool| {
            now.set(now.get() + chrono::Duration::from_std(d).unwrap());
            flag.store(true, Ordering::SeqCst);
            true
        };
        let mut attempt = |_: &Candidate, _: Duration| {
            now.set(now.get() + chrono::Duration::seconds(1));
            Err(fail(FailureKind::RateLimited, true))
        };
        let o = run(&[EL, GM], false, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(o.result, ChainResult::Cancelled);
        assert_eq!(
            h.status(EL.id, EL.model, now.get()),
            Some(HealthStatus::Busy)
        );
    }

    #[test]
    fn all_offline_falls_back_quickly() {
        // 連線失敗（音訊未送出）不重試同一家：每家各試一次就改用本機
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let offline = || (0, Err(fail(FailureKind::Transient, false)));
        let o = sim.run(&[EL, GM], &h, &c, vec![offline(), offline()]);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert!(sim.sleeps.borrow().is_empty());
        assert_eq!(sim.elapsed(), Duration::ZERO);
        assert_eq!(sim.called(), vec![EL.id, GM.id]);
        assert!(o
            .attempts
            .iter()
            .all(|a| !a.sent && a.outcome == "transient"));
        assert_eq!(o.notice.as_deref(), Some("雲端暫時無法使用，已改用本機"));
        // 暫時故障不暫停
        assert!(h.available(EL.id, EL.model, sim.now.get()));
    }

    #[test]
    fn stalled_connect_skips_remaining_cloud() {
        // 第一家連線逾時（SYN 被丟、等滿 10 秒連線上限）：不重試、不再試別家，直接改用本機
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![(10, Err(fail(FailureKind::Unreachable, false)))],
        );
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert_eq!(sim.called(), vec![EL.id]);
        assert!(sim.sleeps.borrow().is_empty());
        assert_eq!(sim.elapsed(), Duration::from_secs(10));
        assert_eq!(outcomes(&o), vec![(EL.id, "unreachable", false)]);
        assert_eq!(o.notice.as_deref(), Some("雲端暫時無法使用，已改用本機"));
        // 連不上不暫停該服務：網路恢復後下一次聽寫照常先試第一家
        assert!(h.available(EL.id, EL.model, sim.now.get()));

        // 重試等待後才連線逾時：同樣不再試別家
        let (sim, h) = (Sim::new(), Health::new());
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![
                (1, Err(fail(FailureKind::RateLimited, true))),
                (10, Err(fail(FailureKind::Unreachable, false))),
            ],
        );
        assert_eq!(sim.called(), vec![EL.id, EL.id]);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
    }

    #[test]
    fn total_budget_uses_first_available_candidate() {
        // 第一家 Gemini（60 秒）暫停：總上限改取第一個可用的 ElevenLabs（90 秒）
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        h.record_failure(
            GM.id,
            GM.model,
            &fail(FailureKind::QuotaExhausted, true),
            t0(),
        );
        sim.run(&[GM, EL], &h, &c, vec![(1, Ok("文字"))]);
        assert_eq!(*sim.calls.borrow(), vec![(EL.id, Duration::from_secs(90))]);
    }

    #[test]
    fn including_paused_tries_paused_candidates_and_records() {
        // 本機未就緒、候選全在暫停：仍依序嘗試，失敗照樣記入健康狀態
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        h.record_failure(EL.id, EL.model, &fail(FailureKind::RateLimited, true), t0());
        h.record_failure(
            GM.id,
            GM.model,
            &fail(FailureKind::QuotaExhausted, true),
            t0(),
        );
        let mut steps = vec![
            (1, Err(fail(FailureKind::QuotaExhausted, true))),
            (1, Ok("終於")),
        ]
        .into_iter();
        let clock = || sim.now.get();
        let sleep = |_: Duration, _: &AtomicBool| true;
        let mut attempt = |cand: &Candidate, limit: Duration| {
            sim.calls.borrow_mut().push((cand.id, limit));
            let (secs, r) = steps.next().expect("腳本外的多餘呼叫");
            sim.now
                .set(sim.now.get() + chrono::Duration::seconds(secs as i64));
            r.map(str::to_string)
        };
        let o = run(&[EL, GM], true, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(sim.called(), vec![EL.id, GM.id]);
        assert_eq!(o.result, text(GM.id, GM.model, "終於"));
        // ElevenLabs 這次額度用完：升級成額度暫停
        assert!(matches!(
            h.status(EL.id, EL.model, sim.now.get()),
            Some(HealthStatus::QuotaExhausted { .. })
        ));
        // 一般模式仍跳過暫停中的服務
        let sim2 = Sim::new();
        sim2.now.set(sim.now.get());
        let o = sim2.run(&[EL], &h, &c, vec![]);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert!(o.attempts.is_empty());
    }

    #[test]
    fn including_paused_tries_paused_last_resort_after_healthy_one_times_out() {
        // 本機未就緒、只有後面那家暫停：前面那家用完自己的上限逾時後，仍有時間試暫停中的那家
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        h.record_failure(GM.id, GM.model, &fail(FailureKind::RateLimited, true), t0());
        let clock = || sim.now.get();
        let sleep = |_: Duration, _: &AtomicBool| true;
        let mut attempt = |cand: &Candidate, limit: Duration| {
            sim.calls.borrow_mut().push((cand.id, limit));
            if cand.id == EL.id {
                sim.now
                    .set(sim.now.get() + chrono::Duration::from_std(limit).unwrap());
                return Err(fail(FailureKind::Timeout, true));
            }
            sim.now.set(sim.now.get() + chrono::Duration::seconds(1));
            Ok("接手".to_string())
        };
        let o = run(&[EL, GM], true, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(sim.called(), vec![EL.id, GM.id]);
        // 前面那家不是最後一家：不拿整段長上限，替暫停中的那家留時間
        assert!(sim.calls.borrow()[0].1 < EL.budget.hard_cap);
        assert_eq!(o.result, text(GM.id, GM.model, "接手"));
    }

    #[test]
    fn including_paused_waits_retry_after_instead_of_switching_to_paused() {
        // 本機未就緒、只有後面那家暫停：健康的那家回忙碌並要求等 5 秒，
        // 暫停中的那家不算「還有別家」，照它的時間等完再重試，不直接換去暫停的服務
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        h.record_failure(
            GM.id,
            GM.model,
            &fail(FailureKind::QuotaExhausted, true),
            t0(),
        );
        let mut busy = fail(FailureKind::RateLimited, true);
        busy.retry_after = Some(Duration::from_secs(5));
        let mut steps = vec![(1, Err(busy)), (1, Ok("等到了"))].into_iter();
        let clock = || sim.now.get();
        let sleep = |d: Duration, _: &AtomicBool| {
            sim.sleeps.borrow_mut().push(d);
            sim.now
                .set(sim.now.get() + chrono::Duration::from_std(d).unwrap());
            true
        };
        let mut attempt = |cand: &Candidate, limit: Duration| {
            sim.calls.borrow_mut().push((cand.id, limit));
            let (secs, r) = steps.next().expect("腳本外的多餘呼叫");
            sim.now
                .set(sim.now.get() + chrono::Duration::seconds(secs as i64));
            r.map(str::to_string)
        };
        let o = run(&[EL, GM], true, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(sim.called(), vec![EL.id, EL.id]);
        assert_eq!(*sim.sleeps.borrow(), vec![Duration::from_secs(5)]);
        assert_eq!(o.result, text(EL.id, EL.model, "等到了"));
    }

    #[test]
    fn pause_message_names_service_and_reason() {
        let h = Health::new();
        assert_eq!(pause_message(&EL, &h, t0()), None);
        let cases = [
            (
                FailureKind::RateLimited,
                "ElevenLabs 暫時忙碌，請稍後再試。",
            ),
            (
                FailureKind::QuotaExhausted,
                "ElevenLabs 額度用完，請稍後再試。",
            ),
            (FailureKind::Auth, "ElevenLabs 金鑰無效，請更換後再試。"),
            (
                FailureKind::Permission,
                "ElevenLabs 權限不足，請到服務網站調整。",
            ),
        ];
        for (kind, copy) in cases {
            let h = Health::new();
            h.record_failure(EL.id, EL.model, &fail(kind, true), t0());
            assert_eq!(
                pause_message(&EL, &h, t0()).as_deref(),
                Some(copy),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn oversized_rejected_unsent_not_in_sent_list() {
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(
            &[EL, GM],
            &h,
            &c,
            vec![
                (0, Err(fail(FailureKind::Rejected, false))),
                (1, Ok("文字")),
            ],
        );
        assert_eq!(
            outcomes(&o),
            vec![(EL.id, "rejected", false), (GM.id, "ok", true)]
        );
        let sent: Vec<ProviderId> = o.attempts.iter().filter(|a| a.sent).map(|a| a.id).collect();
        assert_eq!(sent, vec![GM.id]);
        assert!(sim.sleeps.borrow().is_empty());
    }

    #[test]
    fn total_budget_caps_later_attempts() {
        let c = AtomicBool::new(false);
        // 第一家 Gemini（總上限 60 秒）耗 55 秒逾時：剩 5 秒不足 base，直接用本機
        let (sim, h) = (Sim::new(), Health::new());
        let o = sim.run(
            &[GM, EL],
            &h,
            &c,
            vec![(55, Err(fail(FailureKind::Timeout, true)))],
        );
        assert_eq!(sim.called(), vec![GM.id]);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert_eq!(o.notice.as_deref(), Some("雲端暫時無法使用，已改用本機"));

        // 耗 45 秒：第二家雖是最後一家（自己的上限 90 秒），仍只拿到剩餘的 15 秒
        let (sim, h) = (Sim::new(), Health::new());
        sim.run(
            &[GM, EL],
            &h,
            &c,
            vec![(45, Err(fail(FailureKind::Timeout, true))), (1, Ok("文字"))],
        );
        let calls = sim.calls.borrow();
        assert_eq!(calls[0], (GM.id, Duration::from_secs(13)));
        assert_eq!(calls[1], (EL.id, Duration::from_secs(15)));
    }

    #[test]
    fn long_recording_leaves_time_for_the_next_cloud() {
        // 2 分鐘錄音：第一家的上限本來會等於整個總上限（90 秒），逾時後第二家完全沒時間、
        // 本機沒準備好就整次失敗。要留下第二家最低一次嘗試（base 10 秒）的時間。
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run_secs(
            &[EL, GM],
            120.0,
            &h,
            &c,
            vec![(80, Err(fail(FailureKind::Timeout, true))), (5, Ok("文字"))],
        );
        assert_eq!(
            *sim.calls.borrow(),
            vec![
                (EL.id, Duration::from_secs(80)),
                (GM.id, Duration::from_secs(10)),
            ]
        );
        assert_eq!(o.result, text(GM.id, GM.model, "文字"));

        // 只剩這一家：不必保留，照樣用滿自己的上限。
        let (sim, h) = (Sim::new(), Health::new());
        sim.run_secs(&[EL], 120.0, &h, &c, vec![(1, Ok("文字"))]);
        assert_eq!(*sim.calls.borrow(), vec![(EL.id, Duration::from_secs(90))]);

        // 剩餘不夠同時保留：先照使用者的順序，前一家至少拿到自己的 base。
        let (sim, h) = (Sim::new(), Health::new());
        sim.run_secs(
            &[GM, EL, GM],
            120.0,
            &h,
            &c,
            vec![(45, Err(fail(FailureKind::Timeout, true))), (1, Ok("文字"))],
        );
        assert_eq!(sim.calls.borrow()[1], (EL.id, Duration::from_secs(10)));
    }

    #[test]
    fn retry_skipped_when_budget_short_and_failure_recorded() {
        // 耗 49 秒後忙碌：剩 11 秒，等 1.5 秒後不足 base 10 秒 → 不重試、記失敗、換下一家
        let (sim, h, c) = (Sim::new(), Health::new(), AtomicBool::new(false));
        let o = sim.run(
            &[GM, EL],
            &h,
            &c,
            vec![
                (49, Err(fail(FailureKind::RateLimited, true))),
                (1, Ok("文字")),
            ],
        );
        assert!(sim.sleeps.borrow().is_empty());
        assert_eq!(
            *sim.calls.borrow(),
            vec![
                (GM.id, Duration::from_secs(13)),
                (EL.id, Duration::from_secs(11)),
            ]
        );
        assert_eq!(o.result, text(EL.id, EL.model, "文字"));
        assert_eq!(h.status(GM.id, GM.model, t0()), Some(HealthStatus::Busy));
    }

    #[test]
    fn overrun_retry_wait_still_records_failure() {
        // 實際等待超時（系統忙）：醒來後剩餘不足 base，不重試但仍要記失敗與提示
        let (h, c) = (Health::new(), AtomicBool::new(false));
        let now = Cell::new(t0());
        let clock = || now.get();
        let sleep = |_: Duration, _: &AtomicBool| {
            now.set(now.get() + chrono::Duration::seconds(55));
            true
        };
        let mut attempt = |_: &Candidate, _: Duration| {
            now.set(now.get() + chrono::Duration::seconds(1));
            Err(fail(FailureKind::RateLimited, true))
        };
        let o = run(&[GM, EL], false, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(o.result, ChainResult::FallBackToLocal);
        assert_eq!(outcomes(&o), vec![(GM.id, "rate_limited", true)]);
        assert_eq!(
            h.status(GM.id, GM.model, now.get()),
            Some(HealthStatus::Busy)
        );
        assert_eq!(o.notice.as_deref(), Some("雲端暫時無法使用，已改用本機"));
    }

    #[test]
    fn cancel_during_last_attempt_does_not_fall_back() {
        // 最後一家失敗途中使用者取消：回 Cancelled，不改用本機
        let (h, c) = (Health::new(), AtomicBool::new(false));
        let clock = t0;
        let sleep = |_: Duration, _: &AtomicBool| true;
        let mut attempt = |_: &Candidate, _: Duration| {
            c.store(true, Ordering::SeqCst);
            Err(fail(FailureKind::Rejected, true))
        };
        let o = run(&[EL], false, SECS, &c, &h, &clock, &sleep, &mut attempt);
        assert_eq!(o.result, ChainResult::Cancelled);
        assert_eq!(outcomes(&o), vec![(EL.id, "rejected", true)]);
        assert_eq!(o.notice, None);
    }
}
