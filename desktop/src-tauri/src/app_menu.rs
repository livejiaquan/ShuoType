//! macOS 原生選單：照系統中文標準排列，並補上「設定⋯ ⌘,」。
//!
//! Tauri 預設選單是英文的 File／Edit／View／Window，且沒有設定項。編輯選單必須保留：
//! WebView 裡的 ⌘C／⌘V／⌘A 靠它的系統項目運作。結束用系統的 terminate:，與 Dock 結束同一條路。

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID};
use tauri::{AppHandle, Emitter, Runtime};

/// 選單「設定⋯」的事件代號。
pub const OPEN_SETTINGS: &str = "open-settings";

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let about = AboutMetadata {
        name: Some("ShuoType".into()),
        version: Some(app.package_info().version.to_string()),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        app,
        "ShuoType",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("關於 ShuoType"), Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, OPEN_SETTINGS, "設定⋯", true, Some("CmdOrCtrl+,"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, Some("服務"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some("隱藏 ShuoType"))?,
            &PredefinedMenuItem::hide_others(app, Some("隱藏其他"))?,
            &PredefinedMenuItem::show_all(app, Some("顯示全部"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, Some("結束 ShuoType"))?,
        ],
    )?;
    let edit_menu = Submenu::with_items(
        app,
        "編輯",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("還原"))?,
            &PredefinedMenuItem::redo(app, Some("重做"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, Some("剪下"))?,
            &PredefinedMenuItem::copy(app, Some("拷貝"))?,
            &PredefinedMenuItem::paste(app, Some("貼上"))?,
            &PredefinedMenuItem::select_all(app, Some("全選"))?,
        ],
    )?;
    // 用 Tauri 保留的 id，啟動時才會登記成 AppKit 的 Windows 選單（自動列出開著的視窗）；
    // with_items 會配一個隨機 id，Tauri 認不出來。
    let window_menu = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        "視窗",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("縮到最小"))?,
            &PredefinedMenuItem::maximize(app, Some("縮放"))?,
            &PredefinedMenuItem::fullscreen(app, Some("進入全螢幕"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some("關閉視窗"))?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &edit_menu, &window_menu])
}

/// 「設定⋯」：叫出主視窗並切到設定（與選單列、第二次啟動共用 navigate-page 事件）。
pub fn handle_event<R: Runtime>(app: &AppHandle<R>, id: &str, show: impl Fn()) {
    if id == OPEN_SETTINGS {
        show();
        let _ = app.emit("navigate-page", "settings");
    }
}
