//! `~/.shuotype/` 下私人檔案（0600）的共用讀寫：設定、歷史、更新檢查結果都走這裡。
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// 讀整個檔案；檔案不存在回 None（當作還沒有資料），其他讀取錯誤照常回報。
pub(crate) fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 建立私人資料夾（含上層）並設成 0700。
pub(crate) fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// 先把 `bytes` 完整寫進同目錄的暫存檔（`path` 換成 `tmp_extension` 副檔名，0600、fsync），
/// 再改名就位：同目錄 rename 是原子的，讀者只會看到舊的完整檔或新的完整檔，寫到一半當機
/// 也不會留下半份。失敗時刪掉暫存檔，正式檔不動。呼叫端負責同一個檔案的寫入互斥。
pub(crate) fn write_atomic(path: &Path, tmp_extension: &str, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(tmp_extension);
    let _ = fs::remove_file(&tmp);
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_optional_treats_only_a_missing_file_as_empty() {
        let dir = crate::test_support::TempDir::new("shuotype-private-file");
        let path = dir.join("data.json");
        assert_eq!(read_optional(&path).unwrap(), None);
        fs::write(&path, "x").unwrap();
        assert_eq!(read_optional(&path).unwrap().as_deref(), Some("x"));
        // 讀不到（這裡是資料夾）不可當成空檔。
        assert!(read_optional(&dir).is_err());
    }

    #[test]
    fn write_atomic_replaces_the_file_with_private_permissions_and_no_leftovers() {
        let dir = crate::test_support::TempDir::new("shuotype-private-file");
        let path = dir.join("data.json");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        // 上次當機留下的暫存檔不影響這次寫入。
        fs::write(path.with_extension("json.tmp"), "stale").unwrap();
        write_atomic(&path, "json.tmp", b"new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn failed_write_keeps_the_original_and_removes_the_temp_file() {
        let dir = crate::test_support::TempDir::new("shuotype-private-file");
        // 正式檔位置是非空資料夾：rename 失敗。
        let path = dir.join("data.json");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), "x").unwrap();
        assert!(write_atomic(&path, "json.tmp", b"new").is_err());
        assert!(path.join("keep").exists());
        assert!(!path.with_extension("json.tmp").exists());
    }
}
