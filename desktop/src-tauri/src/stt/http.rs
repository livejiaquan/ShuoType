//! 雲端辨識服務共用的 HTTP 送出：可取消、計時、讀取上限。
//! 只負責傳輸，不解析內文、不分類狀態碼——那是各服務模組的事。

use super::failure::{FailureKind, SttFailure};
use anyhow::Result;
use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::{Duration, Instant},
};

/// 成功回應本文上限。
const MAX_OK_BODY: usize = 2_000_000;
/// 錯誤回應本文只讀到這裡，足夠分類即可。
const MAX_ERR_BODY: usize = 65_536;

pub struct HttpReply {
    pub status: u16,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
}

/// 閒置連線在池裡留多久：兩次聽寫間隔不長時可沿用，省掉 DNS＋TCP＋TLS 握手。
pub const POOL_IDLE: Duration = Duration::from_secs(60);

/// 帶這次請求整體逾時的共用 client。整體逾時（從開始連線到讀完本文）掛在每個請求上，
/// 語意與原本每次新建、在 client 上設 `timeout` 相同；連線池則跨請求共用。
#[derive(Clone)]
pub struct Client {
    inner: reqwest::Client,
    timeout: Duration,
}

impl Client {
    /// 測試用：自訂底層 client（例如極短的連線逾時）。
    #[cfg(test)]
    pub fn custom(inner: reqwest::Client, timeout: Duration) -> Self {
        Self { inner, timeout }
    }

    pub fn post<U: reqwest::IntoUrl>(&self, url: U) -> reqwest::RequestBuilder {
        self.inner.post(url).timeout(self.timeout)
    }

    pub fn get<U: reqwest::IntoUrl>(&self, url: U) -> reqwest::RequestBuilder {
        self.inner.get(url).timeout(self.timeout)
    }
}

/// 取得（必要時建立）常駐的共用值。建立失敗回 None、下次再試，與原本每次新建失敗的結果相同；
/// 兩條執行緒同時初始化時多建的那份直接丟棄。
pub(crate) fn shared<T, E>(
    cell: &'static OnceLock<T>,
    build: impl FnOnce() -> Result<T, E>,
) -> Result<&'static T, E> {
    if let Some(value) = cell.get() {
        return Ok(value);
    }
    let value = build()?;
    Ok(cell.get_or_init(|| value))
}

/// 雲端辨識共用的底層 client：連線 10 秒逾時、不跟轉址、不自動重試。
fn stt_client() -> Result<&'static reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    Ok(shared(&CLIENT, || {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .pool_idle_timeout(POOL_IDLE)
            .build()
    })?)
}

/// 雲端辨識共用的底層 client 本身（預先連線用：連線要建在之後送請求的同一個池裡）。
pub(crate) fn pooled() -> Option<reqwest::Client> {
    stt_client().ok().cloned()
}

pub fn client(timeout: Duration) -> Result<Client> {
    Ok(Client {
        inner: stt_client()?.clone(),
        timeout,
    })
}

/// 常駐的網路 runtime。連線池裡的連線由建立它的 runtime 驅動，runtime 不能丟，
/// 所以整個 App 共用這一個、永不關閉（卡住的 DNS 查詢也就不會拖住收尾）。
pub(crate) fn runtime() -> std::io::Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    shared(&RUNTIME, || {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("shuotype-net")
            .enable_all()
            .build()
    })
}

/// 在常駐 runtime 上同步跑完 `f`（呼叫端不可在 async 環境內，與原本自建 runtime 相同）。
pub fn block_on<F: Future>(f: F) -> std::io::Result<F::Output> {
    Ok(runtime()?.block_on(f))
}

pub fn failure(kind: FailureKind, message: &str, sent: bool) -> SttFailure {
    SttFailure {
        kind,
        http_status: None,
        code: None,
        retry_after: None,
        account_wide: false,
        user_message: message.into(),
        sent,
        reset_known: false,
    }
}

/// 金鑰必須能放進 HTTP 標頭（可見 ASCII）；否則送出前就擋下，音訊未送出。
pub fn key_usable(key: &str, service: &str) -> Result<(), SttFailure> {
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_graphic()) {
        return Ok(());
    }
    Err(failure(
        FailureKind::Auth,
        &format!("{service} 金鑰格式不正確，請重新貼上。"),
        false,
    ))
}

/// 金鑰標頭：標成 sensitive，不會出現在 HTTP 函式庫的除錯輸出。放不進標頭的值回 None，
/// 錯誤種類與文案由呼叫端決定。
pub fn sensitive_header(value: &str) -> Option<reqwest::header::HeaderValue> {
    let mut header = reqwest::header::HeaderValue::from_str(value).ok()?;
    header.set_sensitive(true);
    Some(header)
}

pub fn cancelled(sent: bool) -> SttFailure {
    failure(FailureKind::Cancelled, "已取消", sent)
}

/// 送出請求（尚未收到回應）時的錯誤分類。連線階段逾時（尚未連上）音訊沒有送達，
/// 歸為 Unreachable 讓執行器直接改用本機；其他連線失敗是未送出的暫時故障；
/// 連上後的整體逾時才是 Timeout；其他非 connect 錯誤保守記為可能已送出。
pub fn send_error_failure(service: &str, is_timeout: bool, is_connect: bool) -> SttFailure {
    match (is_timeout, is_connect) {
        (true, true) => failure(
            FailureKind::Unreachable,
            &format!("無法連上 {service}，請檢查網路後再試。"),
            false,
        ),
        (true, false) => failure(
            FailureKind::Timeout,
            &format!("{service} 回應逾時，請檢查網路後再試。"),
            true,
        ),
        _ => failure(
            FailureKind::Transient,
            &format!("無法連上 {service}，請檢查網路後再試。"),
            !is_connect,
        ),
    }
}

/// 整台電腦連不上網路的跡象：網址查詢失敗（DNS）或系統回報網路／主機無法到達。
/// 這類錯誤換別家服務也一樣，執行器會直接改用本機，不再逐家嘗試。
pub(crate) fn network_down(e: &reqwest::Error) -> bool {
    use std::error::Error as _;
    if !e.is_connect() {
        return false;
    }
    let mut source = e.source();
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NetworkDown
            ) {
                return true;
            }
        }
        if is_dns_error_text(&err.to_string()) {
            return true;
        }
        source = err.source();
    }
    false
}

/// hyper-util 的 DNS 失敗訊息（`dns error: failed to lookup address information`）。
fn is_dns_error_text(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("dns error") || m.contains("failed to lookup address")
}

/// `Retry-After` 標頭：秒數或 HTTP 日期（RFC 9110 §10.2.3）。日期已過回 0（現在就能再試）；
/// 看不懂回 None。
pub fn parse_retry_after(value: &str, now: chrono::DateTime<chrono::Utc>) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = chrono::DateTime::parse_from_rfc2822(value).ok()?;
    Some(
        (at.with_timezone(&chrono::Utc) - now)
            .to_std()
            .unwrap_or(Duration::ZERO),
    )
}

/// 讀回應的 `Retry-After`（各服務共用）。
pub fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_retry_after(v, chrono::Utc::now()))
}

async fn send_timed(
    request: reqwest::RequestBuilder,
    service: &str,
    request_started: &mut Option<Instant>,
) -> Result<HttpReply, SttFailure> {
    // 呼叫端已完成金鑰與音訊編碼，送出前才計時。
    *request_started = Some(Instant::now());
    let mut response = request.send().await.map_err(|e| {
        if network_down(&e) {
            // 查不到網址、沒有網路：別家也一樣連不上，直接改用本機。
            return failure(
                FailureKind::Unreachable,
                &format!("無法連上 {service}，請檢查網路後再試。"),
                false,
            );
        }
        send_error_failure(service, e.is_timeout(), e.is_connect())
    })?;
    let status = response.status();
    let retry_after = retry_after(response.headers());
    let mut body = Vec::new();
    let limit = if status.is_success() {
        MAX_OK_BODY
    } else {
        MAX_ERR_BODY
    };
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > limit {
                    if status.is_success() {
                        return Err(failure(
                            FailureKind::Transient,
                            &format!("{service} 回應超過大小限制"),
                            true,
                        ));
                    }
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            // 錯誤本文讀不完仍可依狀態碼分類
            Err(_) if !status.is_success() => break,
            Err(e) => {
                return Err(if e.is_timeout() {
                    failure(
                        FailureKind::Timeout,
                        &format!("{service} 回應逾時，請檢查網路後再試。"),
                        true,
                    )
                } else {
                    failure(FailureKind::Transient, &format!("{service} 回應中斷"), true)
                })
            }
        }
    }
    Ok(HttpReply {
        status: status.as_u16(),
        retry_after,
        body,
    })
}

/// 等 `future` 完成，期間每 25 毫秒看一次取消與 App 關閉；被取消回 None（future 直接丟棄）。
pub async fn until_cancelled<F: Future>(future: F, cancel: &AtomicBool) -> Option<F::Output> {
    tokio::pin!(future);
    loop {
        if cancel.load(Ordering::SeqCst) || crate::SHUTTING_DOWN.load(Ordering::SeqCst) {
            return None;
        }
        tokio::select! { biased;
            _ = tokio::time::sleep(Duration::from_millis(25)) => {},
            output = &mut future => return Some(output),
        }
    }
}

/// 送出並可隨時取消（含應用程式關閉）。
pub async fn send_cancellable(
    request: reqwest::RequestBuilder,
    service: &str,
    cancel: &AtomicBool,
    request_started: &mut Option<Instant>,
) -> Result<HttpReply, SttFailure> {
    if cancel.load(Ordering::SeqCst) {
        return Err(cancelled(false));
    }
    until_cancelled(send_timed(request, service, request_started), cancel)
        .await
        // 請求可能已在傳輸中，資料收據保守記為已送出
        .unwrap_or_else(|| Err(cancelled(true)))
}

/// 在常駐 runtime 上同步執行一次辨識請求。
pub fn run_blocking<F: Future<Output = Result<String, SttFailure>>>(
    f: impl FnOnce() -> F,
) -> Result<String, SttFailure> {
    let runtime =
        runtime().map_err(|_| failure(FailureKind::Transient, "無法啟動辨識工作", false))?;
    runtime.block_on(f())
}

#[cfg(test)]
mod tests {
    #[test]
    fn key_header_is_sensitive_and_rejects_values_headers_cannot_carry() {
        let header = super::sensitive_header("Token abc").unwrap();
        assert!(header.is_sensitive());
        assert_eq!(header.to_str().unwrap(), "Token abc");
        assert!(super::sensitive_header("abc\ndef").is_none());
    }

    #[test]
    fn dns_failure_text_is_recognised() {
        assert!(is_dns_error_text(
            "dns error: failed to lookup address information: nodename nor servname provided, or not known"
        ));
        assert!(!is_dns_error_text("connection refused"));
    }

    #[test]
    fn unresolvable_host_is_unreachable_so_failover_goes_local() {
        // `.invalid` 保證查不到（RFC 2606），不會真的連到任何主機。
        let result = run_blocking(|| async {
            let client = client(Duration::from_secs(5)).unwrap();
            let request = client
                .post("https://shuotype-test.invalid/listen")
                .body("x");
            send_cancellable(request, "測試服務", &AtomicBool::new(false), &mut None)
                .await
                .map(|_| String::new())
        });
        let f = result.unwrap_err();
        assert_eq!(f.kind, FailureKind::Unreachable, "{}", f.user_message);
        assert!(!f.sent);
    }

    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// 本地假伺服器：讀完請求標頭後原樣寫回 `head`＋`body`，再關閉連線。
    fn mock(head: &'static str, body: Vec<u8>) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        });
        (url, handle)
    }

    fn run(url: &str, cancel: &AtomicBool) -> Result<HttpReply, SttFailure> {
        let c = client(Duration::from_secs(5)).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(send_cancellable(c.get(url), "Groq", cancel, &mut None))
    }

    #[test]
    fn send_error_maps_connect_timeout_to_unreachable_not_sent() {
        let f = send_error_failure("Groq", true, true);
        assert_eq!(f.kind, FailureKind::Unreachable);
        assert!(!f.sent);
        assert!(f.user_message.contains("Groq"));
    }

    #[test]
    fn send_error_maps_read_timeout_to_timeout_sent() {
        let f = send_error_failure("Groq", true, false);
        assert_eq!(f.kind, FailureKind::Timeout);
        assert!(f.sent);
    }

    #[test]
    fn reply_carries_status_retry_after_and_body() {
        let body = br#"{"x":1}"#.to_vec();
        let (url, h) = mock(
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3600\r\nContent-Length: 7\r\nConnection: close\r\n\r\n",
            body.clone(),
        );
        let r = run(&url, &AtomicBool::new(false)).unwrap();
        h.join().unwrap();
        assert_eq!(r.status, 429);
        assert_eq!(r.retry_after, Some(Duration::from_secs(3600)));
        assert_eq!(r.body, body);
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_date() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-06T08:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(
            parse_retry_after(" 120 ", now),
            Some(Duration::from_secs(120))
        );
        // RFC 9110 也允許 HTTP 日期。
        assert_eq!(
            parse_retry_after("Sun, 06 Dec 2026 08:10:00 GMT", now),
            Some(Duration::from_secs(600))
        );
        // 已經過去的時間：現在就可以再試。
        assert_eq!(
            parse_retry_after("Sun, 06 Dec 2026 07:00:00 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(parse_retry_after("soon", now), None);
        assert_eq!(parse_retry_after("-5", now), None);
    }

    #[test]
    fn http_date_retry_after_is_read_over_the_wire() {
        let at = (chrono::Utc::now() + chrono::Duration::seconds(3600))
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();
        let head: &'static str = Box::leak(
            format!("HTTP/1.1 429 Too Many Requests\r\nRetry-After: {at}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n")
                .into_boxed_str(),
        );
        let (url, h) = mock(head, b"{}".to_vec());
        let r = run(&url, &AtomicBool::new(false)).unwrap();
        h.join().unwrap();
        let wait = r.retry_after.unwrap();
        assert!(
            wait > Duration::from_secs(3500) && wait <= Duration::from_secs(3600),
            "{wait:?}"
        );
    }

    #[test]
    fn oversized_success_body_is_transient() {
        let (url, h) = mock(
            "HTTP/1.1 200 OK\r\nContent-Length: 2000001\r\nConnection: close\r\n\r\n",
            vec![b'a'; 2_000_001],
        );
        let f = run(&url, &AtomicBool::new(false)).err().unwrap();
        let _ = h.join();
        assert_eq!(f.kind, FailureKind::Transient);
        assert!(f.sent);
    }

    #[test]
    fn preset_cancel_returns_cancelled_not_sent() {
        let f = run("http://127.0.0.1:9/", &AtomicBool::new(true))
            .err()
            .unwrap();
        assert_eq!(f.kind, FailureKind::Cancelled);
        assert!(!f.sent);
    }

    #[test]
    fn client_and_runtime_are_shared_across_requests() {
        assert!(std::ptr::eq(stt_client().unwrap(), stt_client().unwrap()));
        assert!(std::ptr::eq(runtime().unwrap(), runtime().unwrap()));
        let a = client(Duration::from_secs(1)).unwrap();
        let b = client(Duration::from_secs(9)).unwrap();
        // 每個請求的逾時各自保留，底層連線池是同一個。
        assert_eq!(a.timeout, Duration::from_secs(1));
        assert_eq!(b.timeout, Duration::from_secs(9));
    }

    #[test]
    fn per_request_timeout_still_fires_on_shared_client() {
        // 接受連線但永遠不回應：整體逾時要在連上之後觸發，記為已送出的 Timeout。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(800));
            drop(s);
        });
        let started = Instant::now();
        let result = run_blocking(|| async {
            let request = client(Duration::from_millis(200)).unwrap().get(&url);
            send_cancellable(request, "測試服務", &AtomicBool::new(false), &mut None)
                .await
                .map(|_| String::new())
        });
        let f = result.unwrap_err();
        assert_eq!(f.kind, FailureKind::Timeout, "{}", f.user_message);
        assert!(f.sent);
        assert!(started.elapsed() < Duration::from_millis(700));
        handle.join().unwrap();
    }

    #[test]
    fn run_blocking_returns_future_result() {
        let r = run_blocking(|| async { Ok::<_, SttFailure>("ok".to_string()) });
        assert_eq!(r.unwrap(), "ok");
    }

    #[test]
    fn run_blocking_does_not_wait_for_stuck_blocking_work() {
        // 卡住的 DNS 查詢（getaddrinfo 走 spawn_blocking）：請求已因逾時或取消回傳，
        // 收尾不可等那條執行緒自己放棄。
        let start = std::time::Instant::now();
        let r = run_blocking(|| async {
            drop(tokio::task::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_secs(3))
            }));
            Ok::<_, SttFailure>("ok".to_string())
        });
        assert_eq!(r.unwrap(), "ok");
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }
}
