//! 上傳給雲端辨識服務的音訊格式：依服務決定送 Ogg Opus（約 4 KB/秒）或未壓縮格式（32 KB/秒）。
//! Opus 只開給實測準確度沒變差的服務；壓縮失敗一律退回未壓縮，聽寫不因此失敗。

use std::sync::atomic::{AtomicBool, Ordering};

use super::failure::{too_long_message, FailureKind, SttFailure};
use super::provider::ProviderId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// 未壓縮：WAV 檔（ElevenLabs 為原始 16-bit PCM）。
    Uncompressed,
    OggOpus,
}

pub struct Upload {
    pub bytes: Vec<u8>,
    pub format: Format,
}

/// 上傳檔超過服務的記憶體保護上限就不送（音訊未送出）。
pub fn ensure_within(name: &str, len: usize, limit: usize) -> Result<(), SttFailure> {
    if len > limit {
        return Err(super::http::failure(
            FailureKind::Rejected,
            &too_long_message(name),
            false,
        ));
    }
    Ok(())
}

/// 評估工具（`examples/cloud_stt --format wav`）比較用；App 從不設定。
static EVAL_FORCE_UNCOMPRESSED: AtomicBool = AtomicBool::new(false);
static EVAL_FORCE_OPUS: AtomicBool = AtomicBool::new(false);

pub fn force_uncompressed_for_eval() {
    EVAL_FORCE_UNCOMPRESSED.store(true, Ordering::Relaxed);
}

pub fn force_opus_for_eval() {
    EVAL_FORCE_OPUS.store(true, Ordering::Relaxed);
}

/// 該服務正式上傳用的格式。Gemini 經 OpenAI 相容端點只收 WAV／MP3；
/// OpenAI、Mistral 尚未以真 API 驗證 Ogg Opus，先維持未壓縮。
pub fn format_for(id: ProviderId) -> Format {
    if EVAL_FORCE_UNCOMPRESSED.load(Ordering::Relaxed) {
        return Format::Uncompressed;
    }
    if EVAL_FORCE_OPUS.load(Ordering::Relaxed) && id != ProviderId::Gemini {
        return Format::OggOpus;
    }
    match id {
        ProviderId::ElevenLabs | ProviderId::Deepgram | ProviderId::Groq => Format::OggOpus,
        _ => Format::Uncompressed,
    }
}

/// 依服務格式編碼；Opus 失敗時退回 `uncompressed`。
pub fn encode(
    id: ProviderId,
    samples: &[f32],
    uncompressed: impl FnOnce(&[f32]) -> Vec<u8>,
) -> Upload {
    if format_for(id) == Format::OggOpus {
        match super::ogg_opus::encode(samples) {
            Ok(bytes) => {
                return Upload {
                    bytes,
                    format: Format::OggOpus,
                }
            }
            Err(_) => tracing::warn!("opus encode failed, sending uncompressed audio"),
        }
    }
    Upload {
        bytes: uncompressed(samples),
        format: Format::Uncompressed,
    }
}

impl Upload {
    pub fn mime(&self, uncompressed: &'static str) -> &'static str {
        match self.format {
            Format::OggOpus => super::ogg_opus::MIME,
            Format::Uncompressed => uncompressed,
        }
    }

    pub fn filename(&self, uncompressed: &'static str) -> &'static str {
        match self.format {
            Format::OggOpus => super::ogg_opus::FILENAME,
            Format::Uncompressed => uncompressed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_verified_services_get_opus_and_gemini_never_does() {
        assert_eq!(format_for(ProviderId::ElevenLabs), Format::OggOpus);
        assert_eq!(format_for(ProviderId::Deepgram), Format::OggOpus);
        assert_eq!(format_for(ProviderId::Groq), Format::OggOpus);
        assert_eq!(format_for(ProviderId::Gemini), Format::Uncompressed);
        assert_eq!(format_for(ProviderId::OpenAI), Format::Uncompressed);
        assert_eq!(format_for(ProviderId::Mistral), Format::Uncompressed);
    }

    #[test]
    fn filename_follows_format() {
        let upload = |format| Upload {
            bytes: Vec::new(),
            format,
        };
        assert_eq!(
            upload(Format::Uncompressed).filename("dictation.pcm"),
            "dictation.pcm"
        );
        assert_eq!(
            upload(Format::OggOpus).filename("dictation.pcm"),
            "audio.ogg"
        );
    }

    #[test]
    fn opus_upload_is_much_smaller_than_uncompressed() {
        let samples: Vec<f32> = (0..32_000).map(|i| (i as f32 * 0.05).sin() * 0.2).collect();
        let up = encode(ProviderId::Deepgram, &samples, super::super::gemini::wav);
        assert_eq!(up.format, Format::OggOpus);
        assert_eq!(up.mime("audio/wav"), "audio/ogg");
        assert!(up.bytes.len() * 6 < super::super::gemini::wav(&samples).len());
        let raw = encode(ProviderId::Gemini, &samples, super::super::gemini::wav);
        assert_eq!(raw.format, Format::Uncompressed);
        assert_eq!(raw.mime("audio/wav"), "audio/wav");
    }
}
