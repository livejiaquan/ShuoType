//! 雲端辨識服務的金鑰存取。金鑰實際存在 `crate::secrets` 的單一鑰匙圈項目；
//! 這裡只記每家的 slot 名稱與舊版鑰匙圈位置（搬家用）。
//! 狀態輪詢只查屬性、不讀明文；明文只在使用者發起的請求中讀取。
//! 例外：背景查額度只用這次執行已解密過的金鑰（`cached_key`），從不自己去讀鑰匙圈。

use anyhow::Result;

use crate::secrets::{self, Slot};

/// 一個服務一把金鑰。`legacy_service` 是 2026-11 前各家獨立的鑰匙圈 service 名稱。
pub struct KeyStore {
    id: &'static str,
    legacy_service: &'static str,
}

impl KeyStore {
    pub const fn new(id: &'static str, legacy_service: &'static str) -> Self {
        Self { id, legacy_service }
    }

    fn slot(&self) -> Slot {
        Slot::stt(self.id, self.legacy_service)
    }

    /// 金鑰只在使用者發起的請求中讀取，狀態輪詢不讀明文。
    pub fn request_key(&self) -> Option<String> {
        secrets::get(&self.slot()).filter(|key| !key.is_empty())
    }

    /// 這次執行已讀過鑰匙圈才有值（背景查額度用；不會跳授權視窗）。
    pub fn cached_key(&self) -> Option<String> {
        secrets::get_cached(&self.slot())
    }

    /// 只查鑰匙圈項目屬性，不要求密碼內容，避免更新後跳出授權視窗卡住狀態查詢。
    pub fn has_key(&self) -> bool {
        secrets::has(&self.slot())
    }

    /// 空字串＝刪除金鑰。
    pub fn set_key(&self, key: &str) -> Result<()> {
        secrets::set(&self.slot(), key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static STORE: KeyStore = KeyStore::new("keystore-test", "Claro ASR Keystore Test");

    #[test]
    fn set_key_rejects_overlong_key() {
        let _g = crate::secrets::tests::reset();
        assert!(STORE.set_key(&"a".repeat(513)).is_err());
    }

    #[test]
    fn set_key_rejects_control_characters() {
        let _g = crate::secrets::tests::reset();
        assert!(STORE.set_key("abc\ndef").is_err());
    }

    #[test]
    fn round_trips_through_the_shared_item() {
        let _g = crate::secrets::tests::reset();
        assert!(!STORE.has_key());
        STORE.set_key(" sk-test ").unwrap();
        assert!(STORE.has_key());
        assert_eq!(STORE.request_key().as_deref(), Some("sk-test"));
        STORE.set_key("").unwrap();
        assert!(!STORE.has_key());
    }
}
