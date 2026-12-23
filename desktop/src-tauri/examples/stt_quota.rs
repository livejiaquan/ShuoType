//! 開發工具：查 ElevenLabs／Deepgram 的剩餘額度（只送金鑰，不送音訊、不扣額度）。
//! 金鑰從 macOS 鑰匙圈讀（ShuoType 設定頁存的那把），不印出。
//! 用法：cargo run --example stt_quota -- elevenlabs deepgram
use shuotype_lib::stt::{provider::ProviderId, quota};

fn main() -> anyhow::Result<()> {
    // 開發工具：額度失敗只記在記憶體，不寫進 App 用的 ~/.shuotype/stt_health.json。
    shuotype_lib::stt::health::use_in_memory();
    let ids: Vec<ProviderId> = std::env::args()
        .skip(1)
        .map(|name| match name.as_str() {
            "elevenlabs" => Ok(ProviderId::ElevenLabs),
            "deepgram" => Ok(ProviderId::Deepgram),
            _ => anyhow::bail!("用法：stt_quota elevenlabs [deepgram]"),
        })
        .collect::<anyhow::Result<_>>()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    for id in ids {
        let name = id.info().display_name;
        match rt.block_on(quota::fetch_saved(id)) {
            Ok(snap) => println!(
                "{name}：剩餘 {:.2}{} · 上限 {} · 重置 {}",
                snap.remaining,
                match snap.unit {
                    quota::QuotaUnit::Credits => " 點",
                    quota::QuotaUnit::Usd => " 美元",
                },
                snap.limit.map_or("無".into(), |l| format!("{l:.0}")),
                snap.resets_at.map_or("不會自動重置".into(), |t| t
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()),
            ),
            Err(error) => println!("{name}：查不到額度（{error:?}）"),
        }
    }
    Ok(())
}
