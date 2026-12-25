import AppKit
import Foundation
import QuartzCore

/// Borderless floating island panel that NEVER steals keyboard focus in voice mode,
/// and activates key focus ONLY while the inline 1-line keyboard drawer is expanded.
private final class FloatingIslandPanel: NSPanel {
    var allowsKeyFocus: Bool = false
    var onEscapePressed: (@MainActor () -> Void)?

    override var canBecomeKey: Bool { allowsKeyFocus }
    override var canBecomeMain: Bool { false }

    override func cancelOperation(_ sender: Any?) {
        Task { @MainActor [weak self] in
            self?.onEscapePressed?()
        }
    }
}

/// 44×44 pt Skydive Aurora Liquid Glass reactive audio orb with rotating conic micro-halo
/// and 5 organic glowing waveform bars. Immediately stops all timers & CoreAnimation layers
/// when hidden or muted so idle CPU stays strictly 0.0%.
@MainActor
private final class LiveAudioOrbView: NSView {
    private let bgLayer = CAGradientLayer()
    private let conicHaloLayer = CAGradientLayer()
    private let conicHaloMask = CAShapeLayer()
    private let rimLayer = CAShapeLayer()
    private let pulseLayer = CAShapeLayer()
    private var barLayers: [CALayer] = []
    private var displayTimer: Timer?
    private var tracking: NSTrackingArea?
    private var isHovering: Bool = false

    private var phase: LiveVoicePhase = .closed
    private var targetLevel: CGFloat = 0
    private var smoothedLevel: CGFloat = 0
    private var animTime: Double = 0

    var isInterruptible: Bool = false {
        didSet {
            guard oldValue != isInterruptible else { return }
            if !isInterruptible && isHovering {
                isHovering = false
                NSCursor.arrow.set()
            }
            updateRimHoverHighlight()
        }
    }
    var onInterruptTapped: (@MainActor () -> Void)?

    private let barWeights: [CGFloat] = [0.58, 0.86, 1.0, 0.84, 0.56]
    private let barPhaseOffsets: [Double] = [0.0, 0.9, 1.8, 2.7, 3.6]

    override var mouseDownCanMoveWindow: Bool { !isInterruptible }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = false

        let radius = min(frameRect.width, frameRect.height) / 2.0

        bgLayer.frame = bounds
        bgLayer.cornerRadius = radius
        bgLayer.masksToBounds = true
        bgLayer.startPoint = CGPoint(x: 0.2, y: 1.0)
        bgLayer.endPoint = CGPoint(x: 0.8, y: 0.0)
        layer?.addSublayer(bgLayer)

        // Rotating micro-conic aurora halo ring (stopped on mute/close -> 0.0% idle CPU)
        conicHaloLayer.type = .conic
        conicHaloLayer.frame = bounds.insetBy(dx: -1.5, dy: -1.5)
        conicHaloLayer.startPoint = CGPoint(x: 0.5, y: 0.5)
        conicHaloLayer.endPoint = CGPoint(x: 0.5, y: 0.0)
        conicHaloMask.frame = conicHaloLayer.bounds
        conicHaloMask.path = CGPath(ellipseIn: conicHaloLayer.bounds.insetBy(dx: 1.4, dy: 1.4), transform: nil)
        conicHaloMask.fillColor = nil
        conicHaloMask.strokeColor = NSColor.white.cgColor
        conicHaloMask.lineWidth = 2.0
        conicHaloLayer.mask = conicHaloMask
        conicHaloLayer.opacity = 0.85
        layer?.addSublayer(conicHaloLayer)

        rimLayer.frame = bounds
        rimLayer.path = CGPath(ellipseIn: bounds.insetBy(dx: 0.75, dy: 0.75), transform: nil)
        rimLayer.fillColor = nil
        rimLayer.lineWidth = 0.85
        layer?.addSublayer(rimLayer)

        pulseLayer.frame = bounds
        pulseLayer.path = CGPath(ellipseIn: bounds.insetBy(dx: 0.5, dy: 0.5), transform: nil)
        pulseLayer.fillColor = NSColor(calibratedRed: 0.22, green: 0.90, blue: 0.98, alpha: 0.24).cgColor
        pulseLayer.strokeColor = NSColor(calibratedRed: 0.35, green: 0.96, blue: 1.0, alpha: 0.95).cgColor
        pulseLayer.lineWidth = 1.8
        pulseLayer.opacity = 0.0
        layer?.addSublayer(pulseLayer)

        let barWidth: CGFloat = 3.0
        let barSpacing: CGFloat = 3.2
        let totalWidth = CGFloat(barWeights.count) * barWidth + CGFloat(barWeights.count - 1) * barSpacing
        let startX = (bounds.width - totalWidth) / 2.0

        for i in 0..<barWeights.count {
            let bar = CALayer()
            let x = startX + CGFloat(i) * (barWidth + barSpacing)
            bar.frame = CGRect(x: x, y: (bounds.height - 6.0) / 2.0, width: barWidth, height: 6.0)
            bar.cornerRadius = barWidth / 2.0
            bar.backgroundColor = NSColor.white.withAlphaComponent(0.95).cgColor
            bar.shadowOpacity = 0.75
            bar.shadowRadius = 4.0
            bar.shadowOffset = .zero
            layer?.addSublayer(bar)
            barLayers.append(bar)
        }

        applyPhaseAppearance(.listening)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking {
            removeTrackingArea(tracking)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeAlways],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        self.tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        isHovering = true
        if isInterruptible {
            NSCursor.pointingHand.set()
            updateRimHoverHighlight()
        }
    }

    override func mouseExited(with event: NSEvent) {
        isHovering = false
        NSCursor.arrow.set()
        updateRimHoverHighlight()
    }

    override func mouseDown(with event: NSEvent) {
        if isInterruptible {
            flashInterruptPulse()
            onInterruptTapped?()
        } else {
            super.mouseDown(with: event)
        }
    }

    func flashInterruptPulse() {
        pulseLayer.removeAllAnimations()
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.94
        scale.toValue = 1.34
        scale.duration = 0.30
        scale.timingFunction = CAMediaTimingFunction(name: .easeOut)

        let opacity = CABasicAnimation(keyPath: "opacity")
        opacity.fromValue = 0.95
        opacity.toValue = 0.0
        opacity.duration = 0.30
        opacity.timingFunction = CAMediaTimingFunction(name: .easeOut)

        let group = CAAnimationGroup()
        group.animations = [scale, opacity]
        group.duration = 0.30
        group.isRemovedOnCompletion = true
        pulseLayer.add(group, forKey: "interruptPulse")
    }

    private func updateRimHoverHighlight() {
        let primary = Self.phaseAccentColor(phase)
        CATransaction.begin()
        CATransaction.setAnimationDuration(0.14)
        if isInterruptible && isHovering {
            rimLayer.strokeColor = NSColor(calibratedRed: 0.42, green: 0.96, blue: 1.0, alpha: 0.95).cgColor
            rimLayer.lineWidth = 1.8
        } else {
            rimLayer.strokeColor = primary.withAlphaComponent(0.62).cgColor
            rimLayer.lineWidth = 1.1
        }
        CATransaction.commit()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setPhase(_ newPhase: LiveVoicePhase) {
        phase = newPhase
        applyPhaseAppearance(newPhase)
        if newPhase == .closed || newPhase == .muted {
            targetLevel = 0
            smoothedLevel = 0
            stopAnimating()
            renderStaticBars(muted: newPhase == .muted)
        } else {
            startAnimatingIfNeeded()
        }
    }

    func setAudioLevel(_ level: Float) {
        targetLevel = CGFloat(min(1.0, max(0.0, level)))
    }

    func startAnimatingIfNeeded() {
        if phase != .closed && phase != .muted && conicHaloLayer.animation(forKey: "orbSpin") == nil {
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0.0
            spin.toValue = Double.pi * 2.0
            spin.duration = (phase == .speaking) ? 2.4 : (phase == .thinking ? 3.2 : 5.4)
            spin.repeatCount = .infinity
            spin.isRemovedOnCompletion = false
            spin.timingFunction = CAMediaTimingFunction(name: .linear)
            conicHaloLayer.add(spin, forKey: "orbSpin")
        }
        guard displayTimer == nil, phase != .closed, phase != .muted else { return }
        displayTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tickFrame()
            }
        }
        if let timer = displayTimer {
            RunLoop.main.add(timer, forMode: .common)
        }
    }

    func stopAnimating() {
        displayTimer?.invalidate()
        displayTimer = nil
        conicHaloLayer.removeAllAnimations()
    }

    private func applyPhaseAppearance(_ p: LiveVoicePhase) {
        let primary = Self.phaseAccentColor(p)
        let secondary = Self.phaseSecondaryColor(p)
        let auroraPalette: AuroraPalette
        switch p {
        case .speaking: auroraPalette = .active
        case .thinking, .executing: auroraPalette = .observing
        case .transcribing: auroraPalette = .approval
        case .error: auroraPalette = .stopped
        case .muted: auroraPalette = .muted
        case .connecting, .listening, .closed: auroraPalette = .observing
        }

        CATransaction.begin()
        CATransaction.setAnimationDuration(0.22)
        bgLayer.colors = [
            primary.withAlphaComponent(0.36).cgColor,
            secondary.withAlphaComponent(0.18).cgColor
        ]
        conicHaloLayer.colors = auroraPalette.conicWrapColors
        conicHaloLayer.locations = auroraPalette.conicWrapLocations
        conicHaloLayer.opacity = (p == .muted || p == .closed) ? 0.25 : 0.92
        rimLayer.strokeColor = NSColor.white.withAlphaComponent((p == .muted) ? 0.22 : 0.45).cgColor
        layer?.shadowColor = primary.cgColor
        layer?.shadowOpacity = (p == .muted || p == .closed) ? 0.0 : 0.52
        layer?.shadowRadius = (p == .speaking) ? 13.0 : 8.5
        layer?.shadowOffset = .zero

        let barColor = (p == .muted)
            ? NSColor.white.withAlphaComponent(0.38).cgColor
            : NSColor.white.withAlphaComponent(0.96).cgColor
        for bar in barLayers {
            bar.backgroundColor = barColor
            bar.shadowColor = primary.cgColor
        }
        CATransaction.commit()
    }

    private func renderStaticBars(muted: Bool) {
        let h: CGFloat = muted ? 4.0 : 6.0
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for bar in barLayers {
            var f = bar.frame
            f.size.height = h
            f.origin.y = (bounds.height - h) / 2.0
            bar.frame = f
        }
        CATransaction.commit()
    }

    private func tickFrame() {
        animTime += 1.0 / 60.0
        let attack: CGFloat = targetLevel > smoothedLevel ? 0.34 : 0.14
        smoothedLevel += (targetLevel - smoothedLevel) * attack

        let minHeight: CGFloat = 4.5
        let maxHeight: CGFloat = 23.0

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (idx, bar) in barLayers.enumerated() {
            let weight = barWeights[idx]
            let offset = barPhaseOffsets[idx]
            let height: CGFloat

            switch phase {
            case .speaking:
                let wave = CGFloat(sin(animTime * 9.5 + offset) * 0.5 + 0.5)
                let energy = max(0.30, smoothedLevel * 1.15)
                let combined = min(1.0, energy * 0.72 + wave * 0.38)
                height = minHeight + (maxHeight - minHeight) * combined * weight

            case .transcribing:
                let sweep = CGFloat(sin(animTime * 6.5 - Double(idx) * 0.65) * 0.5 + 0.5)
                height = minHeight + (14.5 - minHeight) * sweep * (0.65 + weight * 0.35)

            case .thinking:
                let shimmer = CGFloat(sin(animTime * 5.4 + Double(idx) * 0.72) * 0.5 + 0.5)
                height = minHeight + (15.5 - minHeight) * (0.25 + shimmer * 0.75) * weight

            case .executing:
                let pulse = CGFloat(sin(animTime * 4.8 + Double(idx) * 0.55) * 0.5 + 0.5)
                let levelBoost = smoothedLevel * 0.45
                height = minHeight + (17.0 - minHeight) * min(1.0, (0.28 + pulse * 0.45 + levelBoost)) * weight

            case .connecting:
                let breathe = CGFloat(sin(animTime * 3.2 + offset) * 0.5 + 0.5)
                height = minHeight + 6.0 * breathe * weight

            case .error:
                let gentle = CGFloat(sin(animTime * 3.0) * 0.5 + 0.5)
                height = minHeight + 5.0 * gentle * weight

            case .listening:
                let idleBreathe = CGFloat(sin(animTime * 2.4 + offset) * 0.5 + 0.5)
                let reactive = min(1.0, smoothedLevel * 1.05)
                let combined = max(idleBreathe * 0.24, reactive * 0.85 + idleBreathe * 0.12)
                height = minHeight + (maxHeight - minHeight) * combined * weight

            case .muted, .closed:
                height = 4.0
            }

            var f = bar.frame
            f.size.height = height
            f.origin.y = (bounds.height - height) / 2.0
            bar.frame = f
        }
        CATransaction.commit()
    }

    static func phaseAccentColor(_ phase: LiveVoicePhase) -> NSColor {
        switch phase {
        case .speaking:
            return AuroraPalette.cyan.nsColor
        case .transcribing:
            return AuroraPalette.amber.nsColor
        case .thinking:
            return AuroraPalette.violet.nsColor
        case .executing:
            return AuroraPalette.sky.nsColor
        case .muted:
            return AuroraPalette.slate.nsColor
        case .error:
            return AuroraPalette.rose.nsColor
        case .connecting, .listening, .closed:
            return AuroraPalette.teal.nsColor
        }
    }

    static func phaseSecondaryColor(_ phase: LiveVoicePhase) -> NSColor {
        switch phase {
        case .speaking:
            return AuroraPalette.magenta.nsColor
        case .transcribing:
            return AuroraPalette.coral.nsColor
        case .thinking:
            return AuroraPalette.indigo.nsColor
        case .executing:
            return AuroraPalette.indigo.nsColor
        case .muted:
            return NSColor(srgbRed: 0.39, green: 0.45, blue: 0.55, alpha: 1.0)
        case .error:
            return AuroraPalette.coral.nsColor
        case .connecting, .listening, .closed:
            return AuroraPalette.cyan.nsColor
        }
    }
}

/// Sleek circular 30×30 pt Liquid Glass icon button with hover highlight.
@MainActor
private final class IslandIconButton: NSButton {
    private var normalBg: CGColor
    private var hoverBg: CGColor
    private var borderCg: CGColor
    private var tracking: NSTrackingArea?

    init(
        frame: NSRect,
        symbolName: String,
        accessibilityLabel: String,
        normalBg: NSColor,
        hoverBg: NSColor,
        borderColor: NSColor,
        tintColor: NSColor
    ) {
        self.normalBg = normalBg.cgColor
        self.hoverBg = hoverBg.cgColor
        self.borderCg = borderColor.cgColor
        super.init(frame: frame)

        isBordered = false
        title = ""
        bezelStyle = .regularSquare
        imagePosition = .imageOnly
        contentTintColor = tintColor
        toolTip = accessibilityLabel
        setAccessibilityLabel(accessibilityLabel)
        wantsLayer = true
        layer?.cornerRadius = min(frame.width, frame.height) / 2.0
        layer?.backgroundColor = self.normalBg
        layer?.borderWidth = 0.85
        layer?.borderColor = self.borderCg

        setSymbol(symbolName)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setSymbol(_ name: String) {
        let cfg = NSImage.SymbolConfiguration(pointSize: 13.0, weight: .semibold)
        image = NSImage(systemSymbolName: name, accessibilityDescription: toolTip)?
            .withSymbolConfiguration(cfg)
    }

    func updateStyle(normalBg: NSColor, hoverBg: NSColor, borderColor: NSColor, tintColor: NSColor) {
        self.normalBg = normalBg.cgColor
        self.hoverBg = hoverBg.cgColor
        self.borderCg = borderColor.cgColor
        self.contentTintColor = tintColor
        layer?.backgroundColor = self.normalBg
        layer?.borderColor = self.borderCg
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking {
            removeTrackingArea(tracking)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeAlways],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        self.tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        layer?.backgroundColor = hoverBg
    }

    override func mouseExited(with event: NSEvent) {
        layer?.backgroundColor = normalBg
    }
}

/// OpenAI Skydive-Style Borderless Frosted Liquid Glass Live Voice Floating Island.
/// Zero title bar, zero dropdowns, zero textarea, zero manual Record/Execute buttons.
@MainActor
final class VoicePanelController: NSObject, NSTextFieldDelegate {
    private let panel: FloatingIslandPanel
    private let rootView: NSView
    private let glassView: NSVisualEffectView
    private let sheenLayer = CAGradientLayer()
    private let auraLayer = CAGradientLayer()
    private let rimGradient = CAGradientLayer()
    private let rimMask = CAShapeLayer()
    private var lastMaskSize: NSSize = .zero
    private var lastMaskRadius: CGFloat = -1

    private let orbView: LiveAudioOrbView
    private let primaryLabel: NSTextField
    private let secondaryLabel: NSTextField
    private let micButton: IslandIconButton
    private let keyboardButton: IslandIconButton
    private let closeButton: IslandIconButton

    private let keyboardDrawer: NSView
    private let keyboardInput: NSTextField
    private let keyboardSendButton: IslandIconButton

    private let client: OverlayClient
    private var transport: LiveVoiceTransport
    private var usingCloudRealtime: Bool = false
    private var activeCallbacks: LiveVoiceTransportCallbacks?
    private var locale: String
    private var strings: OverlayStrings
    private var daemonConfig: DaemonConfigSnapshot?

    private let islandWidth: CGFloat = 440
    private let compactHeight: CGFloat = 68
    private let expandedHeight: CGFloat = 116
    private let compactRadius: CGFloat = 34
    private let expandedRadius: CGFloat = 24

    private var isOpen: Bool = false
    private var isKeyboardExpanded: Bool = false
    private var hasPositionedOnce: Bool = false
    private var currentPhase: LiveVoicePhase = .closed
    private var hideGeneration: UInt64 = 0
    private var bargeInResetTask: Task<Void, Never>?

    var isPanelOpen: Bool { isOpen }
    var onVisibilityChanged: (@MainActor (Bool) -> Void)?

    init(client: OverlayClient, locale: String) {
        self.client = client
        self.locale = locale
        self.strings = OverlayStrings(locale: locale)
        self.transport = LocalVadVoiceTransport(client: client, locale: locale)

        let compactRect = NSRect(x: 0, y: 0, width: islandWidth, height: compactHeight)
        let win = FloatingIslandPanel(
            contentRect: compactRect,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        win.isFloatingPanel = true
        win.level = .floating
        win.isOpaque = false
        win.backgroundColor = .clear
        win.hasShadow = true
        win.isMovableByWindowBackground = true
        win.hidesOnDeactivate = false
        win.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        win.appearance = NSAppearance(named: .darkAqua)
        win.isReleasedWhenClosed = false
        win.alphaValue = 0.0

        let root = NSView(frame: compactRect)
        root.wantsLayer = true
        root.layer?.backgroundColor = NSColor.clear.cgColor
        root.layer?.isOpaque = false
        root.autoresizingMask = [.width, .height]

        let effect = NSVisualEffectView(frame: compactRect)
        effect.material = .hudWindow
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.appearance = NSAppearance(named: .darkAqua)
        effect.wantsLayer = true
        effect.layer?.backgroundColor = NSColor.clear.cgColor
        effect.layer?.isOpaque = false
        effect.layer?.cornerRadius = compactRadius
        effect.layer?.masksToBounds = true
        effect.autoresizingMask = [.width, .height]

        // Liquid Glass overhead sheen
        sheenLayer.colors = [
            NSColor.white.withAlphaComponent(0.14).cgColor,
            NSColor.white.withAlphaComponent(0.03).cgColor,
            NSColor.clear.cgColor
        ]
        sheenLayer.locations = [0.0, 0.45, 1.0]
        sheenLayer.startPoint = CGPoint(x: 0.5, y: 1.0)
        sheenLayer.endPoint = CGPoint(x: 0.5, y: 0.0)
        effect.layer?.addSublayer(sheenLayer)

        // Phase-reactive subtle inner aura tint
        auraLayer.startPoint = CGPoint(x: 0.0, y: 0.5)
        auraLayer.endPoint = CGPoint(x: 1.0, y: 0.5)
        effect.layer?.addSublayer(auraLayer)

        // 1px luminous aurora specular rim border (matches WindowGlowOverlay & PointerOverlay)
        rimGradient.colors = [
            AuroraPalette.cyan.nsColor.withAlphaComponent(0.54).cgColor,
            NSColor.white.withAlphaComponent(0.42).cgColor,
            AuroraPalette.violet.nsColor.withAlphaComponent(0.48).cgColor
        ]
        rimGradient.locations = [0.0, 0.5, 1.0]
        rimGradient.startPoint = CGPoint(x: 0.0, y: 0.5)
        rimGradient.endPoint = CGPoint(x: 1.0, y: 0.5)
        rimMask.fillColor = nil
        rimMask.strokeColor = NSColor.white.cgColor
        rimMask.lineWidth = 1.0
        rimGradient.mask = rimMask
        effect.layer?.addSublayer(rimGradient)

        // Column 1 (Left 44×44): Live Reactive Liquid-Glass Audio Orb
        let orb = LiveAudioOrbView(frame: NSRect(x: 12, y: 12, width: 44, height: 44))

        // Column 2 (Center flex, 2 lines max)
        let primary = NSTextField(labelWithString: strings.islandListening)
        primary.font = NSFont.systemFont(ofSize: 13.5, weight: .semibold)
        primary.textColor = NSColor.white.withAlphaComponent(0.96)
        primary.lineBreakMode = .byTruncatingTail
        primary.maximumNumberOfLines = 1
        primary.cell?.truncatesLastVisibleLine = true

        let secondary = NSTextField(labelWithString: "Apple SpeechAnalyzer · \(strings.islandAutoEndpointHint)")
        secondary.font = NSFont.systemFont(ofSize: 10.5, weight: .medium)
        secondary.textColor = NSColor.white.withAlphaComponent(0.58)
        secondary.lineBreakMode = .byTruncatingTail
        secondary.maximumNumberOfLines = 1
        secondary.cell?.truncatesLastVisibleLine = true

        // Column 3 (Right: 3 sleek 30×30 circular icon buttons)
        let neutralBg = NSColor.white.withAlphaComponent(0.11)
        let neutralHover = NSColor.white.withAlphaComponent(0.20)
        let neutralBorder = NSColor.white.withAlphaComponent(0.18)

        let micBtn = IslandIconButton(
            frame: NSRect(x: 0, y: 0, width: 30, height: 30),
            symbolName: "mic.fill",
            accessibilityLabel: strings.islandMicTooltip,
            normalBg: neutralBg,
            hoverBg: neutralHover,
            borderColor: neutralBorder,
            tintColor: NSColor.white.withAlphaComponent(0.94)
        )

        let kbBtn = IslandIconButton(
            frame: NSRect(x: 0, y: 0, width: 30, height: 30),
            symbolName: "keyboard",
            accessibilityLabel: strings.islandKeyboardTooltip,
            normalBg: neutralBg,
            hoverBg: neutralHover,
            borderColor: neutralBorder,
            tintColor: NSColor.white.withAlphaComponent(0.88)
        )

        let closeBtn = IslandIconButton(
            frame: NSRect(x: 0, y: 0, width: 30, height: 30),
            symbolName: "xmark",
            accessibilityLabel: strings.islandCloseTooltip,
            normalBg: NSColor(calibratedRed: 0.92, green: 0.27, blue: 0.29, alpha: 0.34),
            hoverBg: NSColor(calibratedRed: 0.94, green: 0.29, blue: 0.31, alpha: 0.56),
            borderColor: NSColor(calibratedRed: 1.0, green: 0.48, blue: 0.48, alpha: 0.42),
            tintColor: NSColor.white.withAlphaComponent(0.96)
        )

        // Optional inline 1-line frosted keyboard drawer (hidden by default)
        let drawer = NSView(frame: NSRect(x: 14, y: 12, width: islandWidth - 28, height: 34))
        drawer.wantsLayer = true
        drawer.layer?.cornerRadius = 12
        drawer.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.08).cgColor
        drawer.layer?.borderWidth = 0.85
        drawer.layer?.borderColor = NSColor.white.withAlphaComponent(0.16).cgColor
        drawer.isHidden = true
        drawer.alphaValue = 0.0

        let input = NSTextField(frame: NSRect(x: 10, y: 6, width: drawer.bounds.width - 48, height: 22))
        input.isBordered = false
        input.isBezeled = false
        input.drawsBackground = false
        input.focusRingType = .none
        input.font = NSFont.systemFont(ofSize: 12.5, weight: .regular)
        input.textColor = NSColor.white.withAlphaComponent(0.96)
        input.placeholderAttributedString = NSAttributedString(
            string: strings.islandKeyboardPlaceholder,
            attributes: [
                .font: NSFont.systemFont(ofSize: 12.0, weight: .regular),
                .foregroundColor: NSColor.white.withAlphaComponent(0.45)
            ]
        )
        input.lineBreakMode = .byTruncatingHead
        input.usesSingleLineMode = true

        let sendBtn = IslandIconButton(
            frame: NSRect(x: drawer.bounds.width - 30, y: 4, width: 26, height: 26),
            symbolName: "arrow.up",
            accessibilityLabel: strings.executeButton,
            normalBg: NSColor(calibratedRed: 0.22, green: 0.78, blue: 0.94, alpha: 0.45),
            hoverBg: NSColor(calibratedRed: 0.24, green: 0.84, blue: 0.98, alpha: 0.70),
            borderColor: NSColor.white.withAlphaComponent(0.28),
            tintColor: .white
        )

        drawer.addSubview(input)
        drawer.addSubview(sendBtn)

        effect.addSubview(orb)
        effect.addSubview(primary)
        effect.addSubview(secondary)
        effect.addSubview(micBtn)
        effect.addSubview(kbBtn)
        effect.addSubview(closeBtn)
        effect.addSubview(drawer)
        root.addSubview(effect)
        win.contentView = root

        self.panel = win
        self.rootView = root
        self.glassView = effect
        self.orbView = orb
        self.primaryLabel = primary
        self.secondaryLabel = secondary
        self.micButton = micBtn
        self.keyboardButton = kbBtn
        self.closeButton = closeBtn
        self.keyboardDrawer = drawer
        self.keyboardInput = input
        self.keyboardSendButton = sendBtn

        super.init()

        input.delegate = self
        micBtn.target = self
        micBtn.action = #selector(micTogglePressed)
        kbBtn.target = self
        kbBtn.action = #selector(keyboardTogglePressed)
        closeBtn.target = self
        closeBtn.action = #selector(closePressed)
        sendBtn.target = self
        sendBtn.action = #selector(keyboardSendPressed)

        win.onEscapePressed = { [weak self] in
            guard let self else { return }
            if self.isKeyboardExpanded {
                self.setKeyboardExpanded(false, animated: true)
            }
        }

        orb.onInterruptTapped = { [weak self] in
            self?.handleOrbInterruptTapped()
        }

        layoutIslandSubviews(height: compactHeight, cornerRadius: compactRadius)
        applyPhaseAura(.listening)
    }

    // MARK: - Public Lifecycle & External Control

    func setLocale(_ locale: String) {
        self.locale = locale
        strings = OverlayStrings(locale: locale)
        transport.setLocale(locale)
        micButton.toolTip = strings.islandMicTooltip
        keyboardButton.toolTip = strings.islandKeyboardTooltip
        closeButton.toolTip = strings.islandCloseTooltip
        refreshOrbInterruptibility()
        keyboardInput.placeholderAttributedString = NSAttributedString(
            string: strings.islandKeyboardPlaceholder,
            attributes: [
                .font: NSFont.systemFont(ofSize: 12.0, weight: .regular),
                .foregroundColor: NSColor.white.withAlphaComponent(0.45)
            ]
        )
        refreshSecondaryLine()
        if currentPhase == .listening {
            primaryLabel.stringValue = strings.islandListening
        } else if currentPhase == .muted {
            primaryLabel.stringValue = strings.islandMuted
        }
    }

    func preloadDaemonConfig() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            if let status = await self.client.fetchStatus(), let cfg = status.config {
                self.applyDaemonConfig(cfg)
            }
        }
    }

    func applyDaemonConfig(_ cfg: DaemonConfigSnapshot) {
        daemonConfig = cfg
        let wantsRealtime = cfg.voiceEngine == "cloud-realtime"
        if wantsRealtime != usingCloudRealtime {
            switchTransport(toCloudRealtime: wantsRealtime, config: cfg)
        } else {
            transport.updateDaemonConfig(cfg)
        }
        refreshSecondaryLine()
    }

    private func switchTransport(toCloudRealtime: Bool, config: DaemonConfigSnapshot?) {
        let wasOpen = isOpen
        let savedCallbacks = activeCallbacks
        if wasOpen {
            if let local = transport as? LocalVadVoiceTransport {
                local.stop(reportClosed: false)
            } else {
                transport.stop()
            }
        }
        usingCloudRealtime = toCloudRealtime
        if toCloudRealtime {
            transport = CloudRealtimeVoiceTransport(client: client, locale: locale)
        } else {
            transport = LocalVadVoiceTransport(client: client, locale: locale)
        }
        if wasOpen, let savedCallbacks {
            transport.start(config: config, callbacks: savedCallbacks)
        }
    }

    func toggle() {
        if isOpen {
            hide()
        } else {
            show()
        }
    }

    func show() {
        if isOpen {
            panel.orderFrontRegardless()
            return
        }
        isOpen = true
        onVisibilityChanged?(true)
        hideGeneration &+= 1
        let showGen = hideGeneration
        setKeyboardExpanded(false, animated: false)

        if !hasPositionedOnce {
            positionBottomCenterAboveDock()
            hasPositionedOnce = true
        }

        let targetOrigin = panel.frame.origin
        panel.setFrameOrigin(NSPoint(x: targetOrigin.x, y: targetOrigin.y - 8.0))
        panel.alphaValue = 0.0
        panel.orderFrontRegardless()
        panel.invalidateShadow()

        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.22
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().alphaValue = 1.0
            panel.animator().setFrameOrigin(targetOrigin)
        }

        primaryLabel.stringValue = usingCloudRealtime ? strings.islandRealtimeConnecting : strings.islandConnecting
        refreshSecondaryLine()
        orbView.setPhase(.connecting)
        applyPhaseAura(.connecting)

        let callbacks = LiveVoiceTransportCallbacks(
            onPhaseChanged: { [weak self] nextPhase in
                self?.handlePhaseChanged(nextPhase)
            },
            onAudioLevel: { [weak self] level in
                self?.orbView.setAudioLevel(level)
            },
            onSubtitleChanged: { [weak self] partial, final in
                self?.handleSubtitleChanged(partial: partial, final: final)
            },
            onActionStatus: { [weak self] status in
                guard let self, let status, !status.isEmpty else { return }
                let isBargeInBanner = (status == self.strings.islandBargeIn || status == self.strings.islandInterruptedPrompt)
                if !isBargeInBanner {
                    self.bargeInResetTask?.cancel()
                    self.bargeInResetTask = nil
                }
                self.primaryLabel.stringValue = status
                self.primaryLabel.toolTip = status
                if isBargeInBanner {
                    self.scheduleBargeInBannerClear(expectedBanner: status)
                }
            },
            onBargeInTriggered: { [weak self] in
                guard let self else { return }
                self.orbView.flashInterruptPulse()
                if !self.transport.isMuted {
                    self.handlePhaseChanged(.listening)
                }
                let banner = self.strings.islandBargeIn
                self.primaryLabel.stringValue = banner
                self.primaryLabel.toolTip = banner
                self.refreshOrbInterruptibility()
                self.refreshSecondaryLine()
                self.scheduleBargeInBannerClear(expectedBanner: banner)
            }
        )
        activeCallbacks = callbacks

        if let knownConfig = daemonConfig {
            startTransportForConfig(knownConfig, callbacks: callbacks)
            Task { @MainActor [weak self] in
                guard let self, self.isOpen, self.hideGeneration == showGen else { return }
                if let status = await self.client.fetchStatus(), let cfg = status.config {
                    guard self.isOpen, self.hideGeneration == showGen else { return }
                    self.applyDaemonConfig(cfg)
                }
            }
        } else {
            // Fetch daemon config BEFORE starting a transport so cloud-realtime does not
            // transiently start LocalVadVoiceTransport and emit a racing closed voice/state.
            Task { @MainActor [weak self] in
                guard let self else { return }
                let fetchedConfig = await self.client.fetchStatus()?.config
                guard self.isOpen, self.hideGeneration == showGen else { return }
                if let fetchedConfig {
                    self.daemonConfig = fetchedConfig
                }
                self.startTransportForConfig(self.daemonConfig, callbacks: callbacks)
            }
        }
    }

    private func startTransportForConfig(_ cfg: DaemonConfigSnapshot?, callbacks: LiveVoiceTransportCallbacks) {
        let wantsRealtime = cfg?.voiceEngine == "cloud-realtime"
        if wantsRealtime != usingCloudRealtime {
            usingCloudRealtime = wantsRealtime
            transport = wantsRealtime
                ? CloudRealtimeVoiceTransport(client: client, locale: locale)
                : LocalVadVoiceTransport(client: client, locale: locale)
        }
        primaryLabel.stringValue = usingCloudRealtime ? strings.islandRealtimeConnecting : strings.islandConnecting
        refreshSecondaryLine()
        transport.start(config: cfg, callbacks: callbacks)
    }

    func hide() {
        guard isOpen else {
            orbView.stopAnimating()
            panel.orderOut(nil)
            return
        }
        isOpen = false
        onVisibilityChanged?(false)
        bargeInResetTask?.cancel()
        bargeInResetTask = nil
        setKeyboardExpanded(false, animated: false)
        transport.stop()
        orbView.setPhase(.closed)
        currentPhase = .closed

        hideGeneration &+= 1
        let gen = hideGeneration
        let targetOrigin = NSPoint(x: panel.frame.origin.x, y: panel.frame.origin.y - 8.0)
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.18
            ctx.timingFunction = CAMediaTimingFunction(name: .easeIn)
            panel.animator().alphaValue = 0.0
            panel.animator().setFrameOrigin(targetOrigin)
        }, completionHandler: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.hideGeneration == gen, !self.isOpen else { return }
                self.panel.orderOut(nil)
                // Restore vertical anchor so next show() opens in the same spot
                let restored = NSPoint(x: self.panel.frame.origin.x, y: targetOrigin.y + 8.0)
                self.panel.setFrameOrigin(restored)
            }
        })
    }

    func shutdown() {
        let wasOpen = isOpen
        isOpen = false
        if wasOpen { onVisibilityChanged?(false) }
        bargeInResetTask?.cancel()
        bargeInResetTask = nil
        hideGeneration &+= 1
        setKeyboardExpanded(false, animated: false)
        transport.stop()
        orbView.stopAnimating()
        panel.alphaValue = 0.0
        panel.orderOut(nil)
    }

    // MARK: - SSE Event Sync

    func handle(hint: OverlayHintEvent) {
        switch hint.kind {
        case "voice_panel_open", "voice_open":
            if let loc = hint.label, !loc.isEmpty {
                setLocale(loc)
            }
            show()
        case "voice_panel_close", "voice_close":
            hide()
        case "voice_panel_toggle", "voice_toggle":
            if let loc = hint.label, !loc.isEmpty {
                setLocale(loc)
            }
            toggle()
        case "hud_status":
            guard isOpen else { return }
            let st = hint.state ?? ""
            if st == "running" || st == "preview" {
                let text = hint.stepText?.trimmingCharacters(in: .whitespacesAndNewlines)
                transport.setExecuting(true, statusText: text)
            } else if st == "done" {
                let ms = hint.elapsedMs ?? 0
                let text = ms > 0 ? strings.islandDone(ms: ms) : (hint.stepText ?? strings.islandListening)
                transport.setExecuting(false, statusText: text)
            } else if st == "stopped" {
                transport.setExecuting(false, statusText: strings.stoppedToast)
            }
        default:
            break
        }
    }

    func handle(runEvent: DaemonRunEvent) {
        guard isOpen else { return }
        switch runEvent {
        case .runStarted(_, let goal, _):
            let label = goal.trimmingCharacters(in: .whitespacesAndNewlines)
            transport.setExecuting(true, statusText: label.isEmpty ? strings.islandExecuting : label)

        case .step(_, let verb, let target, _):
            let concise = "\(verb) \(target)".trimmingCharacters(in: .whitespacesAndNewlines)
            if !concise.isEmpty {
                primaryLabel.stringValue = concise
            }

        case .runFinished(_, let status, let totalMs, let summary, let reason):
            let doneLabel: String
            if status == "ok" || status == "preview", let ms = totalMs {
                doneLabel = strings.islandDone(ms: ms)
            } else if let s = summary ?? reason, !s.isEmpty {
                doneLabel = s
            } else {
                let labels = ["draft":"仅草稿", "filled":"已填入", "verified":"已验证", "executed":"已执行",
                              "sent-unverified":"发送待核实", "unverified":"待核实", "aborted":"已中断"]
                doneLabel = labels[status] ?? status
            }
            transport.setExecuting(false, statusText: doneLabel)

        case .emergencyStop:
            transport.setExecuting(false, statusText: strings.stoppedToast)

        case .agentHandoff(let ev):
            primaryLabel.stringValue = strings.islandAgentHandoff(ev.handoff.displayTarget)

        case .agentVoiceSay(let ev):
            let formatted = strings.islandAgentVoiceSay(ev.text)
            if !formatted.isEmpty {
                primaryLabel.stringValue = formatted
            }
        }
    }

    // MARK: - Transport Callbacks

    private func handlePhaseChanged(_ nextPhase: LiveVoicePhase) {
        currentPhase = nextPhase
        orbView.setPhase(nextPhase)
        applyPhaseAura(nextPhase)
        updateMicButtonAppearance(muted: nextPhase == .muted || transport.isMuted)
        refreshOrbInterruptibility()
        refreshSecondaryLine()

        if nextPhase == .listening && (primaryLabel.stringValue == strings.islandConnecting || primaryLabel.stringValue == strings.islandRealtimeConnecting) {
            primaryLabel.stringValue = strings.islandListening
        } else if nextPhase == .muted {
            primaryLabel.stringValue = strings.islandMuted
        }
    }

    private func refreshOrbInterruptibility() {
        let interruptible = isOpen && transport.canInterrupt
        orbView.isInterruptible = interruptible
        orbView.toolTip = interruptible ? strings.islandOrbInterruptTooltip : nil
    }

    private func handleOrbInterruptTapped() {
        guard isOpen, transport.canInterrupt else { return }
        transport.interrupt()
        let banner = strings.islandInterruptedPrompt
        primaryLabel.stringValue = banner
        primaryLabel.toolTip = banner
        refreshOrbInterruptibility()
        refreshSecondaryLine()
        scheduleBargeInBannerClear(expectedBanner: banner)
    }

    /// Briefly flashes the barge-in banner (~850 ms) and then smoothly restores active
    /// `listening` copy unless a newer transcript or status has already replaced it.
    private func scheduleBargeInBannerClear(expectedBanner: String) {
        bargeInResetTask?.cancel()
        bargeInResetTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 850_000_000)
            guard !Task.isCancelled, let self, self.isOpen, !self.transport.isMuted else { return }
            if self.currentPhase == .listening && self.primaryLabel.stringValue == expectedBanner {
                self.primaryLabel.stringValue = self.strings.islandListening
                self.primaryLabel.toolTip = self.strings.islandListening
            }
        }
    }

    private func handleSubtitleChanged(partial: String?, final: String?) {
        if let final, !final.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            bargeInResetTask?.cancel()
            bargeInResetTask = nil
            primaryLabel.stringValue = "“\(final.trimmingCharacters(in: .whitespacesAndNewlines))”"
        } else if let partial, !partial.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            bargeInResetTask?.cancel()
            bargeInResetTask = nil
            primaryLabel.stringValue = partial.trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }

    // MARK: - Actions

    @objc private func micTogglePressed() {
        guard isOpen else { return }
        transport.setMuted(!transport.isMuted)
        updateMicButtonAppearance(muted: transport.isMuted)
    }

    @objc private func keyboardTogglePressed() {
        guard isOpen else { return }
        let willExpand = !isKeyboardExpanded
        if willExpand && transport.canInterrupt {
            orbView.flashInterruptPulse()
            transport.interrupt()
            refreshOrbInterruptibility()
        }
        setKeyboardExpanded(willExpand, animated: true)
    }

    @objc private func closePressed() {
        hide()
    }

    @objc private func keyboardSendPressed() {
        submitKeyboardText()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            submitKeyboardText()
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            setKeyboardExpanded(false, animated: true)
            return true
        }
        return false
    }

    private func submitKeyboardText() {
        let text = keyboardInput.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            setKeyboardExpanded(false, animated: true)
            return
        }
        keyboardInput.stringValue = ""
        setKeyboardExpanded(false, animated: true)
        transport.submitTypedCommand(text)
    }

    // MARK: - Layout & Visual Polish

    private func positionBottomCenterAboveDock() {
        let screen = NSScreen.main ?? NSScreen.screens.first
        guard let visible = screen?.visibleFrame else { return }
        let x = round(visible.midX - islandWidth / 2.0)
        let y = round(visible.minY + 26.0)
        panel.setFrame(NSRect(x: x, y: y, width: islandWidth, height: compactHeight), display: true)
    }

    private func setKeyboardExpanded(_ expanded: Bool, animated: Bool) {
        guard expanded != isKeyboardExpanded || !animated else { return }
        isKeyboardExpanded = expanded
        panel.allowsKeyFocus = expanded

        let targetHeight = expanded ? expandedHeight : compactHeight
        let targetRadius = expanded ? expandedRadius : compactRadius
        var nextFrame = panel.frame
        nextFrame.size.height = targetHeight
        nextFrame.size.width = islandWidth

        // Update keyboard toggle button highlight
        if expanded {
            keyboardButton.updateStyle(
                normalBg: NSColor(calibratedRed: 0.22, green: 0.78, blue: 0.94, alpha: 0.34),
                hoverBg: NSColor(calibratedRed: 0.22, green: 0.78, blue: 0.94, alpha: 0.50),
                borderColor: NSColor(calibratedRed: 0.45, green: 0.90, blue: 1.0, alpha: 0.52),
                tintColor: .white
            )
        } else {
            keyboardButton.updateStyle(
                normalBg: NSColor.white.withAlphaComponent(0.11),
                hoverBg: NSColor.white.withAlphaComponent(0.20),
                borderColor: NSColor.white.withAlphaComponent(0.18),
                tintColor: NSColor.white.withAlphaComponent(0.88)
            )
        }

        if expanded {
            keyboardDrawer.isHidden = false
        }

        if animated {
            NSAnimationContext.runAnimationGroup({ ctx in
                ctx.duration = 0.20
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().setFrame(nextFrame, display: true)
                glassView.layer?.cornerRadius = targetRadius
                keyboardDrawer.animator().alphaValue = expanded ? 1.0 : 0.0
            }, completionHandler: { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.layoutIslandSubviews(height: targetHeight, cornerRadius: targetRadius)
                    if self.isKeyboardExpanded {
                        self.panel.makeKeyAndOrderFront(nil)
                        NSApp.activate(ignoringOtherApps: true)
                        self.panel.makeFirstResponder(self.keyboardInput)
                    } else {
                        self.keyboardDrawer.isHidden = true
                        self.panel.resignKey()
                    }
                }
            })
            layoutIslandSubviews(height: targetHeight, cornerRadius: targetRadius)
        } else {
            panel.setFrame(nextFrame, display: true)
            glassView.layer?.cornerRadius = targetRadius
            keyboardDrawer.alphaValue = expanded ? 1.0 : 0.0
            keyboardDrawer.isHidden = !expanded
            layoutIslandSubviews(height: targetHeight, cornerRadius: targetRadius)
            if !expanded {
                panel.resignKey()
            }
        }
    }

    private func layoutIslandSubviews(height: CGFloat, cornerRadius: CGFloat) {
        let bounds = NSRect(x: 0, y: 0, width: islandWidth, height: height)
        rootView.frame = bounds
        glassView.frame = bounds
        glassView.layer?.cornerRadius = cornerRadius
        updateGlassMaskIfNeeded(size: bounds.size, cornerRadius: cornerRadius)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sheenLayer.frame = bounds
        auraLayer.frame = bounds
        rimGradient.frame = bounds
        rimMask.frame = bounds
        rimMask.path = CGPath(
            roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5),
            cornerWidth: max(1, cornerRadius - 0.5),
            cornerHeight: max(1, cornerRadius - 0.5),
            transform: nil
        )
        CATransaction.commit()

        // Top row stays anchored near the top edge whether compact (68 pt) or expanded (116 pt)
        let topRowBottomY = height - compactHeight
        orbView.frame = NSRect(x: 12, y: topRowBottomY + 12, width: 44, height: 44)

        let rightMargin: CGFloat = 14
        let btnSize: CGFloat = 30
        let btnGap: CGFloat = 7
        let closeX = islandWidth - rightMargin - btnSize
        let kbX = closeX - btnGap - btnSize
        let micX = kbX - btnGap - btnSize
        let btnY = topRowBottomY + (compactHeight - btnSize) / 2.0

        micButton.frame = NSRect(x: micX, y: btnY, width: btnSize, height: btnSize)
        keyboardButton.frame = NSRect(x: kbX, y: btnY, width: btnSize, height: btnSize)
        closeButton.frame = NSRect(x: closeX, y: btnY, width: btnSize, height: btnSize)

        let textX: CGFloat = 68
        let textWidth = max(120, micX - textX - 10)
        primaryLabel.frame = NSRect(x: textX, y: topRowBottomY + 34, width: textWidth, height: 20)
        secondaryLabel.frame = NSRect(x: textX, y: topRowBottomY + 14, width: textWidth, height: 15)

        keyboardDrawer.frame = NSRect(x: 14, y: 12, width: islandWidth - 28, height: 34)
        keyboardInput.frame = NSRect(x: 10, y: 6, width: keyboardDrawer.bounds.width - 48, height: 22)
        keyboardSendButton.frame = NSRect(x: keyboardDrawer.bounds.width - 30, y: 4, width: 26, height: 26)
    }

    private func updateGlassMaskIfNeeded(size: NSSize, cornerRadius: CGFloat) {
        guard abs(size.width - lastMaskSize.width) > 0.25
            || abs(size.height - lastMaskSize.height) > 0.25
            || abs(cornerRadius - lastMaskRadius) > 0.25 else {
            return
        }
        lastMaskSize = size
        lastMaskRadius = cornerRadius
        glassView.maskImage = Self.makePillMaskImage(size: size, cornerRadius: cornerRadius)
        panel.invalidateShadow()
    }

    private static func makePillMaskImage(size: NSSize, cornerRadius: CGFloat) -> NSImage {
        SkydiveTheme.makeRoundedMask(size: size, radius: cornerRadius)
    }

    private func updateMicButtonAppearance(muted: Bool) {
        micButton.setSymbol(muted ? "mic.slash.fill" : "mic.fill")
        if muted {
            micButton.updateStyle(
                normalBg: NSColor(calibratedRed: 0.96, green: 0.62, blue: 0.22, alpha: 0.30),
                hoverBg: NSColor(calibratedRed: 0.96, green: 0.62, blue: 0.22, alpha: 0.46),
                borderColor: NSColor(calibratedRed: 1.0, green: 0.78, blue: 0.40, alpha: 0.46),
                tintColor: NSColor(calibratedRed: 1.0, green: 0.88, blue: 0.66, alpha: 0.98)
            )
        } else {
            micButton.updateStyle(
                normalBg: NSColor.white.withAlphaComponent(0.11),
                hoverBg: NSColor.white.withAlphaComponent(0.20),
                borderColor: NSColor.white.withAlphaComponent(0.18),
                tintColor: NSColor.white.withAlphaComponent(0.94)
            )
        }
    }

    private func applyPhaseAura(_ phase: LiveVoicePhase) {
        let accent = LiveAudioOrbView.phaseAccentColor(phase)
        let alphaLeft: CGFloat = (phase == .speaking) ? 0.22 : (phase == .muted ? 0.06 : 0.14)
        let alphaMid: CGFloat = (phase == .speaking) ? 0.09 : 0.04

        CATransaction.begin()
        CATransaction.setAnimationDuration(0.25)
        auraLayer.colors = [
            accent.withAlphaComponent(alphaLeft).cgColor,
            accent.withAlphaComponent(alphaMid).cgColor,
            NSColor.clear.cgColor
        ]
        auraLayer.locations = [0.0, 0.42, 1.0]
        CATransaction.commit()
    }

    private func refreshSecondaryLine() {
        let hint = usingCloudRealtime ? strings.islandRealtimeHint : strings.islandAutoEndpointHint
        secondaryLabel.stringValue = "\(transport.presetLabel) · \(hint)"
    }
}
