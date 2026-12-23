//! Private, bounded diagnostics. Call sites must log metadata, never user content.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::writer::{MakeWriter, MakeWriterExt};

const LIMIT: usize = 1024 * 1024;
#[derive(Clone)]
pub(crate) struct DiagnosticLog(Arc<Mutex<PathBuf>>);
impl DiagnosticLog {
    pub(crate) fn at(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        if fs::symlink_metadata(&root)?.file_type().is_symlink() {
            return Err(io::Error::other("diagnostic directory is a symlink"));
        }
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        let backup = root.join("shuotype.log.1");
        match OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&backup)
        {
            Ok(file) => {
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
                if file.metadata()?.len() > LIMIT as u64 {
                    file.set_len(LIMIT as u64)?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let log = Self(Arc::new(Mutex::new(root)));
        log.write_event(b"")?;
        Ok(log)
    }
    fn write_event(&self, bytes: &[u8]) -> io::Result<()> {
        let root = self
            .0
            .lock()
            .map_err(|_| io::Error::other("diagnostic lock poisoned"))?;
        let path = root.join("shuotype.log");
        let backup = root.join("shuotype.log.1");
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        if file.metadata()?.len().saturating_add(bytes.len() as u64) > LIMIT as u64 {
            drop(file);
            fs::rename(&path, &backup)?;
            // Bound a pre-existing oversized log too.
            let backup_file = OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&backup)?;
            backup_file.set_permissions(fs::Permissions::from_mode(0o600))?;
            if backup_file.metadata()?.len() > LIMIT as u64 {
                backup_file.set_len(LIMIT as u64)?;
            }
            file = OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)?;
        }
        file.write_all(&bytes[..bytes.len().min(LIMIT)])
    }
}
pub(crate) struct EventWriter {
    log: DiagnosticLog,
    bytes: Vec<u8>,
}
impl Write for EventWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let remaining = LIMIT.saturating_sub(self.bytes.len());
        self.bytes
            .extend_from_slice(&bytes[..bytes.len().min(remaining)]);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Drop for EventWriter {
    fn drop(&mut self) {
        if self.log.write_event(&self.bytes).is_err() {
            eprintln!("ShuoType diagnostic file write failed");
        }
    }
}
impl<'a> MakeWriter<'a> for DiagnosticLog {
    type Writer = EventWriter;
    fn make_writer(&'a self) -> Self::Writer {
        EventWriter {
            log: self.clone(),
            bytes: Vec::new(),
        }
    }
}
pub fn init() {
    let log = dirs::home_dir()
        .ok_or_else(|| io::Error::other("no home directory"))
        .and_then(|home| DiagnosticLog::at(home.join("Library/Logs/ShuoType")));
    match log {
        Ok(log) => tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(std::io::stderr.and(log))
            .init(),
        Err(_) => {
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_max_level(tracing::Level::INFO)
                .with_writer(std::io::stderr)
                .init();
            tracing::warn!("diagnostic file unavailable; stderr only");
        }
    }
}

/// 測試用：把 `action` 在本執行緒產生的 log 寫進 `log`。
///
/// 不能在平行測試裡用 `tracing::subscriber::with_default`：只有一個 dispatcher 時 tracing-core
/// 走「只有一個」的快速路徑，別的測試執行緒（沒有 subscriber）先碰到同一個 `warn!` 呼叫點，
/// 就會把該呼叫點全域快取成 Interest::never，這裡的 log 全部被丟掉（polish 測試偶發失敗的原因）。
/// 改成整個測試行程只裝一個全域 subscriber，依執行緒把輸出導到各測試自己的 log，其他執行緒丟棄。
#[cfg(test)]
pub(crate) fn capture_for_test<T>(log: DiagnosticLog, action: impl FnOnce() -> T) -> T {
    use std::cell::RefCell;
    use tracing_subscriber::fmt::writer::OptionalWriter;
    thread_local! {
        static CURRENT: RefCell<Option<DiagnosticLog>> = const { RefCell::new(None) };
    }
    struct ThreadRouted;
    impl<'a> MakeWriter<'a> for ThreadRouted {
        type Writer = OptionalWriter<EventWriter>;
        fn make_writer(&'a self) -> Self::Writer {
            CURRENT.with(|current| match &*current.borrow() {
                Some(log) => OptionalWriter::some(log.make_writer()),
                None => OptionalWriter::none(),
            })
        }
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT.with(|current| current.borrow_mut().take());
        }
    }
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_max_level(tracing::Level::INFO)
                .with_writer(ThreadRouted)
                .finish(),
        )
        .expect("測試行程只能有這一個全域 subscriber");
    });
    CURRENT.with(|current| *current.borrow_mut() = Some(log));
    let _reset = Reset;
    action()
}

/// 回報問題用的 log 摘要：舊檔接新檔、連續重複（忽略時間戳）合併、家目錄遮成 ~，只留最後 `max_lines` 行。
pub(crate) fn report_tail(
    root: &std::path::Path,
    home: Option<&std::path::Path>,
    max_lines: usize,
) -> String {
    let mut text = String::new();
    for name in ["shuotype.log.1", "shuotype.log"] {
        if let Ok(part) = fs::read_to_string(root.join(name)) {
            text.push_str(&part);
        }
    }
    let home = home
        .map(|home| home.to_string_lossy().into_owned())
        .filter(|home| home.len() > 1);
    let mut lines: Vec<(String, usize)> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let line = match &home {
            Some(home) => line.replace(home.as_str(), "~"),
            None => line.to_string(),
        };
        let body = line
            .split_once(' ')
            .map_or(line.as_str(), |(_, rest)| rest.trim_start())
            .to_string();
        match lines.last_mut() {
            Some((last, count))
                if last
                    .split_once(' ')
                    .map_or(last.as_str(), |(_, rest)| rest.trim_start())
                    == body =>
            {
                *count += 1
            }
            _ => lines.push((line, 1)),
        }
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..]
        .iter()
        .map(|(line, count)| {
            if *count > 1 {
                format!("{line}（×{count}）")
            } else {
                line.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn batch_a_log_rotates_once_and_keeps_private_permissions() {
        let root = crate::test_support::TempDir::new("shuotype-log");
        let log = DiagnosticLog::at(root.to_path_buf()).unwrap();
        log.write_event(&vec![b'a'; LIMIT - 1]).unwrap();
        log.write_event(b"new event\n").unwrap();
        assert_eq!(
            std::fs::metadata(root.join("shuotype.log.1"))
                .unwrap()
                .len(),
            (LIMIT - 1) as u64
        );
        assert_eq!(
            std::fs::read(root.join("shuotype.log")).unwrap(),
            b"new event\n"
        );
        log.write_event(&vec![b'b'; LIMIT]).unwrap();
        assert_eq!(
            std::fs::read(root.join("shuotype.log.1")).unwrap(),
            b"new event\n"
        );
        assert_eq!(
            std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for name in ["shuotype.log", "shuotype.log.1"] {
            assert_eq!(
                std::fs::metadata(root.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn batch_a_logger_filters_debug_and_keeps_stderr_writer() {
        use tracing_subscriber::fmt::writer::MakeWriterExt;
        let root = crate::test_support::TempDir::new("shuotype-log");
        let log = DiagnosticLog::at(root.to_path_buf()).unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(log.clone().and(std::io::sink))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!("debug excluded");
            tracing::info!("safe diagnostic");
        });
        let bytes = std::fs::read_to_string(root.join("shuotype.log")).unwrap();
        assert!(bytes.contains("safe diagnostic"));
        assert!(!bytes.contains("debug excluded"));
        let mut writer = log.make_writer();
        writer.write_all(b"partial event").unwrap();
        drop(writer);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn report_tail_collapses_repeats_redacts_home_and_keeps_last_lines() {
        let root = crate::test_support::TempDir::new("shuotype-report");
        std::fs::write(root.join("shuotype.log.1"), "t0  INFO old\n").unwrap();
        std::fs::write(
            root.join("shuotype.log"),
            "t1  INFO hint (cooldown)\nt2  INFO hint (cooldown)\nt3  INFO hint (cooldown)\nt4  WARN path /Users/someone/x\n",
        )
        .unwrap();
        let home = std::path::Path::new("/Users/someone");
        assert_eq!(
            report_tail(&root, Some(home), 10),
            "t0  INFO old\nt1  INFO hint (cooldown)（×3）\nt4  WARN path ~/x"
        );
        assert_eq!(report_tail(&root, Some(home), 1), "t4  WARN path ~/x");
        assert_eq!(report_tail(&root.join("missing"), None, 5), "");
        std::fs::remove_dir_all(root).unwrap();
    }
}
