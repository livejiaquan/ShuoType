//! 開發工具：用雲端辨識服務辨識一個 WAV 檔，驗證各家請求與解析。
//! 金鑰從 macOS 鑰匙圈讀（使用者在 ShuoType 設定頁存的那把），不經環境變數、不印出。
//! 送音訊前要求 ShuoType 設定裡已同意該服務（`--check` 不傳音訊，不需要同意）。
//! 用法：
//!   cargo run --example cloud_stt -- <provider> <path.wav> [model]
//!   cargo run --example cloud_stt -- <provider> --check     只檢查金鑰與辨識權限，不傳音訊
//!   cargo run --example cloud_stt -- elevenlabs --subscription  查方案用量與重置時間，不傳音訊
//!   provider：groq／deepgram／openai／mistral／elevenlabs／gemini。辨識走與 App 相同的
//!   adapter（同一組請求參數與錯誤分類）；指定 model 只影響這次執行，不寫回設定檔。
//!   `--format wav|opus` 比較上傳格式；`<provider> --encode-only in.wav out.ogg` 只產生 Ogg Opus 檔。
//!   `--lang <spec>` 比較語言設定：deepgram `zh-TW`｜`multi:zh,en`（預設）；groq `zh`（預設不送）。
use shuotype_lib::stt::provider::ProviderId;
use shuotype_lib::{audio, stt, textproc};

#[path = "support/wav.rs"]
mod wav;

/// 只收雲端服務的代號（本機 `local` 不算）。
fn parse(name: &str) -> anyhow::Result<ProviderId> {
    ProviderId::parse(name)
        .filter(|id| id.is_cloud())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "不支援的服務：{name}（groq／deepgram／openai／mistral／elevenlabs／gemini）"
            )
        })
}

/// `--lang`：deepgram 收 `zh-TW` 或 `multi[:hint,hint]`；groq 收 `zh`（改回送 language=zh 對照）。
fn apply_lang(id: ProviderId, spec: &str) -> anyhow::Result<()> {
    match (id, spec) {
        (ProviderId::Deepgram, s) => {
            let (lang, hints) = s.split_once(':').unwrap_or((s, ""));
            let mut pairs = vec![("language".to_string(), lang.to_string())];
            pairs.extend(
                hints
                    .split(',')
                    .filter(|h| !h.is_empty())
                    .map(|h| ("language_hint".to_string(), h.to_string())),
            );
            stt::deepgram::override_language_for_eval(pairs);
        }
        (ProviderId::Groq, "zh") => stt::openai_compat::force_groq_zh_for_eval(),
        _ => anyhow::bail!("不支援的 --lang：{spec}"),
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    // 開發工具：額度失敗只記在記憶體，不寫進 App 用的 ~/.shuotype/stt_health.json。
    shuotype_lib::stt::health::use_in_memory();
    let mut args = std::env::args().skip(1);
    let usage = "用法：cloud_stt <provider> <path.wav> [model] | cloud_stt <provider> --check";
    let id = parse(&args.next().expect(usage))?;
    let second = args.next().expect(usage);

    if second == "--encode-only" {
        // 只把 WAV 壓成 Ogg Opus 存檔（給 ffprobe 等獨立工具驗證格式），不連網。
        let input = args.next().expect("--encode-only <in.wav> <out.ogg>");
        let output = args.next().expect("--encode-only <in.wav> <out.ogg>");
        let (mono, _) = wav::read_mono_16k(&input)?;
        let bytes = stt::ogg_opus::encode(&mono)?;
        std::fs::write(&output, &bytes)?;
        println!("{} 樣本 → {} bytes", mono.len(), bytes.len());
        return Ok(());
    }
    if second == "--subscription" {
        anyhow::ensure!(
            id == ProviderId::ElevenLabs,
            "只有 elevenlabs 支援 --subscription"
        );
        match stt::elevenlabs::diagnose_subscription() {
            Ok(s) => println!(
                "方案剩餘 {} / 上限 {}，{}，下次重置：{}",
                s.remaining,
                s.limit.unwrap_or_default(),
                if s.exhausted() {
                    "額度用完"
                } else {
                    "還有額度"
                },
                s.resets_at
                    .map(|t| t
                        .with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string())
                    .unwrap_or_else(|| "（沒有提供）".into())
            ),
            Err(why) => println!("查不到方案用量：{why:?}"),
        }
        return Ok(());
    }
    if second == "--check" {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let settings = shuotype_lib::settings::Settings::load();
        let model = settings.stt_model(id).map(|m| m.id).unwrap_or_default();
        let probe = rt.block_on(stt::check::check(id, model))?;
        println!("{}（確認到：{:?}）", probe.message, probe.verified);
        return Ok(());
    }

    let mut settings = shuotype_lib::settings::Settings::load();
    if !settings.stt_consent_for(id) {
        anyhow::bail!(
            "尚未在 ShuoType 設定頁同意把音訊送到「{}」，不會傳送。請先到「語音辨識」開啟該服務並按允許。",
            id.info().display_name
        );
    }
    let (mono, _) = wav::read_mono_16k(&second)?;
    let mono = audio::normalize(mono);
    let mut model_arg = None;
    while let Some(a) = args.next() {
        if a == "--format" {
            match args.next().as_deref() {
                Some("wav") => stt::upload::force_uncompressed_for_eval(),
                Some("opus") => stt::upload::force_opus_for_eval(),
                _ => anyhow::bail!("--format 後面接 wav 或 opus"),
            }
        } else if a == "--lang" {
            let spec = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("--lang 後面要接語言設定"))?;
            apply_lang(id, &spec)?;
        } else {
            model_arg = Some(a);
        }
    }
    let model = model_arg
        .or_else(|| settings.stt_model(id).map(|m| m.id.to_string()))
        .ok_or_else(|| anyhow::anyhow!("找不到預設模型"))?;
    anyhow::ensure!(
        id.find_model(&model).is_some(),
        "「{}」沒有登記模型 {model}",
        id.info().display_name
    );
    // 只改這次執行的記憶體內設定，不存檔。
    let models = settings
        .raw
        .entry("stt_models")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(m) = models.as_object_mut() {
        m.insert(id.as_str().into(), serde_json::Value::String(model.clone()));
    }
    eprintln!(
        "{} · 音訊 {:.1}s @16k，模型 {}",
        id.info().display_name,
        mono.len() as f64 / 16000.0,
        model
    );

    let adapter = stt::adapter::cloud(id).ok_or_else(|| anyhow::anyhow!("本機不是雲端服務"))?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let t0 = std::time::Instant::now();
    let raw = adapter
        .transcribe(&mono, &[], &settings, &cancel)
        .map_err(|f| {
            anyhow::anyhow!(
                "{:?}（HTTP {:?}）：{}",
                f.kind,
                f.http_status,
                f.user_message
            )
        })?;
    eprintln!("辨識耗時 {:.2}s", t0.elapsed().as_secs_f64());
    println!("raw:     {raw}");
    println!("cleaned: {}", textproc::base_text(&raw));
    Ok(())
}
