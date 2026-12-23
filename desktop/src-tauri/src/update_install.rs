//! App 內更新：使用者按下「更新」後才連線下載新版、驗證更新簽章、替換 App 並重新啟動。
//!
//! 只有發布流程編出的版本才啟用：建置時合併 `tauri.release.conf.json`，設定裡才有
//! `plugins.updater`（更新公鑰與更新資訊網址）。開發版與自行建置的版本沒有這段設定，
//! 維持「打開下載頁」，也不會被官方版本覆蓋。
//! 「有沒有新版」每天最多查一次（時間與結果由 `updates.rs` 保存），這裡不會自己連網。
//! 查詢與安裝讀同一份 latest.json，提示的版本就是會裝到的版本。
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime, Url};
use tauri_plugin_updater::{UpdaterBuilder, UpdaterExt};

use crate::updates;

/// 前端訂閱的進度事件。
pub const EVENT: &str = "update-install";

/// 讀更新資訊的逾時。下載另外給比較長的時間，慢速網路也下得完。
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// 安裝完成後等聽寫結束再重新啟動；超過這個時間就直接重啟。
const IDLE_WAIT: Duration = Duration::from_secs(5 * 60);

/// 發布前預演用的環境變數：把更新來源指到本 repo 某一版 Release 的 latest.json，
/// 在公開給所有人之前先用同一份檔案實際更新一次。更新檔仍要通過同一把公鑰的簽章驗證。
pub const FEED_ENV: &str = "SHUOTYPE_UPDATE_FEED";

static INSTALLING: AtomicBool = AtomicBool::new(false);

/// 預演網址只接受本 repo 的 Release 附檔 `latest.json`，其餘一律忽略。
pub fn rehearsal_feed(repo: &str, value: &str) -> Option<Url> {
    let rest = value.strip_prefix(&format!("https://github.com/{repo}/releases/download/"))?;
    let (tag, file) = rest.split_once('/')?;
    let tag_ok = !tag.is_empty()
        && !tag.contains("..")
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    if !tag_ok || file != "latest.json" {
        return None;
    }
    Url::parse(value).ok()
}

fn updater<R: Runtime>(
    app: &AppHandle<R>,
    timeout: Duration,
) -> tauri_plugin_updater::Result<UpdaterBuilder> {
    let builder = app.updater_builder().timeout(timeout);
    match std::env::var(FEED_ENV)
        .ok()
        .and_then(|value| rehearsal_feed(updates::REPO, &value))
    {
        Some(feed) => {
            tracing::info!("update feed overridden for a release rehearsal");
            builder.endpoints(vec![feed])
        }
        None => Ok(builder),
    }
}

/// 向更新來源查目前公開的最新版（不論是否比現在新，由呼叫端比較）。
/// 來源還沒有任何版本（404）回 Ok(None)，與查 GitHub API 時 repo 沒有正式版一致。
pub async fn feed_latest<R: Runtime>(
    app: &AppHandle<R>,
) -> anyhow::Result<Option<updates::Release>> {
    use tauri_plugin_updater::Error;
    let checked = async {
        updater(app, CHECK_TIMEOUT)?
            .version_comparator(|_, _| true)
            .build()?
            .check()
            .await
    }
    .await;
    match checked {
        Ok(Some(update)) => Ok(
            updates::parse_version(&update.version).map(|_| updates::Release {
                url: updates::release_page(&update.version),
                version: update.version,
            }),
        ),
        Ok(None) | Err(Error::ReleaseNotFound) => Ok(None),
        Err(Error::Reqwest(_) | Error::Network(_)) => anyhow::bail!("連不上 GitHub"),
        Err(_) => anyhow::bail!("讀不到更新資訊"),
    }
}

/// 這個版本有沒有 App 內更新。
pub fn configured(config: &tauri::Config) -> bool {
    config.plugins.0.contains_key("updater")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Progress {
    Checking,
    Downloading {
        downloaded: u64,
        total: Option<u64>,
    },
    Installing,
    /// 新版已就位，等進行中的聽寫結束。
    Waiting,
    Restarting,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstallError {
    pub code: &'static str,
    pub message: String,
}

impl InstallError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// 下載進度：整數百分比有變才通知前端；伺服器沒給總長度時每 512 KiB 通知一次。
#[derive(Default)]
struct Meter {
    downloaded: u64,
    last_step: Option<u64>,
}

impl Meter {
    fn add(&mut self, chunk: usize, total: Option<u64>) -> Option<Progress> {
        self.downloaded = self.downloaded.saturating_add(chunk as u64);
        let step = match total {
            Some(total) if total > 0 => self.downloaded.min(total) * 100 / total,
            _ => self.downloaded / (512 * 1024),
        };
        if self.last_step == Some(step) {
            return None;
        }
        self.last_step = Some(step);
        Some(Progress::Downloading {
            downloaded: self.downloaded,
            total,
        })
    }
}

/// App 不在可以就地替換的位置時回傳說明。
/// 剛下載、還沒搬動過的 App 會被 macOS 放到唯讀的隨機路徑執行（App Translocation），
/// 直接從 dmg 打開也是唯讀磁碟；這兩種情況都換不掉自己。
pub fn location_problem(exe: &Path) -> Option<&'static str> {
    let translocated = exe
        .components()
        .any(|part| part.as_os_str() == "AppTranslocation");
    if translocated || read_only_volume(exe) {
        return Some("請先結束 ShuoType，把它拖進「應用程式」資料夾，再從那裡打開後更新。");
    }
    None
}

#[cfg(unix)]
fn read_only_volume(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: path 是以 NUL 結尾的有效 C 字串；statfs 成功才讀取它填好的結構。
    let flags = unsafe {
        if libc::statfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return false;
        }
        stat.assume_init().f_flags
    };
    flags as u64 & libc::MNT_RDONLY as u64 != 0
}

#[cfg(not(unix))]
fn read_only_volume(_path: &Path) -> bool {
    false
}

fn classify(error: &tauri_plugin_updater::Error) -> InstallError {
    use tauri_plugin_updater::Error;
    match error {
        Error::Reqwest(_) | Error::Network(_) => InstallError::new(
            "network",
            "連不上 GitHub，或下載中斷。請稍後再試，也可以到下載頁手動下載。",
        ),
        Error::ReleaseNotFound | Error::Serialization(_) => {
            InstallError::new("feed", "讀不到這一版的更新資訊。請到下載頁手動下載。")
        }
        Error::TargetNotFound(_)
        | Error::TargetsNotFound(_)
        | Error::UnsupportedArch
        | Error::UnsupportedOs => InstallError::new(
            "unsupported",
            "這一版沒有提供適用這台 Mac 的更新檔。請到下載頁查看。",
        ),
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => InstallError::new(
            "signature",
            "下載的檔案沒有通過簽章驗證，已經捨棄，App 沒有變動。請到下載頁手動下載。",
        ),
        Error::AuthenticationFailed => InstallError::new(
            "permission",
            "沒有取得替換 App 的權限，更新已取消，App 沒有變動。",
        ),
        Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => InstallError::new(
            "permission",
            "沒有取得替換 App 的權限，更新已取消，App 沒有變動。",
        ),
        _ => InstallError::new(
            "failed",
            "更新沒有完成。請稍後再試，也可以到下載頁手動下載。",
        ),
    }
}

fn emit<R: Runtime>(app: &AppHandle<R>, progress: Progress) {
    let _ = app.emit(EVENT, progress);
}

/// 下載並安裝最新版，成功後要求重新啟動（走 `RunEvent::ExitRequested` 的安全收尾）。
/// `busy` 回傳目前不適合更新的原因（聽寫中、模型下載中）；`idle` 表示沒有進行中的聽寫。
pub async fn run<R: Runtime>(
    app: AppHandle<R>,
    busy: impl Fn() -> Option<&'static str>,
    idle: impl Fn() -> bool,
) -> Result<(), InstallError> {
    if !configured(app.config()) {
        return Err(InstallError::new(
            "unavailable",
            "這個版本不支援 App 內更新，請到下載頁下載新版。",
        ));
    }
    if let Some(reason) = busy() {
        return Err(InstallError::new("busy", reason));
    }
    if let Some(reason) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(location_problem)
    {
        return Err(InstallError::new("location", reason));
    }
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err(InstallError::new("in_progress", "更新已經在進行中。"));
    }
    if let Err(error) = download_and_install(&app).await {
        INSTALLING.store(false, Ordering::SeqCst);
        tracing::warn!(code = error.code, "app update did not finish");
        return Err(error);
    }
    tracing::info!("app update installed; restarting when idle");
    // 新版已經在磁碟上。聽寫進行到一半就等它結束，不打斷使用者。
    let deadline = Instant::now() + IDLE_WAIT;
    if !idle() {
        emit(&app, Progress::Waiting);
        while !idle() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    emit(&app, Progress::Restarting);
    app.request_restart();
    Ok(())
}

async fn download_and_install<R: Runtime>(app: &AppHandle<R>) -> Result<(), InstallError> {
    emit(app, Progress::Checking);
    let updater = updater(app, CHECK_TIMEOUT)
        .and_then(UpdaterBuilder::build)
        .map_err(|error| classify(&error))?;
    let mut update = updater
        .check()
        .await
        .map_err(|error| classify(&error))?
        .ok_or_else(|| InstallError::new("no_update", "目前沒有可以安裝的新版。"))?;
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut meter = Meter::default();
    update
        .download_and_install(
            |chunk, total| {
                if let Some(progress) = meter.add(chunk, total) {
                    emit(app, progress);
                }
            },
            || emit(app, Progress::Installing),
        )
        .await
        .map_err(|error| classify(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_updater::Error;

    #[test]
    fn progress_reports_each_percent_once() {
        let mut meter = Meter::default();
        let total = Some(1_000);
        assert_eq!(
            meter.add(5, total),
            Some(Progress::Downloading {
                downloaded: 5,
                total
            })
        );
        // 還在同一個百分比：不重複通知。
        assert_eq!(meter.add(4, total), None);
        assert_eq!(
            meter.add(1, total),
            Some(Progress::Downloading {
                downloaded: 10,
                total
            })
        );
        // 伺服器回報的長度比實際短也不會超過 100%。
        let mut meter = Meter::default();
        assert!(meter.add(2_000, Some(1_000)).is_some());
        assert_eq!(meter.add(10, Some(1_000)), None);
    }

    #[test]
    fn progress_without_total_reports_every_512_kib() {
        let mut meter = Meter::default();
        assert!(meter.add(1, None).is_some());
        assert_eq!(meter.add(512 * 1024 - 2, None), None);
        assert_eq!(
            meter.add(1, None),
            Some(Progress::Downloading {
                downloaded: 512 * 1024,
                total: None
            })
        );
    }

    #[test]
    fn progress_serializes_with_a_phase_tag() {
        assert_eq!(
            serde_json::to_value(Progress::Downloading {
                downloaded: 3,
                total: Some(9)
            })
            .unwrap(),
            serde_json::json!({"phase": "downloading", "downloaded": 3, "total": 9})
        );
        assert_eq!(
            serde_json::to_value(Progress::Restarting).unwrap(),
            serde_json::json!({"phase": "restarting"})
        );
    }

    #[test]
    fn refuses_to_update_from_a_translocated_or_read_only_location() {
        let translocated = Path::new(
            "/private/var/folders/ab/T/AppTranslocation/1234/d/ShuoType.app/Contents/MacOS/shuotype",
        );
        assert!(location_problem(translocated).is_some());
        // 一般可寫入的位置不擋。
        let dir = crate::test_support::TempDir::new("shuotype-update-location");
        assert_eq!(location_problem(&dir.join("ShuoType.app")), None);
        assert_eq!(location_problem(&dir), None);
        // macOS 的系統磁碟是唯讀掛載，等同從 dmg 直接打開的情況。
        #[cfg(target_os = "macos")]
        assert!(location_problem(Path::new("/System/Library")).is_some());
    }

    #[test]
    fn failures_are_grouped_by_what_the_user_can_do() {
        let code = |error: Error| classify(&error).code;
        assert_eq!(code(Error::Network("reset".into())), "network");
        assert_eq!(code(Error::ReleaseNotFound), "feed");
        assert_eq!(
            code(Error::TargetNotFound("darwin-aarch64".into())),
            "unsupported"
        );
        assert_eq!(code(Error::MissingSignedVersion), "signature");
        assert_eq!(code(Error::AuthenticationFailed), "permission");
        assert_eq!(
            code(Error::Io(std::io::ErrorKind::PermissionDenied.into())),
            "permission"
        );
        assert_eq!(
            code(Error::Io(std::io::ErrorKind::StorageFull.into())),
            "failed"
        );
        // 簽章沒過要明說 App 沒有變動。
        assert!(classify(&Error::MissingSignedVersion)
            .message
            .contains("App 沒有變動"));
    }

    #[test]
    fn rehearsal_feed_must_be_this_repos_release_asset() {
        let repo = "livejiaquan/ShuoType";
        let ok = "https://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/latest.json";
        assert_eq!(rehearsal_feed(repo, ok).unwrap().as_str(), ok);
        assert!(rehearsal_feed(
            repo,
            "https://github.com/livejiaquan/ShuoType/releases/download/v0.2.0-beta.1/latest.json"
        )
        .is_some());
        for bad in [
            "http://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/latest.json",
            "https://github.com/someone/ShuoType/releases/download/v0.1.1/latest.json",
            "https://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/other.json",
            "https://github.com/livejiaquan/ShuoType/releases/download/../latest.json",
            "https://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/x/latest.json",
            "https://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/latest.json?x=1",
            "https://github.com/livejiaquan/ShuoType/releases/download//latest.json",
            "https://evil.example/latest.json",
            "",
        ] {
            assert_eq!(rehearsal_feed(repo, bad), None, "{bad}");
        }
    }

    #[test]
    fn only_release_builds_carry_the_updater_config() {
        let mut config: tauri::Config = serde_json::from_value(serde_json::json!({
            "identifier": "io.github.livejiaquan.shuotype"
        }))
        .unwrap();
        assert!(!configured(&config));
        config.plugins.0.insert(
            "updater".into(),
            serde_json::json!({"pubkey": "x", "endpoints": []}),
        );
        assert!(configured(&config));
    }
}
