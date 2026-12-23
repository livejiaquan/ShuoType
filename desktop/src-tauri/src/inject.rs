//! 文字注入：剪貼簿全格式備份 → 寫入 → 合成 Cmd+V → 還原（SPEC §9）。
//! macOS 走 NSPasteboard item/type 層級的 eager snapshot；16 MB 預算內保留每個 item
//! 所有可 materialize 的格式，超過時只留首選格式與文字類格式，只有整個 item 都無法
//! 保存時才 fail-closed。還原前再用
//! changeCount 與私有 marker 確認剪貼簿仍由 ShuoType 持有，避免覆蓋使用者新的 Copy。
//! 還原延遲 300ms（SPEC D8：Handy 的 50ms 會 race 慢的目標 app）。
//! CJK IME 輸入源防護在 M4（SPEC D9）。

use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

use crate::sync_util::LockRecover;

type PrePasteCommit<'a> = dyn Fn(&dyn Fn() -> Result<()>) -> Result<()> + 'a;

/// Clipboard managers and slower WebView targets can need more than one run-loop
/// turn after NSPasteboard changes. The extra 50ms is negligible beside STT time
/// and materially safer than racing Cmd+V immediately after the temporary write.
const CLIPBOARD_SETTLE_MS: u64 = 100;

pub trait TextInjector: Send + Sync {
    /// `pre_paste_commit` 會在 clipboard settle 後取得真正的 Cmd+V closure。
    /// 呼叫端必須在同一個 session/state lock 內完成最後驗證並執行 closure，
    /// 讓 Esc／新 session 不可能插在「guard=true」與實際貼上之間。
    fn inject(&self, text: &str, pre_paste_commit: &PrePasteCommit<'_>) -> Result<PasteOutcome>;

    /// 同 `inject`，另外保證 `before_paste` 在 Cmd+V 前（最後一次剪貼簿擁有權確認之前）跑完。
    /// macOS 讓它與剪貼簿備份、settle 重疊；預設實作先跑完再注入。
    fn inject_after(
        &self,
        text: &str,
        before_paste: &dyn Fn(),
        pre_paste_commit: &PrePasteCommit<'_>,
    ) -> Result<PasteOutcome> {
        before_paste();
        self.inject(text, pre_paste_commit)
    }
}

/// Cmd+V 已送出後的附帶結果。剪貼簿沒還原不是貼上失敗，但使用者原本的剪貼簿
/// 已被這次文字取代，呼叫端要能提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum PasteOutcome {
    /// 剪貼簿已還原，或使用者／剪貼簿管理器已寫入新內容（不需還原）。
    Clean,
    ClipboardNotRestored,
}

pub struct MacPasteInjector;

impl TextInjector for MacPasteInjector {
    fn inject(&self, text: &str, pre_paste_commit: &PrePasteCommit<'_>) -> Result<PasteOutcome> {
        self.inject_after(text, &|| {}, pre_paste_commit)
    }

    fn inject_after(
        &self,
        text: &str,
        before_paste: &dyn Fn(),
        pre_paste_commit: &PrePasteCommit<'_>,
    ) -> Result<PasteOutcome> {
        #[cfg(target_os = "macos")]
        {
            objc2::rc::autoreleasepool(|_| inject_macos(text, before_paste, pre_paste_commit))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, before_paste, pre_paste_commit);
            bail!("clipboard injection is only supported on macOS")
        }
    }
}

/// 貼上與剪貼簿還原的結果合併。Cmd+V 已送出時文字已交付，只有還原失敗不能回報成
/// 貼上失敗（否則使用者會重貼而重複輸入、也失去交付錨點），改帶回
/// `ClipboardNotRestored` 讓呼叫端提示。
fn combine_paste_and_restore(paste: Result<()>, restore: Result<()>) -> Result<PasteOutcome> {
    match (paste, restore) {
        (Ok(()), Ok(())) => Ok(PasteOutcome::Clean),
        (Ok(()), Err(restore)) => {
            tracing::warn!("text pasted but clipboard restore failed: {restore:#}");
            Ok(PasteOutcome::ClipboardNotRestored)
        }
        (Err(paste), Ok(())) => Err(paste),
        (Err(paste), Err(restore)) => {
            Err(anyhow!("{paste}; clipboard restore also failed: {restore}"))
        }
    }
}

#[cfg(target_os = "macos")]
fn inject_macos(
    text: &str,
    before_paste: &dyn Fn(),
    pre_paste_commit: &PrePasteCommit<'_>,
) -> Result<PasteOutcome> {
    use objc2_app_kit::NSPasteboard;

    // 整個 snapshot→temporary write→Cmd+V→restore 是一筆不可交錯的交易。
    // 否則 B 可能在 A 的 300ms settle 期間把 A 的暫存內容當成「原剪貼簿」，
    // 最後讓真正的使用者剪貼簿永久遺失。
    // 交易鎖被毒化（上一次交付中途 panic）也照常取回：下面的 drop guard 保證
    // 那一次已嘗試還原剪貼簿，卡住所有之後的聽寫比較糟。
    let _transaction = paste_transaction_lock().lock_or_recover();

    let pasteboard = NSPasteboard::generalPasteboard();
    // snapshot 必須在 clearContents 之前成功保存每個 item 的至少一種格式；
    // lazy provider 的冗餘格式讀不到時略過，整個 item 都讀不到才不注入。
    // 首選格式就超過硬上限時不備份，照常貼上、結束時回報剪貼簿未能還原。
    // 每次聽寫都重讀，不沿用舊備份：沿用的備份無法保證和使用者此刻的剪貼簿一致，
    // 而把剪貼簿還原成過時內容比多讀一次更糟。讀備份期間 changeCount 變了就重讀。
    let (snapshot, snapshot_change_count) = capture_while_unchanged(
        || pasteboard.changeCount(),
        || PasteboardSnapshot::capture(&pasteboard),
    )?;
    let marker = make_marker();
    let injected_change_count =
        write_injected_text(&pasteboard, text, &marker, &snapshot, snapshot_change_count)?;
    // 剪貼簿此刻是暫存文字。之後任何一步 panic（例如貼上前的場次確認），
    // guard 都會在回捲時照同樣的擁有權條件還原，不會把使用者剪貼簿留成聽寫文字。
    // 擁有權在 restore 內、clearContents 前一刻才檢查（重建格式可能花時間，
    // 不能在那之前先查完就放著）；使用者或 clipboard manager 已寫入新內容就不還原。
    let restore = RunOnDrop::new(|| {
        snapshot.restore_if(&pasteboard, |pasteboard| {
            should_restore(
                injected_change_count,
                pasteboard.changeCount(),
                &marker,
                current_marker(pasteboard).as_deref(),
            )
        })
    });
    // settle 期間順便等呼叫端的貼上前工作（例如欄位擷取）；兩者都完成才往下，
    // settle 至少仍是 CLIPBOARD_SETTLE_MS。
    let settle_until = Instant::now() + Duration::from_millis(CLIPBOARD_SETTLE_MS);
    before_paste();
    thread::sleep(settle_until.saturating_duration_since(Instant::now()));

    // settle 是給 clipboard manager/目標 app 的反應窗口；真正送 Cmd+V 前必須
    // 再驗一次 ownership。若期間內容被改寫，直接中止，不能把替代內容貼出去。
    let pre_paste_change_count = pasteboard.changeCount();
    let pre_paste_marker = current_marker(&pasteboard);
    // 貼上失敗也必須嘗試還原剪貼簿。成功時等目標 app 讀取；失敗時可立即還原。
    let paste_result = paste_if_owned(
        injected_change_count,
        pre_paste_change_count,
        &marker,
        pre_paste_marker.as_deref(),
        || pre_paste_commit(&send_cmd_v),
    )
    .context("synthesize Cmd+V");
    if paste_result.is_ok() {
        thread::sleep(Duration::from_millis(300));
    }

    let restore_result = restore.run().map(|_| ()).context("restore clipboard");

    combine_paste_and_restore(paste_result, restore_result)
}

// 還原的 AX reference 留在交付 worker；history 只拿數字識別碼與旗標。
const ANCHOR_TTL: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct DeliveredText {
    pub raw: String,
    pub text: String,
    pub id: u64,
}

#[derive(Default)]
pub struct DeliveryMemory {
    last: Mutex<
        Option<(
            DeliveredText,
            Option<std::sync::mpsc::Sender<RevertRequest>>,
        )>,
    >,
}

impl DeliveryMemory {
    pub fn last_result(&self) -> Option<DeliveredText> {
        self.last
            .lock()
            .unwrap()
            .as_ref()
            .map(|(text, _)| text.clone())
    }

    pub fn clear(&self) {
        *self.last.lock().unwrap() = None;
    }

    /// 使用者從歷史刪掉這筆交付：之後 ⌃⌘V／⌃⌘Z 不再拿到它（還原用的欄位 anchor 一起放掉）。
    /// 記住的是別筆就不動。
    pub fn forget(&self, id: u64) {
        let mut last = self.last.lock().unwrap();
        if last.as_ref().is_some_and(|(text, _)| text.id == id) {
            *last = None;
        }
    }

    fn remember(
        &self,
        text: DeliveredText,
        worker: Option<std::sync::mpsc::Sender<RevertRequest>>,
    ) {
        *self.last.lock().unwrap() = Some((text, worker));
    }

    pub fn revert(&self, injector: std::sync::Arc<dyn TextInjector>) -> Result<&'static str> {
        self.revert_with(injector, copy_to_clipboard, |id| {
            crate::history::record_reverted(id, &crate::history::history_path())
        })
    }

    fn revert_with(
        &self,
        injector: std::sync::Arc<dyn TextInjector>,
        copy: impl FnOnce(&str) -> Result<()>,
        mark: impl FnOnce(u64) -> Result<()>,
    ) -> Result<&'static str> {
        let mut last = self.last.lock().unwrap();
        let Some((text, worker)) = last.clone() else {
            return Ok("目前沒有可還原的結果");
        };
        if text.raw == text.text {
            return Ok("上一筆已是原文");
        }
        crate::edit_learning::cancel();
        let replaced = worker.is_some_and(|worker| {
            let (reply, rx) = std::sync::mpsc::channel();
            worker.send(RevertRequest { injector, reply }).is_ok() && rx.recv() == Ok(true)
        });
        if replaced {
            // 只有驗證完成的替換才標記還原；複製原文不代表欄位已被改動。
            if mark(text.id).is_err() {
                tracing::warn!("could not save revert flag");
            }
            *last = Some((
                DeliveredText {
                    text: text.raw.clone(),
                    ..text
                },
                None,
            ));
            Ok("已換回原文")
        } else {
            copy(&text.raw)?;
            Ok("無法自動替換，原文已複製")
        }
    }
}

pub fn copy_to_clipboard(text: &str) -> Result<()> {
    copy_to_clipboard_with_commit(text, &|copy| copy())
}

pub fn copy_to_clipboard_with_commit(
    text: &str,
    pre_write_commit: &PrePasteCommit<'_>,
) -> Result<()> {
    let _guard = paste_transaction_lock().lock_or_recover();
    pre_write_commit(&|| {
        arboard::Clipboard::new()?.set_text(text.to_owned())?;
        Ok(())
    })
}

/// The AX handle is owned by one worker; the pipeline only receives selected text.
/// Every paste rechecks the retained element, range and selected content after
/// the clipboard settle and immediately before Cmd+V.
pub struct PreparedRewrite {
    tx: std::sync::mpsc::Sender<RewriteRequest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewriteOutcome {
    /// 已替換選取；帶回剪貼簿有沒有還原，呼叫端才能提示。
    Delivered(PasteOutcome),
    Cancelled,
    SelectionChanged,
    InjectFailed,
}

struct RewriteRequest {
    result: String,
    injector: std::sync::Arc<dyn TextInjector>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    reply: std::sync::mpsc::Sender<RewriteReply>,
}

/// 替換工作回報：Cmd+V 一送出就先回 `Pasted`（不等剪貼簿還原），最後才回結果。
enum RewriteReply {
    Pasted,
    Done(RewriteOutcome),
}

impl PreparedRewrite {
    /// `on_pasted` 在 Cmd+V 送出後、等剪貼簿還原之前於呼叫端執行緒執行（最多一次）。
    pub fn replace(
        self,
        result: &str,
        injector: std::sync::Arc<dyn TextInjector>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        on_pasted: impl FnOnce(),
    ) -> RewriteOutcome {
        let (reply, rx) = std::sync::mpsc::channel();
        if self
            .tx
            .send(RewriteRequest {
                result: result.to_owned(),
                injector,
                cancel,
                reply,
            })
            .is_err()
        {
            return RewriteOutcome::InjectFailed;
        }
        let mut on_pasted = Some(on_pasted);
        loop {
            match rx.recv() {
                Ok(RewriteReply::Pasted) => {
                    if let Some(f) = on_pasted.take() {
                        f();
                    }
                }
                Ok(RewriteReply::Done(outcome)) => return outcome,
                Err(_) => return RewriteOutcome::InjectFailed,
            }
        }
    }
}

pub fn prepare_rewrite() -> std::result::Result<(String, PreparedRewrite), bool> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (tx, rx) = std::sync::mpsc::channel::<RewriteRequest>();
    thread::spawn(move || {
        let field = crate::context::SelectedField::capture();
        let _ = ready_tx.send(
            field
                .as_ref()
                .map(|f| f.text().to_owned())
                .map_err(|reason| *reason),
        );
        let Ok(field) = field else {
            return;
        };
        if let Ok(RewriteRequest {
            result,
            injector,
            cancel,
            reply,
        }) = rx.recv_timeout(Duration::from_secs(600))
        {
            let outcome = if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                RewriteOutcome::Cancelled
            } else if !field.verify() {
                RewriteOutcome::SelectionChanged
            } else {
                let result = injector.inject(&result, &|paste| {
                    anyhow::ensure!(
                        !cancel.load(std::sync::atomic::Ordering::SeqCst) && field.verify(),
                        "selection changed"
                    );
                    anyhow::ensure!(
                        crate::polish::task_cloud_ready(&crate::settings::Settings::load(), true),
                        "rewrite consent changed"
                    );
                    paste()?;
                    let _ = reply.send(RewriteReply::Pasted);
                    Ok(())
                });
                // 先看有沒有貼出去：Cmd+V 之後（等剪貼簿還原時）才按的 Esc 不能把已替換的
                // 選取記成取消。
                match result {
                    Ok(outcome) => RewriteOutcome::Delivered(outcome),
                    Err(_) if cancel.load(std::sync::atomic::Ordering::SeqCst) => {
                        RewriteOutcome::Cancelled
                    }
                    Err(_) => RewriteOutcome::InjectFailed,
                }
            };
            let _ = reply.send(RewriteReply::Done(outcome));
        }
    });
    ready_rx
        .recv_timeout(Duration::from_millis(400))
        .unwrap_or(Err(false))
        .map(|text| (text, PreparedRewrite { tx }))
}

struct RevertRequest {
    injector: std::sync::Arc<dyn TextInjector>,
    reply: std::sync::mpsc::Sender<bool>,
}

struct DeliveryAnchor {
    created: Instant,
    start: usize,
    text: DeliveredText,
}

use crate::textproc::utf16_byte;

impl DeliveryAnchor {
    fn replacement(&self, field: &str, now: Instant) -> Option<String> {
        if now.duration_since(self.created) >= ANCHOR_TTL {
            return None;
        }
        let start = utf16_byte(field, self.start)?;
        let end = utf16_byte(
            field,
            self.start
                .checked_add(self.text.text.encode_utf16().count())?,
        )?;
        if field[start..end] != self.text.text {
            return None;
        }
        let expected = format!("{}{}{}", &field[..start], self.text.raw, &field[end..]);
        (expected.encode_utf16().count() <= crate::context::EDIT_FIELD_UTF16_CAP)
            .then_some(expected)
    }
}

trait RevertField {
    fn read(&self) -> Option<String>;
    fn selected_range(&self) -> Option<(usize, usize)>;
    fn select_range(&self, selection: (usize, usize)) -> bool;
}

#[cfg(target_os = "macos")]
impl RevertField for crate::context::EditField {
    fn read(&self) -> Option<String> {
        self.read()
    }
    fn selected_range(&self) -> Option<(usize, usize)> {
        self.selected_range()
    }
    fn select_range(&self, selection: (usize, usize)) -> bool {
        self.select_range(selection)
    }
}

fn replace_verified(
    anchor: &DeliveryAnchor,
    field: &dyn RevertField,
    injector: &dyn TextInjector,
) -> bool {
    let Some(before) = field.read() else {
        return false;
    };
    let Some(expected) = anchor.replacement(&before, Instant::now()) else {
        return false;
    };
    let Some(previous) = field.selected_range() else {
        return false;
    };
    let range = (anchor.start, anchor.text.text.encode_utf16().count());
    let result = injector.inject(&anchor.text.raw, &|paste| {
        anyhow::ensure!(
            anchor.replacement(&before, Instant::now()).is_some(),
            "delivery anchor expired"
        );
        anyhow::ensure!(
            field.read().as_deref() == Some(&before),
            "delivery anchor changed"
        );
        anyhow::ensure!(field.select_range(range), "delivery range unavailable");
        anyhow::ensure!(
            field.read().as_deref() == Some(&before) && field.selected_range() == Some(range),
            "delivery anchor changed"
        );
        paste()
    });
    // 即使剪貼簿還原失敗，也以欄位實際結果判斷，避免重複替換。
    let start = Instant::now();
    loop {
        let current = field.read();
        if current.as_deref() == Some(&expected) {
            return true;
        }
        if result.is_err()
            || current.as_deref() != Some(&before)
            || start.elapsed() >= Duration::from_millis(750)
        {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if field.read().as_deref() == Some(&before) && field.selected_range() == Some(range) {
        let _ = field.select_range(previous);
    }
    false
}

pub struct PreparedDelivery {
    arm: std::sync::mpsc::Sender<DeliveredText>,
    worker: std::sync::mpsc::Sender<RevertRequest>,
}

/// 文字有改過（raw ≠ text）才把這次交付交給 worker、留下「換回原文」用的 worker；
/// 否則丟掉 prepared，worker 等不到 arm 就結束，不留 AX reference。
fn armed_worker(
    prepared: Option<PreparedDelivery>,
    text: &DeliveredText,
) -> Option<std::sync::mpsc::Sender<RevertRequest>> {
    match prepared {
        Some(prepared) if text.raw != text.text => {
            let _ = prepared.arm.send(text.clone());
            Some(prepared.worker)
        }
        _ => None,
    }
}

/// 欄位擷取最多等多久（從開始擷取算起）。
const CAPTURE_WAIT: Duration = Duration::from_millis(350);

/// 已開始、尚未等結果的交付欄位擷取。`ready` 從開始起最多等 `CAPTURE_WAIT`；
/// 逾時或丟棄時擷取工作自行結束，與原本同步等待的結果相同。
pub struct PendingDelivery {
    ready: std::sync::mpsc::Receiver<()>,
    started: Instant,
    prepared: PreparedDelivery,
}

impl PendingDelivery {
    pub fn ready(self) -> Option<PreparedDelivery> {
        wait_ready(&self.ready, self.started)?;
        Some(self.prepared)
    }
}

/// 等擷取工作回報就緒，從 `started` 起最多 `CAPTURE_WAIT`。
pub(crate) fn wait_ready(ready: &std::sync::mpsc::Receiver<()>, started: Instant) -> Option<()> {
    ready
        .try_recv()
        .or_else(|_| ready.recv_timeout(CAPTURE_WAIT.saturating_sub(started.elapsed())))
        .ok()
}

pub fn prepare_delivery() -> Option<PreparedDelivery> {
    start_delivery_capture()?.ready()
}

/// 開始擷取交付欄位（換回原文用），不等結果。
pub fn start_delivery_capture() -> Option<PendingDelivery> {
    #[cfg(target_os = "macos")]
    {
        let started = Instant::now();
        let (ready, rx) = std::sync::mpsc::channel();
        let (arm, armed) = std::sync::mpsc::channel::<DeliveredText>();
        let (worker, requests) = std::sync::mpsc::channel::<RevertRequest>();
        thread::spawn(move || {
            let mut field = crate::context::EditField::capture();
            if ready.send(()).is_err() {
                return;
            }
            let Ok(text) = armed.recv_timeout(Duration::from_secs(10)) else {
                return;
            };
            let anchor = field.as_ref().and_then(|field| {
                let start = utf16_byte(&field.initial, field.selection.0)?;
                let end = utf16_byte(
                    &field.initial,
                    field.selection.0.checked_add(field.selection.1)?,
                )?;
                let expected = format!(
                    "{}{}{}",
                    &field.initial[..start],
                    text.text,
                    &field.initial[end..]
                );
                (field.read().as_deref() == Some(&expected)).then_some(DeliveryAnchor {
                    created: Instant::now(),
                    start: field.selection.0,
                    text,
                })
            });
            let Some(anchor) = anchor else {
                return;
            };
            field.as_mut().unwrap().initial = String::new();
            while let Ok(request) =
                requests.recv_timeout(ANCHOR_TTL.saturating_sub(anchor.created.elapsed()))
            {
                let replaced =
                    replace_verified(&anchor, field.as_ref().unwrap(), request.injector.as_ref());
                let _ = request.reply.send(replaced);
                if replaced {
                    break;
                }
            }
        });
        Some(PendingDelivery {
            ready: rx,
            started,
            prepared: PreparedDelivery { arm, worker },
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn remember_delivery(
    memory: &DeliveryMemory,
    prepared: Option<PreparedDelivery>,
    text: DeliveredText,
) {
    let worker = armed_worker(prepared, &text);
    memory.remember(text, worker);
}

/// 同 `remember_delivery`，但已記住較新的交付時不覆蓋。一般聽寫 Cmd+V 後就回到閒置，
/// 下一筆聽寫／翻譯／改寫可能比這筆的收尾（還原剪貼簿、寫歷史）先記住交付；
/// 交付編號單調遞增（`history::next_delivery_id`），較新的才是「上一筆」。
pub fn remember_delivery_unless_superseded(
    memory: &DeliveryMemory,
    prepared: Option<PreparedDelivery>,
    text: DeliveredText,
) {
    let mut last = memory.last.lock().unwrap();
    if last.as_ref().is_some_and(|(newer, _)| newer.id > text.id) {
        // prepared 在這裡丟棄：worker 等不到 arm 就結束，不留 AX reference。
        return;
    }
    let worker = armed_worker(prepared, &text);
    *last = Some((text, worker));
}

/// 正常路徑呼叫 `run` 取得結果；沒呼叫就被丟掉（panic 回捲）時仍會執行一次。
struct RunOnDrop<F: FnOnce() -> R, R> {
    action: Option<F>,
}

impl<F: FnOnce() -> R, R> RunOnDrop<F, R> {
    fn new(action: F) -> Self {
        Self {
            action: Some(action),
        }
    }

    fn run(mut self) -> R {
        (self.action.take().expect("RunOnDrop action runs once"))()
    }
}

impl<F: FnOnce() -> R, R> Drop for RunOnDrop<F, R> {
    fn drop(&mut self) {
        if let Some(action) = self.action.take() {
            let _ = action();
        }
    }
}

fn paste_transaction_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[cfg(target_os = "macos")]
const MARKER_TYPE: &str = "io.github.livejiaquan.shuotype.paste-owner";
/// http://nspasteboard.org — 剪貼簿管理器看到這個型別就略過不記錄。
#[cfg(target_os = "macos")]
const TRANSIENT_TYPE: &str = "org.nspasteboard.TransientType";

/// 讀備份前後 changeCount 相同才採用這份備份；讀的期間有人寫入剪貼簿就重讀，
/// 最多三次，仍一直在變就放棄這次注入（不能拿半新半舊的備份去覆蓋）。
fn capture_while_unchanged<T>(
    change_count: impl Fn() -> isize,
    mut capture: impl FnMut() -> Result<T>,
) -> Result<(T, isize)> {
    const ATTEMPTS: usize = 3;
    for _ in 0..ATTEMPTS {
        let before = change_count();
        let snapshot = capture()?;
        if owns_unchanged(before, change_count()) {
            return Ok((snapshot, before));
        }
    }
    bail!("clipboard kept changing while it was being backed up")
}

/// 剪貼簿從某個 changeCount 之後沒被任何人寫過。
fn owns_unchanged(expected_change_count: isize, current_change_count: isize) -> bool {
    expected_change_count == current_change_count
}

/// 剪貼簿備份的大小預算。大圖常同時提供 TIFF／PNG／PDF 等多種等價格式，全部備份
/// 會讓每次聽寫都在交易鎖內搬動上百 MB；超過預算時冗餘格式不讀（不讀就不會
/// materialize），只留每個 item 的首選格式與文字類小格式。
const SNAPSHOT_BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// 超過預算後文字類格式仍保留的單一大小上限。
const SNAPSHOT_SMALL_TYPE_BYTES: usize = 64 * 1024;
/// 光首選格式合計就超過這個量（例如整張高解析照片）才放棄備份：這次照常貼上，
/// 結束時回報 `ClipboardNotRestored`。首選格式要讀了才知道大小，介於預算與這個上限
/// 之間的仍備份，不為了省一次寫回而讓使用者剛複製的圖片消失。
const SNAPSHOT_HARD_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// 文字、網址與 nspasteboard.org 標記（ConcealedType 等，通常 0 bytes）：
/// 貼到純文字欄位要靠它們；ConcealedType 掉了，剪貼簿管理器會把密碼記進歷史。
fn is_text_like_type(type_name: &str) -> bool {
    type_name.starts_with("org.nspasteboard.")
        || matches!(
            type_name,
            "public.utf8-plain-text"
                | "public.utf16-plain-text"
                | "public.utf16-external-plain-text"
                | "public.plain-text"
                | "public.text"
                | "public.html"
                | "public.rtf"
                | "public.url"
                | "public.url-name"
                | "public.file-url"
                | "NSStringPboardType"
        )
}

#[derive(Debug, PartialEq, Eq)]
enum SnapshotSelection<D> {
    /// 每個 item 要寫回的 (type, data)，維持原本的格式順序。
    Items {
        items: Vec<Vec<(String, D)>>,
        /// lazy provider 讀不到的冗餘格式數。
        unreadable_types: usize,
        /// 超過預算而沒有備份的冗餘格式數。
        dropped_types: usize,
    },
    /// 只留首選格式仍超過硬上限：這次不備份。
    TooLarge,
}

/// 決定剪貼簿要備份哪些格式；`read(item, type)` 只對真正要考慮的格式呼叫。
/// macOS 剪貼簿常有等價的冗餘格式，lazy provider 偶爾讀不到其中一種，不能因此
/// 讓整段聽寫在 Cmd+V 前失敗；但整個 item 一種格式都讀不到時仍 fail closed。
/// 每個 item 第一個讀得到的格式（來源 App 宣告的首選）必留，其餘格式在預算內
/// 才留，文字類先選，避免一張冗餘的大圖把純文字擠掉。
fn select_snapshot_types<D>(
    item_types: &[Vec<String>],
    mut read: impl FnMut(usize, usize) -> Option<D>,
    len: impl Fn(&D) -> usize,
) -> Result<SnapshotSelection<D>> {
    let mut kept: Vec<Vec<(usize, D)>> = Vec::with_capacity(item_types.len());
    let mut first_redundant = Vec::with_capacity(item_types.len());
    let mut total = 0usize;
    let mut unreadable_types = 0;
    let mut dropped_types = 0;
    for (item_index, types) in item_types.iter().enumerate() {
        if types.is_empty() {
            bail!("clipboard item {item_index} has no readable types");
        }
        let mut preferred = None;
        for type_index in 0..types.len() {
            match read(item_index, type_index) {
                Some(data) => {
                    preferred = Some((type_index, data));
                    break;
                }
                None => unreadable_types += 1,
            }
        }
        let Some((type_index, data)) = preferred else {
            bail!("clipboard item {item_index} has no materialized types");
        };
        total = total.saturating_add(len(&data));
        if total > SNAPSHOT_HARD_LIMIT_BYTES {
            return Ok(SnapshotSelection::TooLarge);
        }
        kept.push(vec![(type_index, data)]);
        first_redundant.push(type_index + 1);
    }
    for text_pass in [true, false] {
        for (item_index, types) in item_types.iter().enumerate() {
            for (type_index, type_name) in
                types.iter().enumerate().skip(first_redundant[item_index])
            {
                let text_like = is_text_like_type(type_name);
                if text_like != text_pass {
                    continue;
                }
                if !text_like && total >= SNAPSHOT_BUDGET_BYTES {
                    dropped_types += 1;
                    continue;
                }
                let Some(data) = read(item_index, type_index) else {
                    unreadable_types += 1;
                    continue;
                };
                let size = len(&data);
                if total.saturating_add(size) <= SNAPSHOT_BUDGET_BYTES
                    || (text_like && size <= SNAPSHOT_SMALL_TYPE_BYTES)
                {
                    total = total.saturating_add(size);
                    kept[item_index].push((type_index, data));
                } else {
                    dropped_types += 1;
                }
            }
        }
    }
    let items = kept
        .into_iter()
        .zip(item_types)
        .map(|(mut item, types)| {
            item.sort_by_key(|(type_index, _)| *type_index);
            item.into_iter()
                .map(|(type_index, data)| (types[type_index].clone(), data))
                .collect()
        })
        .collect();
    Ok(SnapshotSelection::Items {
        items,
        unreadable_types,
        dropped_types,
    })
}

/// 將 NSPasteboard 要保留的 item/type 讀成自有的 NSData，不保留 lazy data provider。
/// 這是 clearContents 後仍能重建剪貼簿的關鍵。直接留住 NSData，不另複製成 Vec。
#[cfg(target_os = "macos")]
struct PasteboardSnapshot {
    /// `None`：首選格式就超過硬上限，這次沒有備份，還原時回報失敗。
    items: Option<Vec<SavedPasteboardItem>>,
}

/// 一個剪貼簿 item 要寫回的 (type, data)，維持原本的格式順序。
#[cfg(target_os = "macos")]
type SavedPasteboardItem = Vec<(String, objc2::rc::Retained<objc2_foundation::NSData>)>;

#[cfg(target_os = "macos")]
impl PasteboardSnapshot {
    fn capture(pasteboard: &objc2_app_kit::NSPasteboard) -> Result<Self> {
        let Some(items) = pasteboard.pasteboardItems() else {
            return Ok(Self {
                items: Some(Vec::new()),
            });
        };
        let items: Vec<_> = items.iter().collect();
        let types: Vec<Vec<_>> = items.iter().map(|item| item.types().to_vec()).collect();
        let names: Vec<Vec<String>> = types
            .iter()
            .map(|types| {
                types
                    .iter()
                    .map(|data_type| data_type.to_string())
                    .collect()
            })
            .collect();
        // 記錄只寫數量，不寫格式名稱：shuotype.log 會附在問題回報裡，格式名稱看得出來源 App。
        match select_snapshot_types(
            &names,
            |item_index, type_index| items[item_index].dataForType(&types[item_index][type_index]),
            |data| data.len(),
        )? {
            SnapshotSelection::TooLarge => {
                tracing::warn!(
                    items = items.len(),
                    "clipboard too large to back up; it will not be restored after paste"
                );
                Ok(Self { items: None })
            }
            SnapshotSelection::Items {
                items,
                unreadable_types,
                dropped_types,
            } => {
                if unreadable_types > 0 {
                    tracing::warn!(
                        skipped_types = unreadable_types,
                        "clipboard snapshot skipped unreadable redundant formats"
                    );
                }
                if dropped_types > 0 {
                    tracing::info!(
                        dropped_types,
                        "clipboard snapshot kept preferred and text formats only (over budget)"
                    );
                }
                Ok(Self { items: Some(items) })
            }
        }
    }

    /// 無條件還原（注入寫入失敗時用：剪貼簿剛被我們清掉，必須立刻放回）。
    fn restore(&self, pasteboard: &objc2_app_kit::NSPasteboard) -> Result<bool> {
        self.restore_if(pasteboard, |_| true)
    }

    /// 先把所有格式重建成物件，`still_owned` 在 clearContents 前一刻才檢查，
    /// 讓重建期間使用者的新複製不會被清掉。回傳是否真的寫回。
    fn restore_if(
        &self,
        pasteboard: &objc2_app_kit::NSPasteboard,
        still_owned: impl Fn(&objc2_app_kit::NSPasteboard) -> bool,
    ) -> Result<bool> {
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{NSPasteboardItem, NSPasteboardWriting};
        use objc2_foundation::{NSArray, NSString};

        let Some(saved_items) = &self.items else {
            // 沒有備份：使用者已另外複製就不必還原；仍是這次的聽寫文字就回報失敗，
            // 讓呼叫端顯示「剪貼簿未能還原」。
            if !still_owned(pasteboard) {
                return Ok(false);
            }
            bail!("clipboard was too large to back up");
        };
        let mut objects = Vec::with_capacity(saved_items.len());
        for (item_index, saved_item) in saved_items.iter().enumerate() {
            let item = NSPasteboardItem::new();
            for (type_index, (type_name, data)) in saved_item.iter().enumerate() {
                let data_type = NSString::from_str(type_name);
                if !item.setData_forType(data, &data_type) {
                    // 錯誤會進 shuotype.log：只寫位置，不寫格式名稱。
                    bail!("could not rebuild clipboard item {item_index} format {type_index}");
                }
            }
            let object: objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>> =
                ProtocolObject::from_retained(item);
            objects.push(object);
        }

        let objects = NSArray::from_retained_slice(&objects);
        if !still_owned(pasteboard) {
            return Ok(false);
        }
        let change_count = pasteboard.clearContents();
        if saved_items.is_empty() {
            return Ok(true);
        }
        if !pasteboard.writeObjects(&objects) {
            bail!("NSPasteboard.writeObjects returned false");
        }
        if !owns_unchanged(change_count, pasteboard.changeCount()) {
            // clearContents 與 writeObjects 之間有人寫入；不再動剪貼簿，留給對方的內容。
            tracing::warn!("clipboard changed while restoring; leaving the newer content");
        }
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
fn write_injected_text(
    pasteboard: &objc2_app_kit::NSPasteboard,
    text: &str,
    marker: &[u8],
    snapshot: &PasteboardSnapshot,
    snapshot_change_count: isize,
) -> Result<isize> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSData, NSString};

    let item = NSPasteboardItem::new();
    let text = NSString::from_str(text);
    // SAFETY: AppKit exports this process-lifetime NSString constant.
    let string_type = unsafe { NSPasteboardTypeString };
    if !item.setString_forType(&text, string_type) {
        bail!("could not set clipboard text");
    }
    let marker_type = NSString::from_str(MARKER_TYPE);
    let marker_data = NSData::with_bytes(marker);
    if !item.setData_forType(&marker_data, &marker_type) {
        bail!("could not set clipboard ownership marker");
    }
    // 貼完就還原的暫時內容：依 nspasteboard.org 慣例標 TransientType，
    // 剪貼簿管理器（Paste、Maccy、Alfred…）才不會把每段聽寫存進歷史。
    let transient_type = NSString::from_str(TRANSIENT_TYPE);
    if !item.setData_forType(&NSData::new(), &transient_type) {
        bail!("could not mark clipboard item transient");
    }
    let object: objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>> =
        ProtocolObject::from_retained(item);
    let objects = NSArray::from_retained_slice(&[object]);

    // 備份後到清空前若使用者又複製了，這份備份已過時：不清、不注入，
    // 否則會吞掉新複製的內容、之後還原成舊的。
    if !owns_unchanged(snapshot_change_count, pasteboard.changeCount()) {
        bail!("clipboard changed after it was backed up; paste aborted");
    }
    pasteboard.clearContents();
    if !pasteboard.writeObjects(&objects) {
        // clearContents 已經破壞原剪貼簿；即使注入寫入失敗也要立即回復。
        return match snapshot.restore(pasteboard) {
            Ok(_) => Err(anyhow!("NSPasteboard.writeObjects returned false")),
            Err(restore) => Err(anyhow!(
                "NSPasteboard.writeObjects returned false; clipboard restore also failed: {restore}"
            )),
        };
    }
    Ok(pasteboard.changeCount())
}

#[cfg(target_os = "macos")]
fn current_marker(pasteboard: &objc2_app_kit::NSPasteboard) -> Option<Vec<u8>> {
    use objc2_foundation::NSString;
    let marker_type = NSString::from_str(MARKER_TYPE);
    pasteboard
        .dataForType(&marker_type)
        .map(|data| data.to_vec())
}

#[cfg(target_os = "macos")]
fn make_marker() -> Vec<u8> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{nanos}-{sequence}", std::process::id()).into_bytes()
}

/// 純邏輯：只有 changeCount 未變且 marker 仍是這次注入值才能還原。
/// 抽出來單測，避免測試觸碰使用者的 general pasteboard。
fn should_restore(
    injected_change_count: isize,
    current_change_count: isize,
    expected_marker: &[u8],
    current_marker: Option<&[u8]>,
) -> bool {
    injected_change_count == current_change_count && current_marker == Some(expected_marker)
}

/// 貼上前 ownership gate。closure 只在 changeCount 與私有 marker 都仍匹配時
/// 才會執行，讓測試能證明 clipboard 被替換時完全不會送出 Cmd+V。
fn paste_if_owned(
    injected_change_count: isize,
    current_change_count: isize,
    expected_marker: &[u8],
    current_marker: Option<&[u8]>,
    paste: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if !should_restore(
        injected_change_count,
        current_change_count,
        expected_marker,
        current_marker,
    ) {
        bail!("clipboard ownership changed before paste; paste aborted");
    }
    paste()
}

fn send_cmd_v() -> Result<()> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    let mut enigo = Enigo::new(&Settings::default()).context("init enigo")?;
    // 依目前鍵盤配置找打出 v 的鍵（Dvorak 等不在 QWERTY 的 9）；找不到才退回 9。
    let vk_v = u32::from(crate::typing_hint_keys::paste_v_keycode());
    run_cmd_v_sequence(|action| {
        let (key, direction) = match action {
            CmdVAction::PressMeta => (Key::Meta, Direction::Press),
            CmdVAction::ClickV => (Key::Other(vk_v), Direction::Click),
            CmdVAction::ReleaseMeta => (Key::Meta, Direction::Release),
        };
        enigo.key(key, direction).map_err(Into::into)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CmdVAction {
    PressMeta,
    ClickV,
    ReleaseMeta,
}

/// 將鍵序列抽成純邏輯，讓測試能證明 Click 失敗時仍一定送出 Meta release，
/// 又不必合成任何全域鍵盤事件。
fn run_cmd_v_sequence(mut send: impl FnMut(CmdVAction) -> Result<()>) -> Result<()> {
    send(CmdVAction::PressMeta)?;
    // Click 失敗也不能用 `?` 早退，否則會把 Meta 留在邏輯按下狀態。
    let click_result = send(CmdVAction::ClickV);
    let release_result = send(CmdVAction::ReleaseMeta);
    match (click_result, release_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(click), Ok(())) => Err(click),
        (Ok(()), Err(release)) => Err(release),
        (Err(click), Err(release)) => Err(anyhow!(
            "Cmd+V click failed: {click}; Meta release also failed: {release}"
        )),
    }
}

#[cfg(test)]
mod capture_tests {
    use super::{capture_while_unchanged, owns_unchanged, RunOnDrop};
    use std::cell::Cell;

    #[test]
    fn restore_guard_runs_on_panic_and_once_on_normal_path() {
        let ran = std::sync::atomic::AtomicUsize::new(0);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = RunOnDrop::new(|| ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
            panic!("paste gate panicked");
        }));
        assert!(result.is_err());
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
        let guard = RunOnDrop::new(|| ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
        assert_eq!(guard.run(), 1);
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn capture_retries_when_user_copies_during_snapshot() {
        // 讀備份期間使用者複製了新內容（changeCount 7→8）：這份備份不可用，要重讀。
        let counts = [7, 8, 8, 8];
        let reads = Cell::new(0);
        let captures = Cell::new(0);
        let (snapshot, count) = capture_while_unchanged(
            || {
                let c = counts[reads.get()];
                reads.set(reads.get() + 1);
                c
            },
            || {
                captures.set(captures.get() + 1);
                Ok(captures.get())
            },
        )
        .unwrap();
        assert_eq!((snapshot, count), (2, 8));
    }

    #[test]
    fn capture_gives_up_when_clipboard_keeps_changing() {
        let next = Cell::new(0);
        let result = capture_while_unchanged(
            || {
                next.set(next.get() + 1);
                next.get()
            },
            || Ok(()),
        );
        assert!(result.is_err());
    }

    #[test]
    fn clear_only_when_clipboard_unchanged_since_snapshot() {
        assert!(owns_unchanged(5, 5));
        assert!(!owns_unchanged(5, 6));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        combine_paste_and_restore, paste_if_owned, paste_transaction_lock, run_cmd_v_sequence,
        select_snapshot_types, should_restore, CmdVAction, PasteOutcome, SnapshotSelection,
        SNAPSHOT_BUDGET_BYTES, SNAPSHOT_HARD_LIMIT_BYTES,
    };
    use super::{
        replace_verified, utf16_byte, DeliveredText, DeliveryAnchor, DeliveryMemory,
        PrePasteCommit, RevertField, TextInjector, ANCHOR_TTL,
    };
    use anyhow::bail;
    use anyhow::Result;
    use std::sync::Mutex;
    use std::time::Instant;

    #[test]
    fn restore_failure_after_successful_paste_is_reported_without_failing_the_paste() {
        assert_eq!(
            combine_paste_and_restore(Ok(()), Ok(())).unwrap(),
            PasteOutcome::Clean
        );
        assert_eq!(
            combine_paste_and_restore(Ok(()), Err(anyhow::anyhow!("restore"))).unwrap(),
            PasteOutcome::ClipboardNotRestored
        );
        let paste_only =
            combine_paste_and_restore(Err(anyhow::anyhow!("paste aborted")), Ok(())).unwrap_err();
        assert_eq!(paste_only.to_string(), "paste aborted");
        let both = combine_paste_and_restore(
            Err(anyhow::anyhow!("paste")),
            Err(anyhow::anyhow!("restore")),
        );
        assert!(both
            .unwrap_err()
            .to_string()
            .contains("restore also failed"));
    }

    fn delivered(text: &str, raw: &str, id: u64) -> DeliveredText {
        DeliveredText {
            text: text.into(),
            raw: raw.into(),
            id,
        }
    }

    #[test]
    fn delivery_anchor_expires_and_uses_exact_utf16_range() {
        let now = Instant::now();
        let anchor = DeliveryAnchor {
            created: now,
            start: 3,
            text: delivered("結果😀", "原文", 1),
        };
        assert_eq!(
            anchor.replacement("😀前結果😀後", now),
            Some("😀前原文後".into())
        );
        assert!(anchor
            .replacement("😀前結果😀後", now + ANCHOR_TTL)
            .is_none());
        assert!(anchor.replacement("😀前修改後", now).is_none());
        let split = DeliveryAnchor { start: 1, ..anchor };
        assert!(split.replacement("😀結果😀", now).is_none());
    }

    #[test]
    fn oversized_replacement_falls_back_before_any_field_change() {
        let field = TestField::new();
        let anchor = DeliveryAnchor {
            created: Instant::now(),
            start: 3,
            text: delivered(
                "結果😀",
                &"原".repeat(crate::context::EDIT_FIELD_UTF16_CAP),
                1,
            ),
        };
        assert!(!replace_verified(&anchor, &field, &NoInjector));
        assert_eq!(*field.value.lock().unwrap(), "😀前結果😀後");
    }

    #[test]
    fn next_delivery_overwrites_anchor_even_for_raw_output() {
        let memory = DeliveryMemory::default();
        let (old, rx) = std::sync::mpsc::channel();
        memory.remember(delivered("結果", "原文", 1), Some(old));
        memory.remember(delivered("下一筆", "下一筆", 2), None);
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        assert_eq!(memory.last_result().unwrap().id, 2);
        memory.clear();
        assert!(memory.last_result().is_none());
    }

    /// 歷史刪掉的那筆不能再被 ⌃⌘V 貼上或 ⌃⌘Z 換回；刪的是別筆就不動。
    #[test]
    fn forgetting_a_deleted_delivery_only_drops_that_one() {
        let memory = DeliveryMemory::default();
        let (anchor, rx) = std::sync::mpsc::channel();
        memory.remember(delivered("結果", "原文", 7), Some(anchor));
        memory.forget(6);
        assert_eq!(memory.last_result().unwrap().id, 7);
        memory.forget(7);
        assert!(memory.last_result().is_none());
        // 還原用的欄位 anchor 一起放掉。
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        let revert = memory.revert_with(
            std::sync::Arc::new(NoInjector),
            |_| panic!("must not copy deleted text"),
            |_| panic!("must not mark deleted delivery"),
        );
        assert_eq!(revert.unwrap(), "目前沒有可還原的結果");
    }

    /// 聽寫收尾晚於下一筆記住交付時，不能把「上一筆」蓋回較舊的那筆。
    #[test]
    fn late_dictation_finish_does_not_replace_newer_delivery() {
        let memory = DeliveryMemory::default();
        memory.remember(delivered("下一筆", "下一筆", 9), None);
        super::remember_delivery_unless_superseded(&memory, None, delivered("舊", "舊的", 5));
        assert_eq!(memory.last_result().unwrap().id, 9);
        super::remember_delivery_unless_superseded(&memory, None, delivered("新", "新的", 12));
        let last = memory.last_result().unwrap();
        assert_eq!((last.id, last.text.as_str()), (12, "新"));
    }

    /// 文字有改過才交給 worker 等「換回原文」；沒改過就放掉 prepared，worker 收不到 arm。
    #[test]
    fn armed_worker_only_arms_changed_text() {
        let prepared = || {
            let (arm, armed) = std::sync::mpsc::channel();
            let (worker, _requests) = std::sync::mpsc::channel();
            (super::PreparedDelivery { arm, worker }, armed)
        };
        let (unchanged, armed) = prepared();
        assert!(super::armed_worker(Some(unchanged), &delivered("同", "同", 1)).is_none());
        assert!(matches!(
            armed.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        let (changed, armed) = prepared();
        assert!(super::armed_worker(Some(changed), &delivered("整理後", "原文", 2)).is_some());
        assert_eq!(armed.try_recv().unwrap().id, 2);
        assert!(super::armed_worker(None, &delivered("整理後", "原文", 3)).is_none());
    }

    struct TestField {
        value: Mutex<String>,
        selection: Mutex<(usize, usize)>,
        focused: std::sync::atomic::AtomicBool,
        selectable: std::sync::atomic::AtomicBool,
        pastes: std::sync::atomic::AtomicUsize,
    }
    impl TestField {
        fn new() -> Self {
            Self {
                value: Mutex::new("😀前結果😀後".into()),
                selection: Mutex::new((9, 0)),
                focused: true.into(),
                selectable: true.into(),
                pastes: 0.into(),
            }
        }
    }
    impl RevertField for TestField {
        fn read(&self) -> Option<String> {
            self.focused
                .load(std::sync::atomic::Ordering::SeqCst)
                .then(|| self.value.lock().unwrap().clone())
        }
        fn selected_range(&self) -> Option<(usize, usize)> {
            self.read().map(|_| *self.selection.lock().unwrap())
        }
        fn select_range(&self, range: (usize, usize)) -> bool {
            if self.read().is_none() || !self.selectable.load(std::sync::atomic::Ordering::SeqCst) {
                return false;
            }
            *self.selection.lock().unwrap() = range;
            true
        }
    }
    struct TestInjector<'a>(&'a TestField);
    impl TextInjector for TestInjector<'_> {
        fn inject(&self, text: &str, commit: &PrePasteCommit<'_>) -> Result<PasteOutcome> {
            commit(&|| {
                let mut value = self.0.value.lock().unwrap();
                let range = *self.0.selection.lock().unwrap();
                let start = utf16_byte(&value, range.0).unwrap();
                let end = utf16_byte(&value, range.0 + range.1).unwrap();
                value.replace_range(start..end, text);
                self.0
                    .pastes
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
            .map(|()| PasteOutcome::Clean)
        }
    }
    struct NoInjector;
    impl TextInjector for NoInjector {
        fn inject(&self, _: &str, _: &PrePasteCommit<'_>) -> Result<PasteOutcome> {
            panic!("unexpected injection")
        }
    }

    #[test]
    fn capture_wait_counts_from_capture_start() {
        let (tx, rx) = std::sync::mpsc::channel();
        // 已過了等待上限、但結果早就到了：照樣拿得到。
        use super::wait_ready;
        use std::time::Duration;
        let long_ago = Instant::now() - Duration::from_millis(500);
        tx.send(()).unwrap();
        assert!(wait_ready(&rx, long_ago).is_some());
        // 還沒到：只等剩下的時間，不再從頭等 350ms。
        let started = Instant::now() - Duration::from_millis(300);
        let waited = Instant::now();
        assert!(wait_ready(&rx, started).is_none());
        assert!(waited.elapsed() < Duration::from_millis(200));
        drop(tx);
    }

    #[test]
    fn default_inject_after_runs_before_paste_first() {
        struct Plain;
        impl TextInjector for Plain {
            fn inject(&self, _: &str, commit: &PrePasteCommit<'_>) -> Result<PasteOutcome> {
                commit(&|| Ok(())).map(|()| PasteOutcome::Clean)
            }
        }
        let order = Mutex::new(Vec::new());
        let outcome = Plain
            .inject_after("x", &|| order.lock().unwrap().push("before"), &|paste| {
                order.lock().unwrap().push("commit");
                paste()
            })
            .unwrap();
        assert_eq!(outcome, PasteOutcome::Clean);
        assert_eq!(*order.lock().unwrap(), ["before", "commit"]);
    }

    #[test]
    fn verified_revert_replaces_only_the_inserted_span() {
        let field = TestField::new();
        let anchor = DeliveryAnchor {
            created: Instant::now(),
            start: 3,
            text: delivered("結果😀", "原文", 1),
        };
        assert!(replace_verified(&anchor, &field, &TestInjector(&field)));
        assert_eq!(*field.value.lock().unwrap(), "😀前原文後");
        assert_eq!(field.pastes.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn verification_failure_never_pastes_or_changes_the_field() {
        use std::sync::atomic::Ordering;
        let field = TestField::new();
        let anchor = DeliveryAnchor {
            created: Instant::now(),
            start: 3,
            text: delivered("別的結果", "原文", 1),
        };
        assert!(!replace_verified(&anchor, &field, &NoInjector));
        let anchor = DeliveryAnchor {
            text: delivered("結果😀", "原文", 1),
            ..anchor
        };
        field.focused.store(false, Ordering::SeqCst);
        assert!(!replace_verified(&anchor, &field, &NoInjector));
        field.focused.store(true, Ordering::SeqCst);
        field.selectable.store(false, Ordering::SeqCst);
        assert!(!replace_verified(&anchor, &field, &TestInjector(&field)));
        assert_eq!(*field.value.lock().unwrap(), "😀前結果😀後");
        assert_eq!(*field.selection.lock().unwrap(), (9, 0));
        assert_eq!(field.pastes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn losing_focus_during_clipboard_settle_aborts_before_selection_or_paste() {
        struct FocusChanges<'a>(&'a TestField);
        impl TextInjector for FocusChanges<'_> {
            fn inject(&self, _: &str, commit: &PrePasteCommit<'_>) -> Result<PasteOutcome> {
                self.0
                    .focused
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                commit(&|| panic!("must not paste into a changed focus"))
                    .map(|()| PasteOutcome::Clean)
            }
        }
        let field = TestField::new();
        let anchor = DeliveryAnchor {
            created: Instant::now(),
            start: 3,
            text: delivered("結果😀", "原文", 1),
        };
        assert!(!replace_verified(&anchor, &field, &FocusChanges(&field)));
        assert_eq!(*field.value.lock().unwrap(), "😀前結果😀後");
        assert_eq!(*field.selection.lock().unwrap(), (9, 0));
    }

    #[test]
    fn missing_anchor_copies_raw_without_marking_reverted() {
        let memory = DeliveryMemory::default();
        memory.remember(delivered("結果", "原文", 7), None);
        let copied = Mutex::new(String::new());
        let message = memory
            .revert_with(
                std::sync::Arc::new(NoInjector),
                |text| {
                    *copied.lock().unwrap() = text.into();
                    Ok(())
                },
                |_| panic!("clipboard fallback is not a revert"),
            )
            .unwrap();
        assert_eq!(message, "無法自動替換，原文已複製");
        assert_eq!(*copied.lock().unwrap(), "原文");
        assert_eq!(memory.last_result().unwrap().text, "結果");
    }

    #[test]
    fn restore_only_when_change_count_and_marker_match() {
        let marker = b"shuotype-owner";
        assert!(should_restore(12, 12, marker, Some(marker)));
        assert!(!should_restore(12, 13, marker, Some(marker)));
        assert!(!should_restore(12, 12, marker, Some(b"someone-else")));
        assert!(!should_restore(12, 12, marker, None));
    }

    #[test]
    fn pre_paste_guard_never_calls_paste_after_clipboard_replacement() {
        let marker = b"shuotype-owner";
        let mut called = false;
        let error = paste_if_owned(12, 13, marker, Some(b"replacement"), || {
            called = true;
            Ok(())
        })
        .unwrap_err();

        assert!(!called);
        assert!(error.to_string().contains("paste aborted"));
    }

    #[test]
    fn pre_paste_guard_calls_paste_only_while_ownership_matches() {
        let marker = b"shuotype-owner";
        let mut called = false;
        paste_if_owned(12, 12, marker, Some(marker), || {
            called = true;
            Ok(())
        })
        .unwrap();
        assert!(called);
    }

    #[test]
    fn changed_target_never_calls_paste_even_when_clipboard_is_owned() {
        let marker = b"shuotype-owner";
        let mut called = false;
        let error = paste_if_owned(12, 12, marker, Some(marker), || {
            let target_allowed = false;
            if !target_allowed {
                bail!("paste target or session changed before paste; paste aborted");
            }
            called = true;
            Ok(())
        })
        .unwrap_err();

        assert!(!called);
        assert!(error.to_string().contains("target or session changed"));
    }

    #[test]
    fn clipboard_transaction_lock_rejects_interleaving() {
        let guard = paste_transaction_lock().lock().unwrap();
        assert!(paste_transaction_lock().try_lock().is_err());
        drop(guard);
        assert!(paste_transaction_lock().try_lock().is_ok());
    }

    const MB: usize = 1024 * 1024;

    /// 以 (type 名稱, 大小或讀不到) 描述剪貼簿，回傳選擇結果與實際讀過哪些格式。
    /// 測試資料用大小代替內容，不必真的配置上百 MB。
    fn select(
        items: &[&[(&str, Option<usize>)]],
    ) -> (
        anyhow::Result<SnapshotSelection<usize>>,
        Vec<(usize, usize)>,
    ) {
        let names: Vec<Vec<String>> = items
            .iter()
            .map(|types| types.iter().map(|(name, _)| name.to_string()).collect())
            .collect();
        let mut reads = Vec::new();
        let result = select_snapshot_types(
            &names,
            |item, index| {
                reads.push((item, index));
                items[item][index].1
            },
            |size| *size,
        );
        (result, reads)
    }

    fn kept(selection: SnapshotSelection<usize>) -> Vec<Vec<String>> {
        match selection {
            SnapshotSelection::Items { items, .. } => items
                .into_iter()
                .map(|types| types.into_iter().map(|(name, _)| name).collect())
                .collect(),
            SnapshotSelection::TooLarge => panic!("expected a snapshot"),
        }
    }

    #[test]
    fn snapshot_keeps_readable_flavors_when_a_redundant_flavor_is_unavailable() {
        let (result, _) = select(&[&[
            ("public.rtf", None),
            ("public.utf8-plain-text", Some(5)),
            ("public.utf16-external-plain-text", Some(12)),
        ]]);
        let SnapshotSelection::Items {
            items,
            unreadable_types,
            dropped_types,
        } = result.unwrap()
        else {
            panic!("expected a snapshot");
        };
        assert_eq!((unreadable_types, dropped_types), (1, 0));
        assert_eq!(
            items,
            vec![vec![
                ("public.utf8-plain-text".to_string(), 5),
                ("public.utf16-external-plain-text".to_string(), 12),
            ]]
        );
    }

    #[test]
    fn snapshot_still_fails_closed_when_an_entire_item_is_unreadable() {
        let (result, _) = select(&[
            &[("public.utf8-plain-text", Some(5))],
            &[],
            &[("public.rtf", None)],
        ]);
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("clipboard item 1 has no readable types"));
        let (result, _) = select(&[
            &[("public.utf8-plain-text", Some(5))],
            &[("public.rtf", None), ("public.utf8-plain-text", None)],
        ]);
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("clipboard item 1 has no materialized types"));
    }

    #[test]
    fn snapshot_keeps_every_format_while_under_the_budget() {
        let (result, reads) = select(&[
            &[
                ("public.png", Some(3 * MB)),
                ("public.tiff", Some(9 * MB)),
                ("public.utf8-plain-text", Some(10)),
            ],
            &[("com.example.custom", Some(MB))],
        ]);
        assert_eq!(
            kept(result.unwrap()),
            vec![
                vec!["public.png", "public.tiff", "public.utf8-plain-text"],
                vec!["com.example.custom"],
            ]
        );
        assert_eq!(reads.len(), 4);
    }

    #[test]
    fn snapshot_over_budget_keeps_preferred_and_text_without_reading_other_formats() {
        // 首選的 TIFF 已用完預算：純文字與 ConcealedType 標記照留（貼到純文字欄位、
        // 密碼管理器的標記都靠它們），冗餘的 PNG／PDF 不讀、不備份。
        let (result, reads) = select(&[&[
            ("public.tiff", Some(SNAPSHOT_BUDGET_BYTES)),
            ("public.png", Some(3 * MB)),
            ("public.utf8-plain-text", Some(10)),
            ("com.adobe.pdf", Some(2 * MB)),
            ("org.nspasteboard.ConcealedType", Some(0)),
        ]]);
        let selection = result.unwrap();
        let SnapshotSelection::Items { dropped_types, .. } = &selection else {
            panic!("expected a snapshot");
        };
        assert_eq!(*dropped_types, 2);
        assert_eq!(
            kept(selection),
            vec![vec![
                "public.tiff",
                "public.utf8-plain-text",
                "org.nspasteboard.ConcealedType"
            ]]
        );
        assert!(!reads.contains(&(0, 1)), "PNG must not be materialized");
        assert!(!reads.contains(&(0, 3)), "PDF must not be materialized");
    }

    #[test]
    fn snapshot_text_formats_are_not_crowded_out_by_a_big_redundant_image() {
        // PDF 恰好能塞滿剩下的預算；文字先選，PDF 才被捨棄，而不是反過來。
        let (result, _) = select(&[&[
            ("public.rtf", Some(MB)),
            ("com.adobe.pdf", Some(SNAPSHOT_BUDGET_BYTES - MB)),
            ("public.utf8-plain-text", Some(100 * 1024)),
        ]]);
        assert_eq!(
            kept(result.unwrap()),
            vec![vec!["public.rtf", "public.utf8-plain-text"]]
        );
    }

    #[test]
    fn snapshot_budget_counts_across_items() {
        let (result, _) = select(&[
            &[("public.png", Some(10 * MB)), ("public.tiff", Some(MB))],
            &[("public.png", Some(5 * MB)), ("public.tiff", Some(2 * MB))],
        ]);
        // 首選合計 15 MB；第一個 item 的 TIFF 剛好塞進 16 MB，第二個的就不行。
        assert_eq!(
            kept(result.unwrap()),
            vec![vec!["public.png", "public.tiff"], vec!["public.png"]]
        );
    }

    #[test]
    fn snapshot_gives_up_only_when_preferred_formats_exceed_the_hard_limit() {
        // 單一首選格式超過預算但未達硬上限：仍備份，避免使用者的圖片被聽寫吃掉。
        let (result, _) = select(&[&[
            ("public.tiff", Some(SNAPSHOT_HARD_LIMIT_BYTES)),
            ("public.png", Some(MB)),
        ]]);
        assert_eq!(kept(result.unwrap()), vec![vec!["public.tiff"]]);

        let (result, reads) = select(&[
            &[("public.tiff", Some(SNAPSHOT_HARD_LIMIT_BYTES / 2 + 1))],
            &[("public.tiff", Some(SNAPSHOT_HARD_LIMIT_BYTES / 2 + 1))],
            &[("public.utf8-plain-text", Some(10))],
        ]);
        assert_eq!(result.unwrap(), SnapshotSelection::TooLarge);
        assert!(!reads.contains(&(2, 0)), "stop reading once over the limit");
    }

    #[test]
    fn cmd_v_releases_meta_even_when_click_fails() {
        let mut actions = Vec::new();
        let error = run_cmd_v_sequence(|action| {
            actions.push(action);
            if action == CmdVAction::ClickV {
                bail!("simulated click failure");
            }
            Ok(())
        })
        .unwrap_err();

        assert!(error.to_string().contains("simulated click failure"));
        assert_eq!(
            actions,
            vec![
                CmdVAction::PressMeta,
                CmdVAction::ClickV,
                CmdVAction::ReleaseMeta
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_snapshot_restores_all_items_and_formats() {
        use super::PasteboardSnapshot;
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{
            NSApplication, NSPasteboard, NSPasteboardItem, NSPasteboardTypeHTML,
            NSPasteboardTypeString, NSPasteboardWriting,
        };
        use objc2_foundation::{NSArray, NSData, NSString};

        objc2::rc::autoreleasepool(|_| {
            assert!(NSApplication::load());
            let pasteboard_name = NSString::from_str(&format!(
                "io.github.livejiaquan.shuotype.tests.{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let pasteboard = NSPasteboard::pasteboardWithName(&pasteboard_name);
            let text_type = unsafe { NSPasteboardTypeString };
            let html_type = unsafe { NSPasteboardTypeHTML };
            let binary_type = NSString::from_str("io.github.livejiaquan.shuotype.test-binary");

            let first = NSPasteboardItem::new();
            assert!(first.setString_forType(&NSString::from_str("plain text"), text_type));
            assert!(first.setData_forType(&NSData::with_bytes(&[0, 1, 2, 255]), &binary_type));
            let second = NSPasteboardItem::new();
            assert!(second.setData_forType(&NSData::with_bytes(b"<b>rich</b>"), html_type));

            let first: objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>> =
                ProtocolObject::from_retained(first);
            let second: objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>> =
                ProtocolObject::from_retained(second);
            let objects = NSArray::from_retained_slice(&[first, second]);
            let initial_count = pasteboard.changeCount();
            pasteboard.clearContents();
            assert!(pasteboard.writeObjects(&objects));
            let populated_count = pasteboard.changeCount();
            assert!(populated_count > initial_count);

            let snapshot = PasteboardSnapshot::capture(&pasteboard).unwrap();
            pasteboard.clearContents();
            assert!(pasteboard.changeCount() > populated_count);
            snapshot.restore(&pasteboard).unwrap();

            let restored = pasteboard.pasteboardItems().unwrap();
            assert_eq!(restored.len(), 2);
            let mut restored = restored.iter();
            let restored_first = restored.next().unwrap();
            let restored_second = restored.next().unwrap();
            assert_eq!(
                restored_first.stringForType(text_type).unwrap().to_string(),
                "plain text"
            );
            assert_eq!(
                restored_first.dataForType(&binary_type).unwrap().to_vec(),
                vec![0, 1, 2, 255]
            );
            assert_eq!(
                restored_second.dataForType(html_type).unwrap().to_vec(),
                b"<b>rich</b>"
            );
            pasteboard.clearContents();
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_pre_paste_guard_detects_replaced_named_pasteboard() {
        use super::{current_marker, write_injected_text, PasteboardSnapshot};
        use objc2_app_kit::{NSApplication, NSPasteboard};
        use objc2_foundation::NSString;

        objc2::rc::autoreleasepool(|_| {
            assert!(NSApplication::load());
            let pasteboard_name = NSString::from_str(&format!(
                "io.github.livejiaquan.shuotype.tests.pre-paste.{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let pasteboard = NSPasteboard::pasteboardWithName(&pasteboard_name);
            pasteboard.clearContents();
            let snapshot = PasteboardSnapshot::capture(&pasteboard).unwrap();

            let marker = b"shuotype-owner";
            let injected_count = write_injected_text(
                &pasteboard,
                "ShuoType text",
                marker,
                &snapshot,
                pasteboard.changeCount(),
            )
            .unwrap();
            let mut first_called = false;
            paste_if_owned(
                injected_count,
                pasteboard.changeCount(),
                marker,
                current_marker(&pasteboard).as_deref(),
                || {
                    first_called = true;
                    Ok(())
                },
            )
            .unwrap();
            assert!(first_called);

            // 模擬 clipboard manager 在 settle 期間換掉內容；測試 closure 不會送鍵。
            write_injected_text(
                &pasteboard,
                "replacement",
                b"other-owner",
                &snapshot,
                pasteboard.changeCount(),
            )
            .unwrap();
            let mut replacement_pasted = false;
            let error = paste_if_owned(
                injected_count,
                pasteboard.changeCount(),
                marker,
                current_marker(&pasteboard).as_deref(),
                || {
                    replacement_pasted = true;
                    Ok(())
                },
            )
            .unwrap_err();
            assert!(!replacement_pasted);
            assert!(error.to_string().contains("paste aborted"));
            pasteboard.clearContents();
        });
    }

    /// 備份後、清空前使用者又複製了：不可清掉新內容，也不注入。
    #[cfg(target_os = "macos")]
    #[test]
    fn native_write_refuses_when_user_copied_after_backup() {
        use super::{write_injected_text, PasteboardSnapshot};
        use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::NSString;

        objc2::rc::autoreleasepool(|_| {
            assert!(NSApplication::load());
            let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&format!(
                "io.github.livejiaquan.shuotype.tests.stale-backup.{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )));
            let text_type = unsafe { NSPasteboardTypeString };
            pasteboard.clearContents();
            assert!(pasteboard.setString_forType(&NSString::from_str("A"), text_type));
            let backup_count = pasteboard.changeCount();
            let snapshot = PasteboardSnapshot::capture(&pasteboard).unwrap();

            pasteboard.clearContents();
            assert!(pasteboard.setString_forType(&NSString::from_str("B"), text_type));
            let error = write_injected_text(&pasteboard, "ShuoType", b"m", &snapshot, backup_count)
                .unwrap_err();
            assert!(error.to_string().contains("paste aborted"));
            assert_eq!(
                pasteboard.stringForType(text_type).unwrap().to_string(),
                "B"
            );
            pasteboard.clearContents();
        });
    }

    /// 還原前一刻才查擁有權：使用者已複製新內容就不覆蓋。
    #[cfg(target_os = "macos")]
    #[test]
    fn native_restore_leaves_newer_user_copy() {
        use super::PasteboardSnapshot;
        use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::NSString;

        objc2::rc::autoreleasepool(|_| {
            assert!(NSApplication::load());
            let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&format!(
                "io.github.livejiaquan.shuotype.tests.restore-owner.{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )));
            let text_type = unsafe { NSPasteboardTypeString };
            pasteboard.clearContents();
            assert!(pasteboard.setString_forType(&NSString::from_str("A"), text_type));
            let snapshot = PasteboardSnapshot::capture(&pasteboard).unwrap();
            pasteboard.clearContents();
            assert!(pasteboard.setString_forType(&NSString::from_str("B"), text_type));

            let restored = snapshot.restore_if(&pasteboard, |_| false).unwrap();
            assert!(!restored);
            assert_eq!(
                pasteboard.stringForType(text_type).unwrap().to_string(),
                "B"
            );
            assert!(snapshot.restore_if(&pasteboard, |_| true).unwrap());
            assert_eq!(
                pasteboard.stringForType(text_type).unwrap().to_string(),
                "A"
            );
            pasteboard.clearContents();
        });
    }

    /// 剪貼簿太大沒有備份：仍是聽寫文字時回報失敗（呼叫端顯示未能還原），
    /// 使用者已另外複製就不算失敗；兩種情況都不動剪貼簿。
    #[cfg(target_os = "macos")]
    #[test]
    fn native_restore_without_backup_reports_failure_only_while_owned() {
        use super::{combine_paste_and_restore, PasteboardSnapshot};
        use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::NSString;

        objc2::rc::autoreleasepool(|_| {
            assert!(NSApplication::load());
            let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&format!(
                "io.github.livejiaquan.shuotype.tests.no-backup.{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )));
            let text_type = unsafe { NSPasteboardTypeString };
            pasteboard.clearContents();
            assert!(pasteboard.setString_forType(&NSString::from_str("ShuoType"), text_type));
            let snapshot = PasteboardSnapshot { items: None };

            let owned = snapshot.restore_if(&pasteboard, |_| true);
            assert!(owned
                .as_ref()
                .unwrap_err()
                .to_string()
                .contains("too large to back up"));
            assert_eq!(
                combine_paste_and_restore(Ok(()), owned.map(|_| ())).unwrap(),
                PasteOutcome::ClipboardNotRestored
            );
            assert!(!snapshot.restore_if(&pasteboard, |_| false).unwrap());
            assert_eq!(
                pasteboard.stringForType(text_type).unwrap().to_string(),
                "ShuoType"
            );
            pasteboard.clearContents();
        });
    }
}
