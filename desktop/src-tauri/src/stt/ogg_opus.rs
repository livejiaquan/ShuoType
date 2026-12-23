//! 把 16 kHz 單聲道錄音壓成 Ogg Opus（RFC 7845），上傳給雲端辨識服務。
//! 32 kbps 約 4 KB/秒，未壓縮 16-bit WAV 是 32 KB/秒；32 kbps 是 Opus 對語音的常用位元率，實測錯字率與未壓縮相當。
//! 編碼器是官方 libopus（經 `opus` crate 編進 App），Ogg 包裝與檔頭在這裡自己寫。

use anyhow::{Context, Result};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use opus::{Application, Bitrate, Channels, Encoder};

/// 輸入取樣率（ShuoType 錄音一律重取樣成 16 kHz）。
const SAMPLE_RATE: u32 = 16_000;
/// 位元率：語音辨識用 32 kbps。
pub const BITRATE: i32 = 32_000;
/// 每個封包 20 ms。
const FRAME: usize = (SAMPLE_RATE as usize) / 50;
/// Ogg Opus 的時間軸固定以 48 kHz 計。
const GRANULE_PER_INPUT_SAMPLE: u64 = 48_000 / SAMPLE_RATE as u64;
/// 固定的串流序號（單一串流，不需要隨機）。
const SERIAL: u32 = 0x436c_6172; // "Clar"

pub const MIME: &str = "audio/ogg";
pub const FILENAME: &str = "audio.ogg";

/// OpusHead（RFC 7845 §5.1）：版本 1、單聲道、pre-skip、原始取樣率、增益 0、聲道對應 0。
fn opus_head(pre_skip: u16) -> Vec<u8> {
    let mut h = Vec::with_capacity(19);
    h.extend_from_slice(b"OpusHead");
    h.push(1);
    h.push(1);
    h.extend_from_slice(&pre_skip.to_le_bytes());
    h.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    h.extend_from_slice(&0i16.to_le_bytes());
    h.push(0);
    h
}

/// OpusTags（RFC 7845 §5.2）：只放廠商字串，不放任何使用者資料。
fn opus_tags() -> Vec<u8> {
    let vendor = b"ShuoType";
    let mut t = Vec::with_capacity(8 + 4 + vendor.len() + 4);
    t.extend_from_slice(b"OpusTags");
    t.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    t.extend_from_slice(vendor);
    t.extend_from_slice(&0u32.to_le_bytes());
    t
}

/// 第 `i` 個 20 ms frame。完整的直接借用原樣本；尾端不足一個 frame（含補的靜音）
/// 才複製到 `padded`，其餘補零。
fn frame_at<'a>(samples: &'a [f32], i: usize, padded: &'a mut [f32]) -> &'a [f32] {
    let start = i * FRAME;
    if let Some(full) = samples.get(start..start + FRAME) {
        return full;
    }
    let tail = samples.get(start..).unwrap_or_default();
    padded.fill(0.0);
    padded[..tail.len()].copy_from_slice(tail);
    padded
}

/// 16 kHz 單聲道 f32 樣本 → Ogg Opus 檔案位元組。
pub fn encode(samples: &[f32]) -> Result<Vec<u8>> {
    let mut encoder =
        Encoder::new(SAMPLE_RATE, Channels::Mono, Application::Voip).context("建立 Opus 編碼器")?;
    encoder.set_bitrate(Bitrate::Bits(BITRATE))?;
    let lookahead = encoder.get_lookahead()?.max(0) as u64;
    let pre_skip = (lookahead * GRANULE_PER_INPUT_SAMPLE).min(u16::MAX as u64) as u16;

    let mut out = PacketWriter::new(Vec::with_capacity(samples.len() / 4 + 256));
    out.write_packet(opus_head(pre_skip), SERIAL, PacketWriteEndInfo::EndPage, 0)?;
    out.write_packet(opus_tags(), SERIAL, PacketWriteEndInfo::EndPage, 0)?;

    // 編碼器有 lookahead：尾端多補一段靜音，最後的語音才會完整編出來。
    let padded_len = samples.len() + lookahead as usize;
    let frames = padded_len.div_ceil(FRAME).max(1);
    let total_granule = pre_skip as u64 + samples.len() as u64 * GRANULE_PER_INPUT_SAMPLE;
    let mut padded = vec![0f32; FRAME];
    let mut packet = vec![0u8; 4000];
    for i in 0..frames {
        let n = encoder.encode_float(frame_at(samples, i, &mut padded), &mut packet)?;
        let last = i + 1 == frames;
        // RFC 7845 §4：每頁 granule 是解碼到該頁最後一個封包為止輸出的 48 kHz 樣本數
        // （本身就含 pre-skip 那段，不能再加 pre_skip）。最後一頁記「pre-skip＋真正長度」，
        // 播放端（與辨識服務）會截掉尾端補的靜音；因補的靜音少於一個 lookahead，
        // 這個值一定不小於前一頁，granule 維持單調遞增。
        let granule = if last {
            total_granule
        } else {
            ((i + 1) * FRAME) as u64 * GRANULE_PER_INPUT_SAMPLE
        };
        let end = if last {
            PacketWriteEndInfo::EndStream
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        out.write_packet(packet[..n].to_vec(), SERIAL, end, granule)?;
    }
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::reading::PacketReader;
    use std::io::Cursor;

    fn tone(secs: f32) -> Vec<f32> {
        (0..(secs * SAMPLE_RATE as f32) as usize)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.3)
            .collect()
    }

    #[test]
    fn headers_follow_rfc7845_and_size_is_about_an_eighth_of_wav() {
        let samples = tone(10.0);
        let bytes = encode(&samples).unwrap();
        let mut r = PacketReader::new(Cursor::new(&bytes));
        let head = r.read_packet_expected().unwrap();
        assert_eq!(&head.data[..8], b"OpusHead");
        assert_eq!(head.data[9], 1, "單聲道");
        assert_eq!(
            u32::from_le_bytes(head.data[12..16].try_into().unwrap()),
            16_000
        );
        let tags = r.read_packet_expected().unwrap();
        assert_eq!(&tags.data[..8], b"OpusTags");
        let mut last = None;
        let mut packets = 0;
        while let Some(p) = r.read_packet().unwrap() {
            packets += 1;
            last = Some(p);
        }
        let last = last.unwrap();
        assert!(last.last_in_stream());
        let pre_skip = u16::from_le_bytes(head.data[10..12].try_into().unwrap()) as u64;
        assert_eq!(last.absgp_page(), pre_skip + samples.len() as u64 * 3);
        assert!(packets >= 500, "10 秒 / 20 ms = 500 個封包以上：{packets}");
        let wav_bytes = samples.len() * 2;
        assert!(
            bytes.len() * 6 < wav_bytes,
            "{} vs WAV {}",
            bytes.len(),
            wav_bytes
        );
    }

    #[test]
    fn decodes_back_to_the_same_length_and_similar_signal() {
        let samples = tone(2.0);
        let bytes = encode(&samples).unwrap();
        let mut r = PacketReader::new(Cursor::new(&bytes));
        let head = r.read_packet_expected().unwrap();
        let pre_skip = u16::from_le_bytes(head.data[10..12].try_into().unwrap()) as usize / 3;
        r.read_packet_expected().unwrap();
        let mut dec = opus::Decoder::new(SAMPLE_RATE, Channels::Mono).unwrap();
        let mut pcm = Vec::new();
        let mut buf = vec![0f32; FRAME * 6];
        while let Some(p) = r.read_packet().unwrap() {
            let n = dec.decode_float(&p.data, &mut buf, false).unwrap();
            pcm.extend_from_slice(&buf[..n]);
        }
        let decoded = &pcm[pre_skip..pre_skip + samples.len()];
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
        let ratio = energy(decoded) / energy(&samples);
        assert!((0.7..1.3).contains(&ratio), "能量比 {ratio}");
    }

    /// 每頁結束時的 granule，以及最後一頁之前解碼出的封包數。
    fn page_granules(bytes: &[u8]) -> (u64, Vec<(u64, u64, bool)>) {
        let mut r = PacketReader::new(Cursor::new(bytes));
        let head = r.read_packet_expected().unwrap();
        let pre_skip = u16::from_le_bytes(head.data[10..12].try_into().unwrap()) as u64;
        r.read_packet_expected().unwrap();
        let mut packets = 0u64;
        let mut pages = Vec::new();
        while let Some(p) = r.read_packet().unwrap() {
            packets += 1;
            if p.last_in_page() {
                pages.push((p.absgp_page(), packets, p.last_in_stream()));
            }
        }
        (pre_skip, pages)
    }

    #[test]
    fn granule_positions_follow_rfc7845_and_never_go_backwards() {
        let mut crossed_page_before_last = false;
        // 長度餘數 217–319：補的靜音讓最後一包整包都是補零；254–256 包附近剛好跨過
        // 一頁 255 個封包的頁界，最後一包單獨落在新的一頁。
        for frames_before in [254usize, 255, 256] {
            for rem in 200..FRAME {
                let n = frames_before * FRAME + rem;
                let samples = vec![0.01f32; n];
                let (pre_skip, pages) = page_granules(&encode(&samples).unwrap());
                let mut prev = 0;
                for &(granule, packets, last) in &pages {
                    assert!(granule >= prev, "n={n} granule 倒退：{prev} → {granule}");
                    prev = granule;
                    if last {
                        assert_eq!(granule, pre_skip + n as u64 * 3, "n={n}");
                        assert!(granule <= packets * 960, "n={n} 超過解碼長度");
                    } else {
                        // 中間頁：解碼到該頁為止的 48 kHz 樣本數，不另加 pre-skip。
                        assert_eq!(granule, packets * 960, "n={n}");
                    }
                }
                // 最後一頁只有一包、而且那包全是補零（前面的封包已涵蓋原始長度）。
                let (_, last_packets, _) = *pages.last().unwrap();
                if pages.len() >= 2
                    && pages[pages.len() - 2].1 + 1 == last_packets
                    && (last_packets as usize - 1) * FRAME >= n
                {
                    crossed_page_before_last = true;
                }
            }
        }
        assert!(crossed_page_before_last, "測試沒涵蓋最後一包單獨成頁的案例");
    }

    /// 借用原樣本與舊的「每個 frame 都補零再複製」送進編碼器的樣本逐一相同。
    #[test]
    fn frames_match_zero_padded_copies() {
        for n in [
            0usize,
            1,
            FRAME - 1,
            FRAME,
            FRAME + 1,
            2 * FRAME,
            3 * FRAME + 7,
        ] {
            let samples: Vec<f32> = (0..n).map(|i| i as f32 + 1.0).collect();
            // 刻意先放雜值：前一次的尾端不可殘留到下一次。
            let mut padded = vec![9.0f32; FRAME];
            for i in 0..(n.div_ceil(FRAME) + 2) {
                let start = i * FRAME;
                let mut expected = vec![0f32; FRAME];
                if start < n {
                    let end = (start + FRAME).min(n);
                    expected[..end - start].copy_from_slice(&samples[start..end]);
                }
                assert_eq!(
                    frame_at(&samples, i, &mut padded),
                    &expected[..],
                    "n={n} i={i}"
                );
            }
        }
    }

    #[test]
    fn empty_and_tiny_input_still_produce_a_valid_stream() {
        for n in [0usize, 1, 319, 320, 321] {
            let bytes = encode(&vec![0.0; n]).unwrap();
            let mut r = PacketReader::new(Cursor::new(&bytes));
            assert_eq!(&r.read_packet_expected().unwrap().data[..8], b"OpusHead");
        }
    }
}
