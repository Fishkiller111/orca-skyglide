#!/usr/bin/env swift
// Generates flagship dark-obsidian Skydive Aurora Liquid Glass assets for Orca SkyGlide v0.9 Beta.
// Pure macOS AppKit / CoreGraphics / ImageIO — zero external dependencies, 100% reproducible,
// and 100% sanitized (no real emails, keys, paths, or private projects).
//
// Outputs:
//   docs/assets/banner.png                 (1600x520)
//   docs/assets/banner_frames/frame_*.png  (1280x416, 28 frames -> encode docs/assets/banner.gif with ffmpeg)
//   docs/assets/showcase-aurora-glow.png   (1600x1000)
//   docs/assets/showcase-dual-track.png    (1600x1000)
//   docs/assets/showcase-panel-settings.png(1600x1000)
//   docs/assets/showcase-benchmarks.png    (1600x1000)
//   plugin/assets/cover.png                (1600x1000, <= 1024 KB)
//   plugin/assets/screenshot-overview.png  (1600x1000, <= 1536 KB)
//   plugin/assets/screenshot-benchmarks.png(1600x1000, <= 1536 KB)

import AppKit
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let fm = FileManager.default
let scriptPath = CommandLine.arguments[0]
let repoRoot = URL(fileURLWithPath: scriptPath)
    .standardizedFileURL
    .deletingLastPathComponent()
    .deletingLastPathComponent()

let docsAssetsDir = repoRoot.appendingPathComponent("docs/assets")
let framesDir = docsAssetsDir.appendingPathComponent("banner_frames")
let pluginAssetsDir = repoRoot.appendingPathComponent("plugin/assets")

try? fm.createDirectory(at: docsAssetsDir, withIntermediateDirectories: true)
try? fm.createDirectory(at: framesDir, withIntermediateDirectories: true)
try? fm.createDirectory(at: pluginAssetsDir, withIntermediateDirectories: true)

let heroEmblem = NSImage(contentsOf: pluginAssetsDir.appendingPathComponent("hero-emblem.png"))
let voiceOrb = NSImage(contentsOf: pluginAssetsDir.appendingPathComponent("voice-orb-active.png"))

// MARK: - Color & Palette

func rgba(_ hex: UInt32, _ a: CGFloat = 1.0) -> CGColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return CGColor(srgbRed: r, green: g, blue: b, alpha: a)
}

func nsColor(_ hex: UInt32, _ a: CGFloat = 1.0) -> NSColor {
    NSColor(cgColor: rgba(hex, a))!
}

enum Palette {
    static let bg = rgba(0x060913)
    static let bgDeep = rgba(0x04060D)
    static let cardFill = rgba(0x0C1122, 0.84)
    static let cardFillSoft = rgba(0x10172D, 0.72)
    static let cardFillStrong = rgba(0x0A0F1F, 0.94)
    static let border = rgba(0x94A3B8, 0.17)
    static let borderBright = rgba(0xFFFFFF, 0.16)
    static let borderSubtle = rgba(0x94A3B8, 0.10)

    static let cyan: UInt32 = 0x38BDF8
    static let blue: UInt32 = 0x60A5FA
    static let indigo: UInt32 = 0x818CF8
    static let purple: UInt32 = 0xA855F7
    static let pink: UInt32 = 0xEC4899
    static let emerald: UInt32 = 0x34D399
    static let amber: UInt32 = 0xFBBF24
    static let rose: UInt32 = 0xFB7185

    static let textPrimary: UInt32 = 0xF8FAFC
    static let textSecondary: UInt32 = 0xCBD5E1
    static let textMuted: UInt32 = 0x94A3B8
    static let textDim: UInt32 = 0x64748B

    static let auroraStops: [UInt32] = [cyan, blue, indigo, purple, pink, indigo, blue, cyan]
}

func auroraColor(t: CGFloat, alpha: CGFloat = 1.0) -> CGColor {
    let wrapped = t - floor(t)
    let colors: [(CGFloat, UInt32)] = [
        (0.00, Palette.cyan),
        (0.22, Palette.blue),
        (0.42, Palette.indigo),
        (0.62, Palette.purple),
        (0.80, Palette.pink),
        (1.00, Palette.cyan),
    ]
    for i in 0..<(colors.count - 1) {
        let (t0, c0) = colors[i]
        let (t1, c1) = colors[i + 1]
        if wrapped >= t0 && wrapped <= t1 {
            let f = (wrapped - t0) / max(0.0001, t1 - t0)
            let r0 = CGFloat((c0 >> 16) & 0xFF) / 255.0
            let g0 = CGFloat((c0 >> 8) & 0xFF) / 255.0
            let b0 = CGFloat(c0 & 0xFF) / 255.0
            let r1 = CGFloat((c1 >> 16) & 0xFF) / 255.0
            let g1 = CGFloat((c1 >> 8) & 0xFF) / 255.0
            let b1 = CGFloat(c1 & 0xFF) / 255.0
            return CGColor(
                srgbRed: r0 + (r1 - r0) * f,
                green: g0 + (g1 - g0) * f,
                blue: b0 + (b1 - b0) * f,
                alpha: alpha
            )
        }
    }
    return rgba(Palette.cyan, alpha)
}

// MARK: - Drawing Primitives (Top-Left Origin Coordinates)

struct Canvas {
    let width: Int
    let height: Int
    let ctx: CGContext

    init(width: Int, height: Int) {
        self.width = width
        self.height = height
        let cs = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        self.ctx = CGContext(
            data: nil,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: cs,
            bitmapInfo: bitmapInfo
        )!
        self.ctx.setAllowsAntialiasing(true)
        self.ctx.setShouldAntialias(true)
        self.ctx.interpolationQuality = .high
        // Flip to top-left origin so layout math is effortless.
        self.ctx.translateBy(x: 0, y: CGFloat(height))
        self.ctx.scaleBy(x: 1, y: -1)
    }

    func savePNG(to url: URL) {
        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
            fputs("ERROR: Failed to save PNG to \(url.path)\n", stderr)
            exit(1)
        }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)
    }

    func saveOptimizedPNG(to url: URL) {
        // Save as 24-bit RGB without alpha if opaque, reducing PNG size nicely while keeping crisp Retina sharpness.
        guard let image = ctx.makeImage() else {
            fputs("ERROR: Failed to snapshot image for \(url.path)\n", stderr)
            exit(1)
        }
        let cs = CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.noneSkipLast.rawValue
        if let rgbCtx = CGContext(
            data: nil,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: cs,
            bitmapInfo: info
        ) {
            rgbCtx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            if let rgbImg = rgbCtx.makeImage(),
               let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) {
                let props: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: 1.0]
                CGImageDestinationAddImage(dest, rgbImg, props as CFDictionary)
                CGImageDestinationFinalize(dest)
                return
            }
        }
        savePNG(to: url)
    }
}

func rrPath(_ rect: CGRect, radius: CGFloat) -> CGPath {
    let r = min(radius, min(rect.width, rect.height) * 0.5)
    return CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil)
}

func fillRadialGlow(_ ctx: CGContext, center: CGPoint, radius: CGFloat, colorHex: UInt32, alpha: CGFloat) {
    let cs = CGColorSpaceCreateDeviceRGB()
    let colors = [rgba(colorHex, alpha), rgba(colorHex, alpha * 0.35), rgba(colorHex, 0)] as CFArray
    let locs: [CGFloat] = [0, 0.42, 1.0]
    guard let grad = CGGradient(colorsSpace: cs, colors: colors, locations: locs) else { return }
    ctx.drawRadialGradient(
        grad,
        startCenter: center,
        startRadius: 0,
        endCenter: center,
        endRadius: radius,
        options: [.drawsAfterEndLocation]
    )
}

func drawBackdrop(_ ctx: CGContext, w: CGFloat, h: CGFloat, phase: CGFloat = 0) {
    let cs = CGColorSpaceCreateDeviceRGB()
    let bgColors = [rgba(0x050812), rgba(0x080D1C), rgba(0x060914)] as CFArray
    if let grad = CGGradient(colorsSpace: cs, colors: bgColors, locations: [0, 0.5, 1]) {
        ctx.drawLinearGradient(grad, start: .zero, end: CGPoint(x: w, y: h), options: [])
    }

    let dx = sin(phase * .pi * 2) * w * 0.025
    let dy = cos(phase * .pi * 2) * h * 0.04
    fillRadialGlow(ctx, center: CGPoint(x: w * 0.14 + dx, y: h * 0.18 + dy), radius: max(w, h) * 0.48, colorHex: 0x0EA5E9, alpha: 0.16)
    fillRadialGlow(ctx, center: CGPoint(x: w * 0.80 - dx, y: h * 0.32 - dy), radius: max(w, h) * 0.52, colorHex: 0x6366F1, alpha: 0.19)
    fillRadialGlow(ctx, center: CGPoint(x: w * 0.72 + dx, y: h * 0.86), radius: max(w, h) * 0.44, colorHex: 0xEC4899, alpha: 0.12)
    fillRadialGlow(ctx, center: CGPoint(x: w * 0.25, y: h * 0.88 - dy), radius: max(w, h) * 0.36, colorHex: 0x38BDF8, alpha: 0.09)

    // Subtle architectural dot grid
    let step: CGFloat = w >= 1500 ? 40 : 34
    ctx.setFillColor(rgba(0x94A3B8, 0.055))
    var y: CGFloat = step * 0.5
    while y < h {
        var x: CGFloat = step * 0.5
        while x < w {
            ctx.fillEllipse(in: CGRect(x: x - 0.85, y: y - 0.85, width: 1.7, height: 1.7))
            x += step
        }
        y += step
    }

    // Crisp outer vignette hairline
    let frame = CGRect(x: 0.5, y: 0.5, width: w - 1, height: h - 1)
    ctx.setStrokeColor(rgba(0xFFFFFF, 0.06))
    ctx.setLineWidth(1)
    ctx.stroke(frame)
}

func drawGlassCard(
    _ ctx: CGContext,
    rect: CGRect,
    radius: CGFloat = 18,
    fill: CGColor = Palette.cardFill,
    stroke: CGColor = Palette.border,
    lineWidth: CGFloat = 1.2,
    specularTop: Bool = true,
    shadowAlpha: CGFloat = 0.42
) {
    ctx.saveGState()
    if shadowAlpha > 0 {
        ctx.setShadow(offset: CGSize(width: 0, height: 16), blur: 36, color: rgba(0x000000, shadowAlpha))
    }
    let path = rrPath(rect, radius: radius)
    ctx.addPath(path)
    ctx.setFillColor(fill)
    ctx.fillPath()
    ctx.restoreGState()

    // Subtle top specular sheen inside the card
    if specularTop {
        ctx.saveGState()
        let path = rrPath(rect, radius: radius)
        ctx.addPath(path)
        ctx.clip()
        let cs = CGColorSpaceCreateDeviceRGB()
        let sheen = [rgba(0xFFFFFF, 0.075), rgba(0xFFFFFF, 0.015), rgba(0xFFFFFF, 0.0)] as CFArray
        if let grad = CGGradient(colorsSpace: cs, colors: sheen, locations: [0, 0.25, 0.55]) {
            ctx.drawLinearGradient(
                grad,
                start: CGPoint(x: rect.midX, y: rect.minY),
                end: CGPoint(x: rect.midX, y: rect.maxY),
                options: []
            )
        }
        ctx.restoreGState()
    }

    ctx.saveGState()
    ctx.addPath(rrPath(rect, radius: radius))
    ctx.setStrokeColor(stroke)
    ctx.setLineWidth(lineWidth)
    ctx.strokePath()
    ctx.restoreGState()
}

func drawGradientStrokeRoundedRect(
    _ ctx: CGContext,
    rect: CGRect,
    radius: CGFloat,
    lineWidth: CGFloat,
    colors: [CGColor],
    start: CGPoint? = nil,
    end: CGPoint? = nil
) {
    ctx.saveGState()
    let path = rrPath(rect, radius: radius)
    ctx.addPath(path)
    ctx.setLineWidth(lineWidth)
    ctx.replacePathWithStrokedPath()
    ctx.clip()
    let cs = CGColorSpaceCreateDeviceRGB()
    let locs = (0..<colors.count).map { CGFloat($0) / CGFloat(max(1, colors.count - 1)) }
    if let grad = CGGradient(colorsSpace: cs, colors: colors as CFArray, locations: locs) {
        ctx.drawLinearGradient(
            grad,
            start: start ?? CGPoint(x: rect.minX, y: rect.minY),
            end: end ?? CGPoint(x: rect.maxX, y: rect.maxY),
            options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
        )
    }
    ctx.restoreGState()
}

func makeConicAuroraImage(size: Int, phase: CGFloat) -> CGImage {
    let cs = CGColorSpaceCreateDeviceRGB()
    var pixels = [UInt8](repeating: 0, count: size * size * 4)
    let half = CGFloat(size) * 0.5
    for y in 0..<size {
        let dy = CGFloat(y) + 0.5 - half
        for x in 0..<size {
            let dx = CGFloat(x) + 0.5 - half
            var angle = atan2(dy, dx) / (2.0 * .pi)
            if angle < 0 { angle += 1.0 }
            let t = angle + phase
            let wrapped = t - floor(t)
            let (r, g, b) = auroraRGB(t: wrapped)
            let idx = (y * size + x) * 4
            pixels[idx + 0] = UInt8(max(0, min(255, Int(r * 255.0))))
            pixels[idx + 1] = UInt8(max(0, min(255, Int(g * 255.0))))
            pixels[idx + 2] = UInt8(max(0, min(255, Int(b * 255.0))))
            pixels[idx + 3] = 255
        }
    }
    let data = Data(pixels)
    let provider = CGDataProvider(data: data as CFData)!
    return CGImage(
        width: size,
        height: size,
        bitsPerComponent: 8,
        bitsPerPixel: 32,
        bytesPerRow: size * 4,
        space: cs,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
        provider: provider,
        decode: nil,
        shouldInterpolate: true,
        intent: .defaultIntent
    )!
}

func auroraRGB(t: CGFloat) -> (CGFloat, CGFloat, CGFloat) {
    let wrapped = t - floor(t)
    let colors: [(CGFloat, UInt32)] = [
        (0.00, Palette.cyan),
        (0.22, Palette.blue),
        (0.42, Palette.indigo),
        (0.62, Palette.purple),
        (0.80, Palette.pink),
        (1.00, Palette.cyan),
    ]
    for i in 0..<(colors.count - 1) {
        let (t0, c0) = colors[i]
        let (t1, c1) = colors[i + 1]
        if wrapped >= t0 && wrapped <= t1 {
            let f = (wrapped - t0) / max(0.0001, t1 - t0)
            let r0 = CGFloat((c0 >> 16) & 0xFF) / 255.0
            let g0 = CGFloat((c0 >> 8) & 0xFF) / 255.0
            let b0 = CGFloat(c0 & 0xFF) / 255.0
            let r1 = CGFloat((c1 >> 16) & 0xFF) / 255.0
            let g1 = CGFloat((c1 >> 8) & 0xFF) / 255.0
            let b1 = CGFloat(c1 & 0xFF) / 255.0
            return (r0 + (r1 - r0) * f, g0 + (g1 - g0) * f, b0 + (b1 - b0) * f)
        }
    }
    return (0.22, 0.74, 0.97)
}

func drawAuroraWindowBezel(
    _ ctx: CGContext,
    rect: CGRect,
    radius: CGFloat,
    phase: CGFloat,
    glowScale: CGFloat = 1.0,
    strokeWidth: CGFloat = 3.2
) {
    let conicImg = makeConicAuroraImage(size: 160, phase: phase)
    let side = max(rect.width, rect.height) + 48 * glowScale
    let drawRect = CGRect(x: rect.midX - side * 0.5, y: rect.midY - side * 0.5, width: side, height: side)
    let borderPath = rrPath(rect, radius: radius)

    // Layer 1: Smooth feathered volumetric atmospheric outer bloom
    let bloomPasses: [(CGFloat, CGFloat)] = [
        (24.0 * glowScale, 0.055),
        (16.0 * glowScale, 0.095),
        (10.0 * glowScale, 0.16),
        (6.0 * glowScale, 0.25),
    ]
    for (lw, alpha) in bloomPasses {
        ctx.saveGState()
        ctx.addPath(borderPath)
        ctx.setLineWidth(lw)
        ctx.setLineJoin(.round)
        ctx.replacePathWithStrokedPath()
        ctx.clip()
        ctx.setAlpha(alpha)
        ctx.draw(conicImg, in: drawRect)
        ctx.restoreGState()
    }

    // Layer 2: Silky-smooth continuous liquid conic aurora border
    ctx.saveGState()
    ctx.addPath(borderPath)
    ctx.setLineWidth(strokeWidth)
    ctx.setLineJoin(.round)
    ctx.replacePathWithStrokedPath()
    ctx.clip()
    ctx.setAlpha(0.96)
    ctx.draw(conicImg, in: drawRect)
    ctx.restoreGState()

    // Layer 3: Razor-sharp inner specular hairline
    ctx.saveGState()
    let inner = rect.insetBy(dx: strokeWidth * 0.55, dy: strokeWidth * 0.55)
    ctx.addPath(rrPath(inner, radius: max(4, radius - 1.5)))
    ctx.setStrokeColor(rgba(0xFFFFFF, 0.30))
    ctx.setLineWidth(0.9)
    ctx.strokePath()
    ctx.restoreGState()
}

func roundedRectPerimeterPoints(rect: CGRect, radius: CGFloat, segments: Int) -> [CGPoint] {
    let r = min(radius, min(rect.width, rect.height) * 0.5)
    let x0 = rect.minX, x1 = rect.maxX, y0 = rect.minY, y1 = rect.maxY
    let straightW = max(0, rect.width - 2 * r)
    let straightH = max(0, rect.height - 2 * r)
    let arcLen = .pi * 0.5 * r
    let total = 2 * straightW + 2 * straightH + 4 * arcLen

    func pointAt(_ d: CGFloat) -> CGPoint {
        var s = d.truncatingRemainder(dividingBy: total)
        if s < 0 { s += total }
        // Top edge
        if s <= straightW { return CGPoint(x: x0 + r + s, y: y0) }
        s -= straightW
        // Top-right corner
        if s <= arcLen {
            let a = -.pi * 0.5 + (s / max(0.001, arcLen)) * (.pi * 0.5)
            return CGPoint(x: x1 - r + cos(a) * r, y: y0 + r + sin(a) * r)
        }
        s -= arcLen
        // Right edge
        if s <= straightH { return CGPoint(x: x1, y: y0 + r + s) }
        s -= straightH
        // Bottom-right corner
        if s <= arcLen {
            let a = (s / max(0.001, arcLen)) * (.pi * 0.5)
            return CGPoint(x: x1 - r + cos(a) * r, y: y1 - r + sin(a) * r)
        }
        s -= arcLen
        // Bottom edge
        if s <= straightW { return CGPoint(x: x1 - r - s, y: y1) }
        s -= straightW
        // Bottom-left corner
        if s <= arcLen {
            let a = .pi * 0.5 + (s / max(0.001, arcLen)) * (.pi * 0.5)
            return CGPoint(x: x0 + r + cos(a) * r, y: y1 - r + sin(a) * r)
        }
        s -= arcLen
        // Left edge
        if s <= straightH { return CGPoint(x: x0, y: y1 - r - s) }
        s -= straightH
        // Top-left corner
        let a = .pi + (s / max(0.001, arcLen)) * (.pi * 0.5)
        return CGPoint(x: x0 + r + cos(a) * r, y: y0 + r + sin(a) * r)
    }

    return (0..<segments).map { i in pointAt(total * CGFloat(i) / CGFloat(segments)) }
}

// MARK: - Text Helpers (NSAttributedString with flipped context support)

func makeFont(size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false) -> NSFont {
    if mono {
        return NSFont.monospacedSystemFont(ofSize: size, weight: weight)
    }
    return NSFont.systemFont(ofSize: size, weight: weight)
}

func drawText(
    _ ctx: CGContext,
    _ text: String,
    at point: CGPoint,
    size: CGFloat,
    weight: NSFont.Weight = .regular,
    colorHex: UInt32 = Palette.textPrimary,
    alpha: CGFloat = 1.0,
    mono: Bool = false,
    align: NSTextAlignment = .left,
    tracking: CGFloat = 0
) {
    let font = makeFont(size: size, weight: weight, mono: mono)
    var attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: nsColor(colorHex, alpha),
    ]
    if tracking != 0 {
        attrs[.kern] = tracking
    }
    let attr = NSAttributedString(string: text, attributes: attrs)
    let sz = attr.size()
    let drawX: CGFloat
    switch align {
    case .center: drawX = point.x - sz.width * 0.5
    case .right: drawX = point.x - sz.width
    default: drawX = point.x
    }
    let drawRect = CGRect(x: drawX, y: point.y, width: ceil(sz.width) + 2, height: ceil(sz.height) + 2)

    ctx.saveGState()
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    attr.draw(in: drawRect)
    NSGraphicsContext.restoreGraphicsState()
    ctx.restoreGState()
}

func drawWrappedText(
    _ ctx: CGContext,
    _ text: String,
    in rect: CGRect,
    size: CGFloat,
    weight: NSFont.Weight = .regular,
    colorHex: UInt32 = Palette.textSecondary,
    alpha: CGFloat = 1.0,
    lineSpacing: CGFloat = 4,
    align: NSTextAlignment = .left
) {
    let style = NSMutableParagraphStyle()
    style.lineSpacing = lineSpacing
    style.alignment = align
    style.lineBreakMode = .byWordWrapping
    let attrs: [NSAttributedString.Key: Any] = [
        .font: makeFont(size: size, weight: weight),
        .foregroundColor: nsColor(colorHex, alpha),
        .paragraphStyle: style,
    ]
    let attr = NSAttributedString(string: text, attributes: attrs)
    ctx.saveGState()
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    attr.draw(with: rect, options: [.usesLineFragmentOrigin, .usesFontLeading])
    NSGraphicsContext.restoreGraphicsState()
    ctx.restoreGState()
}

func textWidth(_ text: String, size: CGFloat, weight: NSFont.Weight = .regular, mono: Bool = false, tracking: CGFloat = 0) -> CGFloat {
    var attrs: [NSAttributedString.Key: Any] = [.font: makeFont(size: size, weight: weight, mono: mono)]
    if tracking != 0 { attrs[.kern] = tracking }
    return ceil(NSAttributedString(string: text, attributes: attrs).size().width)
}

func drawGradientText(
    _ ctx: CGContext,
    _ text: String,
    at point: CGPoint,
    size: CGFloat,
    weight: NSFont.Weight = .bold,
    colors: [CGColor],
    tracking: CGFloat = -0.5
) {
    let font = makeFont(size: size, weight: weight)
    let attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .kern: tracking,
        .foregroundColor: NSColor.white,
    ]
    let attr = NSAttributedString(string: text, attributes: attrs)
    let sz = attr.size()
    let rect = CGRect(x: point.x, y: point.y, width: ceil(sz.width) + 4, height: ceil(sz.height) + 4)

    // Render text mask into temp bitmap
    let tw = max(1, Int(ceil(rect.width)))
    let th = max(1, Int(ceil(rect.height)))
    let cs = CGColorSpaceCreateDeviceRGB()
    guard let maskCtx = CGContext(
        data: nil, width: tw, height: th, bitsPerComponent: 8, bytesPerRow: tw * 4,
        space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { return }
    maskCtx.translateBy(x: 0, y: CGFloat(th))
    maskCtx.scaleBy(x: 1, y: -1)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: maskCtx, flipped: true)
    attr.draw(at: .zero)
    NSGraphicsContext.restoreGraphicsState()
    guard let maskImg = maskCtx.makeImage() else { return }

    ctx.saveGState()
    // Clip to text alpha mask (unflip temporarily for CGContext.clip(to:mask:))
    ctx.translateBy(x: rect.minX, y: rect.minY + CGFloat(th))
    ctx.scaleBy(x: 1, y: -1)
    ctx.clip(to: CGRect(x: 0, y: 0, width: tw, height: th), mask: maskImg)
    let locs = (0..<colors.count).map { CGFloat($0) / CGFloat(max(1, colors.count - 1)) }
    if let grad = CGGradient(colorsSpace: cs, colors: colors as CFArray, locations: locs) {
        ctx.drawLinearGradient(
            grad,
            start: CGPoint(x: 0, y: CGFloat(th) * 0.5),
            end: CGPoint(x: CGFloat(tw), y: CGFloat(th) * 0.5),
            options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
        )
    }
    ctx.restoreGState()
}

func drawNSImage(_ ctx: CGContext, _ image: NSImage?, in rect: CGRect, alpha: CGFloat = 1.0) {
    guard let img = image else { return }
    ctx.saveGState()
    ctx.setAlpha(alpha)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    img.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1.0, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high])
    NSGraphicsContext.restoreGraphicsState()
    ctx.restoreGState()
}

func drawPill(
    _ ctx: CGContext,
    x: CGFloat,
    y: CGFloat,
    height: CGFloat,
    text: String,
    textSize: CGFloat = 12,
    weight: NSFont.Weight = .semibold,
    textColor: UInt32 = Palette.textPrimary,
    fillColor: CGColor = rgba(0x1E293B, 0.72),
    strokeColor: CGColor = rgba(0x94A3B8, 0.22),
    dotColor: UInt32? = nil,
    padX: CGFloat = 13,
    mono: Bool = false
) -> CGFloat {
    let tw = textWidth(text, size: textSize, weight: weight, mono: mono)
    let dotExtra: CGFloat = dotColor != nil ? 14 : 0
    let w = tw + padX * 2 + dotExtra
    let rect = CGRect(x: x, y: y, width: w, height: height)
    ctx.saveGState()
    ctx.addPath(rrPath(rect, radius: height * 0.5))
    ctx.setFillColor(fillColor)
    ctx.fillPath()
    ctx.addPath(rrPath(rect, radius: height * 0.5))
    ctx.setStrokeColor(strokeColor)
    ctx.setLineWidth(1.0)
    ctx.strokePath()
    ctx.restoreGState()

    var tx = x + padX
    if let dc = dotColor {
        fillRadialGlow(ctx, center: CGPoint(x: tx + 3.5, y: rect.midY), radius: 9, colorHex: dc, alpha: 0.45)
        ctx.setFillColor(rgba(dc, 1.0))
        ctx.fillEllipse(in: CGRect(x: tx, y: rect.midY - 3.5, width: 7, height: 7))
        tx += 14
    }
    let fontH = makeFont(size: textSize, weight: weight, mono: mono).capHeight
    let ty = rect.midY - fontH * 0.72
    drawText(ctx, text, at: CGPoint(x: tx, y: ty), size: textSize, weight: weight, colorHex: textColor, mono: mono)
    return w
}

func drawTrafficLights(_ ctx: CGContext, x: CGFloat, y: CGFloat, size: CGFloat = 10, gap: CGFloat = 18) {
    let cols: [UInt32] = [0xFF5F57, 0xFEBC2E, 0x28C840]
    for (i, c) in cols.enumerated() {
        ctx.setFillColor(rgba(c, 0.92))
        ctx.fillEllipse(in: CGRect(x: x + CGFloat(i) * gap, y: y, width: size, height: size))
    }
}

func quadBezier(_ p0: CGPoint, _ p1: CGPoint, _ p2: CGPoint, _ t: CGFloat) -> CGPoint {
    let u = 1 - t
    return CGPoint(
        x: u * u * p0.x + 2 * u * t * p1.x + t * t * p2.x,
        y: u * u * p0.y + 2 * u * t * p1.y + t * t * p2.y
    )
}

func drawCometTrail(
    _ ctx: CGContext,
    p0: CGPoint,
    p1: CGPoint,
    p2: CGPoint,
    tEnd: CGFloat,
    span: CGFloat = 0.62,
    maxWidth: CGFloat = 5.5,
    phase: CGFloat = 0
) {
    let steps = 42
    let tStart = max(0, tEnd - span)
    ctx.saveGState()
    ctx.setLineCap(.round)
    for i in 0..<steps {
        let f0 = CGFloat(i) / CGFloat(steps)
        let f1 = CGFloat(i + 1) / CGFloat(steps)
        let ta = tStart + (tEnd - tStart) * f0
        let tb = tStart + (tEnd - tStart) * f1
        let a = quadBezier(p0, p1, p2, ta)
        let b = quadBezier(p0, p1, p2, tb)
        let intensity = pow(f1, 1.6)

        // Outer soft aurora glow
        ctx.setLineWidth(maxWidth * 2.6 * intensity + 1.0)
        ctx.setStrokeColor(auroraColor(t: f1 * 0.65 + phase, alpha: 0.14 * intensity))
        ctx.move(to: a)
        ctx.addLine(to: b)
        ctx.strokePath()

        // Crisp luminous core
        ctx.setLineWidth(maxWidth * intensity + 0.6)
        ctx.setStrokeColor(auroraColor(t: f1 * 0.65 + phase, alpha: 0.85 * intensity))
        ctx.move(to: a)
        ctx.addLine(to: b)
        ctx.strokePath()
    }
    ctx.restoreGState()
}

func drawClickRipple(_ ctx: CGContext, center: CGPoint, progress: CGFloat, maxRadius: CGFloat = 54) {
    let p = max(0, min(1, progress))
    guard p > 0 && p < 1 else { return }
    // Dual-wave refractive ripple
    for (delay, colorHex) in [(CGFloat(0.0), Palette.cyan), (CGFloat(0.24), Palette.purple)] {
        let q = max(0, min(1, (p - delay) / (1 - delay)))
        guard q > 0 else { continue }
        let eased = 1 - pow(1 - q, 3)
        let r = 8 + eased * maxRadius
        let alpha = (1 - q) * 0.85
        ctx.saveGState()
        ctx.setStrokeColor(rgba(colorHex, alpha))
        ctx.setLineWidth(max(1.0, 2.8 * (1 - q * 0.6)))
        ctx.strokeEllipse(in: CGRect(x: center.x - r, y: center.y - r, width: r * 2, height: r * 2))
        ctx.setFillColor(rgba(colorHex, alpha * 0.09))
        ctx.fillEllipse(in: CGRect(x: center.x - r, y: center.y - r, width: r * 2, height: r * 2))
        ctx.restoreGState()
    }
}

func drawLiquidGlassCursor(_ ctx: CGContext, tip: CGPoint, scale: CGFloat = 1.0, angleDeg: CGFloat = 0) {
    ctx.saveGState()
    ctx.translateBy(x: tip.x, y: tip.y)
    ctx.rotate(by: angleDeg * .pi / 180)
    ctx.scaleBy(x: scale, y: scale)

    let path = CGMutablePath()
    path.move(to: CGPoint(x: 0, y: 0))
    path.addLine(to: CGPoint(x: 0, y: 31))
    path.addLine(to: CGPoint(x: 8.5, y: 23.5))
    path.addLine(to: CGPoint(x: 15.2, y: 34.5))
    path.addLine(to: CGPoint(x: 20.6, y: 31.8))
    path.addLine(to: CGPoint(x: 13.8, y: 20.8))
    path.addLine(to: CGPoint(x: 24.5, y: 19.6))
    path.closeSubpath()

    // Indigo-tinted ambient shadow
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 2, height: 6), blur: 14, color: rgba(0x312E81, 0.72))
    ctx.addPath(path)
    ctx.setFillColor(rgba(0x0F172A, 0.88))
    ctx.fillPath()
    ctx.restoreGState()

    // Translucent liquid glass body gradient
    ctx.saveGState()
    ctx.addPath(path)
    ctx.clip()
    let cs = CGColorSpaceCreateDeviceRGB()
    let bodyColors = [rgba(0xFFFFFF, 0.96), rgba(0xE0F2FE, 0.82), rgba(0x818CF8, 0.65)] as CFArray
    if let grad = CGGradient(colorsSpace: cs, colors: bodyColors, locations: [0, 0.55, 1]) {
        ctx.drawLinearGradient(grad, start: .zero, end: CGPoint(x: 22, y: 34), options: [])
    }
    ctx.restoreGState()

    // Iridescent specular rim
    ctx.saveGState()
    ctx.addPath(path)
    ctx.setLineWidth(1.6)
    ctx.setStrokeColor(rgba(0x38BDF8, 0.95))
    ctx.strokePath()
    ctx.restoreGState()

    // Apex hotspot beacon dot at (0, 0)
    fillRadialGlow(ctx, center: .zero, radius: 13, colorHex: Palette.cyan, alpha: 0.75)
    ctx.setFillColor(rgba(0xFFFFFF, 1.0))
    ctx.fillEllipse(in: CGRect(x: -2.4, y: -2.4, width: 4.8, height: 4.8))
    ctx.restoreGState()
}

func drawFloatingVoiceIsland(
    _ ctx: CGContext,
    rect: CGRect,
    subtitle: String,
    caption: String,
    phase: CGFloat,
    pulseScale: CGFloat = 1.0,
    compact: Bool = false
) {
    let r = rect.height * 0.5
    // Outer aurora glow beneath island
    fillRadialGlow(ctx, center: CGPoint(x: rect.minX + r + 8, y: rect.midY), radius: rect.height * 1.15, colorHex: Palette.purple, alpha: 0.25 * pulseScale)
    fillRadialGlow(ctx, center: CGPoint(x: rect.midX, y: rect.midY), radius: rect.width * 0.42, colorHex: Palette.cyan, alpha: 0.10)

    drawGlassCard(
        ctx,
        rect: rect,
        radius: r,
        fill: rgba(0x0B1020, 0.92),
        stroke: rgba(0xFFFFFF, 0.16),
        lineWidth: 1.2,
        specularTop: true,
        shadowAlpha: 0.58
    )
    drawGradientStrokeRoundedRect(
        ctx,
        rect: rect.insetBy(dx: 0.5, dy: 0.5),
        radius: r - 0.5,
        lineWidth: 1.35,
        colors: [auroraColor(t: phase, alpha: 0.78), auroraColor(t: phase + 0.35, alpha: 0.58), auroraColor(t: phase + 0.7, alpha: 0.78)],
        start: CGPoint(x: rect.minX, y: rect.midY),
        end: CGPoint(x: rect.maxX, y: rect.midY)
    )

    // Orb
    let orbSize = rect.height * 0.74
    let orbCenter = CGPoint(x: rect.minX + rect.height * 0.52, y: rect.midY)
    fillRadialGlow(ctx, center: orbCenter, radius: orbSize * 0.95 * pulseScale, colorHex: Palette.cyan, alpha: 0.35)
    let orbRect = CGRect(
        x: orbCenter.x - orbSize * 0.5 * (0.97 + 0.04 * pulseScale),
        y: orbCenter.y - orbSize * 0.5 * (0.97 + 0.04 * pulseScale),
        width: orbSize * (0.97 + 0.04 * pulseScale),
        height: orbSize * (0.97 + 0.04 * pulseScale)
    )
    drawNSImage(ctx, voiceOrb, in: orbRect)

    // Text
    let textX = rect.minX + rect.height + 4
    let subSize: CGFloat = compact ? 11.5 : 13.5
    let capSize: CGFloat = compact ? 9.5 : 10.5
    drawText(ctx, subtitle, at: CGPoint(x: textX, y: rect.midY - (compact ? 13 : 16)), size: subSize, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, caption, at: CGPoint(x: textX, y: rect.midY + (compact ? 2.5 : 4)), size: capSize, weight: .medium, colorHex: Palette.cyan, alpha: 0.92)

    // Waveform equalizer mini-bars right of text
    if !compact {
        let barCount = 5
        let bx0 = rect.maxX - 134
        for i in 0..<barCount {
            let amp = 0.35 + 0.65 * abs(sin((phase * .pi * 2) + CGFloat(i) * 0.95))
            let bh = 6 + amp * 16
            let barRect = CGRect(x: bx0 + CGFloat(i) * 6, y: rect.midY - bh * 0.5, width: 3.2, height: bh)
            ctx.setFillColor(auroraColor(t: phase + CGFloat(i) * 0.08, alpha: 0.9))
            ctx.addPath(rrPath(barRect, radius: 1.6))
            ctx.fillPath()
        }
        // 3 Circular control buttons (Mic, Keyboard, Close)
        let btnSize: CGFloat = 28
        let icons: [(UInt32, Bool)] = [(Palette.cyan, true), (Palette.textSecondary, false), (Palette.rose, false)]
        for (idx, item) in icons.enumerated() {
            let bx = rect.maxX - 96 + CGFloat(idx) * 32
            let br = CGRect(x: bx, y: rect.midY - btnSize * 0.5, width: btnSize, height: btnSize)
            ctx.setFillColor(item.1 ? rgba(Palette.cyan, 0.20) : rgba(0xFFFFFF, 0.07))
            ctx.fillEllipse(in: br)
            ctx.setStrokeColor(item.1 ? rgba(Palette.cyan, 0.55) : rgba(0xFFFFFF, 0.14))
            ctx.setLineWidth(1.0)
            ctx.strokeEllipse(in: br)

            // Crisp geometric glyph
            ctx.setStrokeColor(rgba(item.0, 0.95))
            ctx.setFillColor(rgba(item.0, 0.95))
            ctx.setLineWidth(1.5)
            if idx == 0 {
                // Mic capsule
                ctx.addPath(rrPath(CGRect(x: br.midX - 3.2, y: br.midY - 6.5, width: 6.4, height: 9.5), radius: 3.2))
                ctx.fillPath()
                ctx.addArc(center: CGPoint(x: br.midX, y: br.midY - 1), radius: 5.5, startAngle: 0.15, endAngle: .pi - 0.15, clockwise: false)
                ctx.strokePath()
                ctx.move(to: CGPoint(x: br.midX, y: br.midY + 4.5))
                ctx.addLine(to: CGPoint(x: br.midX, y: br.midY + 7.2))
                ctx.strokePath()
            } else if idx == 1 {
                // Keyboard icon
                ctx.addPath(rrPath(CGRect(x: br.midX - 6.5, y: br.midY - 4.2, width: 13, height: 8.4), radius: 2))
                ctx.strokePath()
                for kx in [-3.5, 0.0, 3.5] as [CGFloat] {
                    ctx.fill(CGRect(x: br.midX + kx - 0.7, y: br.midY - 1.5, width: 1.4, height: 1.4))
                }
                ctx.fill(CGRect(x: br.midX - 3.2, y: br.midY + 1.1, width: 6.4, height: 1.2))
            } else {
                // Close X
                ctx.move(to: CGPoint(x: br.midX - 4.2, y: br.midY - 4.2))
                ctx.addLine(to: CGPoint(x: br.midX + 4.2, y: br.midY + 4.2))
                ctx.move(to: CGPoint(x: br.midX + 4.2, y: br.midY - 4.2))
                ctx.addLine(to: CGPoint(x: br.midX - 4.2, y: br.midY + 4.2))
                ctx.strokePath()
            }
        }
    }
}

func drawArrow(_ ctx: CGContext, from: CGPoint, to: CGPoint, colorHex: UInt32, alpha: CGFloat = 0.85, lineWidth: CGFloat = 2.0, dashed: Bool = false) {
    ctx.saveGState()
    ctx.setStrokeColor(rgba(colorHex, alpha))
    ctx.setLineWidth(lineWidth)
    ctx.setLineCap(.round)
    if dashed { ctx.setLineDash(phase: 0, lengths: [6, 5]) }
    ctx.move(to: from)
    ctx.addLine(to: to)
    ctx.strokePath()
    ctx.setLineDash(phase: 0, lengths: [])

    let ang = atan2(to.y - from.y, to.x - from.x)
    let len: CGFloat = 9
    let p1 = CGPoint(x: to.x - cos(ang - 0.48) * len, y: to.y - sin(ang - 0.48) * len)
    let p2 = CGPoint(x: to.x - cos(ang + 0.48) * len, y: to.y - sin(ang + 0.48) * len)
    ctx.move(to: p1)
    ctx.addLine(to: to)
    ctx.addLine(to: p2)
    ctx.strokePath()
    ctx.restoreGState()
}

// MARK: - 1. Hero Banner (Static 1600x520 & Animated 1280x416)

func renderHeroBanner(w: Int, h: Int, phase: CGFloat, animated: Bool) -> Canvas {
    let c = Canvas(width: w, height: h)
    let ctx = c.ctx
    let wf = CGFloat(w), hf = CGFloat(h)
    let s = wf / 1600.0

    drawBackdrop(ctx, w: wf, h: hf, phase: animated ? 0 : phase)

    // Left hero block
    let padL = 78 * s
    let orbSize = 72 * s
    let orbCenter = CGPoint(x: padL + orbSize * 0.5, y: 118 * s)
    let breathe = 1.0 + 0.08 * sin(phase * .pi * 2)
    fillRadialGlow(ctx, center: orbCenter, radius: 66 * s * breathe, colorHex: Palette.purple, alpha: 0.34)
    fillRadialGlow(ctx, center: orbCenter, radius: 46 * s * breathe, colorHex: Palette.cyan, alpha: 0.25)
    drawNSImage(ctx, heroEmblem, in: CGRect(x: padL, y: 118 * s - orbSize * 0.5, width: orbSize, height: orbSize))

    // Title + v0.9 Beta pill
    let titleX = padL + orbSize + 20 * s
    drawText(ctx, "Orca SkyGlide", at: CGPoint(x: titleX, y: 82 * s), size: 60 * s, weight: .bold, colorHex: Palette.textPrimary, tracking: -1.4 * s)
    let titleW = textWidth("Orca SkyGlide", size: 60 * s, weight: .bold, tracking: -1.4 * s)
    _ = drawPill(
        ctx,
        x: titleX + titleW + 18 * s,
        y: 102 * s,
        height: 30 * s,
        text: "v0.9 Beta",
        textSize: 13.5 * s,
        weight: .semibold,
        textColor: Palette.cyan,
        fillColor: rgba(Palette.cyan, 0.14),
        strokeColor: rgba(Palette.cyan, 0.52),
        dotColor: Palette.cyan,
        padX: 13 * s
    )

    // Eyebrow & tagline
    drawGradientText(
        ctx,
        "Native macOS Computer-Use  ·  Full-Duplex Live Voice",
        at: CGPoint(x: padL, y: 184 * s),
        size: 23 * s,
        weight: .semibold,
        colors: [rgba(Palette.cyan), rgba(Palette.indigo), rgba(Palette.pink)],
        tracking: -0.2 * s
    )
    drawText(
        ctx,
        "Dual-Track Background Multi-Lane CUA  ·  Skydive Aurora Liquid Glass  ·  Clean-Room Rust + Swift 6",
        at: CGPoint(x: padL, y: 224 * s),
        size: 16.5 * s,
        weight: .regular,
        colorHex: Palette.textSecondary
    )

    // 4 Sleek Metric Chips (2x2 grid or single row)
    let chips: [(String, UInt32)] = [
        ("<55ms AX + OCR", Palette.cyan),
        ("Dual-Track No-Focus-Steal", Palette.emerald),
        ("4-Dialect Live Voice", Palette.indigo),
        ("0.0% Idle CPU", Palette.pink),
    ]
    var cx = padL
    var cy = 282 * s
    for (idx, chip) in chips.enumerated() {
        let pw = drawPill(
            ctx,
            x: cx,
            y: cy,
            height: 34 * s,
            text: chip.0,
            textSize: 13.5 * s,
            weight: .medium,
            textColor: Palette.textPrimary,
            fillColor: rgba(0x11192E, 0.80),
            strokeColor: rgba(chip.1, 0.36),
            dotColor: chip.1,
            padX: 14 * s
        )
        cx += pw + 12 * s
        if idx == 1 {
            cx = padL
            cy += 46 * s
        }
    }

    // Bottom quiet repo/license footer
    drawText(
        ctx,
        "github.com/Fishkiller111/orca-skyglide   ·   Apple Silicon (macOS 15+)   ·   MIT License",
        at: CGPoint(x: padL, y: 416 * s),
        size: 14 * s,
        weight: .medium,
        colorHex: Palette.textMuted
    )

    // Right showcase vignette: macOS window hugged by flowing conic aurora bezel
    let winRect = CGRect(x: 928 * s, y: 66 * s, width: 598 * s, height: 374 * s)
    drawGlassCard(ctx, rect: winRect, radius: 22 * s, fill: rgba(0x090F20, 0.94), stroke: rgba(0xFFFFFF, 0.08), lineWidth: 1, specularTop: true, shadowAlpha: 0.55)
    drawAuroraWindowBezel(ctx, rect: winRect, radius: 22 * s, phase: phase, glowScale: 1.0 * s, strokeWidth: 3.4 * s)

    // Window chrome
    drawTrafficLights(ctx, x: winRect.minX + 20 * s, y: winRect.minY + 18 * s, size: 10.5 * s, gap: 18 * s)
    drawText(ctx, "Skydive Mode · Active Target", at: CGPoint(x: winRect.midX, y: winRect.minY + 14 * s), size: 12.5 * s, weight: .medium, colorHex: Palette.textMuted, align: .center)
    ctx.setFillColor(rgba(0x94A3B8, 0.14))
    ctx.fill(CGRect(x: winRect.minX + 16 * s, y: winRect.minY + 42 * s, width: winRect.width - 32 * s, height: 1))

    // Top-edge micro-pill
    let hudW = 196 * s
    _ = drawPill(
        ctx,
        x: winRect.midX - hudW * 0.5,
        y: winRect.minY - 14 * s,
        height: 26 * s,
        text: "SkyGlide · Acting · Esc×2",
        textSize: 11 * s,
        weight: .semibold,
        textColor: Palette.textPrimary,
        fillColor: rgba(0x0A1022, 0.96),
        strokeColor: rgba(Palette.cyan, 0.45),
        dotColor: Palette.cyan,
        padX: 12 * s
    )

    // Inside mock window: sidebar + content cards + glowing CTA button
    let sideW = 132 * s
    drawGlassCard(ctx, rect: CGRect(x: winRect.minX + 18 * s, y: winRect.minY + 58 * s, width: sideW, height: 222 * s), radius: 12 * s, fill: rgba(0x0E162B, 0.72), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    for (i, label) in ["Overview", "Workflows", "Live Voice", "Telemetry"].enumerated() {
        let ry = winRect.minY + 74 * s + CGFloat(i) * 34 * s
        if i == 1 {
            ctx.addPath(rrPath(CGRect(x: winRect.minX + 26 * s, y: ry - 4 * s, width: sideW - 16 * s, height: 26 * s), radius: 7 * s))
            ctx.setFillColor(rgba(Palette.cyan, 0.14))
            ctx.fillPath()
        }
        drawText(ctx, label, at: CGPoint(x: winRect.minX + 36 * s, y: ry + 2 * s), size: 12 * s, weight: i == 1 ? .semibold : .regular, colorHex: i == 1 ? Palette.cyan : Palette.textMuted)
    }

    // Mock content pane
    let paneX = winRect.minX + 166 * s
    let paneW = winRect.maxX - 18 * s - paneX
    drawGlassCard(ctx, rect: CGRect(x: paneX, y: winRect.minY + 58 * s, width: paneW, height: 112 * s), radius: 12 * s, fill: rgba(0x0E162B, 0.78), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Background Lanes", at: CGPoint(x: paneX + 16 * s, y: winRect.minY + 72 * s), size: 12 * s, weight: .semibold, colorHex: Palette.textSecondary)
    for (i, lane) in [("Lane A · Docs", Palette.emerald, 0.84), ("Lane B · Browser", Palette.cyan, 0.68), ("Lane C · Checks", Palette.indigo, 0.92)].enumerated() {
        let ly = winRect.minY + 98 * s + CGFloat(i) * 21 * s
        drawText(ctx, lane.0, at: CGPoint(x: paneX + 16 * s, y: ly), size: 11 * s, weight: .medium, colorHex: Palette.textMuted)
        let bx = paneX + 132 * s
        let bw = paneW - 150 * s
        ctx.addPath(rrPath(CGRect(x: bx, y: ly + 4 * s, width: bw, height: 7 * s), radius: 3.5 * s))
        ctx.setFillColor(rgba(0x1E293B, 0.9))
        ctx.fillPath()
        ctx.addPath(rrPath(CGRect(x: bx, y: ly + 4 * s, width: bw * CGFloat(lane.2), height: 7 * s), radius: 3.5 * s))
        ctx.setFillColor(rgba(lane.1, 0.88))
        ctx.fillPath()
    }

    // Target CTA button inside window (left-aligned text leaves clean right landing zone for cursor + ripple)
    let btnRect = CGRect(x: paneX, y: winRect.minY + 188 * s, width: 196 * s, height: 44 * s)
    fillRadialGlow(ctx, center: CGPoint(x: btnRect.midX, y: btnRect.midY), radius: 64 * s, colorHex: Palette.cyan, alpha: 0.24)
    drawGlassCard(ctx, rect: btnRect, radius: 11 * s, fill: rgba(Palette.cyan, 0.18), stroke: rgba(Palette.cyan, 0.72), lineWidth: 1.5, specularTop: true, shadowAlpha: 0)
    drawText(ctx, "Confirm Deploy", at: CGPoint(x: btnRect.minX + 22 * s, y: btnRect.minY + 14 * s), size: 13.5 * s, weight: .semibold, colorHex: Palette.textPrimary, align: .left)

    // Secondary button
    let secRect = CGRect(x: btnRect.maxX + 12 * s, y: btnRect.minY, width: 100 * s, height: 44 * s)
    drawGlassCard(ctx, rect: secRect, radius: 11 * s, fill: rgba(0x1E293B, 0.6), stroke: Palette.border, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Preview", at: CGPoint(x: secRect.midX, y: secRect.minY + 14 * s), size: 13 * s, weight: .medium, colorHex: Palette.textSecondary, align: .center)

    // Animated Bézier cursor trajectory + ripple landing cleanly on right side of button
    let p0 = CGPoint(x: winRect.minX + 94 * s, y: winRect.minY + 258 * s)
    let p1 = CGPoint(x: winRect.minX + 255 * s, y: winRect.minY + 124 * s)
    let p2 = CGPoint(x: btnRect.maxX - 28 * s, y: btnRect.midY + 4 * s)

    let cursorT: CGFloat
    let rippleP: CGFloat
    if animated {
        // Smooth ease-in-out glide -> click ripple -> settle
        if phase < 0.62 {
            let u = phase / 0.62
            cursorT = u * u * (3 - 2 * u)
            rippleP = 0
        } else {
            cursorT = 1.0
            rippleP = (phase - 0.62) / 0.38
        }
    } else {
        cursorT = 0.99
        rippleP = 0.36
    }

    let cursorPos = quadBezier(p0, p1, p2, cursorT)
    drawCometTrail(ctx, p0: p0, p1: p1, p2: p2, tEnd: cursorT, span: 0.72, maxWidth: 5.0 * s, phase: phase)
    if rippleP > 0 {
        drawClickRipple(ctx, center: p2, progress: rippleP, maxRadius: 46 * s)
    }
    let clickDip: CGFloat = (rippleP > 0 && rippleP < 0.28) ? 0.90 : 1.0
    drawLiquidGlassCursor(ctx, tip: cursorPos, scale: 0.92 * s * clickDip, angleDeg: -3)

    // Frosted Floating Voice Pill at bottom of window
    let islandRect = CGRect(x: winRect.minX + 148 * s, y: winRect.maxY - 82 * s, width: 416 * s, height: 60 * s)
    drawFloatingVoiceIsland(
        ctx,
        rect: islandRect,
        subtitle: "“Confirm deploy and speak when live.”",
        caption: "Live Voice · gpt-live-1.1 · Continuous 24 kHz",
        phase: phase,
        pulseScale: 0.96 + 0.14 * abs(sin(phase * .pi * 2)),
        compact: true
    )

    return c
}

// MARK: - 2. Showcase 1: Aurora Glow & Optical Pointer (1600x1000)

func renderShowcaseAuroraGlow() -> Canvas {
    let c = Canvas(width: 1600, height: 1000)
    let ctx = c.ctx
    drawBackdrop(ctx, w: 1600, h: 1000, phase: 0.12)

    // Top section header
    _ = drawPill(ctx, x: 76, y: 50, height: 28, text: "ACTIVE SKYDIVE MODE", textSize: 11.5, weight: .bold, textColor: Palette.cyan, fillColor: rgba(Palette.cyan, 0.13), strokeColor: rgba(Palette.cyan, 0.42), dotColor: Palette.cyan, padX: 12)
    drawText(ctx, "Aurora Window Glow & Optical Liquid Glass Pointer", at: CGPoint(x: 76, y: 88), size: 38, weight: .bold, colorHex: Palette.textPrimary, tracking: -0.8)
    drawText(ctx, "3-layer flowing conic bezel  ·  curved Bézier comet trail  ·  non-overlapping frosted action pill  ·  440×68pt Live Voice Floating Island", at: CGPoint(x: 76, y: 138), size: 17, weight: .regular, colorHex: Palette.textSecondary)

    // Subtle background inactive window (proves focus target clarity)
    let bgWin = CGRect(x: 84, y: 230, width: 420, height: 500)
    drawGlassCard(ctx, rect: bgWin, radius: 18, fill: rgba(0x0A1020, 0.46), stroke: rgba(0x94A3B8, 0.08), lineWidth: 1, specularTop: false, shadowAlpha: 0.25)
    drawTrafficLights(ctx, x: bgWin.minX + 18, y: bgWin.minY + 18, size: 9, gap: 15)
    drawText(ctx, "Reference Notes (Background)", at: CGPoint(x: bgWin.minX + 86, y: bgWin.minY + 14), size: 12, weight: .medium, colorHex: Palette.textDim)
    for i in 0..<9 {
        let lw = CGFloat(140 + ((i * 53) % 210))
        ctx.addPath(rrPath(CGRect(x: bgWin.minX + 24, y: bgWin.minY + 68 + CGFloat(i) * 34, width: lw, height: 10), radius: 5))
        ctx.setFillColor(rgba(0x334155, 0.30))
        ctx.fillPath()
    }

    // Active target window wrapped in flowing 3-layer conic aurora bezel
    let winRect = CGRect(x: 220, y: 208, width: 1180, height: 562)
    drawGlassCard(ctx, rect: winRect, radius: 26, fill: rgba(0x090F20, 0.94), stroke: rgba(0xFFFFFF, 0.09), lineWidth: 1, specularTop: true, shadowAlpha: 0.60)
    drawAuroraWindowBezel(ctx, rect: winRect, radius: 26, phase: 0.08, glowScale: 1.25, strokeWidth: 4.0)

    // Floating Status HUD Pill on top bezel
    let hudText = "SkyGlide  ·  Acting  ·  Esc×2"
    let hudW = textWidth(hudText, size: 13, weight: .semibold) + 46
    _ = drawPill(
        ctx,
        x: winRect.midX - hudW * 0.5,
        y: winRect.minY - 17,
        height: 34,
        text: hudText,
        textSize: 13,
        weight: .semibold,
        textColor: Palette.textPrimary,
        fillColor: rgba(0x090E1D, 0.97),
        strokeColor: rgba(Palette.cyan, 0.55),
        dotColor: Palette.cyan,
        padX: 16
    )

    // Window header
    drawTrafficLights(ctx, x: winRect.minX + 24, y: winRect.minY + 24, size: 12, gap: 21)
    drawText(ctx, "Acme Studio  —  Release Pipeline (v0.9.0-beta.1)", at: CGPoint(x: winRect.midX, y: winRect.minY + 19), size: 15, weight: .semibold, colorHex: Palette.textSecondary, align: .center)
    _ = drawPill(ctx, x: winRect.maxX - 168, y: winRect.minY + 16, height: 26, text: "Skydive Active", textSize: 11.5, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.14), strokeColor: rgba(Palette.emerald, 0.42), dotColor: Palette.emerald, padX: 11)
    ctx.setFillColor(rgba(0x94A3B8, 0.14))
    ctx.fill(CGRect(x: winRect.minX + 20, y: winRect.minY + 56, width: winRect.width - 40, height: 1))

    // Left sidebar
    let sideRect = CGRect(x: winRect.minX + 28, y: winRect.minY + 80, width: 228, height: 452)
    drawGlassCard(ctx, rect: sideRect, radius: 16, fill: rgba(0x0D1528, 0.80), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "WORKSPACES", at: CGPoint(x: sideRect.minX + 18, y: sideRect.minY + 18), size: 11, weight: .bold, colorHex: Palette.textDim, tracking: 0.9)
    let navItems = ["Overview", "Deployments", "Preview Builds", "Voice Rules", "Audit Log"]
    for (i, item) in navItems.enumerated() {
        let ny = sideRect.minY + 46 + CGFloat(i) * 42
        if i == 1 {
            ctx.addPath(rrPath(CGRect(x: sideRect.minX + 10, y: ny - 6, width: sideRect.width - 20, height: 34), radius: 9))
            ctx.setFillColor(rgba(Palette.cyan, 0.15))
            ctx.fillPath()
            ctx.addPath(rrPath(CGRect(x: sideRect.minX + 10, y: ny - 6, width: sideRect.width - 20, height: 34), radius: 9))
            ctx.setStrokeColor(rgba(Palette.cyan, 0.35))
            ctx.setLineWidth(1)
            ctx.strokePath()
        }
        drawText(ctx, item, at: CGPoint(x: sideRect.minX + 22, y: ny + 3), size: 14, weight: i == 1 ? .semibold : .medium, colorHex: i == 1 ? Palette.cyan : Palette.textSecondary)
    }

    // Main content cards
    let mainX = sideRect.maxX + 28
    let mainW = winRect.maxX - 28 - mainX
    let topCard = CGRect(x: mainX, y: winRect.minY + 80, width: mainW, height: 196)
    drawGlassCard(ctx, rect: topCard, radius: 16, fill: rgba(0x0D1528, 0.80), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Pre-Flight Verification Checks", at: CGPoint(x: topCard.minX + 24, y: topCard.minY + 20), size: 16, weight: .semibold, colorHex: Palette.textPrimary)
    _ = drawPill(ctx, x: topCard.maxX - 134, y: topCard.minY + 18, height: 24, text: "4 / 4 Passed", textSize: 11.5, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.14), strokeColor: rgba(Palette.emerald, 0.42), padX: 11)

    let checks = [
        ("Rust Daemon Tests (fmt · clippy · cargo test)", "0 warnings", Palette.emerald),
        ("Swift 6 Overlay Build & Codesign Verify", "Strict OK", Palette.emerald),
        ("Orca Plugin Schema & 5-Locale Parity", "100% pass", Palette.emerald),
        ("SHA-256 Release Archive Checksum", "Verified", Palette.cyan),
    ]
    for (i, ch) in checks.enumerated() {
        let cy = topCard.minY + 62 + CGFloat(i) * 31
        ctx.setFillColor(rgba(ch.2, 0.95))
        ctx.fillEllipse(in: CGRect(x: topCard.minX + 26, y: cy + 5, width: 8, height: 8))
        drawText(ctx, ch.0, at: CGPoint(x: topCard.minX + 46, y: cy), size: 13.5, weight: .medium, colorHex: Palette.textSecondary)
        drawText(ctx, ch.1, at: CGPoint(x: topCard.maxX - 24, y: cy), size: 13, weight: .semibold, colorHex: ch.2, mono: true, align: .right)
    }

    // Bottom action row card
    let actCard = CGRect(x: mainX, y: topCard.maxY + 22, width: mainW, height: 234)
    drawGlassCard(ctx, rect: actCard, radius: 16, fill: rgba(0x0D1528, 0.80), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Ready to Publish Staging Build", at: CGPoint(x: actCard.minX + 24, y: actCard.minY + 24), size: 17, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, "Channel: macos-arm64   ·   Target: staging.example.com   ·   Mode: Skydive Drive", at: CGPoint(x: actCard.minX + 24, y: actCard.minY + 52), size: 13.5, weight: .regular, colorHex: Palette.textMuted)

    // Risk Approval mini-hint bar
    let warnRect = CGRect(x: actCard.minX + 24, y: actCard.minY + 86, width: actCard.width - 48, height: 48)
    drawGlassCard(ctx, rect: warnRect, radius: 11, fill: rgba(Palette.amber, 0.09), stroke: rgba(Palette.amber, 0.42), lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Risk Guard Active  ·  Destructive actions require Allow Once (Return) or Deny (Esc)", at: CGPoint(x: warnRect.minX + 18, y: warnRect.minY + 15), size: 12.5, weight: .medium, colorHex: Palette.amber)

    // Primary target button with aurora focus ring (left-aligned label for unobstructed cursor click)
    let confirmBtn = CGRect(x: actCard.minX + 24, y: actCard.minY + 158, width: 274, height: 50)
    fillRadialGlow(ctx, center: CGPoint(x: confirmBtn.midX, y: confirmBtn.midY), radius: 96, colorHex: Palette.cyan, alpha: 0.28)
    drawGlassCard(ctx, rect: confirmBtn, radius: 13, fill: rgba(Palette.cyan, 0.22), stroke: rgba(Palette.cyan, 0.85), lineWidth: 2.0, specularTop: true, shadowAlpha: 0)
    drawText(ctx, "Confirm Deploy", at: CGPoint(x: confirmBtn.minX + 34, y: confirmBtn.minY + 15), size: 16, weight: .semibold, colorHex: Palette.textPrimary, align: .left)

    let cancelBtn = CGRect(x: confirmBtn.maxX + 16, y: confirmBtn.minY, width: 150, height: 50)
    drawGlassCard(ctx, rect: cancelBtn, radius: 13, fill: rgba(0x1E293B, 0.65), stroke: Palette.border, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Cancel", at: CGPoint(x: cancelBtn.midX, y: cancelBtn.minY + 15), size: 15, weight: .medium, colorHex: Palette.textSecondary, align: .center)

    // Optical pointer comet trail + dual-wave ripple + non-overlapping frosted pill
    let p0 = CGPoint(x: winRect.minX + 190, y: winRect.minY + 336)
    let p1 = CGPoint(x: winRect.minX + 490, y: winRect.minY + 230)
    let p2 = CGPoint(x: confirmBtn.maxX - 42, y: confirmBtn.midY + 6)
    drawCometTrail(ctx, p0: p0, p1: p1, p2: p2, tEnd: 1.0, span: 0.92, maxWidth: 6.5, phase: 0.1)
    drawClickRipple(ctx, center: p2, progress: 0.34, maxRadius: 68)
    drawLiquidGlassCursor(ctx, tip: p2, scale: 1.25, angleDeg: -2)

    // Non-overlapping frosted trailing capsule
    _ = drawPill(
        ctx,
        x: p2.x + 36,
        y: p2.y + 12,
        height: 36,
        text: "Click · Confirm",
        textSize: 13.5,
        weight: .semibold,
        textColor: Palette.textPrimary,
        fillColor: rgba(0x0B1328, 0.94),
        strokeColor: rgba(Palette.cyan, 0.60),
        dotColor: Palette.cyan,
        padX: 15
    )

    // Borderless 440x68 Live Voice Floating Island centered below window
    let island = CGRect(x: 800 - 300, y: 818, width: 600, height: 84)
    drawFloatingVoiceIsland(
        ctx,
        rect: island,
        subtitle: "“Confirm deploy and tell me when it’s live.”",
        caption: "Live Voice Floating Island  ·  440×68pt  ·  0.0% Idle CPU",
        phase: 0.18,
        pulseScale: 1.08,
        compact: false
    )

    // Corner callout labels (subtle, clean)
    drawText(ctx, "3-layer conic aurora bezel  ·  click-through  ·  non-activating", at: CGPoint(x: 800, y: 938), size: 13.5, weight: .medium, colorHex: Palette.textMuted, align: .center)

    return c
}

// MARK: - 3. Showcase 2: Dual-Track Multi-Lane Architecture (1600x1000)

func renderShowcaseDualTrack() -> Canvas {
    let c = Canvas(width: 1600, height: 1000)
    let ctx = c.ctx
    drawBackdrop(ctx, w: 1600, h: 1000, phase: 0.35)

    _ = drawPill(ctx, x: 76, y: 48, height: 28, text: "DUAL-TRACK ARCHITECTURE", textSize: 11.5, weight: .bold, textColor: Palette.indigo, fillColor: rgba(Palette.indigo, 0.14), strokeColor: rgba(Palette.indigo, 0.44), dotColor: Palette.indigo, padX: 12)
    drawText(ctx, "Foreground Voice-First  ×  Background Multi-Lane CUA", at: CGPoint(x: 76, y: 86), size: 38, weight: .bold, colorHex: Palette.textPrimary, tracking: -0.8)
    drawText(ctx, "Operate on live voice or delegate to parallel isolated agent lanes with zero screen stealing, zero cursor warps, and bidirectional speech feedback.", at: CGPoint(x: 76, y: 136), size: 16.5, weight: .regular, colorHex: Palette.textSecondary)

    // LEFT COLUMN: Active Foreground Track (drive)
    let leftBox = CGRect(x: 76, y: 204, width: 656, height: 590)
    drawGlassCard(ctx, rect: leftBox, radius: 22, fill: rgba(0x0B1225, 0.86), stroke: rgba(Palette.cyan, 0.36), lineWidth: 1.4, specularTop: true, shadowAlpha: 0.45)
    _ = drawPill(ctx, x: leftBox.minX + 26, y: leftBox.minY + 22, height: 28, text: "ACTIVE FOREGROUND TRACK  ·  mode: drive", textSize: 11.5, weight: .bold, textColor: Palette.cyan, fillColor: rgba(Palette.cyan, 0.14), strokeColor: rgba(Palette.cyan, 0.45), dotColor: Palette.cyan, padX: 12)
    drawText(ctx, "Voice-First Skydive Orchestrator", at: CGPoint(x: leftBox.minX + 26, y: leftBox.minY + 62), size: 22, weight: .bold, colorHex: Palette.textPrimary)

    // Inner nodes (left)
    let l1 = CGRect(x: leftBox.minX + 26, y: leftBox.minY + 114, width: 604, height: 108)
    drawGlassCard(ctx, rect: l1, radius: 15, fill: rgba(0x111A33, 0.86), stroke: Palette.borderBright, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawNSImage(ctx, voiceOrb, in: CGRect(x: l1.minX + 18, y: l1.midY - 30, width: 60, height: 60))
    drawText(ctx, "Live Voice Floating Island (440×68pt)", at: CGPoint(x: l1.minX + 96, y: l1.minY + 19), size: 16, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, "Continuous 24 kHz audio clock  ·  acoustic echo gate  ·  double-talk barge-in", at: CGPoint(x: l1.minX + 96, y: l1.minY + 45), size: 13, weight: .regular, colorHex: Palette.textSecondary)
    drawText(ctx, "GPT-Live /v1/live/sessions · Realtime · Gemini Live · Qwen-Omni", at: CGPoint(x: l1.minX + 96, y: l1.minY + 71), size: 11.2, weight: .medium, colorHex: Palette.cyan, mono: true)

    drawArrow(ctx, from: CGPoint(x: leftBox.midX, y: l1.maxY + 4), to: CGPoint(x: leftBox.midX, y: l1.maxY + 34), colorHex: Palette.cyan)

    let l2 = CGRect(x: leftBox.minX + 26, y: l1.maxY + 38, width: 604, height: 104)
    drawGlassCard(ctx, rect: l2, radius: 15, fill: rgba(0x111A33, 0.86), stroke: rgba(Palette.purple, 0.35), lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Skydive Window Glow + Optical Pointer", at: CGPoint(x: l2.minX + 22, y: l2.minY + 18), size: 16, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, "3-layer conic bezel, 120Hz spring Liquid Glass cursor, amber Risk Approval HUD", at: CGPoint(x: l2.minX + 22, y: l2.minY + 44), size: 13, weight: .regular, colorHex: Palette.textSecondary)
    _ = drawPill(ctx, x: l2.minX + 22, y: l2.minY + 70, height: 22, text: "Esc×2 Stop", textSize: 10.5, weight: .semibold, textColor: Palette.rose, fillColor: rgba(Palette.rose, 0.14), strokeColor: rgba(Palette.rose, 0.42), padX: 9)
    _ = drawPill(ctx, x: l2.minX + 122, y: l2.minY + 70, height: 22, text: "Yield on Mouse", textSize: 10.5, weight: .semibold, textColor: Palette.amber, fillColor: rgba(Palette.amber, 0.14), strokeColor: rgba(Palette.amber, 0.42), padX: 9)
    _ = drawPill(ctx, x: l2.minX + 242, y: l2.minY + 70, height: 22, text: "SoM + ImageIO JPEG", textSize: 10.5, weight: .semibold, textColor: Palette.indigo, fillColor: rgba(Palette.indigo, 0.14), strokeColor: rgba(Palette.indigo, 0.42), padX: 9)

    drawArrow(ctx, from: CGPoint(x: leftBox.midX, y: l2.maxY + 4), to: CGPoint(x: leftBox.midX, y: l2.maxY + 34), colorHex: Palette.purple)

    let l3 = CGRect(x: leftBox.minX + 26, y: l2.maxY + 38, width: 604, height: 106)
    drawGlassCard(ctx, rect: l3, radius: 15, fill: rgba(0x111A33, 0.86), stroke: rgba(Palette.pink, 0.35), lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Local Offline Voice Option (0 Cloud Keys)", at: CGPoint(x: l3.minX + 22, y: l3.minY + 18), size: 15.5, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, "Auto-discovers local Qwen3-ASR 0.6B  ·  Apple Metal Whisper (57 ms warm)", at: CGPoint(x: l3.minX + 22, y: l3.minY + 44), size: 13, weight: .regular, colorHex: Palette.textSecondary)
    drawText(ctx, "Apple on-device SpeechAnalyzer fallback  ·  strict mic-off idle privacy", at: CGPoint(x: l3.minX + 22, y: l3.minY + 69), size: 12.5, weight: .medium, colorHex: Palette.pink)

    // RIGHT COLUMN: Background Multi-Lane Track (background default)
    let rightBox = CGRect(x: 868, y: 204, width: 656, height: 590)
    drawGlassCard(ctx, rect: rightBox, radius: 22, fill: rgba(0x0B1225, 0.86), stroke: rgba(Palette.emerald, 0.38), lineWidth: 1.4, specularTop: true, shadowAlpha: 0.45)
    _ = drawPill(ctx, x: rightBox.minX + 26, y: rightBox.minY + 22, height: 28, text: "BACKGROUND MULTI-LANE  ·  default for /skyglide", textSize: 11.5, weight: .bold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.14), strokeColor: rgba(Palette.emerald, 0.45), dotColor: Palette.emerald, padX: 12)
    drawText(ctx, "Parallel Isolated Agent Lanes", at: CGPoint(x: rightBox.minX + 26, y: rightBox.minY + 62), size: 22, weight: .bold, colorHex: Palette.textPrimary)

    // 3 Parallel lane cards
    let lanes: [(String, String, String, UInt32)] = [
        ("Lane A", "Docs / Editor Window", "session: \"lane-docs\"  ·  AXPress + readback", Palette.emerald),
        ("Lane B", "Dedicated Browser Window", "session: \"lane-web\"   ·  --new-window · URL extract", Palette.cyan),
        ("Lane C", "Terminal / Test Window", "session: \"lane-test\"  ·  CGEventPostToPid", Palette.indigo),
    ]
    for (i, ln) in lanes.enumerated() {
        let ly = rightBox.minY + 114 + CGFloat(i) * 102
        let lr = CGRect(x: rightBox.minX + 26, y: ly, width: 604, height: 86)
        drawGlassCard(ctx, rect: lr, radius: 14, fill: rgba(0x111A33, 0.88), stroke: rgba(ln.3, 0.36), lineWidth: 1.1, specularTop: false, shadowAlpha: 0)
        _ = drawPill(ctx, x: lr.minX + 18, y: lr.minY + 18, height: 24, text: ln.0, textSize: 11.5, weight: .bold, textColor: ln.3, fillColor: rgba(ln.3, 0.15), strokeColor: rgba(ln.3, 0.48), dotColor: ln.3, padX: 10)
        drawText(ctx, ln.1, at: CGPoint(x: lr.minX + 116, y: lr.minY + 20), size: 15.5, weight: .semibold, colorHex: Palette.textPrimary)
        drawText(ctx, ln.2, at: CGPoint(x: lr.minX + 18, y: lr.minY + 52), size: 12, weight: .medium, colorHex: Palette.textMuted, mono: true)
        drawText(ctx, "0 focus steal", at: CGPoint(x: lr.maxX - 18, y: lr.minY + 22), size: 11.5, weight: .semibold, colorHex: Palette.emerald, align: .right)
    }

    // Strict No-Foreground Contract Box
    let contractRect = CGRect(x: rightBox.minX + 26, y: rightBox.minY + 428, width: 604, height: 136)
    drawGlassCard(ctx, rect: contractRect, radius: 15, fill: rgba(0x0E1A2E, 0.92), stroke: rgba(Palette.emerald, 0.42), lineWidth: 1.2, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Strict No-Foreground Contract", at: CGPoint(x: contractRect.minX + 22, y: contractRect.minY + 18), size: 15.5, weight: .bold, colorHex: Palette.emerald)
    drawText(ctx, "1. NSWorkspace(activates=NO) + 4-checkpoint FocusRestoreGuard", at: CGPoint(x: contractRect.minX + 22, y: contractRect.minY + 46), size: 13, weight: .medium, colorHex: Palette.textSecondary)
    drawText(ctx, "2. 64-frame per-(session, pid, windowId) FrameCache + LaneManager locks", at: CGPoint(x: contractRect.minX + 22, y: contractRect.minY + 70), size: 13, weight: .medium, colorHex: Palette.textSecondary)
    drawText(ctx, "3. Zero physical cursor warp  ·  zero glow/HUD spam  ·  1.89× 2-lane speedup", at: CGPoint(x: contractRect.minX + 22, y: contractRect.minY + 94), size: 13, weight: .medium, colorHex: Palette.textSecondary)

    // Center Bridge: skyglide_agent_handoff ->
    let bridgeY = leftBox.minY + 210
    drawArrow(ctx, from: CGPoint(x: leftBox.maxX + 6, y: bridgeY), to: CGPoint(x: rightBox.minX - 6, y: bridgeY), colorHex: Palette.indigo, lineWidth: 2.8)
    let bPillW: CGFloat = 114
    _ = drawPill(ctx, x: 800 - bPillW * 0.5, y: bridgeY - 40, height: 26, text: "agent_handoff", textSize: 10.5, weight: .bold, textColor: Palette.textPrimary, fillColor: rgba(Palette.indigo, 0.25), strokeColor: rgba(Palette.indigo, 0.65), padX: 10, mono: true)
    drawText(ctx, "Screenshot", at: CGPoint(x: 800, y: bridgeY + 10), size: 11, weight: .medium, colorHex: Palette.textMuted, align: .center)
    drawText(ctx, "+ Vision OCR", at: CGPoint(x: 800, y: bridgeY + 25), size: 11, weight: .medium, colorHex: Palette.textMuted, align: .center)

    // Bottom Return Loop: voice_say
    let returnBox = CGRect(x: 76, y: 836, width: 1448, height: 102)
    drawGlassCard(ctx, rect: returnBox, radius: 18, fill: rgba(0x0D1529, 0.90), stroke: rgba(Palette.purple, 0.42), lineWidth: 1.3, specularTop: true, shadowAlpha: 0.35)
    drawGradientStrokeRoundedRect(ctx, rect: returnBox.insetBy(dx: 0.5, dy: 0.5), radius: 17.5, lineWidth: 1.4, colors: [rgba(Palette.emerald, 0.55), rgba(Palette.indigo, 0.65), rgba(Palette.cyan, 0.65)], start: CGPoint(x: returnBox.maxX, y: returnBox.midY), end: CGPoint(x: returnBox.minX, y: returnBox.midY))

    _ = drawPill(ctx, x: returnBox.minX + 26, y: returnBox.midY - 16, height: 32, text: "voice_say  (POST /voice/say)", textSize: 12.5, weight: .bold, textColor: Palette.purple, fillColor: rgba(Palette.purple, 0.16), strokeColor: rgba(Palette.purple, 0.52), dotColor: Palette.purple, padX: 13, mono: true)
    drawText(ctx, "Bidirectional Speech Return Loop:  Background agents report conclusions back aloud via the live Realtime session", at: CGPoint(x: returnBox.minX + 322, y: returnBox.midY - 18), size: 15.5, weight: .semibold, colorHex: Palette.textPrimary)
    drawText(ctx, "Turn-collision queued across all 4 dialects  ·  <5 ms Floating Island subtitle sync  ·  privacy-safe buffered_only when voice is closed", at: CGPoint(x: returnBox.minX + 322, y: returnBox.midY + 8), size: 13, weight: .regular, colorHex: Palette.textMuted)
    drawArrow(ctx, from: CGPoint(x: rightBox.midX, y: rightBox.maxY + 4), to: CGPoint(x: rightBox.midX, y: returnBox.minY - 4), colorHex: Palette.purple, lineWidth: 2.5)
    drawArrow(ctx, from: CGPoint(x: leftBox.midX, y: returnBox.minY - 4), to: CGPoint(x: leftBox.midX, y: leftBox.maxY + 4), colorHex: Palette.cyan, lineWidth: 2.5)

    return c
}

// MARK: - 4. Showcase 3: Voice-First Panel & Minimalist 3-Tab Settings (1600x1000)

func renderShowcasePanelSettings() -> Canvas {
    let c = Canvas(width: 1600, height: 1000)
    let ctx = c.ctx
    drawBackdrop(ctx, w: 1600, h: 1000, phase: 0.62)

    _ = drawPill(ctx, x: 76, y: 48, height: 28, text: "ORCA SIDEBAR EXPERIENCE", textSize: 11.5, weight: .bold, textColor: Palette.pink, fillColor: rgba(Palette.pink, 0.13), strokeColor: rgba(Palette.pink, 0.42), dotColor: Palette.pink, padX: 12)
    drawText(ctx, "Voice-First Entry  &  Minimalist 3-Tab Settings", at: CGPoint(x: 76, y: 86), size: 38, weight: .bold, colorHex: Palette.textPrimary, tracking: -0.8)
    drawText(ctx, "Calm progressive disclosure, latest Live/Realtime model chips, OS Keychain isolation, and zero microphone access until you explicitly enter SkyGlide Mode.", at: CGPoint(x: 76, y: 136), size: 16.5, weight: .regular, colorHex: Palette.textSecondary)

    // LEFT WINDOW: Home Hero (Voice-First)
    let homeWin = CGRect(x: 92, y: 210, width: 520, height: 700)
    drawGlassCard(ctx, rect: homeWin, radius: 24, fill: rgba(0x0B1020, 0.94), stroke: rgba(0xFFFFFF, 0.14), lineWidth: 1.2, specularTop: true, shadowAlpha: 0.56)
    drawText(ctx, "SkyGlide", at: CGPoint(x: homeWin.minX + 28, y: homeWin.minY + 24), size: 19, weight: .bold, colorHex: Palette.textPrimary)
    _ = drawPill(ctx, x: homeWin.maxX - 134, y: homeWin.minY + 22, height: 26, text: "⚙  Settings", textSize: 12, weight: .medium, textColor: Palette.textSecondary, fillColor: rgba(0x1E293B, 0.72), strokeColor: Palette.border, padX: 11)
    ctx.setFillColor(rgba(0x94A3B8, 0.12))
    ctx.fill(CGRect(x: homeWin.minX + 20, y: homeWin.minY + 66, width: homeWin.width - 40, height: 1))

    // Hero aurora orb centered
    let orbC = CGPoint(x: homeWin.midX, y: homeWin.minY + 216)
    fillRadialGlow(ctx, center: orbC, radius: 128, colorHex: Palette.purple, alpha: 0.30)
    fillRadialGlow(ctx, center: orbC, radius: 92, colorHex: Palette.cyan, alpha: 0.24)
    drawNSImage(ctx, heroEmblem, in: CGRect(x: orbC.x - 68, y: orbC.y - 68, width: 136, height: 136))

    drawText(ctx, "Orca SkyGlide", at: CGPoint(x: homeWin.midX, y: homeWin.minY + 312), size: 30, weight: .bold, colorHex: Palette.textPrimary, align: .center, tracking: -0.6)
    _ = drawPill(ctx, x: homeWin.midX - 58, y: homeWin.minY + 356, height: 24, text: "v0.9 Beta", textSize: 12, weight: .semibold, textColor: Palette.cyan, fillColor: rgba(Palette.cyan, 0.14), strokeColor: rgba(Palette.cyan, 0.45), dotColor: Palette.cyan, padX: 12)
    drawWrappedText(ctx, "Talk naturally to drive macOS apps or hand off complex tasks to parallel background Orca agents.", in: CGRect(x: homeWin.minX + 60, y: homeWin.minY + 400, width: homeWin.width - 120, height: 54), size: 14.5, weight: .regular, colorHex: Palette.textSecondary, lineSpacing: 5, align: .center)

    // Luminous aurora CTA
    let ctaRect = CGRect(x: homeWin.minX + 52, y: homeWin.minY + 478, width: homeWin.width - 104, height: 56)
    fillRadialGlow(ctx, center: CGPoint(x: ctaRect.midX, y: ctaRect.midY), radius: 140, colorHex: Palette.indigo, alpha: 0.28)
    let cs = CGColorSpaceCreateDeviceRGB()
    ctx.saveGState()
    ctx.addPath(rrPath(ctaRect, radius: 16))
    ctx.clip()
    if let grad = CGGradient(colorsSpace: cs, colors: [rgba(0x0EA5E9), rgba(0x6366F1), rgba(0xA855F7)] as CFArray, locations: [0, 0.5, 1]) {
        ctx.drawLinearGradient(grad, start: CGPoint(x: ctaRect.minX, y: ctaRect.midY), end: CGPoint(x: ctaRect.maxX, y: ctaRect.midY), options: [])
    }
    ctx.restoreGState()
    drawText(ctx, "Enter SkyGlide Mode", at: CGPoint(x: ctaRect.midX, y: ctaRect.minY + 17), size: 16.5, weight: .bold, colorHex: Palette.textPrimary, align: .center)
    drawText(ctx, "Voice-first  ·  Mic activates only after click", at: CGPoint(x: homeWin.midX, y: ctaRect.maxY + 16), size: 12, weight: .medium, colorHex: Palette.textMuted, align: .center)

    // Quiet bottom status pills
    let statusY = homeWin.maxY - 68
    _ = drawPill(ctx, x: homeWin.minX + 48, y: statusY, height: 28, text: "AX Trusted", textSize: 11.5, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.12), strokeColor: rgba(Palette.emerald, 0.35), dotColor: Palette.emerald, padX: 11)
    _ = drawPill(ctx, x: homeWin.minX + 186, y: statusY, height: 28, text: "Screen OK", textSize: 11.5, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.12), strokeColor: rgba(Palette.emerald, 0.35), dotColor: Palette.emerald, padX: 11)
    _ = drawPill(ctx, x: homeWin.minX + 318, y: statusY, height: 28, text: "0.0% Idle CPU", textSize: 11.5, weight: .semibold, textColor: Palette.cyan, fillColor: rgba(Palette.cyan, 0.12), strokeColor: rgba(Palette.cyan, 0.35), dotColor: Palette.cyan, padX: 11)

    // RIGHT WINDOW: Minimalist 3-Tab Settings
    let setWin = CGRect(x: 668, y: 210, width: 840, height: 700)
    drawGlassCard(ctx, rect: setWin, radius: 24, fill: rgba(0x0B1020, 0.94), stroke: rgba(0xFFFFFF, 0.14), lineWidth: 1.2, specularTop: true, shadowAlpha: 0.56)
    drawText(ctx, "←  Settings", at: CGPoint(x: setWin.minX + 28, y: setWin.minY + 24), size: 19, weight: .bold, colorHex: Palette.textPrimary)

    // 3-tab segmented control (Voice | Engine | System)
    let tabBar = CGRect(x: setWin.minX + 28, y: setWin.minY + 72, width: 390, height: 42)
    drawGlassCard(ctx, rect: tabBar, radius: 12, fill: rgba(0x111A30, 0.9), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    for (i, label) in ["Voice", "Engine", "System"].enumerated() {
        let tw = tabBar.width / 3.0 - 4
        let tr = CGRect(x: tabBar.minX + 4 + CGFloat(i) * tw, y: tabBar.minY + 4, width: tw, height: 34)
        if i == 0 {
            drawGlassCard(ctx, rect: tr, radius: 9, fill: rgba(Palette.cyan, 0.18), stroke: rgba(Palette.cyan, 0.48), lineWidth: 1, specularTop: false, shadowAlpha: 0)
        }
        drawText(ctx, label, at: CGPoint(x: tr.midX, y: tr.minY + 9), size: 13.5, weight: i == 0 ? .semibold : .medium, colorHex: i == 0 ? Palette.cyan : Palette.textMuted, align: .center)
    }

    // Single focused Cloud Realtime Card
    let rtCard = CGRect(x: setWin.minX + 28, y: setWin.minY + 136, width: setWin.width - 56, height: 356)
    drawGlassCard(ctx, rect: rtCard, radius: 18, fill: rgba(0x10182E, 0.86), stroke: rgba(Palette.indigo, 0.34), lineWidth: 1.2, specularTop: true, shadowAlpha: 0)
    drawText(ctx, "Cloud Realtime Voice", at: CGPoint(x: rtCard.minX + 24, y: rtCard.minY + 22), size: 17, weight: .bold, colorHex: Palette.textPrimary)
    _ = drawPill(ctx, x: rtCard.maxX - 180, y: rtCard.minY + 20, height: 24, text: "Keychain Protected", textSize: 11, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.13), strokeColor: rgba(Palette.emerald, 0.40), dotColor: Palette.emerald, padX: 10)

    // Provider tabs
    let providers = ["OpenAI", "Gemini Live", "Qwen-Omni"]
    var px = rtCard.minX + 24
    for (i, pr) in providers.enumerated() {
        px += drawPill(ctx, x: px, y: rtCard.minY + 62, height: 30, text: pr, textSize: 12.5, weight: i == 0 ? .semibold : .medium, textColor: i == 0 ? Palette.textPrimary : Palette.textMuted, fillColor: i == 0 ? rgba(Palette.cyan, 0.18) : rgba(0x1E293B, 0.55), strokeColor: i == 0 ? rgba(Palette.cyan, 0.55) : Palette.borderSubtle, padX: 14) + 10
    }

    // Model quick-select chips (latest models!)
    drawText(ctx, "Quick-Select Live Model", at: CGPoint(x: rtCard.minX + 24, y: rtCard.minY + 112), size: 12, weight: .semibold, colorHex: Palette.textMuted)
    let row1: [(String, Bool)] = [("gpt-realtime-2.1", true), ("gpt-live-1.1", false), ("gemini-3.8-live", false)]
    let row2: [(String, Bool)] = [("gemini-live-duplex-1", false), ("qwen3-omni-flash-realtime", false)]
    var mx = rtCard.minX + 24
    for m in row1 {
        mx += drawPill(ctx, x: mx, y: rtCard.minY + 138, height: 32, text: m.0, textSize: 12, weight: .semibold, textColor: m.1 ? Palette.cyan : Palette.textSecondary, fillColor: m.1 ? rgba(Palette.cyan, 0.18) : rgba(0x1E293B, 0.65), strokeColor: m.1 ? rgba(Palette.cyan, 0.68) : Palette.border, dotColor: m.1 ? Palette.cyan : nil, padX: 13, mono: true) + 10
    }
    mx = rtCard.minX + 24
    for m in row2 {
        mx += drawPill(ctx, x: mx, y: rtCard.minY + 180, height: 32, text: m.0, textSize: 12, weight: .medium, textColor: Palette.textSecondary, fillColor: rgba(0x1E293B, 0.65), strokeColor: Palette.border, padX: 13, mono: true) + 10
    }

    // Sanitized Base URL & Key fields
    let urlBox = CGRect(x: rtCard.minX + 24, y: rtCard.minY + 234, width: 416, height: 42)
    drawGlassCard(ctx, rect: urlBox, radius: 10, fill: rgba(0x070C19, 0.88), stroke: Palette.border, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "https://api.example.com/v1", at: CGPoint(x: urlBox.minX + 14, y: urlBox.minY + 12), size: 13, weight: .medium, colorHex: Palette.textMuted, mono: true)

    let keyBox = CGRect(x: urlBox.maxX + 14, y: rtCard.minY + 234, width: rtCard.width - 48 - urlBox.width - 14, height: 42)
    drawGlassCard(ctx, rect: keyBox, radius: 10, fill: rgba(0x070C19, 0.88), stroke: Palette.border, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "API Key · ••••••••••", at: CGPoint(x: keyBox.minX + 14, y: keyBox.minY + 12), size: 13, weight: .medium, colorHex: Palette.textMuted, mono: true)

    // Collapsed Advanced disclosure
    let advBox = CGRect(x: rtCard.minX + 24, y: rtCard.minY + 294, width: rtCard.width - 48, height: 40)
    drawGlassCard(ctx, rect: advBox, radius: 10, fill: rgba(0x0D1528, 0.65), stroke: Palette.borderSubtle, lineWidth: 1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "▸  Advanced  ·  api.openai.com  ·  voice: marin  ·  barge-in: auto", at: CGPoint(x: advBox.minX + 14, y: advBox.minY + 11), size: 12.5, weight: .medium, colorHex: Palette.textMuted, mono: true)

    // Local Offline ASR card
    let locCard = CGRect(x: setWin.minX + 28, y: rtCard.maxY + 22, width: setWin.width - 56, height: 152)
    drawGlassCard(ctx, rect: locCard, radius: 18, fill: rgba(0x10182E, 0.82), stroke: rgba(Palette.emerald, 0.28), lineWidth: 1.1, specularTop: false, shadowAlpha: 0)
    drawText(ctx, "Local Offline Models (This Mac)", at: CGPoint(x: locCard.minX + 24, y: locCard.minY + 20), size: 15.5, weight: .bold, colorHex: Palette.textPrimary)
    _ = drawPill(ctx, x: locCard.maxX - 150, y: locCard.minY + 18, height: 24, text: "Zero Cloud Keys", textSize: 11, weight: .semibold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.13), strokeColor: rgba(Palette.emerald, 0.38), padX: 10)

    let localPresets = [
        ("Qwen3-ASR 0.6B (MLX)", "Auto-discovered  ·  127.0.0.1:17861", Palette.cyan),
        ("Apple Metal Whisper", "57 ms warm  ·  Pinned SHA-256", Palette.emerald),
    ]
    for (i, lp) in localPresets.enumerated() {
        let lr = CGRect(x: locCard.minX + 24 + CGFloat(i) * 374, y: locCard.minY + 62, width: 358, height: 68)
        drawGlassCard(ctx, rect: lr, radius: 12, fill: rgba(0x0B1224, 0.85), stroke: rgba(lp.2, 0.30), lineWidth: 1, specularTop: false, shadowAlpha: 0)
        drawText(ctx, lp.0, at: CGPoint(x: lr.minX + 16, y: lr.minY + 14), size: 13.5, weight: .semibold, colorHex: Palette.textPrimary)
        drawText(ctx, lp.1, at: CGPoint(x: lr.minX + 16, y: lr.minY + 38), size: 11.5, weight: .medium, colorHex: lp.2, mono: true)
    }

    return c
}

// MARK: - 5. Showcase 4: Apple M4 Verified Benchmarks (1600x1000)

func renderShowcaseBenchmarks() -> Canvas {
    let c = Canvas(width: 1600, height: 1000)
    let ctx = c.ctx
    drawBackdrop(ctx, w: 1600, h: 1000, phase: 0.78)

    _ = drawPill(ctx, x: 76, y: 46, height: 28, text: "VERIFIED TELEMETRY  ·  APPLE M4", textSize: 11.5, weight: .bold, textColor: Palette.emerald, fillColor: rgba(Palette.emerald, 0.13), strokeColor: rgba(Palette.emerald, 0.42), dotColor: Palette.emerald, padX: 12)
    drawText(ctx, "Apple M4 Performance & Low-Turn Speed", at: CGPoint(x: 76, y: 84), size: 38, weight: .bold, colorHex: Palette.textPrimary, tracking: -0.8)
    drawText(ctx, "darwin arm64 (Apple M4)  ·  Real AX + ImageIO + Multi-Lane Background measurements  ·  Reproduce: make bench", at: CGPoint(x: 76, y: 134), size: 16.5, weight: .regular, colorHex: Palette.textSecondary)

    // 4 Top KPI cards
    let kpis: [(String, String, String, UInt32)] = [
        ("55 ms", "Unfiltered Chrome Observe", "AX + auto-extracted URL", Palette.cyan),
        ("35 ms", "Incremental Diff Mode", "185 chars (-90.6% size)", Palette.indigo),
        ("1.89×", "2-Lane Parallel Speedup", "0 focus steals · 0 warps", Palette.emerald),
        ("4.51×", "Layer 0 Batch Apply", "73.55 ms vs 331.62 ms", Palette.purple),
    ]
    let cardW: CGFloat = 344
    let gap: CGFloat = 24
    for (i, k) in kpis.enumerated() {
        let kr = CGRect(x: 76 + CGFloat(i) * (cardW + gap), y: 192, width: cardW, height: 148)
        drawGlassCard(ctx, rect: kr, radius: 18, fill: rgba(0x0D1429, 0.88), stroke: rgba(k.3, 0.36), lineWidth: 1.3, specularTop: true, shadowAlpha: 0.35)
        drawText(ctx, k.0, at: CGPoint(x: kr.minX + 26, y: kr.minY + 24), size: 46, weight: .bold, colorHex: k.3, tracking: -1.0)
        drawText(ctx, k.1, at: CGPoint(x: kr.minX + 26, y: kr.minY + 86), size: 15, weight: .semibold, colorHex: Palette.textPrimary)
        drawText(ctx, k.2, at: CGPoint(x: kr.minX + 26, y: kr.minY + 111), size: 12.5, weight: .medium, colorHex: Palette.textMuted, mono: true)
    }

    // LEFT: Horizontal Bar Comparisons
    let barCard = CGRect(x: 76, y: 372, width: 730, height: 556)
    drawGlassCard(ctx, rect: barCard, radius: 20, fill: rgba(0x0B1225, 0.88), stroke: Palette.border, lineWidth: 1.2, specularTop: true, shadowAlpha: 0.38)
    drawText(ctx, "Before vs. SkyGlide v0.9 Beta", at: CGPoint(x: barCard.minX + 28, y: barCard.minY + 24), size: 20, weight: .bold, colorHex: Palette.textPrimary)

    let comparisons: [(String, String, CGFloat, String, CGFloat, UInt32)] = [
        ("1. Multi-Step CUA Turn Compression", "SkyGlide (2–3 turns): ~12–18 s", 0.27, "Legacy (8 turns): ~60 s", 1.0, Palette.cyan),
        ("2. observe(since: \"latest\") Payload", "Diff mode: 185 chars (-90.6%)", 0.095, "Full tree: 1,958 chars", 1.0, Palette.indigo),
        ("3. 2-Lane Background Concurrency", "Parallel 2-lane: 950.9 ms (1.89×)", 0.528, "Sequential: 1,799.8 ms", 1.0, Palette.emerald),
        ("4. Layer 0 Batch apply (5 actions)", "Batch apply (1 call): 73.55 ms (4.51×)", 0.222, "5-call loop: 331.62 ms", 1.0, Palette.purple),
    ]
    for (i, cmp) in comparisons.enumerated() {
        let sy = barCard.minY + 76 + CGFloat(i) * 116
        drawText(ctx, cmp.0, at: CGPoint(x: barCard.minX + 28, y: sy), size: 14.5, weight: .semibold, colorHex: Palette.textPrimary)

        let bw = barCard.width - 56
        // Highlight bar (SkyGlide)
        drawText(ctx, cmp.1, at: CGPoint(x: barCard.minX + 28, y: sy + 26), size: 12.5, weight: .semibold, colorHex: cmp.5, mono: true)
        ctx.addPath(rrPath(CGRect(x: barCard.minX + 28, y: sy + 48, width: bw, height: 14), radius: 7))
        ctx.setFillColor(rgba(0x1E293B, 0.7))
        ctx.fillPath()
        ctx.addPath(rrPath(CGRect(x: barCard.minX + 28, y: sy + 48, width: max(18, bw * cmp.2), height: 14), radius: 7))
        ctx.setFillColor(rgba(cmp.5, 0.94))
        ctx.fillPath()

        // Baseline bar
        drawText(ctx, cmp.3, at: CGPoint(x: barCard.minX + 28, y: sy + 70), size: 12, weight: .medium, colorHex: Palette.textMuted, mono: true)
        ctx.addPath(rrPath(CGRect(x: barCard.minX + 28, y: sy + 91, width: bw * cmp.4, height: 10), radius: 5))
        ctx.setFillColor(rgba(0x475569, 0.55))
        ctx.fillPath()
    }

    // RIGHT: Telemetry Summary Table
    let tblCard = CGRect(x: 834, y: 372, width: 690, height: 556)
    drawGlassCard(ctx, rect: tblCard, radius: 20, fill: rgba(0x0B1225, 0.88), stroke: Palette.border, lineWidth: 1.2, specularTop: true, shadowAlpha: 0.38)
    drawText(ctx, "Verified Telemetry Breakdown", at: CGPoint(x: tblCard.minX + 28, y: tblCard.minY + 24), size: 20, weight: .bold, colorHex: Palette.textPrimary)

    // Table header
    let hdrRect = CGRect(x: tblCard.minX + 24, y: tblCard.minY + 68, width: tblCard.width - 48, height: 34)
    ctx.addPath(rrPath(hdrRect, radius: 8))
    ctx.setFillColor(rgba(0x1E293B, 0.55))
    ctx.fillPath()
    drawText(ctx, "METRIC", at: CGPoint(x: hdrRect.minX + 16, y: hdrRect.minY + 9), size: 11, weight: .bold, colorHex: Palette.textMuted, tracking: 0.8)
    drawText(ctx, "SCOPE", at: CGPoint(x: hdrRect.minX + 250, y: hdrRect.minY + 9), size: 11, weight: .bold, colorHex: Palette.textMuted, tracking: 0.8)
    drawText(ctx, "MEASURED", at: CGPoint(x: hdrRect.maxX - 16, y: hdrRect.minY + 9), size: 11, weight: .bold, colorHex: Palette.textMuted, align: .right, tracking: 0.8)

    let rows: [(String, String, String, UInt32)] = [
        ("MCP initialize", "JSON-RPC handshake", "0.75 ms p50", Palette.cyan),
        ("MCP status / apps", "Perms + warm + 8 apps", "7.66 / 6.10 ms", Palette.cyan),
        ("Chrome AX observe", "Unfiltered + auto URL", "55 ms daemon", Palette.emerald),
        ("observe(since: latest)", "Incremental diff", "35 ms · 185 ch", Palette.indigo),
        ("L0 Batch apply", "5 actions in 1 call", "73.55 ms (4.51×)", Palette.purple),
        ("L1 Pipelined SSE", "3-line stream overlap", "80 ms 1st input", Palette.blue),
        ("L2 Rust 1080p SoM", "64 marks + 8×8 diff", "6–8 ms", Palette.amber),
        ("2-Lane Parallel", "Independent windows", "1.89× · 0 steal", Palette.emerald),
        ("Metal Whisper (local)", "Warm inference (M4)", "57 ms", Palette.pink),
        ("Overlay Idle CPU", "No active glow/voice", "0.0%", Palette.emerald),
    ]
    for (i, r) in rows.enumerated() {
        let ry = hdrRect.maxY + 8 + CGFloat(i) * 39
        if i % 2 == 1 {
            ctx.addPath(rrPath(CGRect(x: tblCard.minX + 24, y: ry - 4, width: tblCard.width - 48, height: 34), radius: 7))
            ctx.setFillColor(rgba(0x1E293B, 0.24))
            ctx.fillPath()
        }
        drawText(ctx, r.0, at: CGPoint(x: hdrRect.minX + 16, y: ry + 4), size: 13.5, weight: .semibold, colorHex: Palette.textPrimary)
        drawText(ctx, r.1, at: CGPoint(x: hdrRect.minX + 250, y: ry + 4), size: 12.5, weight: .regular, colorHex: Palette.textMuted)
        drawText(ctx, r.2, at: CGPoint(x: hdrRect.maxX - 16, y: ry + 4), size: 13, weight: .semibold, colorHex: r.3, mono: true, align: .right)
    }

    drawText(ctx, "Zero external npm deps  ·  bench/results/v1.0-latest.{json,md}  ·  docs/plans/v1.{7,8}-*.md", at: CGPoint(x: tblCard.minX + 28, y: tblCard.maxY - 38), size: 12, weight: .medium, colorHex: Palette.textDim, mono: true)

    return c
}

// MARK: - 6. Plugin Cover (1600x1000, v0.9 Beta Branding)

func renderPluginCover() -> Canvas {
    let c = Canvas(width: 1600, height: 1000)
    let ctx = c.ctx
    drawBackdrop(ctx, w: 1600, h: 1000, phase: 0.05)

    // Left hero column
    let padL: CGFloat = 86
    let orbC = CGPoint(x: padL + 48, y: 212)
    fillRadialGlow(ctx, center: orbC, radius: 100, colorHex: Palette.purple, alpha: 0.34)
    fillRadialGlow(ctx, center: orbC, radius: 70, colorHex: Palette.cyan, alpha: 0.26)
    drawNSImage(ctx, heroEmblem, in: CGRect(x: padL, y: 164, width: 96, height: 96))

    _ = drawPill(ctx, x: padL + 118, y: 196, height: 32, text: "ORCA PLUGIN  ·  v0.9.0-beta.1  ·  MIT", textSize: 12.5, weight: .bold, textColor: Palette.cyan, fillColor: rgba(Palette.cyan, 0.13), strokeColor: rgba(Palette.cyan, 0.45), dotColor: Palette.cyan, padX: 14)

    drawText(ctx, "Orca SkyGlide", at: CGPoint(x: padL, y: 300), size: 76, weight: .bold, colorHex: Palette.textPrimary, tracking: -1.8)
    drawGradientText(ctx, "Native macOS Computer-Use", at: CGPoint(x: padL, y: 396), size: 32, weight: .semibold, colors: [rgba(Palette.cyan), rgba(Palette.indigo), rgba(Palette.pink)], tracking: -0.4)
    drawWrappedText(
        ctx,
        "Clean-room Rust AXObserver daemon, dual-track background multi-lane CUA, Skydive Aurora Liquid Glass window glow & optical pointer, and full-duplex Live Voice Floating Island.",
        in: CGRect(x: padL, y: 454, width: 610, height: 100),
        size: 19,
        weight: .regular,
        colorHex: Palette.textSecondary,
        lineSpacing: 6
    )

    // 4 Feature Pills
    let pills: [(String, UInt32, CGFloat, CGFloat)] = [
        ("Dual-Track Multi-Lane", Palette.emerald, padL, 588),
        ("4-Dialect Live Voice", Palette.indigo, padL + 226, 588),
        ("Aurora Glow + Pointer", Palette.cyan, padL, 636),
        ("Apple Metal Whisper", Palette.pink, padL + 226, 636),
    ]
    for p in pills {
        _ = drawPill(ctx, x: p.2, y: p.3, height: 36, text: p.0, textSize: 13.5, weight: .semibold, textColor: Palette.textPrimary, fillColor: rgba(0x11192E, 0.85), strokeColor: rgba(p.1, 0.42), dotColor: p.1, padX: 15)
    }

    // 4 KPI mini cards
    let miniStats: [(String, String, UInt32)] = [
        ("55 ms", "Chrome AX", Palette.cyan),
        ("1.89×", "2-Lane CUA", Palette.emerald),
        ("4.51×", "Batch Apply", Palette.purple),
        ("0.0%", "Idle CPU", Palette.pink),
    ]
    for (i, st) in miniStats.enumerated() {
        let mr = CGRect(x: padL + CGFloat(i) * 144, y: 716, width: 132, height: 86)
        drawGlassCard(ctx, rect: mr, radius: 14, fill: rgba(0x0E162B, 0.85), stroke: rgba(st.2, 0.30), lineWidth: 1, specularTop: false, shadowAlpha: 0)
        drawText(ctx, st.0, at: CGPoint(x: mr.minX + 16, y: mr.minY + 14), size: 26, weight: .bold, colorHex: st.2)
        drawText(ctx, st.1, at: CGPoint(x: mr.minX + 16, y: mr.minY + 52), size: 12, weight: .medium, colorHex: Palette.textMuted)
    }

    drawText(ctx, "github.com/Fishkiller111/orca-skyglide  ·  macOS 15+ Apple Silicon", at: CGPoint(x: padL, y: 842), size: 15, weight: .medium, colorHex: Palette.textMuted)

    // Right Hero Window with Aurora Glow + Pointer + Floating Voice Island
    let winRect = CGRect(x: 786, y: 162, width: 734, height: 604)
    drawGlassCard(ctx, rect: winRect, radius: 26, fill: rgba(0x090F20, 0.94), stroke: rgba(0xFFFFFF, 0.08), lineWidth: 1, specularTop: true, shadowAlpha: 0.56)
    drawAuroraWindowBezel(ctx, rect: winRect, radius: 26, phase: 0.14, glowScale: 1.2, strokeWidth: 4.0)
    drawTrafficLights(ctx, x: winRect.minX + 22, y: winRect.minY + 22, size: 11, gap: 19)
    drawText(ctx, "SkyGlide Live Surface  ·  Aurora Liquid Glass", at: CGPoint(x: winRect.midX, y: winRect.minY + 18), size: 14, weight: .medium, colorHex: Palette.textMuted, align: .center)
    _ = drawPill(ctx, x: winRect.midX - 114, y: winRect.minY - 16, height: 30, text: "SkyGlide · Acting · Esc×2", textSize: 12, weight: .semibold, textColor: Palette.textPrimary, fillColor: rgba(0x090E1D, 0.96), strokeColor: rgba(Palette.cyan, 0.50), dotColor: Palette.cyan, padX: 14)

    // Inside cards
    let innerX = winRect.minX + 34
    let innerW = winRect.width - 68
    for (i, item) in [
        ("Lane A · Chrome", "observe(since: latest)  ·  35 ms · 185 chars", Palette.emerald),
        ("Lane B · Editor", "batch apply (5 actions) ·  73.55 ms (4.51×)", Palette.cyan),
        ("Voice Bridge", "gpt-live-1.1  ·  24 kHz continuous clock", Palette.indigo),
    ].enumerated() {
        let ir = CGRect(x: innerX, y: winRect.minY + 84 + CGFloat(i) * 90, width: innerW, height: 72)
        drawGlassCard(ctx, rect: ir, radius: 14, fill: rgba(0x0E162B, 0.84), stroke: rgba(item.2, 0.30), lineWidth: 1, specularTop: false, shadowAlpha: 0)
        ctx.setFillColor(rgba(item.2, 0.95))
        ctx.fillEllipse(in: CGRect(x: ir.minX + 20, y: ir.midY - 5, width: 10, height: 10))
        drawText(ctx, item.0, at: CGPoint(x: ir.minX + 44, y: ir.minY + 14), size: 15, weight: .semibold, colorHex: Palette.textPrimary)
        drawText(ctx, item.1, at: CGPoint(x: ir.minX + 44, y: ir.minY + 39), size: 12.5, weight: .medium, colorHex: item.2, mono: true)
    }

    // Target CTA (left-aligned label for unobstructed cursor click)
    let btn = CGRect(x: innerX, y: winRect.minY + 382, width: 296, height: 56)
    fillRadialGlow(ctx, center: CGPoint(x: btn.midX, y: btn.midY), radius: 96, colorHex: Palette.cyan, alpha: 0.28)
    drawGlassCard(ctx, rect: btn, radius: 14, fill: rgba(Palette.cyan, 0.20), stroke: rgba(Palette.cyan, 0.82), lineWidth: 2, specularTop: true, shadowAlpha: 0)
    drawText(ctx, "Confirm Action", at: CGPoint(x: btn.minX + 36, y: btn.minY + 17), size: 16.5, weight: .semibold, colorHex: Palette.textPrimary, align: .left)

    let p0 = CGPoint(x: winRect.minX + 540, y: winRect.minY + 286)
    let p1 = CGPoint(x: winRect.minX + 436, y: winRect.minY + 365)
    let p2 = CGPoint(x: btn.maxX - 44, y: btn.midY + 5)
    drawCometTrail(ctx, p0: p0, p1: p1, p2: p2, tEnd: 1.0, span: 0.90, maxWidth: 6.0, phase: 0.14)
    drawClickRipple(ctx, center: p2, progress: 0.36, maxRadius: 58)
    drawLiquidGlassCursor(ctx, tip: p2, scale: 1.15, angleDeg: -2)
    _ = drawPill(ctx, x: p2.x + 32, y: p2.y + 10, height: 32, text: "Click · Confirm", textSize: 12.5, weight: .semibold, textColor: Palette.textPrimary, fillColor: rgba(0x0B1328, 0.94), strokeColor: rgba(Palette.cyan, 0.56), dotColor: Palette.cyan, padX: 13)

    // Floating Voice Island
    let island = CGRect(x: winRect.minX + 67, y: winRect.maxY - 108, width: 600, height: 78)
    drawFloatingVoiceIsland(
        ctx,
        rect: island,
        subtitle: "“Open staging and check build status.”",
        caption: "Full-Duplex Live Voice  ·  Double-Talk Barge-In",
        phase: 0.25,
        pulseScale: 1.06,
        compact: false
    )

    return c
}

// MARK: - Execute Generation

print("[assets] Generating static hero banner (1600x520)...")
renderHeroBanner(w: 1600, h: 520, phase: 0.18, animated: false)
    .saveOptimizedPNG(to: docsAssetsDir.appendingPathComponent("banner.png"))

print("[assets] Generating 24 animated hero banner frames (1280x416)...")
// Clear stale frames
if let existing = try? fm.contentsOfDirectory(at: framesDir, includingPropertiesForKeys: nil) {
    for f in existing { try? fm.removeItem(at: f) }
}
let totalFrames = 24
for i in 0..<totalFrames {
    let phase = CGFloat(i) / CGFloat(totalFrames)
    let name = String(format: "frame_%02d.png", i)
    renderHeroBanner(w: 1280, h: 416, phase: phase, animated: true)
        .saveOptimizedPNG(to: framesDir.appendingPathComponent(name))
}

print("[assets] Generating showcase-aurora-glow.png (1600x1000)...")
let aurora = renderShowcaseAuroraGlow()
aurora.saveOptimizedPNG(to: docsAssetsDir.appendingPathComponent("showcase-aurora-glow.png"))
aurora.saveOptimizedPNG(to: pluginAssetsDir.appendingPathComponent("screenshot-overview.png"))

print("[assets] Generating showcase-dual-track.png (1600x1000)...")
renderShowcaseDualTrack()
    .saveOptimizedPNG(to: docsAssetsDir.appendingPathComponent("showcase-dual-track.png"))

print("[assets] Generating showcase-panel-settings.png (1600x1000)...")
renderShowcasePanelSettings()
    .saveOptimizedPNG(to: docsAssetsDir.appendingPathComponent("showcase-panel-settings.png"))

print("[assets] Generating showcase-benchmarks.png (1600x1000)...")
let bench = renderShowcaseBenchmarks()
bench.saveOptimizedPNG(to: docsAssetsDir.appendingPathComponent("showcase-benchmarks.png"))
bench.saveOptimizedPNG(to: pluginAssetsDir.appendingPathComponent("screenshot-benchmarks.png"))

print("[assets] Generating plugin/assets/cover.png (1600x1000)...")
renderPluginCover()
    .saveOptimizedPNG(to: pluginAssetsDir.appendingPathComponent("cover.png"))

print("[assets] Done! Encode docs/assets/banner.gif with ffmpeg next.")
