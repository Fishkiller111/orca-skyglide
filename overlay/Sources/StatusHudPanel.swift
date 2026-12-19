import AppKit
import Foundation
import QuartzCore

@MainActor
final class StatusHudPanelController {
    private let panel: NSPanel
    private let dotView: NSView
    private let stepLabel: NSTextField
    private let metaLabel: NSTextField
    private let hintLabel: NSTextField
    private let stopButton: NSButton
    private var strings: OverlayStrings
    private var hideTimer: Timer?
    private var isOverlayEnabled = true
    private var hideGeneration: UInt64 = 0
    private let onStopClicked: @MainActor () -> Void

    init(locale: String, onStopClicked: @escaping @MainActor () -> Void) {
        self.strings = OverlayStrings(locale: locale)
        self.onStopClicked = onStopClicked

        let width: CGFloat = 532
        let height: CGFloat = 46
        let cornerRadius = height / 2.0

        let hudPanel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        hudPanel.isFloatingPanel = true
        hudPanel.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 2)
        hudPanel.isOpaque = false
        hudPanel.backgroundColor = .clear
        hudPanel.hasShadow = true
        hudPanel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        hudPanel.hidesOnDeactivate = false
        hudPanel.alphaValue = 0.0

        let effect = NSVisualEffectView(frame: NSRect(x: 0, y: 0, width: width, height: height))
        hudPanel.contentView = effect
        SkydiveTheme.configureMaskedGlassPanel(
            hudPanel,
            effectView: effect,
            size: NSSize(width: width, height: height),
            cornerRadius: cornerRadius
        )

        // Subtle overhead Liquid Glass frost sheen
        let sheen = CAGradientLayer()
        sheen.frame = effect.bounds
        sheen.colors = [
            NSColor.white.withAlphaComponent(0.18).cgColor,
            NSColor.white.withAlphaComponent(0.04).cgColor,
            NSColor.clear.cgColor
        ]
        sheen.locations = [0.0, 0.48, 1.0]
        sheen.startPoint = CGPoint(x: 0.5, y: 1.0)
        sheen.endPoint = CGPoint(x: 0.5, y: 0.0)
        effect.layer?.addSublayer(sheen)

        // Luminous aurora hairline rim matching WindowGlowOverlay & PointerOverlay
        let rimGradient = CAGradientLayer()
        rimGradient.frame = effect.bounds
        rimGradient.colors = [
            AuroraPalette.cyan.nsColor.withAlphaComponent(0.68).cgColor,
            NSColor.white.withAlphaComponent(0.52).cgColor,
            AuroraPalette.violet.nsColor.withAlphaComponent(0.58).cgColor
        ]
        rimGradient.locations = [0.0, 0.5, 1.0]
        rimGradient.startPoint = CGPoint(x: 0.0, y: 0.5)
        rimGradient.endPoint = CGPoint(x: 1.0, y: 0.5)
        let rimMask = CAShapeLayer()
        rimMask.frame = effect.bounds
        rimMask.path = CGPath(
            roundedRect: effect.bounds.insetBy(dx: 0.5, dy: 0.5),
            cornerWidth: cornerRadius - 0.5,
            cornerHeight: cornerRadius - 0.5,
            transform: nil
        )
        rimMask.fillColor = nil
        rimMask.strokeColor = NSColor.white.cgColor
        rimMask.lineWidth = 1.05
        rimGradient.mask = rimMask
        effect.layer?.addSublayer(rimGradient)

        // Softly glowing status indicator dot
        let dot = NSView(frame: NSRect(x: 18, y: 18.5, width: 9, height: 9))
        dot.wantsLayer = true
        dot.layer?.masksToBounds = false
        dot.layer?.cornerRadius = 4.5
        dot.layer?.backgroundColor = NSColor.systemCyan.cgColor
        dot.layer?.shadowColor = NSColor.systemCyan.cgColor
        dot.layer?.shadowOpacity = 0.85
        dot.layer?.shadowRadius = 5.0
        dot.layer?.shadowOffset = .zero

        let step = NSTextField(labelWithString: "SkyGlide")
        step.frame = NSRect(x: 36, y: 21, width: 320, height: 18)
        step.font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        step.textColor = NSColor.white.withAlphaComponent(0.96)
        step.lineBreakMode = .byTruncatingTail

        let meta = NSTextField(labelWithString: "")
        meta.frame = NSRect(x: 36, y: 6, width: 226, height: 14)
        meta.font = NSFont.monospacedSystemFont(ofSize: 10, weight: .regular)
        meta.textColor = NSColor.white.withAlphaComponent(0.68)
        meta.lineBreakMode = .byTruncatingTail

        let hint = NSTextField(labelWithString: strings.escHint)
        hint.frame = NSRect(x: 266, y: 6, width: 162, height: 14)
        hint.alignment = .right
        hint.font = NSFont.systemFont(ofSize: 10, weight: .medium)
        hint.textColor = NSColor.white.withAlphaComponent(0.58)

        let stopBtn = NSButton(title: strings.stopButton, target: nil, action: nil)
        stopBtn.frame = NSRect(x: width - 86, y: 10, width: 72, height: 26)
        stopBtn.isBordered = false
        stopBtn.font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
        stopBtn.contentTintColor = .white
        stopBtn.wantsLayer = true
        stopBtn.layer?.backgroundColor = NSColor(calibratedRed: 0.94, green: 0.28, blue: 0.28, alpha: 0.78).cgColor
        stopBtn.layer?.cornerRadius = 13
        stopBtn.layer?.borderWidth = 0.9
        stopBtn.layer?.borderColor = NSColor.white.withAlphaComponent(0.28).cgColor

        effect.addSubview(dot)
        effect.addSubview(step)
        effect.addSubview(meta)
        effect.addSubview(hint)
        effect.addSubview(stopBtn)

        self.panel = hudPanel
        self.dotView = dot
        self.stepLabel = step
        self.metaLabel = meta
        self.hintLabel = hint
        self.stopButton = stopBtn

        stopBtn.target = self
        stopBtn.action = #selector(stopPressed)
        applyStopButtonTitle(strings.stopButton)
    }

    @objc private func stopPressed() {
        onStopClicked()
    }

    private func applyStopButtonTitle(_ title: String) {
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        stopButton.attributedTitle = NSAttributedString(
            string: title,
            attributes: [
                .font: NSFont.systemFont(ofSize: 11.5, weight: .semibold),
                .foregroundColor: NSColor.white.withAlphaComponent(0.96),
                .paragraphStyle: style
            ]
        )
    }

    func setLocale(_ locale: String) {
        strings = OverlayStrings(locale: locale)
        hintLabel.stringValue = strings.escHint
        applyStopButtonTitle(strings.stopButton)
    }

    func setVisible(_ visible: Bool) {
        isOverlayEnabled = visible
        if !visible {
            hideImmediately()
        }
    }

    func showStoppedToast(reason: String? = nil) {
        guard isOverlayEnabled else { return }
        let text = reason.flatMap { $0.isEmpty ? nil : "\(strings.stoppedToast) · \($0)" } ?? strings.stoppedToast
        updateAndShow(
            state: "stopped",
            stepText: text,
            provider: nil,
            elapsedMs: nil,
            autoHideAfter: 2.0
        )
    }

    func handle(hint: OverlayHintEvent) {
        guard isOverlayEnabled else { return }
        switch hint.kind {
        case "hud_status":
            let st = hint.state ?? "running"
            let step = hint.stepText ?? st
            let autoHide: TimeInterval? = (st == "done" || st == "stopped" || st == "error") ? 2.2 : nil
            updateAndShow(
                state: st,
                stepText: step,
                provider: hint.provider,
                elapsedMs: hint.elapsedMs,
                autoHideAfter: autoHide
            )
        case "overlay_clear":
            if hint.reason == "emergency_stop" {
                scheduleHide(after: 1.6)
            } else {
                scheduleHide(after: 0.9)
            }
        default:
            break
        }
    }

    private func updateAndShow(
        state: String,
        stepText: String,
        provider: String?,
        elapsedMs: UInt64?,
        autoHideAfter: TimeInterval?
    ) {
        hideTimer?.invalidate()
        hideTimer = nil
        hideGeneration &+= 1

        stepLabel.stringValue = "SkyGlide · \(stepText)"
        var metaParts: [String] = [state]
        if let provider, !provider.isEmpty {
            metaParts.append(provider)
        }
        if let elapsedMs {
            metaParts.append("\(elapsedMs)ms")
        }
        metaLabel.stringValue = metaParts.joined(separator: " · ")

        let dotColor: NSColor
        switch state {
        case "done":
            dotColor = NSColor(calibratedRed: 0.24, green: 0.90, blue: 0.62, alpha: 1.0)
        case "stopped", "error":
            dotColor = NSColor(calibratedRed: 1.0, green: 0.36, blue: 0.36, alpha: 1.0)
        case "preview":
            dotColor = NSColor(calibratedRed: 0.34, green: 0.88, blue: 1.0, alpha: 1.0)
        default:
            dotColor = NSColor(calibratedRed: 0.30, green: 0.86, blue: 0.92, alpha: 1.0)
        }
        dotView.layer?.backgroundColor = dotColor.cgColor
        dotView.layer?.shadowColor = dotColor.cgColor

        let wasHidden = !panel.isVisible || panel.alphaValue < 0.05
        let targetOrigin = topCenterOrigin()
        if wasHidden {
            panel.setFrameOrigin(NSPoint(x: targetOrigin.x, y: targetOrigin.y + 6.0))
            panel.alphaValue = 0.0
            panel.orderFrontRegardless()
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.22
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 1.0
                panel.animator().setFrameOrigin(targetOrigin)
            }
        } else {
            panel.setFrameOrigin(targetOrigin)
            panel.orderFrontRegardless()
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.14
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 1.0
            }
        }

        if let delay = autoHideAfter {
            scheduleHide(after: delay)
        }
    }

    private func topCenterOrigin() -> NSPoint {
        let screen = NSScreen.main ?? NSScreen.screens.first
        guard let visibleFrame = screen?.visibleFrame else { return .zero }
        let x = visibleFrame.midX - panel.frame.width / 2.0
        let y = visibleFrame.maxY - panel.frame.height - 14.0
        return NSPoint(x: x, y: y)
    }

    private func scheduleHide(after seconds: TimeInterval) {
        hideTimer?.invalidate()
        hideTimer = Timer.scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.fadeOutAndHide()
            }
        }
    }

    private func fadeOutAndHide() {
        hideTimer?.invalidate()
        hideTimer = nil
        guard panel.isVisible else { return }

        hideGeneration &+= 1
        let gen = hideGeneration
        let targetOrigin = NSPoint(x: panel.frame.origin.x, y: panel.frame.origin.y + 5.0)
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.28
            ctx.timingFunction = CAMediaTimingFunction(name: .easeIn)
            panel.animator().alphaValue = 0.0
            panel.animator().setFrameOrigin(targetOrigin)
        }, completionHandler: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.hideGeneration == gen else { return }
                self.panel.orderOut(nil)
            }
        })
    }

    func hideImmediately() {
        hideTimer?.invalidate()
        hideTimer = nil
        hideGeneration &+= 1
        panel.alphaValue = 0.0
        panel.orderOut(nil)
    }
}
