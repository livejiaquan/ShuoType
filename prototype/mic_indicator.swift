import Cocoa
import AVFoundation
import Darwin

let SOUND_START = "/System/Library/Sounds/Ping.aiff"
let SOUND_SUCCESS = "/System/Library/Sounds/Pop.aiff"
let SOUND_ERROR = "/System/Library/Sounds/Basso.aiff"
let SHUOTYPE_DIR = NSHomeDirectory() + "/.shuotype"
let HISTORY_PATH = SHUOTYPE_DIR + "/history.jsonl"

/// 把結束要求轉給主程式（SIGTERM 走安全結束；pid 是啟動參數），自己再結束。
func forwardQuitToShuoType() {
    if CommandLine.arguments.count > 1, let pid = Int32(CommandLine.arguments[1]) {
        Darwin.kill(pid, SIGTERM)
    }
    NSApplication.shared.terminate(nil)
}

private let PILL_W: CGFloat = 150
private let PILL_H: CGFloat = 38
private let PILL_CORNER: CGFloat = 19
// 視窗比膠囊大一圈：陰影若超出視窗會被矩形邊界切掉，四角就看得出黑色方框。
private let SHADOW_PAD: CGFloat = 24
private let PANEL_W: CGFloat = PILL_W + SHADOW_PAD * 2
private let PANEL_H: CGFloat = PILL_H + SHADOW_PAD * 2
private let NUM_BARS = 9
private let BAR_W: CGFloat = 3
private let BAR_GAP: CGFloat = 5
private let DOT_SIZE: CGFloat = 6

// Tauri 版由 Rust 依設定播放提示音；`--quiet` 讓膠囊只負責畫面，避免重複出聲。
private let SOUNDS_ENABLED = !CommandLine.arguments.contains("--quiet")
// 免持按鈕需要 client 讀回傳事件；Python 原型不讀，維持原本的呼吸點。
private let BUTTONS_ENABLED = CommandLine.arguments.contains("--buttons")
/// 帶文字的膠囊最寬到螢幕可視寬度減 32pt，超過就截尾（提示、錯誤文字、麥克風提示共用）。
private func maxCapsuleTextWidth() -> CGFloat {
    max(PILL_W, (NSScreen.main?.visibleFrame.width ?? 800) - 32)
}

private var soundPlayers: [AVAudioPlayer] = []

// Helpers

private func playSound(_ path: String) {
    guard SOUNDS_ENABLED else { return }
    let url = URL(fileURLWithPath: path)
    guard let player = try? AVAudioPlayer(contentsOf: url) else { return }
    player.volume = 0.35
    player.play()
    soundPlayers.removeAll { !$0.isPlaying }
    soundPlayers.append(player)
}

private enum IndicatorState {
    case hidden
    case hint
    case recording
    case handsfree
    case processing
    case success
    case cancelled
    case error
    /// 膠囊提示卡片：「複製最後的轉錄」、辨識失敗＋重試、權限＋打開設定等。
    case card
}

// 免持模式左右的圓形按鈕。panel 不會成為 key window，點擊不會搶走目標 App 的焦點。
final class PillButton: NSView {
    private let action: () -> Void
    private var hoverTrackingArea: NSTrackingArea?
    private var hovered = false
    private var pressed = false

    init(frame: NSRect, symbol: String, label: String, background: CGColor, tint: NSColor, action: @escaping () -> Void) {
        self.action = action
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(label)
        alphaValue = 0.9
        wantsLayer = true
        layer?.cornerRadius = frame.height / 2
        layer?.backgroundColor = background
        let icon = NSImageView(frame: bounds.insetBy(dx: 5, dy: 5))
        if let image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil) {
            icon.image = image.withSymbolConfiguration(.init(pointSize: 11, weight: .bold))
        }
        icon.setAccessibilityElement(false)
        icon.contentTintColor = tint
        icon.imageScaling = .scaleProportionallyUpOrDown
        addSubview(icon)
    }

    required init?(coder: NSCoder) { nil }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func accessibilityPerformPress() -> Bool {
        action()
        return true
    }

    override func updateTrackingAreas() {
        if let area = hoverTrackingArea { removeTrackingArea(area) }
        let area = NSTrackingArea(rect: .zero,
                                 options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                 owner: self, userInfo: nil)
        addTrackingArea(area)
        hoverTrackingArea = area
        super.updateTrackingAreas()
    }

    override func mouseEntered(with event: NSEvent) {
        hovered = true
        updateAlpha()
    }

    override func mouseExited(with event: NSEvent) {
        hovered = false
        updateAlpha()
    }

    override func mouseDown(with event: NSEvent) {
        pressed = true
        updateAlpha()
    }

    override func mouseUp(with event: NSEvent) {
        pressed = false
        hovered = bounds.contains(convert(event.locationInWindow, from: nil))
        updateAlpha()
        if hovered { action() }
    }

    private func updateAlpha() {
        alphaValue = pressed ? 0.6 : (hovered ? 1 : 0.9)
    }
}

// 卡片上的文字按鈕（「複製」→「已複製」）。同 PillButton：不搶焦點、接受第一次點擊。
// action 收到按鈕本身：要改按鈕文字時不必在 closure 裡捕捉按鈕，避免互相強引用、卡片收起後釋放不掉。
final class TextPillButton: NSView {
    private let action: (TextPillButton) -> Void
    private let label = NSTextField(labelWithString: "")

    init(frame: NSRect, title: String, action: @escaping (TextPillButton) -> Void) {
        self.action = action
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        wantsLayer = true
        layer?.cornerRadius = 7
        layer?.backgroundColor = CGColor(red: 0.95, green: 0.945, blue: 0.94, alpha: 1)
        label.font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        label.textColor = NSColor(white: 0.07, alpha: 1)
        label.alignment = .center
        label.setAccessibilityElement(false)
        addSubview(label)
        setTitle(title)
    }

    required init?(coder: NSCoder) { nil }

    func setTitle(_ title: String) {
        label.stringValue = title
        label.sizeToFit()
        label.frame = NSRect(x: 0, y: (bounds.height - label.frame.height) / 2, width: bounds.width, height: label.frame.height)
        setAccessibilityLabel(title)
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func accessibilityPerformPress() -> Bool { action(self); return true }
    override func mouseDown(with event: NSEvent) { alphaValue = 0.7 }
    override func mouseUp(with event: NSEvent) {
        alphaValue = 1
        if bounds.contains(convert(event.locationInWindow, from: nil)) { action(self) }
    }
}

// Pure presentation state; no timers, AppKit, sound, socket or personal data.
private struct IndicatorFeedback {
    private(set) var state: IndicatorState = .hidden
    private(set) var countdown: String?
    /// 翻譯／改寫錄音時波形左側的模式標籤（「→ 英文」「改寫」）；聽寫沒有。
    private(set) var modeLabel: String?
    /// 處理階段字（「辨識中…」「整理中…」）；處理滿 stageDelay 秒才顯示。
    private(set) var stage: String?
    private var processingSince: Double?
    private var waitUntil: Double?
    static let waitText = "ShuoType 仍在處理你上次的轉錄"
    static let waitDuration: Double = 5
    static let stageDelay: Double = 3

    mutating func begin(_ next: IndicatorState) {
        let wasRecording = state == .recording || state == .handsfree
        let isRecording = next == .recording || next == .handsfree
        if !wasRecording || !isRecording {
            countdown = nil
            modeLabel = nil
        }
        waitUntil = nil
        stage = nil
        processingSince = nil
        state = next
    }

    mutating func showMode(_ text: String) -> Bool {
        guard state == .recording || state == .handsfree, !text.isEmpty else { return false }
        modeLabel = text
        return true
    }

    mutating func startProcessing(now: Double) {
        guard state == .processing else { return }
        processingSince = now
    }

    mutating func setStage(_ text: String) -> Bool {
        guard state == .processing, !text.isEmpty else { return false }
        stage = text
        return true
    }

    /// 短句（stageDelay 內完成）不出現任何文字；「仍在處理上次」的等待提示優先。
    func visibleStage(now: Double) -> String? {
        guard state == .processing, waitUntil == nil,
              let since = processingSince, now - since >= Self.stageDelay else { return nil }
        return stage
    }

    mutating func showWait(now: Double) -> Bool {
        guard state == .processing else { return false }
        waitUntil = now + Self.waitDuration
        return true
    }

    mutating func expireWait(now: Double) -> Bool {
        guard state == .processing, let deadline = waitUntil, now >= deadline else { return false }
        waitUntil = nil
        return true
    }

    mutating func showCountdown(_ text: String) -> Bool {
        let bytes = Array(text.utf8)
        guard state == .recording || state == .handsfree,
              bytes.count == 5, bytes[2] == 58,
              [0, 1, 4].allSatisfy({ (48...57).contains(bytes[$0]) }),
              (48...53).contains(bytes[3]) else { return false }
        countdown = text
        return true
    }
}

// Indicator

class IndicatorWindow: NSObject {
    /// 膠囊按鈕與選單列動作的回報（"cancel"、"done"、"paste-last"…），由 SocketServer 轉給 ShuoType。
    var onButton: ((String) -> Void)?
    private var panel: NSPanel?
    private var feedback = IndicatorFeedback()
    private var state: IndicatorState { feedback.state }
    private var countdownLabel: NSTextField?
    /// 波形區（PILL_W 寬）的左緣；有模式標籤時往右移出標籤的位置。
    private var waveformOffset: CGFloat = 0
    /// 目前畫在膠囊上的階段字；與 visibleStage 不同時重畫。
    private var shownStage: String?

    private var rootView: NSView?
    private var contentView: NSView?
    private var barLayers: [CALayer] = []
    private var handsfreeDot: CALayer?
    private var processingDots: [CALayer] = []

    private var frameTimer: Timer?
    private var autoHideItem: DispatchWorkItem?
    private var visibilityToken = 0
    private var recordingSession: String?
    private var microphoneHint: String?
    private var microphoneHintItem: DispatchWorkItem?

    private var cardId: String?
    /// 卡片的按鈕已經按過、只剩「已複製」這類結果文字。ShuoType 收到 action 時就拿走這張卡片
    /// （複製成功不會再送 card-clear），提示可以蓋掉它。
    private var cardActionPressed = false
    /// 卡片期間的游標輪詢：上次看到的游標位置、最後一次移動的時間、目前是否已降成閒置頻率。
    private var cardPointer: NSPoint?
    private var cardPointerMovedAt: CFTimeInterval = 0
    private var cardPollingIdle = false

    private var targetLevel: CGFloat = 0
    private var displayLevel: CGFloat = 0

    /// `hint`（打字提醒）3 秒；`notice`（貼上後的換手／剪貼簿／整理提示）4 秒。
    /// 卡片還在等使用者處理時一律不蓋掉：蓋掉的卡片不會回報 dismiss，ShuoType 會以為它還在畫面上
    /// （膠囊重啟時再送一次），使用者卻已經找不到上面的按鈕。ShuoType 自己收卡片會先送 card-clear。
    /// 按鈕已經按過、只剩「已複製」的卡片 ShuoType 已經不追蹤，照舊讓提示蓋掉。
    func showHint(_ text: String, duration: TimeInterval = 3.0) {
        DispatchQueue.main.async {
            // A late socket command must never replace dictation UI.
            guard self.state != .recording && self.state != .handsfree && self.state != .processing,
                  self.state != .card || self.cardActionPressed else { return }
            self.beginState(.hint)
            self.stopFrameTimer()
            self.buildText(text, background: Self.defaultBackground, icon: nil)
            self.showPanel()
            self.scheduleHide(after: duration, expected: .hint)
        }
    }

    /// 選單列複製後的回饋。卡片還在等使用者處理時不蓋掉（同 showHint）。
    func showCopiedHint() {
        showHint("已複製，⌘V 貼上", duration: 2.0)
    }

    /// 一行文字（可選前置圖示），寬度依文字決定、超過螢幕寬度截尾。
    private func buildText(_ text: String, background: CGColor, icon: String?) {
        let label = NSTextField(labelWithString: text)
        label.font = NSFont.systemFont(ofSize: 13, weight: .medium)
        label.textColor = .white
        label.alignment = .center
        label.lineBreakMode = .byTruncatingTail
        label.setAccessibilityLabel(text)
        label.sizeToFit()
        let iconSlot: CGFloat = icon == nil ? 0 : 24
        let width = min(maxCapsuleTextWidth(), max(PILL_W, ceil(label.frame.width) + 32 + iconSlot))
        prepareRoot(background: background, width: width)
        if let icon = icon, let image = NSImage(systemSymbolName: icon, accessibilityDescription: nil) {
            let imageView = NSImageView(frame: NSRect(x: 14, y: (PILL_H - 18) / 2, width: 18, height: 18))
            imageView.image = image.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 14, weight: .semibold))
            imageView.contentTintColor = .white
            imageView.imageScaling = .scaleProportionallyUpOrDown
            contentView?.addSubview(imageView)
        }
        label.frame = NSRect(x: 16 + iconSlot, y: (PILL_H - label.frame.height) / 2,
                             width: width - 32 - iconSlot, height: label.frame.height)
        contentView?.addSubview(label)
    }

    /// 膠囊提示卡片（標題、一到兩行說明、可選按鈕、×）。
    /// 按鈕回報 `action <id>`、× 與逾時回報 `dismiss <id>`；動作由 ShuoType 執行。
    /// pressed 為空：按下後收起卡片（例如「重試」）；不為空：按鈕改成該文字（例如「已複製」）。
    func showCard(id: String, error: Bool, seconds: TimeInterval, icon: String, title: String,
                  body: String, button: String, pressed: String, lines: Int) {
        DispatchQueue.main.async { [self] in
            self.beginState(.card)
            self.cardId = id
            self.stopFrameTimer()
            self.buildCard(id: id, error: error, icon: icon, title: title, body: body,
                           button: button, pressed: pressed, lines: lines)
            self.showPanel()
            // 卡片要能點；用低頻計時器只在游標在卡片上時接收點擊，其餘穿透。
            // 游標停著又離卡片很遠時再降頻（updateCardPolling）。
            self.cardPointer = nil
            self.cardPollingIdle = false
            self.startFrameTimer(interval: Self.cardPollInterval)
            self.autoHideItem?.cancel()
            let item = DispatchWorkItem { [weak self] in
                guard let self = self, self.state == .card, self.cardId == id else { return }
                self.onButton?("dismiss \(id)")
                self.transitionToHidden()
            }
            self.autoHideItem = item
            DispatchQueue.main.asyncAfter(deadline: .now() + max(1, seconds), execute: item)
        }
    }

    /// ShuoType 已處理（貼上上一筆、開始新錄音）時收起；id 不符代表是更新的一則，不動。
    func clearCard(id: String?) {
        DispatchQueue.main.async {
            guard self.state == .card, id == nil || id == self.cardId else { return }
            self.transitionToHidden()
        }
    }

    private func buildCard(id: String, error: Bool, icon: String, title: String, body: String,
                           button: String, pressed: String, lines: Int) {
        let width: CGFloat = min(maxCapsuleTextWidth(), 360)
        let pad: CGFloat = 14
        let bodyFont = NSFont.systemFont(ofSize: 12, weight: .regular)
        let bodyLabel = lines <= 1 ? NSTextField(labelWithString: body) : NSTextField(wrappingLabelWithString: body)
        bodyLabel.font = bodyFont
        bodyLabel.textColor = NSColor(white: 1, alpha: 0.7)
        bodyLabel.lineBreakMode = .byTruncatingTail
        bodyLabel.maximumNumberOfLines = max(1, lines)
        bodyLabel.preferredMaxLayoutWidth = width - pad * 2
        bodyLabel.setAccessibilityLabel(body)
        let bodyHeight = body.isEmpty ? 0 : ceil(bodyLabel.sizeThatFits(NSSize(width: width - pad * 2, height: 200)).height)
        let buttonRow: CGFloat = button.isEmpty ? 0 : 36
        let height = pad + 18 + (body.isEmpty ? 0 : 8 + bodyHeight) + buttonRow + pad - (button.isEmpty ? 0 : 4)
        prepareRoot(background: Self.defaultBackground, width: width, height: height, corner: 14)
        guard let content = contentView else { return }

        let iconView = NSImageView(frame: NSRect(x: pad, y: height - pad - 16, width: 16, height: 16))
        if let image = NSImage(systemSymbolName: icon, accessibilityDescription: nil) {
            iconView.image = image.withSymbolConfiguration(.init(pointSize: 12, weight: .semibold))
        }
        iconView.contentTintColor = error ? NSColor(red: 1, green: 0.45, blue: 0.42, alpha: 1) : .white
        content.addSubview(iconView)
        let titleLabel = NSTextField(labelWithString: title)
        titleLabel.font = NSFont.systemFont(ofSize: 13, weight: .semibold)
        titleLabel.textColor = .white
        titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.sizeToFit()
        titleLabel.frame = NSRect(x: pad + 22, y: height - pad - titleLabel.frame.height + 1,
                                  width: width - pad * 2 - 22 - 24, height: titleLabel.frame.height)
        content.addSubview(titleLabel)

        let close = PillButton(
            frame: NSRect(x: width - pad - 20 + 4, y: height - pad - 18, width: 20, height: 20),
            symbol: "xmark", label: "關閉",
            background: CGColor(red: 1, green: 1, blue: 1, alpha: 0.08), tint: .white
        ) { [weak self] in
            guard let self = self else { return }
            self.onButton?("dismiss \(id)")
            self.transitionToHidden()
        }
        content.addSubview(close)

        if !body.isEmpty {
            bodyLabel.frame = NSRect(x: pad, y: height - pad - 18 - 8 - bodyHeight, width: width - pad * 2, height: bodyHeight)
            content.addSubview(bodyLabel)
        }

        if !button.isEmpty {
            let font = NSFont.systemFont(ofSize: 12, weight: .semibold)
            let widest = max((button as NSString).size(withAttributes: [.font: font]).width,
                             (pressed as NSString).size(withAttributes: [.font: font]).width)
            let buttonW = max(72, ceil(widest) + 28)
            let action = TextPillButton(frame: NSRect(x: width - pad - buttonW, y: pad - 4, width: buttonW, height: 26), title: button) { [weak self] button in
                guard let self = self else { return }
                self.onButton?("action \(id)")
                if pressed.isEmpty {
                    self.transitionToHidden()
                } else {
                    button.setTitle(pressed)
                    self.cardActionPressed = true
                }
            }
            content.addSubview(action)
        }
    }

    func showRecording(session: String? = nil) {
        DispatchQueue.main.async {
            self.recordingSession = session
            self.beginState(.recording)
            self.targetLevel = 0
            self.displayLevel = 0
            self.buildWaveform(handsfree: false)
            self.showPanel()
            self.startFrameTimer()
            playSound(SOUND_START)
        }
    }

    func showMicrophoneHint(session: String, text: String) {
        DispatchQueue.main.async { [self] in
            guard self.recordingSession == session,
                  self.state == .recording || self.state == .handsfree else { return }
            self.microphoneHintItem?.cancel()
            self.microphoneHint = text
            self.buildWaveform(handsfree: self.state == .handsfree)
            self.showPanel()
            let token = self.visibilityToken
            let item = DispatchWorkItem { [weak self] in
                guard let self = self, self.visibilityToken == token,
                      self.recordingSession == session,
                      self.state == .recording || self.state == .handsfree else { return }
                self.microphoneHint = nil
                self.buildWaveform(handsfree: self.state == .handsfree)
                self.showPanel()
            }
            self.microphoneHintItem = item
            // Long alert duration.
            DispatchQueue.main.asyncAfter(deadline: .now() + 10, execute: item)
        }
    }

    /// `mode <標籤>`：Rust 在 `recording` 之後送，新錄音一律從沒有標籤開始。
    func showMode(_ text: String) {
        DispatchQueue.main.async {
            guard self.feedback.showMode(text) else { return }
            self.buildWaveform(handsfree: self.state == .handsfree)
            self.showPanel()
        }
    }

    func showHandsfree() {
        DispatchQueue.main.async {
            self.beginState(.handsfree)
            self.buildWaveform(handsfree: true)
            self.showPanel()
            self.startFrameTimer()
        }
    }

    func updateLevel(_ level: Float) {
        DispatchQueue.main.async {
            self.targetLevel = min(1.0, CGFloat(level) * 9.0)
        }
    }

    func showProcessing() {
        DispatchQueue.main.async {
            self.beginState(.processing)
            self.feedback.startProcessing(now: CACurrentMediaTime())
            self.buildProcessing(stage: nil)
            self.showPanel()
            self.startFrameTimer()
        }
    }

    /// `processing-stage <文字>`：只記下來，由 frameTick 在處理滿 3 秒後畫出。
    func showProcessingStage(_ text: String) {
        DispatchQueue.main.async {
            _ = self.feedback.setStage(text)
        }
    }

    func showProcessingWait() {
        DispatchQueue.main.async {
            guard self.feedback.showWait(now: CACurrentMediaTime()) else { return }
            self.shownStage = nil
            let label = NSTextField(labelWithString: IndicatorFeedback.waitText)
            label.font = NSFont.systemFont(ofSize: 13, weight: .medium)
            label.textColor = .white
            label.alignment = .center
            label.lineBreakMode = .byTruncatingTail
            label.setAccessibilityLabel(IndicatorFeedback.waitText)
            label.sizeToFit()
            let width = max(PILL_W, ceil(label.frame.width) + 32)
            self.prepareRoot(background: Self.defaultBackground, width: width)
            label.frame = NSRect(x: 16, y: (PILL_H - label.frame.height) / 2,
                                 width: width - 32, height: label.frame.height)
            self.contentView?.addSubview(label)
            self.showPanel()
            self.startFrameTimer()
        }
    }

    func showCountdown(_ text: String) {
        DispatchQueue.main.async {
            guard self.feedback.showCountdown(text) else { return }
            if self.countdownLabel == nil {
                self.buildWaveform(handsfree: self.state == .handsfree)
                self.positionBottom()
            }
            self.countdownLabel?.stringValue = text
        }
    }

    func showSuccess() {
        DispatchQueue.main.async {
            self.beginState(.success)
            self.stopFrameTimer()
            self.buildIcon(systemName: "checkmark.circle", background: Self.defaultBackground)
            self.showPanel()
            playSound(SOUND_SUCCESS)
            self.scheduleHide(after: 0.45, expected: .success)
        }
    }

    func showCancelled() {
        DispatchQueue.main.async {
            self.beginState(.cancelled)
            self.stopFrameTimer()
            self.buildIcon(systemName: "xmark.circle", background: Self.defaultBackground)
            self.showPanel()
            playSound(SOUND_ERROR)
            self.runCancelShake()
        }
    }

    /// 帶文字的錯誤態停 4 秒（規則表 A／B 級）；只有圖示維持 2 秒。
    func showError(text: String? = nil) {
        DispatchQueue.main.async {
            self.beginState(.error)
            self.stopFrameTimer()
            let text = text.flatMap { $0.isEmpty ? nil : $0 }
            if let text = text {
                self.buildText(text, background: Self.errorBackground, icon: "exclamationmark.circle")
            } else {
                self.buildIcon(systemName: "exclamationmark.circle", background: Self.errorBackground)
            }
            self.showPanel()
            playSound(SOUND_ERROR)
            self.scheduleHide(after: text == nil ? 2.0 : 4.0, expected: .error)
        }
    }

    func hide() {
        DispatchQueue.main.async {
            self.transitionToHidden()
        }
    }

    private static var defaultBackground: CGColor {
        CGColor(red: 0, green: 0, blue: 0, alpha: 0.75)
    }

    private static var errorBackground: CGColor {
        CGColor(red: 0.45, green: 0.08, blue: 0.08, alpha: 0.82)
    }

    private func beginState(_ newState: IndicatorState) {
        microphoneHintItem?.cancel()
        microphoneHintItem = nil
        microphoneHint = nil
        if newState != .recording && newState != .handsfree { recordingSession = nil }
        if newState != .card { cardId = nil }
        cardActionPressed = false
        autoHideItem?.cancel()
        autoHideItem = nil
        visibilityToken += 1
        feedback.begin(newState)
        // 預設讓滑鼠穿透；免持按鈕模式由 frameTick 依游標位置決定是否接收點擊。
        panel?.ignoresMouseEvents = true
    }

    private func transitionToHidden() {
        let wasRecording = state == .recording || state == .handsfree
        beginState(.hidden)
        stopFrameTimer()
        if wasRecording, panel != nil {
            prepareRoot(background: Self.defaultBackground)
            positionBottom()
        }
        animateHide(token: visibilityToken)
    }

    private func scheduleHide(after delay: TimeInterval, expected: IndicatorState) {
        autoHideItem?.cancel()
        let item = DispatchWorkItem { [weak self] in
            guard let self = self, self.state == expected else { return }
            self.transitionToHidden()
        }
        autoHideItem = item
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
    }

    private func ensurePanel() {
        guard panel == nil else { return }
        let p = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: PANEL_W, height: PANEL_H),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = false
        p.level = .floating
        p.ignoresMouseEvents = true
        p.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .transient]
        p.isFloatingPanel = true
        p.hidesOnDeactivate = false
        p.worksWhenModal = true
        panel = p
    }

    private func prepareRoot(background: CGColor, width: CGFloat = PILL_W, height: CGFloat = PILL_H, corner: CGFloat = PILL_CORNER) {
        ensurePanel()
        guard let p = panel else { return }

        // 膠囊寬度依倒數／提示文字而變；視窗一律再往外留 SHADOW_PAD 給陰影。
        p.setContentSize(NSSize(width: width + SHADOW_PAD * 2, height: height + SHADOW_PAD * 2))

        let container = NSView(frame: NSRect(x: 0, y: 0, width: width + SHADOW_PAD * 2, height: height + SHADOW_PAD * 2))
        container.wantsLayer = true
        container.layer?.backgroundColor = .clear

        let root = NSView(frame: NSRect(x: SHADOW_PAD, y: SHADOW_PAD, width: width, height: height))
        root.wantsLayer = true
        if let layer = root.layer {
            layer.cornerRadius = corner
            layer.backgroundColor = background
            layer.borderWidth = 1
            layer.borderColor = CGColor(red: 1, green: 1, blue: 1, alpha: 0.12)
            layer.shadowColor = CGColor(red: 0, green: 0, blue: 0, alpha: 1)
            layer.shadowOpacity = 0.3
            layer.shadowOffset = .zero
            layer.shadowRadius = 10
            layer.shadowPath = CGPath(
                roundedRect: root.bounds,
                cornerWidth: corner,
                cornerHeight: corner,
                transform: nil
            )
            layer.masksToBounds = false
        }

        let content = NSView(frame: root.bounds)
        content.wantsLayer = true
        root.addSubview(content)
        container.addSubview(root)

        p.contentView = container
        rootView = root
        contentView = content
        barLayers.removeAll()
        processingDots.removeAll()
        handsfreeDot = nil
        countdownLabel = nil
    }

    private func buildWaveform(handsfree: Bool) {
        let hasButtons = handsfree && BUTTONS_ENABLED
        let totalW = CGFloat(NUM_BARS) * BAR_W + CGFloat(NUM_BARS - 1) * BAR_GAP
        // 模式標籤在波形左側（免持時讓出 ✕ 按鈕或圓點），與第一根波形條相隔 12pt；
        // 整段波形區連同右側文字與 ✓ 按鈕一起右移，其餘版面不變。
        let modeLabel = feedback.modeLabel.map { text -> NSTextField in
            let label = NSTextField(labelWithString: text)
            label.font = NSFont.systemFont(ofSize: 12, weight: .medium)
            label.textColor = .white
            label.setAccessibilityLabel(text)
            label.sizeToFit()
            return label
        }
        let modeX: CGFloat = hasButtons ? 39 : (handsfree ? 25 : 16)
        let barInset: CGFloat = (PILL_W - totalW) / 2
        var waveX: CGFloat = 0
        if let label = modeLabel {
            let labelEnd: CGFloat = modeX + ceil(label.frame.width)
            // 取偶數：奇數或半點寬度會讓視窗位置被四捨五入，膠囊不再置中。
            waveX = max(0, ceil((labelEnd + 12 - barInset) / 2) * 2)
        }
        waveformOffset = waveX
        // Leave 8pt between the text slot and the trailing 24pt button + 7pt inset.
        let textX = waveX + (hasButtons ? PILL_W - 31 : PILL_W)
        let trailingSpace: CGFloat = hasButtons ? 39 : 16
        if let text = feedback.countdown {
            // Countdown wins over a microphone hint: the recording limit is time-critical.
            let width = hasButtons ? textX + 44 + trailingSpace : waveX + PILL_W + 40
            prepareRoot(background: Self.defaultBackground, width: width)
            let label = NSTextField(labelWithString: text)
            label.font = NSFont.systemFont(ofSize: 12, weight: .regular)
            label.textColor = .white
            label.alignment = .center
            // NSTextField adds cell padding: allow 6pt on each side of the
            // 32pt text slot so the native cell does not clip the final digit.
            label.frame = NSRect(x: hasButtons ? textX : waveX + PILL_W - 6, y: (PILL_H - 16) / 2, width: 44, height: 16)
            contentView?.addSubview(label)
            countdownLabel = label
        } else {
            let label = microphoneHint.map { NSTextField(labelWithString: $0) }
            label?.font = NSFont.systemFont(ofSize: 13, weight: .medium)
            label?.textColor = .white
            label?.sizeToFit()
            let width = label.map { min(maxCapsuleTextWidth(), textX + ceil($0.frame.width) + trailingSpace) } ?? waveX + PILL_W
            prepareRoot(background: Self.defaultBackground, width: width)
            if let label = label {
                label.lineBreakMode = .byTruncatingTail
                label.setAccessibilityLabel(label.stringValue)
                label.frame = NSRect(x: textX, y: (PILL_H - label.frame.height) / 2,
                                     width: width - textX - trailingSpace, height: label.frame.height)
                contentView?.addSubview(label)
            }
        }
        if let label = modeLabel {
            label.frame = NSRect(x: modeX, y: (PILL_H - label.frame.height) / 2,
                                 width: ceil(label.frame.width), height: label.frame.height)
            contentView?.addSubview(label)
        }
        guard let contentLayer = contentView?.layer else { return }

        let originX = waveX + (PILL_W - totalW) / 2

        for i in 0 ..< NUM_BARS {
            let layer = CALayer()
            layer.backgroundColor = CGColor(red: 1, green: 1, blue: 1, alpha: 0.9)
            layer.cornerRadius = 1.5
            let x = originX + CGFloat(i) * (BAR_W + BAR_GAP)
            layer.frame = NSRect(x: x, y: (PILL_H - 3) / 2, width: BAR_W, height: 3)
            contentLayer.addSublayer(layer)
            barLayers.append(layer)
        }

        if handsfree, !BUTTONS_ENABLED {
            let dot = CALayer()
            dot.backgroundColor = CGColor(red: 1, green: 1, blue: 1, alpha: 1)
            dot.cornerRadius = DOT_SIZE / 2
            dot.frame = NSRect(x: 14 - DOT_SIZE / 2, y: (PILL_H - DOT_SIZE) / 2, width: DOT_SIZE, height: DOT_SIZE)
            contentLayer.addSublayer(dot)
            handsfreeDot = dot
        }

        if handsfree, BUTTONS_ENABLED, let session = recordingSession, let content = contentView {
            let size: CGFloat = 24
            let inset: CGFloat = 7
            let y = (PILL_H - size) / 2
            content.addSubview(PillButton(
                frame: NSRect(x: inset, y: y, width: size, height: size),
                symbol: "xmark",
                label: "取消",
                background: CGColor(red: 0.26, green: 0.26, blue: 0.26, alpha: 1),
                tint: .white
            ) { [weak self] in self?.onButton?("cancel \(session)") })
            content.addSubview(PillButton(
                frame: NSRect(x: content.bounds.width - inset - size, y: y, width: size, height: size),
                symbol: "checkmark",
                label: "完成",
                background: CGColor(red: 0.95, green: 0.945, blue: 0.94, alpha: 1),
                tint: NSColor(white: 0.07, alpha: 1)
            ) { [weak self] in self?.onButton?("done \(session)") })
        }
    }

    /// stage 為 nil：原本置中的三點。有階段字：「••• 辨識中…」整組置中，膠囊至少原寬。
    private func buildProcessing(stage: String?) {
        shownStage = stage
        let gap: CGFloat = 10
        let totalW = 3 * DOT_SIZE + 2 * gap
        var originX = (PILL_W - totalW) / 2
        var width = PILL_W
        let label = stage.map { NSTextField(labelWithString: $0) }
        if let label = label {
            label.font = NSFont.systemFont(ofSize: 13, weight: .medium)
            label.textColor = .white
            label.lineBreakMode = .byTruncatingTail
            label.setAccessibilityLabel(label.stringValue)
            label.sizeToFit()
            let textW = ceil(label.frame.width)
            let groupW = totalW + 10 + textW
            // 取偶數寬度，膠囊才會精準置中（同 buildWaveform 的模式標籤）。
            width = min(maxCapsuleTextWidth(), max(PILL_W, ceil((groupW + 32) / 2) * 2))
            originX = max(16, (width - groupW) / 2)
            label.frame = NSRect(x: originX + totalW + 10, y: (PILL_H - label.frame.height) / 2,
                                 width: min(textW, width - originX - totalW - 26), height: label.frame.height)
        }
        prepareRoot(background: Self.defaultBackground, width: width)
        if let label = label { contentView?.addSubview(label) }
        guard let contentLayer = contentView?.layer else { return }

        for i in 0 ..< 3 {
            let dot = CALayer()
            dot.backgroundColor = CGColor(red: 1, green: 1, blue: 1, alpha: 1)
            dot.cornerRadius = DOT_SIZE / 2
            dot.opacity = 0.35
            dot.frame = NSRect(
                x: originX + CGFloat(i) * (DOT_SIZE + gap),
                y: (PILL_H - DOT_SIZE) / 2,
                width: DOT_SIZE,
                height: DOT_SIZE
            )
            contentLayer.addSublayer(dot)
            processingDots.append(dot)
        }
    }

    private func buildIcon(systemName: String, background: CGColor) {
        prepareRoot(background: background)
        guard let content = contentView else { return }

        let iconSize: CGFloat = 24
        let imageView = NSImageView(frame: NSRect(
            x: (PILL_W - iconSize) / 2,
            y: (PILL_H - iconSize) / 2,
            width: iconSize,
            height: iconSize
        ))
        if let image = NSImage(systemSymbolName: systemName, accessibilityDescription: nil) {
            let config = NSImage.SymbolConfiguration(pointSize: 18, weight: .semibold)
            imageView.image = image.withSymbolConfiguration(config)
        }
        imageView.contentTintColor = .white
        imageView.imageScaling = .scaleProportionallyUpOrDown
        content.addSubview(imageView)
    }

    private func positionBottom() {
        guard let p = panel, let frame = NSScreen.main?.visibleFrame else { return }
        let width = p.frame.width
        let height = p.frame.height
        let x = frame.minX + (frame.width - width) / 2
        let y = frame.minY + 16 - SHADOW_PAD
        p.setFrame(NSRect(x: x, y: y, width: width, height: height), display: true)
    }

    private func showPanel() {
        ensurePanel()
        guard let p = panel else { return }

        positionBottom()
        rootView?.layer?.removeAllAnimations()
        contentView?.layer?.removeAllAnimations()

        let shouldAnimate = !p.isVisible || p.alphaValue < 0.99
        p.orderFrontRegardless()

        if shouldAnimate {
            p.alphaValue = 0
            rootView?.layer?.transform = CATransform3DMakeTranslation(0, -8, 0)
            p.setIsVisible(true)

            NSAnimationContext.runAnimationGroup({ context in
                context.duration = 0.25
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                p.animator().alphaValue = 1
            }, completionHandler: nil)

            if let layer = rootView?.layer {
                let spring = CASpringAnimation(keyPath: "transform.translation.y")
                spring.fromValue = -8
                spring.toValue = 0
                spring.mass = 1
                spring.stiffness = 220
                spring.damping = 22
                spring.initialVelocity = 0
                spring.duration = 0.25
                layer.transform = CATransform3DIdentity
                layer.add(spring, forKey: "entranceY")
            }
        } else {
            p.alphaValue = 1
            p.setIsVisible(true)
            rootView?.layer?.transform = CATransform3DIdentity
        }
    }

    private func animateHide(token: Int) {
        guard let p = panel, p.isVisible else {
            clearVisualReferences()
            return
        }

        if let layer = rootView?.layer {
            layer.removeAllAnimations()
            let sink = CABasicAnimation(keyPath: "transform.translation.y")
            sink.fromValue = 0
            sink.toValue = -8
            sink.duration = 0.18
            sink.timingFunction = CAMediaTimingFunction(name: .easeIn)
            layer.transform = CATransform3DMakeTranslation(0, -8, 0)
            layer.add(sink, forKey: "exitY")
        }

        NSAnimationContext.runAnimationGroup({ context in
            context.duration = 0.18
            context.timingFunction = CAMediaTimingFunction(name: .easeIn)
            p.animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            guard let self = self, self.visibilityToken == token else { return }
            p.setIsVisible(false)
            p.alphaValue = 1
            p.contentView = NSView(frame: .zero)
            self.clearVisualReferences()
        })
    }

    private func clearVisualReferences() {
        rootView = nil
        contentView = nil
        barLayers.removeAll()
        processingDots.removeAll()
        handsfreeDot = nil
        countdownLabel = nil
    }

    private func runCancelShake() {
        if let layer = rootView?.layer {
            layer.removeAnimation(forKey: "cancelShake")
            let shake = CAKeyframeAnimation(keyPath: "transform.translation.x")
            shake.values = [0, -6, 5, -3, 2, 0]
            shake.keyTimes = [0, 0.2, 0.4, 0.6, 0.8, 1]
            shake.duration = 0.22
            shake.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            layer.add(shake, forKey: "cancelShake")
        }
        scheduleHide(after: 0.22, expected: .cancelled)
    }

    private func startFrameTimer(interval: TimeInterval = 1.0 / 60.0) {
        frameTimer?.invalidate()
        // 60 Hz 已足以配合 30 ms 音量更新，也能把長錄音時的 overlay wakeups 減半。
        let timer = Timer(timeInterval: interval, target: self, selector: #selector(frameTick), userInfo: nil, repeats: true)
        RunLoop.main.add(timer, forMode: .common)
        frameTimer = timer
    }

    private func stopFrameTimer() {
        frameTimer?.invalidate()
        frameTimer = nil
    }

    @objc private func frameTick() {
        let now = CACurrentMediaTime()
        if feedback.expireWait(now: now) || (state == .processing && feedback.visibleStage(now: now) != shownStage) {
            buildProcessing(stage: feedback.visibleStage(now: now))
            positionBottom()
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        switch state {
        case .recording, .handsfree:
            updateMousePassthrough()
            updateWaveformFrame()
        case .processing:
            updateProcessingFrame()
        case .card:
            updateMousePassthrough()
            updateCardPolling(now: now)
        default:
            break
        }
        CATransaction.commit()
    }

    /// 視窗四周留了 24pt 陰影區；整個視窗都接收點擊會擋住底下 App。
    /// 只有游標在膠囊本體上時才接收，其餘一律穿透。
    private func updateMousePassthrough() {
        guard let p = panel else { return }
        var interactive = false
        if (state == .handsfree && BUTTONS_ENABLED) || state == .card {
            let pill = p.frame.insetBy(dx: SHADOW_PAD, dy: SHADOW_PAD)
            interactive = pill.contains(NSEvent.mouseLocation)
        }
        if p.ignoresMouseEvents == interactive { p.ignoresMouseEvents = !interactive }
    }

    private static let cardPollInterval: TimeInterval = 1.0 / 15.0
    private static let cardIdlePollInterval: TimeInterval = 0.25
    /// 游標在卡片視窗外這個距離內，就算停著也維持 15 Hz（可能正要去按）。
    private static let cardNearMargin: CGFloat = 240

    /// 卡片可能掛很久（「辨識服務需要處理」最長 24 小時），人不在電腦前時不必一直每秒輪詢 15 次。
    /// 游標停著超過 1.5 秒、又離卡片超過 240pt，就降到每秒 4 次；一看到游標移動或靠近就回到 15 Hz。
    ///
    /// 降頻期間點擊穿透的上限：panel 在下一次 tick 前都還是 ignoresMouseEvents。游標從 240pt 外開始
    /// 移動，到下一次 tick 最多 0.25 秒（降頻間隔，不設 tolerance）；只有在這段時間內就移到卡片上並按下，
    /// 第一下才會穿透到底下的 App。之後回到 15 Hz，最慢 1/15 秒就依游標位置切成可點。
    /// 降頻時每秒喚醒 4 次，比一直 15 Hz 少約 3.75 倍。
    private func updateCardPolling(now: CFTimeInterval) {
        guard let p = panel else { return }
        let location = NSEvent.mouseLocation
        if location != cardPointer {
            cardPointer = location
            cardPointerMovedAt = now
        }
        let near = p.frame.insetBy(dx: -Self.cardNearMargin, dy: -Self.cardNearMargin).contains(location)
        let idle = !near && now - cardPointerMovedAt >= 1.5
        guard idle != cardPollingIdle else { return }
        cardPollingIdle = idle
        startFrameTimer(interval: idle ? Self.cardIdlePollInterval : Self.cardPollInterval)
    }

    private func updateWaveformFrame() {
        let speed: CGFloat = (targetLevel > displayLevel) ? 0.45 : 0.10
        displayLevel += (targetLevel - displayLevel) * speed

        let t = CACurrentMediaTime()
        let totalW = CGFloat(NUM_BARS) * BAR_W + CGFloat(NUM_BARS - 1) * BAR_GAP
        let originX = waveformOffset + (PILL_W - totalW) / 2

        for i in 0 ..< NUM_BARS {
            let weight = 1.0 - CGFloat(abs(i - 4)) / 4.0 * 0.55
            let phase = 0.75 + 0.25 * CGFloat(sin(t * 5.0 + Double(i) * 0.9))
            let idle = 0.8 * CGFloat(sin(t * 2.0 + Double(i)))
            let h = max(3.0, 3.0 + idle + 23.0 * displayLevel * weight * phase)
            let x = originX + CGFloat(i) * (BAR_W + BAR_GAP)
            barLayers[i].frame = NSRect(x: x, y: (PILL_H - h) / 2.0, width: BAR_W, height: h)
        }

        if let dot = handsfreeDot {
            let alpha = 0.4 + 0.6 * (0.5 + 0.5 * CGFloat(sin(t * 2.4)))
            dot.opacity = Float(alpha)
        }
    }

    private func updateProcessingFrame() {
        let t = CACurrentMediaTime()
        for (i, dot) in processingDots.enumerated() {
            let wave = max(0.0, sin(t * 3.0 - Double(i) * 0.55))
            dot.opacity = Float(0.35 + 0.65 * wave)
        }
    }
}

// Menu Bar

// MARK: - 標誌

/// 選單列圖示「逗號鳥」。路徑由 desktop/brand/ 的向量母版描出，座標在 1024 的畫布上；
/// 兩個狀態共用同一個取景框，切換時鳥不會跳動。改圖請從母版重出，不要手改數字。
enum BrandMark {
    private static let box = CGRect(x: 247.5, y: 227.0, width: 555.0, height: 555.0)
    private static let closed = "M 497 227.55 C 475.13 229.47 452.47 236.16 434.02 246.15 C 364.99 283.53 332.76 364.16 357.24 438.25 C 361.88 452.29 364.8 458.42 377 479.75 C 395.64 512.31 405.62 537.98 409.22 562.56 C 416.32 611.07 398.52 658.9 359.19 697 C 332.45 722.91 296.95 741.26 262.5 747 C 254.05 748.4 251.93 749.16 249.81 751.5 C 246.86 754.76 246.81 758.61 249.67 761.87 C 251.88 764.38 254.1 765.21 263.25 766.93 C 267.65 767.76 277.72 769.69 285.62 771.22 C 322.3 778.33 343.74 781.01 371.97 782.05 C 417.33 783.71 457.59 778.01 497.14 764.31 C 603.43 727.51 678.67 635.12 693.71 522.92 C 695.91 506.46 696.25 500.74 696.25 479.75 C 696.25 458.56 695.72 450.2 693.3 433.65 L 692.2 426.06 696.97 423.47 C 725.58 407.95 762.49 389.54 791.74 376.21 C 802.57 371.27 805.27 367.37 801.2 362.53 C 799.44 360.44 794.94 358.39 780.5 353.1 C 742.47 339.16 699.85 326.69 662.25 318.49 L 654.75 316.86 651.5 311.09 C 624.12 262.5 577.36 232.26 522.25 227.53 C 515.37 226.93 503.93 226.95 497 227.55 M 540.04 311.28 C 533.66 312.66 525.89 317.35 521.81 322.26 C 516.09 329.15 513.82 335.48 513.82 344.5 C 513.82 349.92 513.99 351.28 515.14 354.75 C 521.62 374.31 543.21 383.95 561.24 375.32 C 570.09 371.09 576.28 364.07 579.36 354.75 C 581.28 348.94 581.28 340.06 579.36 334.25 C 573.8 317.45 556.95 307.61 540.04 311.28"
    private static let opened = "M 497 227.55 C 475.13 229.47 452.47 236.16 434.02 246.15 C 364.99 283.53 332.76 364.16 357.24 438.25 C 361.88 452.29 364.8 458.42 377 479.75 C 395.64 512.31 405.62 537.98 409.22 562.56 C 416.32 611.07 398.52 658.9 359.19 697 C 332.45 722.91 296.95 741.26 262.5 747 C 254.05 748.4 251.93 749.16 249.81 751.5 C 246.86 754.76 246.81 758.61 249.67 761.87 C 251.88 764.38 254.1 765.21 263.25 766.93 C 267.65 767.76 277.72 769.69 285.62 771.22 C 322.3 778.33 343.74 781.01 371.97 782.05 C 410.92 783.48 446.98 779.33 480.96 769.51 C 584.1 739.71 661.15 660.14 687.26 556.46 C 693.51 531.64 695.96 511.78 696.36 482.81 L 696.62 463.37 700.68 463.69 C 710.82 464.51 743.01 467.67 755.2 469.04 C 763.18 469.94 769.46 470.43 770.63 470.23 C 774.98 469.49 776.83 465.71 774.67 461.96 C 772.82 458.74 736.88 432.67 704.76 411.25 L 686.77 399.25 685.55 394.89 L 684.34 390.53 685.79 388.42 C 688.03 385.17 707.42 365.87 715.09 359.27 C 736.03 341.24 751.66 330.8 775.74 318.75 C 789.9 311.67 791 310.81 791 307 C 791 302.5 787.14 299.79 775.07 295.82 C 749.55 287.42 726.59 284 695.75 284 C 676.24 284 659.61 285.38 642.15 288.43 L 637.06 289.33 633.4 284.8 C 622.03 270.69 603.66 255.72 585.98 246.15 C 559.66 231.9 526.51 224.97 497 227.55 M 540.04 311.28 C 533.66 312.66 525.89 317.35 521.81 322.26 C 516.09 329.15 513.82 335.48 513.82 344.5 C 513.82 349.92 513.99 351.28 515.14 354.75 C 521.62 374.31 543.21 383.95 561.24 375.32 C 570.09 371.09 576.28 364.07 579.36 354.75 C 581.28 348.94 581.28 340.06 579.36 334.25 C 573.8 317.45 556.95 307.61 540.04 311.28"

    /// 模板圖：顏色由選單列決定（淺色列黑、深色列白）。
    static func image(open: Bool, points: CGFloat = 18) -> NSImage {
        let image = NSImage(size: NSSize(width: points, height: points), flipped: true) { _ in
            let path = bezier(open ? opened : closed, scale: points / box.width)
            path.windingRule = .evenOdd
            NSColor.black.setFill()
            path.fill()
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "ShuoType"
        return image
    }

    /// 只認母版會出現的 M／L／C（絕對座標）。
    private static func bezier(_ data: String, scale: CGFloat) -> NSBezierPath {
        let path = NSBezierPath()
        let tokens = data.split(separator: " ")
        var index = 0
        var command: Substring = "M"
        func point() -> NSPoint? {
            guard index + 1 < tokens.count, let x = Double(tokens[index]), let y = Double(tokens[index + 1]) else { return nil }
            index += 2
            return NSPoint(x: (CGFloat(x) - box.minX) * scale, y: (CGFloat(y) - box.minY) * scale)
        }
        while index < tokens.count {
            if Double(tokens[index]) == nil {
                command = tokens[index]
                index += 1
            }
            switch command {
            case "M":
                guard let p = point() else { return path }
                path.close()
                path.move(to: p)
            case "L":
                guard let p = point() else { return path }
                path.line(to: p)
            case "C":
                guard let a = point(), let b = point(), let c = point() else { return path }
                path.curve(to: c, controlPoint1: a, controlPoint2: b)
            default:
                return path
            }
        }
        path.close()
        return path
    }
}

private struct RecentEntry {
    let text: String
    /// 已貼上或已由使用者取回；其餘標「未貼上」。
    let delivered: Bool
}

class MenuBarController: NSObject, NSMenuDelegate {
    private let statusItem: NSStatusItem
    private let menu = NSMenu()
    private let statusLine = NSMenuItem(title: "ShuoType — 待命", action: nil, keyEquivalent: "")
    private let statsLine = NSMenuItem(title: "今日 0 次・0 字", action: nil, keyEquivalent: "")
    private let recentMenu = NSMenu()
    /// 「麥克風」子選單：ShuoType 以 `mic-status` 送來的狀態（只有 ShuoType 會送；原型沒有這一項）。
    private let microphoneMenu = NSMenu()
    private var microphoneChecked = ""
    private var microphoneCurrent = ""
    private var microphoneDevices: [String] = []
    private let indicator: IndicatorWindow
    private var currentStateText = "待命"

    init(indicator: IndicatorWindow) {
        self.indicator = indicator
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        super.init()

        statusItem.button?.imagePosition = .imageOnly
        updateIcon()

        statusLine.isEnabled = false
        statsLine.isEnabled = false
        menu.delegate = self
        menu.addItem(statusLine)
        menu.addItem(.separator())
        menu.addItem(statsLine)

        let recentItem = NSMenuItem(title: "最近聽寫", action: nil, keyEquivalent: "")
        recentItem.submenu = recentMenu
        menu.addItem(recentItem)

        // Python 原型不讀回傳事件，這幾項只給會處理按鈕的 ShuoType。
        if BUTTONS_ENABLED {
            let microphoneItem = NSMenuItem(title: "麥克風", action: nil, keyEquivalent: "")
            microphoneItem.submenu = microphoneMenu
            menu.addItem(microphoneItem)
            rebuildMicrophoneMenu()

            let pasteItem = NSMenuItem(title: "貼上上一筆", action: #selector(pasteLast(_:)), keyEquivalent: "")
            pasteItem.target = self
            menu.addItem(pasteItem)
        }

        let openItem = NSMenuItem(title: "開啟 ShuoType", action: #selector(openShuoType(_:)), keyEquivalent: "")
        openItem.target = self
        menu.addItem(openItem)

        let historyItem = NSMenuItem(title: "開啟歷史紀錄", action: #selector(openHistory(_:)), keyEquivalent: "")
        historyItem.target = self
        menu.addItem(historyItem)

        let settingsItem = NSMenuItem(title: "設定…", action: #selector(openSettings(_:)), keyEquivalent: "")
        settingsItem.target = self
        menu.addItem(settingsItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: "結束 ShuoType", action: #selector(quitShuoType(_:)), keyEquivalent: "")
        quitItem.target = self
        menu.addItem(quitItem)

        statusItem.menu = menu
        refreshMenu()
    }

    func setState(_ text: String) {
        DispatchQueue.main.async {
            self.currentStateText = text
            self.updateStatusLine()
            self.updateIcon()
        }
    }

    func menuWillOpen(_ menu: NSMenu) {
        refreshMenu()
        // 裝置可能剛插拔：請 ShuoType 重送最新狀態（只讀 CoreAudio metadata，不開裝置）。
        if BUTTONS_ENABLED { indicator.onButton?("mic-refresh") }
    }

    /// `mic-status <勾選項目>␟<目前使用>␟<裝置…>`。
    func setMicrophoneStatus(_ payload: String) {
        let fields = payload.components(separatedBy: "\u{1F}")
        DispatchQueue.main.async {
            self.microphoneChecked = fields.first ?? ""
            self.microphoneCurrent = fields.count > 1 ? fields[1] : ""
            self.microphoneDevices = fields.count > 2 ? fields[2...].filter { !$0.isEmpty } : []
            self.rebuildMicrophoneMenu()
        }
    }

    private func rebuildMicrophoneMenu() {
        microphoneMenu.removeAllItems()
        let current = microphoneCurrent.isEmpty ? "系統預設" : microphoneCurrent
        let header = NSMenuItem(title: "目前使用：\(current)", action: nil, keyEquivalent: "")
        header.isEnabled = false
        microphoneMenu.addItem(header)
        microphoneMenu.addItem(.separator())
        let auto = NSMenuItem(title: "自動", action: #selector(chooseMicrophone(_:)), keyEquivalent: "")
        auto.target = self
        auto.representedObject = "auto"
        auto.state = microphoneChecked == "auto" ? .on : .off
        microphoneMenu.addItem(auto)
        for name in microphoneDevices {
            let item = NSMenuItem(title: name, action: #selector(chooseMicrophone(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = name
            item.state = microphoneChecked == name ? .on : .off
            microphoneMenu.addItem(item)
        }
    }

    /// 選一項＝在 ShuoType 的麥克風排名裡排到第一；設定由 ShuoType 寫入。
    @objc private func chooseMicrophone(_ sender: NSMenuItem) {
        guard let name = sender.representedObject as? String else { return }
        indicator.onButton?("mic \(name)")
    }

    private func refreshMenu() {
        updateStatusLine()
        let history = readHistory()
        statsLine.title = "今日 \(history.todayCount) 次・\(history.todayChars) 字"
        rebuildRecentMenu(entries: history.recent)
    }

    private func updateStatusLine() {
        statusLine.title = "ShuoType — \(currentStateText)"
    }

    /// 待命與處理中閉嘴，錄音中張嘴。
    private func updateIcon() {
        statusItem.button?.image = BrandMark.image(open: currentStateText == "錄音中")
    }

    /// 今日統計和主視窗活動日曆同一套算法（history.rs `summarize_usage`）：pasted、paste_failed、
    /// focus_changed 都算一次聽寫，只有空白的文字不算，字數只算非空白字元（Unicode 純量，同 Rust 的
    /// char），日期把 ts 換成本機時區再比。
    ///
    /// 歷史預設永久保存，檔案只會越來越大；整個讀進來逐行解析，用久了每次打開選單都要在主執行緒
    /// 卡上將近一秒（膠囊動畫也跟著停）。Rust 依時間順序 append，改寫（記錄修改、保留期限清理）也
    /// 維持原本的行序，所以從檔尾往回一段一段讀，讀到比今天早的紀錄、又湊滿最近 5 筆就停。
    private func readHistory() -> (todayCount: Int, todayChars: Int, recent: [RecentEntry]) {
        guard let handle = FileHandle(forReadingAtPath: HISTORY_PATH) else { return (0, 0, []) }
        defer { try? handle.close() }
        guard var offset = try? handle.seekToEnd() else { return (0, 0, []) }

        let calendar = Calendar.current
        let today = calendar.startOfDay(for: Date())
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: today) ?? .distantFuture
        let timestamp = ISO8601DateFormatter()
        let fractionalTimestamp = ISO8601DateFormatter()
        fractionalTimestamp.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let counted: Set<String> = ["pasted", "paste_failed", "focus_changed"]

        var todayCount = 0
        var todayChars = 0
        var recent: [RecentEntry] = []
        var reachedEarlierDay = false
        var partial = Data()

        while offset > 0, !(reachedEarlierDay && recent.count >= 5) {
            let length = min(offset, 64 * 1024)
            offset -= length
            guard (try? handle.seek(toOffset: offset)) != nil,
                  var chunk = try? handle.read(upToCount: Int(length)) else { break }
            chunk.append(partial)
            var lines = chunk.split(separator: 0x0A, omittingEmptySubsequences: false)
            // 這一段的第一行可能從更前面開始，接在下一輪讀到的資料後面再解析。
            partial = offset > 0 ? Data(lines.removeFirst()) : Data()
            for line in lines.reversed() {
                if reachedEarlierDay && recent.count >= 5 { break }
                guard let obj = try? JSONSerialization.jsonObject(with: line),
                      let entry = obj as? [String: Any] else {
                    continue
                }
                let status = entry["status"] as? String
                let text = entry["text"] as? String ?? ""
                if recent.count < 5, !text.isEmpty {
                    recent.append(RecentEntry(text: text, delivered: status == "pasted" || status == "recovered"))
                }
                guard !reachedEarlierDay, let ts = entry["ts"] as? String,
                      let date = timestamp.date(from: ts) ?? fractionalTimestamp.date(from: ts) else {
                    continue
                }
                if date < today {
                    reachedEarlierDay = true
                } else if date < tomorrow, let status = status, counted.contains(status) {
                    let characters = text.unicodeScalars.lazy.filter { !$0.properties.isWhitespace }.count
                    if characters > 0 {
                        todayCount += 1
                        todayChars += characters
                    }
                }
            }
        }

        return (todayCount, todayChars, recent)
    }

    private func rebuildRecentMenu(entries: [RecentEntry]) {
        recentMenu.removeAllItems()
        if entries.isEmpty {
            let empty = NSMenuItem(title: "尚無紀錄", action: nil, keyEquivalent: "")
            empty.isEnabled = false
            recentMenu.addItem(empty)
            return
        }
        for entry in entries {
            let title = (entry.delivered ? "" : "未貼上 · ") + truncated(entry.text, limit: 30)
            let item = NSMenuItem(title: title, action: #selector(copyRecent(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = entry.text
            recentMenu.addItem(item)
        }
    }

    private func truncated(_ text: String, limit: Int) -> String {
        if text.count <= limit {
            return text
        }
        return String(text.prefix(limit)) + "…"
    }

    @objc private func copyRecent(_ sender: NSMenuItem) {
        guard let text = sender.representedObject as? String else { return }
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(text, forType: .string)
        indicator.showCopiedHint()
    }

    @objc private func pasteLast(_ sender: NSMenuItem) {
        indicator.onButton?("paste-last")
    }

    @objc private func openHistory(_ sender: NSMenuItem) {
        openPage("history")
    }

    @objc private func openSettings(_ sender: NSMenuItem) {
        openPage("settings")
    }

    /// App 已在執行時 macOS 不會把啟動參數傳進去，頁面要走 socket 通知 ShuoType；
    /// openShuoType 負責叫出視窗，連線還沒建立時至少打開主視窗。
    private func openPage(_ page: String) {
        indicator.onButton?("open-page \(page)")
        openShuoType(arguments: ["--\(page)"])
    }

    @objc private func openShuoType(_ sender: NSMenuItem) {
        openShuoType(arguments: [])
    }

    private func openShuoType(arguments: [String]) {
        let executable = URL(fileURLWithPath: CommandLine.arguments[0]).resolvingSymlinksInPath()
        let appURL = executable
            .deletingLastPathComponent() // MacOS
            .deletingLastPathComponent() // Contents
            .deletingLastPathComponent() // ShuoType.app
        guard appURL.pathExtension == "app" else { return }
        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        config.arguments = arguments
        NSWorkspace.shared.openApplication(at: appURL, configuration: config, completionHandler: nil)
    }

    @objc private func quitShuoType(_ sender: NSMenuItem) {
        forwardQuitToShuoType()
    }
}

// Socket Server

class SocketServer {
    private let path: String
    private var sock: Int32 = -1
    /// 目前連線中的 ShuoType；按鈕事件沿同一條連線回寫。只在 main thread 讀寫。
    private var client: Int32 = -1

    init(path: String) { self.path = path }

    func start(indicator: IndicatorWindow, menu: MenuBarController) -> Bool {
        let shuotypeDir = SHUOTYPE_DIR
        try? FileManager.default.createDirectory(
            atPath: shuotypeDir,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        // createDirectory 的 attributes 不影響既有目錄，明確補一次
        try? FileManager.default.setAttributes(
            [.posixPermissions: 0o700], ofItemAtPath: shuotypeDir
        )
        unlink(path)
        sock = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard sock >= 0 else { return false }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let bytes = path.utf8CString
        let maxPath = MemoryLayout.size(ofValue: addr.sun_path)
        guard bytes.count - 1 < maxPath else { close(sock); sock = -1; return false }

        withUnsafeMutablePointer(to: &addr.sun_path.0) { dst in
            bytes.withUnsafeBufferPointer { src in
                UnsafeMutableRawPointer(dst).copyMemory(from: UnsafeRawPointer(src.baseAddress!), byteCount: bytes.count)
            }
        }

        let ok = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(sock, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard ok == 0 else { close(sock); sock = -1; return false }

        chmod(path, 0o600)
        guard listen(sock, 5) == 0 else {
            close(sock)
            sock = -1
            unlink(path)
            return false
        }

        DispatchQueue.global(qos: .background).async { [weak self] in
            self?.acceptLoop(indicator: indicator, menu: menu)
        }
        return true
    }

    private func acceptLoop(indicator: IndicatorWindow, menu: MenuBarController) {
        while sock >= 0 {
            let client = accept(sock, nil, nil)
            guard client >= 0 else { continue }
            // ShuoType 結束後才寫回按鈕事件時，不能讓 SIGPIPE 把膠囊整個殺掉。
            var noSigPipe: Int32 = 1
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
            DispatchQueue.main.async { self.client = client }
            var pending = Data()
            var buf = [UInt8](repeating: 0, count: 512)
            while sock >= 0 {
                let n = read(client, &buf, buf.count)
                if n <= 0 { break }
                pending.append(contentsOf: buf[0..<n])
                while let newline = pending.firstIndex(of: 10) {
                    let cmd = String(decoding: pending[..<newline], as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                    pending.removeSubrange(...newline)
                    if !cmd.isEmpty { handle(cmd, indicator: indicator, menu: menu) }
                }
            }
            DispatchQueue.main.sync { if self.client == client { self.client = -1 } }
            close(client)
        }
    }

    private func handle(_ cmd: String, indicator: IndicatorWindow, menu: MenuBarController) {
        let parts = cmd.split(separator: " ", maxSplits: 1).map(String.init)
        guard let action = parts.first else { return }
        switch action {
        case "hint":
            if parts.count >= 2 { indicator.showHint(parts[1]) }
        case "notice":
            if parts.count >= 2 { indicator.showHint(parts[1], duration: 4.0) }
        case "recording":
            menu.setState("錄音中")
            indicator.showRecording(session: parts.count >= 2 ? parts[1] : nil)
        case "microphone-hint":
            if parts.count >= 2 {
                let hint = parts[1].split(separator: " ", maxSplits: 1).map(String.init)
                if hint.count == 2 { indicator.showMicrophoneHint(session: hint[0], text: hint[1]) }
            }
        case "handsfree":
            menu.setState("錄音中")
            indicator.showHandsfree()
        case "level":
            if parts.count >= 2, let v = Float(parts[1]) {
                indicator.updateLevel(v)
            }
        case "mode":
            if parts.count >= 2 { indicator.showMode(parts[1]) }
        case "processing-stage":
            if parts.count >= 2 { indicator.showProcessingStage(parts[1]) }
        case "processing-wait":
            indicator.showProcessingWait()
        case "countdown":
            if parts.count >= 2 { indicator.showCountdown(parts[1]) }
        case "processing":
            menu.setState("處理中")
            indicator.showProcessing()
        case "success":
            menu.setState("待命")
            indicator.showSuccess()
        case "error":
            menu.setState("待命")
            indicator.showError(text: parts.count >= 2 ? parts[1] : nil)
        case "cancel":
            menu.setState("待命")
            indicator.showCancelled()
        case "card":
            // card <id> <error|info> <秒數> <icon>␟<標題>␟<說明>␟<按鈕>␟<按下後文字>␟<行數>
            // 卡片是這次處理的終點，之後不會再有 success／hide。
            menu.setState("待命")
            if parts.count >= 2 {
                let head = parts[1].split(separator: " ", maxSplits: 3).map(String.init)
                if head.count == 4 {
                    let fields = head[3].components(separatedBy: "\u{1F}")
                    if fields.count == 6, let seconds = TimeInterval(head[2]) {
                        indicator.showCard(id: head[0], error: head[1] == "error", seconds: seconds,
                                           icon: fields[0], title: fields[1], body: fields[2],
                                           button: fields[3], pressed: fields[4], lines: Int(fields[5]) ?? 1)
                    }
                }
            }
        case "mic-status":
            if parts.count >= 2 { menu.setMicrophoneStatus(parts[1]) }
        case "card-clear":
            indicator.clearCard(id: parts.count >= 2 ? parts[1] : nil)
        case "hide":
            menu.setState("待命")
            indicator.hide()
        case "quit":
            DispatchQueue.main.async { NSApplication.shared.terminate(nil) }
        default:
            break
        }
    }

    /// 回報按鈕與選單列動作；ShuoType 會再檢查狀態，過期的點擊會被忽略。
    func send(_ event: String) {
        guard client >= 0 else { return }
        let line = Array("button \(event)\n".utf8)
        _ = line.withUnsafeBufferPointer { write(client, $0.baseAddress, $0.count) }
    }

    func stop() {
        if sock >= 0 { close(sock); sock = -1 }
        unlink(path)
    }
}

final class ParentWatcher {
    private var source: DispatchSourceProcess?

    /// 先註冊 exit 事件再檢查主程式還在不在：檢查之後才結束的會收到事件，註冊前就已經結束的由檢查補上。
    /// 主程式已經不在（啟動途中當掉、被強制結束）就直接結束，不留沒人管的膠囊：它會一直佔著
    /// indicator.lock，下次開 ShuoType 新的膠囊起不來，選單列「結束 ShuoType」也會送到舊的 pid。
    init?(pid: pid_t) {
        guard pid > 1 else { return nil }
        let source = DispatchSource.makeProcessSource(identifier: pid, eventMask: .exit, queue: .main)
        source.setEventHandler {
            NSApplication.shared.terminate(nil)
        }
        source.resume()
        self.source = source
        if kill(pid, 0) != 0 && errno == ESRCH { exit(0) }
    }
}

/// 這個 sidecar 和主程式同一個 bundle，系統把兩個都叫「ShuoType」：
/// `quit app "ShuoType"` 這類外部結束要求可能只送到這裡，主程式卻繼續跑。
/// 收到時照選單列「結束 ShuoType」轉給主程式（SIGTERM 走安全結束），自己再結束。
final class QuitEventForwarder: NSObject {
    @objc func handleQuit(_ event: NSAppleEventDescriptor, withReplyEvent reply: NSAppleEventDescriptor) {
        forwardQuitToShuoType()
    }
}

// Entry

try? FileManager.default.createDirectory(
    atPath: SHUOTYPE_DIR,
    withIntermediateDirectories: true,
    attributes: [.posixPermissions: 0o700]
)
let lockFD = Darwin.open(SHUOTYPE_DIR + "/indicator.lock", O_CREAT | O_RDWR, 0o600)
guard lockFD >= 0, flock(lockFD, LOCK_EX | LOCK_NB) == 0 else {
    exit(0)
}
// 拿到 lock 就先盯住主程式，再建視窗、選單列和 socket：這段初始化期間主程式結束也收得到。
let parentWatcher: ParentWatcher? = {
    guard CommandLine.arguments.count > 1, let pid = pid_t(CommandLine.arguments[1]) else { return nil }
    return ParentWatcher(pid: pid)
}()

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let indicator = IndicatorWindow()
let menuBar = MenuBarController(indicator: indicator)
let server = SocketServer(path: SHUOTYPE_DIR + "/indicator.sock")
indicator.onButton = { server.send($0) }
guard server.start(indicator: indicator, menu: menuBar) else {
    exit(1)
}
atexit { server.stop() }
let quitForwarder = QuitEventForwarder()
// NSApplication 在 finishLaunching 時會裝自己的 quit 處理；Apple 建議在 willFinishLaunching 時蓋過。
let quitObserver = NotificationCenter.default.addObserver(
    forName: NSApplication.willFinishLaunchingNotification, object: app, queue: nil
) { _ in
    NSAppleEventManager.shared().setEventHandler(
        quitForwarder,
        andSelector: #selector(QuitEventForwarder.handleQuit(_:withReplyEvent:)),
        forEventClass: AEEventClass(kCoreEventClass),
        andEventID: AEEventID(kAEQuitApplication)
    )
}
app.run()
