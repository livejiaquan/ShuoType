//! 有新版通知：只向 GitHub 查詢最新正式版的版本號，不傳送任何使用資料，也不自動下載。
//! 能在 App 內更新的版本改讀同一版 Release 的 latest.json（見 `update_install.rs`），
//! 這樣提示的版本就是按下更新會裝到的版本；其餘版本查 GitHub API。
//! 自動檢查每 24 小時最多一次（上次檢查時間與結果存在 `~/.shuotype/update-check.json`，
//! 重開 App 不會重查）；使用者可關閉（設定 `update_check_enabled`）或略過某一版。
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// 公開後的 repo。私人時 API 回 404，視為「查不到」，不顯示也不報錯。
pub const REPO: &str = "livejiaquan/ShuoType";

/// 專案首頁，與更新檢查共用同一個 repo。
pub fn project_url() -> String {
    format!("https://github.com/{REPO}")
}

/// 某一版的 Release 頁。
pub fn release_page(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const AUTO_INTERVAL_SECS: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// 上次自動檢查（Unix 秒）與結果；同時是記憶體快取與存檔格式。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cache {
    checked_at: Option<u64>,
    latest: Option<Release>,
}

impl Cache {
    /// 24 小時內查過就沿用。時鐘被調回（上次時間在未來）視為過期，免得永遠不再查。
    fn fresh(&self, now: u64) -> bool {
        self.checked_at
            .is_some_and(|at| now >= at && now - at < AUTO_INTERVAL_SECS)
    }
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn store_path() -> PathBuf {
    crate::settings::config_path().with_file_name("update-check.json")
}

use crate::hotkey::unix_now as now_unix;

/// 檔案不存在、讀不到或損毀就當沒查過。
fn load(path: &Path) -> Cache {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Cache>(&bytes).ok())
        .filter(|cache| {
            cache
                .latest
                .as_ref()
                .is_none_or(|release| release_page_allowed(REPO, &release.url))
        })
        .unwrap_or_default()
}

/// 暫存檔（0600）寫完再改名就位；目錄 0700。失敗只是下次多查一次。
fn save(path: &Path, cache: &Cache) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        crate::private_file::ensure_private_dir(dir)?;
    }
    crate::private_file::write_atomic(path, "json.tmp", &serde_json::to_vec(cache)?)
}

fn with_cache<T>(f: impl FnOnce(&mut Cache) -> T) -> T {
    let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    f(slot.get_or_insert_with(|| load(&store_path())))
}

/// 只接受這個 repo 的 Releases 頁，前端不能讓 App 打開任意網址。
pub fn release_page_allowed(repo: &str, url: &str) -> bool {
    url.strip_prefix(&format!("https://github.com/{repo}/releases/"))
        .is_some_and(|rest| {
            !rest.is_empty() && !rest.contains(['?', '#', '\\', ' ']) && !rest.contains("..")
        })
}

/// `v1.2.3`／`1.2.3-beta.1` → (主, 次, 修訂, 是否預覽版)。無法解析回 None。
pub(crate) fn parse_version(text: &str) -> Option<(u64, u64, u64, bool)> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match text.split_once(['-', '+']) {
        Some((core, rest)) => (
            core,
            text[core.len()..].starts_with('-') && !rest.is_empty(),
        ),
        None => (text, false),
    };
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

/// latest 是否比 current 新。同版號時正式版比預覽版新。
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some((a, b, c, a_pre)), Some((x, y, z, x_pre))) => {
            (x, y, z) > (a, b, c) || ((x, y, z) == (a, b, c) && a_pre && !x_pre)
        }
        _ => false,
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// 解析 GitHub `releases/latest` 回應；草稿、預覽版、網址不對都忽略。
pub fn parse_release(repo: &str, body: &str) -> Option<Release> {
    let release: GithubRelease = serde_json::from_str(body).ok()?;
    if release.draft || release.prerelease || !release_page_allowed(repo, &release.html_url) {
        return None;
    }
    parse_version(&release.tag_name)?;
    Some(Release {
        version: release
            .tag_name
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_string(),
        url: release.html_url,
    })
}

/// 向 GitHub 查最新正式版。repo 不存在或私人（404）回 Ok(None)。
pub fn fetch_latest(repo: &str) -> Result<Option<Release>> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build();
    let response = agent
        .get(&format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", &format!("ShuoType/{CURRENT}"))
        .call();
    match response {
        Ok(response) => Ok(parse_release(repo, &response.into_string()?)),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => bail!("GitHub 回應 {code}"),
        Err(_) => bail!("連不上 GitHub"),
    }
}

/// 24 小時內查過就回上次的結果；回 None 表示該連網查了。
/// force：使用者按「檢查更新」，一律重新查。
pub fn cached(force: bool) -> Option<Option<Release>> {
    with_cache(|cache| (!force && cache.fresh(now_unix())).then(|| cache.latest.clone()))
}

/// 記下這次查到的結果與時間。
pub fn remember(latest: &Option<Release>) {
    with_cache(|cache| {
        *cache = Cache {
            checked_at: Some(now_unix()),
            latest: latest.clone(),
        };
        if save(&store_path(), cache).is_err() {
            tracing::warn!("update check result could not be saved");
        }
    });
}

/// 目前快取中的版本頁（給「下載」按鈕用）。
pub fn cached_release() -> Option<Release> {
    with_cache(|cache| cache.latest.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_check_survives_restart_and_corrupt_file_means_never_checked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::TempDir::new("shuotype-update-check");
        let path = dir.join("update-check.json");
        assert_eq!(load(&path), Cache::default());
        let cache = Cache {
            checked_at: Some(1_000_000),
            latest: Some(Release {
                version: "0.2.0".into(),
                url: "https://github.com/livejiaquan/ShuoType/releases/tag/v0.2.0".into(),
            }),
        };
        save(&path, &cache).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let loaded = load(&path);
        assert_eq!(loaded, cache);
        assert!(loaded.fresh(1_000_000 + AUTO_INTERVAL_SECS - 1));
        assert!(!loaded.fresh(1_000_000 + AUTO_INTERVAL_SECS));
        // 時鐘被調回：不可永遠不查。
        assert!(!loaded.fresh(999_999));
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(load(&path), Cache::default());
        // 竄改成別的網址也不信。
        std::fs::write(
            &path,
            br#"{"checked_at":1,"latest":{"version":"9.9.9","url":"https://evil.example/x"}}"#,
        )
        .unwrap();
        assert_eq!(load(&path), Cache::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn project_url_is_this_repo_on_github() {
        assert_eq!(project_url(), "https://github.com/livejiaquan/ShuoType");
        // 自己組出來的 Release 頁要通過「只開本 repo」的檢查。
        assert!(release_page_allowed(REPO, &release_page("0.2.0")));
    }

    #[test]
    fn compares_versions_like_people_expect() {
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("0.1.0", "v0.2.0"));
        assert!(is_newer("0.9.9", "1.0.0"));
        assert!(is_newer("1.0.0-beta.2", "1.0.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("1.0.0", "1.0.0-beta.1"));
        assert!(!is_newer("0.1.0", "nightly"));
        assert!(is_newer("0.1", "0.1.1"));
    }

    #[test]
    fn only_trusts_this_repos_release_pages() {
        let repo = "livejiaquan/ShuoType";
        assert!(release_page_allowed(
            repo,
            "https://github.com/livejiaquan/ShuoType/releases/tag/v0.2.0"
        ));
        assert!(!release_page_allowed(
            repo,
            "https://github.com/someone/ShuoType/releases/tag/v0.2.0"
        ));
        assert!(!release_page_allowed(
            repo,
            "http://github.com/livejiaquan/ShuoType/releases/tag/v0.2.0"
        ));
        assert!(!release_page_allowed(
            repo,
            "https://github.com/livejiaquan/ShuoType/releases/"
        ));
        assert!(!release_page_allowed(
            repo,
            "https://github.com/livejiaquan/ShuoType/releases/../../x"
        ));
        assert!(!release_page_allowed(
            repo,
            "https://github.com/livejiaquan/ShuoType/releases/tag/v1?x=1"
        ));
    }

    #[test]
    fn parses_github_latest_release_and_ignores_unusable_ones() {
        let repo = "livejiaquan/ShuoType";
        let ok = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/livejiaquan/ShuoType/releases/tag/v0.2.0","draft":false,"prerelease":false,"body":"notes"}"#;
        assert_eq!(
            parse_release(repo, ok),
            Some(Release {
                version: "0.2.0".into(),
                url: "https://github.com/livejiaquan/ShuoType/releases/tag/v0.2.0".into()
            })
        );
        assert_eq!(
            parse_release(
                repo,
                &ok.replace("\"prerelease\":false", "\"prerelease\":true")
            ),
            None
        );
        assert_eq!(
            parse_release(
                repo,
                &ok.replace("livejiaquan/ShuoType/releases", "evil/ShuoType/releases")
            ),
            None
        );
        assert_eq!(
            parse_release(repo, &ok.replace("v0.2.0\",\"html", "nightly\",\"html")),
            None
        );
        assert_eq!(parse_release(repo, "not json"), None);
    }

    /// 實際打 GitHub API（公開 repo），確認請求與解析。`cargo test --lib -- --ignored github_live`
    #[test]
    #[ignore]
    fn github_live_public_repo_latest_release() {
        let release = fetch_latest("cjpais/Handy")
            .unwrap()
            .expect("Handy 應有正式版");
        assert!(parse_version(&release.version).is_some());
        assert!(release
            .url
            .starts_with("https://github.com/cjpais/Handy/releases/"));
        // 不存在的 repo（等同私人）回 None，不是錯誤。
        assert_eq!(
            fetch_latest("livejiaquan/this-repo-does-not-exist-shuotype").unwrap(),
            None
        );
    }
}
