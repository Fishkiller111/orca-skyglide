import AppKit
import Foundation
import QuartzCore

// MARK: - Semantic Visual States

enum SkydiveGlowState: String, Sendable, Equatable {
    case observing
    case acting
    case approval
    case success
    case stopped
    case clear

    /// Maps daemon `window_frame` `mode` and optional explicit `state` into a glow semantic.
    static func resolve(mode: String?, explicitState: String?) -> SkydiveGlowState {
        let s = (explicitState ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch s {
        case "clear", "hide", "hidden", "none":
            return .clear
        case "approval", "approval_required", "risky", "confirm":
            return .approval
        case "success", "done", "complete", "completed":
            return .success
        case "stopped", "error", "aborted", "failed":
            return .stopped
        case "acting", "driving", "running", "active", "starting":
            return .acting
        case "observing", "thinking", "preview", "observe":
            return .observing
        default:
            break
        }

        let m = (mode ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch m {
        case "drive", "acting", "active", "running":
            return .acting
        case "approval", "approval_required":
            return .approval
        case "success", "done":
            return .success
        case "stopped", "error":
            return .stopped
        case "clear":
            return .clear
        default:
            return .observing
        }
    }

    /// Angular rotation duration (seconds per full 360° sweep). Higher = calmer.
    var rotationDuration: CFTimeInterval {
        switch self {
        case .acting: return 3.6        // ~0.28 rev/s lively aurora flow
        case .observing: return 6.8     // ~0.15 rev/s serene breathing flow
        case .approval: return 5.2      // warm pulsing amber drift
        case .success: return 2.4       // crisp celebratory sweep
        case .stopped: return 8.0       // calm settle before fade
        case .clear: return 0
        }
    }

    /// Primary stroke thickness around the target window bezel (in points).
    var strokeWidth: CGFloat {
        switch self {
        case .acting: return 5.0
        case .approval: return 5.2
        case .success: return 4.8
        case .stopped: return 4.4
        case .observing: return 4.4
        case .clear: return 0
        }
    }

    /// Multiplier for outer/inner atmospheric bloom intensity.
    var bloomIntensity: Float {
        switch self {
        case .acting: return 0.96
        case .approval: return 0.95
        case .success: return 0.90
        case .observing: return 0.84
        case .stopped: return 0.85
        case .clear: return 0
        }
    }

    var defaultLabelSuffix: String {
        switch self {
        case .acting: return "acting"
        case .observing: return "observing"
        case .approval: return "approval"
        case .success: return "done"
        case .stopped: return "stopped"
        case .clear: return ""
        }
    }

    var sfSymbolName: String {
        switch self {
        case .acting: return "sparkles"
        case .observing: return "eye"
        case .approval: return "exclamationmark.shield.fill"
        case .success: return "checkmark.circle.fill"
        case .stopped: return "stop.circle.fill"
        case .clear: return "circle"
        }
    }
}

// MARK: - Aurora Color Tokens (Skydive Aurora Liquid Glass)

struct AuroraColorStop: Sendable, Equatable {
    let r: CGFloat
    let g: CGFloat
    let b: CGFloat
    let a: CGFloat

    init(hex: UInt32, alpha: CGFloat = 1.0) {
        self.r = CGFloat((hex >> 16) & 0xFF) / 255.0
        self.g = CGFloat((hex >> 8) & 0xFF) / 255.0
        self.b = CGFloat(hex & 0xFF) / 255.0
        self.a = alpha
    }

    var nsColor: NSColor {
        NSColor(srgbRed: r, green: g, blue: b, alpha: a)
    }

    var cgColor: CGColor {
        CGColor(srgbRed: r, green: g, blue: b, alpha: a)
    }
}

struct AuroraPalette: Sendable, Equatable {
    let stops: [AuroraColorStop]
    let primaryAccent: AuroraColorStop
    let secondaryAccent: AuroraColorStop
    let contactShadow: AuroraColorStop

    /// Seamless wrap-around conic gradient color array (first stop repeated at end to eliminate hard seams).
    var conicWrapColors: [CGColor] {
        guard let first = stops.first else { return [] }
        return (stops + [first]).map(\.cgColor)
    }

    var conicWrapLocations: [NSNumber] {
        let count = stops.count
        guard count > 0 else { return [] }
        return (0...count).map { NSNumber(value: Double($0) / Double(count)) }
    }

    // Core Skydive Aurora tokens
    static let cyan      = AuroraColorStop(hex: 0x38BDF8)
    static let sky       = AuroraColorStop(hex: 0x60A5FA)
    static let indigo    = AuroraColorStop(hex: 0x818CF8)
    static let violet    = AuroraColorStop(hex: 0xA855F7)
    static let magenta   = AuroraColorStop(hex: 0xEC4899)
    static let teal      = AuroraColorStop(hex: 0x2DD4BF)
    static let periwinkle = AuroraColorStop(hex: 0x6366F1)
    static let lavender  = AuroraColorStop(hex: 0xC084FC)
    static let amber     = AuroraColorStop(hex: 0xFBBF24)
    static let gold      = AuroraColorStop(hex: 0xF59E0B)
    static let coral     = AuroraColorStop(hex: 0xFB7185)
    static let emerald   = AuroraColorStop(hex: 0x34D399)
    static let aqua      = AuroraColorStop(hex: 0x22D3EE)
    static let rose      = AuroraColorStop(hex: 0xF43F5E)
    static let slate     = AuroraColorStop(hex: 0x94A3B8)

    static let active = AuroraPalette(
        stops: [cyan, sky, indigo, violet, magenta],
        primaryAccent: cyan,
        secondaryAccent: violet,
        contactShadow: AuroraColorStop(hex: 0x312E81, alpha: 0.44)
    )

    static let observing = AuroraPalette(
        stops: [teal, cyan, periwinkle, lavender],
        primaryAccent: teal,
        secondaryAccent: periwinkle,
        contactShadow: AuroraColorStop(hex: 0x1E1B4B, alpha: 0.36)
    )

    static let approval = AuroraPalette(
        stops: [amber, gold, coral, amber],
        primaryAccent: amber,
        secondaryAccent: coral,
        contactShadow: AuroraColorStop(hex: 0x78350F, alpha: 0.42)
    )

    static let success = AuroraPalette(
        stops: [emerald, aqua, teal, emerald],
        primaryAccent: emerald,
        secondaryAccent: aqua,
        contactShadow: AuroraColorStop(hex: 0x064E3B, alpha: 0.36)
    )

    static let stopped = AuroraPalette(
        stops: [rose, coral, AuroraColorStop(hex: 0xF97316), rose],
        primaryAccent: rose,
        secondaryAccent: coral,
        contactShadow: AuroraColorStop(hex: 0x4C0519, alpha: 0.42)
    )

    static let scroll = AuroraPalette(
        stops: [indigo, violet, lavender, cyan],
        primaryAccent: violet,
        secondaryAccent: indigo,
        contactShadow: AuroraColorStop(hex: 0x2E1065, alpha: 0.38)
    )

    static let muted = AuroraPalette(
        stops: [slate, AuroraColorStop(hex: 0x64748B), slate],
        primaryAccent: slate,
        secondaryAccent: AuroraColorStop(hex: 0x64748B),
        contactShadow: AuroraColorStop(hex: 0x0F172A, alpha: 0.28)
    )

    static func forGlowState(_ state: SkydiveGlowState) -> AuroraPalette {
        switch state {
        case .acting: return .active
        case .observing, .clear: return .observing
        case .approval: return .approval
        case .success: return .success
        case .stopped: return .stopped
        }
    }

    static func forAction(_ actionKind: String?) -> AuroraPalette {
        switch (actionKind ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "fill", "type", "input", "replace_lines", "set_value", "edit":
            return .approval
        case "done", "complete", "completed", "success", "submit", "confirm":
            return .success
        case "scroll", "drag", "hold", "swipe", "pan":
            return .scroll
        case "stop", "stopped", "error":
            return .stopped
        default:
            return .active
        }
    }
}

// MARK: - Unified Skydive Theme Tokens & Geometry Helpers

enum SkydiveTheme {
    // Radii
    static let windowCornerRadius: CGFloat = 12.0
    static let voiceIslandCompactRadius: CGFloat = 34.0
    static let voiceIslandExpandedRadius: CGFloat = 24.0
    static let statusHudRadius: CGFloat = 23.0
    static let approvalSheetRadius: CGFloat = 18.0
    static let actionPillRadius: CGFloat = 12.5

    // Optical surface strokes
    static let specularRimWidth: CGFloat = 1.0
    static let innerHairlineWidth: CGFloat = 0.85

    // Motion timings
    static let glowFadeInDuration: TimeInterval = 0.22
    static let glowFadeOutDuration: TimeInterval = 0.38
    static let glowInactivityTimeout: TimeInterval = 6.0

    // Specular rim colors (legible on both pure white web pages and dark IDEs)
    static let lightWallpaperContrastStroke = NSColor(srgbRed: 0.05, green: 0.07, blue: 0.14, alpha: 0.24)
    static let innerSpecularWhite = NSColor.white.withAlphaComponent(0.76)

    // MARK: - Pure Coordinate Conversion Helpers (Testable)

    /// Converts a Quartz/AX top-left global screen point to AppKit bottom-left coordinates.
    static func axPointToAppKit(x: Double, y: Double, primaryMaxY: CGFloat) -> NSPoint {
        NSPoint(x: CGFloat(x), y: primaryMaxY - CGFloat(y))
    }

    /// Converts a Quartz/AX top-left global screen rect to AppKit bottom-left coordinates.
    static func axRectToAppKit(_ rect: OverlayRect, primaryMaxY: CGFloat) -> NSRect {
        NSRect(
            x: CGFloat(rect.x),
            y: primaryMaxY - CGFloat(rect.y) - CGFloat(rect.height),
            width: CGFloat(rect.width),
            height: CGFloat(rect.height)
        )
    }

    /// Clamps a rounded corner radius safely to at most half the smaller rectangle dimension.
    static func clampedRadius(_ desired: CGFloat, for size: NSSize) -> CGFloat {
        max(0, min(desired, min(size.width, size.height) * 0.5))
    }

    /// Insets window bounds that sit flush with or past screen edges so all 4 glowing edges
    /// and rounded corners stay unmistakably visible inside the viewport (even on maximized windows).
    static func clampGlowRectToVisibleFrame(
        _ rect: NSRect,
        visibleFrame: NSRect,
        edgeInset: CGFloat = 3.5
    ) -> NSRect {
        let safe = visibleFrame.insetBy(dx: edgeInset, dy: edgeInset)
        guard safe.width > 40, safe.height > 40 else { return rect }
        let minX = max(rect.minX, safe.minX)
        let minY = max(rect.minY, safe.minY)
        let maxX = min(rect.maxX, safe.maxX)
        let maxY = min(rect.maxY, safe.maxY)
        guard maxX - minX >= 20, maxY - minY >= 20 else { return rect }
        return NSRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }

    /// Formats a clean human-readable label for the frosted cursor action pill, dropping
    /// redundant/awkward raw verb prefixes like `do`, `done`, or `move`.
    static func formatPointerPillText(actionKind: String?, label: String?) -> String? {
        let cleanLabel = (label ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let kind = (actionKind ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()

        let prefix: String?
        switch kind {
        case "click", "invoke", "press":
            prefix = "Click"
        case "right_click", "rightclick":
            prefix = "Right-click"
        case "double_click", "doubleclick":
            prefix = "Double-click"
        case "fill", "type", "input", "replace_lines", "set_value", "edit":
            prefix = "Type"
        case "scroll", "swipe", "pan":
            prefix = "Scroll"
        case "drag", "hold":
            prefix = "Drag"
        case "done", "complete", "completed", "success", "submit", "confirm", "move", "hover", "do", "":
            prefix = nil
        default:
            prefix = kind.prefix(1).uppercased() + kind.dropFirst()
        }

        let parts = [prefix, cleanLabel.isEmpty ? nil : cleanLabel].compactMap { $0 }
        guard !parts.isEmpty else { return nil }
        return String(parts.joined(separator: " · ").prefix(40))
    }

    // MARK: - Curved Quadratic Bézier Arc Trajectory Math (Testable)

    /// Computes a deterministic gentle perpendicular control point for pointer glide arcs.
    /// Short moves (`<= 80 pt`) return the exact linear midpoint so micro-adjustments stay razor direct.
    static func computeArcControlPoint(from start: NSPoint, to end: NSPoint) -> NSPoint {
        let dx = end.x - start.x
        let dy = end.y - start.y
        let distance = hypot(dx, dy)
        let mid = NSPoint(x: (start.x + end.x) * 0.5, y: (start.y + end.y) * 0.5)
        guard distance > 80.0 else { return mid }

        // Smoothly ramp perpendicular bow from 0 up to ~42pt proportional to distance
        let rawBow = (distance - 80.0) * 0.11
        let bow = min(max(rawBow, 10.0), 42.0)

        // Deterministic side bias: gently arc upward on horizontal moves, gracefully right on vertical moves
        let nx = -dy / distance
        let ny = dx / distance
        let preferredSign: CGFloat
        if abs(dx) >= abs(dy) {
            preferredSign = ny >= 0 ? 1.0 : -1.0
        } else {
            preferredSign = nx >= 0 ? 1.0 : -1.0
        }

        return NSPoint(x: mid.x + nx * bow * preferredSign, y: mid.y + ny * bow * preferredSign)
    }

    /// Evaluates a quadratic Bézier curve at parameter `t` in `[0, 1]`.
    static func quadraticBezierPoint(
        from p0: NSPoint,
        control p1: NSPoint,
        to p2: NSPoint,
        t: CGFloat
    ) -> NSPoint {
        let u = min(max(t, 0.0), 1.0)
        let inv = 1.0 - u
        let x = inv * inv * p0.x + 2.0 * inv * u * p1.x + u * u * p2.x
        let y = inv * inv * p0.y + 2.0 * inv * u * p1.y + u * u * p2.y
        return NSPoint(x: x, y: y)
    }

    /// Evaluates the tangent vector `(dx/dt, dy/dt)` of a quadratic Bézier curve at `t`.
    static func quadraticBezierTangent(
        from p0: NSPoint,
        control p1: NSPoint,
        to p2: NSPoint,
        t: CGFloat
    ) -> CGVector {
        let u = min(max(t, 0.0), 1.0)
        let dx = 2.0 * (1.0 - u) * (p1.x - p0.x) + 2.0 * u * (p2.x - p1.x)
        let dy = 2.0 * (1.0 - u) * (p1.y - p0.y) + 2.0 * u * (p2.y - p1.y)
        return CGVector(dx: dx, dy: dy)
    }

    /// Smooth cubic ease-out curve.
    static func easeOutCubic(_ t: CGFloat) -> CGFloat {
        let u = min(max(t, 0.0), 1.0)
        let inv = 1.0 - u
        return 1.0 - inv * inv * inv
    }

    /// Smooth quintic ease-in-out curve for luxury Skydive motion.
    static func easeInOutCubic(_ t: CGFloat) -> CGFloat {
        let u = min(max(t, 0.0), 1.0)
        if u < 0.5 {
            return 4.0 * u * u * u
        }
        let inv = -2.0 * u + 2.0
        return 1.0 - (inv * inv * inv) * 0.5
    }

    // MARK: - Anti-Aliased Mask & Liquid Glass Surface Recipes

    @MainActor
    static func makeRoundedMask(size: NSSize, radius: CGFloat) -> NSImage {
        let width = max(1, ceil(size.width))
        let height = max(1, ceil(size.height))
        let r = clampedRadius(radius, for: NSSize(width: width, height: height))
        let img = NSImage(size: NSSize(width: width, height: height), flipped: false) { rect in
            NSGraphicsContext.current?.shouldAntialias = true
            NSColor.clear.setFill()
            rect.fill()
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: r, yRadius: r).fill()
            return true
        }
        img.isTemplate = false
        return img
    }

    @MainActor
    static func makePillMask(size: NSSize) -> NSImage {
        makeRoundedMask(size: size, radius: min(size.width, size.height) * 0.5)
    }

    /// Configures a borderless panel/window content view & NSVisualEffectView with zero corner halos.
    @MainActor
    static func configureMaskedGlassPanel(
        _ panel: NSPanel,
        effectView: NSVisualEffectView,
        size: NSSize,
        cornerRadius: CGFloat
    ) {
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.appearance = NSAppearance(named: .darkAqua)

        if let content = panel.contentView {
            content.wantsLayer = true
            content.layer?.backgroundColor = NSColor.clear.cgColor
            content.layer?.isOpaque = false
        }

        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.appearance = NSAppearance(named: .darkAqua)
        effectView.wantsLayer = true
        effectView.layer?.backgroundColor = NSColor.clear.cgColor
        effectView.layer?.isOpaque = false
        effectView.layer?.cornerRadius = cornerRadius
        effectView.layer?.masksToBounds = true
        effectView.maskImage = makeRoundedMask(size: size, radius: cornerRadius)
        panel.invalidateShadow()
    }

    /// Builds a clean SF Symbol image configured for Liquid Glass pill controls.
    @MainActor
    static func symbolImage(
        _ name: String,
        pointSize: CGFloat,
        weight: NSFont.Weight = .semibold,
        accessibilityDescription: String? = nil
    ) -> NSImage? {
        let cfg = NSImage.SymbolConfiguration(pointSize: pointSize, weight: weight)
        return NSImage(systemSymbolName: name, accessibilityDescription: accessibilityDescription)?
            .withSymbolConfiguration(cfg)
    }
}
