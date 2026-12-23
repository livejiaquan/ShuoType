//! 預先連線：在音訊或文字送出之前，先把這次聽寫會用到的 HTTPS 連線建好（DNS＋TCP＋TLS），
//! 真正的請求從連線池直接沿用，省掉握手。
//!
//! 只送不帶金鑰、不帶內容的 `HEAD /`，對象只有這次聽寫本來就會送資料過去的服務
//! （呼叫端照同意與設定篩選）。失敗一律忽略：沒連成，之後的請求照原本的方式自己連線。
//!
//! 何時連，看伺服器把閒置連線留多久（2026-12-23 實測）：
//! - ElevenLabs、Groq、Gemini 閒置 55 秒仍可沿用：開始錄音就連，錄音期間定時補一次。
//! - Deepgram 約 5 秒就關：保溫沒有用，改在放開熱鍵時連，與收尾音、編碼同時進行。
//! - 沒量過的服務（OpenAI、Mistral、自訂的整理端點）一律在放開時連。

use super::provider::ProviderId;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 錄音期間多久補一次。要遠短於伺服器關閉閒置連線的時間，也要短於連線池的保留時間。
const REFRESH: Duration = Duration::from_secs(20);
/// 單次預先連線最多等多久；逾時就放棄，不影響聽寫。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// 保溫最長持續時間（錄音上限 9 分鐘）；錄音結束的通知萬一漏掉，也不會一直連下去。
const MAX_KEEP_WARM: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// 開始錄音就連，錄音期間保溫。
    Recording,
    /// 放開熱鍵時連一次。
    Release,
}

pub struct Target {
    /// 之後真正送出請求的同一個 client（連線池跟著 client）。
    pub client: reqwest::Client,
    /// `https://主機/`。
    pub origin: String,
    pub when: When,
}

/// 這家語音辨識服務適合什麼時候連。
pub fn stt_timing(id: ProviderId) -> When {
    match id {
        ProviderId::ElevenLabs | ProviderId::Groq | ProviderId::Gemini => When::Recording,
        _ => When::Release,
    }
}

/// 語音辨識服務的預先連線對象；本機回 None。
pub fn stt_target(id: ProviderId) -> Option<Target> {
    Some(Target {
        client: super::http::pooled()?,
        origin: format!("https://{}/", id.info().host?),
        when: stt_timing(id),
    })
}

/// 每開始一段錄音加一；保溫迴圈發現代號變了就停。
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// 開始錄音：回傳這段錄音的代號。不做 I/O，可在熱鍵執行緒上呼叫。
pub fn begin() -> u64 {
    GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

/// 錄音結束（放開、取消或失敗）：停止保溫。
pub fn end() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// 錄音期間保溫：立刻連一次，之後定時補，直到這段錄音結束。
pub fn keep_warm(token: u64, targets: Vec<Target>) {
    keep_warm_while(targets, REFRESH, move || {
        GENERATION.load(Ordering::SeqCst) == token
    });
}

fn keep_warm_while(
    targets: Vec<Target>,
    refresh: Duration,
    recording: impl Fn() -> bool + Send + 'static,
) {
    if targets.is_empty() {
        return;
    }
    let Ok(runtime) = super::http::runtime() else {
        return;
    };
    runtime.spawn(async move {
        let deadline = tokio::time::Instant::now() + MAX_KEEP_WARM;
        while recording() && tokio::time::Instant::now() < deadline {
            probe_all(&targets).await;
            tokio::time::sleep(refresh).await;
        }
    });
}

/// 放開熱鍵時連一次（不等結果）。
pub fn connect_once(targets: Vec<Target>) {
    if targets.is_empty() {
        return;
    }
    let Ok(runtime) = super::http::runtime() else {
        return;
    };
    runtime.spawn(async move { probe_all(&targets).await });
}

async fn probe_all(targets: &[Target]) {
    let probes: Vec<_> = targets
        .iter()
        .map(|t| tokio::spawn(probe(t.client.clone(), t.origin.clone())))
        .collect();
    for probe in probes {
        let _ = probe.await;
    }
}

/// 送一個 `HEAD /`。回應沒有本文，標頭一到連線就回到池裡，下一個請求直接沿用。
pub async fn probe(client: reqwest::Client, origin: String) {
    let _ = client.head(&origin).timeout(PROBE_TIMEOUT).send().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::{Arc, Mutex};

    struct Server {
        origin: String,
        connections: Arc<AtomicUsize>,
        requests: Arc<Mutex<Vec<String>>>,
    }

    /// 假伺服器：同一條連線上可以連續回應多個沒有本文的請求，記下連線數與每個請求的第一行。
    fn server() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (count, log) = (connections.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                count.fetch_add(1, Ordering::SeqCst);
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut pending = Vec::new();
                    let mut buf = [0u8; 2048];
                    loop {
                        while let Some(end) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&pending[..end]).into_owned();
                            log.lock()
                                .unwrap()
                                .push(head.lines().next().unwrap_or("").to_string());
                            pending.drain(..end + 4);
                            let reply = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
                            if stream.write_all(reply).is_err() {
                                return;
                            }
                        }
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => pending.extend_from_slice(&buf[..n]),
                        }
                    }
                });
            }
        });
        Server {
            origin,
            connections,
            requests,
        }
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .pool_idle_timeout(crate::stt::http::POOL_IDLE)
            .no_proxy()
            .build()
            .unwrap()
    }

    fn target(server: &Server) -> Target {
        Target {
            client: client(),
            origin: server.origin.clone(),
            when: When::Recording,
        }
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(5), "等不到：{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_next_request_reuses_the_probed_connection() {
        let server = server();
        let client = client();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            probe(client.clone(), server.origin.clone()).await;
            client
                .get(format!("{}v1/listen", server.origin))
                .send()
                .await
                .unwrap();
        });
        assert_eq!(
            server.connections.load(Ordering::SeqCst),
            1,
            "請求應沿用預先連線，不另開連線"
        );
        assert_eq!(
            *server.requests.lock().unwrap(),
            ["HEAD / HTTP/1.1", "GET /v1/listen HTTP/1.1"]
        );
    }

    #[test]
    fn keep_warm_refreshes_on_one_connection_and_stops_with_the_recording() {
        let server = server();
        let recording = Arc::new(AtomicBool::new(true));
        let flag = recording.clone();
        keep_warm_while(
            vec![target(&server)],
            Duration::from_millis(20),
            move || flag.load(Ordering::SeqCst),
        );
        wait_until("補了至少三次", || {
            server.requests.lock().unwrap().len() >= 3
        });
        recording.store(false, Ordering::SeqCst);
        // 停止後最多還有一次已在進行的；之後不再增加。
        std::thread::sleep(Duration::from_millis(150));
        let after_stop = server.requests.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(server.requests.lock().unwrap().len(), after_stop);
        assert_eq!(
            server.connections.load(Ordering::SeqCst),
            1,
            "補連線沿用同一條"
        );
    }

    #[test]
    fn connect_once_probes_each_target_once() {
        let (a, b) = (server(), server());
        connect_once(vec![target(&a), target(&b)]);
        wait_until("兩個對象都連過", || {
            a.requests.lock().unwrap().len() == 1 && b.requests.lock().unwrap().len() == 1
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*a.requests.lock().unwrap(), ["HEAD / HTTP/1.1"]);
        assert_eq!(*b.requests.lock().unwrap(), ["HEAD / HTTP/1.1"]);
    }

    #[test]
    fn unreachable_target_and_empty_list_are_ignored() {
        // 綁了又放掉的埠：沒有人在聽。
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/", listener.local_addr().unwrap())
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(probe(client(), closed));
        connect_once(Vec::new());
        keep_warm(begin(), Vec::new());
    }

    #[test]
    fn ending_the_recording_invalidates_its_token() {
        // 其他測試也會動到這個全域代號，所以只驗「結束後一定不同」「新錄音拿到新代號」。
        let token = begin();
        end();
        assert_ne!(GENERATION.load(Ordering::SeqCst), token);
        assert!(begin() > token);
    }

    #[test]
    fn only_services_measured_to_keep_idle_connections_are_warmed_while_recording() {
        for id in [ProviderId::ElevenLabs, ProviderId::Groq, ProviderId::Gemini] {
            assert_eq!(stt_timing(id), When::Recording, "{id:?}");
        }
        // Deepgram 約 5 秒就關閉閒置連線；OpenAI、Mistral 沒量過。
        for id in [
            ProviderId::Deepgram,
            ProviderId::OpenAI,
            ProviderId::Mistral,
        ] {
            assert_eq!(stt_timing(id), When::Release, "{id:?}");
        }
    }

    #[test]
    fn every_cloud_service_has_a_target_on_its_own_host_and_local_has_none() {
        assert!(stt_target(ProviderId::Local).is_none());
        for id in ProviderId::ALL {
            let Some(host) = id.info().host else { continue };
            let target = stt_target(id).unwrap();
            assert_eq!(target.origin, format!("https://{host}/"));
            assert_eq!(target.when, stt_timing(id));
        }
        assert_eq!(
            stt_target(ProviderId::Deepgram).unwrap().origin,
            format!(
                "{}/",
                crate::stt::deepgram::BASE_URL.trim_end_matches("/v1")
            )
        );
    }
}
