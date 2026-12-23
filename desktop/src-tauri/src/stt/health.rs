//! 辨識服務健康狀態（失敗換手 §3.4）：依（服務，模型）暫停。
//! 時間一律由呼叫端傳入，邏輯內不讀時鐘；重試順序由執行器負責，這裡只記錄收到的失敗。
//!
//! 額度用完的暫停與連續次數存到 `~/.shuotype/stt_health.json`（0600，只有服務代號、模型、
//! 時間與次數），重開 App 不會一開始就重送給額度用完的服務。忙碌與「需要處理」只在記憶體：
//! 前者很短，後者由使用者改設定或連線測試解除。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Duration, TimeZone, Utc};

use super::failure::{FailureKind, SttFailure};
use super::provider::{next_pacific_midnight, ProviderId, QuotaReset};
use super::quota::{QuotaError, QuotaSnapshot};

/// 整個服務共用的鍵（Auth／Permission 套用到該服務所有模型）。
const ALL_MODELS: &str = "*";
/// RateLimited 的暫停秒數。
const RATE_LIMIT_PAUSE_SECS: i64 = 60;
/// 沒有登記重置方式的服務，額度用完時暫停多久（不永久封鎖）。
const UNKNOWN_QUOTA_PAUSE_SECS: i64 = 3600;
/// RateLimited 升級視窗與門檻：10 分鐘內第 3 次。
const ESCALATE_WINDOW_SECS: i64 = 600;
const ESCALATE_HITS: usize = 3;
/// 服務要求的忙碌暫停上限。
const MAX_BUSY_PAUSE_SECS: u64 = 3_600;
/// 服務回報的暫停時間上限（防異常的超大 retry_after 讓時間加法溢位）。
const MAX_PAUSE_SECS: u64 = 7 * 86_400;
/// 探測型服務連續額度用完時，暫停逐次加倍（1→2→4→8→16 小時），最長 24 小時；
/// 一次成功就歸零。不常用 ShuoType 的人不會每小時白送一次被拒的錄音。
const MAX_PROBE_BACKOFF_SECS: i64 = 86_400;
const SAVED_VERSION: u32 = 1;
/// 查到的重置時間最多採用到幾天後。
const MAX_SNAPSHOT_PAUSE_DAYS: i64 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    /// 額度用完；`until` 為恢復時間（沒有登記重置方式時為 1 小時後）。
    QuotaExhausted { until: Option<DateTime<Utc>> },
    /// 暫時忙碌（RateLimited 的 60 秒暫停）。
    Busy,
    /// 需要使用者處理（金鑰或權限問題），直到 `clear_provider`。
    NeedsAttention(FailureKind),
}

#[derive(Debug, Clone, Copy)]
struct Pause {
    status: HealthStatus,
    /// None＝直到手動清除。
    until: Option<DateTime<Utc>>,
    noticed: bool,
}

#[derive(Debug, Default)]
struct Entry {
    pause: Option<Pause>,
    /// 視窗內的 RateLimited 發生時間。
    rate_hits: Vec<DateTime<Utc>>,
    /// 連續「額度用完」次數（決定探測型服務下次暫停多久）；成功或改設定才歸零。
    quota_strikes: u32,
    /// 查額度得知的確切重置時間；仍有效時，再次被拒也不改用逐次加倍的猜測。
    exact_reset: Option<DateTime<Utc>>,
    /// 額度暫停期間最近一次查到的剩餘（被拒時取上次成功的查詢）。會存檔，
    /// 重開 App 後第一次查詢才有數字可比，剩餘真的變多才解除。
    paused_remaining: Option<f64>,
}

/// 最近一次查額度的結果（只在記憶體，不落盤）。
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaState {
    pub result: Result<QuotaSnapshot, QuotaError>,
    pub fetched: DateTime<Utc>,
}

#[derive(Debug, Default)]
struct QuotaSlot {
    last: Option<QuotaState>,
    /// 最近一次**成功**查到的剩餘；查詢失敗不覆蓋，才有前值可比較。
    last_ok_remaining: Option<f64>,
    in_flight: bool,
    /// 換金鑰、改同意時加一；查到一半的結果世代不符就丟掉，不套到新金鑰上。
    generation: u64,
}

pub struct Health {
    // 鍵的模型用 String，才能以 &str 查詢；Auth／Permission 記在 (id, "*")。
    inner: Mutex<HashMap<(ProviderId, String), Entry>>,
    quota: Mutex<HashMap<ProviderId, QuotaSlot>>,
    /// 額度暫停存檔位置；None＝只在記憶體（測試）。
    store: Option<PathBuf>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedPause {
    provider: String,
    model: String,
    /// 額度用完暫停到何時（Unix 秒）；None＝暫停已過、只留連續次數。
    until: Option<i64>,
    strikes: u32,
    noticed: bool,
    /// `until` 是查額度得知的確切重置時間（不是猜測）。
    #[serde(default)]
    exact: bool,
    /// 暫停期間最近一次查到的剩餘。
    #[serde(default)]
    remaining: Option<f64>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedFile {
    version: u32,
    quota: Vec<SavedPause>,
}

impl Default for Health {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL: OnceLock<Health> = OnceLock::new();

/// 開發工具（examples）在用到任何辨識入口前呼叫：健康狀態只放記憶體，
/// 不讀也不寫使用者真正的 `~/.shuotype/stt_health.json`，免得測試時的額度失敗影響 App。
pub fn use_in_memory() {
    let _ = GLOBAL.set(Health::new());
}

pub fn global() -> &'static Health {
    GLOBAL.get_or_init(|| {
        #[cfg(test)]
        {
            Health::new()
        }
        #[cfg(not(test))]
        {
            Health::persistent(
                crate::settings::config_path().with_file_name("stt_health.json"),
                Utc::now(),
            )
        }
    })
}

/// 探測型服務第 `strikes` 次連續額度用完的暫停長度：基準 × 2^(次數−1)，最長 24 小時。
fn probe_backoff(base: Duration, strikes: u32) -> Duration {
    let factor = 1i64 << strikes.saturating_sub(1).min(20);
    Duration::seconds(
        base.num_seconds()
            .max(1)
            .saturating_mul(factor)
            .min(MAX_PROBE_BACKOFF_SECS),
    )
}

/// 額度恢復時間：每日重置取下個太平洋午夜，探測型依連續次數加倍；沒有登記則 1 小時後再試。
fn quota_until(id: ProviderId, now: DateTime<Utc>, strikes: u32) -> DateTime<Utc> {
    let fallback = now + Duration::seconds(UNKNOWN_QUOTA_PAUSE_SECS);
    match id.info().quota_reset {
        Some(QuotaReset::DailyPacificMidnight) => next_pacific_midnight(now),
        Some(QuotaReset::ProbeAfter(d)) => {
            Duration::from_std(d).map_or(fallback, |d| now + probe_backoff(d, strikes))
        }
        None => fallback,
    }
}

/// 先寫暫存檔（0600）再改名就位，寫到一半當機不會留下半份 JSON。
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        crate::private_file::ensure_private_dir(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    // 不 fsync：這份檔案只是省一次重試的提示，掉電遺失無妨；fsync 會讓持鎖的換手多等磁碟。
    f.write_all(bytes)?;
    std::fs::rename(&tmp, path)
}

impl Health {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            quota: Mutex::new(HashMap::new()),
            store: None,
        }
    }

    /// 讀回上次存的額度暫停；檔案不存在或看不懂就從空白開始（只是多試一次，不影響聽寫）。
    pub fn persistent(path: PathBuf, now: DateTime<Utc>) -> Self {
        let mut map = HashMap::new();
        let mut capped = false;
        if let Some(file) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<SavedFile>(&bytes).ok())
            .filter(|f| f.version == SAVED_VERSION)
        {
            for saved in file.quota {
                let Some(id) = ProviderId::parse(&saved.provider).filter(|id| id.is_cloud()) else {
                    continue;
                };
                // 與寫入共用上限：異常的遠期時間（例如手改成 2099 年）不會讓服務永遠被跳過。
                // 截短後寫回檔案，否則每次重開都從「重開當下＋40 天」重算，期限會一直往後移。
                let stored = saved
                    .until
                    .and_then(|secs| Utc.timestamp_opt(secs, 0).single());
                let raw = stored.filter(|u| *u > now);
                let until = raw.map(|u| u.min(now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS)));
                capped |= raw != until;
                // 關著 App 時已到期的暫停也留下（不再擋聽寫）：ElevenLabs 靠「暫停剛到期」
                // 判斷下一次要先查方案用量、確定恢復才送音訊，重開後不能少這一步。
                let expired = stored.filter(|u| *u <= now);
                if until.is_none() && expired.is_none() && saved.strikes == 0 {
                    continue;
                }
                map.insert(
                    (id, saved.model),
                    Entry {
                        pause: until.or(expired).map(|u| Pause {
                            status: HealthStatus::QuotaExhausted { until: Some(u) },
                            until: Some(u),
                            noticed: saved.noticed,
                        }),
                        rate_hits: Vec::new(),
                        quota_strikes: saved.strikes.min(32),
                        exact_reset: until.filter(|_| saved.exact),
                        paused_remaining: saved.remaining.filter(|r| r.is_finite()),
                    },
                );
            }
        }
        let health = Self {
            inner: Mutex::new(map),
            quota: Mutex::new(HashMap::new()),
            store: Some(path),
        };
        if capped {
            let map = health.lock();
            health.save_locked(&map);
        }
        health
    }

    /// 只存額度用完的暫停與連續次數；在持有鎖時寫，免得兩個執行緒同時寫同一個暫存檔。
    fn save_locked(&self, map: &HashMap<(ProviderId, String), Entry>) {
        let Some(path) = &self.store else { return };
        let quota = map
            .iter()
            .filter_map(|((id, model), e)| {
                let until = e.pause.and_then(|p| match p.status {
                    HealthStatus::QuotaExhausted { until } => until.map(|u| (u, p.noticed)),
                    _ => None,
                });
                (until.is_some() || e.quota_strikes > 0).then(|| SavedPause {
                    provider: id.as_str().to_string(),
                    model: model.clone(),
                    until: until.map(|(u, _)| u.timestamp()),
                    strikes: e.quota_strikes,
                    noticed: until.is_some_and(|(_, n)| n),
                    exact: until.is_some_and(|(u, _)| e.exact_reset == Some(u)),
                    remaining: e.paused_remaining,
                })
            })
            .collect();
        let file = SavedFile {
            version: SAVED_VERSION,
            quota,
        };
        let result = serde_json::to_vec(&file)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(path, &bytes));
        if let Err(error) = result {
            tracing::warn!("could not save STT quota pauses: {error}");
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(ProviderId, String), Entry>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 仍在有效期內的暫停（先看整個服務，再看該模型）。
    fn active(
        map: &HashMap<(ProviderId, String), Entry>,
        id: ProviderId,
        model: &str,
        now: DateTime<Utc>,
    ) -> Option<Pause> {
        [ALL_MODELS, model].into_iter().find_map(|m| {
            let p = map.get(&(id, m.to_string()))?.pause?;
            match p.until {
                Some(u) if u <= now => None,
                _ => Some(p),
            }
        })
    }

    pub fn available(&self, id: ProviderId, model: &str, now: DateTime<Utc>) -> bool {
        Self::active(&self.lock(), id, model, now).is_none()
    }

    pub fn status(&self, id: ProviderId, model: &str, now: DateTime<Utc>) -> Option<HealthStatus> {
        Self::active(&self.lock(), id, model, now).map(|p| p.status)
    }

    /// 目前生效的暫停是否到查額度得知的確切重置時間（不是猜測的「再試」時間）。
    /// 直接看暫停本身記的旗標，重開 App 或之後查詢失敗都不影響。
    /// 與 `status()` 看同一筆（先整個服務、再該模型），標籤才會跟顯示的時間一致。
    pub fn pause_is_exact_reset(&self, id: ProviderId, model: &str, now: DateTime<Utc>) -> bool {
        let map = self.lock();
        [ALL_MODELS, model]
            .into_iter()
            .find_map(|m| {
                let e = map.get(&(id, m.to_string()))?;
                let p = e.pause?;
                match p.until {
                    Some(u) if u <= now => None,
                    _ => Some((p, e.exact_reset)),
                }
            })
            .is_some_and(|(p, exact)| {
                matches!(p.status, HealthStatus::QuotaExhausted { .. })
                    && exact.is_some()
                    && p.until == exact
            })
    }

    /// 最近一次查額度得知「已用完、何時重置」。換金鑰會清掉這份快取，所以它屬於目前的金鑰。
    fn known_reset(&self, id: ProviderId, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let quota = self.quota_lock();
        let snapshot = quota.get(&id)?.last.as_ref()?.result.as_ref().ok()?;
        snapshot
            .resets_at
            .filter(|r| snapshot.exhausted() && *r > now)
            .map(|r| r.min(now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS)))
    }

    pub fn record_failure(
        &self,
        id: ProviderId,
        model: &'static str,
        f: &SttFailure,
        now: DateTime<Utc>,
    ) {
        // 設定頁剛查到「0 點、何時重置」後真的被拒：直接暫停到那一刻，不先猜 1 小時
        // （失敗後的查詢有 1 分鐘節流，可能不會再查）。先拿額度鎖、放開後才拿暫停鎖。
        let (known_reset, last_ok_remaining) = if f.kind == FailureKind::QuotaExhausted {
            (
                self.known_reset(id, now),
                self.quota_lock().get(&id).and_then(|s| s.last_ok_remaining),
            )
        } else {
            (None, None)
        };
        let mut map = self.lock();
        let quota = |e: &mut Entry| {
            e.quota_strikes = e.quota_strikes.saturating_add(1);
            if last_ok_remaining.is_some() {
                e.paused_remaining = last_ok_remaining;
            }
            let strikes = e.quota_strikes;
            // 服務當下查到的確切重置時間（ElevenLabs 被拒時查方案用量，`reset_known`）。
            let reported = f
                .retry_after
                .filter(|_| f.reset_known)
                .and_then(|d| Duration::from_std(d).ok())
                // 異常遙遠的時間加上去會超出日期範圍：當作沒有回報，不 panic。
                .and_then(|d| now.checked_add_signed(d))
                .filter(|r| *r > now)
                .map(|r| r.min(now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS)));
            // 確切重置時間優先：這次查到的 → 之前查到且還沒到的（這次被拒例如本機未就緒時硬試，
            // 不改成猜測的間隔）→ 設定頁剛查到的。
            if let Some(reset) = reported
                .or(e.exact_reset.filter(|r| *r > now))
                .or(known_reset)
            {
                e.exact_reset = Some(reset);
                // 同一段仍有效的暫停不重複通知；舊暫停已到期又被拒就是新的一段。
                let noticed = e
                    .pause
                    .is_some_and(|p| p.noticed && p.until.is_none_or(|u| u > now));
                e.pause = Some(Pause {
                    status: HealthStatus::QuotaExhausted { until: Some(reset) },
                    until: Some(reset),
                    noticed,
                });
                return;
            }
            e.exact_reset = None;
            let until = Some(
                // 服務回報的 retry_after 超過 60 秒就採用（太短的不採用，免得帳號層級的暫停只剩幾秒）。
                // 每日額度的短 retryDelay 不代表額度恢復：各服務的分類器遇到每日額度時不填 retry_after，
                // 這裡就照服務登記的重置方式（Gemini：太平洋午夜）。
                f.retry_after
                    .filter(|d| {
                        f.kind == FailureKind::QuotaExhausted
                            && *d > std::time::Duration::from_secs(60)
                    })
                    .map(|d| d.min(std::time::Duration::from_secs(MAX_PAUSE_SECS)))
                    .and_then(|d| Duration::from_std(d).ok())
                    .map_or_else(|| quota_until(id, now, strikes), |d| now + d),
            );
            e.rate_hits.clear();
            e.pause = Some(Pause {
                status: HealthStatus::QuotaExhausted { until },
                until,
                noticed: false,
            });
        };
        match f.kind {
            FailureKind::QuotaExhausted => {
                // 帳號層級的額度用完，所有模型一併暫停。
                let key = if f.account_wide { ALL_MODELS } else { model };
                quota(map.entry((id, key.to_string())).or_default());
                self.save_locked(&map);
            }
            FailureKind::RateLimited => {
                let e = map.entry((id, model.to_string())).or_default();
                let window = Duration::seconds(ESCALATE_WINDOW_SECS);
                e.rate_hits.retain(|t| now - *t < window);
                e.rate_hits.push(now);
                // 10 分鐘內第 3 次限流：暫停拉長到 10 分鐘，但仍是「忙碌」不是「額度用完」——
                // 限流次數多不代表額度耗盡，真正的額度用完由各服務的錯誤代碼判斷。
                let local_secs = if e.rate_hits.len() >= ESCALATE_HITS {
                    ESCALATE_WINDOW_SECS
                } else {
                    RATE_LIMIT_PAUSE_SECS
                };
                // 服務要求等更久（Retry-After）就照它，上限 1 小時；免得下一次聽寫提早重送。
                let asked = f
                    .retry_after
                    .map_or(0, |d| d.as_secs().min(MAX_BUSY_PAUSE_SECS) as i64);
                let pause_secs = local_secs.max(asked);
                let until = now + Duration::seconds(pause_secs);
                match e.pause {
                    // 仍有效且結束得更晚（例如額度用完到午夜）：保留原暫停。
                    Some(p) if p.until.is_none_or(|u| u >= until) => {}
                    // 仍有效但較早結束：延長成同一段暫停，不重複通知；原本是額度用完就維持該狀態。
                    // 已到期的額度暫停也走這裡：仍記為額度用完（並存檔），限流結束後下一次
                    // 仍是「先查方案用量」的試探；改成忙碌會讓試探標記消失、重開後舊紀錄又復活。
                    Some(p)
                        if p.until.is_some_and(|u| u > now)
                            || matches!(p.status, HealthStatus::QuotaExhausted { .. }) =>
                    {
                        let was_quota = matches!(p.status, HealthStatus::QuotaExhausted { .. });
                        e.pause = Some(Pause {
                            status: match p.status {
                                HealthStatus::QuotaExhausted { .. } => {
                                    HealthStatus::QuotaExhausted { until: Some(until) }
                                }
                                _ => HealthStatus::Busy,
                            },
                            until: Some(until),
                            noticed: p.noticed,
                        });
                        // 額度暫停有存檔；只改記憶體的話重開會用舊期限，提早送出。
                        if was_quota {
                            self.save_locked(&map);
                        }
                    }
                    _ => {
                        e.pause = Some(Pause {
                            status: HealthStatus::Busy,
                            until: Some(until),
                            noticed: false,
                        });
                    }
                }
            }
            FailureKind::Auth | FailureKind::Permission => {
                let e = map.entry((id, ALL_MODELS.to_string())).or_default();
                let replaced_quota = matches!(
                    e.pause,
                    Some(Pause {
                        status: HealthStatus::QuotaExhausted { .. },
                        ..
                    })
                );
                e.pause = Some(Pause {
                    status: HealthStatus::NeedsAttention(f.kind),
                    until: None,
                    noticed: false,
                });
                e.exact_reset = None;
                e.paused_remaining = None;
                // 存檔裡那筆額度暫停已被取代；不更新的話重開 App 會讓它復活。
                if replaced_quota {
                    self.save_locked(&map);
                }
            }
            // 逾時、暫時故障、連不上、拒絕、取消都不暫停。
            FailureKind::Transient
            | FailureKind::Unreachable
            | FailureKind::Timeout
            | FailureKind::Rejected
            | FailureKind::Cancelled => {}
        }
    }

    /// 成功：清掉該鍵的 RateLimited 計數，以及該服務（含整服務的 `*`）已被推翻的暫停。
    pub fn record_success(&self, id: ProviderId, model: &str) {
        let mut map = self.lock();
        let mut persisted = false;
        for m in [ALL_MODELS, model] {
            if let Some(e) = map.get_mut(&(id, m.to_string())) {
                persisted |= e.quota_strikes > 0
                    || matches!(
                        e.pause,
                        Some(Pause {
                            status: HealthStatus::QuotaExhausted { .. },
                            ..
                        })
                    );
                e.rate_hits.clear();
                e.pause = None;
                e.quota_strikes = 0;
                e.exact_reset = None;
                e.paused_remaining = None;
            }
        }
        if persisted {
            self.save_locked(&map);
        }
    }

    /// 連線測試確認辨識權限沒問題：解除「需要處理」（金鑰／權限）的暫停。
    /// 連線正常不代表額度恢復，額度與忙碌暫停維持原樣。
    pub fn clear_attention(&self, id: ProviderId) {
        self.clear_attention_where(id, |_| true);
    }

    /// 使用者換了辨識模型：模型無法使用（歸 Permission）而起的「需要處理」解除，金鑰問題不動。
    pub fn clear_permission_attention(&self, id: ProviderId) {
        self.clear_attention_where(id, |kind| kind == FailureKind::Permission);
    }

    /// 連線測試只確認到金鑰有效：只解除「金鑰無效」，權限問題要等辨識真的成功才算修好。
    pub fn clear_auth_attention(&self, id: ProviderId) {
        self.clear_attention_where(id, |kind| kind == FailureKind::Auth);
    }

    fn clear_attention_where(&self, id: ProviderId, clears: impl Fn(FailureKind) -> bool) {
        for ((p, _), e) in self.lock().iter_mut() {
            if *p == id
                && matches!(
                    e.pause,
                    Some(Pause {
                        status: HealthStatus::NeedsAttention(kind),
                        ..
                    }) if clears(kind)
                )
            {
                e.pause = None;
            }
        }
    }

    /// 曾因額度用完暫停、暫停時間已過（下一次嘗試就是「看恢復了沒」的試探）。
    pub fn quota_pause_expired(&self, id: ProviderId, now: DateTime<Utc>) -> bool {
        self.lock().iter().any(|((p, _), e)| {
            *p == id
                && e.pause.is_some_and(|p| {
                    matches!(p.status, HealthStatus::QuotaExhausted { .. })
                        && p.until.is_some_and(|u| u <= now)
                })
        })
    }

    /// 查到額度已恢復（例如連線測試時方案用量還沒用完）：解除額度用完的暫停，其他暫停不動。
    /// 連續次數保留：萬一還是被拒，照樣加倍。
    pub fn clear_quota(&self, id: ProviderId) {
        // 舊的「已用完、某日重置」查詢結果也作廢，免得下一次被拒時又拿它暫停到那天。
        // 鎖順序：額度鎖先拿先放，才拿暫停鎖。
        if let Some(slot) = self.quota_lock().get_mut(&id) {
            slot.last = None;
            slot.last_ok_remaining = None;
        }
        self.release_quota_pauses(id);
    }

    /// 解除這家所有額度用完的暫停（連同精確重置時間與暫停時存的剩餘），有改動才存檔；
    /// 其他暫停與連續次數不動。只拿暫停鎖：呼叫端持有額度鎖也符合鎖順序（額度鎖 → 暫停鎖）。
    fn release_quota_pauses(&self, id: ProviderId) {
        let mut map = self.lock();
        let mut changed = false;
        for ((p, _), e) in map.iter_mut() {
            if *p == id
                && matches!(
                    e.pause,
                    Some(Pause {
                        status: HealthStatus::QuotaExhausted { .. },
                        ..
                    })
                )
            {
                e.pause = None;
                e.exact_reset = None;
                e.paused_remaining = None;
                changed = true;
            }
        }
        if changed {
            self.save_locked(&map);
        }
    }

    /// 換金鑰、改同意、重新啟用時清掉該服務所有暫停與計數。
    pub fn clear_provider(&self, id: ProviderId) {
        // 先讓查到一半的額度結果作廢，再清暫停：`finish_quota_fetch` 在同一把額度鎖內
        // 驗世代並套用，所以舊金鑰的結果不會落在兩步之間套到新金鑰上。
        if let Some(slot) = self.quota_lock().get_mut(&id) {
            slot.last = None;
            slot.last_ok_remaining = None;
            slot.in_flight = false;
            slot.generation += 1;
        }
        let mut map = self.lock();
        let before = map.len();
        map.retain(|(p, _), _| *p != id);
        if map.len() != before {
            self.save_locked(&map);
        }
    }

    fn quota_lock(&self) -> std::sync::MutexGuard<'_, HashMap<ProviderId, QuotaSlot>> {
        self.quota.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 最近一次查額度的結果。
    pub fn quota_state(&self, id: ProviderId) -> Option<QuotaState> {
        self.quota_lock().get(&id).and_then(|s| s.last.clone())
    }

    /// 要開始查額度就回這次的世代：同一家同時只查一次，`min_age` 內查過也不查（回 None）。
    pub fn begin_quota_fetch(
        &self,
        id: ProviderId,
        now: DateTime<Utc>,
        min_age: Duration,
    ) -> Option<u64> {
        let mut quota = self.quota_lock();
        let slot = quota.entry(id).or_default();
        if slot.in_flight
            || slot
                .last
                .as_ref()
                .is_some_and(|l| now - l.fetched < min_age)
        {
            return None;
        }
        slot.in_flight = true;
        Some(slot.generation)
    }

    /// 這次查詢仍屬於目前的金鑰（期間沒有換金鑰、改同意或移除服務）。
    pub fn quota_fetch_current(&self, id: ProviderId, generation: u64) -> bool {
        self.quota_lock()
            .get(&id)
            .is_some_and(|slot| slot.generation == generation)
    }

    /// 沒查成（例如這次執行還沒讀過金鑰）：放掉進行中的標記，不留結果。
    pub fn abandon_quota_fetch(&self, id: ProviderId, generation: u64) {
        if let Some(slot) = self.quota_lock().get_mut(&id) {
            if slot.generation == generation {
                slot.in_flight = false;
            }
        }
    }

    /// 記下查到的額度。只會**修正已經存在**的額度暫停：查到「已用完且有重置時間」就把
    /// 暫停改成到重置那一刻（取代逐次加倍的猜測，重置一到就接回），從不自己新增暫停——
    /// ElevenLabs 允許超額計費的帳號方案點數用完仍可辨識，只有真的被拒才算用完。
    /// 還有剩餘也不解除暫停：ElevenLabs 剩的點數可能不夠這段錄音用。
    /// 世代檢查與套用在同一把額度鎖內完成（鎖順序：額度鎖 → 暫停鎖，其他地方不反向持有）。
    pub fn finish_quota_fetch(
        &self,
        id: ProviderId,
        generation: u64,
        result: Result<QuotaSnapshot, QuotaError>,
        now: DateTime<Utc>,
    ) {
        self.apply_quota_fetch(id, generation, result, now, false);
    }

    /// 使用者打開設定頁時查到的額度。除了 `finish_quota_fetch` 做的事，若查到的剩餘
    /// **比上次查到的多**（加購、升級或已重置），就解除這家的額度暫停，下一次聽寫直接再試；
    /// 連續次數保留，萬一還是不夠會照樣加倍。只比「上次」：剛被拒後查到的少量剩餘，
    /// 之後每次打開設定頁都不會再解除，不會變成每次聽寫都白送一次音訊。
    /// 沒有上次數值（重開 App 後還沒查過）就只記下這次結果、不解除。
    pub fn finish_settings_quota_fetch(
        &self,
        id: ProviderId,
        generation: u64,
        result: Result<QuotaSnapshot, QuotaError>,
        now: DateTime<Utc>,
    ) {
        self.apply_quota_fetch(id, generation, result, now, true);
    }

    fn apply_quota_fetch(
        &self,
        id: ProviderId,
        generation: u64,
        result: Result<QuotaSnapshot, QuotaError>,
        now: DateTime<Utc>,
        release_on_more_credit: bool,
    ) {
        let reset = result
            .as_ref()
            .ok()
            .filter(|s| s.exhausted())
            .and_then(|s| s.resets_at)
            .filter(|r| *r > now)
            // 月額度最遠一個多月後重置；設上限防異常時間。
            .map(|r| r.min(now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS)));
        let mut quota = self.quota_lock();
        let slot = quota.entry(id).or_default();
        if slot.generation != generation {
            return;
        }
        slot.in_flight = false;
        // 查詢失敗不覆蓋上次成功的數值；沒有記憶體內的前值（剛重開）就用暫停時存下的剩餘。
        let previous = slot.last_ok_remaining.or_else(|| {
            self.lock()
                .iter()
                .filter(|((p, _), _)| *p == id)
                .find_map(|(_, e)| e.paused_remaining)
        });
        let observed = result.as_ref().ok().map(|s| s.remaining);
        let more_credit = release_on_more_credit
            && result.as_ref().is_ok_and(|s| {
                // 沒有任何前值（重開後也沒存過）無從比較，不解除：
                // 否則重開後第一次打開設定頁就會放掉暫停，拿錄音去試早已不夠的額度。
                !s.exhausted() && previous.is_some_and(|before| s.remaining > before)
            });
        if observed.is_some() {
            slot.last_ok_remaining = observed;
        }
        slot.last = Some(QuotaState {
            result,
            fetched: now,
        });
        if more_credit {
            self.release_quota_pauses(id);
            return;
        }
        // 暫停中查到的剩餘存起來，重開 App 後仍有前值可比。
        if let Some(observed) = observed {
            let mut map = self.lock();
            let mut changed = false;
            for ((p, _), e) in map.iter_mut() {
                if *p == id
                    && matches!(
                        e.pause,
                        Some(Pause {
                            status: HealthStatus::QuotaExhausted { .. },
                            ..
                        })
                    )
                    && e.paused_remaining != Some(observed)
                {
                    e.paused_remaining = Some(observed);
                    changed = true;
                }
            }
            if changed {
                self.save_locked(&map);
            }
        }
        let Some(reset) = reset else { return };
        let mut map = self.lock();
        let mut changed = false;
        for ((p, _), e) in map.iter_mut() {
            if *p != id {
                continue;
            }
            if let Some(
                pause @ Pause {
                    status: HealthStatus::QuotaExhausted { .. },
                    ..
                },
            ) = e.pause.as_mut()
            {
                // 已過期的暫停（例如剛成功又沒被清的舊紀錄）不復活。
                if pause.until.is_some_and(|u| u <= now) {
                    continue;
                }
                pause.status = HealthStatus::QuotaExhausted { until: Some(reset) };
                pause.until = Some(reset);
                e.exact_reset = Some(reset);
                changed = true;
            }
        }
        if changed {
            self.save_locked(&map);
        }
    }

    /// 同一段暫停只回一次 true（先看整個服務，再看該模型）；已過期的暫停不通知。
    pub fn take_notice(&self, id: ProviderId, model: &str, now: DateTime<Utc>) -> bool {
        let mut map = self.lock();
        for m in [ALL_MODELS, model] {
            if let Some(p) = map
                .get_mut(&(id, m.to_string()))
                .and_then(|e| e.pause.as_mut())
            {
                let active = p.until.is_none_or(|u| u > now);
                if active && !p.noticed {
                    p.noticed = true;
                    // 額度暫停會存檔：記下已通知，重開 App 不再提示同一段暫停。
                    if matches!(p.status, HealthStatus::QuotaExhausted { .. }) {
                        self.save_locked(&map);
                    }
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 16, h, m, 0).unwrap()
    }

    fn fail(kind: FailureKind) -> SttFailure {
        crate::stt::http::failure(kind, "", true)
    }

    #[test]
    fn quota_with_retry_after_uses_it() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(3600));
        h.record_failure(ProviderId::Groq, "whisper-large-v3", &f, now);
        assert_eq!(
            h.status(ProviderId::Groq, "whisper-large-v3", now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(now + Duration::seconds(3600))
            })
        );
        // 沒有 retry_after 時照服務登記的重置方式（Gemini：太平洋午夜）。
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), now);
        assert_eq!(
            h.status(G, LITE, now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(next_pacific_midnight(now))
            })
        );
    }

    #[test]
    fn short_retry_after_falls_back_to_probe_after() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(20));
        h.record_failure(ProviderId::Groq, "whisper-large-v3", &f, now);
        assert_eq!(
            h.status(ProviderId::Groq, "whisper-large-v3", now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(quota_until(ProviderId::Groq, now, 1))
            })
        );
        assert!(quota_until(ProviderId::Groq, now, 1) > now + Duration::seconds(60));
    }

    #[test]
    fn gemini_quota_ignores_short_retry_after() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(30));
        h.record_failure(G, LITE, &f, now);
        assert_eq!(
            h.status(G, LITE, now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(next_pacific_midnight(now))
            })
        );
    }

    #[test]
    fn account_wide_quota_pauses_every_model() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.account_wide = true;
        h.record_failure(ProviderId::OpenAI, "gpt-transcribe", &f, now);
        assert!(!h.available(ProviderId::OpenAI, "gpt-4o-mini-transcribe", now));
        assert!(!h.available(ProviderId::OpenAI, "gpt-transcribe", now));
        // 非帳號層級只暫停該模型。
        h.record_failure(
            ProviderId::Groq,
            "whisper-large-v3",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        assert!(h.available(ProviderId::Groq, "whisper-large-v3-turbo", now));
    }

    #[test]
    fn rate_limited_ignores_retry_after_and_keeps_60s() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::RateLimited);
        f.retry_after = Some(std::time::Duration::from_secs(5));
        h.record_failure(ProviderId::Groq, "whisper-large-v3", &f, now);
        assert!(!h.available(
            ProviderId::Groq,
            "whisper-large-v3",
            now + Duration::seconds(59)
        ));
        assert!(h.available(
            ProviderId::Groq,
            "whisper-large-v3",
            now + Duration::seconds(60)
        ));
    }

    const G: ProviderId = ProviderId::Gemini;
    const FLASH: &str = "gemini-3.8-flash";
    const LITE: &str = "gemini-3.5-flash-lite";

    #[test]
    fn quota_pauses_until_reset_then_releases() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), now);
        let reset = next_pacific_midnight(now);
        assert!(!h.available(G, LITE, now));
        assert_eq!(
            h.status(G, LITE, now),
            Some(HealthStatus::QuotaExhausted { until: Some(reset) })
        );
        assert!(!h.available(G, LITE, reset - Duration::seconds(1)));
        // 時鐘直接跳過到期時間
        assert!(h.available(G, LITE, reset));
        assert_eq!(h.status(G, LITE, reset + Duration::hours(1)), None);
    }

    #[test]
    fn known_reset_time_is_kept_and_labelled_recovery() {
        let h = Health::new();
        let now = t(1, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(3 * 86_400));
        f.reset_known = true;
        h.record_failure(ProviderId::ElevenLabs, "scribe_v2", &f, now);
        assert!(h.pause_is_exact_reset(ProviderId::ElevenLabs, "scribe_v2", now));
        assert!(!h.available(ProviderId::ElevenLabs, "scribe_v2", now + Duration::days(2)));
        // 之後一筆沒查到重置時間的額度錯誤，不能把三天縮回一小時。
        h.record_failure(
            ProviderId::ElevenLabs,
            "scribe_v2",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        assert!(!h.available(
            ProviderId::ElevenLabs,
            "scribe_v2",
            now + Duration::hours(2)
        ));
        assert!(h.pause_is_exact_reset(ProviderId::ElevenLabs, "scribe_v2", now));
    }

    #[test]
    fn absurd_reported_reset_time_does_not_overflow() {
        // 服務回報的重置時間異常遙遠（加上現在會超出日期範圍）：不可 panic，改用一般的暫停規則。
        let h = Health::new();
        let now = t(1, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(1_000_000_000_000_000));
        f.reset_known = true;
        h.record_failure(ProviderId::ElevenLabs, "scribe_v2", &f, now);
        assert!(!h.available(ProviderId::ElevenLabs, "scribe_v2", now));
        assert!(h.available(
            ProviderId::ElevenLabs,
            "scribe_v2",
            now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS + 1)
        ));
    }

    #[test]
    fn expired_quota_pause_marks_the_next_try_as_a_probe() {
        let h = Health::new();
        let now = t(1, 0);
        h.record_failure(
            ProviderId::ElevenLabs,
            "scribe_v2",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        assert!(!h.quota_pause_expired(ProviderId::ElevenLabs, now + Duration::minutes(30)));
        assert!(h.quota_pause_expired(ProviderId::ElevenLabs, now + Duration::minutes(61)));
        assert!(!h.pause_is_exact_reset(ProviderId::ElevenLabs, "scribe_v2", now));
        h.record_success(ProviderId::ElevenLabs, "scribe_v2");
        assert!(!h.quota_pause_expired(ProviderId::ElevenLabs, now + Duration::minutes(61)));
    }

    #[test]
    fn clear_quota_lifts_only_quota_pauses() {
        let h = Health::new();
        let now = t(1, 0);
        h.record_failure(
            ProviderId::ElevenLabs,
            "scribe_v2",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        h.clear_quota(ProviderId::ElevenLabs);
        assert!(h.available(ProviderId::ElevenLabs, "scribe_v2", now));
        h.record_failure(
            ProviderId::ElevenLabs,
            "scribe_v2",
            &fail(FailureKind::Auth),
            now,
        );
        h.clear_quota(ProviderId::ElevenLabs);
        assert!(!h.available(ProviderId::ElevenLabs, "scribe_v2", now));
    }

    #[test]
    fn probe_after_provider_pauses_for_an_hour() {
        let h = Health::new();
        let now = t(1, 0);
        h.record_failure(
            ProviderId::ElevenLabs,
            "scribe_v2",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        assert!(!h.available(
            ProviderId::ElevenLabs,
            "scribe_v2",
            now + Duration::minutes(59)
        ));
        assert!(h.available(
            ProviderId::ElevenLabs,
            "scribe_v2",
            now + Duration::minutes(60)
        ));
    }

    #[test]
    fn rate_limited_escalates_on_third_within_ten_minutes() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 0));
        assert_eq!(h.status(G, LITE, t(10, 0)), Some(HealthStatus::Busy));
        // 60 秒後解除
        assert!(h.available(G, LITE, t(10, 1)));
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 4));
        assert_eq!(h.status(G, LITE, t(10, 4)), Some(HealthStatus::Busy));
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 9));
        // 第 3 次：仍是忙碌（不是額度用完），暫停拉長到 10 分鐘。
        assert_eq!(h.status(G, LITE, t(10, 9)), Some(HealthStatus::Busy));
        assert_eq!(h.status(G, LITE, t(10, 18)), Some(HealthStatus::Busy));
        assert!(h.available(G, LITE, t(10, 20)));

        // 間隔 11 分鐘：計數重來，不升級
        let h = Health::new();
        for m in [0, 11, 22] {
            h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, m));
            assert_eq!(h.status(G, LITE, t(10, m)), Some(HealthStatus::Busy));
        }
    }

    #[test]
    fn rate_limit_during_short_quota_pause_keeps_quota_status() {
        let h = Health::new();
        let now = t(12, 0);
        let mut q = fail(FailureKind::QuotaExhausted);
        q.retry_after = Some(std::time::Duration::from_secs(90));
        h.record_failure(ProviderId::Groq, "whisper-large-v3", &q, now);
        let later = now + Duration::seconds(80);
        for s in [0, 1, 2] {
            h.record_failure(
                ProviderId::Groq,
                "whisper-large-v3",
                &fail(FailureKind::RateLimited),
                later + Duration::seconds(s),
            );
        }
        assert!(matches!(
            h.status(
                ProviderId::Groq,
                "whisper-large-v3",
                later + Duration::seconds(3)
            ),
            Some(HealthStatus::QuotaExhausted { .. })
        ));
    }

    #[test]
    fn key_only_check_clears_auth_but_not_permission() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(G, LITE, &fail(FailureKind::Permission), now);
        h.clear_auth_attention(G);
        assert!(!h.available(G, LITE, now));
        h.clear_attention(G);
        assert!(h.available(G, LITE, now));
        h.record_failure(G, LITE, &fail(FailureKind::Auth), now);
        h.clear_auth_attention(G);
        assert!(h.available(G, LITE, now));
    }

    #[test]
    fn busy_pause_honors_longer_retry_after() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::RateLimited);
        f.retry_after = Some(std::time::Duration::from_secs(120));
        h.record_failure(G, LITE, &f, now);
        assert!(!h.available(G, LITE, now + Duration::seconds(61)));
        assert!(h.available(G, LITE, now + Duration::seconds(121)));
        // 異常大的值不超過 1 小時。
        f.retry_after = Some(std::time::Duration::from_secs(999_999));
        h.record_failure(G, LITE, &f, now + Duration::seconds(200));
        assert!(h.available(G, LITE, now + Duration::seconds(200 + 3_601)));
    }

    #[test]
    fn success_resets_rate_limit_count() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 0));
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 2));
        h.record_success(G, LITE);
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 4));
        assert_eq!(h.status(G, LITE, t(10, 4)), Some(HealthStatus::Busy));
    }

    #[test]
    fn auth_blocks_all_models_until_cleared() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::Auth), t(10, 0));
        let way_later = t(10, 0) + Duration::days(30);
        assert!(!h.available(G, FLASH, way_later));
        assert!(!h.available(G, LITE, way_later));
        assert_eq!(
            h.status(G, FLASH, way_later),
            Some(HealthStatus::NeedsAttention(FailureKind::Auth))
        );
        assert!(h.available(ProviderId::ElevenLabs, "scribe_v2", t(10, 0)));
        h.clear_provider(G);
        assert!(h.available(G, FLASH, t(10, 0)));
        assert!(h.available(G, LITE, t(10, 0)));
    }

    #[test]
    fn permission_needs_attention() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::Permission), t(10, 0));
        assert_eq!(
            h.status(G, FLASH, t(10, 0)),
            Some(HealthStatus::NeedsAttention(FailureKind::Permission))
        );
    }

    #[test]
    fn changing_model_clears_only_permission_attention() {
        // 換模型＝使用者動了設定：模型無法使用而起的「需要處理」解除；金鑰無效不因換模型解除。
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::Permission), t(10, 0));
        h.clear_permission_attention(G);
        assert!(h.available(G, FLASH, t(10, 0)));
        h.record_failure(G, LITE, &fail(FailureKind::Auth), t(10, 0));
        h.clear_permission_attention(G);
        assert_eq!(
            h.status(G, FLASH, t(10, 0)),
            Some(HealthStatus::NeedsAttention(FailureKind::Auth))
        );
    }

    #[test]
    fn model_scoped_pause_leaves_other_model_available() {
        let h = Health::new();
        h.record_failure(G, FLASH, &fail(FailureKind::QuotaExhausted), t(10, 0));
        assert!(!h.available(G, FLASH, t(10, 0)));
        assert!(h.available(G, LITE, t(10, 0)));
    }

    #[test]
    fn notice_is_given_once_per_pause() {
        let h = Health::new();
        assert!(!h.take_notice(G, LITE, t(10, 0)));
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), t(10, 0));
        assert!(h.take_notice(G, LITE, t(10, 0)));
        assert!(!h.take_notice(G, LITE, t(10, 0)));
        // 新的一段暫停再通知一次
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), t(10, 5));
        assert!(h.take_notice(G, LITE, t(10, 5)));
        // Auth 的通知對該服務所有模型只一次
        h.record_failure(G, FLASH, &fail(FailureKind::Auth), t(10, 6));
        assert!(h.take_notice(G, FLASH, t(10, 6)));
        assert!(!h.take_notice(G, FLASH, t(10, 6)));
    }

    #[test]
    fn rate_limited_does_not_shorten_longer_pause() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), t(12, 0));
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(12, 1));
        let reset = next_pacific_midnight(t(12, 0));
        assert_eq!(
            h.status(G, LITE, t(12, 3)),
            Some(HealthStatus::QuotaExhausted { until: Some(reset) })
        );
        assert!(!h.available(G, LITE, t(12, 3)));
        // 短暫停被較晚的 Busy 延長時，同一段暫停不再通知
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 0));
        assert!(h.take_notice(G, LITE, t(10, 0)));
        h.record_failure(
            G,
            LITE,
            &fail(FailureKind::RateLimited),
            t(10, 0) + Duration::seconds(30),
        );
        assert_eq!(h.status(G, LITE, t(10, 1)), Some(HealthStatus::Busy));
        assert!(!h.take_notice(G, LITE, t(10, 1)));
    }

    #[test]
    fn rate_limited_escalation_still_counts_under_longer_pause() {
        // 先有一段 Busy 期間又收到兩次 RateLimited：第 3 次照樣升級
        let h = Health::new();
        for s in [0, 10, 20] {
            h.record_failure(
                G,
                LITE,
                &fail(FailureKind::RateLimited),
                t(10, 0) + Duration::seconds(s),
            );
        }
        assert_eq!(h.status(G, LITE, t(10, 9)), Some(HealthStatus::Busy));
        assert!(h.available(G, LITE, t(10, 11)));
    }

    #[test]
    fn quota_without_reset_pauses_one_hour() {
        let h = Health::new();
        let now = t(10, 0);
        h.record_failure(
            ProviderId::Local,
            "x",
            &fail(FailureKind::QuotaExhausted),
            now,
        );
        assert_eq!(
            h.status(ProviderId::Local, "x", now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(now + Duration::hours(1))
            })
        );
        assert!(!h.available(ProviderId::Local, "x", now + Duration::minutes(59)));
        assert!(h.available(ProviderId::Local, "x", now + Duration::minutes(60)));
    }

    #[test]
    fn notice_only_for_active_pause() {
        let h = Health::new();
        h.record_failure(G, LITE, &fail(FailureKind::RateLimited), t(10, 0));
        // 60 秒暫停已過期：不再通知
        assert!(!h.take_notice(G, LITE, t(10, 2)));
        assert!(h.take_notice(G, LITE, t(10, 0)));
    }

    #[test]
    fn transient_and_rejected_do_not_pause() {
        let h = Health::new();
        for k in [
            FailureKind::Transient,
            FailureKind::Timeout,
            FailureKind::Rejected,
            FailureKind::Cancelled,
        ] {
            h.record_failure(G, LITE, &fail(k), t(10, 0));
            assert!(h.available(G, LITE, t(10, 0)), "{k:?}");
            assert_eq!(h.status(G, LITE, t(10, 0)), None);
        }
    }

    #[test]
    fn success_clears_stale_attention_pause() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(G, LITE, &fail(FailureKind::Auth), now);
        assert!(h.status(G, LITE, now).is_some());
        h.record_success(G, LITE);
        assert_eq!(h.status(G, LITE, now), None);
    }

    #[test]
    fn clear_attention_keeps_quota_pause() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(G, LITE, &fail(FailureKind::Permission), now);
        h.clear_attention(G);
        assert_eq!(h.status(G, LITE, now), None);
        h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), now);
        h.clear_attention(G);
        assert!(matches!(
            h.status(G, LITE, now),
            Some(HealthStatus::QuotaExhausted { .. })
        ));
    }

    #[test]
    fn success_on_one_model_keeps_other_model_quota_pause() {
        let h = Health::new();
        let now = t(12, 0);
        let (a, b) = ("whisper-large-v3", "whisper-large-v3-turbo");
        h.record_failure(ProviderId::Groq, b, &fail(FailureKind::QuotaExhausted), now);
        h.record_success(ProviderId::Groq, a);
        assert!(!h.available(ProviderId::Groq, b, now));
    }

    #[test]
    fn success_clears_account_wide_quota_pause_from_any_model() {
        let h = Health::new();
        let now = t(12, 0);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.account_wide = true;
        h.record_failure(ProviderId::OpenAI, "gpt-transcribe", &f, now);
        assert!(!h.available(ProviderId::OpenAI, "gpt-4o-mini-transcribe", now));
        h.record_success(ProviderId::OpenAI, "gpt-4o-mini-transcribe");
        assert!(h.available(ProviderId::OpenAI, "gpt-transcribe", now));
    }

    const EL: ProviderId = ProviderId::ElevenLabs;
    const SCRIBE: &str = "scribe_v2";

    fn el_until(h: &Health, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match h.status(EL, SCRIBE, now) {
            Some(HealthStatus::QuotaExhausted { until }) => until,
            other => panic!("expected quota pause, got {other:?}"),
        }
    }

    #[test]
    fn repeated_quota_failures_double_the_pause_up_to_a_day() {
        let h = Health::new();
        let mut now = t(0, 0);
        let mut pauses = Vec::new();
        for _ in 0..7 {
            h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
            let until = el_until(&h, now).unwrap();
            pauses.push((until - now).num_hours());
            // 暫停結束後下一次聽寫又被拒。
            now = until;
        }
        assert_eq!(pauses, vec![1, 2, 4, 8, 16, 24, 24]);
        // 一次成功就歸零，下次額度用完從 1 小時重新開始。
        h.record_success(EL, SCRIBE);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        assert_eq!((el_until(&h, now).unwrap() - now).num_hours(), 1);
        // 改設定（換金鑰、重新啟用）也歸零。
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        h.clear_provider(EL);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        assert_eq!((el_until(&h, now).unwrap() - now).num_hours(), 1);
    }

    #[test]
    fn daily_reset_does_not_grow_with_strikes() {
        let h = Health::new();
        let now = t(12, 0);
        for _ in 0..3 {
            h.record_failure(G, LITE, &fail(FailureKind::QuotaExhausted), now);
        }
        assert_eq!(
            h.status(G, LITE, now),
            Some(HealthStatus::QuotaExhausted {
                until: Some(next_pacific_midnight(now))
            })
        );
    }

    fn temp_store(name: &str) -> PathBuf {
        crate::test_support::unique_temp_path(&format!("shuotype-health-{name}"))
            .join("stt_health.json")
    }

    #[test]
    fn quota_pauses_survive_restart_but_busy_does_not() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_store("restart");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        h.record_failure(
            ProviderId::Groq,
            "whisper-large-v3",
            &fail(FailureKind::RateLimited),
            now,
        );
        assert!(h.take_notice(EL, SCRIBE, now));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let reopened = Health::persistent(path.clone(), now);
        assert_eq!(el_until(&reopened, now), el_until(&h, now));
        assert!(
            !reopened.take_notice(EL, SCRIBE, now),
            "已通知過的暫停重開後不再通知"
        );
        assert!(reopened.available(ProviderId::Groq, "whisper-large-v3", now));
        // 暫停過期後仍記得連續次數：再被拒一次就是第 3 次（4 小時）。
        let later = el_until(&h, now).unwrap();
        let after = Health::persistent(path.clone(), later);
        assert!(after.available(EL, SCRIBE, later));
        after.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), later);
        assert_eq!((el_until(&after, later).unwrap() - later).num_hours(), 4);
        // 成功後檔案裡不再有這家。
        after.record_success(EL, SCRIBE);
        let fresh = Health::persistent(path.clone(), later);
        fresh.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), later);
        assert_eq!((el_until(&fresh, later).unwrap() - later).num_hours(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unreadable_store_starts_empty() {
        let path = temp_store("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{not json").unwrap();
        let h = Health::persistent(path.clone(), t(12, 0));
        assert!(h.available(EL, SCRIBE, t(12, 0)));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn snap(remaining: f64, resets_at: Option<DateTime<Utc>>) -> QuotaSnapshot {
        QuotaSnapshot {
            remaining,
            limit: Some(10_000.0),
            unit: super::super::quota::QuotaUnit::Credits,
            resets_at,
            overage: false,
        }
    }

    #[test]
    fn exhausted_snapshot_pauses_until_the_real_reset() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        assert!(h.take_notice(EL, SCRIBE, now));
        let reset = now + Duration::days(6);
        let generation = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        assert!(
            h.begin_quota_fetch(EL, now, Duration::zero()).is_none(),
            "同一家同時只查一次"
        );
        h.finish_quota_fetch(EL, generation, Ok(snap(0.0, Some(reset))), now);
        assert_eq!(el_until(&h, now), Some(reset));
        assert!(!h.take_notice(EL, SCRIBE, now), "同一段暫停不重複通知");
        // 重置一到就能用，不必等逐次加倍的猜測。
        assert!(h.available(EL, SCRIBE, reset));
        // 10 分鐘內不重查。
        assert!(h
            .begin_quota_fetch(EL, now + Duration::minutes(5), Duration::minutes(10))
            .is_none());
        assert!(h
            .begin_quota_fetch(EL, now + Duration::minutes(11), Duration::minutes(10))
            .is_some());
    }

    #[test]
    fn snapshot_with_credits_left_keeps_the_failure_pause() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let before = el_until(&h, now);
        // 剩的點數可能不夠這段錄音：不解除暫停。
        h.finish_quota_fetch(EL, 0, Ok(snap(120.0, Some(now + Duration::days(6)))), now);
        assert_eq!(el_until(&h, now), before);
        // 沒有失敗紀錄時，查到方案點數用完也不暫停：允許超額計費的帳號仍可辨識。
        let fresh = Health::new();
        fresh.finish_quota_fetch(EL, 0, Ok(snap(0.0, Some(now + Duration::days(2)))), now);
        assert!(fresh.available(EL, SCRIBE, now));
        // 查詢失敗（沒權限）不動暫停，只記原因。
        let other = Health::new();
        other.finish_quota_fetch(EL, 0, Err(QuotaError::NoPermission), now);
        assert!(other.available(EL, SCRIBE, now));
        assert_eq!(
            other.quota_state(EL).map(|q| q.result),
            Some(Err(QuotaError::NoPermission))
        );
    }

    #[test]
    fn late_snapshot_does_not_revive_a_pause_cleared_by_success() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let generation = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        // 查詢途中一次短句辨識成功。
        h.record_success(EL, SCRIBE);
        h.finish_quota_fetch(
            EL,
            generation,
            Ok(snap(0.0, Some(now + Duration::days(3)))),
            now,
        );
        assert!(h.available(EL, SCRIBE, now));
    }

    #[test]
    fn forced_retry_keeps_the_known_reset() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let reset = now + Duration::minutes(5);
        h.finish_quota_fetch(EL, 0, Ok(snap(0.0, Some(reset))), now);
        // 本機未就緒、全部暫停時硬試一次又被拒：仍以查到的重置時間為準。
        h.record_failure(
            EL,
            SCRIBE,
            &fail(FailureKind::QuotaExhausted),
            now + Duration::minutes(1),
        );
        assert_eq!(el_until(&h, now), Some(reset));
        assert!(h.available(EL, SCRIBE, reset));
        // 重置後再被拒，才回到逐次加倍（已是第 3 次：4 小時）。
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), reset);
        assert_eq!((el_until(&h, reset).unwrap() - reset).num_hours(), 4);
    }

    #[test]
    fn exact_reset_survives_restart_and_far_future_is_capped() {
        let path = temp_store("exact");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let reset = now + Duration::days(20);
        h.finish_quota_fetch(EL, 0, Ok(snap(0.0, Some(reset))), now);
        let reopened = Health::persistent(path.clone(), now);
        assert_eq!(el_until(&reopened, now), Some(reset));
        // 重開後硬試被拒，仍保留確切重置時間。
        reopened.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        assert_eq!(el_until(&reopened, now), Some(reset));
        // 手改成 2099 年：載入時截到 40 天內。
        let far = SavedFile {
            version: SAVED_VERSION,
            quota: vec![SavedPause {
                provider: "groq".into(),
                model: "whisper-large-v3".into(),
                until: Some(4_070_908_800),
                strikes: 1,
                noticed: false,
                exact: false,
                remaining: None,
            }],
        };
        std::fs::write(&path, serde_json::to_vec(&far).unwrap()).unwrap();
        let capped = Health::persistent(path.clone(), now);
        let until = match capped.status(ProviderId::Groq, "whisper-large-v3", now) {
            Some(HealthStatus::QuotaExhausted { until }) => until.unwrap(),
            other => panic!("{other:?}"),
        };
        assert!(until <= now + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn auth_replacing_a_saved_quota_pause_is_saved() {
        let path = temp_store("auth");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.account_wide = true;
        h.record_failure(ProviderId::OpenAI, "gpt-transcribe", &f, now);
        h.record_failure(
            ProviderId::OpenAI,
            "gpt-transcribe",
            &fail(FailureKind::Auth),
            now,
        );
        let reopened = Health::persistent(path.clone(), now);
        assert!(reopened.available(ProviderId::OpenAI, "gpt-transcribe", now));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn far_future_cap_does_not_move_on_each_restart() {
        let path = temp_store("cap");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let day0 = t(12, 0);
        let far = SavedFile {
            version: SAVED_VERSION,
            quota: vec![SavedPause {
                provider: "groq".into(),
                model: "whisper-large-v3".into(),
                until: Some(4_070_908_800),
                strikes: 1,
                noticed: false,
                exact: false,
                remaining: None,
            }],
        };
        std::fs::write(&path, serde_json::to_vec(&far).unwrap()).unwrap();
        let until_at = |now| match Health::persistent(path.clone(), now).status(
            ProviderId::Groq,
            "whisper-large-v3",
            now,
        ) {
            Some(HealthStatus::QuotaExhausted { until }) => until,
            other => panic!("{other:?}"),
        };
        let first = until_at(day0).unwrap();
        assert_eq!(first, day0 + Duration::days(MAX_SNAPSHOT_PAUSE_DAYS));
        // 第 39 天重開：期限不往後移。
        assert_eq!(until_at(day0 + Duration::days(39)), Some(first));
        // 第 41 天：已過期，可以再試。
        assert!(
            Health::persistent(path.clone(), day0 + Duration::days(41)).available(
                ProviderId::Groq,
                "whisper-large-v3",
                day0 + Duration::days(41)
            )
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn known_reset_from_settings_lookup_applies_to_the_next_rejection() {
        let h = Health::new();
        let now = t(12, 0);
        // 設定頁先查到 0 點、30 分鐘後重置：沒有暫停（允許超額的帳號仍可用）。
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        let reset = now + Duration::minutes(30);
        h.finish_quota_fetch(EL, g, Ok(snap(0.0, Some(reset))), now);
        assert!(h.available(EL, SCRIBE, now));
        // 10 秒後真的被拒：暫停到查到的重置時間，不是猜的 1 小時。
        let later = now + Duration::seconds(10);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), later);
        assert_eq!(el_until(&h, later), Some(reset));
        assert!(h.pause_is_exact_reset(EL, SCRIBE, later));
        // 換金鑰清掉快取後，舊查詢結果不再套用。
        h.clear_provider(EL);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), later);
        assert_eq!((el_until(&h, later).unwrap() - later).num_hours(), 1);
        assert!(!h.pause_is_exact_reset(EL, SCRIBE, later));
    }

    #[test]
    fn exact_reset_flag_survives_restart_and_failed_lookup() {
        let path = temp_store("exactflag");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(0.0, Some(now + Duration::days(3)))), now);
        // 之後一次查詢失敗：仍知道是確切重置時間。
        let g = h
            .begin_quota_fetch(EL, now + Duration::minutes(20), Duration::zero())
            .unwrap();
        h.finish_quota_fetch(EL, g, Err(QuotaError::Unavailable), now);
        assert!(h.pause_is_exact_reset(EL, SCRIBE, now));
        // 重開 App（額度快取是空的）也一樣。
        let reopened = Health::persistent(path.clone(), now);
        assert!(reopened.quota_state(EL).is_none());
        assert!(reopened.pause_is_exact_reset(EL, SCRIBE, now));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rate_limit_extending_a_quota_pause_survives_restart() {
        let path = temp_store("ratequota");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(90));
        h.record_failure(EL, SCRIBE, &f, now);
        // 第 80 秒硬試收到限流：暫停延到第 140 秒。
        let at80 = now + Duration::seconds(80);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::RateLimited), at80);
        let at100 = now + Duration::seconds(100);
        let reopened = Health::persistent(path.clone(), at100);
        assert!(!reopened.available(EL, SCRIBE, at100));
        assert!(reopened.available(EL, SCRIBE, now + Duration::seconds(141)));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn settings_lookup_with_more_credit_releases_the_pause() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        // 被拒後查到只剩 50 點（不夠這段錄音）。
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(50.0, None)), now);
        assert!(!h.available(EL, SCRIBE, now));
        // 之後打開設定頁仍是 50 點：不解除，免得每次聽寫都白送一次。
        let later = now + Duration::minutes(15);
        let g = h.begin_quota_fetch(EL, later, Duration::zero()).unwrap();
        h.finish_settings_quota_fetch(EL, g, Ok(snap(50.0, None)), later);
        assert!(!h.available(EL, SCRIBE, later));
        // 使用者加購後打開設定頁：剩餘變多，下一次聽寫直接再試。
        let g = h.begin_quota_fetch(EL, later, Duration::zero()).unwrap();
        h.finish_settings_quota_fetch(EL, g, Ok(snap(30_000.0, None)), later);
        assert!(h.available(EL, SCRIBE, later));
        // 連續次數保留：萬一還是被拒，暫停加倍（第 2 次：2 小時）。
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), later);
        assert_eq!((el_until(&h, later).unwrap() - later).num_hours(), 2);
    }

    #[test]
    fn failed_lookup_keeps_the_last_good_value_for_comparison() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(50.0, None)), now);
        // 中間一次查詢失敗，不能把上次成功的 50 點蓋掉。
        let later = now + Duration::minutes(15);
        let g = h.begin_quota_fetch(EL, later, Duration::zero()).unwrap();
        h.finish_settings_quota_fetch(EL, g, Err(QuotaError::NoPermission), later);
        // 儲值後查到更多：要能和 50 點比較而解除。
        let g = h.begin_quota_fetch(EL, later, Duration::zero()).unwrap();
        h.finish_settings_quota_fetch(EL, g, Ok(snap(30_000.0, None)), later);
        assert!(h.available(EL, SCRIBE, later));
    }

    #[test]
    fn observed_remaining_while_paused_survives_restart() {
        let path = temp_store("baseline");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(50.0, None)), now);
        // 重開後第一次查到同樣的 50 點：不解除。
        let later = now + Duration::minutes(10);
        let reopened = Health::persistent(path.clone(), later);
        let g = reopened
            .begin_quota_fetch(EL, later, Duration::zero())
            .unwrap();
        reopened.finish_settings_quota_fetch(EL, g, Ok(snap(50.0, None)), later);
        assert!(!reopened.available(EL, SCRIBE, later));
        // 再重開一次、第一次就查到儲值後的數字：和存下的 50 點比較而解除。
        let again = Health::persistent(path.clone(), later);
        let g = again
            .begin_quota_fetch(EL, later, Duration::zero())
            .unwrap();
        again.finish_settings_quota_fetch(EL, g, Ok(snap(30_000.0, None)), later);
        assert!(again.available(EL, SCRIBE, later));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn settings_lookup_after_restart_does_not_release_without_a_previous_value() {
        let path = temp_store("restartsettings");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        // 重開 App：額度快取是空的，第一次打開設定頁查到少量剩餘。
        let later = now + Duration::minutes(10);
        let reopened = Health::persistent(path.clone(), later);
        let g = reopened
            .begin_quota_fetch(EL, later, Duration::zero())
            .unwrap();
        reopened.finish_settings_quota_fetch(EL, g, Ok(snap(50.0, None)), later);
        assert!(!reopened.available(EL, SCRIBE, later));
        // 之後再打開設定頁、剩餘真的變多才解除。
        let g = reopened
            .begin_quota_fetch(EL, later, Duration::zero())
            .unwrap();
        reopened.finish_settings_quota_fetch(EL, g, Ok(snap(30_000.0, None)), later);
        assert!(reopened.available(EL, SCRIBE, later));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rate_limit_after_an_expired_quota_pause_keeps_the_probe() {
        let path = temp_store("rateexpired");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        // 一小時暫停到期後，試探時收到限流。
        let probe = now + Duration::minutes(61);
        assert!(h.quota_pause_expired(EL, probe));
        h.record_failure(EL, SCRIBE, &fail(FailureKind::RateLimited), probe);
        assert!(!h.available(EL, SCRIBE, probe));
        // 限流結束後仍是試探（先查方案用量才送音訊）。
        let after = probe + Duration::minutes(2);
        assert!(h.available(EL, SCRIBE, after));
        assert!(h.quota_pause_expired(EL, after));
        // 限流期間重開 App：用存檔裡延長後的期限，不會提早送出。
        let reopened = Health::persistent(path.clone(), probe + Duration::seconds(30));
        assert!(!reopened.available(EL, SCRIBE, probe + Duration::seconds(30)));
        assert!(reopened.quota_pause_expired(EL, after));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn failure_triggered_lookup_never_releases_the_pause() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(30_000.0, None)), now);
        assert!(!h.available(EL, SCRIBE, now));
    }

    #[test]
    fn exact_label_follows_the_entry_that_is_shown() {
        let h = Health::new();
        let now = t(12, 0);
        // 模型層級：查到確切重置。
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(0.0, Some(now + Duration::days(3)))), now);
        assert!(h.pause_is_exact_reset(EL, SCRIBE, now));
        // 帳號層級又有一筆猜測的暫停：`status()` 顯示這筆，標籤也要跟著是猜測。
        {
            let mut map = h.lock();
            let e = map.entry((EL, ALL_MODELS.to_string())).or_default();
            e.pause = Some(Pause {
                status: HealthStatus::QuotaExhausted {
                    until: Some(now + Duration::hours(1)),
                },
                until: Some(now + Duration::hours(1)),
                noticed: false,
            });
        }
        assert!(!h.pause_is_exact_reset(EL, SCRIBE, now));
    }

    #[test]
    fn pause_that_expired_while_closed_still_marks_the_next_try_as_a_probe() {
        let path = temp_store("probe");
        let now = t(12, 0);
        let h = Health::persistent(path.clone(), now);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        // 一小時暫停在 App 關著時到期；兩小時後重開。
        let later = now + Duration::hours(2);
        let reopened = Health::persistent(path.clone(), later);
        assert!(reopened.available(EL, SCRIBE, later));
        assert!(reopened.quota_pause_expired(EL, later));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rejection_after_an_expired_exact_pause_notifies_again() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        let reset = now + Duration::hours(3);
        h.finish_quota_fetch(EL, g, Ok(snap(0.0, Some(reset))), now);
        assert!(h.take_notice(EL, SCRIBE, now));
        // 到期後試探又被拒，回報新的重置時間：是新的一段暫停，要再提示一次。
        let mut f = fail(FailureKind::QuotaExhausted);
        f.retry_after = Some(std::time::Duration::from_secs(86_400));
        f.reset_known = true;
        let after = reset + Duration::minutes(1);
        h.record_failure(EL, SCRIBE, &f, after);
        assert!(h.take_notice(EL, SCRIBE, after));
    }

    #[test]
    fn clearing_quota_drops_an_old_exhausted_lookup() {
        let h = Health::new();
        let now = t(12, 0);
        let g = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        h.finish_quota_fetch(EL, g, Ok(snap(0.0, Some(now + Duration::days(20)))), now);
        // 連線測試查到已恢復（使用者加購）。
        h.clear_quota(EL);
        assert!(h.quota_state(EL).is_none());
        // 之後一次被拒（剩的不夠長錄音）：照猜測的一小時，不拿舊結果暫停 20 天。
        h.record_failure(EL, SCRIBE, &fail(FailureKind::QuotaExhausted), now);
        assert_eq!((el_until(&h, now).unwrap() - now).num_hours(), 1);
    }

    #[test]
    fn snapshot_does_not_override_needs_attention() {
        let h = Health::new();
        let now = t(12, 0);
        h.record_failure(EL, SCRIBE, &fail(FailureKind::Auth), now);
        h.finish_quota_fetch(EL, 0, Ok(snap(0.0, Some(now + Duration::days(2)))), now);
        assert_eq!(
            h.status(EL, SCRIBE, now),
            Some(HealthStatus::NeedsAttention(FailureKind::Auth))
        );
    }

    #[test]
    fn result_from_before_a_key_change_is_dropped() {
        let h = Health::new();
        let now = t(12, 0);
        let old = h.begin_quota_fetch(EL, now, Duration::zero()).unwrap();
        // 查詢還在路上時使用者換了金鑰。
        h.clear_provider(EL);
        h.finish_quota_fetch(EL, old, Ok(snap(0.0, Some(now + Duration::days(3)))), now);
        assert!(h.available(EL, SCRIBE, now));
        assert_eq!(h.quota_state(EL), None);
        // 新金鑰可以馬上查。
        assert!(h
            .begin_quota_fetch(EL, now, Duration::minutes(10))
            .is_some());
    }
}
