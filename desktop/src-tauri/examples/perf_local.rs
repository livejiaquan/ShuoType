//! 開發工具：量「放開熱鍵後、送出辨識請求前」在本機做的運算各花多久。
//! 走 App 同一組函式（重取樣 → 電平統計 → 正規化 → Ogg Opus 編碼），不連網、不讀設定。
//! 用法：cargo run --release --example perf_local -- <放 16 kHz WAV 的資料夾> [秒數 ...]
//! 例：  cargo run --release --example perf_local -- ~/Development/claro-build/stt-fixtures 5 25 82

use shuotype_lib::{audio, stt::ogg_opus};
use std::time::Instant;

#[path = "support/wav.rs"]
mod wav;

const RUNS: usize = 9;

/// 跑 `RUNS` 次取中位數（毫秒）。`f` 回傳值丟給 black_box，避免被最佳化掉。
fn median_ms<T>(mut f: impl FnMut() -> T) -> f64 {
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(|a, b| a.total_cmp(b));
    times[RUNS / 2]
}

/// 把資料夾裡的語音檔依檔名接起來、循環到指定長度（16 kHz）。
fn speech(dir: &str, secs: f64) -> anyhow::Result<Vec<f32>> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "wav"))
        .collect();
    paths.sort();
    anyhow::ensure!(!paths.is_empty(), "{dir} 裡沒有 WAV");
    let want = (secs * audio::TARGET_RATE as f64) as usize;
    let mut out = Vec::with_capacity(want);
    'fill: loop {
        for path in &paths {
            let (mono, _) = wav::read_mono_16k(path)?;
            anyhow::ensure!(!mono.is_empty(), "{} 是空的", path.display());
            let take = mono.len().min(want - out.len());
            out.extend_from_slice(&mono[..take]);
            if out.len() >= want {
                break 'fill;
            }
        }
    }
    Ok(out)
}

/// 模擬麥克風的 48 kHz 原始樣本：每個 16 kHz 樣本線性內插成 3 個。重取樣的運算量只看長度。
fn as_48k(samples: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples.len() * 3);
    for pair in samples.windows(2) {
        for k in 0..3 {
            out.push(pair[0] + (pair[1] - pair[0]) * k as f32 / 3.0);
        }
    }
    out
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .expect("用法：perf_local <放 16 kHz WAV 的資料夾> [秒數 ...]");
    let mut durations: Vec<f64> = args.filter_map(|a| a.parse().ok()).collect();
    if durations.is_empty() {
        durations = vec![5.0, 25.0, 82.0];
    }

    println!("錄音秒數,重取樣ms,統計與正規化ms,Opus編碼ms,合計ms,Opus位元組");
    for secs in durations {
        let clean = speech(&dir, secs)?;
        let native = as_48k(&clean);

        let resample = median_ms(|| audio::resample_to_16k(&native, 48_000).unwrap());
        let resampled = audio::resample_to_16k(&native, 48_000)?;

        let level = median_ms(|| {
            let rms = audio::rms(&resampled);
            let clipped = resampled.iter().filter(|s| s.abs() >= 0.99).count();
            (rms, clipped, audio::normalize(resampled.clone()))
        });
        let normalized = audio::normalize(resampled);

        let encode = median_ms(|| ogg_opus::encode(&normalized).unwrap());
        let bytes = ogg_opus::encode(&normalized)?.len();

        println!(
            "{secs},{resample:.1},{level:.1},{encode:.1},{:.1},{bytes}",
            resample + level + encode
        );
    }
    Ok(())
}
