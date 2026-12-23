//! 雲端服務實測：語音辨識（Gemini、ElevenLabs）與翻譯（Gemini），走與 App 相同的請求路徑。
//! 金鑰從鑰匙圈讀（使用者在 ShuoType 設定頁存的那把），不經環境變數、不印出；辨識照 App 的同意設定把關。
//! 結果只寫到 ~/.shuotype/eval/<時間>-cloud/results.jsonl；錯誤只記類別，不記回應內容。
//!
//! 用法：
//!   node ../scripts/generate-stt-fixtures.mjs --out <dir>   先產生合成音檔（只寫檔、不出聲）
//!   cargo run --release --example cloud_eval -- --stt <dir> --translate ../tests/eval/translate_cases.json --allow-cloud [--delay-ms 5000]
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use shuotype_lib::polish::{self, Polisher};
use shuotype_lib::settings::Settings;
use shuotype_lib::stt::provider::ProviderId;
use shuotype_lib::{audio, stt, textproc};

#[path = "support/eval_output.rs"]
mod eval_output;
#[path = "support/wav.rs"]
mod wav;

use eval_output::{GEMINI_BASE_URL, GEMINI_TEXT_MODEL};

#[derive(Deserialize)]
struct SttCorpus {
    cases: Vec<SttCase>,
}
#[derive(Deserialize)]
struct SttCase {
    id: String,
    reference: String,
}
#[derive(Deserialize)]
struct TranslateCorpus {
    cases: Vec<TranslateCase>,
}
#[derive(Deserialize)]
struct TranslateCase {
    id: String,
    raw: String,
    target: String,
    must_include: Vec<String>,
    must_exclude: Vec<String>,
}

struct Options {
    stt_dir: Option<PathBuf>,
    translate: Option<PathBuf>,
    allow_cloud: bool,
    delay: Duration,
    /// 翻譯每題重跑幾次：模型同一題可能這次對、下次錯。
    repeat: usize,
}

fn options() -> Result<Options> {
    let mut args = std::env::args().skip(1);
    let mut opts = Options {
        stt_dir: None,
        translate: None,
        allow_cloud: false,
        delay: Duration::from_millis(5000),
        repeat: 1,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stt" => opts.stt_dir = Some(args.next().context("missing audio dir")?.into()),
            "--translate" => opts.translate = Some(args.next().context("missing cases")?.into()),
            "--allow-cloud" => opts.allow_cloud = true,
            "--repeat" => {
                opts.repeat = args
                    .next()
                    .context("missing repeat")?
                    .parse::<usize>()?
                    .max(1)
            }
            "--delay-ms" => {
                opts.delay = Duration::from_millis(args.next().context("missing delay")?.parse()?)
            }
            _ => bail!("invalid option"),
        }
    }
    ensure!(
        opts.allow_cloud,
        "會把音訊與文字送到雲端，需加 --allow-cloud"
    );
    ensure!(
        opts.stt_dir.is_some() || opts.translate.is_some(),
        "至少指定 --stt 或 --translate"
    );
    Ok(opts)
}

fn output_file() -> Result<(PathBuf, fs::File)> {
    let root = eval_output::default_root()?;
    let dir = eval_output::run_dir(&root, &format!("{}-cloud", chrono_like_stamp()))?;
    let path = dir.join("results.jsonl");
    let file = eval_output::private_file(&path)?;
    Ok((path, file))
}

fn chrono_like_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    format!("{secs}")
}

fn load_wav(path: &Path) -> Result<Vec<f32>> {
    let (mono, _) = wav::read_mono_16k(path)?;
    Ok(audio::normalize(mono))
}

fn main() {
    // 開發工具：額度失敗只記在記憶體，不寫進 App 用的 ~/.shuotype/stt_health.json。
    shuotype_lib::stt::health::use_in_memory();
    if let Err(error) = run() {
        // 只印我們自己的設定錯誤；服務回應不會進到這裡。
        eprintln!("錯誤：{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let opts = options()?;
    let settings = Settings::load();
    let cancel = AtomicBool::new(false);
    let (path, mut out) = output_file()?;
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    let mut record = |row: serde_json::Value, out: &mut fs::File| -> Result<()> {
        let key = format!(
            "{}:{}:{}",
            row["task"].as_str().unwrap_or(""),
            row["provider"].as_str().unwrap_or(""),
            row["status"].as_str().unwrap_or("")
        );
        *counts.entry(key).or_default() += 1;
        serde_json::to_writer(&mut *out, &row)?;
        writeln!(out)?;
        Ok(())
    };

    if let Some(dir) = &opts.stt_dir {
        let corpus: SttCorpus =
            serde_json::from_str(&fs::read_to_string("../tests/eval/stt_accuracy.json")?)?;
        for case in &corpus.cases {
            let samples = load_wav(&dir.join(format!("{}.wav", case.id)))
                .with_context(|| format!("讀不到音檔 {}.wav", case.id))?;
            for provider in [ProviderId::Gemini, ProviderId::ElevenLabs] {
                let started = Instant::now();
                let result = stt::adapter::cloud(provider).expect("雲端服務").transcribe(
                    &samples,
                    &[],
                    &settings,
                    &cancel,
                );
                let latency_ms = started.elapsed().as_millis();
                let row = match result {
                    Ok(text) => {
                        json!({"task":"stt","provider":provider.as_str(),"id":case.id,"status":"ok",
                        "reference":case.reference,"text":textproc::base_text(&text),"latency_ms":latency_ms})
                    }
                    Err(failure) => {
                        json!({"task":"stt","provider":provider.as_str(),"id":case.id,"status":"error",
                        "reason":format!("{:?}", failure.kind),"http_status":failure.http_status,"latency_ms":latency_ms})
                    }
                };
                record(row, &mut out)?;
                if provider == ProviderId::Gemini {
                    std::thread::sleep(opts.delay);
                }
            }
        }
    }

    if let Some(cases) = &opts.translate {
        let corpus: TranslateCorpus = serde_json::from_str(&fs::read_to_string(cases)?)?;
        let polisher = Polisher::Http {
            base_url: GEMINI_BASE_URL.into(),
            api_key: Some(
                stt::request_key(ProviderId::Gemini)
                    .context("鑰匙圈裡沒有 Gemini 金鑰（或未允許讀取）")?,
            ),
            model: GEMINI_TEXT_MODEL.into(),
        };
        for run in 1..=opts.repeat {
            for case in &corpus.cases {
                let started = Instant::now();
                let result = polish::run_voice_task(
                    &polisher,
                    false,
                    &case.raw,
                    "",
                    &case.target,
                    "message",
                    &cancel,
                );
                let latency_ms = started.elapsed().as_millis();
                let row = match result {
                    Ok(text) => {
                        let lower = text.to_lowercase();
                        let missing: Vec<&String> = case
                            .must_include
                            .iter()
                            // 「a|b」代表任一寫法都算對（例如 35,000|thirty-five thousand）。
                            .filter(|word| {
                                !word
                                    .split('|')
                                    .any(|alt| lower.contains(&alt.to_lowercase()))
                            })
                            .collect();
                        // 譯成英文時不得殘留中文字（曾出現「Go eat pot燒意麵」）。
                        let leftover_cjk = case.target == "en"
                            && text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
                        let unwanted: Vec<&String> = case
                            .must_exclude
                            .iter()
                            .filter(|word| lower.contains(&word.to_lowercase()))
                            .collect();
                        json!({"task":"translate","provider":"gemini","id":case.id,
                        "status": if missing.is_empty() && unwanted.is_empty() && !leftover_cjk { "ok" } else { "check" },
                        "leftover_cjk":leftover_cjk,
                        "target":case.target,"raw":case.raw,"text":text,"missing":missing,"unwanted":unwanted,
                        "latency_ms":latency_ms})
                    }
                    Err(error) => {
                        json!({"task":"translate","provider":"gemini","id":case.id,"status":"error",
                    "reason": polish::http_failure_class(&error).map(|(kind, _)| kind).unwrap_or("provider_error"),
                    "http_status": polish::http_failure_class(&error).and_then(|(_, status)| status),
                    "latency_ms":latency_ms})
                    }
                };
                let mut row = row;
                row["run"] = json!(run);
                record(row, &mut out)?;
                std::thread::sleep(opts.delay);
            }
        }
    }

    out.sync_all()?;
    for (key, count) in &counts {
        println!("{key}={count}");
    }
    println!("結果：{}", path.display());
    Ok(())
}
