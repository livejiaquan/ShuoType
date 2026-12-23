import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Compile the presentation model and offscreen waveform view only. No app,
// window, entry point, socket, personal data, microphone or sound is started.
test('capsule feedback expires safely and countdown text fits the native view', { skip: process.platform !== 'darwin' }, async () => {
  const source = await readFile(new URL('../../prototype/mic_indicator.swift', import.meta.url), 'utf8');
  const start = source.indexOf('private enum IndicatorState');
  const end = source.indexOf('// Indicator\n');
  assert.ok(start >= 0 && end > start);
  const constantsStart = source.indexOf('private let PILL_W:');
  const constantsEnd = source.indexOf('private var soundPlayers:');
  const waveformStart = source.indexOf('    private func buildWaveform(');
  const waveformEnd = source.indexOf('    private func buildProcessing(');
  const processingEnd = source.indexOf('    private func buildIcon(');
  const waitStart = source.indexOf('            let label = NSTextField', source.indexOf('    func showProcessingWait()'));
  const waitEnd = source.indexOf('            self.showPanel()', waitStart);
  assert.ok(constantsStart >= 0 && constantsEnd > constantsStart);
  assert.ok(waveformStart >= 0 && waveformEnd > waveformStart);
  assert.ok(processingEnd > waveformEnd && waitEnd > waitStart);
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-capsule-feedback-'));
  try {
    const harness = `import Cocoa
${source.slice(constantsStart, constantsEnd)}
${source.slice(start, end)}
private var feedback = IndicatorFeedback()
assert(IndicatorFeedback.waitText == "ShuoType 仍在處理你上次的轉錄")
assert(!feedback.showWait(now: 0))
feedback.begin(.processing)
assert(feedback.showWait(now: 10))
assert(!feedback.expireWait(now: 14.999))
assert(feedback.expireWait(now: 15))
assert(feedback.state == .processing)
assert(feedback.showWait(now: 20))
assert(feedback.showWait(now: 24))
assert(!feedback.expireWait(now: 25))
assert(feedback.expireWait(now: 29))
for terminal in [IndicatorState.success, .cancelled, .error, .hidden] {
    feedback.begin(.processing)
    assert(feedback.showWait(now: 30))
    feedback.begin(terminal)
    assert(!feedback.expireWait(now: 40))
    assert(feedback.state == terminal)
    assert(!feedback.showWait(now: 41))
}
feedback.begin(.recording)
assert(feedback.showCountdown("01:00"))
feedback.begin(.handsfree)
assert(feedback.countdown == "01:00")
assert(feedback.showCountdown("00:59"))
assert(!feedback.showCountdown("invalid"))
assert(feedback.countdown == "00:59")
feedback.begin(.processing)
assert(feedback.countdown == nil)
assert(!feedback.showCountdown("00:58"))
feedback.begin(.recording)
assert(feedback.countdown == nil)
// Mode label: only while recording, kept into handsfree, cleared by anything else.
feedback.begin(.hidden)
assert(!feedback.showMode("→ 英文"))
feedback.begin(.recording)
assert(feedback.modeLabel == nil)
assert(!feedback.showMode(""))
assert(feedback.showMode("→ 英文"))
feedback.begin(.handsfree)
assert(feedback.modeLabel == "→ 英文")
feedback.begin(.processing)
assert(feedback.modeLabel == nil)
assert(!feedback.showMode("改寫"))
feedback.begin(.recording)
assert(feedback.modeLabel == nil)
// Processing stage: hidden for the first 3 seconds, wait text wins, terminal states clear it.
feedback.begin(.processing)
assert(feedback.setStage("辨識中…"))
assert(feedback.visibleStage(now: 1000) == nil, "no start time, no stage")
feedback.begin(.processing)
feedback.startProcessing(now: 100)
assert(feedback.visibleStage(now: 105) == nil, "no stage text yet")
assert(feedback.setStage("辨識中…"))
assert(feedback.visibleStage(now: 102.999) == nil)
assert(feedback.visibleStage(now: 103) == "辨識中…")
assert(feedback.setStage("整理中…"))
assert(feedback.visibleStage(now: 104) == "整理中…")
assert(feedback.showWait(now: 104))
assert(feedback.visibleStage(now: 105) == nil, "wait text has priority")
assert(feedback.expireWait(now: 109))
assert(feedback.visibleStage(now: 109) == "整理中…")
assert(!feedback.setStage(""))
for terminal in [IndicatorState.success, .cancelled, .error, .hidden, .card, .recording] {
    feedback.begin(.processing)
    feedback.startProcessing(now: 0)
    assert(feedback.setStage("辨識中…"))
    feedback.begin(terminal)
    assert(feedback.stage == nil && feedback.visibleStage(now: 10) == nil)
    assert(!feedback.setStage("整理中…"))
}
feedback.begin(.recording)
feedback.startProcessing(now: 0)
feedback.begin(.processing)
assert(feedback.visibleStage(now: 10) == nil)
private class WaveformFixture {
    var feedback = IndicatorFeedback()
    var contentView: NSView?
    var countdownLabel: NSTextField?
    var microphoneHint: String?
    var barLayers: [CALayer] = []
    var processingDots: [CALayer] = []
    var handsfreeDot: CALayer?
    var onButton: ((String) -> Void)?
    var recordingSession: String? = "42"
    var waveformOffset: CGFloat = 0
    var shownStage: String?
    static var defaultBackground: CGColor { CGColor(gray: 0, alpha: 0.75) }
    func prepareRoot(background: CGColor, width: CGFloat = PILL_W) {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: width, height: PILL_H))
        view.wantsLayer = true
        view.layer!.backgroundColor = background
        view.layer!.cornerRadius = PILL_CORNER
        view.layer!.borderWidth = 1
        view.layer!.borderColor = CGColor(gray: 1, alpha: 0.12)
        contentView = view
        barLayers.removeAll()
        processingDots.removeAll()
        handsfreeDot = nil
        countdownLabel = nil
    }
${source.slice(waveformStart, waveformEnd)}
${source.slice(waveformEnd, processingEnd)}
    func buildWait() {
${source.slice(waitStart, waitEnd)}
    }
    func snapshot(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["SHUOTYPE_CAPSULE_QA_DIR"] else { return }
        let view = contentView!
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil,
            pixelsWide: Int(view.frame.width * 2), pixelsHigh: Int(PILL_H * 2),
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        let context = NSGraphicsContext(bitmapImageRep: rep)!
        NSGraphicsContext.current = context
        context.cgContext.scaleBy(x: 2, y: 2)
        CATransaction.flush()
        view.layer!.render(in: context.cgContext)
        for case let label as NSTextField in view.subviews {
            label.cell!.draw(withFrame: label.frame, in: view)
        }
        NSGraphicsContext.restoreGraphicsState()
        try! rep.representation(using: .png, properties: [:])!.write(to:
            URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
    }
    func check() {
        for state in [IndicatorState.recording, .handsfree] {
            feedback.begin(.hidden)
            feedback.begin(state)
            buildWaveform(handsfree: state == .handsfree)
            snapshot(state == .handsfree ? "handsfree" : "recording")
            for text in ["01:00", "00:59", "00:01"] {
                assert(feedback.showCountdown(text))
                // Match showCountdown: create the view once, then only update text.
                if countdownLabel == nil { buildWaveform(handsfree: state == .handsfree) }
                countdownLabel!.stringValue = text
                let label = countdownLabel!
                assert(label.stringValue == text)
                assert(label.cell!.cellSize.width <= label.frame.width, "native text would clip")
                assert(label.cell!.cellSize.height <= label.frame.height)
                assert(contentView!.bounds.contains(label.frame))
                assert(contentView!.frame.width == (state == .handsfree && BUTTONS_ENABLED ? 202 : PILL_W + 40))
                assert(barLayers.count == NUM_BARS)
                snapshot((state == .handsfree ? "handsfree-" : "recording-") + text.replacingOccurrences(of: ":", with: "-"))
            }
        }
        if BUTTONS_ENABLED {
            recordingSession = "41"
            buildWaveform(handsfree: true)
            let buttons = contentView!.subviews.compactMap { $0 as? PillButton }
            assert(buttons.count == 2)
            recordingSession = "42"
            var events: [String] = []
            onButton = { events.append($0) }
            assert(buttons[0].accessibilityPerformPress())
            assert(buttons[1].accessibilityPerformPress())
            assert(events == ["cancel 41", "done 41"], "buttons retain their rendered session")
        }
        for state in [IndicatorState.recording, .handsfree] {
            for mode in ["→ 英文", "改寫", "→ 簡體中文"] {
                feedback.begin(.hidden)
                feedback.begin(state)
                assert(feedback.showMode(mode))
                for countdown in [nil, "00:59"] as [String?] {
                    if let countdown = countdown { assert(feedback.showCountdown(countdown)) }
                    buildWaveform(handsfree: state == .handsfree)
                    let labels = contentView!.subviews.compactMap { $0 as? NSTextField }
                    assert(labels.count == (countdown == nil ? 1 : 2))
                    let label = labels.last!
                    assert(label.stringValue == mode && label.accessibilityLabel() == mode)
                    assert(label.cell!.cellSize.width <= label.frame.width, "mode label would clip")
                    assert(contentView!.bounds.contains(label.frame))
                    assert(barLayers.count == NUM_BARS)
                    assert(barLayers[0].frame.minX - label.frame.maxX >= 11.5, "mode label sits left of the bars")
                    let buttons = contentView!.subviews.compactMap { $0 as? PillButton }
                    if state == .handsfree && BUTTONS_ENABLED {
                        assert(buttons.count == 2)
                        assert(label.frame.minX >= buttons[0].frame.maxX + 8)
                        assert(buttons[1].frame.minX - barLayers.last!.frame.maxX >= 10)
                        assert(contentView!.bounds.width - buttons[1].frame.maxX == 7)
                    } else if state == .handsfree {
                        assert(label.frame.minX >= 14 + DOT_SIZE / 2 + 8)
                    }
                    if let countdown = countdownLabel {
                        assert(countdown.frame.minX - barLayers.last!.frame.maxX >= 8)
                        assert(contentView!.bounds.contains(countdown.frame))
                    }
                    let suffix = countdown == nil ? "" : "-countdown"
                    snapshot((state == .handsfree ? "handsfree-mode-" : "recording-mode-") + "\(mode.count)" + suffix)
                }
            }
        }
        feedback.begin(.processing)
        for stage in ["辨識中…", "整理中…", "翻譯中…"] {
            buildProcessing(stage: stage)
            assert(shownStage == stage)
            let label = contentView!.subviews.compactMap { $0 as? NSTextField }.first!
            assert(label.stringValue == stage)
            assert(label.cell!.cellSize.width <= label.frame.width, "stage text would clip")
            assert(contentView!.bounds.contains(label.frame))
            assert(processingDots.count == 3)
            assert(label.frame.minX - processingDots.last!.frame.maxX >= 8)
            assert(contentView!.bounds.width >= PILL_W)
            assert(abs(processingDots[0].frame.minX - (contentView!.bounds.width - label.frame.maxX)) < 0.01, "dots and text are centred")
        }
        snapshot("processing-stage")
        buildWait()
        let label = contentView!.subviews.first as! NSTextField
        assert(label.stringValue == IndicatorFeedback.waitText)
        assert(label.cell!.cellSize.width <= label.frame.width)
        assert(contentView!.bounds.contains(label.frame))
        snapshot("processing-wait")
        buildProcessing(stage: nil)
        assert(shownStage == nil)
        assert(contentView!.subviews.isEmpty)
        assert(contentView!.frame.width == PILL_W)
        assert(countdownLabel == nil && processingDots.count == 3)
        snapshot("processing-restored")
    }
}
WaveformFixture().check()
print("capsule feedback checks passed")
`;
    const path = join(dir, 'main.swift');
    const binary = join(dir, 'feedback-tests');
    await writeFile(path, harness);
    execFileSync('swiftc', ['-module-cache-path', process.env.SWIFT_MODULECACHE_PATH || join(dir, 'modules'), path, '-o', binary], { encoding: 'utf8' });
    assert.match(execFileSync(binary, { encoding: 'utf8' }), /capsule feedback checks passed/);
    assert.match(execFileSync(binary, ['--buttons'], { encoding: 'utf8' }), /capsule feedback checks passed/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
