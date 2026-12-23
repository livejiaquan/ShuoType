#!/usr/bin/env python3
"""產生錄音提示音（desktop/src-tauri/resources/{start,end}.wav）。

音高與節奏：開始上行、結束錄音下行，失敗與取消不出聲（提示音少，使用者才分得出「開始」與「結束」）。
音色全部由程式合成，不取用任何第三方音檔。改參數後重跑：

    python3 desktop/scripts/generate-cues.py
"""
import math
import struct
import wave
from pathlib import Path

RATE = 44100
PEAK = 0.2
OUT = Path(__file__).resolve().parent.parent / "src-tauri" / "resources"


def note(freq, start, length, decay, partials):
    """柔和的鐘聲：4ms 起音、指數衰減，partials 為 (倍頻, 音量) 清單。"""
    out = []
    for i in range(int(length * RATE)):
        t = i / RATE
        env = min(1.0, t / 0.004) * math.exp(-t / decay)
        sample = sum(
            gain * math.sin(2 * math.pi * freq * ratio * t) for ratio, gain in partials
        )
        out.append((start + i, env * sample))
    return out


def render(name, notes, length):
    buf = [0.0] * int(length * RATE)
    for events in notes:
        for index, value in events:
            if index < len(buf):
                buf[index] += value
    # 尾端 10ms 淡出，避免截斷產生爆音。
    fade = int(0.01 * RATE)
    for i in range(fade):
        buf[-1 - i] *= i / fade
    scale = PEAK / max(abs(x) for x in buf)
    with wave.open(str(OUT / f"{name}.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(x * scale * 32767)) for x in buf))


SINE = [(1.0, 1.0)]

# 節奏與音高（短、柔和、不搶注意力）：
# 純正弦雙音，第二個音在 0.12 秒進來，總長 0.44 秒。
# 開始：400 → 533Hz 上行（純四度）。
render(
    "start",
    [
        note(400.0, 0, 0.32, 0.05, SINE),
        note(533.33, int(0.12 * RATE), 0.32, 0.07, SINE),
    ],
    0.44,
)

# 結束錄音：400 → 300Hz 下行，跟開始音成對。
render(
    "end",
    [
        note(400.0, 0, 0.32, 0.045, SINE),
        note(300.0, int(0.12 * RATE), 0.32, 0.07, SINE),
    ],
    0.44,
)
