//! 所有 API 金鑰共用一個鑰匙圈項目（service「ShuoType」、account「api-keys」）。
//!
//! 為什麼合併：ShuoType 目前以沒有 Team ID 的自簽憑證簽章，登入鑰匙圈的 partition list
//! 只能記每次建置的 cdhash，所以每次更新後，每個項目都要使用者輸入一次登入密碼。
//! 一家一個項目時，一次更新最多要輸入五、六次；合併後每次更新只問一次。
//! 改用 Developer ID（Team ID）簽章後即可完全不問，屆時這個模組不必改。
//!
//! 資料：項目明文是 JSON 物件 `{ "<slot>": "<金鑰>" }`；slot 例如 `stt:groq`、
//! `llm:https://api.example.com`。項目的 comment 屬性存 slot 名稱清單（不含金鑰），
//! 讓狀態輪詢只讀屬性就知道哪些服務有金鑰，不必解密、不會跳授權視窗。
//!
//! 搬家：舊版一家一個項目。某個 slot 第一次被讀取時，若合併項目裡沒有、舊項目有，
//! 就讀出舊項目（可能最後一次跳密碼）、寫進合併項目、再刪除舊項目。沒用到的服務不動。
//!
//! 改名：App 原名 Claro，合併項目當時的 service 是「Claro」。新名稱的項目不存在時，
//! 第一次讀取會把舊名稱的整個項目搬過來；狀態查詢在搬之前也會看舊項目的 slot 清單。

use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const SERVICE: &str = "ShuoType";
/// 改名前合併項目的 service 名稱。
const PREVIOUS_SERVICE: &str = "Claro";
const ACCOUNT: &str = "api-keys";
const MAX_KEY_LEN: usize = 512;

/// 一把金鑰在合併項目裡的位置，以及它在舊版的鑰匙圈位置（搬家用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    pub legacy_service: &'static str,
    pub legacy_account: String,
}

impl Slot {
    /// 雲端辨識服務：舊版 service「Claro ASR <名稱>」、account「claro」。
    pub fn stt(id: &str, legacy_service: &'static str) -> Self {
        Self {
            name: format!("stt:{id}"),
            legacy_service,
            legacy_account: "claro".into(),
        }
    }

    /// 自訂整理端點：舊版 service「Claro LLM」、account 為端點 origin。
    pub fn llm(origin: &str) -> Self {
        Self {
            name: format!("llm:{origin}"),
            legacy_service: "Claro LLM",
            legacy_account: origin.into(),
        }
    }
}

/// 金鑰格式檢查，碰鑰匙圈前就擋下。
pub fn validate(key: &str) -> Result<()> {
    if key.len() > MAX_KEY_LEN || key.chars().any(char::is_control) {
        bail!("金鑰格式不正確");
    }
    Ok(())
}

fn encode(map: &BTreeMap<String, String>) -> Vec<u8> {
    serde_json::to_vec(map).expect("map of strings always serializes")
}

fn decode(bytes: &[u8]) -> Option<BTreeMap<String, String>> {
    serde_json::from_slice(bytes).ok()
}

fn slot_list(map: &BTreeMap<String, String>) -> String {
    map.keys().cloned().collect::<Vec<_>>().join(",")
}

fn index_contains(comment: &str, slot: &str) -> bool {
    comment.split(',').any(|name| name == slot)
}

/// 解密後的合併項目，只在記憶體。None＝這次執行還沒讀過。
static STATE: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

/// 是否有這把金鑰：只讀屬性，不解密。
/// 用 `try_lock`（同 `get_cached`）：get/set 可能持鎖停在鑰匙圈授權視窗，拿不到鎖就當作
/// 沒有快取、改看屬性，不讓狀態輪詢卡住非同步工作執行緒；鎖在查鑰匙圈前就放掉。
pub fn has(slot: &Slot) -> bool {
    let cached = STATE
        .try_lock()
        .ok()
        .and_then(|state| state.as_ref().map(|map| map.contains_key(&slot.name)));
    match cached {
        Some(true) => return true,
        Some(false) => {}
        None => {
            if backend::index().is_some_and(|comment| index_contains(&comment, &slot.name)) {
                return true;
            }
        }
    }
    backend::legacy_exists(slot.legacy_service, &slot.legacy_account)
}

/// 這次執行已解密過才回傳；不讀鑰匙圈、不跳授權視窗。只給背景查額度用
/// （金鑰只送到同一家的官方帳戶端點）。
/// 用 `try_lock`：另一條執行緒正在讀鑰匙圈（可能停在授權視窗）時直接當作沒有快取，
/// 不讓背景查額度卡住非同步工作執行緒。
pub fn get_cached(slot: &Slot) -> Option<String> {
    STATE
        .try_lock()
        .ok()?
        .as_ref()?
        .get(&slot.name)
        .filter(|key| !key.is_empty())
        .cloned()
}

/// 讀金鑰明文（只在使用者發起的請求中呼叫）。必要時把舊項目搬進合併項目。
pub fn get(slot: &Slot) -> Option<String> {
    let mut state = STATE.lock().unwrap();
    let map = load(&mut state).ok()?;
    if let Some(key) = map.get(&slot.name) {
        return Some(key.clone());
    }
    if !backend::legacy_exists(slot.legacy_service, &slot.legacy_account) {
        return None;
    }
    let key = backend::legacy_read(slot.legacy_service, &slot.legacy_account)?
        .trim()
        .to_string();
    if key.is_empty() || validate(&key).is_err() {
        return None;
    }
    let mut next = map.clone();
    next.insert(slot.name.clone(), key.clone());
    match backend::write(&next) {
        Ok(()) => {
            *state = Some(next);
            // 合併項目已存好才刪舊的；刪不掉（ACL 不信任這份 App）就留著，不影響讀取。
            if let Err(error) = backend::legacy_delete(slot.legacy_service, &slot.legacy_account) {
                tracing::warn!("legacy keychain item not removed after migration: {error}");
            }
        }
        Err(error) => tracing::warn!("could not migrate legacy keychain item: {error}"),
    }
    Some(key)
}

/// 儲存金鑰；空字串＝刪除。舊版項目一併刪除，免得移除後又從舊項目「復活」。
pub fn set(slot: &Slot, key: &str) -> Result<()> {
    let key = key.trim();
    validate(key)?;
    let mut state = STATE.lock().unwrap();
    let mut next = load(&mut state)?.clone();
    if key.is_empty() {
        next.remove(&slot.name);
    } else {
        next.insert(slot.name.clone(), key.to_string());
    }
    backend::write(&next)?;
    *state = Some(next);
    match backend::legacy_delete(slot.legacy_service, &slot.legacy_account) {
        Ok(()) => Ok(()),
        // 存新金鑰時舊項目刪不掉沒關係：讀取一律先看合併項目。
        Err(_) if !key.is_empty() => Ok(()),
        Err(_) => bail!(
            "已移除 ShuoType 的金鑰，但舊版留下的鑰匙圈項目「{}」無法自動刪除；請到「鑰匙圈存取」手動刪除。",
            slot.legacy_service
        ),
    }
}

/// 刪除不再使用的舊項目；失敗就留著（例如 ACL 不信任這份 App）。
pub fn delete_legacy_quietly(service: &str, account: &str) {
    let _ = backend::legacy_delete(service, account);
}

/// 讀出合併項目並快取。項目不存在＝空；讀取失敗（例如使用者拒絕授權）不快取，
/// 也不能當成空的，否則下一次寫入會把其他服務的金鑰蓋掉。
fn load(state: &mut Option<BTreeMap<String, String>>) -> Result<&BTreeMap<String, String>> {
    if state.is_none() {
        let mut map = backend::read()?;
        if map.is_empty() {
            map = adopt_previous_item()?;
        }
        *state = Some(map);
    }
    Ok(state.as_ref().unwrap())
}

/// 把改名前的合併項目搬到新名稱。舊項目存在卻讀不出來（例如使用者拒絕授權）要回錯誤，
/// 不能當成空的：否則下一次寫入會建立只有一把金鑰的新項目，其餘的就再也搬不過來。
fn adopt_previous_item() -> Result<BTreeMap<String, String>> {
    if !backend::legacy_exists(PREVIOUS_SERVICE, ACCOUNT) {
        return Ok(BTreeMap::new());
    }
    let Some(raw) = backend::legacy_read(PREVIOUS_SERVICE, ACCOUNT) else {
        bail!("無法讀取 macOS 鑰匙圈裡改名前存的金鑰");
    };
    let Some(map) = decode(raw.as_bytes()) else {
        return Ok(BTreeMap::new());
    };
    if map.is_empty() {
        return Ok(map);
    }
    backend::write(&map)?;
    // 新項目存好才刪舊的；刪不掉就留著，讀取一律先看新項目。
    if let Err(error) = backend::legacy_delete(PREVIOUS_SERVICE, ACCOUNT) {
        tracing::warn!("previous keychain item not removed after rename: {error}");
    }
    Ok(map)
}

#[cfg(all(target_os = "macos", not(test)))]
mod backend {
    use super::{decode, encode, slot_list, ACCOUNT, PREVIOUS_SERVICE, SERVICE};
    use anyhow::{bail, Result};
    use security_framework::item::{update_item, ItemClass, ItemSearchOptions, ItemUpdateOptions};
    use security_framework::passwords::{
        delete_generic_password, generic_password, set_generic_password, PasswordOptions,
    };
    use std::collections::BTreeMap;

    const NOT_FOUND: i32 = -25300; // errSecItemNotFound

    fn search(service: &str, account: &str) -> ItemSearchOptions {
        let mut options = ItemSearchOptions::new();
        options
            .class(ItemClass::generic_password())
            .service(service)
            .account(account);
        options
    }

    /// 合併項目的 slot 清單（comment 屬性）；項目不存在回 None。不解密。
    /// 新名稱的項目還沒建立時，看改名前的項目。
    pub fn index() -> Option<String> {
        index_of(SERVICE).or_else(|| index_of(PREVIOUS_SERVICE))
    }

    fn index_of(service: &str) -> Option<String> {
        search(service, ACCOUNT)
            .load_attributes(true)
            .load_data(false)
            .skip_authenticated_items(true)
            .search()
            .ok()?
            .first()?
            .simplify_dict()?
            .remove("icmt")
    }

    pub fn read() -> Result<BTreeMap<String, String>> {
        match generic_password(PasswordOptions::new_generic_password(SERVICE, ACCOUNT)) {
            Ok(bytes) => match decode(&bytes) {
                Some(map) => Ok(map),
                None => bail!("鑰匙圈裡的 ShuoType 金鑰格式損壞"),
            },
            Err(error) if error.code() == NOT_FOUND => Ok(BTreeMap::new()),
            Err(_) => bail!("無法讀取 macOS 鑰匙圈裡的 ShuoType 金鑰"),
        }
    }

    pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
        if map.is_empty() {
            return match delete_generic_password(SERVICE, ACCOUNT) {
                Err(error) if error.code() != NOT_FOUND => bail!("無法從鑰匙圈移除金鑰"),
                _ => Ok(()),
            };
        }
        set_generic_password(SERVICE, ACCOUNT, &encode(map))
            .map_err(|_| anyhow::anyhow!("無法儲存至 macOS 鑰匙圈"))?;
        let mut update = ItemUpdateOptions::new();
        update.set_comment(slot_list(map));
        // 清單只是加速狀態查詢；寫不進去時讀取仍正確，只是會多看一次舊項目。
        if let Err(error) = update_item(&search(SERVICE, ACCOUNT), &update) {
            tracing::warn!("keychain index comment not updated: {error}");
        }
        Ok(())
    }

    pub fn legacy_exists(service: &str, account: &str) -> bool {
        search(service, account)
            .load_attributes(true)
            .load_data(false)
            .skip_authenticated_items(true)
            .search()
            .is_ok_and(|items| !items.is_empty())
    }

    pub fn legacy_read(service: &str, account: &str) -> Option<String> {
        generic_password(PasswordOptions::new_generic_password(service, account))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    pub fn legacy_delete(service: &str, account: &str) -> Result<()> {
        match delete_generic_password(service, account) {
            Err(error) if error.code() != NOT_FOUND => bail!("{error}"),
            _ => Ok(()),
        }
    }
}

/// 測試與非 macOS：記憶體假鑰匙圈，讓搬家與 slot 邏輯可測，不碰真的鑰匙圈。
#[cfg(any(not(target_os = "macos"), test))]
mod backend {
    use super::{decode, encode, slot_list, SERVICE};
    use anyhow::{bail, Result};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;

    type Items = HashMap<(String, String), Vec<u8>>;

    pub static ITEMS: Mutex<Option<Items>> = Mutex::new(None);
    pub static COMMENT: Mutex<Option<String>> = Mutex::new(None);
    pub static FAIL_READ: Mutex<bool> = Mutex::new(false);

    fn with<T>(f: impl FnOnce(&mut Items) -> T) -> T {
        f(ITEMS.lock().unwrap().get_or_insert_with(HashMap::new))
    }

    pub fn index() -> Option<String> {
        COMMENT.lock().unwrap().clone().or_else(|| {
            let previous = (
                super::PREVIOUS_SERVICE.to_string(),
                super::ACCOUNT.to_string(),
            );
            with(|items| items.get(&previous).cloned())
                .and_then(|bytes| decode(&bytes))
                .map(|map| slot_list(&map))
        })
    }

    pub fn read() -> Result<BTreeMap<String, String>> {
        if *FAIL_READ.lock().unwrap() {
            bail!("denied");
        }
        Ok(
            with(|items| items.get(&(SERVICE.into(), super::ACCOUNT.into())).cloned())
                .map(|bytes| decode(&bytes).unwrap())
                .unwrap_or_default(),
        )
    }

    pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
        let key = (SERVICE.to_string(), super::ACCOUNT.to_string());
        with(|items| {
            if map.is_empty() {
                items.remove(&key);
            } else {
                items.insert(key, encode(map));
            }
        });
        *COMMENT.lock().unwrap() = (!map.is_empty()).then(|| slot_list(map));
        Ok(())
    }

    pub fn legacy_exists(service: &str, account: &str) -> bool {
        with(|items| items.contains_key(&(service.into(), account.into())))
    }

    pub fn legacy_read(service: &str, account: &str) -> Option<String> {
        with(|items| items.get(&(service.into(), account.into())).cloned())
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    pub fn legacy_delete(service: &str, account: &str) -> Result<()> {
        with(|items| items.remove(&(service.into(), account.into())));
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 測試共用全域假鑰匙圈：序列化並清空。
    pub(crate) static LOCK: Mutex<()> = Mutex::new(());

    pub(crate) fn reset() -> std::sync::MutexGuard<'static, ()> {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *backend::ITEMS.lock().unwrap() = None;
        *backend::COMMENT.lock().unwrap() = None;
        *backend::FAIL_READ.lock().unwrap() = false;
        *STATE.lock().unwrap() = None;
        guard
    }

    fn legacy(service: &str, account: &str, key: &str) {
        backend::ITEMS
            .lock()
            .unwrap()
            .get_or_insert_with(Default::default)
            .insert((service.into(), account.into()), key.as_bytes().to_vec());
    }

    /// 模擬重新啟動：記憶體快取清掉，鑰匙圈保留。
    fn restart() {
        *STATE.lock().unwrap() = None;
    }

    #[test]
    fn keys_share_one_item_and_index_lists_slot_names_only() {
        let _g = reset();
        let groq = Slot::stt("t-groq", "Claro ASR T-Groq");
        let gemini = Slot::stt("t-gemini", "Claro ASR T-Gemini");
        set(&groq, "gsk_one").unwrap();
        set(&gemini, "AIza_two").unwrap();
        let items = backend::ITEMS.lock().unwrap().clone().unwrap();
        assert_eq!(items.len(), 1, "只能有一個鑰匙圈項目");
        let comment = backend::COMMENT.lock().unwrap().clone().unwrap();
        assert_eq!(comment, "stt:t-gemini,stt:t-groq");
        assert!(!comment.contains("gsk_one"));
        restart();
        assert!(has(&groq) && has(&gemini));
        assert_eq!(get(&groq).as_deref(), Some("gsk_one"));
        assert_eq!(get(&gemini).as_deref(), Some("AIza_two"));
    }

    #[test]
    fn legacy_item_moves_into_shared_item_on_first_read() {
        let _g = reset();
        legacy("Claro ASR T-Deepgram", "claro", " dg_key \n");
        let slot = Slot::stt("t-deepgram", "Claro ASR T-Deepgram");
        assert!(has(&slot), "搬家前仍要看得到舊項目");
        assert_eq!(get(&slot).as_deref(), Some("dg_key"));
        assert!(
            !backend::legacy_exists("Claro ASR T-Deepgram", "claro"),
            "搬完要刪舊項目"
        );
        restart();
        assert!(has(&slot));
        assert_eq!(get(&slot).as_deref(), Some("dg_key"));
    }

    #[test]
    fn migrating_one_service_keeps_the_others() {
        let _g = reset();
        let groq = Slot::stt("t-groq", "Claro ASR T-Groq");
        set(&groq, "gsk_new").unwrap();
        restart();
        legacy("Claro ASR T-Eleven", "claro", "xi_old");
        let eleven = Slot::stt("t-eleven", "Claro ASR T-Eleven");
        assert_eq!(get(&eleven).as_deref(), Some("xi_old"));
        assert_eq!(get(&groq).as_deref(), Some("gsk_new"));
    }

    #[test]
    fn removing_a_key_also_removes_the_legacy_item() {
        let _g = reset();
        legacy("Claro ASR T-Groq", "claro", "gsk_old");
        let slot = Slot::stt("t-groq", "Claro ASR T-Groq");
        set(&slot, "").unwrap();
        assert!(!has(&slot), "移除後不能從舊項目復活");
        assert_eq!(get(&slot), None);
        assert!(backend::ITEMS.lock().unwrap().as_ref().unwrap().is_empty());
    }

    #[test]
    fn unreadable_item_is_never_overwritten_as_empty() {
        let _g = reset();
        set(&Slot::stt("t-groq", "Claro ASR T-Groq"), "gsk_keep").unwrap();
        restart();
        *backend::FAIL_READ.lock().unwrap() = true;
        let gemini = Slot::stt("t-gemini", "Claro ASR T-Gemini");
        assert!(set(&gemini, "AIza").is_err());
        assert_eq!(get(&gemini), None);
        *backend::FAIL_READ.lock().unwrap() = false;
        assert_eq!(
            get(&Slot::stt("t-groq", "Claro ASR T-Groq")).as_deref(),
            Some("gsk_keep")
        );
    }

    #[test]
    fn has_does_not_wait_while_another_thread_holds_the_key_lock() {
        // get/set 可能持鎖停在鑰匙圈授權視窗：狀態輪詢的 has 不可跟著等。
        let _g = reset();
        let groq = Slot::stt("t-groq", "Claro ASR T-Groq");
        set(&groq, "gsk_one").unwrap();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let _state = STATE.lock().unwrap();
            held_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
        });
        held_rx.recv().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let probe = groq.clone();
        std::thread::spawn(move || {
            let other = Slot::stt("t-other", "Claro ASR T-Other");
            done_tx.send((has(&probe), has(&other))).unwrap();
        });
        let answer = done_rx.recv_timeout(std::time::Duration::from_secs(1));
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        assert_eq!(answer.expect("has 卡在鎖上"), (true, false));
    }

    #[test]
    fn item_saved_under_the_previous_name_is_adopted_whole() {
        let _guard = reset();
        legacy(
            PREVIOUS_SERVICE,
            ACCOUNT,
            r#"{"stt:groq":"gsk_1","stt:gemini":"AIza_2"}"#,
        );
        let groq = Slot::stt("groq", "Claro ASR T-Groq");
        let gemini = Slot::stt("gemini", "Claro ASR T-Gemini");

        // 搬之前，狀態查詢就看得到舊項目裡有哪些服務。
        assert!(has(&groq) && has(&gemini));
        assert_eq!(get(&groq).as_deref(), Some("gsk_1"));
        assert!(!backend::legacy_exists(PREVIOUS_SERVICE, ACCOUNT));

        restart();
        assert_eq!(get(&gemini).as_deref(), Some("AIza_2"));
    }

    #[test]
    fn saving_a_key_first_still_adopts_the_previous_item() {
        let _guard = reset();
        legacy(PREVIOUS_SERVICE, ACCOUNT, r#"{"stt:groq":"gsk_old"}"#);
        let gemini = Slot::stt("gemini", "Claro ASR T-Gemini");
        let groq = Slot::stt("groq", "Claro ASR T-Groq");
        set(&gemini, "AIza_new").unwrap();
        // set 會先讀：新項目是空的，所以舊項目整個搬過來，再加上新存的這把。
        assert_eq!(get(&groq).as_deref(), Some("gsk_old"));
        assert_eq!(get(&gemini).as_deref(), Some("AIza_new"));
    }

    #[test]
    fn llm_slots_are_per_origin() {
        let _g = reset();
        legacy("Claro LLM", "https://a.test.invalid", "sk-a");
        let a = Slot::llm("https://a.test.invalid");
        let b = Slot::llm("https://b.test.invalid");
        assert_eq!(get(&a).as_deref(), Some("sk-a"));
        assert!(!has(&b));
        assert_eq!(get(&b), None);
    }

    #[test]
    fn rejects_malformed_keys_before_touching_keychain() {
        let _g = reset();
        let slot = Slot::stt("t-groq", "Claro ASR T-Groq");
        assert!(set(&slot, &"a".repeat(513)).is_err());
        assert!(set(&slot, "abc\ndef").is_err());
        assert!(backend::ITEMS.lock().unwrap().is_none());
    }

    #[test]
    fn index_matches_whole_slot_names() {
        assert!(index_contains("stt:gemini,stt:groq", "stt:groq"));
        assert!(!index_contains("stt:groqx", "stt:groq"));
        assert!(!index_contains("", "stt:groq"));
    }
}
