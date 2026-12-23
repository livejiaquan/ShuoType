//! Opt-in, local post-paste learning. Whole fields never leave the worker or hit disk.
use crate::textproc::utf16_byte;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex, MutexGuard,
};

static EPOCH: AtomicU64 = AtomicU64::new(0);
static FLUSH_EPOCH: AtomicU64 = AtomicU64::new(u64::MAX);
static POLICY: Mutex<()> = Mutex::new(());
const KEY: &str = "learned_vocabulary";
const MAX_ENTRIES: usize = 200;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LearnedTerm {
    pub from: String,
    pub term: String,
    pub observations: u32,
    pub active: bool,
    pub dismissed: bool,
}

#[derive(Serialize)]
pub struct LearningStatus {
    pub enabled: bool,
    pub terms: Vec<LearnedTerm>,
}

fn entries(cfg: &Map<String, Value>) -> Vec<LearnedTerm> {
    cfg.get(KEY)
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn active_terms(cfg: &Map<String, Value>) -> Vec<String> {
    entries(cfg)
        .into_iter()
        .filter(|e| e.active && !e.dismissed)
        .map(|e| e.term)
        .collect()
}

fn enabled(cfg: &Map<String, Value>) -> bool {
    cfg.get("edit_learning_enabled").and_then(Value::as_bool) == Some(true)
}

pub fn status() -> LearningStatus {
    let settings = crate::settings::Settings::load();
    LearningStatus {
        enabled: enabled(&settings.raw),
        terms: entries(&settings.raw),
    }
}

/// 停止進行中的學習並丟棄還沒存下的修正。回傳的鎖要持有到後續設定寫完。
fn invalidate() -> MutexGuard<'static, ()> {
    let guard = POLICY.lock().unwrap();
    FLUSH_EPOCH.store(u64::MAX, Ordering::SeqCst);
    EPOCH.fetch_add(1, Ordering::SeqCst);
    guard
}

pub fn cancel() {
    let _guard = invalidate();
}

/// Starting the next dictation stops reads, but may save the previous stable
/// correction. Explicit cancellation / disabling / clearing still discards it.
pub fn finish_previous() {
    let _guard = POLICY.lock().unwrap();
    FLUSH_EPOCH.store(EPOCH.fetch_add(1, Ordering::SeqCst), Ordering::SeqCst);
}

pub fn set_enabled(value: bool) -> anyhow::Result<()> {
    let _guard = invalidate();
    crate::settings::update_config_key(
        &crate::settings::config_path(),
        "edit_learning_enabled",
        value.into(),
    )
}

pub fn manage(term: &str, action: &str) -> anyhow::Result<()> {
    let _guard = invalidate();
    crate::settings::mutate_config(&crate::settings::config_path(), |cfg| {
        let mut list = entries(cfg);
        match action {
            "clear" => list.clear(),
            "accept" | "dismiss" => {
                let entry = list
                    .iter_mut()
                    .find(|e| e.term == term)
                    .ok_or_else(|| anyhow::anyhow!("這個詞彙已不存在，請重新整理。"))?;
                entry.active = action == "accept";
                entry.dismissed = action == "dismiss";
            }
            _ => anyhow::bail!("未知的詞彙操作"),
        }
        cfg.insert(KEY.into(), serde_json::to_value(list)?);
        Ok(())
    })
}

fn observe(cfg: &mut Map<String, Value>, from: &str, term: &str) -> anyhow::Result<()> {
    let mut list = entries(cfg);
    if let Some(entry) = list.iter_mut().find(|e| e.term == term) {
        if !entry.dismissed && entry.from == from {
            entry.observations = entry.observations.saturating_add(1);
            entry.active |= entry.observations >= 2;
        }
    } else if list.iter().filter(|entry| !entry.dismissed).count() < MAX_ENTRIES {
        list.push(LearnedTerm {
            from: from.into(),
            term: term.into(),
            observations: 1,
            active: false,
            dismissed: false,
        });
    }
    cfg.insert(KEY.into(), serde_json::to_value(list)?);
    Ok(())
}

struct InsertedRange {
    prefix: String,
    suffix: String,
    original: String,
}

impl InsertedRange {
    fn new(before: &str, selection: (usize, usize), inserted: &str) -> Option<Self> {
        if inserted.is_empty() || inserted.chars().count() > 4000 {
            return None;
        }
        let start = utf16_byte(before, selection.0)?;
        let end = utf16_byte(before, selection.0.checked_add(selection.1)?)?;
        Some(Self {
            prefix: before[..start].into(),
            suffix: before[end..].into(),
            original: inserted.into(),
        })
    }
    fn segment<'a>(&self, field: &'a str) -> Option<&'a str> {
        field.strip_prefix(&self.prefix)?.strip_suffix(&self.suffix)
    }
}

/// Unicode scalar 編輯距離；只持久化字數，不保留觀察到的欄位段。
pub fn post_edit(original: &str, edited: &str) -> crate::history::PostEdit {
    let a: Vec<char> = original.chars().collect();
    let b: Vec<char> = edited.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, a) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in b.iter().enumerate() {
            let previous = row[j + 1];
            row[j + 1] = (diagonal + usize::from(a != b))
                .min(row[j] + 1)
                .min(previous + 1);
            diagonal = previous;
        }
    }
    crate::history::PostEdit {
        inserted_chars: a.len() as u64,
        changed_chars: row[b.len()] as u64,
    }
}

fn latin_word(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '_' | '-')
}
fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9fff)
}
/// 2–32 字、只有英文字母（含 `_`、`-`）或漢字，且不含否定、人稱、助詞這類會改變語意的字。
fn lexical(s: &str) -> bool {
    (2..=32).contains(&s.chars().count())
        && s.chars().all(|c| latin_word(c) || cjk(c))
        && !s
            .chars()
            .any(|c| "不未無沒別要能應會我你他她它的了是".contains(c))
}
/// 可以學成詞彙的詞：含大寫字母（專有名詞），或 12 字以內的純漢字詞。
fn safe_term(s: &str) -> bool {
    lexical(s)
        && (s.chars().any(|c| c.is_ascii_uppercase())
            || (s.chars().count() <= 12 && s.chars().all(cjk)))
}

/// One bounded lexical replacement, never an insertion/deletion or sentence rewrite.
fn correction(original: &str, edited: &str) -> Option<(String, String)> {
    let a: Vec<char> = original.chars().collect();
    let b: Vec<char> = edited.chars().collect();
    let mut start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if start == a.len() || start == b.len() {
        return None;
    }
    let suffix = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (mut ae, mut be) = (a.len() - suffix, b.len() - suffix);
    if ae == start || be == start {
        return None;
    }
    // Restore whole Latin tokens rather than learning the changed middle letters.
    while start > 0 && latin_word(a[start - 1]) && latin_word(b[start - 1]) {
        start -= 1;
    }
    while ae < a.len() && be < b.len() && latin_word(a[ae]) && latin_word(b[be]) {
        ae += 1;
        be += 1;
    }
    let from: String = a[start..ae].iter().collect();
    let term: String = b[start..be].iter().collect();
    if from == term
        || !safe_term(&term)
        || !lexical(&from)
        || (ae - start).max(be - start) > a.len().max(b.len()) / 3 + 8
    {
        return None;
    }
    // Both boundaries must be outside a Latin identifier or number/URL/path.
    for chars in [&a, &b] {
        if start > 0
            && (chars[start - 1].is_ascii_alphanumeric() || "/@.\\".contains(chars[start - 1]))
        {
            return None;
        }
    }
    for (chars, end) in [(&a, ae), (&b, be)] {
        if end < chars.len() && (chars[end].is_ascii_alphanumeric() || "/@\\".contains(chars[end]))
        {
            return None;
        }
    }
    Some((from, term))
}

type LearnedSink = Box<dyn Fn() + Send + Sync>;
static ON_LEARNED: std::sync::OnceLock<LearnedSink> = std::sync::OnceLock::new();

/// 學到或提出新詞時要做的事（lib.rs 接成前端的 `dictionary-changed` 事件，開著的字典頁
/// 才會即時更新）。只設定一次。
pub fn on_learned(sink: impl Fn() + Send + Sync + 'static) {
    let _ = ON_LEARNED.set(Box::new(sink));
}

fn notify_learned() {
    if let Some(sink) = ON_LEARNED.get() {
        sink();
    }
}

/// 把一次貼上後的修正記成學習證據。字典裡的學習清單真的變了（提出新詞、次數＋1、
/// 轉為採用）才呼叫 `notify` 並回 true；不是詞彙修正、已略過或學習已關閉都不通知。
fn learn_correction(
    config_path: &std::path::Path,
    original: &str,
    edited: &str,
    notify: impl FnOnce(),
) -> bool {
    let Some((from, term)) = correction(original, edited) else {
        return false;
    };
    // Only bounded lexical evidence is persisted. Never log the field or request body.
    let changed = crate::settings::mutate_config(config_path, |cfg| {
        if !enabled(cfg) {
            return Ok(false);
        }
        let before = entries(cfg);
        observe(cfg, &from, &term)?;
        Ok(entries(cfg) != before)
    });
    match changed {
        Ok(true) => {
            notify();
            true
        }
        Ok(false) => false,
        Err(_) => {
            tracing::warn!("could not save learned vocabulary");
            false
        }
    }
}

/// Drop cancels preparation; successful paste arms the worker exactly once.
pub struct Prepared(std::sync::mpsc::Sender<bool>);
impl Prepared {
    pub fn finish(self, pasted: bool) {
        let _ = self.0.send(pasted);
    }
}

/// 已開始、尚未等結果的修正學習擷取；`ready` 從開始起最多等 350ms，與原本同步等待相同。
/// 丟棄即取消。
pub struct Pending {
    ready: std::sync::mpsc::Receiver<()>,
    started: std::time::Instant,
    arm: std::sync::mpsc::Sender<bool>,
}

impl Pending {
    pub fn ready(self) -> Option<Prepared> {
        crate::inject::wait_ready(&self.ready, self.started)?;
        Some(Prepared(self.arm))
    }
}

/// 開始擷取插入位置（修正學習開啟時），不等結果。
pub fn start(inserted: &str, delivery_id: u64) -> Option<Pending> {
    start_at(inserted, crate::settings::config_path(), Some(delivery_id))
}

#[cfg(test)]
fn prepare_at(
    inserted: &str,
    config_path: std::path::PathBuf,
    delivery_id: Option<u64>,
) -> Option<Prepared> {
    start_at(inserted, config_path, delivery_id)?.ready()
}

fn start_at(
    inserted: &str,
    config_path: std::path::PathBuf,
    delivery_id: Option<u64>,
) -> Option<Pending> {
    if !enabled(&crate::settings::Settings::from_path(&config_path).raw) {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let epoch = {
            let _g = POLICY.lock().unwrap();
            EPOCH.fetch_add(1, Ordering::SeqCst) + 1
        };
        let inserted = inserted.to_owned();
        let started = std::time::Instant::now();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (arm_tx, arm_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::time::{Duration, Instant};
            let valid = || {
                EPOCH.load(Ordering::SeqCst) == epoch
                    && !crate::SHUTTING_DOWN.load(Ordering::SeqCst)
            };
            let field = {
                let _guard = POLICY.lock().unwrap();
                if !valid() || !enabled(&crate::settings::Settings::from_path(&config_path).raw) {
                    return;
                }
                let Some(field) = crate::context::EditField::capture() else {
                    return;
                };
                field
            };
            let Some(range) = InsertedRange::new(&field.initial, field.selection, &inserted) else {
                return;
            };
            if ready_tx.send(()).is_err()
                || arm_rx.recv_timeout(Duration::from_secs(10)) != Ok(true)
                || !valid()
            {
                return;
            }
            // Some AX servers publish the new value after Cmd+V returns. Wait only
            // while the original field is unchanged; never accept an unknown range.
            let confirmation_started = Instant::now();
            loop {
                let first = {
                    let _guard = POLICY.lock().unwrap();
                    if !valid() {
                        #[cfg(test)]
                        eprintln!("learning fixture: invalid before confirmation");
                        return;
                    }
                    let Some(first) = field.read() else {
                        #[cfg(test)]
                        eprintln!("learning fixture: field lost before confirmation");
                        return;
                    };
                    first
                };
                if range.segment(&first) == Some(range.original.as_str()) {
                    #[cfg(test)]
                    eprintln!("learning fixture: insertion confirmed");
                    break;
                }
                if first != field.initial
                    || confirmation_started.elapsed() >= Duration::from_millis(750)
                {
                    #[cfg(test)]
                    eprintln!(
                        "learning fixture: insertion mismatch initial={} first={} selection={:?}",
                        field.initial.chars().count(),
                        first.chars().count(),
                        field.selection
                    );
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let started = Instant::now();
            let mut changed_at = started;
            let mut last = range.original.clone();
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if !valid() {
                    break;
                }
                if started.elapsed() >= Duration::from_secs(60)
                    || changed_at.elapsed() >= Duration::from_secs(15)
                {
                    break;
                }
                let current = {
                    let _guard = POLICY.lock().unwrap();
                    if !valid() {
                        break;
                    }
                    let Some(current) = field.read() else {
                        #[cfg(test)]
                        eprintln!("learning fixture: field unavailable / focus changed");
                        break;
                    };
                    current
                };
                let Some(segment) = range.segment(&current) else {
                    #[cfg(test)]
                    eprintln!("learning fixture: surrounding text changed");
                    return;
                };
                if segment != last {
                    #[cfg(test)]
                    eprintln!("learning fixture: edit observed");
                    last = segment.to_string();
                    changed_at = Instant::now();
                }
            }
            if changed_at.elapsed() < Duration::from_millis(800) {
                return;
            }
            let metric = post_edit(&range.original, &last);
            let _guard = POLICY.lock().unwrap();
            if !valid()
                && (FLUSH_EPOCH.load(Ordering::SeqCst) != epoch
                    || crate::SHUTTING_DOWN.load(Ordering::SeqCst))
            {
                return;
            }
            if !enabled(&crate::settings::Settings::from_path(&config_path).raw) {
                return;
            }
            if let Some(id) = delivery_id {
                if crate::history::record_post_edit(id, metric, &crate::history::history_path())
                    .is_err()
                {
                    tracing::warn!("could not save post-edit counts");
                }
            }
            // 大幅重寫仍計入修改率，但不成為詞彙學習證據。
            if metric.changed_chars > metric.inserted_chars / 2 {
                return;
            }
            learn_correction(&config_path, &range.original, &last, notify_learned);
        });
        Some(Pending {
            ready: ready_rx,
            started,
            arm: arm_tx,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (inserted, delivery_id);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_counts_include_zero_deletion_emoji_and_large_rewrites() {
        assert_eq!(
            post_edit("你好😀", "你好😀"),
            crate::history::PostEdit {
                inserted_chars: 3,
                changed_chars: 0
            }
        );
        assert_eq!(
            post_edit("你好😀", "好🙂"),
            crate::history::PostEdit {
                inserted_chars: 3,
                changed_chars: 2
            }
        );
        assert_eq!(
            post_edit("你好", ""),
            crate::history::PostEdit {
                inserted_chars: 2,
                changed_chars: 2
            }
        );
        assert!(post_edit("字", "大量重寫文字").changed_chars > 1);
    }

    #[test]
    fn learns_words_not_fragments_or_other_edits() {
        assert_eq!(
            correction("請使用 Cloude 做整理。", "請使用 Claude 做整理。"),
            Some(("Cloude".into(), "Claude".into()))
        );
        assert_eq!(correction("請使用克拉羅。", "請使用 ShuoType。"), None); // boundary/spacing ambiguous
        for (a, b) in [
            ("明天3點", "明天4點"),
            ("不要上線", "要上線"),
            ("用 Claude", "用 Claude 再說"),
            ("hello", ""),
            ("foo@example.com", "Foo@example.com"),
            ("/tmp/cloude", "/tmp/Claude"),
            ("用 GPT-4", "用 GPT-5"),
            ("我幫你", "你幫我"),
        ] {
            assert_eq!(correction(a, b), None, "{a} -> {b}");
        }
    }
    #[test]
    fn lexical_words_are_bounded_and_exclude_meaning_changing_characters() {
        assert!(lexical("Claude"));
        assert!(lexical("克拉羅"));
        assert!(lexical("snake_case-name"));
        assert!(lexical(&"a".repeat(32)));
        assert!(!lexical(&"a".repeat(33)));
        assert!(!lexical("a"));
        assert!(!lexical("GPT-4o")); // 數字
        assert!(!lexical("Clau de")); // 空白
        assert!(!lexical("不要"));
        assert!(safe_term("Claude") && safe_term("克拉羅"));
        assert!(!safe_term("claude")); // 沒有大寫的英文字不學
    }
    #[test]
    fn insertion_range_uses_utf16_and_preserves_surroundings() {
        let range = InsertedRange::new("😀前舊字後", (3, 2), "Cloude").unwrap();
        assert_eq!(range.segment("😀前Cloude後"), Some("Cloude"));
        assert_eq!(range.segment("😀前Claude後"), Some("Claude"));
        assert_eq!(range.segment("😀新前Claude後"), None);
        assert!(InsertedRange::new("😀", (1, 0), "x").is_none());
        assert!(InsertedRange::new("x", (2, 0), "y").is_none());
    }
    #[test]
    fn p05_dismissed_terms_do_not_consume_learning_capacity() {
        let mut cfg = Map::new();
        let list: Vec<_> = (0..MAX_ENTRIES)
            .map(|i| LearnedTerm {
                from: "fixture".into(),
                term: format!("Old{i}"),
                observations: 2,
                active: false,
                dismissed: true,
            })
            .collect();
        cfg.insert(KEY.into(), serde_json::to_value(list).unwrap());
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        assert_eq!(active_terms(&cfg), vec!["Claude"]);
        observe(&mut cfg, "fixture", "Old0").unwrap();
        assert_eq!(
            entries(&cfg)
                .iter()
                .find(|e| e.term == "Old0")
                .unwrap()
                .observations,
            2
        );
    }

    /// 學到或提出新詞（新增、次數＋1、轉為採用）就通知一次，開著的字典頁才會即時更新；
    /// 沒學到東西（不是詞彙修正、已略過、學習關閉）不通知。
    #[test]
    fn learning_a_term_notifies_once_and_nothing_else_does() {
        let dir = crate::test_support::TempDir::new("shuotype-learn-notify");
        let config = dir.join("config.json");
        std::fs::write(&config, r#"{"edit_learning_enabled":true}"#).unwrap();
        let notified = std::sync::atomic::AtomicUsize::new(0);
        let learn = |original: &str, edited: &str| {
            learn_correction(&config, original, edited, || {
                notified.fetch_add(1, Ordering::SeqCst);
            })
        };
        let count = || notified.load(Ordering::SeqCst);
        let terms = || entries(&crate::settings::Settings::from_path(&config).raw);

        // 第一次：提出待確認的詞。
        assert!(learn("請使用 Cloude 做整理。", "請使用 Claude 做整理。"));
        assert_eq!(count(), 1);
        assert!(!terms()[0].active);
        // 第二次：轉為採用。
        assert!(learn("請使用 Cloude 做整理。", "請使用 Claude 做整理。"));
        assert_eq!(count(), 2);
        assert!(terms()[0].active);
        // 不是詞彙修正（改數字）：不寫也不通知。
        assert!(!learn("明天3點", "明天4點"));
        assert_eq!(count(), 2);
        // 使用者略過的詞：清單不變，不通知。
        let mut list = terms();
        list[0].dismissed = true;
        crate::settings::mutate_config(&config, |cfg| {
            cfg.insert(KEY.into(), serde_json::to_value(&list)?);
            Ok(())
        })
        .unwrap();
        assert!(!learn("請使用 Cloude 做整理。", "請使用 Claude 做整理。"));
        assert_eq!(count(), 2);
        // 學習已關閉：不寫也不通知。
        std::fs::write(&config, r#"{"edit_learning_enabled":false}"#).unwrap();
        assert!(!learn("用 Flytter 寫", "用 Flutter 寫"));
        assert_eq!(count(), 2);
        assert!(terms().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_observations_activate_and_dismissal_sticks() {
        let mut cfg = Map::new();
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        assert!(active_terms(&cfg).is_empty());
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        assert_eq!(active_terms(&cfg), vec!["Claude"]);
        let mut list = entries(&cfg);
        list[0].dismissed = true;
        cfg.insert(KEY.into(), serde_json::to_value(list).unwrap());
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        assert!(active_terms(&cfg).is_empty());
        assert_eq!(entries(&cfg)[0].observations, 2);
    }

    #[test]
    fn learning_is_bounded_and_different_edits_do_not_confirm_each_other() {
        let mut cfg = Map::new();
        assert!(!enabled(&cfg));
        observe(&mut cfg, "Cloude", "Claude").unwrap();
        observe(&mut cfg, "Cloud", "Claude").unwrap();
        assert_eq!(entries(&cfg)[0].observations, 1);
        for i in 0..MAX_ENTRIES + 5 {
            observe(&mut cfg, "fixture", &format!("Term{i}")).unwrap();
        }
        assert_eq!(entries(&cfg).len(), MAX_ENTRIES);
        assert!(!serde_json::to_string(&cfg).unwrap().contains("transcript"));
        assert!(InsertedRange::new("", (usize::MAX, 1), "x").is_none());
        assert!(InsertedRange::new("", (0, 0), &"中".repeat(4001)).is_none());
        assert!(correction("Cloude and Flytter", "Claude and Flutter").is_none());
        assert!(correction("hello world", "Hello World").is_none());
        assert!(correction("用 Cloude", "用 cloude").is_none());
    }

    /// Run only with the dedicated native fixture. It edits its own NSTextView,
    /// never uses the clipboard, microphone, key synthesis, or the real config.
    #[test]
    #[ignore = "requires native AX fixture and Accessibility permission"]
    #[cfg(target_os = "macos")]
    fn native_edit_learning_smoke() {
        use std::time::{Duration, Instant};
        assert!(
            macos_accessibility_client::accessibility::application_is_trusted(),
            "test process lacks Accessibility permission"
        );
        let dir = std::path::PathBuf::from(
            std::env::var("SHUOTYPE_LEARNING_FIXTURE").expect("fixture directory"),
        );
        let config = dir.join("config.json");
        std::fs::write(&config, r#"{"edit_learning_enabled":true}"#).unwrap();
        let command = |value: &str| {
            std::fs::write(dir.join("command.tmp"), value).unwrap();
            std::fs::rename(dir.join("command.tmp"), dir.join("command")).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        };
        for observations in 1..=2 {
            command("reset");
            eprintln!("fixture foreground: {:?}", crate::context::current_app_id());
            let field = crate::context::EditField::capture().expect("fixture AX field");
            assert!(field.initial == "😀前後", "fixture not reset");
            assert_eq!(field.selection, (3, 0));
            let prepared =
                prepare_at("Cloude", config.clone(), None).expect("must capture fixture field");
            command("paste");
            prepared.finish(true);
            std::thread::sleep(Duration::from_millis(500));
            command("correct");
            if observations == 2 {
                std::thread::sleep(Duration::from_millis(1000));
                finish_previous();
            }
            let start = Instant::now();
            loop {
                let cfg = crate::settings::Settings::from_path(&config);
                if entries(&cfg.raw)
                    .first()
                    .is_some_and(|e| e.observations == observations)
                {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "learning did not persist"
                );
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        assert_eq!(
            active_terms(&crate::settings::Settings::from_path(&config).raw),
            vec!["Claude"]
        );
        command("reset");
        let prepared = prepare_at("Cloude", config.clone(), None).unwrap();
        command("paste");
        prepared.finish(true);
        std::thread::sleep(Duration::from_millis(500));
        command("correct");
        cancel();
        command("blur");
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(
            entries(&crate::settings::Settings::from_path(&config).raw)[0].observations,
            2
        );
        command("secure");
        assert!(prepare_at("Cloude", config.clone(), None).is_none());
        std::fs::write(&config, r#"{"edit_learning_enabled":false}"#).unwrap();
        command("reset");
        assert!(prepare_at("Cloude", config, None).is_none());
        command("quit");
    }
}
