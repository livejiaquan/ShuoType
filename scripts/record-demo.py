#!/usr/bin/env python3
"""錄 README 頂部的示範動圖：真的介面（QA 頁、合成資料），加上平順的游標、點擊波紋與自動放大的鏡頭。

    python3 scripts/record-demo.py                  # 建置 QA 頁、重錄、合成
    python3 scripts/record-demo.py --skip-build     # 用現有的 desktop/dist/qa.html
    python3 scripts/record-demo.py --render-only    # 不重錄，只重新合成（調鏡頭、背景時用）

做法跟 Screen Studio 一樣分兩步：先錄畫面，另外記下游標軌跡與每次點擊；再用 60fps
重新算出游標和鏡頭，所以畫面錄得再不穩，游標和放大都是順的。
不開 App、不碰 ~/.shuotype、不出聲，也不會動到你的滑鼠（滑鼠事件只送進無頭瀏覽器）。

輸出：
  docs/images/demo.webp          README 頂部（循環播放的動圖）
  docs/images/demo-poster.png    不支援動圖時顯示的封面
  docs/images/clips/demo.mp4     發布說明與社群貼文用（60fps）

需求：pip install playwright pillow numpy、Google Chrome、ffmpeg、cwebp 與 webpmux（brew install webp）。
"""

from __future__ import annotations

import argparse
import bisect
import importlib.util
import json
import math
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter
from playwright.sync_api import Page, sync_playwright

_spec = importlib.util.spec_from_file_location("capture_media", Path(__file__).with_name("capture-readme-media.py"))
media = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(media)

ROOT, DIST, IMAGES, CLIPS = media.ROOT, media.DIST, media.IMAGES, media.CLIPS
APP_W, APP_H = media.VIEWPORT["width"], media.VIEWPORT["height"]
CAPTURE = Path(tempfile.gettempdir()) / "shuotype-demo-capture"

# 成片：16:10，跟 App 視窗比例接近。視窗在畫面裡的寬度決定四周露出多少桌布。
OUT_W, OUT_H, FPS = 1920, 1200, 60
WINDOW_W = 1380
S0 = WINDOW_W / APP_W          # 鏡頭沒放大時，1 個介面像素在成片裡是幾個像素
K = 2                          # 錄影是 2 倍像素
RADIUS = 14                    # 視窗圓角（介面像素）
WEBP_W, WEBP_FPS = 1000, 15
WEBP_QUALITY, WEBP_MOTION_QUALITY = 62, 21  # 停留的畫面／鏡頭移動中一閃而過的影格
CARD_SCALE = 1.4               # 功能小卡：1 個介面像素在圖裡是幾個像素（四張字級一致；放不進畫布的會略縮）
CARD_W, CARD_H, CARD_MARGIN = 1240, 775, 24  # 四張小卡同一個 16:10 畫布：README 表格同列的圖一樣高，標題才會對齊
CARD_TEXT_SIZE = 130           # 功能小卡用 App 的「文字大小」130% 錄，縮進兩欄表格後字還看得清楚（150% 版面會改成上方分頁）


# ── 錄影 ────────────────────────────────────────────────────────────────

def ease_in_out(u: float) -> float:
    return 4 * u ** 3 if u < 0.5 else 1 - (-2 * u + 2) ** 3 / 2


class Director:
    """照腳本操作介面，同時記下游標位置、點擊與鏡頭指令（時間都用 time.time()，跟 screencast 影格同一個時鐘）。"""

    def __init__(self, page: Page, start: tuple[float, float]):
        self.page = page
        self.x, self.y = start
        self.log = {"moves": [], "clicks": [], "zooms": [], "marks": {}, "cards": []}
        page.mouse.move(self.x, self.y)
        self.log["moves"].append((time.time(), self.x, self.y))

    def wait(self, seconds: float) -> None:
        # 一定要用 Playwright 的等待：time.sleep 會讓 screencast 的影格卡住。
        self.page.wait_for_timeout(seconds * 1000)

    def zoom(self, scale: float, focus: tuple[float, float] | None = None) -> None:
        """scale 1 是看整個視窗；focus 不給就跟著游標走。"""
        self.log["zooms"].append((time.time(), scale, focus))

    def mark(self, name: str) -> None:
        self.log["marks"][name] = time.time()

    def card(self, name: str, *targets, bottom_of: int | None = None, pad: float = 14, pad_bottom: float | None = None) -> None:
        """記下這一刻要截成功能小卡的範圍（幾個元素的聯集）。bottom_of：只取第一個元素，下緣切到第幾個元素為止。
        對話框用 pad=0，外緣才不會露出背景的字；pad_bottom 可以另外留下緣。"""
        boxes = [t.bounding_box() for t in targets]
        if any(b is None for b in boxes):
            raise RuntimeError(f"{name}：有元素不在畫面上")
        if bottom_of is not None:
            first, cut = boxes[0], boxes[bottom_of]
            boxes = [{"x": first["x"], "y": first["y"], "width": first["width"], "height": cut["y"] + cut["height"] - first["y"]}]
        x0 = max(0, min(b["x"] for b in boxes) - pad)
        y0 = max(0, min(b["y"] for b in boxes) - pad)
        x1 = min(APP_W, max(b["x"] + b["width"] for b in boxes) + pad)
        y1 = min(APP_H, max(b["y"] + b["height"] for b in boxes) + (pad if pad_bottom is None else pad_bottom))
        self.log["cards"].append({"name": name, "t": time.time(), "box": [x0, y0, x1, y1]})

    def move(self, target, duration: float | None = None) -> tuple[float, float]:
        tx, ty = self._point(target)
        dx, dy = tx - self.x, ty - self.y
        dist = math.hypot(dx, dy)
        if dist < 1:
            return tx, ty
        duration = duration or min(1.05, max(0.45, 0.32 + dist / 1300))
        # 走一點弧線，像人手移滑鼠，不是直線。
        nx, ny = (-dy / dist, dx / dist)
        arc = min(60.0, dist * 0.08)
        start, x0, y0 = time.time(), self.x, self.y
        steps = max(12, int(duration * 90))
        for i in range(1, steps + 1):
            u = i / steps
            e = ease_in_out(u)
            bend = arc * math.sin(math.pi * e)
            px, py = x0 + dx * e + nx * bend, y0 + dy * e + ny * bend
            lag = start + u * duration - time.time()
            if lag > 0.002:
                self.page.wait_for_timeout(lag * 1000)
            self.page.mouse.move(px, py)
            self.log["moves"].append((time.time(), px, py))
        self.x, self.y = tx, ty
        return tx, ty

    def click(self, target=None, settle: float = 0.12) -> None:
        if target is not None:
            self.move(target)
        self.wait(settle)
        self.log["clicks"].append(time.time())
        self.page.mouse.down()
        self.wait(0.08)
        self.page.mouse.up()

    def type(self, text: str, delay_ms: int = 95) -> None:
        self.page.keyboard.type(text, delay=delay_ms)

    def key(self, name: str) -> None:
        self.page.keyboard.press(name)

    def _point(self, target) -> tuple[float, float]:
        if isinstance(target, tuple):
            return target
        target.scroll_into_view_if_needed(timeout=5000)
        box = target.bounding_box()
        if not box:
            raise RuntimeError(f"目標不在畫面上：{target}")
        return box["x"] + box["width"] / 2, box["y"] + box["height"] / 2


def tour(d: Director, page: Page) -> None:
    """前半約 20 秒是 README 動圖（辨識服務 → 加入雲端服務 → 歷史紀錄的資料收據），後半加上字典，給完整版影片。"""
    btn = media.button
    dialog = lambda: page.locator("[role=dialog], dialog").last  # noqa: E731
    d.wait(0.6)
    d.click(btn(page, "設定"))
    d.wait(0.45)
    d.click(btn(page, "辨識與 AI 整理"))
    d.wait(0.3)
    d.zoom(1.45)
    d.move(page.get_by_text("Google Gemini", exact=True).first)
    d.wait(0.6)
    d.card("feature-services", page.get_by_text("由上往下依序使用", exact=False).first, btn(page, "加入雲端服務"),
           page.get_by_text("關閉的服務不會收到", exact=False).first)
    d.click(btn(page, "加入雲端服務"))
    d.wait(0.6)
    d.zoom(1.6)
    d.click(page.get_by_text("Deepgram", exact=True).first)
    d.wait(1.9)
    d.card("feature-guide", dialog(), page.get_by_text("語言支援", exact=False).first, bottom_of=1, pad=0, pad_bottom=14)
    d.zoom(1.0)
    d.key("Escape")
    d.wait(0.3)
    d.key("Escape")
    d.wait(0.5)
    d.click(btn(page, "歷史紀錄"))
    d.wait(0.5)
    row = page.locator("article.history-entry").filter(has_text="先不要合併那個 PR").first
    d.click(row)
    d.wait(0.4)
    d.zoom(1.65)
    d.click(row.get_by_role("button", name="詳細資料"))
    d.wait(0.9)
    receipt = row.get_by_text("api.groq.com").first
    if receipt.count():
        d.move(receipt, duration=0.8)
    d.wait(1.4)
    d.card("feature-receipt", row)
    d.zoom(1.0)
    d.wait(1.3)
    d.mark("hero_end")
    d.click(btn(page, "字典"))
    d.wait(0.6)
    d.click(btn(page, "新增詞…"))
    d.wait(0.4)
    d.zoom(1.75)
    field = page.locator("dialog input, [role=dialog] input").first
    d.click(field)
    d.type("Kubernetes")
    d.wait(0.5)
    d.card("feature-dictionary", dialog(), page.get_by_text("Federated Learning", exact=True).first,
           page.get_by_text("Codex", exact=True).first)
    d.click(btn(page, "儲存"))
    d.wait(0.9)
    d.zoom(1.0)
    d.move((APP_W * 0.72, APP_H * 0.62), duration=1.0)
    d.wait(1.0)


def capture(name: str, text_size: int = 100) -> None:
    """錄一次導覽。name 是存放的資料夾：tour 給動圖，cards 用放大的字級錄，給功能小卡（表格裡圖會縮小，字要夠大）。"""
    folder = CAPTURE / name
    frames_dir = folder / "frames"
    frames_dir.mkdir(parents=True, exist_ok=True)
    server, port = media.serve(DIST)
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(channel="chrome", args=["--force-device-scale-factor=2", f"--window-size={APP_W},{APP_H}"])
            context = browser.new_context(no_viewport=True)
            page = context.new_page()
            page.goto(f"http://127.0.0.1:{port}/qa.html?scenario=readme-tour&textSize={text_size}")
            page.wait_for_timeout(1500)
            cast = media.Screencast(context, page, frames_dir)
            director = Director(page, (APP_W * 0.62, APP_H * 0.70))
            tour(director, page)
            page.wait_for_timeout(300)
            cast.cdp.send("Page.stopScreencast")
            frames = [(ts, path.name) for ts, path in cast.frames]
            browser.close()
    finally:
        server.shutdown()
    (folder / "capture.json").write_text(json.dumps({"frames": frames, **director.log}))
    print(f"  {name}：錄到 {len(frames)} 個影格，{len(director.log['clicks'])} 次點擊")


# ── 合成 ────────────────────────────────────────────────────────────────

def blob(h: int, w: int, cx: float, cy: float, r: float) -> np.ndarray:
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    d2 = ((xx - cx * w) ** 2 + (yy - cy * h) ** 2) / (r * max(w, h)) ** 2
    return np.exp(-d2 * 2.2)[..., None]


def wallpaper(w: int, h: int) -> np.ndarray:
    """深色漸層桌布：跟介面的藍（#4966e9）同色系。不加顆粒：顆粒會讓鏡頭一動整張畫面都在變，動圖檔案會大好幾倍。"""
    img = np.zeros((h, w, 3), np.float32) + np.array([11, 12, 22], np.float32)
    for color, cx, cy, r, a in [
        ((58, 84, 220), 0.18, 0.12, 0.55, 0.85),
        ((112, 64, 210), 0.92, 0.95, 0.55, 0.75),
        ((30, 120, 170), 0.95, 0.05, 0.38, 0.45),
        ((150, 70, 160), 0.05, 0.98, 0.35, 0.35),
    ]:
        img += blob(h, w, cx, cy, r) * np.array(color, np.float32) * a
    img = 255 * (1 - np.exp(-img / 255 * 1.1))  # 柔和地壓住亮部，不讓疊色過曝
    return np.clip(img, 0, 255).astype(np.uint8)


def rounded_mask(w: int, h: int, r: int) -> Image.Image:
    big = Image.new("L", (w * 4, h * 4), 0)
    ImageDraw.Draw(big).rounded_rectangle((0, 0, w * 4 - 1, h * 4 - 1), r * 4, fill=255)
    return big.resize((w, h), Image.LANCZOS)


class Scene:
    """場景座標用介面像素：視窗左上角是 (0, 0)。靜態的桌布與陰影先畫好，每格只貼上當格的視窗畫面。"""

    def __init__(self):
        half_w, half_h = OUT_W / 2 / S0, OUT_H / 2 / S0
        cx, cy = APP_W / 2, APP_H / 2
        self.x0, self.y0 = cx - half_w - 8, cy - half_h - 8
        w, h = int((2 * half_w + 16) * K), int((2 * half_h + 16) * K)
        bg = Image.fromarray(wallpaper(w, h)).convert("RGBA")
        # 視窗陰影：大而柔的一層＋貼近邊緣的一層。
        ox, oy = self.to_px(0, 0)
        for blur, offset, alpha in [(46, 26, 150), (10, 4, 110)]:
            layer = Image.new("RGBA", bg.size, (0, 0, 0, 0))
            ImageDraw.Draw(layer).rounded_rectangle(
                (ox, oy + offset * K, ox + APP_W * K, oy + APP_H * K + offset * K), RADIUS * K, fill=(0, 0, 0, alpha))
            bg = Image.alpha_composite(bg, layer.filter(ImageFilter.GaussianBlur(blur * K / 2)))
        self.background = bg.convert("RGB")
        self.mask = rounded_mask(APP_W * K, APP_H * K, RADIUS * K)
        self.chrome = window_chrome()

    def to_px(self, x: float, y: float) -> tuple[int, int]:
        return int(round((x - self.x0) * K)), int(round((y - self.y0) * K))


def window_chrome() -> Image.Image:
    """紅黃綠按鈕與視窗邊緣的細亮線（App 用 Overlay 標題列，trafficLightPosition x=27, y=36）。"""
    ss = 4
    img = Image.new("RGBA", (APP_W * K * ss // 2, APP_H * K * ss // 2), (0, 0, 0, 0))
    scale = K * ss // 2
    draw = ImageDraw.Draw(img)
    for i, (fill, edge) in enumerate([((255, 95, 87), (224, 68, 62)), ((254, 188, 46), (222, 161, 35)), ((40, 200, 64), (26, 171, 41))]):
        cx, cy, r = 27 + 6 + i * 20, 36 + 6, 6
        draw.ellipse(((cx - r) * scale, (cy - r) * scale, (cx + r) * scale, (cy + r) * scale), fill=fill, outline=edge, width=scale // 2)
    draw.rounded_rectangle((0, 0, img.width - 1, img.height - 1), RADIUS * scale, outline=(255, 255, 255, 34), width=scale)
    return img.resize((APP_W * K, APP_H * K), Image.LANCZOS)


def cursor_sprite() -> tuple[Image.Image, float]:
    """macOS 風格的箭頭游標（白邊黑底），用 Chrome 畫成 8 倍大的 PNG。回傳圖與每介面像素的倍率。"""
    svg = """<svg xmlns='http://www.w3.org/2000/svg' width='28' height='34' viewBox='-3 -3 28 34'>
      <defs><filter id='s' x='-50%' y='-50%' width='200%' height='200%'><feDropShadow dx='0' dy='1.2' stdDeviation='1.3' flood-opacity='.45'/></filter></defs>
      <path filter='url(#s)' d='M1 1 L1 19.5 L5.6 15.3 L8.7 22.4 L12 21 L8.9 13.9 L15 13.9 Z' fill='#111' stroke='#fff' stroke-width='1.7' stroke-linejoin='round'/>
    </svg>"""
    scale = 8
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="chrome")
        page = browser.new_page(viewport={"width": 28, "height": 34}, device_scale_factor=scale)
        page.set_content(f"<html><body style='margin:0;background:transparent'>{svg}</body></html>")
        png = page.screenshot(omit_background=True)
        browser.close()
    from io import BytesIO
    return Image.open(BytesIO(png)).convert("RGBA"), scale


class Track:
    """游標軌跡：在記錄的取樣點之間線性內插（取樣是 90Hz 的平滑曲線，內插後已經很順）。"""

    def __init__(self, moves):
        self.t = [m[0] for m in moves]
        self.p = [(m[1], m[2]) for m in moves]

    def at(self, t: float) -> tuple[float, float]:
        i = bisect.bisect_right(self.t, t)
        if i <= 0:
            return self.p[0]
        if i >= len(self.t):
            return self.p[-1]
        t0, t1 = self.t[i - 1], self.t[i]
        u = (t - t0) / (t1 - t0) if t1 > t0 else 1
        (x0, y0), (x1, y1) = self.p[i - 1], self.p[i]
        return x0 + (x1 - x0) * u, y0 + (y1 - y0) * u


class Camera:
    """臨界阻尼彈簧：放大、縮回、跟著游標走都不會晃，也不會突然停。"""

    def __init__(self):
        self.z, self.vz = 1.0, 0.0
        self.c = np.array([APP_W / 2, APP_H / 2], float)
        self.vc = np.zeros(2)

    def step(self, dt: float, target_z: float, target_c: np.ndarray) -> None:
        for _ in range(4):
            h = dt / 4
            wz, wc = 2 * math.pi * 1.4, 2 * math.pi * 1.3
            self.vz += (wz * wz * (target_z - self.z) - 2 * wz * self.vz) * h
            self.z += self.vz * h
            self.vc += (wc * wc * (target_c - self.c) - 2 * wc * self.vc) * h
            self.c += self.vc * h
        # 彈簧會無限接近目標：最後不到半個像素的漂移看不出來，卻讓整張畫面每格都在變，動圖會大很多。到了就停住。
        if abs(target_z - self.z) < 0.003 and abs(self.vz) < 0.02:
            self.z, self.vz = target_z, 0.0
        if np.abs(target_c - self.c).max() < 0.5 and np.abs(self.vc).max() < 4:
            self.c, self.vc = np.array(target_c, float), np.zeros(2)


def clamp_center(c: np.ndarray, z: float) -> np.ndarray:
    """放大時鏡頭不要跑出視窗太多：最多露出 36 個介面像素的桌布。"""
    margin = 36
    out = c.copy()
    for axis, (size, out_size) in enumerate([(APP_W, OUT_W), (APP_H, OUT_H)]):
        half = out_size / 2 / (S0 * z)
        lo, hi = -margin + half, size + margin - half
        out[axis] = size / 2 if lo > hi else min(max(c[axis], lo), hi)
    return out


def render() -> None:
    meta = json.loads((CAPTURE / "tour" / "capture.json").read_text())
    frames = meta["frames"]
    frame_t = [f[0] for f in frames]
    track = Track(meta["moves"])
    clicks = meta["clicks"]
    zooms = meta["zooms"]
    t_start = meta["moves"][0][0] + 0.15
    t_end = max(frame_t[-1], meta["moves"][-1][0]) + 0.2
    total = int((t_end - t_start) * FPS)
    print(f"  合成 {total / FPS:.1f} 秒、{total} 格（{OUT_W}×{OUT_H} @ {FPS}fps）")

    scene = Scene()
    sprite, sprite_scale = cursor_sprite()
    camera = Camera()
    win_px = scene.to_px(0, 0)

    @lru_cache(maxsize=4)
    def window_frame(index: int) -> Image.Image:
        shot = Image.open(CAPTURE / "tour" / "frames" / frames[index][1]).convert("RGBA")
        shot = shot.crop((0, 0, APP_W * K, APP_H * K))
        return Image.alpha_composite(shot, scene.chrome)

    @lru_cache(maxsize=2)
    def composed(index: int) -> Image.Image:
        img = scene.background.copy()
        img.paste(window_frame(index), win_px, scene.mask)
        return img

    CLIPS.mkdir(parents=True, exist_ok=True)
    mp4 = CLIPS / "demo.mp4"
    encoder = subprocess.Popen(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{OUT_W}x{OUT_H}", "-r", str(FPS), "-i", "-",
         "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "19", "-preset", "slow", "-movflags", "+faststart", "-an", str(mp4)],
        stdin=subprocess.PIPE)
    webp_dir = Path(tempfile.mkdtemp(prefix="demo-webp-", dir=CAPTURE))
    webp_every = FPS / WEBP_FPS
    webp_files, next_webp = [], 0.0
    poster_at = int(1.0 * FPS)
    hero_end = meta.get("marks", {}).get("hero_end", float("inf"))
    first_webp = last_webp = None
    started = time.time()

    for n in range(total):
        t = t_start + n / FPS
        active = [z for z in zooms if z[0] <= t]
        target_z = active[-1][1] if active else 1.0
        focus = active[-1][2] if active else None
        cursor = track.at(t)
        target_c = np.array(focus if focus else (cursor if target_z > 1.01 else (APP_W / 2, APP_H / 2)), float)
        camera.step(1 / FPS, target_z, clamp_center(target_c, target_z))
        z = camera.z
        c = clamp_center(camera.c, z)

        index = max(0, bisect.bisect_right(frame_t, t) - 1)
        img = composed(index)
        half_w, half_h = OUT_W / 2 / (S0 * z), OUT_H / 2 / (S0 * z)
        box = ((c[0] - half_w - scene.x0) * K, (c[1] - half_h - scene.y0) * K,
               (c[0] + half_w - scene.x0) * K, (c[1] + half_h - scene.y0) * K)
        frame = img.resize((OUT_W, OUT_H), Image.LANCZOS, box=box).convert("RGBA")

        to_out = lambda x, y: ((x - c[0]) * S0 * z + OUT_W / 2, (y - c[1]) * S0 * z + OUT_H / 2)  # noqa: E731
        cx, cy = to_out(*cursor)
        # 點擊：波紋往外擴散，游標同時微微縮一下。
        press = 1.0
        for ct in clicks:
            age = t - ct
            if 0 <= age < 0.55:
                draw_ripple(frame, cx, cy, age / 0.55, S0 * z)
            if 0 <= age < 0.26:
                press = min(press, 1 - 0.16 * math.sin(math.pi * age / 0.26))
        draw_cursor(frame, sprite, sprite_scale, cx, cy, S0 * z * 1.15 * press)
        rgb = frame.convert("RGB")
        encoder.stdin.write(rgb.tobytes())
        if n == poster_at:
            rgb.resize((WEBP_W, WEBP_W * OUT_H // OUT_W), Image.LANCZOS).save(IMAGES / "demo-poster.png", optimize=True)
        if n >= next_webp and t <= hero_end:
            small = rgb.resize((WEBP_W, WEBP_W * OUT_H // OUT_W), Image.LANCZOS)
            first_webp = first_webp or small
            last_webp = small
            path = webp_dir / f"w{len(webp_files):05d}.png"
            small.save(path, compress_level=1)
            webp_files.append(path)
            next_webp += webp_every
        if n % (FPS * 5) == 0:
            print(f"    {n / FPS:4.1f} 秒（已花 {time.time() - started:.0f} 秒）", flush=True)

    encoder.stdin.close()
    encoder.wait()
    # 動圖循環時接回第一格：最後 0.4 秒淡回開頭，不要硬切。
    fade = int(WEBP_FPS * 0.4)
    for i in range(1, fade + 1):
        path = webp_dir / f"w{len(webp_files):05d}.png"
        Image.blend(last_webp, first_webp, i / fade).save(path, compress_level=1)
        webp_files.append(path)
    render_cards()
    webp = IMAGES / "demo.webp"
    encode_webp(webp_files, webp)
    for f in webp_files:
        f.unlink()
    webp_dir.rmdir()
    print(f"  {webp.relative_to(ROOT)}（{webp.stat().st_size // 1024} KB）、{mp4.relative_to(ROOT)}（{mp4.stat().st_size // 1024} KB）、"
          f"{(IMAGES / 'demo-poster.png').relative_to(ROOT)}")


def encode_webp(files: list[Path], out: Path) -> None:
    """把影格組成循環動圖：每格只重畫有變的矩形，整塊不透明蓋上去；完全沒變就延長上一格。
    不用 img2webp：它會沿用前一格「差不多」的像素，檔案壓小時深色介面會留下一塊塊殘影。"""
    steps, prev = [], None  # [影格, 變動的矩形, 毫秒]
    for i, path in enumerate(files):
        duration = round((i + 1) * 1000 / WEBP_FPS) - round(i * 1000 / WEBP_FPS)
        img = Image.open(path).convert("RGB")
        box = ImageChops.difference(img, prev).getbbox() if prev else (0, 0, *img.size)
        prev = img
        if box is None:
            steps[-1][2] += duration
        else:
            steps.append([path, (box[0] // 2 * 2, box[1] // 2 * 2, box[2], box[3]), duration])  # WebP 的位移只能是偶數

    with tempfile.TemporaryDirectory(prefix="demo-webp-parts-") as tmp:
        def is_moving(n: int) -> bool:
            """這格和下一格都是大範圍重畫＝鏡頭正在移動，只停留 1/15 秒，畫質可以低一點。"""
            large = [(x1 - x0) * (y1 - y0) > 0.5 * prev.width * prev.height for _, (x0, y0, x1, y1), _ in steps[n:n + 2]]
            return n > 0 and len(large) == 2 and all(large)

        def encode(item) -> Path:
            n, (path, (x0, y0, x1, y1), _) = item
            quality = WEBP_MOTION_QUALITY if is_moving(n) else WEBP_QUALITY
            part = Path(tmp) / f"{n:05d}.webp"
            subprocess.run(["cwebp", "-quiet", "-q", str(quality), "-m", "6", "-sharp_yuv", "-crop", str(x0), str(y0), str(x1 - x0), str(y1 - y0),
                            str(path), "-o", str(part)], check=True)
            return part

        with ThreadPoolExecutor(max_workers=4) as pool:
            parts = list(pool.map(encode, enumerate(steps)))
        frames = []
        for part, (_, (x0, y0, *_rest), duration) in zip(parts, steps):
            frames += ["-frame", str(part), f"+{duration}+{x0}+{y0}+0-b"]
        subprocess.run(["webpmux", *frames, "-loop", "0", "-o", str(out)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def render_cards() -> None:
    """功能小卡：從放大字級的那次錄影截出畫面的一塊，置中放在同尺寸的桌布上，README 的功能表格用。"""
    canvas = Image.fromarray(wallpaper(CARD_W, CARD_H)).convert("RGBA")
    folder = CAPTURE / "cards"
    meta = json.loads((folder / "capture.json").read_text())
    frame_t = [f[0] for f in meta["frames"]]
    for card in meta.get("cards", []):
        index = max(0, bisect.bisect_right(frame_t, card["t"]) - 1)
        shot = Image.open(folder / "frames" / meta["frames"][index][1]).convert("RGB")
        x0, y0, x1, y1 = (round(v * K) for v in card["box"])
        crop = shot.crop((x0, y0, x1, y1))
        scale = min(CARD_SCALE / K, (CARD_W - 2 * CARD_MARGIN) / crop.width, (CARD_H - 2 * CARD_MARGIN) / crop.height)
        img = crop.resize((round(crop.width * scale), round(crop.height * scale)), Image.LANCZOS).convert("RGBA")
        mask = rounded_mask(img.width, img.height, 24)  # 比 App 對話框的圓角（16px × 1.4）略大，角落才不會露出背景
        at = ((CARD_W - img.width) // 2, (CARD_H - img.height) // 2)
        shadow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
        shadow.paste((0, 0, 0, 130), (at[0], at[1] + 8), mask)
        framed = Image.alpha_composite(canvas, shadow.filter(ImageFilter.GaussianBlur(16)))
        framed.paste(img, at, mask)
        framed.putalpha(rounded_mask(CARD_W, CARD_H, 24))
        img = framed
        out = IMAGES / f"{card['name']}.webp"
        img.save(out, quality=88, method=6)
        print(f"  {out.relative_to(ROOT)}（{img.width}×{img.height}，{out.stat().st_size // 1024} KB）")


def draw_ripple(frame: Image.Image, x: float, y: float, u: float, scale: float) -> None:
    ss = 4
    radius = (5 + 24 * (1 - (1 - u) ** 3)) * scale
    alpha = int(150 * (1 - u) ** 1.4)
    size = int(radius * 2 + 8)
    patch = Image.new("RGBA", (size * ss, size * ss), (0, 0, 0, 0))
    d = ImageDraw.Draw(patch)
    r = radius * ss
    mid = size * ss / 2
    d.ellipse((mid - r, mid - r, mid + r, mid + r), fill=(255, 255, 255, alpha // 5), outline=(255, 255, 255, alpha), width=max(2, int(2.2 * scale * ss)))
    patch = patch.resize((size, size), Image.LANCZOS)
    frame.alpha_composite(patch, (int(round(x - size / 2)), int(round(y - size / 2))))


def draw_cursor(frame: Image.Image, sprite: Image.Image, sprite_scale: float, x: float, y: float, scale: float) -> None:
    """游標熱點在箭頭尖端（svg 的 (1,1)，含 3 像素的留白）。用小數位移貼上，移動時才不會一格一格跳。"""
    factor = scale / sprite_scale
    w, h = max(1, int(sprite.width * factor)), max(1, int(sprite.height * factor))
    small = sprite.resize((w, h), Image.LANCZOS)
    hot_x, hot_y = 4 * scale, 4 * scale
    px, py = x - hot_x, y - hot_y
    ix, iy = math.floor(px), math.floor(py)
    fx, fy = px - ix, py - iy
    padded = Image.new("RGBA", (w + 2, h + 2), (0, 0, 0, 0))
    padded.paste(small, (1, 1))
    shifted = padded.transform(padded.size, Image.AFFINE, (1, 0, -fx, 0, 1, -fy), resample=Image.BICUBIC)
    frame.alpha_composite(shifted, (ix - 1, iy - 1)) if ix >= 1 and iy >= 1 else None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--skip-build", action="store_true", help="直接用現有的 desktop/dist/qa.html")
    parser.add_argument("--render-only", action="store_true", help="不重錄，用上次錄到的畫面重新合成")
    args = parser.parse_args()
    for tool in ("ffmpeg", "cwebp", "webpmux"):
        if not shutil.which(tool):
            parser.error(f"需要 {tool}")
    if not args.render_only:
        if not args.skip_build:
            media.build()
        if not (DIST / "qa.html").exists():
            parser.error("找不到 desktop/dist/qa.html，先拿掉 --skip-build 跑一次")
        capture("tour")
        capture("cards", text_size=CARD_TEXT_SIZE)
    elif not (CAPTURE / "tour" / "capture.json").exists():
        parser.error("還沒有錄過，先拿掉 --render-only")
    render()
    return 0


if __name__ == "__main__":
    sys.exit(main())
