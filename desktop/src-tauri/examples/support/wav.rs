//! examples 共用：讀 WAV → 單聲道 → 16kHz（與 App 同一條重採樣路徑），不調整音量。
//! 用 `#[path = "support/wav.rs"] mod wav;` 引入；放在子目錄才不會被 Cargo 當成 example。
//! 壞檔（channels 為 0、不支援的位元深度、樣本數不整齊、讀取錯誤）一律回 Err。

use anyhow::{bail, Result};
use std::path::Path;

/// 回傳 16kHz 單聲道樣本與原檔規格（取樣率、聲道數等）。
pub fn read_mono_16k(path: impl AsRef<Path>) -> Result<(Vec<f32>, hound::WavSpec)> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    if spec.channels == 0 {
        bail!("WAV channels 不可為 0");
    }

    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            if !(1..=32).contains(&spec.bits_per_sample) {
                bail!("不支援的 integer WAV bit depth：{}", spec.bits_per_sample);
            }
            let full_scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 / full_scale))
                .collect::<std::result::Result<_, _>>()?
        }
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()?,
    };

    if !interleaved.len().is_multiple_of(spec.channels as usize) {
        bail!(
            "WAV sample 數 {} 無法整除 channels {}",
            interleaved.len(),
            spec.channels
        );
    }
    let mono = if spec.channels > 1 {
        interleaved
            .chunks_exact(spec.channels as usize)
            .map(|frame| frame.iter().sum::<f32>() / spec.channels as f32)
            .collect::<Vec<_>>()
    } else {
        interleaved
    };
    Ok((
        shuotype_lib::audio::resample_to_16k(&mono, spec.sample_rate)?,
        spec,
    ))
}

#[cfg(test)]
mod tests {
    use super::read_mono_16k;

    fn write(
        name: &str,
        spec: hound::WavSpec,
        write: impl FnOnce(&mut hound::WavWriter<std::io::BufWriter<std::fs::File>>),
    ) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("shuotype-wav-{}-{name}.wav", std::process::id()));
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        write(&mut writer);
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn stereo_int_and_mono_float_become_16k_mono() {
        let stereo = write(
            "stereo-int",
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
            |w| {
                for s in [16_384i16, -16_384, 16_384, 16_384] {
                    w.write_sample(s).unwrap();
                }
            },
        );
        let (mono, spec) = read_mono_16k(&stereo).unwrap();
        std::fs::remove_file(&stereo).unwrap();
        assert_eq!(spec.channels, 2);
        assert_eq!(mono, vec![0.0, 0.5]);

        let float = write(
            "mono-float",
            hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
            |w| {
                for s in [0.25f32, -0.75] {
                    w.write_sample(s).unwrap();
                }
            },
        );
        let (mono, _) = read_mono_16k(&float).unwrap();
        std::fs::remove_file(&float).unwrap();
        assert_eq!(mono, vec![0.25, -0.75]);
    }
}
