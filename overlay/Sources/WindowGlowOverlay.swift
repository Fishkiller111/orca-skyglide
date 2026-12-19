import AppKit
import Foundation
import QuartzCore

// MARK: - Window Glow Micro-Pill View

@MainActor
private final class WindowGlowBadgeView: NSView {
    private let effectView: NSVisualEffectView
    private let sheenLayer = CAGradientLayer()
    private let rimGradient = CAGradientLayer()
    private let rimMask = CAShapeLayer()
    private let dotLayer = CALayer()
    private let iconView = NSImageView()
    private let labelField = NSTextField(labelWithString: "")
    private let escChipView = NSView()
    private let escChipLabel = NSTextField(labelWithString: "Esc×2")

    private var currentText = ""
    private var lastMaskSize: NSSize = .zero

    override var isOpaque: Bool { false }

    override init(frame frameRect: NSRect) {
        self.effectView = NSVisualEffectView(frame: NSRect(origin: .zero, size: frameRect.size))
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = false
        layer?.backgroundColor = NSColor.clear.cgColor
        layer?.shadowColor = AuroraPalette.active.contactShadow.cgColor
        layer?.shadowOpacity = 0.42
        layer?.shadowRadius = 10.0
        layer?.shadowOffset = CGSize(width: 0, height: -2)

        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.appearance = NSAppearance(named: .darkAqua)
        effectView.wantsLayer = true
        effectView.layer?.backgroundColor = NSColor.clear.cgColor
        effectView.layer?.isOpaque = false
        effectView.layer?.masksToBounds = true
        addSubview(effectView)

        sheenLayer.colors = [
            NSColor.white.withAlphaComponent(0.16).cgColor,
            NSColor.white.withAlphaComponent(0.03).cgColor,
            NSColor.clear.cgColor
        ]
        sheenLayer.locations = [0.0, 0.5, 1.0]
        sheenLayer.startPoint = CGPoint(x: 0.5, y: 1.0)
        sheenLayer.endPoint = CGPoint(x: 0.5, y: 0.0)
        effectView.layer?.addSublayer(sheenLayer)

        rimGradient.startPoint = CGPoint(x: 0.0, y: 0.5)
        rimGradient.endPoint = CGPoint(x: 1.0, y: 0.5)
        rimMask.fillColor = nil
        rimMask.strokeColor = NSColor.white.cgColor
        rimMask.lineWidth = 1.0
        rimGradient.mask = rimMask
        effectView.layer?.addSublayer(rimGradient)

        dotLayer.cornerRadius = 3.25
        dotLayer.shadowOpacity = 0.9
        dotLayer.shadowRadius = 4.0
        dotLayer.shadowOffset = .zero
        effectView.layer?.addSublayer(dotLayer)

        iconView.imageScaling = .scaleProportionallyDown
        iconView.contentTintColor = NSColor.white.withAlphaComponent(0.88)
        effectView.addSubview(iconView)

        labelField.font = NSFont.systemFont(ofSize: 11.0, weight: .semibold)
        labelField.textColor = NSColor.white.withAlphaComponent(0.96)
        labelField.isBordered = false
        labelField.drawsBackground = false
        labelField.lineBreakMode = .byTruncatingTail
        effectView.addSubview(labelField)

        escChipView.wantsLayer = true
        escChipView.layer?.cornerRadius = 6.5
        escChipView.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.12).cgColor
        escChipView.layer?.borderWidth = 0.65
        escChipView.layer?.borderColor = NSColor.white.withAlphaComponent(0.20).cgColor
        escChipLabel.font = NSFont.monospacedSystemFont(ofSize: 9.0, weight: .medium)
        escChipLabel.textColor = NSColor.white.withAlphaComponent(0.78)
        escChipLabel.alignment = .center
        escChipLabel.isBordered = false
        escChipLabel.drawsBackground = false
        escChipView.addSubview(escChipLabel)
        effectView.addSubview(escChipView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(text: String, state: SkydiveGlowState, showEscChip: Bool) {
        let clamped = String(text.prefix(46))
        let palette = AuroraPalette.forGlowState(state)
        currentText = clamped
        labelField.stringValue = clamped
        escChipView.isHidden = !showEscChip

        iconView.image = SkydiveTheme.symbolImage(state.sfSymbolName, pointSize: 10.0, weight: .semibold)
        iconView.contentTintColor = palette.primaryAccent.nsColor

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        dotLayer.backgroundColor = palette.primaryAccent.cgColor
        dotLayer.shadowColor = palette.primaryAccent.cgColor
        rimGradient.colors = [
            palette.primaryAccent.nsColor.withAlphaComponent(0.72).cgColor,
            NSColor.white.withAlphaComponent(0.54).cgColor,
            palette.secondaryAccent.nsColor.withAlphaComponent(0.68).cgColor
        ]
        layer?.shadowColor = palette.contactShadow.cgColor
        CATransaction.commit()

        let height: CGFloat = 24.0
        let textAttrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 11.0, weight: .semibold)
        ]
        let measured = (clamped as NSString).size(withAttributes: textAttrs)
        let chipWidth: CGFloat = showEscChip ? 44.0 : 0.0
        let chipGap: CGFloat = showEscChip ? 7.0 : 0.0
        let width = min(max(ceil(measured.width) + 46.0 + chipWidth + chipGap, 110.0), 340.0)
        let size = NSSize(width: width, height: height)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        frame.size = size
        let bounds = NSRect(origin: .zero, size: size)
        let radius = height / 2.0
        effectView.frame = bounds
        effectView.layer?.cornerRadius = radius
        sheenLayer.frame = bounds
        rimGradient.frame = bounds
        rimMask.frame = bounds
        rimMask.path = CGPath(
            roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5),
            cornerWidth: radius - 0.5,
            cornerHeight: radius - 0.5,
            transform: nil
        )
        layer?.shadowPath = CGPath(roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil)

        if abs(size.width - lastMaskSize.width) > 0.25 || abs(size.height - lastMaskSize.height) > 0.25 {
            lastMaskSize = size
            effectView.maskImage = SkydiveTheme.makePillMask(size: size)
        }

        dotLayer.frame = CGRect(x: 9.5, y: (height - 6.5) / 2.0, width: 6.5, height: 6.5)
        iconView.frame = NSRect(x: 19.5, y: (height - 12.0) / 2.0, width: 12.0, height: 12.0)
        let labelX: CGFloat = 34.0
        let rightPad: CGFloat = 10.0 + chipWidth + chipGap
        labelField.frame = NSRect(
            x: labelX,
            y: (height - 15.0) / 2.0 - 0.5,
            width: max(20.0, width - labelX - rightPad),
            height: 15.0
        )
        if showEscChip {
            escChipView.frame = NSRect(x: width - chipWidth - 7.0, y: 4.5, width: chipWidth, height: 15.0)
            escChipLabel.frame = NSRect(x: 0, y: 1.5, width: chipWidth, height: 12.5)
        }
        CATransaction.commit()
    }

    func startDotPulse() {
        dotLayer.removeAnimation(forKey: "dotPulse")
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1.0
        pulse.toValue = 0.42
        pulse.duration = 0.95
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        dotLayer.add(pulse, forKey: "dotPulse")
    }

    func stopAnimations() {
        dotLayer.removeAllAnimations()
    }
}

// MARK: - Three-Layer Optical Bezel View

@MainActor
private final class WindowGlowCanvasView: NSView {
    /// Generous feathered outer padding so bloom dissipates cleanly to alpha 0 before window edge.
    static let bloomPadding: CGFloat = 36.0

    private let bloomContainer = CALayer()
    private let bloomRingLayer = CALayer()
    private let bloomGradient = CAGradientLayer()
    private let bloomMaskContainer = CALayer()
    private var bloomRingLayers: [CAShapeLayer] = []
    private let bloomOuterPunchMask = CAShapeLayer()

    // Lush inner atmospheric aurora aura bleeding softly inside window perimeter (Skydive signature!)
    private let innerAuraContainer = CALayer()
    private let innerAuraRingLayer = CALayer()
    private let innerAuraGradient = CAGradientLayer()
    private let innerAuraMaskContainer = CALayer()
    private var innerAuraRingLayers: [CAShapeLayer] = []
    private let innerAuraClipMask = CAShapeLayer()

    private let edgeContainer = CALayer()
    private let edgeGradient = CAGradientLayer()
    private let edgeStrokeMask = CAShapeLayer()

    private let innerRimLayer = CAShapeLayer()
    private let outerContrastLayer = CAShapeLayer()
    private let badgeView = WindowGlowBadgeView(frame: NSRect(x: 0, y: 0, width: 160, height: 24))

    private var currentState: SkydiveGlowState = .observing
    private var currentCornerRadius: CGFloat = SkydiveTheme.windowCornerRadius
    private var animationsActive = false

    override var isOpaque: Bool { false }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = false
        layer?.backgroundColor = NSColor.clear.cgColor

        setupLayers()
        addSubview(badgeView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    private func setupLayers() {
        guard let host = layer else { return }

        // Layer 1: Outer atmospheric multi-stop aurora bloom
        // IMPORTANT: Masks live on STATIC parent layers so ONLY the conic gradient rotates!
        bloomContainer.masksToBounds = false
        bloomRingLayer.masksToBounds = false
        bloomGradient.type = .conic
        bloomGradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        bloomGradient.endPoint = CGPoint(x: 0.5, y: 0.0)
        bloomRingLayer.addSublayer(bloomGradient)

        // Stacked concentric soft-alpha stroke rings on STATIC bloomRingLayer.mask
        // create a silky Gaussian-like multi-stop aurora halo with zero rectangular clip edge.
        let bloomSteps: [(width: CGFloat, alpha: CGFloat)] = [
            (48.0, 0.09),
            (34.0, 0.16),
            (22.0, 0.28),
            (14.0, 0.42),
            (7.0,  0.60)
        ]
        for step in bloomSteps {
            let ring = CAShapeLayer()
            ring.fillColor = nil
            ring.strokeColor = NSColor.white.withAlphaComponent(step.alpha).cgColor
            ring.lineWidth = step.width
            ring.lineJoin = .round
            bloomMaskContainer.addSublayer(ring)
            bloomRingLayers.append(ring)
        }
        bloomRingLayer.mask = bloomMaskContainer
        bloomContainer.addSublayer(bloomRingLayer)

        // Even-odd punch-out on outer STATIC container keeps bloom strictly outside window interior
        bloomOuterPunchMask.fillRule = .evenOdd
        bloomContainer.mask = bloomOuterPunchMask
        host.addSublayer(bloomContainer)

        // Layer 1b: Lush INNER atmospheric aurora glow bleeding 18–24pt softly inside the window edge!
        // Ensures full-width/maximized windows (like Orca/Chrome) show unmistakable Skydive radiance!
        innerAuraContainer.masksToBounds = false
        innerAuraRingLayer.masksToBounds = false
        innerAuraGradient.type = .conic
        innerAuraGradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        innerAuraGradient.endPoint = CGPoint(x: 0.5, y: 0.0)
        innerAuraRingLayer.addSublayer(innerAuraGradient)

        let innerSteps: [(width: CGFloat, alpha: CGFloat)] = [
            (44.0, 0.05),
            (30.0, 0.10),
            (20.0, 0.18),
            (12.0, 0.30),
            (6.0,  0.48)
        ]
        for step in innerSteps {
            let ring = CAShapeLayer()
            ring.fillColor = nil
            ring.strokeColor = NSColor.white.withAlphaComponent(step.alpha).cgColor
            ring.lineWidth = step.width
            ring.lineJoin = .round
            innerAuraMaskContainer.addSublayer(ring)
            innerAuraRingLayers.append(ring)
        }
        innerAuraRingLayer.mask = innerAuraMaskContainer
        innerAuraContainer.addSublayer(innerAuraRingLayer)
        innerAuraContainer.mask = innerAuraClipMask
        host.addSublayer(innerAuraContainer)

        // Micro dark outer contrast hairline right under the glowing bezel for legibility on pure white apps
        outerContrastLayer.fillColor = nil
        outerContrastLayer.strokeColor = NSColor.black.withAlphaComponent(0.24).cgColor
        outerContrastLayer.lineJoin = .round
        host.addSublayer(outerContrastLayer)

        // Layer 2: Crisp flowing conic aurora gradient stroke hugging the exact rounded window edge
        // IMPORTANT: edgeStrokeMask lives on STATIC edgeContainer so only the aurora colors rotate!
        edgeContainer.masksToBounds = false
        edgeGradient.type = .conic
        edgeGradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        edgeGradient.endPoint = CGPoint(x: 0.5, y: 0.0)
        edgeContainer.addSublayer(edgeGradient)

        edgeStrokeMask.fillColor = nil
        edgeStrokeMask.strokeColor = NSColor.white.cgColor
        edgeStrokeMask.lineJoin = .round
        edgeContainer.mask = edgeStrokeMask
        host.addSublayer(edgeContainer)

        // Layer 3: Razor-sharp inner translucent specular rim for tactile Liquid Glass depth
        innerRimLayer.fillColor = nil
        innerRimLayer.strokeColor = NSColor.white.withAlphaComponent(0.84).cgColor
        innerRimLayer.lineWidth = 1.05
        innerRimLayer.lineJoin = .round
        host.addSublayer(innerRimLayer)
    }

    func updateGeometry(forLocalWindowRect winRect: NSRect, state: SkydiveGlowState) {
        currentState = state
        let bounds = self.bounds
        let corner = SkydiveTheme.clampedRadius(SkydiveTheme.windowCornerRadius, for: winRect.size)
        currentCornerRadius = corner

        let diag = ceil(hypot(winRect.width + Self.bloomPadding * 2.0, winRect.height + Self.bloomPadding * 2.0)) + 24.0
        let center = CGPoint(x: winRect.midX, y: winRect.midY)
        let conicFrame = CGRect(
            x: center.x - diag * 0.5,
            y: center.y - diag * 0.5,
            width: diag,
            height: diag
        )

        let windowPath = CGPath(
            roundedRect: winRect,
            cornerWidth: corner,
            cornerHeight: corner,
            transform: nil
        )

        CATransaction.begin()
        CATransaction.setDisableActions(true)

        // Static containers & masks stay pinned to exact window bounds
        bloomContainer.frame = bounds
        bloomRingLayer.frame = bounds
        bloomGradient.frame = conicFrame
        bloomMaskContainer.frame = bounds
        for ring in bloomRingLayers {
            ring.frame = bounds
            ring.path = windowPath
        }

        // Punch out window interior from bloomContainer so outer bloom stays outside
        let punchPath = CGMutablePath()
        punchPath.addRect(bounds.insetBy(dx: -4, dy: -4))
        punchPath.addPath(windowPath)
        bloomOuterPunchMask.frame = bounds
        bloomOuterPunchMask.path = punchPath

        // Inner atmospheric aurora aura clipped strictly inside windowPath
        innerAuraContainer.frame = bounds
        innerAuraRingLayer.frame = bounds
        innerAuraGradient.frame = conicFrame
        innerAuraMaskContainer.frame = bounds
        for ring in innerAuraRingLayers {
            ring.frame = bounds
            ring.path = windowPath
        }
        innerAuraClipMask.frame = bounds
        innerAuraClipMask.path = windowPath

        let strokeW = state.strokeWidth
        outerContrastLayer.frame = bounds
        outerContrastLayer.path = CGPath(
            roundedRect: winRect.insetBy(dx: -0.75, dy: -0.75),
            cornerWidth: min(corner + 0.75, min(winRect.width, winRect.height) * 0.5),
            cornerHeight: min(corner + 0.75, min(winRect.width, winRect.height) * 0.5),
            transform: nil
        )
        outerContrastLayer.lineWidth = strokeW + 1.8

        edgeContainer.frame = bounds
        edgeGradient.frame = conicFrame
        edgeStrokeMask.frame = bounds
        edgeStrokeMask.path = windowPath
        edgeStrokeMask.lineWidth = strokeW

        let innerInset = max(1.1, strokeW * 0.42)
        let innerRect = winRect.insetBy(dx: innerInset, dy: innerInset)
        innerRimLayer.frame = bounds
        innerRimLayer.path = CGPath(
            roundedRect: innerRect,
            cornerWidth: max(1.0, corner - innerInset),
            cornerHeight: max(1.0, corner - innerInset),
            transform: nil
        )

        // Position top-edge status micro-pill cleanly perched inside top bezel (never clipped by menu bar)
        let badgeSize = badgeView.frame.size
        let badgeX = round(winRect.midX - badgeSize.width * 0.5)
        let preferredY = round(winRect.maxY - badgeSize.height - 6.0)
        let maxY = bounds.maxY - badgeSize.height - 4.0
        let badgeY = min(preferredY, maxY)
        badgeView.frame.origin = NSPoint(x: badgeX, y: badgeY)

        CATransaction.commit()
    }

    func applyPalette(for state: SkydiveGlowState) {
        let palette = AuroraPalette.forGlowState(state)
        let colors = palette.conicWrapColors
        let locations = palette.conicWrapLocations

        CATransaction.begin()
        CATransaction.setAnimationDuration(0.28)
        bloomGradient.colors = colors
        bloomGradient.locations = locations
        bloomContainer.opacity = state.bloomIntensity
        innerAuraGradient.colors = colors
        innerAuraGradient.locations = locations
        innerAuraContainer.opacity = state.bloomIntensity * 0.92
        edgeGradient.colors = colors
        edgeGradient.locations = locations
        innerRimLayer.strokeColor = (state == .approval)
            ? AuroraPalette.amber.nsColor.withAlphaComponent(0.86).cgColor
            : NSColor.white.withAlphaComponent(0.82).cgColor
        CATransaction.commit()

        if animationsActive {
            startRotationAnimations(duration: state.rotationDuration, state: state)
        }
    }

    func updateBadge(text: String, state: SkydiveGlowState, showEscChip: Bool, forLocalWindowRect winRect: NSRect) {
        badgeView.configure(text: text, state: state, showEscChip: showEscChip)
        let badgeSize = badgeView.frame.size
        let badgeX = round(winRect.midX - badgeSize.width * 0.5)
        let preferredY = round(winRect.maxY - badgeSize.height - 6.0)
        let maxY = bounds.maxY - badgeSize.height - 4.0
        badgeView.frame.origin = NSPoint(x: badgeX, y: min(preferredY, maxY))
    }

    func startAnimations(for state: SkydiveGlowState) {
        animationsActive = true
        startRotationAnimations(duration: state.rotationDuration, state: state)
        badgeView.startDotPulse()
    }

    private func startRotationAnimations(duration: CFTimeInterval, state: SkydiveGlowState) {
        guard duration > 0 else { return }

        let makeSpin: (String) -> CABasicAnimation = { key in
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0.0
            spin.toValue = Double.pi * 2.0
            spin.duration = duration
            spin.repeatCount = .infinity
            spin.isRemovedOnCompletion = false
            spin.timingFunction = CAMediaTimingFunction(name: .linear)
            let _ = key
            return spin
        }

        bloomGradient.removeAnimation(forKey: "auroraSpin")
        innerAuraGradient.removeAnimation(forKey: "auroraSpin")
        edgeGradient.removeAnimation(forKey: "auroraSpin")
        bloomGradient.add(makeSpin("bloom"), forKey: "auroraSpin")
        innerAuraGradient.add(makeSpin("innerAura"), forKey: "auroraSpin")
        edgeGradient.add(makeSpin("edge"), forKey: "auroraSpin")

        // Subtle atmospheric breathing pulse on outer & inner bloom (livelier amber pulse on approval)
        bloomContainer.removeAnimation(forKey: "auroraBreathe")
        innerAuraContainer.removeAnimation(forKey: "auroraBreathe")
        let breathe = CABasicAnimation(keyPath: "opacity")
        let peak = state.bloomIntensity
        breathe.fromValue = peak
        breathe.toValue = (state == .approval) ? peak * 0.44 : peak * 0.72
        breathe.duration = (state == .approval) ? 0.85 : 1.9
        breathe.autoreverses = true
        breathe.repeatCount = .infinity
        breathe.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        breathe.isRemovedOnCompletion = false
        bloomContainer.add(breathe, forKey: "auroraBreathe")
        let innerBreathe = breathe.copy() as! CABasicAnimation
        innerBreathe.fromValue = peak * 0.92
        innerBreathe.toValue = (state == .approval) ? peak * 0.40 : peak * 0.68
        innerAuraContainer.add(innerBreathe, forKey: "auroraBreathe")
    }

    func stopAllAnimations() {
        animationsActive = false
        bloomGradient.removeAllAnimations()
        innerAuraGradient.removeAllAnimations()
        edgeGradient.removeAllAnimations()
        bloomContainer.removeAllAnimations()
        innerAuraContainer.removeAllAnimations()
        badgeView.stopAnimations()
    }
}

// MARK: - Window Glow Overlay Controller

@MainActor
final class WindowGlowOverlayController {
    private let window: NSWindow
    private let canvasView: WindowGlowCanvasView

    private var isOverlayEnabled = true
    private var isShowing = false
    private var activeState: SkydiveGlowState = .clear
    private var activeAppName: String = ""
    private var activeWindowRect: NSRect?
    private var hideGeneration: UInt64 = 0
    private var watchdogTimer: Timer?
    private var successFadeTimer: Timer?
    private var locale: String

    // Spring frame interpolation when switching target windows or resizing
    private var frameInterpolatorTimer: DispatchSourceTimer?
    private var currentAnimRect: NSRect?
    private var targetAnimRect: NSRect?
    private var animVelX: CGFloat = 0
    private var animVelY: CGFloat = 0
    private var animVelW: CGFloat = 0
    private var animVelH: CGFloat = 0
    private var lastStepTime: TimeInterval = 0

    init(locale: String = "en") {
        self.locale = locale
        let initialFrame = NSRect(x: 0, y: 0, width: 400, height: 300)
        let win = NSWindow(
            contentRect: initialFrame,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        win.isOpaque = false
        win.backgroundColor = .clear
        win.hasShadow = false
        win.ignoresMouseEvents = true
        win.level = .floating
        win.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient, .ignoresCycle]
        win.isReleasedWhenClosed = false
        win.alphaValue = 0.0

        let view = WindowGlowCanvasView(frame: NSRect(origin: .zero, size: initialFrame.size))
        view.autoresizingMask = [.width, .height]
        win.contentView = view

        self.window = win
        self.canvasView = view
    }

    func setLocale(_ locale: String) {
        self.locale = locale
        if isShowing, let rect = activeWindowRect {
            let localRect = NSRect(
                x: WindowGlowCanvasView.bloomPadding,
                y: WindowGlowCanvasView.bloomPadding,
                width: rect.width,
                height: rect.height
            )
            canvasView.updateBadge(
                text: formattedBadgeLabel(app: activeAppName, state: activeState),
                state: activeState,
                showEscChip: activeState == .acting || activeState == .approval,
                forLocalWindowRect: localRect
            )
        }
    }

    func setVisible(_ visible: Bool) {
        isOverlayEnabled = visible
        if !visible {
            hideImmediately()
        }
    }

    func handle(hint: OverlayHintEvent) {
        guard isOverlayEnabled else { return }

        switch hint.kind {
        case "window_frame":
            let nextState = SkydiveGlowState.resolve(
                mode: hint.mode,
                explicitState: hint.state
            )
            // Strict dual-track guard: never display glow for background mode events
            if (hint.mode ?? "").lowercased() == "background" {
                return
            }
            if nextState == .clear {
                fadeOutAndHide()
                return
            }
            guard let bounds = hint.bounds, bounds.width >= 20, bounds.height >= 20 else {
                if nextState == .success || nextState == .stopped {
                    transitionStateOnly(nextState, app: hint.app)
                }
                return
            }
            let primaryMaxY = NSScreen.screens.first?.frame.maxY ?? NSScreen.main?.frame.maxY ?? 900
            let rawAppKitRect = SkydiveTheme.axRectToAppKit(bounds, primaryMaxY: primaryMaxY)
            // Clamp flush/maximized edges slightly inside visible screen frame so all 4 glowing edges stay visible!
            let matchingScreen = NSScreen.screens.first(where: { $0.frame.intersects(rawAppKitRect) })
                ?? NSScreen.main
                ?? NSScreen.screens.first
            let appKitRect = matchingScreen.map {
                SkydiveTheme.clampGlowRectToVisibleFrame(rawAppKitRect, visibleFrame: $0.visibleFrame, edgeInset: 3.5)
            } ?? rawAppKitRect
            showOrUpdate(
                windowRect: appKitRect,
                app: hint.app ?? activeAppName,
                state: nextState
            )

        case "approval_request":
            guard isShowing || hint.bounds != nil else { return }
            if let bounds = hint.bounds, bounds.width >= 20, bounds.height >= 20 {
                let primaryMaxY = NSScreen.screens.first?.frame.maxY ?? NSScreen.main?.frame.maxY ?? 900
                let appKitRect = SkydiveTheme.axRectToAppKit(bounds, primaryMaxY: primaryMaxY)
                // Only snap glow frame to approval bounds if we don't already track a larger window
                if let existing = activeWindowRect, existing.width > appKitRect.width * 1.5 {
                    transitionStateOnly(.approval, app: hint.app)
                } else {
                    showOrUpdate(windowRect: appKitRect, app: hint.app ?? activeAppName, state: .approval)
                }
            } else {
                transitionStateOnly(.approval, app: hint.app)
            }

        case "approval_resolved":
            if isShowing && activeState == .approval {
                let decision = (hint.decision ?? "").lowercased()
                transitionStateOnly(decision == "allow" ? .acting : .stopped, app: nil)
            }

        case "hud_status":
            guard isShowing else { return }
            let st = (hint.state ?? "").lowercased()
            if st == "done" {
                transitionStateOnly(.success, app: nil)
            } else if st == "stopped" || st == "error" {
                transitionStateOnly(.stopped, app: nil)
            } else if st == "running" || st == "starting" {
                transitionStateOnly(.acting, app: nil)
            }

        case "overlay_clear":
            if isShowing {
                if hint.reason == "emergency_stop" {
                    transitionStateOnly(.stopped, app: nil)
                    scheduleSuccessOrStopFade(after: 0.75)
                } else {
                    fadeOutAndHide()
                }
            }

        default:
            break
        }
    }

    private func showOrUpdate(windowRect: NSRect, app: String, state: SkydiveGlowState) {
        successFadeTimer?.invalidate()
        successFadeTimer = nil
        hideGeneration &+= 1

        let stateChanged = (state != activeState)
        let appTrimmed = app.trimmingCharacters(in: .whitespacesAndNewlines)
        if !appTrimmed.isEmpty {
            activeAppName = appTrimmed
        }
        activeState = state
        activeWindowRect = windowRect

        if !isShowing {
            isShowing = true
            currentAnimRect = windowRect
            targetAnimRect = windowRect
            animVelX = 0; animVelY = 0; animVelW = 0; animVelH = 0
            applyWindowRect(windowRect, state: state)
            canvasView.applyPalette(for: state)
            canvasView.startAnimations(for: state)

            window.alphaValue = 0.0
            window.orderFrontRegardless()

            // Subtle luxury bloom arrival fade-in (0.22s ease-out)
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = SkydiveTheme.glowFadeInDuration
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                window.animator().alphaValue = 1.0
            }
        } else {
            if stateChanged {
                canvasView.applyPalette(for: state)
                canvasView.startAnimations(for: state)
            }
            targetAnimRect = windowRect
            let dist = currentAnimRect.map {
                max(abs($0.origin.x - windowRect.origin.x),
                    abs($0.origin.y - windowRect.origin.y),
                    abs($0.width - windowRect.width),
                    abs($0.height - windowRect.height))
            } ?? 0
            if dist > 1.5 {
                ensureFrameInterpolatorRunning()
            } else {
                currentAnimRect = windowRect
                applyWindowRect(windowRect, state: state)
            }
        }

        if state == .success || state == .stopped {
            cancelWatchdog()
            scheduleSuccessOrStopFade(after: state == .success ? 0.95 : 0.85)
        } else {
            armWatchdog(timeout: state == .approval ? 32.0 : SkydiveTheme.glowInactivityTimeout)
        }
    }

    private func transitionStateOnly(_ nextState: SkydiveGlowState, app: String?) {
        guard isShowing, let rect = activeWindowRect else { return }
        if let app, !app.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            activeAppName = app.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard nextState != activeState else { return }
        activeState = nextState
        applyWindowRect(rect, state: nextState)
        canvasView.applyPalette(for: nextState)
        canvasView.startAnimations(for: nextState)

        if nextState == .success || nextState == .stopped {
            cancelWatchdog()
            scheduleSuccessOrStopFade(after: nextState == .success ? 0.95 : 0.85)
        } else {
            armWatchdog(timeout: nextState == .approval ? 32.0 : SkydiveTheme.glowInactivityTimeout)
        }
    }

    private func applyWindowRect(_ winRect: NSRect, state: SkydiveGlowState) {
        let pad = WindowGlowCanvasView.bloomPadding
        let outerFrame = NSRect(
            x: winRect.origin.x - pad,
            y: winRect.origin.y - pad,
            width: winRect.width + pad * 2.0,
            height: winRect.height + pad * 2.0
        )
        window.setFrame(outerFrame, display: true)
        canvasView.frame = NSRect(origin: .zero, size: outerFrame.size)
        let localRect = NSRect(x: pad, y: pad, width: winRect.width, height: winRect.height)
        canvasView.updateGeometry(forLocalWindowRect: localRect, state: state)
        canvasView.updateBadge(
            text: formattedBadgeLabel(app: activeAppName, state: state),
            state: state,
            showEscChip: state == .acting || state == .approval,
            forLocalWindowRect: localRect
        )
    }

    private func ensureFrameInterpolatorRunning() {
        guard frameInterpolatorTimer == nil else { return }
        lastStepTime = ProcessInfo.processInfo.systemUptime
        let timer = DispatchSource.makeTimerSource(flags: .strict, queue: .main)
        let hz = min(max(NSScreen.screens.map(\.maximumFramesPerSecond).max() ?? 60, 60), 120)
        let intervalNs = Int(round(1_000_000_000.0 / Double(hz)))
        timer.schedule(deadline: .now(), repeating: .nanoseconds(intervalNs), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in
            MainActor.assumeIsolated {
                self?.stepFrameInterpolation()
            }
        }
        timer.resume()
        frameInterpolatorTimer = timer
    }

    private func stopFrameInterpolator() {
        frameInterpolatorTimer?.cancel()
        frameInterpolatorTimer = nil
    }

    private func stepFrameInterpolation() {
        guard isShowing, var cur = currentAnimRect, let target = targetAnimRect else {
            stopFrameInterpolator()
            return
        }
        let now = ProcessInfo.processInfo.systemUptime
        let dt = CGFloat(min(max(now - lastStepTime, 0.001), 0.033))
        lastStepTime = now

        let omega: CGFloat = 17.0 // critically-damped snappy luxury settle
        func spring(_ val: inout CGFloat, _ vel: inout CGFloat, _ tgt: CGFloat) {
            let dx = val - tgt
            let e = exp(-omega * dt)
            let c1 = dx
            let c2 = vel + omega * dx
            val = tgt + (c1 + c2 * dt) * e
            vel = (c2 - omega * (c1 + c2 * dt)) * e
        }

        var x = cur.origin.x
        var y = cur.origin.y
        var w = cur.width
        var h = cur.height
        spring(&x, &animVelX, target.origin.x)
        spring(&y, &animVelY, target.origin.y)
        spring(&w, &animVelW, target.width)
        spring(&h, &animVelH, target.height)

        let settled = abs(x - target.origin.x) < 0.4
            && abs(y - target.origin.y) < 0.4
            && abs(w - target.width) < 0.4
            && abs(h - target.height) < 0.4
            && abs(animVelX) < 4.0
            && abs(animVelY) < 4.0

        if settled {
            cur = target
            animVelX = 0; animVelY = 0; animVelW = 0; animVelH = 0
            stopFrameInterpolator()
        } else {
            cur = NSRect(x: x, y: y, width: max(20, w), height: max(20, h))
        }
        currentAnimRect = cur
        applyWindowRect(cur, state: activeState)
    }

    private func armWatchdog(timeout: TimeInterval) {
        cancelWatchdog()
        watchdogTimer = Timer.scheduledTimer(withTimeInterval: timeout, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.fadeOutAndHide()
            }
        }
    }

    private func cancelWatchdog() {
        watchdogTimer?.invalidate()
        watchdogTimer = nil
    }

    private func scheduleSuccessOrStopFade(after delay: TimeInterval) {
        successFadeTimer?.invalidate()
        successFadeTimer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.fadeOutAndHide()
            }
        }
    }

    func fadeOutAndHide() {
        cancelWatchdog()
        successFadeTimer?.invalidate()
        successFadeTimer = nil
        stopFrameInterpolator()
        guard isShowing else { return }

        hideGeneration &+= 1
        let gen = hideGeneration
        isShowing = false

        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = SkydiveTheme.glowFadeOutDuration
            ctx.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            window.animator().alphaValue = 0.0
        }, completionHandler: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.hideGeneration == gen, !self.isShowing else { return }
                // Explicitly tear down all GPU animations so idle CPU returns to exact 0.0%
                self.canvasView.stopAllAnimations()
                self.window.orderOut(nil)
                self.activeState = .clear
            }
        })
    }

    func hideImmediately() {
        cancelWatchdog()
        successFadeTimer?.invalidate()
        successFadeTimer = nil
        stopFrameInterpolator()
        hideGeneration &+= 1
        isShowing = false
        activeState = .clear
        canvasView.stopAllAnimations()
        window.alphaValue = 0.0
        window.orderOut(nil)
    }

    func cleanup() {
        hideImmediately()
    }

    private func formattedBadgeLabel(app: String, state: SkydiveGlowState) -> String {
        let loc = OverlayStrings.normalize(locale)
        let actionWord: String
        switch (loc, state) {
        case ("zh-CN", .acting): actionWord = "正在操作"
        case ("zh-CN", .observing): actionWord = "正在观察"
        case ("zh-CN", .approval): actionWord = "等待确认"
        case ("zh-CN", .success): actionWord = "已完成"
        case ("zh-CN", .stopped): actionWord = "已停止"
        case ("zh-TW", .acting): actionWord = "正在操作"
        case ("zh-TW", .observing): actionWord = "正在觀察"
        case ("zh-TW", .approval): actionWord = "等待確認"
        case ("zh-TW", .success): actionWord = "已完成"
        case ("zh-TW", .stopped): actionWord = "已停止"
        case ("es", .acting): actionWord = "Operando"
        case ("es", .observing): actionWord = "Observando"
        case ("es", .approval): actionWord = "Confirmar"
        case ("es", .success): actionWord = "Listo"
        case ("es", .stopped): actionWord = "Detenido"
        case ("ru", .acting): actionWord = "Работаю"
        case ("ru", .observing): actionWord = "Наблюдаю"
        case ("ru", .approval): actionWord = "Подтвердите"
        case ("ru", .success): actionWord = "Готово"
        case ("ru", .stopped): actionWord = "Остановлено"
        case (_, .acting): actionWord = "Operating"
        case (_, .observing): actionWord = "Observing"
        case (_, .approval): actionWord = "Confirm"
        case (_, .success): actionWord = "Done"
        case (_, .stopped): actionWord = "Stopped"
        default: actionWord = state.defaultLabelSuffix
        }
        let cleanApp = app.trimmingCharacters(in: .whitespacesAndNewlines)
        if cleanApp.isEmpty {
            return "SkyGlide · \(actionWord)"
        }
        return "SkyGlide · \(actionWord) \(cleanApp)"
    }
}
