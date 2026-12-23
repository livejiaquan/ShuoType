//! 文字 A/B；不錄音、不貼上、不下載、不讀 config；只有 `gemini` 讀 Keychain 裡的 Gemini 金鑰。
//! cargo run --example intent_ab -- --input ../tests/eval/intent_cases.json --providers apple
//! 雲端：--providers gemini --allow-cloud --modes intent --delay-ms 5000（讀鑰匙圈裡的 Gemini 金鑰）
//! 預設輸出 ~/.shuotype/eval/<timestamp>；--output-root 僅供隔離測試。

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use shuotype_lib::polish::intent::{self, AnchorReport, EvalMode, FixtureScore};
use shuotype_lib::polish::{self, Polisher};

#[path = "support/eval_output.rs"]
mod eval_output;

use eval_output::{private_file, GEMINI_BASE_URL, GEMINI_TEXT_MODEL};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    raw: String,
    #[serde(default)]
    must_keep: Vec<String>,
    #[serde(default)]
    expected: Vec<String>,
}

struct Options {
    input: Option<PathBuf>,
    history_count: Option<usize>,
    providers: Vec<String>,
    allow_cloud: bool,
    output_root: Option<PathBuf>,
    modes: Vec<EvalMode>,
    /// 每次送出後等待，避免免費額度的每分鐘上限把結果變成一串錯誤。
    delay_ms: u64,
}

fn options(args: impl Iterator<Item = String>) -> Result<Options> {
    let mut args = args.peekable();
    let mut opts = Options {
        input: None,
        history_count: None,
        providers: vec!["apple".into(), "builtin".into()],
        allow_cloud: false,
        output_root: None,
        modes: EvalMode::ALL.to_vec(),
        delay_ms: 0,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--input" => {
                opts.input = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing input"))?
                        .into(),
                )
            }
            "--from-history" => {
                opts.history_count = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing count"))?
                        .parse()?,
                );
            }
            "--providers" | "--provider" => {
                opts.providers = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing providers"))?
                    .split(',')
                    .map(str::to_string)
                    .collect();
            }
            "--allow-cloud" => opts.allow_cloud = true,
            "--modes" => {
                opts.modes = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing modes"))?
                    .split(',')
                    .map(|name| {
                        EvalMode::ALL
                            .into_iter()
                            .find(|mode| mode.as_str() == name)
                            .ok_or_else(|| anyhow::anyhow!("unknown mode"))
                    })
                    .collect::<Result<_>>()?;
            }
            "--delay-ms" => {
                opts.delay_ms = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing delay"))?
                    .parse()?
            }
            "--output-root" => {
                opts.output_root = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("missing output root"))?
                        .into(),
                )
            }
            _ => bail!("invalid option"),
        }
    }
    ensure!(
        opts.input.is_some() != opts.history_count.is_some(),
        "choose exactly one input source"
    );
    ensure!(
        opts.history_count != Some(0),
        "history count must be positive"
    );
    ensure!(!opts.providers.is_empty(), "no providers");
    let mut seen = std::collections::HashSet::new();
    for provider in &opts.providers {
        ensure!(
            ["apple", "builtin", "openai", "gemini"].contains(&provider.as_str()),
            "unknown provider"
        );
        ensure!(seen.insert(provider), "duplicate provider");
    }
    ensure!(
        !opts
            .providers
            .iter()
            .any(|p| p == "openai" || p == "gemini")
            || opts.allow_cloud,
        "openai requires --allow-cloud"
    );
    Ok(opts)
}

fn read_history(reader: impl BufRead, n: usize) -> Result<Vec<Case>> {
    let mut recent = VecDeque::new();
    for line in reader.lines() {
        let line = line?;
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let Some(raw) = value["raw"].as_str() else {
            continue;
        };
        if raw.chars().count() < 8 {
            continue;
        }
        if recent.len() == n {
            recent.pop_front();
        }
        recent.push_back(raw.to_string());
    }
    Ok(recent
        .into_iter()
        .enumerate()
        .map(|(index, raw)| Case {
            id: format!("history-{}", index + 1),
            raw,
            must_keep: vec![],
            expected: vec![],
        })
        .collect())
}

fn read_cases(opts: &Options) -> Result<Vec<Case>> {
    let cases: Vec<Case> = if let Some(path) = &opts.input {
        serde_json::from_reader(File::open(path)?)?
    } else {
        read_history(
            BufReader::new(File::open(shuotype_lib::history::history_path())?),
            opts.history_count.unwrap(),
        )?
    };
    ensure!(!cases.is_empty(), "no cases");
    let mut ids = std::collections::HashSet::new();
    for case in &cases {
        ensure!(
            !case.raw.trim().is_empty() && !case.id.is_empty() && ids.insert(&case.id),
            "invalid case"
        );
        ensure!(
            case.must_keep
                .iter()
                .chain(&case.expected)
                .all(|v| !v.trim().is_empty()),
            "empty scoring string"
        );
    }
    Ok(cases)
}

struct Provider {
    name: String,
    polisher: Option<Polisher>,
    skip_reason: Option<&'static str>,
}

fn apple_provider(status: i32) -> (Option<Polisher>, Option<&'static str>) {
    if status == 0 {
        return (Some(Polisher::Apple), None);
    }
    let reason = match status {
        1 => "apple_unsupported_device",
        2 => "apple_not_enabled",
        3 => "apple_model_not_ready",
        4 => "apple_system_too_old",
        _ => "apple_unavailable",
    };
    (None, Some(reason))
}

fn provider(name: &str, allow_cloud: bool) -> Result<Provider> {
    let mut skip_reason = None;
    let polisher = match name {
        "apple" => {
            let (polisher, reason) = apple_provider(polish::apple_status());
            skip_reason = reason;
            polisher
        }
        "builtin" => {
            let model =
                shuotype_lib::llm::find("qwen3-4b-instruct-2507").expect("registered model");
            if !shuotype_lib::llm::model_path(model).is_file() {
                skip_reason = Some("builtin_model_missing");
                None
            } else if !shuotype_lib::llm::model_is_verified(model) {
                skip_reason = Some("builtin_model_unverified");
                None
            } else {
                Some(Polisher::Builtin {
                    model_id: model.id.into(),
                })
            }
        }
        "openai" => {
            ensure!(allow_cloud, "cloud consent required");
            let base_url = std::env::var("SHUOTYPE_AB_BASE_URL").ok();
            let model = std::env::var("SHUOTYPE_AB_MODEL").ok();
            let key = std::env::var("SHUOTYPE_AB_API_KEY").ok();
            match (base_url, model, key) {
                (Some(base), Some(model), Some(key))
                    if !model.trim().is_empty() && !key.trim().is_empty() =>
                {
                    Some(Polisher::Http {
                        base_url: polish::normalize_custom_base_url(&base)?,
                        model,
                        api_key: Some(key),
                    })
                }
                _ => {
                    skip_reason = Some("openai_environment_missing");
                    None
                }
            }
        }
        // 使用者在 ShuoType 設定頁存的 Gemini 金鑰（與語音辨識共用），經 App 的鑰匙圈程式讀取、不印出。
        "gemini" => {
            ensure!(allow_cloud, "cloud consent required");
            match shuotype_lib::stt::request_key(shuotype_lib::stt::provider::ProviderId::Gemini) {
                Some(key) => Some(Polisher::Http {
                    base_url: GEMINI_BASE_URL.into(),
                    model: GEMINI_TEXT_MODEL.into(),
                    api_key: Some(key),
                }),
                None => {
                    skip_reason = Some("gemini_key_missing");
                    None
                }
            }
        }
        _ => bail!("unknown provider"),
    };
    Ok(Provider {
        name: name.into(),
        polisher,
        skip_reason,
    })
}

#[derive(Serialize)]
struct Row {
    case_id: String,
    provider: String,
    mode: EvalMode,
    status: &'static str,
    reason: Option<String>,
    latency_ms: u128,
    raw: String,
    candidate: Option<String>,
    text: Option<String>,
    anchors: Option<AnchorReport>,
    score: Option<FixtureScore>,
}

fn evaluate(case: &Case, provider: &Provider, mode: EvalMode, fixture: bool) -> Row {
    let mut row = Row {
        case_id: case.id.clone(),
        provider: provider.name.clone(),
        mode,
        status: "skipped",
        reason: provider.skip_reason.map(str::to_string),
        latency_ms: 0,
        raw: case.raw.clone(),
        candidate: None,
        text: None,
        anchors: None,
        score: None,
    };
    if let Some(polisher) = &provider.polisher {
        let start = Instant::now();
        let result = intent::generate(polisher, mode, &case.raw);
        row.latency_ms = start.elapsed().as_millis();
        match result {
            Ok(result) => {
                row.status = if result.fallback_reason.is_some() {
                    "fallback"
                } else {
                    "ok"
                };
                row.reason = result.fallback_reason;
                row.anchors = Some(intent::anchor_report(&case.raw, &result.text));
                if fixture {
                    row.score = Some(intent::score_fixture(
                        &result.text,
                        &case.must_keep,
                        &case.expected,
                    ));
                }
                row.candidate = Some(result.candidate);
                row.text = Some(result.text);
            }
            // Provider errors can echo transcript or keys. Persist only the class and HTTP status.
            Err(error) => {
                row.status = "error";
                row.reason = Some(match polish::http_failure_class(&error) {
                    Some((kind, Some(status))) => format!("{kind}:{status}"),
                    Some((kind, None)) => kind.into(),
                    None => "provider_error".into(),
                });
            }
        }
    }
    row
}

fn output_dir(opts: &Options) -> Result<PathBuf> {
    let root = match &opts.output_root {
        Some(root) => root.clone(),
        None => eval_output::default_root()?,
    };
    // Exclusive creation: never follow a pre-existing run directory or overwrite reports.
    eval_output::run_dir(
        &root,
        &format!(
            "{}-{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ"),
            std::process::id()
        ),
    )
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn cell(row: &Row) -> String {
    let mut html = format!("<td><p>{} · {} ms</p>", escape(row.status), row.latency_ms);
    if let Some(text) = &row.text {
        html.push_str(&format!("<pre>{}</pre>", escape(text)));
    }
    if let Some(reason) = &row.reason {
        html.push_str(&format!("<p>{}</p>", escape(reason)));
    }
    if let Some(report) = &row.anchors {
        for (class, changes) in [("removed", &report.removed), ("added", &report.added)] {
            for change in changes {
                html.push_str(&format!(
                    "<div class=\"{class}\">{} {} ×{}</div>",
                    escape(&change.kind),
                    escape(&change.value),
                    change.count
                ));
            }
        }
    }
    if let Some(score) = &row.score {
        html.push_str(&format!(
            "<p>must-keep {}/{} · expected {}/{}</p>",
            score.must_keep_hits, score.must_keep_total, score.expected_hits, score.expected_total
        ));
    }
    if row.status == "fallback" {
        if let Some(candidate) = &row.candidate {
            html.push_str(&format!(
                "<details><summary>Guard 前的 candidate</summary><pre>{}</pre></details>",
                escape(candidate)
            ));
        }
    }
    html.push_str("</td>");
    html
}

fn render(rows: &[Row]) -> String {
    let mut html = String::from("<!doctype html><html lang=\"zh-Hant\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\"><title>ShuoType intent A/B</title><style>body{font:16px system-ui;margin:24px;color:#242424;background:#fafafa}table{border-collapse:collapse;width:100%;table-layout:fixed}th,td{border:1px solid #aaa;padding:12px;vertical-align:top;text-align:left}pre{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit}p,div{overflow-wrap:anywhere}.added{background:#d4f2dd;color:#17472a}.removed{background:#ffe0df;color:#702323}summary{cursor:pointer}th{background:#ececec}.scroll{overflow-x:auto}table{min-width:850px}</style><body><h1>ShuoType intent A/B</h1><p>本機文字評測，未連接正式 pipeline。錨點變動只供檢視，不是語意證明。綠色＝新增，紅色＝移除；fixture 命中不等於真人品質驗收。</p><div class=\"scroll\"><table><thead><tr><th>原文 / Provider</th><th>CLEAN</th><th>natural-v1</th><th>intent-v1</th></tr></thead><tbody>");
    for group in rows.chunks(3) {
        let first = &group[0];
        html.push_str(&format!(
            "<tr><td><p>{} · {}</p><pre>{}</pre></td>",
            escape(&first.case_id),
            escape(&first.provider),
            escape(&first.raw)
        ));
        for row in group {
            html.push_str(&cell(row));
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div></body></html>");
    html
}

// Drop Metal resources on both success and early file/serialization failure.
struct Unload;
impl Drop for Unload {
    fn drop(&mut self) {
        shuotype_lib::llm::unload_blocking();
    }
}

fn run() -> Result<()> {
    let opts = options(std::env::args().skip(1))?;
    let cases = read_cases(&opts)?;
    let providers = opts
        .providers
        .iter()
        .map(|name| provider(name, opts.allow_cloud))
        .collect::<Result<Vec<_>>>()?;
    let _unload = Unload;
    // Verify writable output before inference; no quota is spent if the destination fails.
    let dir = output_dir(&opts)?;
    let mut jsonl = private_file(&dir.join("results.jsonl"))?;
    let mut report = private_file(&dir.join("report.html"))?;
    let mut rows = Vec::new();
    for case in &cases {
        for provider in &providers {
            for &mode in &opts.modes {
                let row = evaluate(case, provider, mode, opts.input.is_some());
                if row.status != "skipped" && opts.delay_ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(opts.delay_ms));
                }
                serde_json::to_writer(&mut jsonl, &row)?;
                writeln!(jsonl)?;
                rows.push(row);
            }
        }
    }
    report.write_all(render(&rows).as_bytes())?;
    jsonl.sync_all()?;
    report.sync_all()?;
    println!(
        "cases={} providers={} results={} ok={} fallback={} skipped={} errors={}",
        cases.len(),
        providers.len(),
        rows.len(),
        rows.iter().filter(|r| r.status == "ok").count(),
        rows.iter().filter(|r| r.status == "fallback").count(),
        rows.iter().filter(|r| r.status == "skipped").count(),
        rows.iter().filter(|r| r.status == "error").count()
    );
    Ok(())
}

fn main() {
    if run().is_err() {
        // Even input JSON parse errors can echo a raw case or an API key. Counts only.
        eprintln!("errors=1");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eval_output::private_dir;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn unavailable_apple_skips_all_modes_without_generation() {
        let case = Case {
            id: "synthetic".into(),
            raw: "明天寄報表給小林".into(),
            must_keep: vec!["明天".into()],
            expected: vec![],
        };
        for status in 1..=5 {
            let (polisher, skip_reason) = apple_provider(status);
            let provider = Provider {
                name: "apple".into(),
                polisher,
                skip_reason,
            };
            for mode in EvalMode::ALL {
                let row = evaluate(&case, &provider, mode, true);
                assert_eq!(row.status, "skipped");
                assert!(row.reason.is_some());
                assert!(row.text.is_none() && row.score.is_none());
                assert_eq!(row.latency_ms, 0);
            }
        }
    }

    #[test]
    fn cloud_and_input_are_explicit() {
        let parse = |args: &[&str]| options(args.iter().map(|v| v.to_string()));
        assert!(parse(&["--input", "fixture.json", "--providers", "openai"]).is_err());
        assert!(parse(&[
            "--input",
            "fixture.json",
            "--providers",
            "openai",
            "--allow-cloud"
        ])
        .is_ok());
        assert!(parse(&["--input", "fixture.json", "--from-history", "2"]).is_err());
        assert!(parse(&["--from-history", "0"]).is_err());
        assert!(parse(&["--input", "fixture.json", "--providers", "apple,apple"]).is_err());
    }

    #[test]
    fn history_filters_raw_and_takes_last_eligible_entries() {
        let data = b"{\"raw\":\"short\"}\ninvalid\n{\"text\":\"final must not be used\"}\n{\"raw\":\"old eligible raw\"}\n{\"raw\":\"recent eligible raw\"}\n{\"raw\":\"newest eligible raw\"}\n";
        let cases = read_history(&data[..], 2).unwrap();
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].raw, "recent eligible raw");
        assert_eq!(cases[1].raw, "newest eligible raw");
    }

    #[test]
    fn report_escapes_transcript_and_has_three_comparison_cells() {
        let case = Case {
            id: "<id>".into(),
            raw: "<script>alert('x')</script>".into(),
            must_keep: vec![],
            expected: vec![],
        };
        let provider = Provider {
            name: "apple".into(),
            polisher: None,
            skip_reason: Some("apple_unavailable"),
        };
        let rows: Vec<_> = EvalMode::ALL
            .into_iter()
            .map(|mode| evaluate(&case, &provider, mode, true))
            .collect();
        let html = render(&rows);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert_eq!(html.matches("<td>").count(), 4);
        assert!(html.contains("apple_unavailable"));
    }

    #[test]
    fn artifacts_have_private_modes_and_refuse_overwrite_or_symlinks() {
        let root = std::env::temp_dir().join(format!(
            "shuotype-ab-permissions-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        private_dir(&root).unwrap();
        let path = root.join("report.html");
        private_file(&path).unwrap().write_all(b"test").unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(private_file(&path).is_err());
        let link = root.join("linked");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(private_dir(&link).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
