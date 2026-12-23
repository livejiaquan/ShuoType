//! 測試共用的暫存資料夾：每次都是新建的唯一資料夾，離開範圍（含測試 panic）就整個刪掉。
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 名稱含 PID、建立時間（奈秒）與流水號。只用 PID 命名的話，PID 被系統回收後
/// 下一輪測試會撞到上一輪留下的資料夾、讀到舊設定；`create_dir` 也保證拿到的是新資料夾。
pub(crate) fn unique_temp_path(prefix: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str) -> Self {
        let path = unique_temp_path(prefix);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_dir_is_fresh_unique_and_removed_on_drop() {
        let a = TempDir::new("shuotype-support");
        let b = TempDir::new("shuotype-support");
        assert_ne!(a.to_path_buf(), b.to_path_buf());
        assert!(a.is_dir() && b.is_dir());
        std::fs::write(a.join("x"), "1").unwrap();
        let path = a.to_path_buf();
        drop(a);
        assert!(!path.exists());
    }

    #[test]
    fn temp_dir_is_removed_when_the_test_panics() {
        let path = std::panic::catch_unwind(|| {
            let dir = TempDir::new("shuotype-support");
            let path = dir.to_path_buf();
            std::panic::panic_any(path);
        })
        .unwrap_err()
        .downcast::<PathBuf>()
        .unwrap();
        assert!(!path.exists());
    }
}
