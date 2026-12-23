//! 改名搬家。這個 App 原名 Claro；第一次以新名稱啟動時，把舊名稱留下的資料夾改名沿用，
//! 設定、歷史、錄音與已下載的模型都不用重來。
//!
//! 只在新資料夾還不存在時搬，而且是整個資料夾改名（同一顆磁碟上不複製、不會只搬一半）。
//! 搬不動就留在原地、照常啟動，等同全新安裝；舊資料還在，可以手動搬。
//! 鑰匙圈裡的金鑰另由 `secrets` 在第一次讀取時搬。

use std::path::Path;

/// 舊名稱在家目錄下的資料夾。
const PREVIOUS_HOME_DIR: &str = ".claro";
/// 舊名稱在 Application Support 下的資料夾（模型）。
const PREVIOUS_DATA_DIR: &str = "Claro";

/// 必須在讀設定、開紀錄檔、啟動膠囊之前呼叫。
pub fn adopt_previous_data() {
    if let Some(home) = dirs::home_dir() {
        adopt(&home.join(PREVIOUS_HOME_DIR), &home.join(".shuotype"));
    }
    if let Some(data) = dirs::data_dir() {
        adopt(&data.join(PREVIOUS_DATA_DIR), &data.join("ShuoType"));
    }
}

/// 回傳是否搬了。
fn adopt(previous: &Path, current: &Path) -> bool {
    if current.exists() || !previous.is_dir() {
        return false;
    }
    match std::fs::rename(previous, current) {
        Ok(()) => true,
        Err(error) => {
            // 紀錄檔還沒開，只能寫到標準錯誤。
            eprintln!(
                "could not adopt {} as {}: {error}",
                previous.display(),
                current.display()
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn moves_the_previous_folder_when_the_new_one_is_absent() {
        let root = crate::test_support::TempDir::new("shuotype-renamed");
        let (previous, current) = (root.join("old"), root.join("new"));
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("config.json"), "{}").unwrap();

        assert!(adopt(&previous, &current));
        assert!(!previous.exists());
        assert_eq!(
            fs::read_to_string(current.join("config.json")).unwrap(),
            "{}"
        );
    }

    #[test]
    fn never_touches_an_existing_new_folder() {
        let root = crate::test_support::TempDir::new("shuotype-renamed");
        let (previous, current) = (root.join("old"), root.join("new"));
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("config.json"), "old").unwrap();
        fs::create_dir(&current).unwrap();
        fs::write(current.join("config.json"), "new").unwrap();

        assert!(!adopt(&previous, &current));
        assert_eq!(
            fs::read_to_string(current.join("config.json")).unwrap(),
            "new"
        );
        assert_eq!(
            fs::read_to_string(previous.join("config.json")).unwrap(),
            "old"
        );
    }

    #[test]
    fn does_nothing_without_a_previous_folder() {
        let root = crate::test_support::TempDir::new("shuotype-renamed");
        assert!(!adopt(&root.join("old"), &root.join("new")));
        assert!(!root.join("new").exists());
    }
}
