import AppKit
import Foundation

private func fail(_ message: String) -> Never {
    fputs("[SkydiveThemeTests] FAIL: \(message)\n", stderr)
    exit(1)
}

private func assertTrue(_ condition: Bool, _ message: String) {
    if !condition { fail(message) }
}

private func assertNear(_ a: CGFloat, _ b: CGFloat, _ tol: CGFloat = 0.01, _ message: String) {
    if abs(a - b) > tol {
        fail("\(message) (got \(a), expected \(b) ± \(tol))")
    }
}

func testGlowStateResolution() {
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: nil) == .acting, "drive -> acting")
    assertTrue(SkydiveGlowState.resolve(mode: "preview", explicitState: nil) == .observing, "preview -> observing")
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: "approval") == .approval, "explicit approval overrides drive")
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: "approval_required") == .approval, "approval_required -> approval")
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: "success") == .success, "success -> success")
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: "stopped") == .stopped, "stopped -> stopped")
    assertTrue(SkydiveGlowState.resolve(mode: "drive", explicitState: "clear") == .clear, "clear -> clear")
    print("[SkydiveThemeTests] PASS testGlowStateResolution")
}

func testConicWrapSeamlessness() {
    for state in [SkydiveGlowState.acting, .observing, .approval, .success, .stopped] {
        let palette = AuroraPalette.forGlowState(state)
        let colors = palette.conicWrapColors
        let locs = palette.conicWrapLocations
        assertTrue(colors.count >= 4, "Palette must have >= 4 wrap colors for \(state)")
        assertTrue(colors.count == locs.count, "Locations count must match colors count for \(state)")
        assertTrue(locs.first?.doubleValue == 0.0, "First location must be 0.0")
        assertTrue(locs.last?.doubleValue == 1.0, "Last location must be 1.0")
        assertTrue(colors.first == colors.last, "Conic wrap must repeat first color at end to eliminate seams")
    }
    print("[SkydiveThemeTests] PASS testConicWrapSeamlessness")
}

func testCoordinateConversion() {
    let pt = SkydiveTheme.axPointToAppKit(x: 240, y: 120, primaryMaxY: 1080)
    assertNear(pt.x, 240, 0.001, "x unchanged")
    assertNear(pt.y, 960, 0.001, "y flipped from top-left Quartz to bottom-left AppKit")

    let rect = SkydiveTheme.axRectToAppKit(OverlayRect(x: 100, y: 50, width: 800, height: 600), primaryMaxY: 1080)
    assertNear(rect.origin.x, 100, 0.001, "rect x unchanged")
    assertNear(rect.origin.y, 430, 0.001, "rect bottom-left y = maxY - y - h")
    assertNear(rect.width, 800, 0.001, "rect width preserved")
    assertNear(rect.height, 600, 0.001, "rect height preserved")
    print("[SkydiveThemeTests] PASS testCoordinateConversion")
}

func testCurvedBezierArcMath() {
    // Short move (<= 80pt) stays linear (control == midpoint)
    let p0 = NSPoint(x: 100, y: 100)
    let shortEnd = NSPoint(x: 150, y: 120)
    let shortCtrl = SkydiveTheme.computeArcControlPoint(from: p0, to: shortEnd)
    assertNear(shortCtrl.x, 125, 0.001, "short arc control x == midpoint")
    assertNear(shortCtrl.y, 110, 0.001, "short arc control y == midpoint")

    // Long move (> 80pt) produces bounded perpendicular bow (10..42pt)
    let longEnd = NSPoint(x: 700, y: 100)
    let longCtrl = SkydiveTheme.computeArcControlPoint(from: p0, to: longEnd)
    let midY: CGFloat = 100.0
    let bow = abs(longCtrl.y - midY)
    assertTrue(bow >= 10.0 && bow <= 42.0, "long move bow should be clamped in [10, 42], got \(bow)")

    let startPt = SkydiveTheme.quadraticBezierPoint(from: p0, control: longCtrl, to: longEnd, t: 0.0)
    let endPt = SkydiveTheme.quadraticBezierPoint(from: p0, control: longCtrl, to: longEnd, t: 1.0)
    let midPt = SkydiveTheme.quadraticBezierPoint(from: p0, control: longCtrl, to: longEnd, t: 0.5)
    assertNear(startPt.x, p0.x, 0.001, "t=0 x")
    assertNear(startPt.y, p0.y, 0.001, "t=0 y")
    assertNear(endPt.x, longEnd.x, 0.001, "t=1 x")
    assertNear(endPt.y, longEnd.y, 0.001, "t=1 y")
    assertTrue(abs(midPt.y - midY) > 4.0, "midpoint on long move must curve visibly off straight line")
    print("[SkydiveThemeTests] PASS testCurvedBezierArcMath (bow=\(String(format: "%.1f", bow))pt)")
}

@MainActor
func testRoundedMaskZeroCornerHalo() {
    let mask = SkydiveTheme.makeRoundedMask(size: NSSize(width: 200, height: 68), radius: 34)
    assertTrue(mask.size.width == 200 && mask.size.height == 68, "mask preserves requested size")
    let tiff = mask.tiffRepresentation!
    let rep = NSBitmapImageRep(data: tiff)!
    // Extreme corner pixel (0, 0) must be fully transparent (alpha == 0)
    let cornerAlpha = rep.colorAt(x: 0, y: 0)?.alphaComponent ?? 1.0
    assertTrue(cornerAlpha < 0.02, "corner pixel of pill mask must be transparent to prevent halos (got \(cornerAlpha))")
    // Center pixel must be opaque
    let centerAlpha = rep.colorAt(x: rep.pixelsWide / 2, y: rep.pixelsHigh / 2)?.alphaComponent ?? 0.0
    assertTrue(centerAlpha > 0.98, "center pixel of pill mask must be opaque (got \(centerAlpha))")
    print("[SkydiveThemeTests] PASS testRoundedMaskZeroCornerHalo")
}

func testClampGlowRectToVisibleFrame() {
    let visible = NSRect(x: 0, y: 72, width: 1920, height: 970)
    // Maximized window flush with screen edges & slightly extending past
    let maximized = NSRect(x: 0, y: 60, width: 1920, height: 990)
    let clamped = SkydiveTheme.clampGlowRectToVisibleFrame(maximized, visibleFrame: visible, edgeInset: 3.5)
    assertNear(clamped.minX, 3.5, 0.001, "left edge inset inside visible screen")
    assertNear(clamped.maxX, 1916.5, 0.001, "right edge inset inside visible screen")
    assertNear(clamped.minY, 75.5, 0.001, "bottom edge inset inside visible screen")
    assertNear(clamped.maxY, 1038.5, 0.001, "top edge inset inside visible screen")

    // Smaller centered window stays untouched
    let floating = NSRect(x: 300, y: 200, width: 800, height: 500)
    let untouched = SkydiveTheme.clampGlowRectToVisibleFrame(floating, visibleFrame: visible, edgeInset: 3.5)
    assertNear(untouched.minX, 300, 0.001, "floating minX unchanged")
    assertNear(untouched.width, 800, 0.001, "floating width unchanged")
    print("[SkydiveThemeTests] PASS testClampGlowRectToVisibleFrame")
}

func testPointerPillFormatting() {
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "click", label: "Primary Action") == "Click · Primary Action", "click prefix")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "fill", label: "Quick Command") == "Type · Quick Command", "fill -> Type")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "scroll", label: "Activity Feed") == "Scroll · Activity Feed", "scroll prefix")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "done", label: "Confirm") == "Confirm", "done omits redundant prefix")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "do", label: "Confirm") == "Confirm", "do omits awkward prefix")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "move", label: "Inspect") == "Inspect", "move omits redundant prefix")
    assertTrue(SkydiveTheme.formatPointerPillText(actionKind: "done", label: "") == nil, "empty returns nil")
    print("[SkydiveThemeTests] PASS testPointerPillFormatting")
}

@main
@MainActor
struct SkydiveThemeTestRunner {
    static func main() {
        testGlowStateResolution()
        testConicWrapSeamlessness()
        testCoordinateConversion()
        testCurvedBezierArcMath()
        testRoundedMaskZeroCornerHalo()
        testClampGlowRectToVisibleFrame()
        testPointerPillFormatting()
        print("[SkydiveThemeTests] ALL 7 TESTS PASSED")
    }
}
