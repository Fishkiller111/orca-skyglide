import AppKit
import Foundation
import QuartzCore

@MainActor
final class ApprovalHudPanelController {
    private let panel: NSPanel
    private let titleLabel: NSTextField
    private let appLabel: NSTextField
    private let actionLabel: NSTextField
    private let reasonLabel: NSTextField
    private let countdownLabel: NSTextField
    private let progressTrack: NSView
    private let progressFill: NSView
    private let allowButton: NSButton
    private let denyButton: NSButton

    private let panelWidth: CGFloat = 468
    private let panelHeight: CGFloat = 176
    private let progressWidth: CGFloat = 432

    private var strings: OverlayStrings
    private var isOverlayEnabled = true
    private var activeApprovalId: String?
    private var expiresAtUptime: TimeInterval = 0
    private var totalDurationSec: TimeInterval = 30.0
    private var countdownTimer: Timer?
    private var globalKeyMonitor: Any?
    private var localKeyMonitor: Any?
    private var hideGeneration: UInt64 = 0
    private let onRespond: @MainActor (String, String) -> Void

    init(locale: String, onRespond: @escaping @MainActor (String, String) -> Void) {
        self.strings = OverlayStrings(locale: locale)
        self.onRespond = onRespond

        let width = panelWidth
        let height = panelHeight
        let cornerRadius: CGFloat = 18.0

        let hudPanel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        hudPanel.isFloatingPanel = true
        hudPanel.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 3)
        hudPanel.isOpaque = false
        hudPanel.backgroundColor = .clear
        hudPanel.hasShadow = true
        hudPanel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        hudPanel.hidesOnDeactivate = false
        hudPanel.alphaValue = 0.0

        // Frosted Liquid Glass backdrop masked cleanly (zero corner halos on white pages)
        let effect = NSVisualEffectView(frame: NSRect(x: 0, y: 0, width: width, height: height))
        hudPanel.contentView = effect
        SkydiveTheme.configureMaskedGlassPanel(
            hudPanel,
            effectView: effect,
            size: NSSize(width: width, height: height),
            cornerRadius: cornerRadius
        )

        // Warm amber-gold-coral Liquid Glass overhead sheen
        let sheen = CAGradientLayer()
        sheen.frame = effect.bounds
        sheen.colors = [
            AuroraPalette.amber.nsColor.withAlphaComponent(0.24).cgColor,
            AuroraPalette.coral.nsColor.withAlphaComponent(0.08).cgColor,
            NSColor.clear.cgColor
        ]
        sheen.locations = [0.0, 0.42, 1.0]
        sheen.startPoint = CGPoint(x: 0.5, y: 1.0)
        sheen.endPoint = CGPoint(x: 0.5, y: 0.0)
        effect.layer?.addSublayer(sheen)

        // Luminous amber-gold-coral hairline glass rim
        let rimGradient = CAGradientLayer()
        rimGradient.frame = effect.bounds
        rimGradient.colors = [
            AuroraPalette.amber.nsColor.withAlphaComponent(0.84).cgColor,
            AuroraPalette.gold.nsColor.withAlphaComponent(0.62).cgColor,
            AuroraPalette.coral.nsColor.withAlphaComponent(0.68).cgColor
        ]
        rimGradient.locations = [0.0, 0.52, 1.0]
        rimGradient.startPoint = CGPoint(x: 0.0, y: 1.0)
        rimGradient.endPoint = CGPoint(x: 1.0, y: 0.0)
        let rimMask = CAShapeLayer()
        rimMask.frame = effect.bounds
        rimMask.path = CGPath(
            roundedRect: effect.bounds.insetBy(dx: 0.6, dy: 0.6),
            cornerWidth: cornerRadius - 0.6,
            cornerHeight: cornerRadius - 0.6,
            transform: nil
        )
        rimMask.fillColor = nil
        rimMask.strokeColor = NSColor.white.cgColor
        rimMask.lineWidth = 1.25
        rimGradient.mask = rimMask
        effect.layer?.addSublayer(rimGradient)

        // Amber glowing warning badge dot
        let warnDot = NSView(frame: NSRect(x: 18, y: height - 30, width: 10, height: 10))
        warnDot.wantsLayer = true
        warnDot.layer?.cornerRadius = 5
        warnDot.layer?.masksToBounds = false
        let amber = NSColor(calibratedRed: 1.0, green: 0.76, blue: 0.24, alpha: 1.0)
        warnDot.layer?.backgroundColor = amber.cgColor
        warnDot.layer?.shadowColor = amber.cgColor
        warnDot.layer?.shadowOpacity = 0.9
        warnDot.layer?.shadowRadius = 6.0
        warnDot.layer?.shadowOffset = .zero

        let title = NSTextField(labelWithString: strings.approvalTitle)
        title.frame = NSRect(x: 36, y: height - 34, width: 250, height: 18)
        title.font = NSFont.systemFont(ofSize: 13, weight: .semibold)
        title.textColor = NSColor(calibratedRed: 1.0, green: 0.92, blue: 0.72, alpha: 0.98)
        title.lineBreakMode = .byTruncatingTail

        let countdown = NSTextField(labelWithString: "")
        countdown.frame = NSRect(x: width - 170, y: height - 33, width: 152, height: 16)
        countdown.alignment = .right
        countdown.font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .medium)
        countdown.textColor = NSColor.white.withAlphaComponent(0.72)

        let appLbl = NSTextField(labelWithString: "")
        appLbl.frame = NSRect(x: 18, y: height - 56, width: width - 36, height: 16)
        appLbl.font = NSFont.systemFont(ofSize: 11, weight: .medium)
        appLbl.textColor = NSColor.white.withAlphaComponent(0.76)
        appLbl.lineBreakMode = .byTruncatingTail

        // Action pill container
        let actionBg = NSView(frame: NSRect(x: 18, y: height - 86, width: width - 36, height: 24))
        actionBg.wantsLayer = true
        actionBg.layer?.cornerRadius = 7
        actionBg.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.08).cgColor
        actionBg.layer?.borderWidth = 0.75
        actionBg.layer?.borderColor = NSColor(calibratedRed: 1.0, green: 0.80, blue: 0.40, alpha: 0.30).cgColor

        let action = NSTextField(labelWithString: "")
        action.frame = NSRect(x: 8, y: 4, width: width - 52, height: 16)
        action.font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .semibold)
        action.textColor = NSColor.white.withAlphaComponent(0.96)
        action.lineBreakMode = .byTruncatingTail
        actionBg.addSubview(action)

        let reason = NSTextField(wrappingLabelWithString: "")
        reason.frame = NSRect(x: 18, y: 58, width: width - 36, height: 28)
        reason.font = NSFont.systemFont(ofSize: 11, weight: .regular)
        reason.textColor = NSColor.white.withAlphaComponent(0.74)
        reason.maximumNumberOfLines = 2
        reason.lineBreakMode = .byTruncatingTail

        // Shrinking live countdown progress bar
        let track = NSView(frame: NSRect(x: 18, y: 46, width: progressWidth, height: 4))
        track.wantsLayer = true
        track.layer?.cornerRadius = 2
        track.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.12).cgColor

        let fill = NSView(frame: NSRect(x: 0, y: 0, width: progressWidth, height: 4))
        fill.wantsLayer = true
        fill.layer?.cornerRadius = 2
        let fillGrad = CAGradientLayer()
        fillGrad.frame = NSRect(x: 0, y: 0, width: progressWidth, height: 4)
        fillGrad.cornerRadius = 2
        fillGrad.colors = [AuroraPalette.amber.cgColor, AuroraPalette.coral.cgColor]
        fillGrad.startPoint = CGPoint(x: 0.0, y: 0.5)
        fillGrad.endPoint = CGPoint(x: 1.0, y: 0.5)
        fill.layer?.addSublayer(fillGrad)
        fill.layer?.masksToBounds = true
        track.addSubview(fill)

        // Action buttons: Allow Once (Return) & Deny (Esc)
        let denyBtn = NSButton(title: strings.approvalDeny, target: nil, action: nil)
        denyBtn.frame = NSRect(x: 18, y: 12, width: 208, height: 28)
        denyBtn.isBordered = false
        denyBtn.wantsLayer = true
        denyBtn.layer?.cornerRadius = 10
        denyBtn.layer?.backgroundColor = NSColor(calibratedRed: 0.90, green: 0.28, blue: 0.28, alpha: 0.72).cgColor
        denyBtn.layer?.borderWidth = 0.9
        denyBtn.layer?.borderColor = NSColor.white.withAlphaComponent(0.24).cgColor

        let allowBtn = NSButton(title: strings.approvalAllowOnce, target: nil, action: nil)
        allowBtn.frame = NSRect(x: width - 226, y: 12, width: 208, height: 28)
        allowBtn.isBordered = false
        allowBtn.wantsLayer = true
        allowBtn.layer?.cornerRadius = 10
        allowBtn.layer?.backgroundColor = NSColor(calibratedRed: 0.20, green: 0.74, blue: 0.52, alpha: 0.84).cgColor
        allowBtn.layer?.borderWidth = 0.9
        allowBtn.layer?.borderColor = NSColor.white.withAlphaComponent(0.30).cgColor

        effect.addSubview(warnDot)
        effect.addSubview(title)
        effect.addSubview(countdown)
        effect.addSubview(appLbl)
        effect.addSubview(actionBg)
        effect.addSubview(reason)
        effect.addSubview(track)
        effect.addSubview(denyBtn)
        effect.addSubview(allowBtn)

        self.panel = hudPanel
        self.titleLabel = title
        self.appLabel = appLbl
        self.actionLabel = action
        self.reasonLabel = reason
        self.countdownLabel = countdown
        self.progressTrack = track
        self.progressFill = fill
        self.allowButton = allowBtn
        self.denyButton = denyBtn

        allowBtn.target = self
        allowBtn.action = #selector(allowPressed)
        denyBtn.target = self
        denyBtn.action = #selector(denyPressed)
        refreshLocalizedButtons()
    }

    @objc private func allowPressed() {
        submitDecision("allow")
    }

    @objc private func denyPressed() {
        submitDecision("deny")
    }

    private func submitDecision(_ decision: String) {
        guard let approvalId = activeApprovalId else { return }
        activeApprovalId = nil
        stopCountdownAndKeys()
        fadeOutAndHide()
        onRespond(approvalId, decision)
    }

    private func refreshLocalizedButtons() {
        titleLabel.stringValue = strings.approvalTitle
        applyPillTitle(allowButton, title: strings.approvalAllowOnce)
        applyPillTitle(denyButton, title: strings.approvalDeny)
    }

    private func applyPillTitle(_ button: NSButton, title: String) {
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        button.attributedTitle = NSAttributedString(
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
        refreshLocalizedButtons()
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
        case "approval_request":
            guard let approvalId = hint.approvalId, !approvalId.isEmpty else { return }
            let appText = [hint.app, hint.windowTitle]
                .compactMap { $0 }
                .filter { !$0.isEmpty }
                .joined(separator: " — ")
            let actionText = hint.action ?? hint.stepText ?? "Risky action"
            let reasonText = hint.reason ?? ""
            let timeoutSec = max(1.0, Double(hint.timeoutMs ?? 30_000) / 1000.0)
            showApproval(
                approvalId: approvalId,
                appSummary: appText,
                actionText: actionText,
                reasonText: reasonText,
                timeoutSec: timeoutSec
            )
        case "approval_resolved":
            if activeApprovalId == nil || hint.approvalId == activeApprovalId {
                activeApprovalId = nil
                stopCountdownAndKeys()
                fadeOutAndHide()
            }
        case "overlay_clear":
            if hint.reason == "emergency_stop" {
                activeApprovalId = nil
                stopCountdownAndKeys()
                fadeOutAndHide()
            }
        default:
            break
        }
    }

    private func showApproval(
        approvalId: String,
        appSummary: String,
        actionText: String,
        reasonText: String,
        timeoutSec: TimeInterval
    ) {
        stopCountdownAndKeys()
        hideGeneration &+= 1
        activeApprovalId = approvalId
        totalDurationSec = timeoutSec
        expiresAtUptime = ProcessInfo.processInfo.systemUptime + timeoutSec

        refreshLocalizedButtons()
        appLabel.stringValue = appSummary.isEmpty ? "SkyGlide" : appSummary
        actionLabel.stringValue = actionText
        reasonLabel.stringValue = reasonText
        countdownLabel.stringValue = strings.approvalExpiresIn(Int(ceil(timeoutSec)))
        progressFill.frame = NSRect(x: 0, y: 0, width: progressWidth, height: 4)

        let targetOrigin = belowStatusHudOrigin()
        panel.setFrameOrigin(NSPoint(x: targetOrigin.x, y: targetOrigin.y + 10.0))
        panel.alphaValue = 0.0
        panel.orderFrontRegardless()

        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.24
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().alphaValue = 1.0
            panel.animator().setFrameOrigin(targetOrigin)
        }

        installKeyMonitors()
        countdownTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tickCountdown()
            }
        }
    }

    private func tickCountdown() {
        guard activeApprovalId != nil else {
            stopCountdownAndKeys()
            return
        }
        let remain = max(0.0, expiresAtUptime - ProcessInfo.processInfo.systemUptime)
        let frac = totalDurationSec > 0 ? min(1.0, remain / totalDurationSec) : 0.0
        progressFill.frame = NSRect(x: 0, y: 0, width: max(0.0, progressWidth * CGFloat(frac)), height: 4)
        countdownLabel.stringValue = strings.approvalExpiresIn(Int(ceil(remain)))
        if remain <= 0.01 {
            activeApprovalId = nil
            stopCountdownAndKeys()
            fadeOutAndHide()
        }
    }

    private func installKeyMonitors() {
        removeKeyMonitors()
        globalKeyMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard !event.isARepeat else { return }
            let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
            guard mods.isEmpty else { return }
            let code = event.keyCode
            if code == 36 || code == 76 {
                Task { @MainActor [weak self] in
                    self?.submitDecision("allow")
                }
            } else if code == 53 {
                Task { @MainActor [weak self] in
                    self?.submitDecision("deny")
                }
            }
        }

        localKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, self.activeApprovalId != nil, !event.isARepeat else { return event }
            let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
            guard mods.isEmpty else { return event }
            if event.keyCode == 36 || event.keyCode == 76 {
                self.submitDecision("allow")
                return nil
            }
            if event.keyCode == 53 {
                self.submitDecision("deny")
                return nil
            }
            return event
        }
    }

    private func removeKeyMonitors() {
        if let globalKeyMonitor {
            NSEvent.removeMonitor(globalKeyMonitor)
            self.globalKeyMonitor = nil
        }
        if let localKeyMonitor {
            NSEvent.removeMonitor(localKeyMonitor)
            self.localKeyMonitor = nil
        }
    }

    private func stopCountdownAndKeys() {
        countdownTimer?.invalidate()
        countdownTimer = nil
        removeKeyMonitors()
    }

    private func belowStatusHudOrigin() -> NSPoint {
        let screen = NSScreen.main ?? NSScreen.screens.first
        guard let visibleFrame = screen?.visibleFrame else { return .zero }
        let x = visibleFrame.midX - panel.frame.width / 2.0
        // Positioned smoothly below the 46pt top-center StatusHudPanel (14pt top margin + 46pt + 10pt gap)
        let y = visibleFrame.maxY - panel.frame.height - 70.0
        return NSPoint(x: x, y: y)
    }

    private func fadeOutAndHide() {
        guard panel.isVisible else { return }
        hideGeneration &+= 1
        let gen = hideGeneration
        let targetOrigin = NSPoint(x: panel.frame.origin.x, y: panel.frame.origin.y + 8.0)
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.20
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
        activeApprovalId = nil
        stopCountdownAndKeys()
        hideGeneration &+= 1
        panel.alphaValue = 0.0
        panel.orderOut(nil)
    }
}
