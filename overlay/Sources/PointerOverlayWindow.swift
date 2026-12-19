import AppKit
import Foundation
import QuartzCore

// MARK: - Critically-Damped Spring Physics

private struct Spring1D {
    var value: CGFloat
    var velocity: CGFloat = 0
    var target: CGFloat
    let stiffness: CGFloat
    let damping: CGFloat

    init(value: CGFloat = 0, target: CGFloat = 0, stiffness: CGFloat = 272.25) {
        self.value = value
        self.target = target
        self.stiffness = stiffness
        self.damping = 2.0 * sqrt(stiffness)
    }

    mutating func step(dt: CGFloat) {
        let omega = sqrt(stiffness)
        let dx = value - target
        let expTerm = exp(-omega * dt)
        let c1 = dx
        let c2 = velocity + omega * dx
        value = target + (c1 + c2 * dt) * expTerm
        velocity = (c2 - omega * (c1 + c2 * dt)) * expTerm
    }

    func isSettled(posThreshold: CGFloat = 0.001, velThreshold: CGFloat = 0.01) -> Bool {
        abs(value - target) < posThreshold && abs(velocity) < velThreshold
    }

    mutating func snapToTarget() {
        value = target
        velocity = 0
    }
}

private struct Spring2D {
    var x: Spring1D
    var y: Spring1D

    init(point: NSPoint = .zero, stiffness: CGFloat = 272.25) {
        self.x = Spring1D(value: point.x, target: point.x, stiffness: stiffness)
        self.y = Spring1D(value: point.y, target: point.y, stiffness: stiffness)
    }

    var position: NSPoint {
        get { NSPoint(x: x.value, y: y.value) }
        set {
            x.value = newValue.x
            y.value = newValue.y
        }
    }

    var target: NSPoint {
        get { NSPoint(x: x.target, y: y.target) }
        set {
            x.target = newValue.x
            y.target = newValue.y
        }
    }

    var velocity: CGVector {
        get { CGVector(dx: x.velocity, dy: y.velocity) }
        set {
            x.velocity = newValue.dx
            y.velocity = newValue.dy
        }
    }

    var speed: CGFloat {
        hypot(x.velocity, y.velocity)
    }

    mutating func step(dt: CGFloat) {
        x.step(dt: dt)
        y.step(dt: dt)
    }

    func isSettled(posThreshold: CGFloat = 0.18, velThreshold: CGFloat = 1.6) -> Bool {
        hypot(x.value - x.target, y.value - y.target) < posThreshold && speed < velThreshold
    }

    mutating func snapToTarget() {
        x.snapToTarget()
        y.snapToTarget()
    }
}

private struct SpringRect {
    var origin: Spring2D
    var width: Spring1D
    var height: Spring1D

    init(rect: NSRect, stiffness: CGFloat = 320.0) {
        self.origin = Spring2D(point: rect.origin, stiffness: stiffness)
        self.width = Spring1D(value: rect.width, target: rect.width, stiffness: stiffness)
        self.height = Spring1D(value: rect.height, target: rect.height, stiffness: stiffness)
    }

    var rect: NSRect {
        NSRect(
            x: origin.x.value,
            y: origin.y.value,
            width: max(4, width.value),
            height: max(4, height.value)
        )
    }

    mutating func setTarget(_ target: NSRect) {
        origin.target = target.origin
        width.target = target.width
        height.target = target.height
    }

    mutating func step(dt: CGFloat) {
        origin.step(dt: dt)
        width.step(dt: dt)
        height.step(dt: dt)
    }

    func isSettled() -> Bool {
        origin.isSettled(posThreshold: 0.25, velThreshold: 2.0)
            && width.isSettled(posThreshold: 0.25, velThreshold: 2.0)
            && height.isSettled(posThreshold: 0.25, velThreshold: 2.0)
    }

    mutating func snapToTarget() {
        origin.snapToTarget()
        width.snapToTarget()
        height.snapToTarget()
    }
}

// MARK: - Liquid Glass Action Palette (Skydive Aurora)

private struct GlassActionPalette: Equatable {
    let frostTop: NSColor
    let frostMid: NSColor
    let frostTail: NSColor
    let rimStart: NSColor
    let rimMid: NSColor
    let rimEnd: NSColor
    let dotColor: NSColor
    let trailStops: [NSColor]
    let shadowColor: NSColor
    let sfSymbol: String

    static func forAction(_ actionKind: String?) -> GlassActionPalette {
        let aurora = AuroraPalette.forAction(actionKind)
        let kind = (actionKind ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let symbol: String
        switch kind {
        case "fill", "type", "input", "replace_lines", "set_value", "edit":
            symbol = "character.cursor.ibeam"
        case "done", "complete", "completed", "success", "submit", "confirm":
            symbol = "checkmark.circle.fill"
        case "scroll", "swipe", "pan":
            symbol = "arrow.up.arrow.down"
        case "drag", "hold":
            symbol = "hand.draw.fill"
        case "click", "invoke":
            symbol = "cursorarrow.click.2"
        default:
            symbol = "sparkles"
        }

        let s0 = aurora.stops.first?.nsColor ?? AuroraPalette.cyan.nsColor
        let s1 = aurora.stops.count > 1 ? aurora.stops[1].nsColor : s0
        let s2 = aurora.stops.count > 2 ? aurora.stops[2].nsColor : s1
        let s3 = aurora.stops.last?.nsColor ?? s2

        return GlassActionPalette(
            frostTop: NSColor.white.withAlphaComponent(0.32),
            frostMid: s0.withAlphaComponent(0.22),
            frostTail: s2.withAlphaComponent(0.14),
            rimStart: NSColor.white.withAlphaComponent(0.94),
            rimMid: s0.withAlphaComponent(0.82),
            rimEnd: s3.withAlphaComponent(0.68),
            dotColor: s0,
            trailStops: [s0, s1, s2, s3],
            shadowColor: aurora.contactShadow.nsColor,
            sfSymbol: symbol
        )
    }
}

// MARK: - Pointer Overlay Controller

@MainActor
final class PointerOverlayController {
    private let window: NSWindow
    private let canvasView: PointerOverlayView
    private var isVisible = true
    private var displayTimer: DispatchSourceTimer?
    private var safetyIdleTimer: Timer?
    private var screenObserver: NSObjectProtocol?

    init() {
        let unionFrame = Self.desktopUnionFrame()
        let win = NSWindow(
            contentRect: unionFrame,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        win.isOpaque = false
        win.backgroundColor = .clear
        win.hasShadow = false
        win.ignoresMouseEvents = true
        win.level = .screenSaver
        win.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        win.isReleasedWhenClosed = false

        let view = PointerOverlayView(frame: NSRect(origin: .zero, size: unionFrame.size))
        view.autoresizingMask = [.width, .height]
        view.desktopOrigin = unionFrame.origin
        win.contentView = view

        self.window = win
        self.canvasView = view

        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.repositionToDesktopUnion()
            }
        }
    }

    func cleanup() {
        stopDisplayLoop()
        cancelSafetyIdleTimer()
        if let screenObserver {
            NotificationCenter.default.removeObserver(screenObserver)
            self.screenObserver = nil
        }
        window.orderOut(nil)
    }

    static func desktopUnionFrame() -> NSRect {
        let screens = NSScreen.screens
        guard let first = screens.first else {
            return NSRect(x: 0, y: 0, width: 1440, height: 900)
        }
        return screens.dropFirst().reduce(first.frame) { acc, screen in
            acc.union(screen.frame)
        }
    }

    static func primaryScreenMaxY() -> CGFloat {
        NSScreen.screens.first?.frame.maxY ?? NSScreen.main?.frame.maxY ?? 900
    }

    static func axPointToAppKit(_ x: Double, _ y: Double) -> NSPoint {
        NSPoint(x: CGFloat(x), y: primaryScreenMaxY() - CGFloat(y))
    }

    static func axRectToAppKit(_ rect: OverlayRect) -> NSRect {
        NSRect(
            x: CGFloat(rect.x),
            y: primaryScreenMaxY() - CGFloat(rect.y) - CGFloat(rect.height),
            width: CGFloat(rect.width),
            height: CGFloat(rect.height)
        )
    }

    private static func targetRefreshRateHz() -> Int {
        let maxFps = NSScreen.screens.map(\.maximumFramesPerSecond).max()
            ?? NSScreen.main?.maximumFramesPerSecond
            ?? 60
        return min(max(maxFps, 60), 120)
    }

    private func repositionToDesktopUnion() {
        let frame = Self.desktopUnionFrame()
        window.setFrame(frame, display: true)
        canvasView.desktopOrigin = frame.origin
        canvasView.syncSublayersAndNeedsDisplay()
    }

    func setVisible(_ visible: Bool) {
        isVisible = visible
        if !visible {
            window.orderOut(nil)
            stopDisplayLoop()
            cancelSafetyIdleTimer()
        } else if canvasView.hasActiveContent {
            window.orderFrontRegardless()
            ensureDisplayLoopRunning()
        }
    }

    func handle(hint: OverlayHintEvent) {
        let origin = window.frame.origin
        canvasView.desktopOrigin = origin
        let now = ProcessInfo.processInfo.systemUptime

        // Strict dual-track guard: never display foreground pointer/highlight for background mode
        if (hint.mode ?? "").lowercased() == "background" {
            return
        }

        switch hint.kind {
        case "window_frame":
            // Window glow border is rendered exclusively by WindowGlowOverlayController.
            return
        case "target_highlight":
            if let bounds = hint.bounds {
                let appKitRect = Self.axRectToAppKit(bounds)
                canvasView.setTargetHighlight(
                    appKitRect,
                    label: hint.label ?? "",
                    role: hint.role ?? "",
                    now: now
                )
            }
        case "approval_request":
            if let bounds = hint.bounds {
                let appKitRect = Self.axRectToAppKit(bounds)
                canvasView.setTargetHighlight(
                    appKitRect,
                    label: hint.action ?? hint.stepText ?? "Confirm",
                    role: "RiskApproval",
                    now: now
                )
                let center = NSPoint(x: appKitRect.midX, y: appKitRect.midY)
                canvasView.movePointer(
                    to: center,
                    label: hint.action ?? hint.stepText,
                    actionKind: "fill",
                    now: now
                )
            }
        case "pointer_move":
            if let x = hint.x, let y = hint.y {
                let pt = Self.axPointToAppKit(x, y)
                canvasView.movePointer(
                    to: pt,
                    label: hint.label,
                    actionKind: hint.actionKind,
                    now: now
                )
            }
        case "click_ripple":
            if let x = hint.x, let y = hint.y {
                let pt = Self.axPointToAppKit(x, y)
                canvasView.addClickRipple(at: pt, button: hint.button ?? "left", now: now)
            }
        case "overlay_clear":
            canvasView.beginFadeOut(now: now)
        default:
            return
        }

        if isVisible && canvasView.hasActiveContent {
            if !window.isVisible {
                repositionToDesktopUnion()
                window.orderFrontRegardless()
            }
            cancelSafetyIdleTimer()
            ensureDisplayLoopRunning()
            canvasView.syncSublayersAndNeedsDisplay()
        }
    }

    private func ensureDisplayLoopRunning() {
        guard displayTimer == nil else { return }
        let hz = Self.targetRefreshRateHz()
        let intervalNs = Int(round(1_000_000_000.0 / Double(hz)))
        canvasView.resetClockForResume(now: ProcessInfo.processInfo.systemUptime)

        let timer = DispatchSource.makeTimerSource(flags: .strict, queue: .main)
        timer.schedule(
            deadline: .now(),
            repeating: .nanoseconds(intervalNs),
            leeway: .microseconds(800)
        )
        timer.setEventHandler { [weak self] in
            MainActor.assumeIsolated {
                self?.tick()
            }
        }
        timer.resume()
        displayTimer = timer
    }

    private func stopDisplayLoop() {
        displayTimer?.cancel()
        displayTimer = nil
    }

    private func armSafetyIdleTimer() {
        cancelSafetyIdleTimer()
        safetyIdleTimer = Timer.scheduledTimer(withTimeInterval: 12.0, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.canvasView.hasActiveContent else { return }
                self.canvasView.beginFadeOut(now: ProcessInfo.processInfo.systemUptime)
                self.ensureDisplayLoopRunning()
            }
        }
    }

    private func cancelSafetyIdleTimer() {
        safetyIdleTimer?.invalidate()
        safetyIdleTimer = nil
    }

    private func tick() {
        let now = ProcessInfo.processInfo.systemUptime
        let outcome = canvasView.stepAnimation(now: now)
        canvasView.syncSublayersAndNeedsDisplay()

        switch outcome {
        case .running:
            break
        case .settledIdle:
            // Zero CPU waste while pointer, ripples, and springs have settled.
            stopDisplayLoop()
            armSafetyIdleTimer()
        case .cleared:
            stopDisplayLoop()
            cancelSafetyIdleTimer()
            window.orderOut(nil)
        }
    }
}

// MARK: - Frosted Liquid Glass Cursor View

@MainActor
private final class FrostedGlassCursorView: NSView {
    static let canvasSize = NSSize(width: 64, height: 64)
    /// Precise hotspot inside canvas coordinates (AppKit bottom-left origin).
    static let tipLocal = CGPoint(x: 18, y: 46)

    private let transformContainer: NSView
    private let shadowLayer: CAShapeLayer
    private let effectView: NSVisualEffectView
    private let frostGradientLayer: CAGradientLayer
    private let specularRimLayer: CAShapeLayer
    private let contrastStrokeLayer: CAShapeLayer
    private let luminousRimGradient: CAGradientLayer
    private let focalHaloLayer: CAGradientLayer
    private let focalCoreLayer: CAShapeLayer
    private let apexGlowLayer: CAGradientLayer
    private let apexDotLayer: CAShapeLayer

    private let pointerPath: CGPath
    private var currentPalette: GlassActionPalette = .forAction(nil)

    override var isOpaque: Bool { false }

    override init(frame frameRect: NSRect) {
        let bounds = NSRect(origin: .zero, size: Self.canvasSize)
        self.pointerPath = Self.makePointerPath()

        self.transformContainer = NSView(frame: bounds)
        self.shadowLayer = CAShapeLayer()
        self.effectView = NSVisualEffectView(frame: bounds)
        self.frostGradientLayer = CAGradientLayer()
        self.specularRimLayer = CAShapeLayer()
        self.contrastStrokeLayer = CAShapeLayer()
        self.luminousRimGradient = CAGradientLayer()
        self.focalHaloLayer = CAGradientLayer()
        self.focalCoreLayer = CAShapeLayer()
        self.apexGlowLayer = CAGradientLayer()
        self.apexDotLayer = CAShapeLayer()

        super.init(frame: bounds)
        wantsLayer = true
        layer?.masksToBounds = false

        transformContainer.wantsLayer = true
        transformContainer.layer?.masksToBounds = false
        addSubview(transformContainer)

        setupLayers(in: bounds)
        applyPalette(currentPalette)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    private func setupLayers(in bounds: NSRect) {
        guard let hostLayer = transformContainer.layer else { return }

        // 1. Soft indigo-tinted contact shadow anchored to exact pointer silhouette
        shadowLayer.frame = bounds
        shadowLayer.path = pointerPath
        shadowLayer.fillColor = NSColor.black.withAlphaComponent(0.06).cgColor
        shadowLayer.shadowPath = pointerPath
        shadowLayer.shadowColor = AuroraPalette.active.contactShadow.cgColor
        shadowLayer.shadowOpacity = 0.44
        shadowLayer.shadowRadius = 11.0
        shadowLayer.shadowOffset = CGSize(width: 0, height: -3.5)
        hostLayer.addSublayer(shadowLayer)

        // 2. Real live backdrop blur (NSVisualEffectView) clipped with Retina maskImage + CAShapeLayer mask
        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        effectView.maskImage = Self.makeMaskImage(path: pointerPath, size: bounds.size)
        let effectMask = CAShapeLayer()
        effectMask.frame = bounds
        effectMask.path = pointerPath
        effectMask.fillColor = NSColor.black.cgColor
        effectView.layer?.mask = effectMask
        transformContainer.addSubview(effectView)

        // 3. Soft translucent frost tint gradient over the blurred glass body
        frostGradientLayer.frame = bounds
        frostGradientLayer.startPoint = CGPoint(x: 0.16, y: 0.92)
        frostGradientLayer.endPoint = CGPoint(x: 0.78, y: 0.16)
        frostGradientLayer.locations = [0.0, 0.52, 1.0]
        let frostMask = CAShapeLayer()
        frostMask.frame = bounds
        frostMask.path = pointerPath
        frostMask.fillColor = NSColor.black.cgColor
        frostGradientLayer.mask = frostMask
        hostLayer.addSublayer(frostGradientLayer)

        // 4. Specular top-left inner bevel rim highlight
        specularRimLayer.frame = bounds
        specularRimLayer.path = Self.makeSpecularBevelPath()
        specularRimLayer.fillColor = nil
        specularRimLayer.strokeColor = NSColor.white.withAlphaComponent(0.56).cgColor
        specularRimLayer.lineWidth = 1.45
        specularRimLayer.lineCap = .round
        specularRimLayer.lineJoin = .round
        specularRimLayer.shadowColor = NSColor.white.cgColor
        specularRimLayer.shadowOpacity = 0.45
        specularRimLayer.shadowRadius = 2.2
        specularRimLayer.shadowOffset = .zero
        let specClip = CAShapeLayer()
        specClip.frame = bounds
        specClip.path = pointerPath
        specClip.fillColor = NSColor.black.cgColor
        specularRimLayer.mask = specClip
        hostLayer.addSublayer(specularRimLayer)

        // 5a. Ultra-subtle outer dark hairline for crystal legibility on pure white pages
        contrastStrokeLayer.frame = bounds
        contrastStrokeLayer.path = pointerPath
        contrastStrokeLayer.fillColor = nil
        contrastStrokeLayer.strokeColor = NSColor.black.withAlphaComponent(0.22).cgColor
        contrastStrokeLayer.lineWidth = 2.0
        contrastStrokeLayer.lineJoin = .round
        contrastStrokeLayer.lineCap = .round
        hostLayer.addSublayer(contrastStrokeLayer)

        // 5b. 1px luminous glass rim gradient stroke (bright white 0.90 at tip -> tinted cyan/white 0.36 at tail)
        luminousRimGradient.frame = bounds
        luminousRimGradient.startPoint = CGPoint(x: 0.18, y: 0.90)
        luminousRimGradient.endPoint = CGPoint(x: 0.78, y: 0.18)
        luminousRimGradient.locations = [0.0, 0.55, 1.0]
        let rimStrokeMask = CAShapeLayer()
        rimStrokeMask.frame = bounds
        rimStrokeMask.path = pointerPath
        rimStrokeMask.fillColor = nil
        rimStrokeMask.strokeColor = NSColor.white.cgColor
        rimStrokeMask.lineWidth = 1.35
        rimStrokeMask.lineJoin = .round
        rimStrokeMask.lineCap = .round
        luminousRimGradient.mask = rimStrokeMask
        hostLayer.addSublayer(luminousRimGradient)

        // 6. Inner focal dot / refraction core near tip
        let focalCenter = Self.tipRelative(6.2, 11.4)
        let haloRadius: CGFloat = 5.4
        focalHaloLayer.type = .radial
        focalHaloLayer.frame = CGRect(
            x: focalCenter.x - haloRadius,
            y: focalCenter.y - haloRadius,
            width: haloRadius * 2,
            height: haloRadius * 2
        )
        focalHaloLayer.startPoint = CGPoint(x: 0.5, y: 0.5)
        focalHaloLayer.endPoint = CGPoint(x: 1.0, y: 1.0)
        focalHaloLayer.locations = [0.0, 0.55, 1.0]
        hostLayer.addSublayer(focalHaloLayer)

        let coreRadius: CGFloat = 1.75
        focalCoreLayer.frame = bounds
        focalCoreLayer.path = CGPath(
            ellipseIn: CGRect(
                x: focalCenter.x - coreRadius,
                y: focalCenter.y - coreRadius,
                width: coreRadius * 2,
                height: coreRadius * 2
            ),
            transform: nil
        )
        focalCoreLayer.fillColor = NSColor.white.withAlphaComponent(0.92).cgColor
        focalCoreLayer.shadowColor = NSColor.white.cgColor
        focalCoreLayer.shadowOpacity = 0.85
        focalCoreLayer.shadowRadius = 2.6
        focalCoreLayer.shadowOffset = .zero
        hostLayer.addSublayer(focalCoreLayer)

        // 7. Precision glowing apex dot right at exact hotspot tip (0, 0)
        let apexHaloR: CGFloat = 5.5
        apexGlowLayer.type = .radial
        apexGlowLayer.frame = CGRect(
            x: Self.tipLocal.x - apexHaloR,
            y: Self.tipLocal.y - apexHaloR,
            width: apexHaloR * 2,
            height: apexHaloR * 2
        )
        apexGlowLayer.startPoint = CGPoint(x: 0.5, y: 0.5)
        apexGlowLayer.endPoint = CGPoint(x: 1.0, y: 1.0)
        apexGlowLayer.locations = [0.0, 0.5, 1.0]
        hostLayer.addSublayer(apexGlowLayer)

        let apexDotR: CGFloat = 1.5
        apexDotLayer.frame = bounds
        apexDotLayer.path = CGPath(
            ellipseIn: CGRect(
                x: Self.tipLocal.x - apexDotR,
                y: Self.tipLocal.y - apexDotR,
                width: apexDotR * 2,
                height: apexDotR * 2
            ),
            transform: nil
        )
        apexDotLayer.fillColor = NSColor.white.withAlphaComponent(0.96).cgColor
        apexDotLayer.shadowOpacity = 0.95
        apexDotLayer.shadowRadius = 3.2
        apexDotLayer.shadowOffset = .zero
        hostLayer.addSublayer(apexDotLayer)
    }

    func update(
        tipInCanvas: NSPoint,
        tiltRadians: CGFloat,
        scale: CGFloat,
        palette: GlassActionPalette,
        pulseIntensity: CGFloat,
        alpha: CGFloat
    ) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)

        let origin = NSPoint(
            x: tipInCanvas.x - Self.tipLocal.x,
            y: tipInCanvas.y - Self.tipLocal.y
        )
        if frame.origin != origin {
            frame.origin = origin
        }

        // Pivot rotation & scale around the exact pointer hotspot tip so (0, 0) never drifts.
        let px = Self.tipLocal.x - bounds.midX
        let py = Self.tipLocal.y - bounds.midY
        var t = CATransform3DIdentity
        t = CATransform3DTranslate(t, px, py, 0)
        t = CATransform3DRotate(t, tiltRadians, 0, 0, 1)
        t = CATransform3DScale(t, scale, scale, 1)
        t = CATransform3DTranslate(t, -px, -py, 0)
        transformContainer.layer?.transform = t

        if palette != currentPalette {
            currentPalette = palette
            applyPalette(palette)
        }

        let clampedPulse = min(max(pulseIntensity, 0), 1)
        focalHaloLayer.opacity = Float(0.55 + 0.45 * clampedPulse)
        focalCoreLayer.opacity = Float(0.74 + 0.26 * clampedPulse)
        apexGlowLayer.opacity = Float(0.45 + 0.55 * clampedPulse)
        apexDotLayer.opacity = Float(0.78 + 0.22 * clampedPulse)
        alphaValue = alpha
        isHidden = alpha <= 0.004

        CATransaction.commit()
    }

    private func applyPalette(_ palette: GlassActionPalette) {
        shadowLayer.shadowColor = palette.shadowColor.cgColor
        frostGradientLayer.colors = [
            palette.frostTop.cgColor,
            palette.frostMid.cgColor,
            palette.frostTail.cgColor
        ]
        luminousRimGradient.colors = [
            palette.rimStart.cgColor,
            palette.rimMid.cgColor,
            palette.rimEnd.cgColor
        ]
        focalHaloLayer.colors = [
            NSColor.white.withAlphaComponent(0.72).cgColor,
            palette.dotColor.withAlphaComponent(0.36).cgColor,
            palette.dotColor.withAlphaComponent(0.0).cgColor
        ]
        focalCoreLayer.shadowColor = palette.dotColor.cgColor
        apexGlowLayer.colors = [
            NSColor.white.withAlphaComponent(0.92).cgColor,
            palette.dotColor.withAlphaComponent(0.52).cgColor,
            palette.dotColor.withAlphaComponent(0.0).cgColor
        ]
        apexDotLayer.shadowColor = palette.dotColor.cgColor
    }

    private static func tipRelative(_ dx: CGFloat, _ dyDown: CGFloat) -> CGPoint {
        CGPoint(x: tipLocal.x + dx, y: tipLocal.y - dyDown)
    }

    /// Sleek Apple-grade organic pointer silhouette with crisp hotspot tip at `(0, 0)` and soft rounded tail.
    private static func makePointerPath() -> CGPath {
        let p = Self.tipRelative
        let path = CGMutablePath()

        // Crisp micro-beveled precision apex at (0, 0)
        path.move(to: p(0.85, 0.45))
        path.addQuadCurve(to: p(0.0, 1.05), control: p(0.0, 0.0))

        // Organic left spine sweeping cleanly down
        path.addCurve(to: p(0.55, 22.0), control1: p(0.0, 7.8), control2: p(0.12, 15.8))

        // Softly rounded lower-left corner
        path.addCurve(to: p(3.1, 23.0), control1: p(0.72, 23.5), control2: p(1.9, 23.9))

        // Concave inner sweep into neck
        path.addCurve(to: p(8.0, 18.2), control1: p(4.8, 21.6), control2: p(6.3, 19.5))

        // Left side of tapered rounded tail
        path.addCurve(to: p(11.8, 26.0), control1: p(9.1, 20.4), control2: p(10.6, 23.6))

        // Smooth pill-rounded tail cap
        path.addCurve(to: p(14.6, 26.6), control1: p(12.4, 27.1), control2: p(13.6, 27.3))
        path.addCurve(to: p(15.4, 24.2), control1: p(15.5, 26.0), control2: p(15.9, 25.1))

        // Right side of tail curving back up into wing junction
        path.addCurve(to: p(11.8, 16.8), control1: p(14.2, 21.9), control2: p(12.8, 19.1))

        // Right wing out to softly rounded outer lobe
        path.addCurve(to: p(18.6, 15.8), control1: p(14.4, 16.6), control2: p(16.9, 16.6))
        path.addCurve(to: p(19.2, 13.4), control1: p(20.0, 15.2), control2: p(20.2, 14.2))

        // Sleek upper-right edge gliding cleanly back to precision tip
        path.addCurve(to: p(0.85, 0.45), control1: p(14.2, 9.5), control2: p(7.2, 4.3))
        path.closeSubpath()
        return path
    }

    /// Inner specular bevel catchlight along top-left edge and apex.
    private static func makeSpecularBevelPath() -> CGPath {
        let p = Self.tipRelative
        let path = CGMutablePath()
        path.move(to: p(1.85, 16.4))
        path.addCurve(to: p(1.65, 3.3), control1: p(1.55, 11.8), control2: p(1.45, 6.6))
        path.addQuadCurve(to: p(2.85, 2.75), control: p(1.85, 1.95))
        path.addCurve(to: p(14.0, 11.4), control1: p(6.6, 5.4), control2: p(10.8, 8.6))
        return path
    }

    private static func makeMaskImage(path: CGPath, size: NSSize) -> NSImage {
        let image = NSImage(size: size, flipped: false) { _ in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            ctx.setFillColor(NSColor.black.cgColor)
            ctx.addPath(path)
            ctx.fillPath()
            return true
        }
        image.isTemplate = false
        return image
    }
}

// MARK: - Frosted Glass Action Label Pill

@MainActor
private final class FrostedActionPillView: NSView {
    private let effectView: NSVisualEffectView
    private let sheenLayer: CAGradientLayer
    private let borderGradient: CAGradientLayer
    private let borderMask: CAShapeLayer
    private let dotLayer: CALayer
    private let iconView: NSImageView
    private let textField: NSTextField

    private var currentText: String = ""
    private var currentPalette: GlassActionPalette = .forAction(nil)
    private var lastMaskSize: NSSize = .zero

    override var isOpaque: Bool { false }

    override init(frame frameRect: NSRect) {
        self.effectView = NSVisualEffectView(frame: NSRect(origin: .zero, size: frameRect.size))
        self.sheenLayer = CAGradientLayer()
        self.borderGradient = CAGradientLayer()
        self.borderMask = CAShapeLayer()
        self.dotLayer = CALayer()
        self.iconView = NSImageView()
        self.textField = NSTextField(labelWithString: "")

        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = false
        layer?.backgroundColor = NSColor.clear.cgColor
        layer?.shadowColor = AuroraPalette.active.contactShadow.cgColor
        layer?.shadowOpacity = 0.36
        layer?.shadowRadius = 11.0
        layer?.shadowOffset = CGSize(width: 0, height: -3)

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
            NSColor.white.withAlphaComponent(0.18).cgColor,
            NSColor.white.withAlphaComponent(0.04).cgColor,
            NSColor.clear.cgColor
        ]
        sheenLayer.locations = [0.0, 0.48, 1.0]
        sheenLayer.startPoint = CGPoint(x: 0.5, y: 1.0)
        sheenLayer.endPoint = CGPoint(x: 0.5, y: 0.0)
        effectView.layer?.addSublayer(sheenLayer)

        borderGradient.startPoint = CGPoint(x: 0.0, y: 0.5)
        borderGradient.endPoint = CGPoint(x: 1.0, y: 0.5)
        borderMask.fillColor = nil
        borderMask.strokeColor = NSColor.white.cgColor
        borderMask.lineWidth = 1.0
        borderGradient.mask = borderMask
        effectView.layer?.addSublayer(borderGradient)

        dotLayer.cornerRadius = 3.0
        dotLayer.shadowOpacity = 0.88
        dotLayer.shadowRadius = 3.6
        dotLayer.shadowOffset = .zero
        effectView.layer?.addSublayer(dotLayer)

        iconView.imageScaling = .scaleProportionallyDown
        effectView.addSubview(iconView)

        textField.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        textField.textColor = NSColor.white.withAlphaComponent(0.96)
        textField.lineBreakMode = .byTruncatingTail
        textField.isBordered = false
        textField.drawsBackground = false
        effectView.addSubview(textField)

        isHidden = true
        alphaValue = 0
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func preferredSize(for text: String) -> NSSize {
        let clamped = String(text.prefix(40))
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 11.5, weight: .medium)
        ]
        let measured = (clamped as NSString).size(withAttributes: attrs)
        let width = min(max(ceil(measured.width) + 52.0, 78.0), 320.0)
        let height: CGFloat = 25.0
        return NSSize(width: width, height: height)
    }

    func configure(text: String, palette: GlassActionPalette) {
        let clamped = String(text.prefix(40))
        let sizeChanged = clamped != currentText
        if sizeChanged {
            currentText = clamped
            textField.stringValue = clamped
            let size = preferredSize(for: clamped)
            layoutInternal(size: size)
        }
        if palette != currentPalette || sizeChanged {
            currentPalette = palette
            iconView.image = SkydiveTheme.symbolImage(palette.sfSymbol, pointSize: 10.5, weight: .semibold)
            iconView.contentTintColor = palette.dotColor
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            dotLayer.backgroundColor = palette.dotColor.cgColor
            dotLayer.shadowColor = palette.dotColor.cgColor
            borderGradient.colors = [
                palette.rimMid.cgColor,
                NSColor.white.withAlphaComponent(0.50).cgColor,
                palette.rimEnd.cgColor
            ]
            layer?.shadowColor = palette.shadowColor.cgColor
            CATransaction.commit()
        }
    }

    func updateTransform(origin: NSPoint, alpha: CGFloat) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if frame.origin != origin {
            frame.origin = origin
        }
        alphaValue = alpha
        isHidden = alpha <= 0.004 || currentText.isEmpty
        CATransaction.commit()
    }

    private func layoutInternal(size: NSSize) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)

        let bounds = NSRect(origin: .zero, size: size)
        let radius = size.height / 2.0
        frame.size = size
        effectView.frame = bounds
        effectView.layer?.cornerRadius = radius
        sheenLayer.frame = bounds

        if abs(size.width - lastMaskSize.width) > 0.25 || abs(size.height - lastMaskSize.height) > 0.25 {
            lastMaskSize = size
            effectView.maskImage = SkydiveTheme.makePillMask(size: size)
        }

        let borderPath = CGPath(
            roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5),
            cornerWidth: radius - 0.5,
            cornerHeight: radius - 0.5,
            transform: nil
        )
        borderGradient.frame = bounds
        borderMask.frame = bounds
        borderMask.path = borderPath
        layer?.shadowPath = CGPath(
            roundedRect: bounds,
            cornerWidth: radius,
            cornerHeight: radius,
            transform: nil
        )

        dotLayer.frame = CGRect(x: 9.5, y: (size.height - 6.0) / 2.0, width: 6.0, height: 6.0)
        iconView.frame = NSRect(x: 18.5, y: (size.height - 12.5) / 2.0, width: 12.5, height: 12.5)
        textField.frame = NSRect(
            x: 34.0,
            y: (size.height - 15.0) / 2.0 - 0.5,
            width: max(14.0, size.width - 44.0),
            height: 16.0
        )

        CATransaction.commit()
    }
}

// MARK: - Main Overlay Canvas View

@MainActor
private final class PointerOverlayView: NSView {
    enum StepOutcome {
        case running
        case settledIdle
        case cleared
    }

    private struct Ripple {
        let point: NSPoint
        let button: String
        let palette: GlassActionPalette
        let startTime: TimeInterval
        let duration: TimeInterval = 0.42
    }

    private struct TrailSample {
        let point: NSPoint
        let time: TimeInterval
        let speed: CGFloat
    }

    var desktopOrigin: NSPoint = .zero

    private let cursorView = FrostedGlassCursorView(frame: NSRect(origin: .zero, size: FrostedGlassCursorView.canvasSize))
    private let actionPillView = FrostedActionPillView(frame: NSRect(x: 0, y: 0, width: 100, height: 25))

    // Target control highlight state (spring-interpolated between controls)
    private var highlightSpring: SpringRect?
    private var highlightAlphaSpring = Spring1D(value: 0, target: 0, stiffness: 260)
    private var highlightLabel: String = ""
    private var highlightRole: String = ""
    private var highlightSetTime: TimeInterval = 0

    // Virtual pointer 2D critically-damped spring physics + organic curved Bézier arc glides
    private var pointerSpring: Spring2D?
    private var arcStart: NSPoint = .zero
    private var arcControl: NSPoint = .zero
    private var arcEnd: NSPoint = .zero
    private var arcStartTime: TimeInterval?
    private var arcDuration: TimeInterval = 0
    private var tiltSpring = Spring1D(value: 0, target: 0, stiffness: 210)
    private var clickScaleSpring = Spring1D(value: 1.0, target: 1.0, stiffness: 520)
    private var clickDipUntil: TimeInterval = 0
    private var clickFlare: CGFloat = 0
    private var pointerLabel: String?
    private var pointerActionKind: String?
    private var pointerPalette: GlassActionPalette = .forAction(nil)

    // Action pill spring
    private var pillSpring: Spring2D?
    private var pillAlphaSpring = Spring1D(value: 0, target: 0, stiffness: 280)

    // Tapered aurora comet trail ring buffer (up to 20 samples over 220ms)
    private var trailSamples: [TrailSample] = []
    private let maxTrailSamples = 20
    private let trailLifetime: TimeInterval = 0.22

    // Ripples & master lifecycle alpha
    private var ripples: [Ripple] = []
    private var fadeOutStartTime: TimeInterval?
    private var fadeInStartTime: TimeInterval?
    private var masterAlpha: CGFloat = 0.0
    private var lastTickTime: TimeInterval = 0
    private var lastActivityTime: TimeInterval = 0

    var hasActiveContent: Bool {
        highlightSpring != nil
            || pointerSpring != nil
            || !ripples.isEmpty
            || !trailSamples.isEmpty
    }

    override var isOpaque: Bool { false }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay

        addSubview(actionPillView)
        addSubview(cursorView)
        cursorView.isHidden = true
        actionPillView.isHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func resetClockForResume(now: TimeInterval) {
        lastTickTime = now
    }

    private func ensureVisibleArrival(now: TimeInterval) {
        let wasHiddenOrFadingOut = fadeOutStartTime != nil || masterAlpha < 0.99
        fadeOutStartTime = nil
        if wasHiddenOrFadingOut && fadeInStartTime == nil {
            fadeInStartTime = now
        }
        lastActivityTime = now
    }

    func setTargetHighlight(_ rect: NSRect, label: String, role: String, now: TimeInterval) {
        if var spring = highlightSpring {
            spring.setTarget(rect)
            highlightSpring = spring
        } else {
            highlightSpring = SpringRect(rect: rect, stiffness: 320.0)
            highlightAlphaSpring = Spring1D(value: 0.0, target: 1.0, stiffness: 260.0)
        }
        highlightAlphaSpring.target = 1.0
        highlightLabel = label
        highlightRole = role
        highlightSetTime = now
        ensureVisibleArrival(now: now)
    }

    func movePointer(to point: NSPoint, label: String?, actionKind: String?, now: TimeInterval) {
        if var spring = pointerSpring {
            let current = spring.position
            let distance = hypot(point.x - current.x, point.y - current.y)
            spring.target = point
            if distance > 80.0 {
                // Organic curved quadratic Bézier glide for medium & long sweeps
                arcStart = current
                arcEnd = point
                arcControl = SkydiveTheme.computeArcControlPoint(from: current, to: point)
                arcStartTime = now
                arcDuration = min(max(Double(distance) / 1450.0, 0.26), 0.44)
            } else {
                arcStartTime = nil
            }
            pointerSpring = spring
        } else {
            pointerSpring = Spring2D(point: point, stiffness: 272.25)
            arcStartTime = nil
            trailSamples.removeAll(keepingCapacity: true)
            trailSamples.append(TrailSample(point: point, time: now, speed: 0))
        }
        pointerLabel = label
        pointerActionKind = actionKind
        pointerPalette = GlassActionPalette.forAction(actionKind)

        let pillText = formattedPillText()
        if let pillText {
            actionPillView.configure(text: pillText, palette: pointerPalette)
            let desired = desiredPillOrigin(forGlobalTip: pointerSpring?.position ?? point, text: pillText)
            if pillSpring == nil {
                pillSpring = Spring2D(point: desired, stiffness: 290.0)
            } else {
                pillSpring?.target = desired
            }
            pillAlphaSpring.target = 1.0
        } else {
            pillAlphaSpring.target = 0.0
        }

        ensureVisibleArrival(now: now)
    }

    func addClickRipple(at point: NSPoint, button: String, now: TimeInterval) {
        if pointerSpring == nil {
            pointerSpring = Spring2D(point: point, stiffness: 272.25)
        } else {
            pointerSpring?.target = point
        }
        ripples.append(Ripple(point: point, button: button, palette: pointerPalette, startTime: now))
        // Tactile click anticipation & spring settle: 1.0 -> 0.84 -> 1.0 + refraction flare
        clickScaleSpring.target = 0.84
        clickScaleSpring.velocity = min(clickScaleSpring.velocity, -2.4)
        clickDipUntil = now + 0.068
        clickFlare = 1.0
        ensureVisibleArrival(now: now)
    }

    func beginFadeOut(now: TimeInterval) {
        if fadeOutStartTime == nil {
            fadeOutStartTime = now
            fadeInStartTime = nil
        }
    }

    func stepAnimation(now: TimeInterval) -> StepOutcome {
        let dt = lastTickTime > 0 ? CGFloat(min(max(now - lastTickTime, 0.001), 0.033)) : (1.0 / 120.0)
        lastTickTime = now

        // 1. Master smooth fade-in (180ms ease-out) / fade-out (350ms ease-out cubic)
        if let fadeOutStart = fadeOutStartTime {
            let fadeDuration: TimeInterval = 0.35
            let progress = min(max((now - fadeOutStart) / fadeDuration, 0.0), 1.0)
            if progress >= 1.0 {
                clearAllState()
                return .cleared
            }
            let eased = 1.0 - pow(1.0 - progress, 3.0)
            masterAlpha = CGFloat(max(0.0, 1.0 - eased))
        } else if let fadeInStart = fadeInStartTime {
            let fadeInDuration: TimeInterval = 0.18
            let progress = min(max((now - fadeInStart) / fadeInDuration, 0.0), 1.0)
            let eased = 1.0 - pow(1.0 - progress, 3.0)
            masterAlpha = max(masterAlpha, CGFloat(eased))
            if progress >= 1.0 {
                masterAlpha = 1.0
                fadeInStartTime = nil
            }
        } else if masterAlpha < 1.0 {
            masterAlpha = 1.0
        }

        // 2. Step curved Bézier arc glide OR 2D critically-damped pointer spring + velocity banking + aurora comet trail
        var pointerActive = false
        if var spring = pointerSpring {
            if let aStart = arcStartTime, arcDuration > 0 {
                let rawT = min(max((now - aStart) / arcDuration, 0.0), 1.0)
                let easedT = SkydiveTheme.easeInOutCubic(CGFloat(rawT))
                let arcPt = SkydiveTheme.quadraticBezierPoint(
                    from: arcStart,
                    control: arcControl,
                    to: arcEnd,
                    t: easedT
                )
                let tangent = SkydiveTheme.quadraticBezierTangent(
                    from: arcStart,
                    control: arcControl,
                    to: arcEnd,
                    t: easedT
                )
                let dtScale = CGFloat(max(arcDuration, 0.08))
                spring.position = arcPt
                spring.velocity = CGVector(
                    dx: tangent.dx / dtScale,
                    dy: tangent.dy / dtScale
                )
                if rawT >= 1.0 {
                    arcStartTime = nil
                    spring.position = arcEnd
                    spring.velocity = .zero
                    tiltSpring.target = 0
                } else {
                    pointerActive = true
                }
            } else {
                spring.step(dt: dt)
            }

            let speed = spring.speed

            // Dynamic velocity banking tilt (±9° max), smoothed with its own spring
            let maxTiltRad = 9.0 * CGFloat.pi / 180.0
            let normalizedVx = max(-1.0, min(1.0, spring.velocity.dx / 1300.0))
            tiltSpring.target = -normalizedVx * maxTiltRad
            tiltSpring.step(dt: dt)

            if arcStartTime == nil && spring.isSettled() {
                spring.snapToTarget()
                tiltSpring.target = 0
                tiltSpring.step(dt: dt)
            } else {
                pointerActive = true
            }

            if !tiltSpring.isSettled(posThreshold: 0.0012, velThreshold: 0.015) {
                pointerActive = true
            } else {
                tiltSpring.snapToTarget()
            }

            // Sample tapered aurora comet trail when moving
            let pos = spring.position
            if speed > 22.0 {
                let shouldAppend: Bool
                if let last = trailSamples.last {
                    shouldAppend = hypot(pos.x - last.point.x, pos.y - last.point.y) >= 1.2
                } else {
                    shouldAppend = true
                }
                if shouldAppend {
                    trailSamples.append(TrailSample(point: pos, time: now, speed: speed))
                    if trailSamples.count > maxTrailSamples {
                        trailSamples.removeFirst(trailSamples.count - maxTrailSamples)
                    }
                }
            }

            pointerSpring = spring

            // Update action pill spring target beside current pointer position
            if let pillText = formattedPillText() {
                let desired = desiredPillOrigin(forGlobalTip: pos, text: pillText)
                if var pSpring = pillSpring {
                    pSpring.target = desired
                    pSpring.step(dt: dt)
                    if pSpring.isSettled(posThreshold: 0.2, velThreshold: 1.8) {
                        pSpring.snapToTarget()
                    } else {
                        pointerActive = true
                    }
                    pillSpring = pSpring
                } else {
                    pillSpring = Spring2D(point: desired, stiffness: 290.0)
                }
            }
        }

        // Pill alpha spring
        pillAlphaSpring.step(dt: dt)
        if pillAlphaSpring.isSettled(posThreshold: 0.004, velThreshold: 0.02) {
            pillAlphaSpring.snapToTarget()
        } else {
            pointerActive = true
        }

        // 3. Click scale-dip spring (1.0 -> 0.86 -> 1.0) & refraction flare
        if clickDipUntil > 0 && now >= clickDipUntil {
            clickDipUntil = 0
            clickScaleSpring.target = 1.0
        }
        clickScaleSpring.step(dt: dt)
        if clickDipUntil > 0 || !clickScaleSpring.isSettled(posThreshold: 0.0015, velThreshold: 0.015) {
            pointerActive = true
        } else {
            clickScaleSpring.snapToTarget()
        }

        if clickFlare > 0.004 {
            clickFlare = max(0, clickFlare - dt * 3.0)
            pointerActive = true
        } else {
            clickFlare = 0
        }

        // 4. Expire old trail samples cleanly so mist evaporates smoothly when stopped
        trailSamples.removeAll { (now - $0.time) >= trailLifetime }
        if !trailSamples.isEmpty {
            pointerActive = true
        }

        // 5. Expire finished click ripples
        ripples.removeAll { (now - $0.startTime) >= $0.duration }
        let hasActiveRipples = !ripples.isEmpty

        // 6. Step target control highlight spring & auto-expire stale highlight after 2.8s
        var highlightAnimating = false
        if var hSpring = highlightSpring {
            if (now - highlightSetTime) > 2.8 && fadeOutStartTime == nil {
                highlightAlphaSpring.target = 0.0
            }
            hSpring.step(dt: dt)
            if hSpring.isSettled() {
                hSpring.snapToTarget()
            } else {
                highlightAnimating = true
            }
            highlightSpring = hSpring

            highlightAlphaSpring.step(dt: dt)
            if highlightAlphaSpring.isSettled(posThreshold: 0.004, velThreshold: 0.02) {
                highlightAlphaSpring.snapToTarget()
                if highlightAlphaSpring.value <= 0.004 {
                    highlightSpring = nil
                }
            } else {
                highlightAnimating = true
            }
        }

        let stillAnimating = fadeOutStartTime != nil
            || fadeInStartTime != nil
            || pointerActive
            || hasActiveRipples
            || highlightAnimating

        if !hasActiveContent {
            clearAllState()
            return .cleared
        }

        return stillAnimating ? .running : .settledIdle
    }

    func syncSublayersAndNeedsDisplay() {
        let now = ProcessInfo.processInfo.systemUptime

        if let spring = pointerSpring {
            let localTip = toLocal(spring.position)
            let breathe = 0.35 + 0.25 * CGFloat(sin(now * 3.6))
            let pulseIntensity = min(1.0, breathe + clickFlare * 0.65)
            cursorView.update(
                tipInCanvas: localTip,
                tiltRadians: tiltSpring.value,
                scale: clickScaleSpring.value,
                palette: pointerPalette,
                pulseIntensity: pulseIntensity,
                alpha: masterAlpha
            )
        } else {
            cursorView.isHidden = true
            cursorView.alphaValue = 0
        }

        if let spring = pointerSpring, pillAlphaSpring.value > 0.004, let pillText = formattedPillText() {
            // Lock pill directly outside the cursor's full silhouette + banking margin so it NEVER overlaps!
            let desired = desiredPillOrigin(forGlobalTip: spring.position, text: pillText)
            let localOrigin = toLocal(desired)
            actionPillView.updateTransform(
                origin: localOrigin,
                alpha: masterAlpha * min(max(pillAlphaSpring.value, 0), 1)
            )
        } else {
            actionPillView.isHidden = true
            actionPillView.alphaValue = 0
        }

        needsDisplay = true
    }

    private func clearAllState() {
        highlightSpring = nil
        highlightAlphaSpring = Spring1D(value: 0, target: 0, stiffness: 260)
        pointerSpring = nil
        arcStartTime = nil
        tiltSpring = Spring1D(value: 0, target: 0, stiffness: 210)
        clickScaleSpring = Spring1D(value: 1.0, target: 1.0, stiffness: 520)
        clickDipUntil = 0
        clickFlare = 0
        pointerLabel = nil
        pointerActionKind = nil
        pillSpring = nil
        pillAlphaSpring = Spring1D(value: 0, target: 0, stiffness: 280)
        trailSamples.removeAll(keepingCapacity: true)
        ripples.removeAll(keepingCapacity: true)
        fadeOutStartTime = nil
        fadeInStartTime = nil
        masterAlpha = 0.0
        cursorView.isHidden = true
        cursorView.alphaValue = 0
        actionPillView.isHidden = true
        actionPillView.alphaValue = 0
    }

    private func formattedPillText() -> String? {
        SkydiveTheme.formatPointerPillText(actionKind: pointerActionKind, label: pointerLabel)
    }

    /// Computes a smooth, screen-edge-clamped global AppKit origin for the frosted action pill
    /// that stays strictly clear of the full cursor silhouette (right wing +19.2pt, tail -26.6pt, ±9° tilt).
    private func desiredPillOrigin(forGlobalTip tip: NSPoint, text: String) -> NSPoint {
        let size = actionPillView.preferredSize(for: text)
        let screenFrame = (NSScreen.screens.first(where: { $0.frame.contains(tip) })
            ?? NSScreen.main
            ?? NSScreen.screens.first)?.visibleFrame
            ?? NSRect(origin: desktopOrigin, size: bounds.size)

        let margin: CGFloat = 12.0
        // Safe clear gap beyond cursor's rightmost wing (+19.2pt) and tail tilt envelope (~+6pt)
        var x = tip.x + 30.0
        // Pill vertically aligned cleanly beside/below the lower half of the cursor body
        var y = tip.y - size.height - 16.0

        // Flip to left of cursor if close to right edge of active screen
        if x + size.width + margin > screenFrame.maxX {
            x = tip.x - size.width - 14.0
        }
        // Flip cleanly above cursor tip if close to bottom edge of active screen
        if y - margin < screenFrame.minY {
            y = tip.y + 16.0
        }

        x = min(max(x, screenFrame.minX + margin), max(screenFrame.minX + margin, screenFrame.maxX - size.width - margin))
        y = min(max(y, screenFrame.minY + margin), max(screenFrame.minY + margin, screenFrame.maxY - size.height - margin))
        return NSPoint(x: x, y: y)
    }

    private func toLocal(_ pt: NSPoint) -> NSPoint {
        NSPoint(x: pt.x - desktopOrigin.x, y: pt.y - desktopOrigin.y)
    }

    private func toLocal(_ rect: NSRect) -> NSRect {
        NSRect(
            x: rect.origin.x - desktopOrigin.x,
            y: rect.origin.y - desktopOrigin.y,
            width: rect.width,
            height: rect.height
        )
    }

    // MARK: - CoreGraphics Vector Layer Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard hasActiveContent, masterAlpha > 0.004,
              let ctx = NSGraphicsContext.current?.cgContext else { return }
        let now = ProcessInfo.processInfo.systemUptime

        ctx.saveGState()
        ctx.setAlpha(masterAlpha)

        // 1. Target control highlight box (Window glow border is rendered by WindowGlowOverlayController)
        if let hSpring = highlightSpring, highlightAlphaSpring.value > 0.004 {
            drawTargetGlassHighlight(
                hSpring.rect,
                alpha: min(max(highlightAlphaSpring.value, 0), 1),
                now: now,
                in: ctx
            )
        }

        // 3. Silky frosted mist motion trail behind fast cursor glides
        if trailSamples.count >= 2 {
            drawFrostedMotionTrail(now: now, in: ctx)
        }

        // 4. Dual concentric frosted glass click ripples
        if !ripples.isEmpty {
            drawFrostedClickRipples(now: now, in: ctx)
        }

        ctx.restoreGState()
    }

    private func drawTargetGlassHighlight(
        _ rawRect: NSRect,
        alpha: CGFloat,
        now: TimeInterval,
        in ctx: CGContext
    ) {
        let localTarget = toLocal(rawRect).insetBy(dx: -4, dy: -4)
        let radius: CGFloat = 10.0
        let pulse = CGFloat(0.78 + 0.18 * sin(now * 4.2))
        let cyanGlow = AuroraPalette.cyan.nsColor
        let violetGlow = AuroraPalette.violet.nsColor

        ctx.saveGState()
        ctx.setAlpha(masterAlpha * alpha)

        // Soft translucent aurora frosted glass fill
        let fillPath = NSBezierPath(roundedRect: localTarget, xRadius: radius, yRadius: radius)
        NSColor.white.withAlphaComponent(0.06).setFill()
        fillPath.fill()
        cyanGlow.withAlphaComponent(0.065).setFill()
        fillPath.fill()

        // Luminous aurora hairline border with soft outer refraction glow
        ctx.saveGState()
        ctx.setShadow(
            offset: .zero,
            blur: 10.0,
            color: cyanGlow.withAlphaComponent(0.48 * pulse).cgColor
        )
        fillPath.lineWidth = 1.6
        cyanGlow.withAlphaComponent(0.78 * pulse).setStroke()
        fillPath.stroke()
        ctx.restoreGState()

        // Subtle violet offset gradient wash inside target box for Skydive depth
        let wash = NSGradient(colors: [
            cyanGlow.withAlphaComponent(0.08 * pulse),
            violetGlow.withAlphaComponent(0.04 * pulse)
        ])
        wash?.draw(in: fillPath, angle: -25)

        // Crisp specular white inner rim
        let innerRim = NSBezierPath(
            roundedRect: localTarget.insetBy(dx: 0.8, dy: 0.8),
            xRadius: max(2, radius - 0.8),
            yRadius: max(2, radius - 0.8)
        )
        innerRim.lineWidth = 0.75
        NSColor.white.withAlphaComponent(0.54 * pulse).setStroke()
        innerRim.stroke()

        // Subtle luminous corner refraction arcs at all 4 corners
        drawCornerRefractionGlows(rect: localTarget, radius: radius, alpha: 0.86 * pulse, in: ctx)

        // Clean minimal target chip: prefer human-readable label over raw internal AX role noise
        let badgeText: String
        let cleanLabel = highlightLabel.trimmingCharacters(in: .whitespacesAndNewlines)
        if !cleanLabel.isEmpty {
            badgeText = String(cleanLabel.prefix(36))
        } else {
            badgeText = String(highlightRole.trimmingCharacters(in: .whitespacesAndNewlines).prefix(28))
        }
        if !badgeText.isEmpty {
            drawFrostedBadge(
                text: badgeText,
                at: NSPoint(x: localTarget.minX, y: localTarget.maxY + 10),
                accent: cyanGlow
            )
        }

        ctx.restoreGState()
    }

    private func drawCornerRefractionGlows(
        rect: NSRect,
        radius: CGFloat,
        alpha: CGFloat,
        in ctx: CGContext
    ) {
        let r = min(radius, min(rect.width, rect.height) * 0.35)
        let arm = min(10.0, min(rect.width, rect.height) * 0.25)

        ctx.saveGState()
        ctx.setStrokeColor(NSColor.white.withAlphaComponent(alpha).cgColor)
        ctx.setLineWidth(1.6)
        ctx.setLineCap(.round)

        let corners: [(CGPoint, CGFloat, CGFloat)] = [
            (CGPoint(x: rect.minX + r, y: rect.maxY - r), .pi * 0.5, .pi),           // Top-left
            (CGPoint(x: rect.maxX - r, y: rect.maxY - r), 0, .pi * 0.5),             // Top-right
            (CGPoint(x: rect.maxX - r, y: rect.minY + r), .pi * 1.5, .pi * 2.0),     // Bottom-right
            (CGPoint(x: rect.minX + r, y: rect.minY + r), .pi, .pi * 1.5)            // Bottom-left
        ]

        for (center, startAngle, endAngle) in corners {
            let arc = CGMutablePath()
            arc.addArc(center: center, radius: r, startAngle: startAngle, endAngle: endAngle, clockwise: false)
            ctx.addPath(arc)
            ctx.strokePath()
        }

        // Subtle top-edge specular catchlight bar
        if arm > 2 && rect.width > radius * 2.6 {
            let sheen = CGMutablePath()
            sheen.move(to: CGPoint(x: rect.minX + r + 4, y: rect.maxY - 0.6))
            sheen.addLine(to: CGPoint(x: rect.maxX - r - 4, y: rect.maxY - 0.6))
            ctx.setStrokeColor(NSColor.white.withAlphaComponent(alpha * 0.42).cgColor)
            ctx.setLineWidth(1.0)
            ctx.addPath(sheen)
            ctx.strokePath()
        }

        ctx.restoreGState()
    }

    private func drawFrostedMotionTrail(now: TimeInterval, in ctx: CGContext) {
        let count = trailSamples.count
        guard count >= 2 else { return }
        let stops = pointerPalette.trailStops

        ctx.saveGState()
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)

        // Render tapered iridescent aurora comet ribbon from oldest to newest
        for i in 1..<count {
            let s0 = trailSamples[i - 1]
            let s1 = trailSamples[i]
            let age1 = now - s1.time
            let lifeFactor = CGFloat(max(0.0, 1.0 - age1 / trailLifetime))
            let indexFactor = CGFloat(i) / CGFloat(count - 1)
            let speedFactor = min(max((s1.speed - 22.0) / 560.0, 0.2), 1.0)
            let strength = pow(indexFactor, 1.25) * lifeFactor * speedFactor
            guard strength > 0.01 else { continue }

            // Select aurora gradient stop from tail (violet/magenta) toward head (cyan/sky)
            let stopIdx = min(stops.count - 1, max(0, Int((1.0 - indexFactor) * CGFloat(stops.count - 1))))
            let segColor = stops[stopIdx]

            let p0 = toLocal(s0.point)
            let p1 = toLocal(s1.point)
            let bodyOffset = CGPoint(x: 4.5, y: -6.5)
            let a = CGPoint(x: p0.x + bodyOffset.x, y: p0.y + bodyOffset.y)
            let b = CGPoint(x: p1.x + bodyOffset.x, y: p1.y + bodyOffset.y)

            let outerWidth = 1.6 + indexFactor * 9.0
            let innerWidth = 0.7 + indexFactor * 2.8

            // Wide soft iridescent aurora mist pass
            ctx.beginPath()
            ctx.move(to: a)
            ctx.addLine(to: b)
            ctx.setStrokeColor(segColor.withAlphaComponent(0.30 * strength).cgColor)
            ctx.setLineWidth(outerWidth)
            ctx.strokePath()

            // Crisp luminous glass filament core
            ctx.beginPath()
            ctx.move(to: a)
            ctx.addLine(to: b)
            ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.46 * strength).cgColor)
            ctx.setLineWidth(innerWidth)
            ctx.strokePath()
        }

        ctx.restoreGState()
    }

    private func drawFrostedClickRipples(now: TimeInterval, in ctx: CGContext) {
        for ripple in ripples {
            let progress = CGFloat(min(max((now - ripple.startTime) / ripple.duration, 0.0), 1.0))
            let eased = 1.0 - pow(1.0 - progress, 3.0)
            let decay = 1.0 - progress
            let center = toLocal(ripple.point)

            let tint: NSColor = ripple.button == "right"
                ? NSColor(calibratedRed: 1.0, green: 0.74, blue: 0.34, alpha: 1.0)
                : ripple.palette.dotColor

            // Outer soft diffused frosted halo ring
            let outerRadius = 6.0 + eased * 36.0
            let outerRect = NSRect(
                x: center.x - outerRadius,
                y: center.y - outerRadius,
                width: outerRadius * 2,
                height: outerRadius * 2
            )
            ctx.saveGState()
            ctx.setShadow(
                offset: .zero,
                blur: 8.0,
                color: tint.withAlphaComponent(decay * 0.45).cgColor
            )
            let outerRing = NSBezierPath(ovalIn: outerRect)
            outerRing.lineWidth = 6.5 * (1.0 - eased * 0.68)
            tint.withAlphaComponent(decay * 0.30).setStroke()
            outerRing.stroke()
            ctx.restoreGState()

            // Secondary harmonic aurora wave ring
            let midColor = ripple.palette.trailStops.count > 2 ? ripple.palette.trailStops[2] : tint
            let midRadius = 5.0 + eased * 31.0
            let midRect = NSRect(
                x: center.x - midRadius,
                y: center.y - midRadius,
                width: midRadius * 2,
                height: midRadius * 2
            )
            let midRing = NSBezierPath(ovalIn: midRect)
            midRing.lineWidth = 2.0 * (1.0 - progress * 0.4)
            midColor.withAlphaComponent(decay * 0.56).setStroke()
            midRing.stroke()

            // Crisp inner frosted specular ring
            let innerRadius = 3.5 + eased * 22.0
            let innerRect = NSRect(
                x: center.x - innerRadius,
                y: center.y - innerRadius,
                width: innerRadius * 2,
                height: innerRadius * 2
            )
            let innerRing = NSBezierPath(ovalIn: innerRect)
            innerRing.lineWidth = 1.45 * (1.0 - progress * 0.45)
            NSColor.white.withAlphaComponent(decay * 0.90).setStroke()
            innerRing.stroke()

            // Brief central glass refraction flash in first 38% of click
            if progress < 0.38 {
                let flashAlpha = (1.0 - progress / 0.38) * 0.42
                let flashR = 3.5 + eased * 11.0
                let flashRect = NSRect(
                    x: center.x - flashR,
                    y: center.y - flashR,
                    width: flashR * 2,
                    height: flashR * 2
                )
                let flashPath = NSBezierPath(ovalIn: flashRect)
                NSColor.white.withAlphaComponent(flashAlpha).setFill()
                flashPath.fill()
            }
        }
    }

    private func drawFrostedBadge(text: String, at origin: NSPoint, accent: NSColor) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 10.5, weight: .medium),
            .foregroundColor: NSColor.white.withAlphaComponent(0.94)
        ]
        let ns = text as NSString
        let textSize = ns.size(withAttributes: attrs)
        let padX: CGFloat = 9.0
        let padY: CGFloat = 3.5
        let rect = NSRect(
            x: origin.x,
            y: origin.y,
            width: textSize.width + padX * 2 + 10.0,
            height: textSize.height + padY * 2
        )
        let radius = rect.height / 2.0

        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.28)
        shadow.shadowOffset = NSSize(width: 0, height: -2)
        shadow.shadowBlurRadius = 7
        shadow.set()

        let pill = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
        NSColor(calibratedWhite: 0.10, alpha: 0.66).setFill()
        pill.fill()
        NSGraphicsContext.restoreGraphicsState()

        // Specular top sheen inside capsule
        let gloss = NSGradient(colors: [
            NSColor.white.withAlphaComponent(0.16),
            NSColor.white.withAlphaComponent(0.02)
        ])
        gloss?.draw(in: pill, angle: -90)

        // Hairline glass border
        NSColor.white.withAlphaComponent(0.32).setStroke()
        pill.lineWidth = 0.9
        pill.stroke()

        // Tiny glowing accent indicator dot
        let dotRect = NSRect(x: rect.minX + 7.5, y: rect.midY - 2.75, width: 5.5, height: 5.5)
        accent.setFill()
        NSBezierPath(ovalIn: dotRect).fill()

        ns.draw(
            at: NSPoint(x: rect.minX + padX + 8.0, y: rect.minY + padY - 0.5),
            withAttributes: attrs
        )
    }
}
