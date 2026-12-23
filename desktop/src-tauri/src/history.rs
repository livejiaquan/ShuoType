//! 聽寫歷史（~/.shuotype/history.jsonl），自 prototype/history.py 移植。
//! 核心格式不變：{"ts","duration_s","raw","text","status"}；新增欄位一律可選，
//! 舊讀取器可直接忽略。檔案 0600、目錄 0700。

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::polish::PolishMetadata;
use crate::private_file::write_atomic;

static HISTORY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 與設定檔同一個資料夾（正式為 `~/.shuotype/`，測試為測試用設定資料夾）。
pub fn history_path() -> PathBuf {
    crate::settings::config_path().with_file_name("history.jsonl")
}

pub struct NewEntry<'a> {
    pub raw: &'a str,
    pub text: &'a str,
    pub duration_s: f64,
    pub status: &'a str,
    /// 各階段耗時（ms），例如 {"stt": 812, "polish": 1430}
    pub timings: Option<Value>,
    /// 可選的後處理稽核資訊；舊 JSONL reader 會忽略這個新增欄位。
    pub polish: Option<PolishMetadata>,
}

pub fn append_entry(entry: NewEntry, path: &Path) -> anyhow::Result<Value> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    if let Some(dir) = path.parent() {
        crate::private_file::ensure_private_dir(dir)?;
    }

    let ts = chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string();
    let mut record = json!({
        // 單筆刪除用的識別碼；字串，前端拿到的數字不會失準。
        "id": next_delivery_id().to_string(),
        "ts": ts,
        "duration_s": (entry.duration_s * 10.0).round() / 10.0,
        "raw": entry.raw,
        "text": entry.text,
        "status": entry.status,
        "data_receipt": [],
    });
    if let Some(mut t) = entry.timings {
        if let Some(mode) = t.as_object_mut().and_then(|object| object.remove("mode")) {
            record["mode"] = mode;
        }
        if let Some(language) = t
            .as_object_mut()
            .and_then(|object| object.remove("target_language"))
        {
            if !language.is_null() {
                record["target_language"] = language;
            }
        }
        if let Some(receipt) = t
            .as_object_mut()
            .and_then(|object| object.remove("data_receipt"))
        {
            record["data_receipt"] = receipt;
        }
        if let Some(anchors) = t
            .as_object_mut()
            .and_then(|object| object.remove("intent_anchors"))
        {
            record["intent_anchors"] = anchors;
        }
        if let Some(id) = t.get("delivery_id").and_then(Value::as_u64) {
            record["delivery_id"] = id.into();
        }
        if t.get("recording_save_failed").and_then(Value::as_bool) == Some(true) {
            record["recording_save_failed"] = true.into();
        }
        if let Some(id) = t.get("recording_id").and_then(Value::as_str) {
            record["recording_id"] = id.into();
        }
        record["timings"] = t;
    }
    if let Some(metadata) = entry.polish {
        // 扁平欄位方便 History UI 與外部 JSONL 工具取用；完整物件保留
        // fallback reason / changed 等稽核資訊。兩者都不含螢幕上下文。
        record["polish_mode"] = serde_json::to_value(metadata.mode)?;
        record["polish_outcome"] = serde_json::to_value(metadata.outcome)?;
        record["polish_changed"] = Value::Bool(metadata.changed);
        if let Some(provider) = &metadata.provider {
            record["polish_provider"] = Value::String(provider.clone());
        }
        record["polish"] = serde_json::to_value(metadata)?;
    }

    // 隱私開關只影響正式 history；測試傳入的獨立 temp path 仍可驗證序列化。
    let mut pruned_with = None;
    if path == history_path() {
        let settings = crate::settings::Settings::load();
        if !settings.history_enabled() || settings.history_retention() == "none" {
            return Ok(record);
        }
        prune_locked(path, settings.history_retention(), chrono::Utc::now())?;
        pruned_with = Some(settings.history_retention().to_owned());
    }

    let f = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    f.set_permissions(fs::Permissions::from_mode(0o600))?;
    let mut line = serde_json::to_string(&record)?;
    line.push('\n');
    append_line_with(&f, &line, |mut file, bytes| file.write_all(bytes))?;
    f.sync_all()?;
    drop(f);
    // 寫入前剛整理過；只有這段期間保留期限被改掉才要再整理（剛寫的這筆不會過期），
    // 不必每次聽寫都把整個檔再讀一遍。
    if let Some(before) = pruned_with {
        let settings = crate::settings::Settings::load();
        if settings.history_retention() != before {
            prune_locked(path, settings.history_retention(), chrono::Utc::now())?;
        }
    }
    Ok(record)
}

/// 在檔尾接一行。上次寫到一半（磁碟滿、斷電）留下沒有換行的殘行時先補換行，
/// 這筆才不會跟殘行黏成一行而一起讀不到；這次寫入失敗就截回原長度，不留下新的殘行。
/// `file` 須以 read＋append 開啟（O_APPEND：不論游標在哪都寫在檔尾）。
fn append_line_with(
    file: &fs::File,
    line: &str,
    write: impl FnOnce(&fs::File, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    let len = file.metadata()?.len();
    let mut last = [0u8; 1];
    let needs_newline = len > 0 && {
        file.read_exact_at(&mut last, len - 1)?;
        last[0] != b'\n'
    };
    let bytes = if needs_newline {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.push(b'\n');
        bytes.extend_from_slice(line.as_bytes());
        std::borrow::Cow::Owned(bytes)
    } else {
        std::borrow::Cow::Borrowed(line.as_bytes())
    };
    if let Err(error) = write(file, &bytes) {
        if file.set_len(len).is_err() {
            tracing::warn!("history append failed and could not be rolled back");
        }
        return Err(error);
    }
    Ok(())
}

pub fn prune(path: &Path, retention: &str) -> anyhow::Result<()> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    prune_locked(path, retention, chrono::Utc::now())
}

/// The periodic worker and every read use the latest policy, even when saving is off.
pub fn prune_current(path: &Path) -> anyhow::Result<()> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    prune_current_locked(path)
}

fn prune_current_locked(path: &Path) -> anyhow::Result<()> {
    let settings = crate::settings::Settings {
        raw: crate::settings::read_config(&path.with_file_name("config.json"))?,
    };
    prune_locked(path, settings.history_retention(), chrono::Utc::now())
}

fn prune_locked(
    path: &Path,
    retention: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<()> {
    let Some(content) = read_for_retention(path, retention)? else {
        return Ok(());
    };
    let lines = kept_lines(&content, retention, now);
    if lines.len() != content.lines().count() {
        write_lines(path, &lines)?;
    }
    Ok(())
}

fn retention_hours(retention: &str) -> Option<i64> {
    match retention {
        "30d" => Some(30 * 24),
        "7d" => Some(7 * 24),
        "24h" => Some(24),
        "none" => Some(0),
        _ => None,
    }
}

/// 永久保留或檔案不存在 → None。
fn read_for_retention(path: &Path, retention: &str) -> anyhow::Result<Option<String>> {
    if retention_hours(retention).is_none() {
        return Ok(None);
    }
    Ok(read_history(path)?)
}

fn kept_lines(content: &str, retention: &str, now: chrono::DateTime<chrono::Utc>) -> Vec<String> {
    let Some(hours) = retention_hours(retention) else {
        return content.lines().map(str::to_owned).collect();
    };
    let cutoff = now - chrono::Duration::hours(hours);
    content
        .lines()
        .filter(|line| {
            if hours == 0 {
                return false;
            }
            serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|row| {
                    row["ts"]
                        .as_str()
                        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                })
                .is_some_and(|ts| ts >= cutoff)
        })
        .map(str::to_owned)
        .collect()
}

/// 改成 `retention` 時會刪掉幾筆既有紀錄（設定頁確認用；不改檔案）。
pub fn count_pruned(path: &Path, retention: &str) -> anyhow::Result<usize> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    let Some(content) = read_for_retention(path, retention)? else {
        return Ok(0);
    };
    let total = content
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    let kept = kept_lines(&content, retention, chrono::Utc::now())
        .iter()
        .filter(|line| !line.trim().is_empty())
        .count();
    Ok(total.saturating_sub(kept))
}

pub fn next_delivery_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let clock = chrono::Utc::now().timestamp_millis().max(0) as u64 * 1000;
    let previous = LAST
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
            Some(clock.max(last + 1))
        })
        .unwrap();
    clock.max(previous + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PostEdit {
    pub inserted_chars: u64,
    pub changed_chars: u64,
}

pub fn record_post_edit(id: u64, metric: PostEdit, path: &Path) -> anyhow::Result<()> {
    update_delivery(id, "post_edit", serde_json::to_value(metric)?, path)
}

pub fn record_reverted(id: u64, path: &Path) -> anyhow::Result<()> {
    update_delivery(id, "reverted_to_raw", true.into(), path)
}

fn update_delivery(id: u64, key: &str, value: Value, path: &Path) -> anyhow::Result<()> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    let Some(content) = read_history(path)? else {
        return Ok(());
    };
    let mut found = false;
    let mut lines = Vec::new();
    for line in content.lines() {
        if let Ok(mut record) = serde_json::from_str::<Value>(line) {
            if record["delivery_id"].as_u64() == Some(id) {
                record[key] = value.clone();
                lines.push(serde_json::to_string(&record)?);
                found = true;
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    if !found {
        return Ok(());
    }
    write_lines(path, &lines)
}

fn write_lines(path: &Path, lines: &[String]) -> anyhow::Result<()> {
    let content = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    Ok(write_atomic(path, "jsonl.tmp", content.as_bytes())?)
}

/// 重啟後仍可貼上最後成功結果；舊紀錄僅補數字識別碼，全文不另存。
pub fn last_successful(path: &Path) -> anyhow::Result<Option<crate::inject::DeliveredText>> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    prune_current_locked(path)?;
    let Some(content) = read_history(path)? else {
        return Ok(None);
    };
    let mut lines: Vec<String> = content.lines().map(str::to_owned).collect();
    for i in (0..lines.len()).rev() {
        let Ok(mut record) = serde_json::from_str::<Value>(&lines[i]) else {
            continue;
        };
        if record["status"] != "pasted" {
            continue;
        }
        let Some(text) = record["text"]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
        else {
            continue;
        };
        let raw = record["raw"].as_str().unwrap_or(&text).to_owned();
        let id = if let Some(id) = record["delivery_id"].as_u64() {
            id
        } else {
            let id = next_delivery_id();
            record["delivery_id"] = id.into();
            lines[i] = serde_json::to_string(&record)?;
            write_lines(path, &lines)?;
            id
        };
        return Ok(Some(crate::inject::DeliveredText { raw, text, id }));
    }
    Ok(None)
}

pub fn clear(path: &Path) -> anyhow::Result<()> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// 一筆紀錄的識別碼（歷史頁單筆刪除用）。新紀錄寫入時就有 `id`；舊紀錄沒有，就用寫入後
/// 不會再變的欄位算一個。`delivery_id`（重開後「貼上上一筆」才補）、`post_edit`、
/// `reverted_to_raw` 是之後可能補寫的欄位，不算進去，補寫後仍認得同一筆。
fn entry_id(record: &Value) -> String {
    if let Some(id) = record["id"].as_str() {
        return id.to_owned();
    }
    let key = json!([
        record["ts"],
        record["status"],
        record["raw"],
        record["text"],
        record["duration_s"],
        record["recording_id"]
    ])
    .to_string();
    // FNV-1a：只求同樣內容每次都算出同一個值，不做安全用途。
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("legacy-{hash:016x}")
}

pub const DELETE_NOT_FOUND: &str = "找不到這筆紀錄，可能已經刪除或過期。";

/// 刪掉的那筆留下的線索：呼叫端用 `delivery_id` 收掉記憶體裡同一段文字（⌃⌘V、⌃⌘Z、
/// 待取卡片）；`orphaned_recording` 只有在沒有其他紀錄還用這段錄音時才有
/// （重新辨識完成的那筆和原本失敗的那筆共用同一段錄音）。
#[derive(Debug)]
pub struct DeletedEntry {
    pub delivery_id: Option<u64>,
    pub orphaned_recording: Option<String>,
}

/// 在整個檔案裡找 `id` 那一筆：回傳它、其餘行（原字串）與其餘行用到的錄音。找不到回 None。
fn split_entry(
    content: &str,
    id: &str,
) -> Option<(Value, Vec<String>, std::collections::HashSet<String>)> {
    let mut removed = None;
    let mut recordings_in_use = std::collections::HashSet::new();
    let mut lines = Vec::new();
    for line in content.lines() {
        let record = serde_json::from_str::<Value>(line).ok();
        if let Some(record) = record {
            if removed.is_none() && entry_id(&record) == id {
                removed = Some(record);
                continue;
            }
            if let Some(recording) = record["recording_id"].as_str() {
                recordings_in_use.insert(recording.to_owned());
            }
        }
        lines.push(line.to_owned());
    }
    removed.map(|record| (record, lines, recordings_in_use))
}

fn orphaned_recording(
    record: &Value,
    recordings_in_use: &std::collections::HashSet<String>,
) -> Option<String> {
    record["recording_id"]
        .as_str()
        .filter(|recording| !recordings_in_use.contains(*recording))
        .map(str::to_owned)
}

fn read_or_empty(path: &Path) -> anyhow::Result<String> {
    Ok(read_history(path)?.unwrap_or_default())
}

/// 讀整個歷史檔；檔案不存在回 None。
fn read_history(path: &Path) -> std::io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(lossy_utf8(bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 斷電或當機可能讓最後一筆停在中文字的中間，那幾個位元組不是合法 UTF-8。
/// 整檔照嚴格 UTF-8 解會讓所有紀錄一起讀不到；改成只把壞掉的位元組換成替代字元，
/// 那一行解析不了、照壞行略過，其他紀錄照常可讀。
fn lossy_utf8(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// 刪除一筆（`id` 是讀歷史時每筆帶的 `id`）。與 append 同一把鎖、整檔改寫後原子換上，
/// 同時寫入的聽寫不會遺失；其他行原封不動（選單列照行讀 ts／status／text）。
/// 找不到就回錯誤，檔案不動。
pub fn delete_entry(id: &str, path: &Path) -> anyhow::Result<DeletedEntry> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    let content = read_or_empty(path)?;
    let Some((record, lines, recordings_in_use)) = split_entry(&content, id) else {
        anyhow::bail!(DELETE_NOT_FOUND);
    };
    write_lines(path, &lines)?;
    Ok(DeletedEntry {
        delivery_id: record["delivery_id"].as_u64(),
        orphaned_recording: orphaned_recording(&record, &recordings_in_use),
    })
}

/// 刪掉這筆會不會連錄音一起刪（確認對話框的文案用）。看整個檔案，跟 `delete_entry`
/// 同一套判斷：歷史頁只載入了搜尋結果或最近一頁，看不到共用同一段錄音的另一筆。只讀不改。
pub fn deletes_recording(id: &str, path: &Path) -> anyhow::Result<bool> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    let content = read_or_empty(path)?;
    let Some((record, _, recordings_in_use)) = split_entry(&content, id) else {
        anyhow::bail!(DELETE_NOT_FOUND);
    };
    Ok(orphaned_recording(&record, &recordings_in_use).is_some())
}

/// Search every retained record before limiting results. Preserve file order.
pub fn search_recent(n: usize, query: Option<&str>, path: &Path) -> anyhow::Result<Vec<Value>> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    prune_current_locked(path)?;
    let query = query
        .filter(|query| !query.is_empty())
        .map(str::to_lowercase);
    // 沒有搜尋字只要最後 n 行：從檔尾往前讀，不必每次都讀整個檔。
    let content = if query.is_none() {
        fs::File::open(path).and_then(|mut file| read_tail_lines(&mut file, n, TAIL_CHUNK))
    } else {
        fs::read(path).map(lossy_utf8)
    };
    let content = match content {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut rows: Vec<Value> = content
        .lines()
        .rev()
        .take(if query.is_none() { n } else { usize::MAX })
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| {
            query.as_ref().is_none_or(|query| {
                ["text", "raw"].iter().any(|key| {
                    row[key]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(query)
                })
            })
        })
        .take(n)
        .collect();
    rows.reverse();
    // 舊紀錄沒有 id：補上算出來的那個，歷史頁才能單筆刪除（不寫回檔案）。
    for row in &mut rows {
        if !row["id"].is_string() {
            row["id"] = entry_id(row).into();
        }
    }
    Ok(rows)
}

const TAIL_CHUNK: u64 = 64 * 1024;

/// 只讀檔尾至少 `n` 行的原文，不拿 HISTORY_LOCK、不整理保留期。
/// 給只要近期統計、不必整檔讀進來的地方（例如服務清單的速度中位數）。
pub(crate) fn read_tail(n: usize, path: &Path) -> std::io::Result<String> {
    fs::File::open(path).and_then(|mut file| read_tail_lines(&mut file, n, TAIL_CHUNK))
}

/// 檔尾的一段文字，至少含最後 `n` 行（`str::lines` 的切法；檔案不足 n 行就是整個檔）。
/// 從檔尾每次往前讀 `chunk` 位元組，夠了就停；開頭可能切在行中間，那段丟掉。
/// 以 `\n` 切開的 UTF-8 不會切斷多位元組字元。
fn read_tail_lines(file: &mut fs::File, n: usize, chunk: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let len = file.metadata()?.len();
    let mut start = len;
    // 由後往前讀到的區塊，最後倒過來接一次：每塊只複製一次，不必每讀一塊就把已讀的檔尾整段搬一次。
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    let mut newlines = 0usize;
    let ends_with_newline = len > 0 && {
        file.seek(SeekFrom::Start(len - 1))?;
        let mut last = [0u8; 1];
        file.read_exact(&mut last)?;
        last[0] == b'\n'
    };
    // 第一個換行之後都是完整的行：換行數 - 1，檔尾沒有換行時再加最後那行。
    let complete_lines = |newlines: usize| newlines - 1 + usize::from(!ends_with_newline);
    while start > 0 && (newlines == 0 || complete_lines(newlines) < n) {
        let from = start.saturating_sub(chunk);
        let mut block = vec![0u8; (start - from) as usize];
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut block)?;
        newlines += block.iter().filter(|byte| **byte == b'\n').count();
        blocks.push(block);
        start = from;
    }
    let mut tail = Vec::with_capacity(blocks.iter().map(Vec::len).sum());
    for block in blocks.iter().rev() {
        tail.extend_from_slice(block);
    }
    if start > 0 {
        let first = tail.iter().position(|byte| *byte == b'\n').unwrap_or(0);
        tail.drain(..=first);
    }
    Ok(lossy_utf8(tail))
}

#[derive(Default, serde::Serialize)]
pub struct UsageStats {
    pub total_dictations: u64,
    pub total_characters: u64,
    pub total_duration_s: f64,
    pub timed_characters: u64,
    pub active_days: u64,
    pub current_streak: u64,
    pub longest_streak: u64,
    pub skipped_records: u64,
    pub missing_duration: u64,
    pub first_day: Option<String>,
    pub daily: Vec<UsageDay>,
    pub today: String,
}

#[derive(serde::Serialize)]
pub struct UsageDay {
    pub date: String,
    pub count: u64,
}

/// Aggregate every retained entry; never send transcript content to the dashboard.
/// Local dates are consistent with the user's current timezone, including DST.
pub fn usage_stats(path: &Path) -> anyhow::Result<UsageStats> {
    let _guard = HISTORY_LOCK.lock().unwrap();
    prune_current_locked(path)?;
    let today = chrono::Local::now().date_naive();
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UsageStats {
                today: today.to_string(),
                ..Default::default()
            });
        }
        Err(error) => return Err(error.into()),
    };
    summarize_usage(std::io::BufReader::new(file), today)
}

fn summarize_usage(
    reader: impl std::io::BufRead,
    today: chrono::NaiveDate,
) -> anyhow::Result<UsageStats> {
    use std::collections::BTreeMap;
    let mut stats = UsageStats {
        today: today.to_string(),
        ..Default::default()
    };
    let mut days = BTreeMap::<chrono::NaiveDate, u64>::new();
    for line in reader.split(b'\n') {
        let line = lossy_utf8(line?);
        if line.trim().is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(&line) else {
            stats.skipped_records += 1;
            continue;
        };
        if !matches!(
            record["status"].as_str(),
            Some("pasted" | "paste_failed" | "focus_changed")
        ) {
            continue;
        }
        let Some(text) = record["text"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
        else {
            continue;
        };
        let date = record["ts"]
            .as_str()
            .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
            .map(|ts| ts.with_timezone(&chrono::Local).date_naive());
        let Some(date) = date.filter(|date| *date <= today) else {
            stats.skipped_records += 1;
            continue;
        };
        let characters = text.chars().filter(|c| !c.is_whitespace()).count() as u64;
        stats.total_dictations += 1;
        stats.total_characters += characters;
        if let Some(seconds) = record["duration_s"]
            .as_f64()
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        {
            stats.total_duration_s += seconds;
            stats.timed_characters += characters;
        } else {
            stats.missing_duration += 1;
        }
        *days.entry(date).or_default() += 1;
    }
    stats.active_days = days.len() as u64;
    stats.first_day = days.keys().next().map(ToString::to_string);
    let mut previous = None;
    let mut streak = 0;
    for date in days.keys() {
        streak = if previous == date.pred_opt() {
            streak + 1
        } else {
            1
        };
        stats.longest_streak = stats.longest_streak.max(streak);
        previous = Some(*date);
    }
    // Yesterday's streak stays live until the user has had today to continue it.
    let mut cursor = if days.contains_key(&today) {
        Some(today)
    } else {
        today.pred_opt()
    };
    while let Some(date) = cursor.filter(|date| days.contains_key(date)) {
        stats.current_streak += 1;
        cursor = date.pred_opt();
    }
    stats.daily = days
        .into_iter()
        .map(|(date, count)| UsageDay {
            date: date.to_string(),
            count,
        })
        .collect();
    Ok(stats)
}

#[cfg(test)]
mod tests {
    #[test]
    fn batch_b_history_marks_failed_recording_without_retry_id() {
        let path = std::env::temp_dir()
            .join(format!("shuotype-save-failure-{}", next_delivery_id()))
            .join("history.jsonl");
        let row = append_entry(
            NewEntry {
                raw: "原文",
                text: "結果",
                duration_s: 400.0,
                status: "pasted",
                timings: Some(json!({"recording_id":null,"recording_save_failed":true})),
                polish: None,
            },
            &path,
        )
        .unwrap();
        assert_eq!(row["recording_save_failed"], true);
        assert!(row.get("recording_id").is_none());
        assert_eq!(
            search_recent(1, None, &path).unwrap()[0]["recording_save_failed"],
            true
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn p02_periodic_cleanup_uses_new_policy_without_new_dictations() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let config = path.with_file_name("config.json");
        fs::write(
            &config,
            r#"{"history_enabled":false,"history_retention":"forever"}"#,
        )
        .unwrap();
        let expired = json!({"ts":(chrono::Utc::now() - chrono::Duration::hours(25)).to_rfc3339(),"text":"expired","status":"pasted"});
        let recent = json!({"ts":chrono::Utc::now().to_rfc3339(),"text":"keep","status":"pasted"});
        fs::write(&path, format!("{expired}\n{recent}\n")).unwrap();
        prune_current(&path).unwrap();
        assert_eq!(search_recent(200, None, &path).unwrap().len(), 2);
        fs::write(
            &config,
            r#"{"history_enabled":false,"history_retention":"24h"}"#,
        )
        .unwrap();
        prune_current(&path).unwrap();
        assert_eq!(search_recent(200, None, &path).unwrap()[0]["text"], "keep");
        assert!(!fs::read_to_string(&path).unwrap().contains("expired"));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn p02_reads_search_replay_and_stats_enforce_current_retention_while_disabled() {
        for read in 0..4 {
            let path = temp_path();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                path.with_file_name("config.json"),
                r#"{"history_enabled":false,"history_retention":"24h"}"#,
            )
            .unwrap();
            let expired = json!({"ts":(chrono::Utc::now() - chrono::Duration::hours(25)).to_rfc3339(),"text":"expired","raw":"expired","status":"pasted","duration_s":1});
            fs::write(&path, format!("{expired}\n")).unwrap();
            match read {
                0 => assert!(search_recent(200, None, &path).unwrap().is_empty()),
                1 => assert!(search_recent(200, Some("expired"), &path)
                    .unwrap()
                    .is_empty()),
                2 => assert!(last_successful(&path).unwrap().is_none()),
                _ => assert_eq!(usage_stats(&path).unwrap().total_dictations, 0),
            }
            assert!(
                fs::read_to_string(&path).unwrap().is_empty(),
                "expired content must also be pruned from disk"
            );
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn batch_f_permission_error_is_not_empty_history() {
        let dir = crate::test_support::TempDir::new("shuotype-unreadable");
        let path = dir.join("history.jsonl");
        fs::write(&path, "synthetic").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let result = search_recent(200, None, &path);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(path).unwrap();
        assert!(result.is_err());
    }
    #[test]
    fn batch_g_search_finds_old_raw_case_insensitively_and_caps_matches() {
        let dir = crate::test_support::TempDir::new("shuotype-search");
        let path = dir.join("history.jsonl");
        let lines: Vec<String> = (0..450).map(|i| json!({"text":format!("entry {i}"),"raw":if i < 250 {"Older MATCH"} else {"recent"},"i":i}).to_string()).collect();
        fs::write(&path, lines.join("\n")).unwrap();
        let rows = search_recent(200, Some("older match"), &path).unwrap();
        assert_eq!(rows.len(), 200);
        assert_eq!(rows[0]["i"], 50);
        assert_eq!(rows[199]["i"], 249);
        assert_eq!(search_recent(200, None, &path).unwrap()[0]["i"], 250);
        fs::remove_file(path).unwrap();
    }

    use super::*;

    #[test]
    fn rewrite_history_never_contains_selected_original() {
        let path = temp_path();
        let row = append_entry(NewEntry { raw:"縮短這段", text:"改寫結果", duration_s:1.0,
            status:"pasted", timings:Some(json!({"mode":"rewrite", "data_receipt":[{"fields":["instruction","selected_text"], "selected_text_chars":6}]})), polish:None }, &path).unwrap();
        assert_eq!(row["mode"], "rewrite");
        let serialized = fs::read_to_string(&path).unwrap();
        assert!(!serialized.contains("機密選取原文"));
        assert_eq!(row["data_receipt"][0]["selected_text_chars"], 6);
    }

    #[test]
    fn retention_prunes_expired_rows_atomically() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            concat!(
                "{\"ts\":\"2026-10-01T00:00:00Z\"}\n",
                "{\"ts\":\"2026-10-04T00:00:00Z\"}\n"
            ),
        )
        .unwrap();
        prune_locked(
            &path,
            "24h",
            chrono::DateTime::parse_from_rfc3339("2026-10-04T12:00:00Z")
                .unwrap()
                .to_utc(),
        )
        .unwrap();
        let rows = search_recent(10, None, &path).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["ts"], "2026-10-04T00:00:00Z");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        prune_locked(&path, "none", chrono::Utc::now()).unwrap();
        assert!(fs::read_to_string(&path).unwrap().is_empty());
    }

    #[test]
    fn count_pruned_reports_rows_a_shorter_retention_would_delete_without_touching_the_file() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = chrono::Utc::now();
        let row = |days: i64| {
            format!(
                "{{\"ts\":\"{}\"}}\n",
                (now - chrono::Duration::days(days)).to_rfc3339()
            )
        };
        let content = [row(40), row(10), row(3), row(0)].concat();
        fs::write(&path, &content).unwrap();
        assert_eq!(count_pruned(&path, "forever").unwrap(), 0);
        assert_eq!(count_pruned(&path, "30d").unwrap(), 1);
        assert_eq!(count_pruned(&path, "7d").unwrap(), 2);
        assert_eq!(count_pruned(&path, "24h").unwrap(), 3);
        assert_eq!(count_pruned(&path, "none").unwrap(), 4);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        assert_eq!(
            count_pruned(&path.with_file_name("missing.jsonl"), "24h").unwrap(),
            0
        );
    }

    #[test]
    fn receipt_and_anchor_counts_serialize_without_content() {
        let path = temp_path();
        let row = append_entry(
            NewEntry {
                raw: "原文",
                text: "結果",
                duration_s: 1.0,
                status: "pasted",
                timings: Some(
                    json!({"data_receipt":[{"service":"Gemini","host":"example.com",
                "fields":["transcript","app_category"],"chars":2,"keyterms":0}],
                "intent_anchors":{"added":1,"removed":2}}),
                ),
                polish: None,
            },
            &path,
        )
        .unwrap();
        assert_eq!(row["data_receipt"][0]["host"], "example.com");
        assert_eq!(row["intent_anchors"]["removed"], 2);
        assert!(row["timings"].get("data_receipt").is_none());
        let disk = fs::read_to_string(path).unwrap();
        assert!(disk.contains("\"chars\":2"));
        assert!(!disk.contains("cursor_before\":\""));
    }

    #[test]
    fn replay_after_restart_uses_the_last_success_and_migrates_only_its_numeric_id() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!(
                "{}{}invalid\n",
                usage_line("2026-10-03", "pasted", "上一筆", 1.0),
                usage_line("2026-10-04", "cancelled", "取消", 1.0)
            ),
        )
        .unwrap();
        let result = last_successful(&path).unwrap().unwrap();
        assert_eq!(result.text, "上一筆");
        assert_eq!(result.raw, "上一筆");
        assert_eq!(last_successful(&path).unwrap().unwrap().id, result.id);
        record_reverted(result.id, &path).unwrap();
        assert_eq!(
            search_recent(3, None, &path).unwrap()[0]["reverted_to_raw"],
            true
        );
        assert!(fs::read_to_string(&path).unwrap().ends_with("invalid\n"));
        clear(&path).unwrap();
        assert!(last_successful(&path).unwrap().is_none());
        assert!(!path.exists());
    }

    #[test]
    fn delivery_updates_only_numbers_and_flags_and_never_recreates_cleared_history() {
        let path = temp_path();
        let id = next_delivery_id();
        let other = next_delivery_id();
        assert!(other > id);
        for id in [id, other] {
            append_entry(
                NewEntry {
                    raw: "原文",
                    text: "結果",
                    duration_s: 1.0,
                    status: "pasted",
                    timings: Some(json!({"delivery_id": id})),
                    polish: None,
                },
                &path,
            )
            .unwrap();
        }
        record_post_edit(
            id,
            PostEdit {
                inserted_chars: 2,
                changed_chars: 0,
            },
            &path,
        )
        .unwrap();
        record_reverted(id, &path).unwrap();
        let records = search_recent(2, None, &path).unwrap();
        assert_eq!(
            records[0]["post_edit"],
            json!({"inserted_chars":2,"changed_chars":0})
        );
        assert_eq!(records[0]["reverted_to_raw"], true);
        assert!(records[1].get("post_edit").is_none());
        assert_eq!(records[0]["raw"], "原文");
        assert_eq!(records[0]["text"], "結果");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        clear(&path).unwrap();
        record_post_edit(
            id,
            PostEdit {
                inserted_chars: 2,
                changed_chars: 1,
            },
            &path,
        )
        .unwrap();
        record_reverted(id, &path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn usage_stats_never_serialize_transcript_text() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 4).unwrap();
        let line = usage_line("2026-10-04", "pasted", "文字", 1.0);
        let stats = summarize_usage(line.as_bytes(), today).unwrap();
        assert_eq!(stats.total_dictations, 1);
        let serialized = serde_json::to_string(&stats).unwrap();
        assert!(!serialized.contains("文字"));
    }

    fn usage_line(date: &str, status: &str, text: &str, duration: f64) -> String {
        use chrono::TimeZone;
        let noon = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let ts = chrono::Local
            .from_local_datetime(&noon)
            .single()
            .unwrap()
            .to_rfc3339();
        format!(
            "{}\n",
            json!({ "ts": ts, "status": status, "text": text, "duration_s": duration })
        )
    }

    #[test]
    fn usage_covers_all_history_and_distinguishes_failures_and_missing_durations() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 2).unwrap();
        let mut lines = usage_line("2026-09-30", "pasted", "你好 A", 2.0).repeat(600);
        lines.push_str(&usage_line("2026-10-01", "paste_failed", "文字", -1.0));
        lines.push_str(&usage_line("2026-10-02", "cancelled", "不要計入", 8.0));
        lines.push_str(&usage_line("2026-10-03", "pasted", "未來日期", 8.0));
        lines.push_str("invalid\n");
        let stats = summarize_usage(lines.as_bytes(), today).unwrap();
        assert_eq!(stats.total_dictations, 601);
        assert_eq!(stats.total_characters, 1802);
        assert_eq!(stats.total_duration_s, 1200.0);
        assert_eq!(stats.timed_characters, 1800);
        assert_eq!(stats.active_days, 2);
        assert_eq!(stats.current_streak, 2);
        assert_eq!(stats.longest_streak, 2);
        assert_eq!(stats.missing_duration, 1);
        assert_eq!(stats.skipped_records, 2);
    }

    #[test]
    fn usage_resets_after_history_clear_and_streaks_do_not_bridge_gaps() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let lines = ["2026-09-28", "2026-09-29", "2026-10-01", "2026-10-02"]
            .map(|date| usage_line(date, "pasted", "字", 1.0))
            .join("");
        let stats = summarize_usage(lines.as_bytes(), today).unwrap();
        assert_eq!(stats.current_streak, 0);
        assert_eq!(stats.longest_streak, 2);
        assert_eq!(stats.active_days, 4);
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, lines).unwrap();
        clear(&path).unwrap();
        assert_eq!(usage_stats(&path).unwrap().total_dictations, 0);
    }

    /// 暫存資料夾裡的 history.jsonl；離開測試（含失敗）連資料夾一起刪掉。
    struct TempHistory {
        _dir: crate::test_support::TempDir,
        path: PathBuf,
    }

    impl std::ops::Deref for TempHistory {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl AsRef<Path> for TempHistory {
        fn as_ref(&self) -> &Path {
            &self.path
        }
    }

    fn temp_path() -> TempHistory {
        let dir = crate::test_support::TempDir::new("shuotype-hist");
        let path = dir.join("history.jsonl");
        TempHistory { _dir: dir, path }
    }

    // 對應 prototype/tests/test_history.py::test_append_creates_file_and_returns_entry
    #[test]
    fn append_creates_file_and_returns_entry() {
        let path = temp_path();
        let e = append_entry(
            NewEntry {
                raw: "原始",
                text: "整理後",
                duration_s: 3.12,
                status: "pasted",
                timings: None,
                polish: None,
            },
            &path,
        )
        .unwrap();
        assert_eq!(e["raw"], "原始");
        assert_eq!(e["text"], "整理後");
        assert_eq!(e["duration_s"], 3.1);
        assert_eq!(e["status"], "pasted");
        assert!(path.exists());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// 上次寫到一半（磁碟滿、斷電）留下沒有換行的殘行：下一筆要另起一行，
    /// 不能跟殘行黏在一起而一起讀不到（保留期限整理時還會被當壞行刪掉）。
    #[test]
    fn append_after_partial_last_line_starts_a_new_line() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{\"ts\":\"2026-12-01T10:00:00+08:00\",\"te").unwrap();
        append_entry(
            NewEntry {
                raw: "",
                text: "下一筆",
                duration_s: 1.0,
                status: "pasted",
                timings: None,
                polish: None,
            },
            &path,
        )
        .unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.ends_with('\n'));
        let last: Value = serde_json::from_str(content.lines().last().unwrap()).unwrap();
        assert_eq!(last["text"], "下一筆");
        assert_eq!(
            search_recent(10, None, &path).unwrap().last().unwrap()["text"],
            "下一筆"
        );
    }

    /// 殘行停在中文字的中間（不是合法 UTF-8）：只有那一行讀不到，
    /// 其他紀錄的列表、搜尋、統計、保留期限整理與之後的寫入都照常。
    #[test]
    fn partial_line_cut_inside_a_character_does_not_hide_other_records() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = chrono::Local::now().to_rfc3339();
        let mut bytes = format!("{{\"ts\":\"{now}\",\"status\":\"pasted\",\"text\":\"前一筆\"}}\n")
            .into_bytes();
        bytes.extend_from_slice(format!("{{\"ts\":\"{now}\",\"text\":\"寫到一").as_bytes());
        bytes.extend_from_slice(&"半".as_bytes()[..2]);
        fs::write(&path, &bytes).unwrap();
        assert!(String::from_utf8(bytes).is_err());

        let texts = |rows: Vec<Value>| -> Vec<String> {
            rows.iter()
                .map(|row| row["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(texts(search_recent(10, None, &path).unwrap()), ["前一筆"]);
        assert_eq!(
            texts(search_recent(10, Some("前一"), &path).unwrap()),
            ["前一筆"]
        );
        let stats = usage_stats(&path).unwrap();
        assert_eq!((stats.total_dictations, stats.skipped_records), (1, 1));
        prune(&path, "7d").unwrap();

        append_entry(
            NewEntry {
                raw: "",
                text: "下一筆",
                duration_s: 1.0,
                status: "pasted",
                timings: None,
                polish: None,
            },
            &path,
        )
        .unwrap();
        assert_eq!(
            texts(search_recent(10, None, &path).unwrap()),
            ["前一筆", "下一筆"]
        );
    }

    /// 這次寫入失敗（例如磁碟滿只寫進一半）就截回原長度，不留下新的殘行。
    #[test]
    fn failed_append_truncates_back_to_previous_length() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{\"text\":\"前一筆\"}\n").unwrap();
        let before = fs::metadata(&path).unwrap().len();
        let file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&path)
            .unwrap();
        let error = append_line_with(&file, "{\"text\":\"這筆\"}\n", |mut file, bytes| {
            file.write_all(&bytes[..5])?;
            Err(std::io::Error::other("disk full"))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "disk full");
        assert_eq!(fs::metadata(&path).unwrap().len(), before);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"text\":\"前一筆\"}\n"
        );
    }

    /// 從檔尾讀最後 n 行，結果要與讀整個檔一致（含殘行、空行、中文、\r\n、分塊邊界）。
    #[test]
    fn tail_read_matches_full_read() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let contents = [
            "",
            "a",
            "a\n",
            "a\nb",
            "a\nb\n",
            "a\n\nb\n\n",
            "\n\n\n",
            "第一行\n第二行很長很長很長\n第三行",
            "{\"text\":\"一\"}\r\n{\"text\":\"二\"}\r\n",
            "很長的一行很長的一行很長的一行很長的一行\n短\n",
        ];
        for content in contents {
            fs::write(&path, content).unwrap();
            for n in 0..6 {
                let expected: Vec<&str> = content.lines().rev().take(n).collect();
                for chunk in [1, 2, 3, 5, 7, 64] {
                    let mut file = fs::File::open(&path).unwrap();
                    let tail = read_tail_lines(&mut file, n, chunk).unwrap();
                    let actual: Vec<&str> = tail.lines().rev().take(n).collect();
                    assert_eq!(actual, expected, "{content:?} n={n} chunk={chunk}");
                    assert!(content.ends_with(&tail));
                }
            }
        }
    }

    /// 跨很多塊：一行比好幾塊還長、中文字被切在兩塊之間、殘行在最前面那塊，
    /// 接起來要和原檔逐位元組相同，而且從完整的一行開始（殘行丟掉）。
    #[test]
    fn tail_read_joins_many_blocks_and_drops_the_partial_first_line() {
        let path = temp_path();
        let mut content = String::new();
        for i in 0..40 {
            content.push_str(&"很長的中文行".repeat(i % 7 + 1));
            content.push_str(&format!("{i}\n"));
        }
        content.push_str("最後一行沒有換行");
        fs::write(&path, &content).unwrap();
        for n in [1, 2, 5, 17, 40, 41, 100] {
            let expected: Vec<&str> = content.lines().rev().take(n).collect();
            for chunk in [1, 2, 3, 4, 5, 7, 11, 13, 64, 4096] {
                let mut file = fs::File::open(&path).unwrap();
                let tail = read_tail_lines(&mut file, n, chunk).unwrap();
                let actual: Vec<&str> = tail.lines().rev().take(n).collect();
                assert_eq!(actual, expected, "n={n} chunk={chunk}");
                assert!(content.ends_with(&tail), "n={n} chunk={chunk}");
                let begin = content.len() - tail.len();
                assert!(
                    begin == 0 || content.as_bytes()[begin - 1] == b'\n',
                    "n={n} chunk={chunk} 從行中間開始"
                );
            }
        }
    }

    /// 最近幾筆只讀檔尾：前面壞掉的內容不影響，也不必整檔讀進來。
    #[test]
    fn recent_without_query_reads_only_the_tail() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut content = String::new();
        for i in 0..2000 {
            content.push_str(&format!("{{\"text\":\"t{i}\",\"raw\":\"r{i}\"}}\n"));
        }
        fs::write(&path, &content).unwrap();
        let rows = search_recent(3, None, &path).unwrap();
        let texts: Vec<_> = rows
            .iter()
            .map(|row| row["text"].as_str().unwrap())
            .collect();
        assert_eq!(texts, ["t1997", "t1998", "t1999"]);
        let mut file = fs::File::open(&path).unwrap();
        assert!(read_tail_lines(&mut file, 3, TAIL_CHUNK).unwrap().len() as u64 <= TAIL_CHUNK);
        // 有搜尋字仍掃全部紀錄。
        let found = search_recent(5, Some("R15"), &path).unwrap();
        let texts: Vec<_> = found
            .iter()
            .map(|row| row["text"].as_str().unwrap())
            .collect();
        assert_eq!(texts, ["t1595", "t1596", "t1597", "t1598", "t1599"]);
        let found = search_recent(5, Some("r7"), &path).unwrap();
        assert_eq!(found.len(), 5);
        assert!(found
            .iter()
            .all(|row| row["raw"].as_str().unwrap().contains("r7")));
    }

    // 對應 test_read_recent_returns_last_n_in_order
    #[test]
    fn read_recent_returns_last_n_in_order() {
        let path = temp_path();
        for i in 0..5 {
            append_entry(
                NewEntry {
                    raw: "",
                    text: &format!("t{i}"),
                    duration_s: 1.0,
                    status: "pasted",
                    timings: None,
                    polish: None,
                },
                &path,
            )
            .unwrap();
        }
        let out = search_recent(3, None, &path).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0]["text"], "t2");
        assert_eq!(out[2]["text"], "t4");
    }

    // 對應 test_read_recent_missing_file_returns_empty
    #[test]
    fn read_recent_missing_file_returns_empty() {
        assert!(
            search_recent(10, None, Path::new("/nonexistent/shuotype/history.jsonl"))
                .unwrap()
                .is_empty()
        );
    }

    fn plain(text: &str, timings: Option<Value>, path: &Path) -> Value {
        append_entry(
            NewEntry {
                raw: text,
                text,
                duration_s: 1.0,
                status: "pasted",
                timings,
                polish: None,
            },
            path,
        )
        .unwrap()
    }

    /// 刪一筆只拿掉那一行：其他行一字不改、仍是一行一筆＋換行（選單列照 ts／status／text 讀）。
    #[test]
    fn delete_entry_removes_only_that_line_and_keeps_others_byte_identical() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 舊版（prototype）寫的行：沒有 id、空白與欄位順序不同。
        let legacy = r#"{"ts": "2026-10-01T09:00:00+08:00", "duration_s": 1.0, "raw": "舊的", "text": "舊的", "status": "pasted"}"#;
        fs::write(&path, format!("{legacy}\n")).unwrap();
        let first = plain("第一筆", None, &path);
        let target = plain("要刪的", Some(json!({"delivery_id": 77})), &path);
        let last = plain("最後一筆", None, &path);
        let before: Vec<String> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(before.len(), 4);
        assert!(first["id"].is_string() && target["id"].is_string());
        assert_ne!(first["id"], target["id"]);

        let deleted = delete_entry(target["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.delivery_id, Some(77));
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.ends_with('\n'));
        let expected = [&before[0], &before[1], &before[3]]
            .map(|line| format!("{line}\n"))
            .concat();
        assert_eq!(after, expected);
        let texts: Vec<_> = search_recent(10, None, &path)
            .unwrap()
            .iter()
            .map(|row| row["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(texts, ["舊的", "第一筆", "最後一筆"]);
        assert_eq!(last["text"], "最後一筆");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    /// 舊紀錄沒有 id：讀取時用寫入後不會變的欄位算一個，之後補上 delivery_id
    /// （重開後「貼上上一筆」會補）也還認得同一筆。
    #[test]
    fn legacy_rows_get_a_stable_id_that_survives_later_updates() {
        let path = temp_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            concat!(
                "{\"ts\":\"2026-10-01T09:00:00+08:00\",\"status\":\"cancelled\",\"text\":\"\",\"raw\":\"\",\"duration_s\":0.3}\n",
                "{\"ts\":\"2026-10-01T09:00:01+08:00\",\"status\":\"pasted\",\"text\":\"舊的\",\"raw\":\"舊的\",\"duration_s\":1.0}\n",
            ),
        )
        .unwrap();
        let rows = search_recent(10, None, &path).unwrap();
        let ids: Vec<_> = rows
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect();
        assert_ne!(ids[0], ids[1]);
        assert_eq!(
            search_recent(10, None, &path).unwrap()[1]["id"],
            ids[1].as_str()
        );
        // 「貼上上一筆」替舊紀錄補數字識別碼：這一行被改寫了，id 仍要一樣。
        let replay = last_successful(&path).unwrap().unwrap();
        assert_eq!(
            search_recent(10, None, &path).unwrap()[1]["id"],
            ids[1].as_str()
        );
        let deleted = delete_entry(&ids[1], &path).unwrap();
        assert_eq!(deleted.delivery_id, Some(replay.id));
        let rows = search_recent(10, None, &path).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["status"], "cancelled");
    }

    /// 找不到這筆（已刪、過期或檔案不在）：回清楚的錯誤，檔案不動、也不會被建出來。
    #[test]
    fn delete_entry_with_unknown_id_is_a_clean_error_and_touches_nothing() {
        let path = temp_path();
        let error = delete_entry("123", &path).unwrap_err();
        assert_eq!(error.to_string(), DELETE_NOT_FOUND);
        assert!(!path.exists());
        let row = plain("保留", None, &path);
        let content = fs::read_to_string(&path).unwrap();
        let error = delete_entry("not-an-id", &path).unwrap_err();
        assert_eq!(error.to_string(), DELETE_NOT_FOUND);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        // 同一筆刪兩次：第二次也是找不到。
        delete_entry(row["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(
            delete_entry(row["id"].as_str().unwrap(), &path)
                .unwrap_err()
                .to_string(),
            DELETE_NOT_FOUND
        );
    }

    /// 刪除與聽寫寫入同時發生：同一把鎖排序，剛寫進來的紀錄一筆都不能少。
    #[test]
    fn delete_entry_never_loses_a_concurrent_append() {
        let path = temp_path();
        let mut targets = Vec::new();
        for i in 0..20 {
            targets.push(plain(&format!("舊{i}"), None, &path)["id"].clone());
        }
        let appender = {
            let path = path.to_path_buf();
            std::thread::spawn(move || {
                for i in 0..60 {
                    plain(&format!("新{i}"), None, &path);
                }
            })
        };
        for id in targets.iter().step_by(2) {
            delete_entry(id.as_str().unwrap(), &path).unwrap();
        }
        appender.join().unwrap();
        let texts: Vec<String> = search_recent(500, None, &path)
            .unwrap()
            .iter()
            .map(|row| row["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(texts.len(), 10 + 60);
        for i in 0..60 {
            assert!(texts.contains(&format!("新{i}")), "lost 新{i}");
        }
        for i in 0..20 {
            assert_eq!(texts.contains(&format!("舊{i}")), i % 2 == 1, "舊{i}");
        }
    }

    /// 錄音跟著刪：只有沒有其他紀錄還用這段錄音時才交給呼叫端刪
    /// （重新辨識完成的那筆與原本失敗的那筆共用同一段錄音）。
    #[test]
    fn delete_entry_reports_audio_only_when_no_other_row_uses_it() {
        let path = temp_path();
        let failed = plain("", Some(json!({"recording_id": "a".repeat(32)})), &path);
        let recovered = plain("取回", Some(json!({"recording_id": "a".repeat(32)})), &path);
        let alone = plain("單獨", Some(json!({"recording_id": "b".repeat(32)})), &path);
        let none = plain("沒錄音", None, &path);
        let deleted = delete_entry(failed["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.orphaned_recording, None);
        let deleted = delete_entry(recovered["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.orphaned_recording, Some("a".repeat(32)));
        let deleted = delete_entry(alone["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.orphaned_recording, Some("b".repeat(32)));
        let deleted = delete_entry(none["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.orphaned_recording, None);
        assert_eq!(deleted.delivery_id, None);
    }

    /// 確認對話框的「錄音也會刪」由後端看整個檔案判斷：共用錄音的那筆不在歷史頁已載入的
    /// 範圍（搜尋結果、還沒載入更多）也算得到；只查不改檔案，結果與真正刪除時一致。
    #[test]
    fn deletes_recording_scans_whole_file_and_matches_delete_entry() {
        let path = temp_path();
        let failed = plain("", Some(json!({"recording_id": "a".repeat(32)})), &path);
        for index in 0..5 {
            plain(&format!("其他 {index}"), None, &path);
        }
        let recovered = plain("取回", Some(json!({"recording_id": "a".repeat(32)})), &path);
        let alone = plain("單獨", Some(json!({"recording_id": "b".repeat(32)})), &path);
        let none = plain("沒錄音", None, &path);
        let before = fs::read(&path).unwrap();
        assert!(!deletes_recording(recovered["id"].as_str().unwrap(), &path).unwrap());
        assert!(!deletes_recording(failed["id"].as_str().unwrap(), &path).unwrap());
        assert!(deletes_recording(alone["id"].as_str().unwrap(), &path).unwrap());
        assert!(!deletes_recording(none["id"].as_str().unwrap(), &path).unwrap());
        assert_eq!(fs::read(&path).unwrap(), before);
        let error = deletes_recording("legacy-0000000000000000", &path).unwrap_err();
        assert_eq!(error.to_string(), DELETE_NOT_FOUND);

        delete_entry(failed["id"].as_str().unwrap(), &path).unwrap();
        assert!(deletes_recording(recovered["id"].as_str().unwrap(), &path).unwrap());
        let deleted = delete_entry(recovered["id"].as_str().unwrap(), &path).unwrap();
        assert_eq!(deleted.orphaned_recording, Some("a".repeat(32)));
    }

    #[test]
    fn clear_is_idempotent_and_removes_history() {
        let path = temp_path();
        append_entry(
            NewEntry {
                raw: "原文",
                text: "原文",
                duration_s: 1.0,
                status: "pasted",
                timings: None,
                polish: None,
            },
            &path,
        )
        .unwrap();
        clear(&path).unwrap();
        clear(&path).unwrap();
        assert!(!path.exists());
    }

    // 對應 test_read_recent_skips_corrupt_lines
    #[test]
    fn read_recent_skips_corrupt_lines() {
        let path = temp_path();
        append_entry(
            NewEntry {
                raw: "",
                text: "good",
                duration_s: 1.0,
                status: "pasted",
                timings: None,
                polish: None,
            },
            &path,
        )
        .unwrap();
        {
            let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(b"{corrupt\n").unwrap();
        }
        let out = search_recent(10, None, &path).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["text"], "good");
    }

    // timings 欄位寫入且不影響其他欄位
    #[test]
    fn timings_field_is_recorded_when_present() {
        let path = temp_path();
        append_entry(
            NewEntry {
                raw: "r",
                text: "t",
                duration_s: 2.0,
                status: "pasted",
                timings: Some(json!({"stt": 812})),
                polish: None,
            },
            &path,
        )
        .unwrap();
        let out = search_recent(1, None, &path).unwrap();
        assert_eq!(out[0]["timings"]["stt"], 812);
    }

    #[test]
    fn optional_polish_metadata_is_written_and_old_shape_stays_valid() {
        use crate::polish::{PolishMetadata, PolishOutcome};
        use crate::settings::PolishMode;

        let path = temp_path();
        append_entry(
            NewEntry {
                raw: "先講結論，再講原因",
                text: "原因。結論。",
                duration_s: 2.0,
                status: "pasted",
                timings: None,
                polish: Some(PolishMetadata {
                    mode: PolishMode::Organize,
                    provider: Some("builtin".into()),
                    changed: true,
                    outcome: PolishOutcome::Changed,
                    fallback_reason: None,
                    fallback_detail: None,
                    codex_payload_started: None,
                    codex_policy_epoch: None,
                    codex_context_used: false,
                    http_request_started: false,
                }),
            },
            &path,
        )
        .unwrap();
        let out = search_recent(1, None, &path).unwrap();
        assert_eq!(out[0]["polish"]["mode"], "organize");
        assert_eq!(out[0]["polish"]["provider"], "builtin");
        assert_eq!(out[0]["polish"]["changed"], true);
        assert_eq!(out[0]["polish"]["outcome"], "changed");
        assert_eq!(out[0]["polish_mode"], "organize");
        assert_eq!(out[0]["polish_provider"], "builtin");
        assert_eq!(out[0]["polish_outcome"], "changed");
    }

    #[test]
    fn codex_payload_audit_is_written_without_runtime_policy_fields() {
        use crate::polish::{PolishMetadata, PolishOutcome};
        use crate::settings::PolishMode;

        let path = temp_path();
        append_entry(
            NewEntry {
                raw: "沒有候選",
                text: "沒有候選",
                duration_s: 1.0,
                status: "pasted",
                timings: None,
                polish: Some(PolishMetadata {
                    mode: PolishMode::Correct,
                    provider: Some("codex".into()),
                    changed: false,
                    outcome: PolishOutcome::Unchanged,
                    fallback_reason: None,
                    fallback_detail: None,
                    codex_payload_started: Some(false),
                    codex_policy_epoch: Some(99),
                    codex_context_used: true,
                    http_request_started: false,
                }),
            },
            &path,
        )
        .unwrap();
        let out = search_recent(1, None, &path).unwrap();
        assert_eq!(out[0]["polish"]["codex_payload_started"], false);
        assert!(out[0]["polish"].get("codex_policy_epoch").is_none());
        assert!(out[0]["polish"].get("codex_context_used").is_none());
    }
}
