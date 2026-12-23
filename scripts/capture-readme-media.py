#!/usr/bin/env python3
"""重拍 README 截圖與介面短片（全部是 QA 頁的合成資料，不碰 ~/.shuotype、不出聲、不需要 App）。

    python3 scripts/capture-readme-media.py            # 先建前端與 QA 頁，再拍全部
    python3 scripts/capture-readme-media.py --skip-build --only home,clip-add-service

需求：`pip install playwright`、本機有 Google Chrome（用 channel="chrome"，不另外下載瀏覽器）、
ffmpeg（短片轉 GIF／MP4）。輸出：docs/images/*.png、docs/images/clips/*.{gif,mp4}。

能拍的只有主視窗介面。錄音膠囊、選單列、真的貼進別的 App 這些畫面不在網頁裡，只能在真機錄。
"""

from __future__ import annotations

import argparse
import functools
import http.server
import os
import shutil
import signal
import socketserver
import subprocess
import sys
import tempfile
import time
import threading
from pathlib import Path

from playwright.sync_api import Page, sync_playwright

ROOT = Path(__file__).resolve().parent.parent
DESKTOP = ROOT / "desktop"
DIST = DESKTOP / "dist"
IMAGES = ROOT / "docs" / "images"
CLIPS = IMAGES / "clips"
VIEWPORT = {"width": 1080, "height": 750}

# 影片裡看不到系統游標，畫一個圓點跟著滑鼠走，觀眾才知道點了哪裡。
CURSOR_JS = """
(() => {
  if (window.__fakeCursor) return;
  const dot = document.createElement('div');
  dot.style.cssText = 'position:fixed;left:0;top:0;width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;'
    + 'background:rgba(255,255,255,.85);box-shadow:0 0 0 2px rgba(0,0,0,.35);pointer-events:none;z-index:2147483647;'
    + 'transition:transform .12s ease;transform:translate(-100px,-100px)';
  let x = -100, y = -100;
  addEventListener('mousemove', (e) => { x = e.clientX; y = e.clientY; dot.style.transform = `translate(${x}px,${y}px)`; }, true);
  addEventListener('mousedown', () => { dot.style.transform = `translate(${x}px,${y}px) scale(.7)`; }, true);
  addEventListener('mouseup', () => { dot.style.transform = `translate(${x}px,${y}px)`; }, true);
  const mount = () => document.body ? document.body.appendChild(dot) : requestAnimationFrame(mount);
  mount();
  window.__fakeCursor = dot;
})();
"""


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):  # noqa: D401 - 不要每個請求都印一行
        pass


def serve(directory: Path) -> tuple[socketserver.TCPServer, int]:
    server = socketserver.TCPServer(("127.0.0.1", 0), functools.partial(QuietHandler, directory=str(directory)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, server.server_address[1]


def build() -> None:
    subprocess.run(["npm", "run", "build:web"], cwd=DESKTOP, check=True)
    subprocess.run(["node", "scripts/prepare-ui-qa.mjs"], cwd=DESKTOP, check=True)


def click_text(page: Page, text: str, *, exact: bool = True, pause: int = 600) -> None:
    target = page.get_by_role("button", name=text, exact=exact).first
    if not target.count():
        target = page.get_by_text(text, exact=exact).first
    target.click(timeout=5000)
    page.wait_for_timeout(pause)


def glide_click(page: Page, locator, pause: int = 700) -> None:
    """影片用：游標滑過去再點，避免畫面瞬移。"""
    box = locator.bounding_box()
    if not box:
        raise RuntimeError("目標不在畫面上")
    page.mouse.move(box["x"] + box["width"] / 2, box["y"] + box["height"] / 2, steps=25)
    page.wait_for_timeout(250)
    locator.click()
    page.wait_for_timeout(pause)


def button(page: Page, name: str):
    loc = page.get_by_role("button", name=name, exact=True).first
    return loc if loc.count() else page.get_by_text(name, exact=True).first


# ── 截圖 ────────────────────────────────────────────────────────────────

def shot_home(page: Page) -> None:
    pass


def shot_onboarding(page: Page) -> None:
    pass


def shot_stt_services(page: Page) -> None:
    click_text(page, "設定")
    click_text(page, "辨識與 AI 整理")


def shot_add_service(page: Page) -> None:
    shot_stt_services(page)
    click_text(page, "加入雲端服務")
    click_text(page, "Groq")


def shot_history(page: Page) -> None:
    click_text(page, "歷史紀錄")
    row = page.locator("article.history-entry").filter(has_text="先不要合併那個 PR").first
    row.click()
    page.wait_for_timeout(400)
    row.get_by_role("button", name="詳細資料").click()
    page.wait_for_timeout(600)


def shot_dictionary(page: Page) -> None:
    click_text(page, "字典")


SHOTS = {
    "home": ("readme-home", shot_home),
    "onboarding-services": ("new-8gb", shot_onboarding),
    "stt-services": ("stt-services", shot_stt_services),
    "add-cloud-service": ("provider-guide", shot_add_service),
    "history": ("readme-history", shot_history),
    "dictionary": ("readme-dict", shot_dictionary),
}
# 下半部空白的畫面只截上面這段（CSS 像素高度）。
SHOT_HEIGHT = {"dictionary": 390}


# ── 短片（每段 10 秒內）────────────────────────────────────────────────

def clip_add_service(page: Page) -> None:
    page.wait_for_timeout(800)
    glide_click(page, button(page, "設定"))
    glide_click(page, button(page, "辨識與 AI 整理"))
    glide_click(page, button(page, "加入雲端服務"), pause=900)
    glide_click(page, page.get_by_text("Groq", exact=True).first, pause=2200)
    glide_click(page, page.get_by_text("Deepgram", exact=True).first, pause=2200)


def clip_history(page: Page) -> None:
    page.wait_for_timeout(800)
    glide_click(page, button(page, "歷史紀錄"), pause=1000)
    row = page.locator("article.history-entry").filter(has_text="先不要合併那個 PR").first
    glide_click(page, row, pause=700)
    glide_click(page, row.get_by_role("button", name="詳細資料"), pause=3000)


def clip_dictionary(page: Page) -> None:
    page.wait_for_timeout(800)
    glide_click(page, button(page, "字典"), pause=900)
    glide_click(page, button(page, "新增詞…"), pause=800)
    field = page.locator("dialog input, [role=dialog] input").first
    glide_click(page, field, pause=200)
    field.type("Kubernetes", delay=90)
    page.wait_for_timeout(500)
    glide_click(page, button(page, "儲存"), pause=1800)


CLIPS_SPEC = {
    "clip-add-service": ("provider-guide", clip_add_service),
    "clip-history": ("readme-history", clip_history),
    "clip-dictionary": ("readme-dict", clip_dictionary),
}


class Screencast:
    """用 Chrome 的 CDP screencast 抓影格（不需要 Playwright 自帶的錄影 ffmpeg），之後照時間戳組成影片。"""

    def __init__(self, context, page: Page, folder: Path):
        self.folder, self.frames = folder, []
        self.cdp = context.new_cdp_session(page)
        # screencast 照真實視窗截圖，不看 Playwright 的 viewport 模擬：把視窗內容區調成剛好 VIEWPORT 大小。
        window = self.cdp.send("Browser.getWindowForTarget")
        inner = page.evaluate("[innerWidth, innerHeight]")
        bounds = self.cdp.send("Browser.getWindowBounds", {"windowId": window["windowId"]})["bounds"]
        self.cdp.send("Browser.setWindowBounds", {"windowId": window["windowId"], "bounds": {
            "width": bounds["width"] + VIEWPORT["width"] - inner[0], "height": bounds["height"] + VIEWPORT["height"] - inner[1]}})
        page.wait_for_timeout(300)
        self.cdp.on("Page.screencastFrame", self._frame)
        self.cdp.send("Page.startScreencast", {"format": "png", "everyNthFrame": 1, "maxWidth": 4000, "maxHeight": 4000})

    def _frame(self, params) -> None:
        path = self.folder / f"f{len(self.frames):05d}.png"
        path.write_bytes(__import__("base64").b64decode(params["data"]))
        self.frames.append((params["metadata"]["timestamp"], path))
        self.cdp.send("Page.screencastFrameAck", {"sessionId": params["sessionId"]})

    def stop(self, tail: float = 0.8) -> Path:
        self.cdp.send("Page.stopScreencast")
        if not self.frames:
            raise RuntimeError("沒有抓到任何影格")
        concat = self.folder / "frames.txt"
        lines = []
        for (ts, path), nxt in zip(self.frames, [*self.frames[1:], None]):
            # 畫面沒變時 Chrome 不送新影格，所以一格的停留時間就是到下一格的間隔；
            # 偶爾瀏覽器會停頓幾分鐘，上限 1.5 秒，免得停頓被錄進片子。
            duration = min(nxt[0] - ts, 1.5) if nxt else tail
            lines += [f"file '{path.name}'", f"duration {max(duration, 0.01):.3f}"]
        lines.append(f"file '{self.frames[-1][1].name}'")
        concat.write_text("\n".join(lines) + "\n")
        return concat


def to_gif_and_mp4(concat: Path, name: str) -> None:
    CLIPS.mkdir(parents=True, exist_ok=True)
    gif, mp4 = CLIPS / f"{name}.gif", CLIPS / f"{name}.mp4"
    common = ["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i", str(concat)]
    # 以 2 倍解析度錄（剪輯時放大局部也清楚）；萬一視窗沒調準，裁回 VIEWPORT。
    crop = f"crop={VIEWPORT['width'] * 2}:{VIEWPORT['height'] * 2}:0:0"
    subprocess.run(common + ["-vf", crop + ",fps=12,scale=900:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=bayer:bayer_scale=4", str(gif)], check=True)
    subprocess.run(common + ["-vf", crop + ",fps=30", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "24", "-movflags", "+faststart", "-an", str(mp4)], check=True)
    print(f"  {gif.relative_to(ROOT)}（{gif.stat().st_size // 1024} KB）、{mp4.relative_to(ROOT)}（{mp4.stat().st_size // 1024} KB）")


def run_clip_in_child(name: str, attempts: int = 3, timeout: int = 240) -> None:
    """每段短片在獨立的子程序錄。headless Chrome 開 2 倍像素時，關閉瀏覽器偶爾會卡住；
    子程序逾時就砍掉重來，檔案已經寫好就直接收下。"""
    mp4 = CLIPS / f"{name}.mp4"
    for attempt in range(1, attempts + 1):
        started = time.time()
        # 自成一個程序群組，逾時時連同 Playwright 驅動與 Chrome 一起收掉。
        proc = subprocess.Popen([sys.executable, __file__, "--skip-build", "--only", name, "--clip-child"], start_new_session=True)
        try:
            if proc.wait(timeout=timeout) == 0:
                return
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            if mp4.exists() and mp4.stat().st_mtime >= started and (CLIPS / f"{name}.gif").stat().st_mtime >= started:
                return
        print(f"  {name}：第 {attempt} 次沒有完成，重試", file=sys.stderr)
    raise RuntimeError(f"{name} 錄了 {attempts} 次都沒完成")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--skip-build", action="store_true", help="直接用現有的 desktop/dist/qa.html")
    parser.add_argument("--only", default="", help="逗號分隔，例如 home,clip-history")
    parser.add_argument("--clip-child", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    only = {item for item in args.only.split(",") if item}
    unknown = only - set(SHOTS) - set(CLIPS_SPEC)
    if unknown:
        parser.error(f"不認得：{', '.join(sorted(unknown))}；可用：{', '.join([*SHOTS, *CLIPS_SPEC])}")
    if not shutil.which("ffmpeg") and (not only or only & set(CLIPS_SPEC)):
        parser.error("要拍短片需要 ffmpeg（brew install ffmpeg）")

    if not args.skip_build:
        build()
    if not (DIST / "qa.html").exists():
        parser.error("找不到 desktop/dist/qa.html，先拿掉 --skip-build 跑一次")

    server, port = serve(DIST)
    base = f"http://127.0.0.1:{port}/qa.html?scenario="
    IMAGES.mkdir(parents=True, exist_ok=True)
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(channel="chrome")
            for name, (scenario, action) in SHOTS.items():
                if args.clip_child or (only and name not in only):
                    continue
                page = browser.new_page(viewport=VIEWPORT, device_scale_factor=2)
                page.goto(base + scenario)
                page.wait_for_timeout(1200)
                action(page)
                out = IMAGES / f"{name}.png"
                height = SHOT_HEIGHT.get(name)
                page.screenshot(path=str(out), clip={"x": 0, "y": 0, "width": VIEWPORT["width"], "height": height} if height else None)
                page.close()
                print(f"  {out.relative_to(ROOT)}")
            # 短片要真的 2 倍像素：screencast 不吃 Playwright 的 device_scale_factor 模擬，只能叫 Chrome 本身用 2 倍。
            clip_browser = p.chromium.launch(channel="chrome", args=["--force-device-scale-factor=2", f"--window-size={VIEWPORT['width']},{VIEWPORT['height']}"]) if args.clip_child else None
            for name, (scenario, action) in CLIPS_SPEC.items():
                if only and name not in only:
                    continue
                if not args.clip_child:
                    run_clip_in_child(name)
                    continue
                with tempfile.TemporaryDirectory() as tmp:
                    context = clip_browser.new_context(no_viewport=True)
                    context.add_init_script(CURSOR_JS)
                    page = context.new_page()
                    page.goto(base + scenario)
                    page.wait_for_timeout(1000)
                    cast = Screencast(context, page, Path(tmp))
                    action(page)
                    page.wait_for_timeout(500)
                    concat = cast.stop()
                    to_gif_and_mp4(concat, name)
                    context.close()
            if clip_browser:
                clip_browser.close()
            browser.close()
    finally:
        server.shutdown()
    return 0


if __name__ == "__main__":
    sys.exit(main())
