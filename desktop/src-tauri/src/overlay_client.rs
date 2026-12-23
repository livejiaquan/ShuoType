//! 沿用 prototype 的 Swift `mic_indicator` overlay（SPEC D10）：
//! Rust spawn 該二進位（argv[1] = 本進程 pid，argv[2] = `--quiet`），以 Unix socket
//! `~/.shuotype/indicator.sock` 送單行文字命令，協議與 prototype 完全相同：
//! recording / handsfree / level <rms> / processing / success / cancel / error / quit
//! 反方向是膠囊上的按鈕：免持 `button cancel|done <session>`，
//! 提示卡片 `button action|dismiss <card id>`；選單列沿同一條連線送
//! `button paste-last`、`button open-page history|settings`、
//! `button mic <裝置名稱|auto>`（麥克風子選單：排到第一）與 `button mic-refresh`（子選單打開時要最新狀態）。
//! Rust → 選單列：`mic-status <勾選項目>␟<目前使用的裝置>␟<裝置1>␟<裝置2>…`。
//! Additive commands: processing-wait / countdown <MM:SS> / mode <標籤> /
//! processing-stage <文字> (old peers ignore them).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// `mode <標籤>`：見 [`OverlayClient::mode`]。
pub fn mode_command(label: &str) -> String {
    format!("mode {}", one_line(label))
}

/// `processing-stage <文字>`：處理階段（辨識中…／整理中…）。Swift 只在處理滿 3 秒後
/// 才顯示，所以 Rust 在階段一開始就送；「仍在處理上次」的等待提示優先。
pub fn processing_stage_command(text: &str) -> String {
    format!("processing-stage {}", one_line(text))
}

/// `mic-status`：欄位以 U+001F 分隔，名稱裡的換行與分隔字元一律換成空白。
pub fn microphone_status_command(
    checked: &str,
    current: Option<&str>,
    devices: &[String],
) -> String {
    let clean = |text: &str| text.replace(['\r', '\n', '\u{1F}'], " ");
    let mut fields = vec![clean(checked), clean(current.unwrap_or(""))];
    fields.extend(devices.iter().map(|name| clean(name)));
    format!("mic-status {}", fields.join("\u{1F}"))
}

/// 膠囊上的按鈕：免持左右按鈕帶錄音 session；提示卡片帶卡片 id。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayButton {
    Cancel(u64),
    Done(u64),
    /// 卡片上的主要按鈕（複製、重試、打開設定）。
    Action(u64),
    /// 卡片的 × 或逾時。
    Dismiss(u64),
    /// 選單列「貼上上一筆」。
    PasteLast,
    /// 選單列切換主視窗頁面。App 已在執行時 macOS 不會把啟動參數傳進來，只能走 socket。
    OpenPage(&'static str),
    /// 選單列「麥克風」子選單：把這一項（裝置名稱或 `auto`）排到第一。
    Microphone(String),
    /// 選單列麥克風子選單打開了，要最新的裝置清單與目前使用的麥克風。
    MicrophoneRefresh,
}

/// 膠囊提示卡片的內容（標題、說明、可選按鈕）。`button` 為 None 時只有 ×。
#[derive(Default)]
pub struct Card<'a> {
    pub id: u64,
    pub error: bool,
    pub seconds: u64,
    pub icon: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub button: Option<&'a str>,
    /// 按下後按鈕改成的文字（例如「已複製」）；None 表示按下後收起卡片。
    pub pressed: Option<&'a str>,
    pub lines: u8,
}

impl OverlayButton {
    fn parse(line: &str) -> Option<Self> {
        let line = line.trim_end_matches(['\r', '\n']);
        // 裝置名稱可能含空白，整行剩下的部分都是名稱。
        if let Some(name) = line.strip_prefix("button mic ") {
            let name = name.trim();
            return (!name.is_empty() && !name.chars().any(char::is_control))
                .then(|| Self::Microphone(name.to_string()));
        }
        let mut parts = line.split_whitespace();
        if parts.next()? != "button" {
            return None;
        }
        let action = parts.next()?;
        if action == "paste-last" {
            return parts.next().is_none().then_some(Self::PasteLast);
        }
        if action == "mic-refresh" {
            return parts.next().is_none().then_some(Self::MicrophoneRefresh);
        }
        if action == "open-page" {
            let page = match parts.next()? {
                "history" => "history",
                "settings" => "settings",
                _ => return None,
            };
            return parts.next().is_none().then_some(Self::OpenPage(page));
        }
        let session = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        match action {
            "cancel" => Some(Self::Cancel(session)),
            "done" => Some(Self::Done(session)),
            "action" => Some(Self::Action(session)),
            "dismiss" => Some(Self::Dismiss(session)),
            _ => None,
        }
    }
}

type ButtonHandler = Arc<Mutex<Option<Box<dyn Fn(OverlayButton) + Send>>>>;

/// 膠囊目前該顯示什麼（錄音中＋免持＋標籤、處理中＋階段、仍有效的卡片）。
/// sidecar 當掉重啟後是一片空白；重連時照這份重送，免持錄音的指示與完成／取消按鈕才會回來。
#[derive(Debug, Default)]
struct CapsuleReplay {
    state: Vec<String>,
    /// (卡片 id, 指令, 到期時間)
    card: Option<(u64, String, Instant)>,
    /// 選單列麥克風子選單的最新狀態。
    microphone: Option<String>,
}

impl CapsuleReplay {
    fn observe(&mut self, command: &str, now: Instant) {
        let action = command.split_whitespace().next().unwrap_or("");
        match action {
            "recording" => {
                self.state = vec![command.to_string()];
                // 新錄音會收起卡片。
                self.card = None;
            }
            "processing" => self.state = vec![command.to_string()],
            "handsfree" | "mode" => self.state.push(command.to_string()),
            "mic-status" => self.microphone = Some(command.to_string()),
            "processing-stage" => {
                self.state
                    .retain(|line| !line.starts_with("processing-stage "));
                self.state.push(command.to_string());
            }
            "success" | "error" | "cancel" | "hide" | "quit" => self.state.clear(),
            "card" => {
                // 卡片是這次處理的終點。
                self.state.clear();
                let mut head = command.split_whitespace().skip(1);
                let id = head.next().and_then(|id| id.parse::<u64>().ok());
                let seconds = head.nth(1).and_then(|s| s.parse::<u64>().ok());
                self.card = id.zip(seconds).map(|(id, seconds)| {
                    (id, command.to_string(), now + Duration::from_secs(seconds))
                });
            }
            "card-clear" => match command.split_whitespace().nth(1) {
                Some(id) => {
                    if let Ok(id) = id.parse() {
                        self.forget_card(id);
                    }
                }
                None => self.card = None,
            },
            _ => {}
        }
    }

    fn forget_card(&mut self, id: u64) {
        if self
            .card
            .as_ref()
            .is_some_and(|(current, _, _)| *current == id)
        {
            self.card = None;
        }
    }

    fn lines(&self, now: Instant) -> Vec<String> {
        let mut lines: Vec<String> = self.microphone.iter().cloned().collect();
        lines.extend(self.state.iter().cloned());
        if let Some((_, line, expires)) = &self.card {
            if now < *expires {
                lines.push(line.clone());
            }
        }
        lines
    }
}

pub fn socket_path() -> PathBuf {
    dirs::home_dir()
        .expect("no home dir")
        .join(".shuotype")
        .join("indicator.sock")
}

/// 正式版只接受 Tauri `externalBin` 放在主程式同目錄的 sidecar，不能依賴
/// repo 或 `/usr/local/bin`。debug build 才允許環境變數與 source tree fallback。
fn find_indicator() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("mic_indicator");
            if p.exists() {
                return Some(p);
            }
        }
    }

    #[cfg(debug_assertions)]
    {
        if let Ok(p) = std::env::var("SHUOTYPE_INDICATOR_PATH") {
            let p = PathBuf::from(p);
            if p.exists() {
                return Some(p);
            }
        }

        // `beforeDevCommand` 產生的 target-triple sidecar。
        let built = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join(format!("mic_indicator-{}", env!("TAURI_ENV_TARGET_TRIPLE")));
        if built.exists() {
            return Some(built);
        }

        // 保留給直接 `cargo run` 的開發流程；正式 binary 不會編入這條路徑。
        let prototype =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../prototype/mic_indicator");
        if prototype.exists() {
            return Some(prototype);
        }
    }

    None
}

pub struct OverlayClient {
    child: Arc<Mutex<Option<Child>>>,
    stream: Arc<Mutex<Option<UnixStream>>>,
    buttons: ButtonHandler,
    /// App 結束流程開始後設為 true：監看執行緒不再重啟膠囊。
    stopping: Arc<AtomicBool>,
    replay: Arc<Mutex<CapsuleReplay>>,
}

/// 膠囊 sidecar 意外結束後的重啟節奏：第 n 次等 2^(n-1) 秒（最多 30 秒），
/// 10 分鐘內最多重啟 5 次；超過就放棄（聽寫照常，只是沒有膠囊）。
#[derive(Debug, Default)]
struct RestartPolicy {
    recent: Vec<Instant>,
}

impl RestartPolicy {
    const WINDOW: Duration = Duration::from_secs(600);
    const MAX_IN_WINDOW: usize = 5;

    /// 回傳這次重啟前要等多久；None 表示次數已用完，不再重啟。
    fn next_delay(&mut self, now: Instant) -> Option<Duration> {
        self.recent
            .retain(|at| now.saturating_duration_since(*at) < Self::WINDOW);
        if self.recent.len() >= Self::MAX_IN_WINDOW {
            return None;
        }
        let delay = Duration::from_secs((1u64 << self.recent.len()).min(30));
        self.recent.push(now);
        Some(delay)
    }
}

fn spawn_indicator(path: &std::path::Path) -> Option<Child> {
    Command::new(path)
        .arg(std::process::id().to_string())
        // 提示音由 recording_feedback 依設定播放，膠囊只負責畫面。
        .arg("--quiet")
        // 只有會讀回傳的 ShuoType 才開免持按鈕；Python 原型不帶這個參數。
        .arg("--buttons")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_e| tracing::warn!("mic_indicator spawn failed: [details omitted]"))
        .ok()
}

impl OverlayClient {
    /// spawn overlay；找不到二進位時靜默降級（無 overlay 仍可聽寫）。
    /// sidecar 之後意外結束（當掉）會由監看執行緒依 [`RestartPolicy`] 自動重啟，
    /// 否則失敗回饋卡片與選單列圖示會一直消失到下次啟動 App。
    pub fn start() -> Self {
        let path = find_indicator();
        let child = match &path {
            Some(path) => spawn_indicator(path),
            None => {
                tracing::warn!("mic_indicator not found, skipping floating overlay");
                None
            }
        };
        let client = Self {
            child: Arc::new(Mutex::new(child)),
            stream: Arc::new(Mutex::new(None)),
            buttons: Arc::new(Mutex::new(None)),
            stopping: Arc::new(AtomicBool::new(false)),
            replay: Arc::new(Mutex::new(CapsuleReplay::default())),
        };
        if let Some(path) = path {
            client.supervise(path);
        }
        client
    }

    fn supervise(&self, path: PathBuf) {
        let child = Arc::downgrade(&self.child);
        let stream = Arc::downgrade(&self.stream);
        let buttons = self.buttons.clone();
        let stopping = self.stopping.clone();
        let replay = Arc::downgrade(&self.replay);
        std::thread::spawn(move || {
            let mut policy = RestartPolicy::default();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if stopping.load(Ordering::SeqCst) {
                    return;
                }
                let (Some(child), Some(stream)) = (child.upgrade(), stream.upgrade()) else {
                    return;
                };
                let exited = {
                    let mut slot = child.lock().unwrap_or_else(|e| e.into_inner());
                    match slot.as_mut() {
                        // stop() 已取走：App 正在結束。
                        None => return,
                        Some(process) => matches!(process.try_wait(), Ok(Some(_))),
                    }
                };
                if !exited {
                    continue;
                }
                let Some(delay) = policy.next_delay(Instant::now()) else {
                    tracing::warn!("mic_indicator keeps exiting; giving up restarts");
                    return;
                };
                tracing::warn!(
                    delay_s = delay.as_secs(),
                    "mic_indicator exited; restarting"
                );
                std::thread::sleep(delay);
                let mut slot = child.lock().unwrap_or_else(|e| e.into_inner());
                // 等待期間 App 開始結束（stop 取走 child 或設旗標）就不重啟。
                if stopping.load(Ordering::SeqCst) || slot.is_none() {
                    return;
                }
                *slot = spawn_indicator(&path);
                drop(slot);
                // 舊連線已斷；重連讓選單列按鈕不必等下一次聽寫才有人收。
                for _ in 0..50 {
                    if stopping.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Ok(mut connection) = connect_with(&buttons, &replay) {
                        let mut stream = stream.lock().unwrap_or_else(|e| e.into_inner());
                        // 新膠囊是空白的：照目前狀態重送（錄音中＋免持、處理中、卡片）。
                        // 在 stream 鎖內寫，之後的新指令一定排在重送之後。
                        if let Some(replay) = replay.upgrade() {
                            let lines = replay
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .lines(Instant::now());
                            for line in lines {
                                let _ = connection.write_all(format!("{line}\n").as_bytes());
                            }
                        }
                        Self::replace(&mut stream, Some(connection));
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
    }

    pub fn set_button_handler(&self, handler: impl Fn(OverlayButton) + Send + 'static) {
        *self.buttons.lock().unwrap() = Some(Box::new(handler));
    }

    /// 選單列的動作要沿這條連線回報，不能等第一次聽寫才連上；sidecar 剛啟動時多試幾次。
    pub fn connect_when_ready(&self) -> bool {
        for _ in 0..50 {
            {
                let mut stream = self.stream.lock().unwrap();
                if stream.is_some() {
                    return true;
                }
                if let Ok(connection) = self.connect() {
                    *stream = Some(connection);
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// 送命令；任何錯誤都吞掉（overlay 掛了不影響聽寫）。
    pub fn send(&self, command: &str) {
        let mut stream = self.stream.lock().unwrap();
        // 在 stream 鎖內記錄，與重連時的重送有一致的先後。
        self.replay
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .observe(command, Instant::now());
        let mut connect_failed = false;
        if stream.is_none() {
            let connection = self.connect().ok();
            connect_failed = connection.is_none();
            Self::replace(&mut stream, connection);
        }
        let line = format!("{command}\n");
        if stream
            .as_mut()
            .is_some_and(|connection| connection.write_all(line.as_bytes()).is_ok())
        {
            return;
        }
        // 這次剛連不上（sidecar 不在）就不馬上再連一次；sidecar 重啟後由監看執行緒重連並重送狀態。
        if connect_failed {
            return;
        }
        // sidecar 啟動稍慢或重啟時重連一次；level 更新不值得阻塞重試更多次。
        let reconnected = self.connect().ok();
        Self::replace(&mut stream, reconnected);
        if let Some(connection) = stream.as_mut() {
            if connection.write_all(line.as_bytes()).is_err() {
                Self::replace(&mut stream, None);
            }
        }
    }

    /// `<指令> <文字>`：文字裡的換行換成空白（一行一個指令）。
    fn send_text(&self, verb: &str, text: &str) {
        self.send(&format!("{verb} {}", one_line(text)));
    }

    pub fn hint(&self, text: &str) {
        self.send_text("hint", text);
    }

    /// 貼上後的事後提示（中性底、4 秒）：換手、剪貼簿未還原、整理退回原文。
    pub fn notice(&self, text: &str) {
        self.send_text("notice", text);
    }

    /// 錯誤態；帶文字時顯示 4 秒，無文字維持 2 秒圖示。
    pub fn error(&self, text: Option<&str>) {
        match text {
            Some(text) => self.send_text("error", text),
            None => self.send("error"),
        }
    }

    /// 顯示提示卡片。欄位以 U+001F 分隔，換行與分隔字元都先換成空白。
    pub fn card(&self, card: &Card<'_>) {
        let clean = |text: &str, limit: usize| -> String {
            let line: String = text
                .replace('\u{1F}', " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            line.chars().take(limit).collect()
        };
        let fields = [
            clean(card.icon, 40),
            clean(card.title, 60),
            clean(card.body, 300),
            clean(card.button.unwrap_or(""), 24),
            clean(card.pressed.unwrap_or(""), 20),
            card.lines.clamp(1, 2).to_string(),
        ];
        self.send(&format!(
            "card {} {} {} {}",
            card.id,
            if card.error { "error" } else { "info" },
            card.seconds,
            fields.join("\u{1F}")
        ));
    }

    /// 收起卡片；None 收起任何一則。
    pub fn clear_card(&self, id: Option<u64>) {
        match id {
            Some(id) => self.send(&format!("card-clear {id}")),
            None => self.send("card-clear"),
        }
    }

    /// 翻譯／改寫錄音時膠囊波形左側的標籤。必須在 `recording` 之後送：
    /// Swift 每次新錄音都從沒有標籤開始（`recording <session>` 的參數已被 session 占用）。
    pub fn mode(&self, label: &str) {
        self.send(&mode_command(label));
    }

    pub fn processing_wait(&self) {
        self.send("processing-wait");
    }

    pub fn countdown(&self, text: &str) {
        self.send_text("countdown", text);
    }

    /// 選單列麥克風子選單：勾選項目（裝置名稱或 `auto`）、目前使用的裝置、目前接上的輸入裝置。
    pub fn microphone_status(&self, checked: &str, current: Option<&str>, devices: &[String]) {
        self.send(&microphone_status_command(checked, current, devices));
    }

    pub fn microphone_hint(&self, session: u64, text: &str) {
        self.send_text(&format!("microphone-hint {session}"), text);
    }

    /// 換連線前先 shutdown 舊的：讀取執行緒持有 try_clone 的同一條連線，
    /// 只 drop 寫入端不會真的斷線，而膠囊一次只服務一條連線，會被舊連線卡死。
    fn replace(slot: &mut Option<UnixStream>, next: Option<UnixStream>) {
        if let Some(old) = slot.take() {
            let _ = old.shutdown(std::net::Shutdown::Both);
        }
        *slot = next;
    }

    fn connect(&self) -> std::io::Result<UnixStream> {
        connect_with(&self.buttons, &Arc::downgrade(&self.replay))
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let taken = self.child.lock().ok().and_then(|mut c| c.take());
        if let Some(mut child) = taken {
            self.send("quit");
            Self::replace(&mut self.stream.lock().unwrap(), None);
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if std::time::Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    _ => {
                        let _ = child.kill();
                        break;
                    }
                }
            }
        }
    }
}

fn connect_with(
    buttons: &ButtonHandler,
    replay: &std::sync::Weak<Mutex<CapsuleReplay>>,
) -> std::io::Result<UnixStream> {
    let stream = UnixStream::connect(socket_path())?;
    stream.set_write_timeout(Some(Duration::from_millis(500)))?;
    // 每條連線各一個讀取執行緒；連線斷掉時 read 回 EOF，執行緒自然結束。
    let reader = stream.try_clone()?;
    let buttons = buttons.clone();
    let replay = replay.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            if let Some(button) = OverlayButton::parse(&line) {
                // 使用者按過或逾時收起的卡片，重啟後不再重送。
                if let (OverlayButton::Action(id) | OverlayButton::Dismiss(id), Some(replay)) =
                    (&button, replay.upgrade())
                {
                    replay
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .forget_card(*id);
                }
                if let Some(handler) = buttons.lock().unwrap().as_ref() {
                    handler(button);
                }
            }
        }
    });
    Ok(stream)
}

impl Drop for OverlayClient {
    fn drop(&mut self) {
        OverlayClient::stop(self);
    }
}

#[cfg(test)]
impl OverlayClient {
    fn with_stream(stream: UnixStream) -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            stream: Arc::new(Mutex::new(Some(stream))),
            buttons: Arc::new(Mutex::new(None)),
            stopping: Arc::new(AtomicBool::new(false)),
            replay: Arc::new(Mutex::new(CapsuleReplay::default())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_backs_off_and_gives_up_after_five_in_ten_minutes() {
        let mut policy = RestartPolicy::default();
        let start = Instant::now();
        let delays: Vec<_> = (0..5)
            .map(|i| policy.next_delay(start + Duration::from_secs(i)).unwrap())
            .collect();
        assert_eq!(delays, [1, 2, 4, 8, 16].map(Duration::from_secs).to_vec());
        assert_eq!(policy.next_delay(start + Duration::from_secs(10)), None);
        // 10 分鐘後舊紀錄過期，又從 1 秒開始。
        assert_eq!(
            policy.next_delay(start + Duration::from_secs(605)),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn stop_marks_stopping_so_supervisor_never_restarts() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let client = OverlayClient::with_stream(stream);
        client.stop();
        assert!(client.stopping.load(Ordering::SeqCst));
    }

    #[test]
    fn replay_restores_handsfree_recording_after_sidecar_restart() {
        let now = Instant::now();
        let mut replay = CapsuleReplay::default();
        for line in ["recording 9", "level 0.2", "handsfree", "mode → 英文"] {
            replay.observe(line, now);
        }
        assert_eq!(
            replay.lines(now),
            ["recording 9", "handsfree", "mode → 英文"]
        );
        // 處理中取代錄音狀態；結束後沒有東西要重送。
        replay.observe("processing", now);
        replay.observe("processing-stage Groq 辨識中…", now);
        assert_eq!(
            replay.lines(now),
            ["processing", "processing-stage Groq 辨識中…"]
        );
        replay.observe("success", now);
        assert!(replay.lines(now).is_empty());
    }

    #[test]
    fn replay_restores_live_card_only() {
        let now = Instant::now();
        let mut replay = CapsuleReplay::default();
        replay.observe("processing", now);
        let card = "card 5 error 10 icon\u{1F}t\u{1F}b\u{1F}\u{1F}\u{1F}1";
        replay.observe(card, now);
        assert_eq!(replay.lines(now), [card]);
        // 逾時的卡片不重送。
        assert!(replay.lines(now + Duration::from_secs(11)).is_empty());
        replay.observe(card, now);
        // 使用者按掉或收起後不重送。
        replay.forget_card(5);
        assert!(replay.lines(now).is_empty());
        replay.observe(card, now);
        replay.observe("card-clear 6", now);
        assert_eq!(replay.lines(now), [card]);
        replay.observe("card-clear", now);
        assert!(replay.lines(now).is_empty());
        // 新錄音收起卡片。
        replay.observe(card, now);
        replay.observe("recording 10", now);
        assert_eq!(replay.lines(now), ["recording 10"]);
    }

    #[test]
    fn microphone_menu_events_and_status_round_trip() {
        assert_eq!(
            OverlayButton::parse("button mic DJI Mic 2 接收器\n"),
            Some(OverlayButton::Microphone("DJI Mic 2 接收器".into()))
        );
        assert_eq!(
            OverlayButton::parse("button mic auto"),
            Some(OverlayButton::Microphone("auto".into()))
        );
        assert_eq!(OverlayButton::parse("button mic "), None);
        assert_eq!(OverlayButton::parse("button mic a\u{1F}b"), None);
        assert_eq!(
            OverlayButton::parse("button mic-refresh"),
            Some(OverlayButton::MicrophoneRefresh)
        );
        assert_eq!(OverlayButton::parse("button mic-refresh x"), None);
        assert_eq!(
            microphone_status_command("auto", Some("USB\nMic"), &["A\u{1F}B".into(), "C".into()]),
            "mic-status auto\u{1F}USB Mic\u{1F}A B\u{1F}C"
        );
        assert_eq!(
            microphone_status_command("auto", None, &[]),
            "mic-status auto\u{1F}"
        );
        // 膠囊重啟後選單列的麥克風狀態也要回來。
        let now = Instant::now();
        let mut replay = CapsuleReplay::default();
        replay.observe("mic-status auto\u{1F}USB", now);
        replay.observe("recording 3", now);
        replay.observe("success", now);
        assert_eq!(replay.lines(now), ["mic-status auto\u{1F}USB"]);
    }

    #[test]
    fn rejects_buttons_without_recording_session() {
        assert_eq!(OverlayButton::parse("button cancel"), None);
        assert_eq!(OverlayButton::parse("button done"), None);
    }

    #[test]
    fn parses_only_known_button_events() {
        assert_eq!(
            OverlayButton::parse("button cancel 42\n"),
            Some(OverlayButton::Cancel(42))
        );
        assert_eq!(
            OverlayButton::parse("button done 42"),
            Some(OverlayButton::Done(42))
        );
        assert_eq!(
            OverlayButton::parse("button action 7"),
            Some(OverlayButton::Action(7))
        );
        assert_eq!(
            OverlayButton::parse("button dismiss 7\n"),
            Some(OverlayButton::Dismiss(7))
        );
        assert_eq!(
            OverlayButton::parse("button paste-last\n"),
            Some(OverlayButton::PasteLast)
        );
        assert_eq!(
            OverlayButton::parse("button open-page settings"),
            Some(OverlayButton::OpenPage("settings"))
        );
        assert_eq!(
            OverlayButton::parse("button open-page history"),
            Some(OverlayButton::OpenPage("history"))
        );
        assert_eq!(OverlayButton::parse("button paste-last 1"), None);
        assert_eq!(OverlayButton::parse("button open-page"), None);
        assert_eq!(OverlayButton::parse("button open-page speech"), None);
        assert_eq!(OverlayButton::parse("button open-page settings x"), None);
        assert_eq!(OverlayButton::parse("button"), None);
        assert_eq!(OverlayButton::parse("button cancel nope"), None);
        assert_eq!(OverlayButton::parse("button done 42 extra"), None);
        assert_eq!(OverlayButton::parse("recording"), None);
    }
}

#[cfg(test)]
mod typing_hint_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn existing_connection_needs_no_retry() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let client = OverlayClient::with_stream(stream);
        assert!(client.connect_when_ready());
    }

    #[test]
    fn busy_and_countdown_commands_are_additive_socket_lines() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = OverlayClient::with_stream(stream);
        client.send("processing");
        client.processing_wait();
        client.countdown("01:00");
        client.send("success");
        let expected = b"processing\nprocessing-wait\ncountdown 01:00\nsuccess\n";
        let mut received = vec![0; expected.len()];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(received, expected);
    }
    #[test]
    fn microphone_hint_carries_session_and_cannot_inject_socket_commands() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = OverlayClient::with_stream(stream);
        client.microphone_hint(42, "USB\nrecording\r\nhandsfree");
        let mut bytes = [0; 256];
        let size = peer.read(&mut bytes).unwrap();
        assert_eq!(
            std::str::from_utf8(&bytes[..size]).unwrap(),
            "microphone-hint 42 USB recording  handsfree\n"
        );
    }
    #[test]
    fn notice_and_error_text_are_single_lines() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = OverlayClient::with_stream(stream);
        client.notice("ElevenLabs 額度用完\n已改用 Google Gemini");
        client.error(Some("無法貼上\r\n文字已保留"));
        client.error(None);
        let expected =
            "notice ElevenLabs 額度用完 已改用 Google Gemini\nerror 無法貼上  文字已保留\nerror\n";
        let mut received = vec![0; expected.len()];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(std::str::from_utf8(&received).unwrap(), expected);
    }

    #[test]
    fn mode_and_stage_are_single_additive_lines() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = OverlayClient::with_stream(stream);
        client.send("recording 7");
        client.mode("→ 英文\nsuccess");
        client.send("processing");
        client.send(&processing_stage_command("辨識中…\r\nhide"));
        let expected =
            "recording 7\nmode → 英文 success\nprocessing\nprocessing-stage 辨識中…  hide\n";
        let mut received = vec![0; expected.len()];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(std::str::from_utf8(&received).unwrap(), expected);
    }

    #[test]
    fn hint_is_one_utf8_socket_line_and_cannot_inject_commands() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let client = OverlayClient::with_stream(stream);
        client.hint("按下 fn\nrecording\r\nhandsfree 以隨時口述");
        let mut bytes = [0u8; 256];
        let size = peer.read(&mut bytes).unwrap();
        assert_eq!(
            std::str::from_utf8(&bytes[..size]).unwrap(),
            "hint 按下 fn recording  handsfree 以隨時口述\n"
        );
    }
}
