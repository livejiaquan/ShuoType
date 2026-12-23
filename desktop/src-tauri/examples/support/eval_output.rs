//! 雲端評估工具（cloud_eval、intent_ab）共用：Gemini 文字端點，以及只給自己讀寫的輸出位置
//! （目錄 0700、檔案 0600，不跟隨 symlink、不覆寫舊結果）。
//! 用 `#[path = "support/eval_output.rs"] mod eval_output;` 引入。

use anyhow::{ensure, Result};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// 與 App 整理／翻譯相同的 Gemini OpenAI 相容端點與模型。
pub const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
pub const GEMINI_TEXT_MODEL: &str = "gemini-3.5-flash-lite";

/// 確保 `path` 是只有自己能讀寫的一般目錄（不存在就建立；symlink 一律拒絕）。
pub fn private_dir(path: &Path) -> Result<()> {
    if path.exists() {
        ensure!(
            fs::symlink_metadata(path)?.file_type().is_dir(),
            "output directory is not a regular directory"
        );
    } else {
        DirBuilder::new().mode(0o700).create(path)?;
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// 新建 0600 檔案；已存在就失敗，不覆寫舊結果。
pub fn private_file(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?)
}

/// 預設輸出根目錄 `~/.shuotype/eval`（`~/.shuotype` 先確保為私人目錄）。
pub fn default_root() -> Result<PathBuf> {
    let shuotype = dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("home unavailable"))?
        .join(".shuotype");
    private_dir(&shuotype)?;
    Ok(shuotype.join("eval"))
}

/// 在 `root` 下獨佔建立這次的輸出目錄；同名目錄已存在就失敗，不沿用也不覆寫。
pub fn run_dir(root: &Path, name: &str) -> Result<PathBuf> {
    private_dir(root)?;
    let dir = root.join(name);
    DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}
