import { readFile, writeFile, mkdtemp, mkdir, rm } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Compile only the real capsule views. Never run the app entry point, menu,
// socket, audio, personal-data readers, or order a window onto the screen.
export async function auditCapsule(outputDir) {
  const original = await readFile(new URL('../../prototype/mic_indicator.swift', import.meta.url), 'utf8');
  const rust = await readFile(new URL('../src-tauri/src/microphone_hint.rs', import.meta.url), 'utf8');
  const copy = rust.match(/format!\("([^"]+)"\)/)[1];
  let source = original.slice(0, original.indexOf('// Menu Bar'));
  source = source.replace(/let SHUOTYPE_DIR[^\n]*\nlet HISTORY_PATH[^\n]*\n/, '');
  source = source.replace(/private func playSound\(_ path: String\) \{[\s\S]*?\n\}/, 'private func playSound(_ path: String) {}');
  const showStart = source.indexOf('    private func showPanel()');
  const showEnd = source.indexOf('    private func animateHide(', showStart);
  source = source.slice(0, showStart) + '    private func showPanel() { ensurePanel(); positionBottom() }\n\n' + source.slice(showEnd);
  // Static captures control state explicitly; wall-clock timers must not race PNG rendering.
  source = source.replace(/    private func scheduleHide\([\s\S]*?\n    }/, '    private func scheduleHide(after delay: TimeInterval, expected: IndicatorState) {}');
  source = source.replace(/    private func startFrameTimer\([\s\S]*?\n    }/, '    private func startFrameTimer(interval: TimeInterval = 1.0 / 60.0) {}');
  source = source.replace('NSScreen.main?.visibleFrame.width ?? 800', 'auditFrame.width');
  source = source.replace('let frame = NSScreen.main?.visibleFrame', 'let frame = Optional(auditFrame)');
  source = source.replaceAll('ofSize: 13,', 'ofSize: 13 * auditTextScale,');
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-capsule-audit-'));
  if (outputDir) await mkdir(outputDir, { recursive: true });
  const harness = `
var auditFrame = NSRect(x: 0, y: 0, width: 988, height: 685)
var auditTextScale: CGFloat = 1
${source}
extension IndicatorWindow {
    func capture(_ name: String, buttons expectedButtons: Int, text expectedText: String? = nil, mode expectedMode: String? = nil) throws {
        stopFrameTimer()
        let content = contentView!
        let root = rootView!
        let buttons = content.subviews.compactMap { $0 as? PillButton }
        let allLabels = content.subviews.compactMap { $0 as? NSTextField }
        let modeLabels = allLabels.filter { $0.stringValue == expectedMode }
        let labels = allLabels.filter { $0.stringValue != expectedMode }
        assert(buttons.count == expectedButtons, "\\(name): expected \\(expectedButtons) buttons, got \\(buttons.count), state \\(state)")
        assert(labels.count == (expectedText == nil ? 0 : 1), "\\(name): unexpected labels")
        assert(modeLabels.count == (expectedMode == nil ? 0 : 1), "\\(name): unexpected mode label")
        assert(feedback.modeLabel == expectedMode)
        if let mode = modeLabels.first {
            assert(barLayers.first!.frame.minX - mode.frame.maxX >= 11.5)
            assert(mode.frame.minX >= (buttons.first?.frame.maxX ?? 8) + 8)
            assert(mode.cell!.cellSize.width <= mode.frame.width)
            assert(mode.accessibilityLabel() == mode.stringValue)
        }
        if state == .cancelled { assert(feedback.countdown == nil && microphoneHint == nil) }
        if let text = expectedText { assert(labels[0].stringValue == text) }
        let width = content.bounds.width
        var gap: CGFloat = 0
        if !buttons.isEmpty {
            assert(buttons[0].frame.minX == 7)
            assert(width - buttons[1].frame.maxX == 7)
            for (index, button) in buttons.enumerated() {
                button.updateTrackingAreas()
                button.updateTrackingAreas()
                assert(button.trackingAreas.count == 1)
                assert(button.accessibilityRole() == .button)
                assert(button.accessibilityLabel() == (index == 0 ? "取消" : "完成"))
                assert(!button.acceptsFirstResponder)
            }
            if let label = labels.first {
                gap = buttons[1].frame.minX - label.frame.maxX
                assert(gap >= 8)
                assert(label.frame.minX - barLayers.last!.frame.maxX >= 8)
                assert(!label.frame.intersects(buttons[1].frame))
            }
        }
        if let label = labels.first, feedback.countdown == nil {
            assert(width <= auditFrame.width - 32)
            assert(label.lineBreakMode == .byTruncatingTail)
            assert(label.accessibilityLabel() == label.stringValue)
        }
        let center = panel!.frame.minX + root.frame.midX
        assert(abs(center - auditFrame.midX) < 0.01)
        assert(!panel!.isVisible)
        var hover: [CGFloat] = []
        if let button = buttons.first, name.hasSuffix("handsfree") {
            // Direct view callbacks, no event is posted or sent to the system.
            let event = NSEvent()
            hover.append(button.alphaValue)
            button.mouseEntered(with: event); hover.append(button.alphaValue)
            button.mouseDown(with: event); hover.append(button.alphaValue)
            button.mouseExited(with: event); hover.append(button.alphaValue)
            button.mouseUp(with: event); hover.append(button.alphaValue)
            assert(hover == [0.9, 1, 0.6, 0.6, 0.9])
            var actions: [String] = []
            onButton = { actions.append($0) }
            assert(buttons[0].accessibilityPerformPress())
            assert(buttons[1].accessibilityPerformPress())
            assert(actions == ["cancel 41", "done 41"])
            onButton = nil
        }
        let container = panel!.contentView!
        container.layoutSubtreeIfNeeded()
        container.displayIfNeeded()
        CATransaction.flush()
        if let output = ProcessInfo.processInfo.environment["SHUOTYPE_CAPSULE_QA_DIR"] {
            let rep = container.bitmapImageRepForCachingDisplay(in: container.bounds)!
            container.cacheDisplay(in: container.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])!.write(to:
                URL(fileURLWithPath: output).appendingPathComponent(name + ".png"))
        }
        let result: [String: Any] = ["name": name, "width": width,
            "centerError": abs(center - auditFrame.midX), "panelVisible": panel!.isVisible,
            "buttonInsets": buttons.isEmpty ? [] : [buttons[0].frame.minX, width - buttons[1].frame.maxX],
            "buttonRoles": buttons.map { $0.accessibilityRole()!.rawValue },
            "buttonLabels": buttons.map { $0.accessibilityLabel()! },
            "buttonAlpha": buttons.map { $0.alphaValue },
            "trackingAreas": buttons.map { $0.trackingAreas.count }, "hoverAlpha": hover,
            "textButtonGap": gap, "labelCount": labels.count,
            "text": labels.first?.stringValue ?? "", "textWidth": labels.first?.frame.width ?? 0,
            "glyphWidth": labels.first.map { ($0.stringValue as NSString).size(withAttributes: [.font: $0.font!]).width } ?? 0,
            "countdown": feedback.countdown ?? "", "microphoneHint": microphoneHint ?? "",
            "mode": feedback.modeLabel ?? "", "stage": shownStage ?? ""]
        print(String(data: try JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]), encoding: .utf8)!)
        fflush(stdout)
    }
    func checkHidden() {
        assert(state == .hidden && feedback.countdown == nil && microphoneHint == nil)
        assert(countdownLabel == nil && contentView == nil)
        assert(panel!.contentView!.subviews.first!.frame.width == PILL_W)
    }
    /// frameTick 在 audit 裡停用；直接畫出處理滿 3 秒後的樣子。
    func renderVisibleStage(now: Double) {
        buildProcessing(stage: feedback.visibleStage(now: now))
        positionBottom()
    }
    func hoverFirstButton(_ hovered: Bool) {
        let button = contentView!.subviews.compactMap { $0 as? PillButton }.first!
        if hovered { button.mouseEntered(with: NSEvent()) }
        else { button.mouseExited(with: NSEvent()) }
    }
    func cleanup() { stopFrameTimer(); autoHideItem?.cancel(); microphoneHintItem?.cancel(); panel?.close() }
}
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
func pump() { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.002)) }
let i = IndicatorWindow()
for (w, h) in [(988, 685), (1080, 750), (1440, 900)] {
    auditFrame = NSRect(x: 0, y: 0, width: w, height: h)
    let prefix = "\\(w)x\\(h)-"
    let normal = ${JSON.stringify(copy.replace('{name}', 'MacBook Pro'))}
    let long = ${JSON.stringify(copy.replace('{name}', '長名稱麥克風測試'.repeat(18)))}
    auditTextScale = 1
    i.showRecording(session: "41"); pump(); i.showHandsfree(); pump()
    try i.capture(prefix + "handsfree", buttons: 2)
    i.hoverFirstButton(true)
    try i.capture(prefix + "handsfree-hover", buttons: 2)
    i.hoverFirstButton(false)
    i.showMicrophoneHint(session: "41", text: normal); pump()
    try i.capture(prefix + "mic-hint", buttons: 2, text: normal)
    i.showCountdown("00:59"); pump()
    try i.capture(prefix + "countdown", buttons: 2, text: "00:59")
    i.showCancelled(); pump()
    try i.capture(prefix + "cancel-countdown", buttons: 0)
    i.showRecording(session: "41"); pump(); i.showHandsfree(); pump()
    i.showMicrophoneHint(session: "41", text: long); pump()
    try i.capture(prefix + "mic-hint-long", buttons: 2, text: long)
    i.showCancelled(); pump()
    try i.capture(prefix + "cancel-mic-hint", buttons: 0)
    i.hide(); pump(); i.checkHidden()
    i.showRecording(session: "42"); pump(); i.showHandsfree(); pump()
    i.showMicrophoneHint(session: "41", text: normal); pump()
    try i.capture(prefix + "next-session", buttons: 2)
    // Hide directly from each expanded state, then show again.
    for text in [normal, "00:59"] {
        i.showRecording(session: "42"); pump(); i.showHandsfree(); pump()
        if text == "00:59" { i.showCountdown(text) }
        else { i.showMicrophoneHint(session: "42", text: text) }
        pump(); i.hide(); pump(); i.checkHidden()
        i.showRecording(session: "42"); pump(); i.showHandsfree(); pump()
        try i.capture(prefix + (text == "00:59" ? "after-hide-countdown" : "after-hide-mic"), buttons: 2)
    }
    auditTextScale = 2
    i.showMicrophoneHint(session: "42", text: normal); pump()
    try i.capture(prefix + "mic-hint-text200", buttons: 2, text: normal)
    auditTextScale = 1
    // Translate／rewrite mode label survives handsfree and countdown, never the next session.
    i.showRecording(session: "41"); pump(); i.showMode("→ 英文"); pump()
    try i.capture(prefix + "mode-recording", buttons: 0, mode: "→ 英文")
    i.showHandsfree(); pump()
    try i.capture(prefix + "handsfree-mode", buttons: 2, mode: "→ 英文")
    i.showCountdown("00:59"); pump()
    try i.capture(prefix + "mode-countdown", buttons: 2, text: "00:59", mode: "→ 英文")
    i.showProcessing(); pump(); i.showProcessingStage("翻譯中…"); pump()
    try i.capture(prefix + "stage-under-3s", buttons: 0)
    i.renderVisibleStage(now: CACurrentMediaTime() + 3)
    try i.capture(prefix + "stage-after-3s", buttons: 0, text: "翻譯中…")
    i.showProcessingWait(); pump()
    try i.capture(prefix + "stage-wait-wins", buttons: 0, text: "ShuoType 仍在處理你上次的轉錄")
    i.showRecording(session: "42"); pump()
    try i.capture(prefix + "mode-next-session", buttons: 0)
    i.hide(); pump(); i.checkHidden()
}
i.cleanup()
assert(app.windows.filter { $0.isVisible }.isEmpty)
`;
  try {
    await writeFile(join(dir, 'main.swift'), harness);
    execFileSync('swiftc', ['-module-cache-path', process.env.SWIFT_MODULECACHE_PATH || join(dir, 'modules'), join(dir, 'main.swift'), '-o', join(dir, 'audit')], { encoding: 'utf8' });
    const stdout = execFileSync(join(dir, 'audit'), ['--quiet', '--buttons'], {
      encoding: 'utf8', env: { ...process.env, ...(outputDir ? { SHUOTYPE_CAPSULE_QA_DIR: resolve(outputDir) } : {}) },
    });
    const results = stdout.trim().split('\n').map((line) => JSON.parse(line));
    if (outputDir) {
      await writeFile(join(outputDir, 'metrics.json'), JSON.stringify(results, null, 2));
      const panels = results.map((state) => `<section data-state="${state.name}">
        <h2>${state.name}</h2><p>寬 ${state.width}pt · 置中誤差 ${state.centerError}pt · 兩端 ${state.buttonInsets.join('/')}pt · 文字到按鈕 ${state.textButtonGap}pt</p>
        <div class="image"><img src="${state.name}.png" alt="${state.name}"></div>
        <p>文字 ${state.labelCount} 列 · 按鈕 ${state.buttonRoles.length} 個 · alpha ${state.buttonAlpha.join('/')} · tracking ${state.trackingAreas.join('/')}</p>
      </section>`).join('\n');
      await writeFile(join(outputDir, 'index.html'), `<!doctype html><html lang="zh-Hant"><meta charset="utf-8">
        <title>ShuoType capsule C01/C04–C07 QA</title><link rel="icon" href="data:,">
        <style>body{margin:24px;background:#232020;color:#f2f1f0;font:15px system-ui}h1{font-size:24px}h2{font-size:16px}p{color:#cbc7c5}section{margin:24px 0;padding:16px;border:1px solid #57504e;border-radius:16px}.image{display:flex;justify-content:center;background:#ddd9d5;border-radius:12px;padding:12px}img{max-width:100%;height:auto;object-fit:contain}</style>
        <h1>Capsule：C01、C04、C05、C06、C07</h1>
        <p>以下是原生 Swift 離屏截圖與 AppKit pt 量測；瀏覽器只展示結果。${results.length} 狀態，所有原生 panelVisible=false。未啟動 ShuoType，未驗收真實游標、VoiceOver、焦點或動畫。</p>
        <p><a href="metrics.json">完整量測 JSON</a></p>${panels}</html>`);
    }
    return results;
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const results = await auditCapsule(process.argv[2]);
  console.log(`Verified ${results.length} offscreen capsule states; visible windows: 0`);
}
