//! 開發工具：量預先連線省下多少時間。對辨識服務的主機送一個不帶金鑰、沒有內容的請求，
//! 比較「直接送」與「先預先連線再送」的耗時；用的是 App 同一個 HTTP client 與同一段預先連線程式。
//! 每次執行都是新的行程（連線池是空的），所以 cold 一定含握手。計時前先對另一家主機送一次請求，
//! 把行程第一次連線才有的一次性成本（載入根憑證等）排除，量到的差距才是每次聽寫都會省下的握手。
//! 用法：cargo run --example perf_warm -- <cold|warm> <elevenlabs|groq|deepgram|gemini|openai|mistral>

use shuotype_lib::stt::{provider::ProviderId, warm};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = "用法：perf_warm <cold|warm> <服務代號>";
    let mode = args.next().expect(usage);
    let id = args
        .next()
        .and_then(|id| ProviderId::parse(&id))
        .expect(usage);
    let target = warm::stt_target(id).ok_or_else(|| anyhow::anyhow!("這個服務沒有雲端主機"))?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // 暖身用的另一家主機：只為了初始化 TLS，不計時。
    let other = if id == ProviderId::Groq {
        ProviderId::ElevenLabs
    } else {
        ProviderId::Groq
    };
    let other = warm::stt_target(other).expect("雲端服務");
    runtime.block_on(async {
        warm::probe(other.client, other.origin).await;
        if mode == "warm" {
            warm::probe(target.client.clone(), target.origin.clone()).await;
        }
        let started = Instant::now();
        let status = target
            .client
            .post(&target.origin)
            .body("")
            .send()
            .await?
            .status();
        println!(
            "{mode},{},{:.1},{}",
            id.as_str(),
            started.elapsed().as_secs_f64() * 1000.0,
            status.as_u16()
        );
        Ok(())
    })
}
