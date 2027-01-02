import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import QuartzCore

/// Aurora gradient primary CTA button matching SkyGlide's signature visual language.
@MainActor
private final class AuroraActionButton: NSButton {
    private let gradientLayer = CAGradientLayer()
    private let rimLayer = CAShapeLayer()
    private var isActiveMode = false
    private var tracking: NSTrackingArea?
    private var isHovering = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        bezelStyle = .regularSquare
        focusRingType = .none
        wantsLayer = true
        layer?.cornerRadius = 14
        layer?.masksToBounds = false

        gradientLayer.cornerRadius = 14
        gradientLayer.startPoint = CGPoint(x: 0.0, y: 0.5)
        gradientLayer.endPoint = CGPoint(x: 1.0, y: 0.5)
        layer?.insertSublayer(gradientLayer, at: 0)

        rimLayer.fillColor = nil
        rimLayer.lineWidth = 1.1
        layer?.addSublayer(rimLayer)

        font = NSFont.systemFont(ofSize: 15, weight: .semibold)
        contentTintColor = .white
        applyAppearance(active: false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setActiveMode(_ active: Bool, title: String) {
        isActiveMode = active
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 15, weight: .semibold),
            .foregroundColor: NSColor.white
        ]
        attributedTitle = NSAttributedString(string: title, attributes: attrs)
        applyAppearance(active: active)
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        gradientLayer.frame = bounds
        rimLayer.frame = bounds
        rimLayer.path = CGPath(
            roundedRect: bounds.insetBy(dx: 0.6, dy: 0.6),
            cornerWidth: 13.4,
            cornerHeight: 13.4,
            transform: nil
        )
        CATransaction.commit()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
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
        NSCursor.pointingHand.set()
        applyAppearance(active: isActiveMode)
    }

    override func mouseExited(with event: NSEvent) {
        isHovering = false
        NSCursor.arrow.set()
        applyAppearance(active: isActiveMode)
    }

    private func applyAppearance(active: Bool) {
        let alphaBoost: CGFloat = isHovering ? 1.0 : 0.90
        CATransaction.begin()
        CATransaction.setAnimationDuration(0.18)
        if active {
            gradientLayer.colors = [
                AuroraPalette.rose.nsColor.withAlphaComponent(alphaBoost).cgColor,
                AuroraPalette.coral.nsColor.withAlphaComponent(alphaBoost).cgColor
            ]
            rimLayer.strokeColor = NSColor.white.withAlphaComponent(0.42).cgColor
            layer?.shadowColor = AuroraPalette.rose.cgColor
            layer?.shadowOpacity = isHovering ? 0.55 : 0.38
        } else {
            gradientLayer.colors = [
                AuroraPalette.cyan.nsColor.withAlphaComponent(alphaBoost).cgColor,
                AuroraPalette.indigo.nsColor.withAlphaComponent(alphaBoost).cgColor,
                AuroraPalette.violet.nsColor.withAlphaComponent(alphaBoost).cgColor
            ]
            rimLayer.strokeColor = NSColor.white.withAlphaComponent(0.40).cgColor
            layer?.shadowColor = AuroraPalette.cyan.cgColor
            layer?.shadowOpacity = isHovering ? 0.55 : 0.36
        }
        layer?.shadowRadius = 14
        layer?.shadowOffset = CGSize(width: 0, height: -2)
        CATransaction.commit()
    }
}

/// Interactive status pill button (Daemon / AX / Screen / Planner).
@MainActor
private final class StatusPillButton: NSButton {
    private let dotLayer = CALayer()

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        bezelStyle = .regularSquare
        focusRingType = .none
        wantsLayer = true
        layer?.cornerRadius = 12
        layer?.borderWidth = 0.85

        dotLayer.cornerRadius = 3.5
        layer?.addSublayer(dotLayer)
        alignment = .left
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func configure(text: String, color: NSColor, clickable: Bool = true) {
        let pStyle = NSMutableParagraphStyle()
        pStyle.alignment = .left
        pStyle.lineBreakMode = .byTruncatingTail
        attributedTitle = NSAttributedString(
            string: "    \(text)",
            attributes: [
                .font: NSFont.systemFont(ofSize: 11.2, weight: .medium),
                .foregroundColor: NSColor.white.withAlphaComponent(0.92),
                .paragraphStyle: pStyle
            ]
        )
        dotLayer.backgroundColor = color.cgColor
        layer?.backgroundColor = color.withAlphaComponent(0.14).cgColor
        layer?.borderColor = color.withAlphaComponent(0.42).cgColor
        isEnabled = clickable
    }

    override func layout() {
        super.layout()
        dotLayer.frame = CGRect(x: 9, y: (bounds.height - 7) / 2, width: 7, height: 7)
    }
}

/// Sleek dark-glass secondary button.
@MainActor
private final class GlassButton: NSButton {
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        bezelStyle = .regularSquare
        focusRingType = .none
        wantsLayer = true
        layer?.cornerRadius = 8
        layer?.backgroundColor = NSColor.white.withAlphaComponent(0.10).cgColor
        layer?.borderWidth = 0.85
        layer?.borderColor = NSColor.white.withAlphaComponent(0.18).cgColor
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setStyledTitle(_ title: String, accent: NSColor? = nil) {
        let color = accent ?? NSColor.white.withAlphaComponent(0.92)
        attributedTitle = NSAttributedString(
            string: title,
            attributes: [
                .font: NSFont.systemFont(ofSize: 12, weight: .medium),
                .foregroundColor: color
            ]
        )
        if let accent {
            layer?.backgroundColor = accent.withAlphaComponent(0.18).cgColor
            layer?.borderColor = accent.withAlphaComponent(0.44).cgColor
        } else {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.10).cgColor
            layer?.borderColor = NSColor.white.withAlphaComponent(0.18).cgColor
        }
    }
}

/// Native Standalone macOS Control Center Window for SkyGlide.
/// Preserves SkyGlide's official dark-glass aesthetic, signature Aurora CTA, status pills,
/// quick task runner, and 3-tab settings (Voice / Engine / System) — completely independent of Orca.
@MainActor
final class SkyGlideMainWindowController: NSWindowController, NSWindowDelegate, NSTextFieldDelegate {
    private let glassBackground = NSVisualEffectView()
    private let headerIconView = NSImageView()
    private let titleLabel = NSTextField(labelWithString: "SkyGlide")
    private let versionBadge = NSTextField(labelWithString: "v" + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.9.3"))
    private let subtitleLabel = NSTextField(labelWithString: "")
    private let localeToggleButton = GlassButton()

    private let heroCard = NSView()
    private let skyGlideCtaButton = AuroraActionButton()
    private let heroCaptionLabel = NSTextField(labelWithString: "")
    private let quickCommandInput = NSTextField()
    private let targetAppPopup = NSPopUpButton()
    private let quickModePopup = NSPopUpButton()
    private let quickRunButton = GlassButton()
    private let quickStopButton = GlassButton()
    private let feedbackLabel = NSTextField(labelWithString: "")

    private let daemonPill = StatusPillButton()
    private let axPill = StatusPillButton()
    private let screenPill = StatusPillButton()
    private let plannerPill = StatusPillButton()

    private let tabSegment = NSSegmentedControl()
    private let tabContentHost = NSView()
    private let voiceTabView = NSView()
    private let engineTabView = NSView()
    private let systemTabView = NSView()

    // Voice tab controls
    private let voiceEngineLabel = NSTextField(labelWithString: "")
    private let voiceEnginePopup = NSPopUpButton()
    private let speechLangLabel = NSTextField(labelWithString: "")
    private let speechLangPopup = NSPopUpButton()
    private let speechUrlLabel = NSTextField(labelWithString: "")
    private let speechUrlField = NSTextField()
    private let speechModelLabel = NSTextField(labelWithString: "")
    private let speechModelField = NSTextField()
    private let speechKeyLabel = NSTextField(labelWithString: "")
    private let speechKeyField = NSSecureTextField()
    private let realtimeProviderLabel = NSTextField(labelWithString: "")
    private let realtimeProviderPopup = NSPopUpButton()
    private let realtimeModelLabel = NSTextField(labelWithString: "")
    private let realtimeModelField = NSTextField()
    private let realtimeVoiceLabel = NSTextField(labelWithString: "")
    private let realtimeVoiceField = NSTextField()
    private let realtimeKeyLabel = NSTextField(labelWithString: "")
    private let realtimeKeyField = NSSecureTextField()
    private let realtimeAudioCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let testOverlayButton = GlassButton()
    private let voiceSaveButton = GlassButton()

    // Engine tab controls
    private let plannerProviderLabel = NSTextField(labelWithString: "")
    private let plannerProviderPopup = NSPopUpButton()
    private let defaultModeLabel = NSTextField(labelWithString: "")
    private let defaultModePopup = NSPopUpButton()
    private let plannerUrlLabel = NSTextField(labelWithString: "")
    private let plannerUrlField = NSTextField()
    private let plannerModelLabel = NSTextField(labelWithString: "")
    private let plannerModelField = NSTextField()
    private let plannerKeyLabel = NSTextField(labelWithString: "")
    private let plannerKeyField = NSSecureTextField()
    private let visionFallbackCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let somGridCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let warmPlannerButton = GlassButton()
    private let refreshAccountsButton = GlassButton()
    private let engineSaveButton = GlassButton()

    // System tab controls
    private let hotkeyCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let overlayGlowCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let yieldMouseCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let riskGuardCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let blockSensitiveCheck = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    private let historyTitleLabel = NSTextField(labelWithString: "")
    private let historyTextView = NSTextView()
    private let historyScroll = NSScrollView()
    private let restartDaemonButton = GlassButton()
    private let openPrivacyButton = GlassButton()
    private let systemSaveButton = GlassButton()

    private var settings: StandaloneSettings
    private var strings: StandaloneStrings
    private var isSkyGlideActive = false
    private var daemonState: DaemonLifecycleState = .starting
    private var fullStatus: StandaloneFullStatus?
    private var statusRefreshTimer: Timer?

    var onToggleSkyGlideMode: (@MainActor () -> Void)?
    var onRunQuickCommand: (@MainActor (_ text: String, _ app: String?, _ mode: String) -> Void)?
    var onEmergencyStop: (@MainActor () -> Void)?
    var onSaveSettings: (@MainActor (_ settings: StandaloneSettings, _ secrets: [StandaloneSecretKey: String?]) -> Void)?
    var onLocaleChanged: (@MainActor (_ locale: String) -> Void)?
    var onWarmPlanner: (@MainActor () -> Void)?
    var onRefreshAccounts: (@MainActor () -> Void)?
    var onTestOverlay: (@MainActor () -> Void)?
    var onRestartDaemon: (@MainActor () -> Void)?
    var onRequestRefreshData: (@MainActor () -> Void)?

    private let windowWidth: CGFloat = 620
    private let windowHeight: CGFloat = 676

    init(settings: StandaloneSettings) {
        self.settings = settings
        self.strings = StandaloneStrings(locale: settings.locale)

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: windowWidth, height: windowHeight),
            styleMask: [.titled, .closable, .miniaturizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "SkyGlide"
        win.titlebarAppearsTransparent = true
        win.titleVisibility = .hidden
        win.isMovableByWindowBackground = true
        win.appearance = NSAppearance(named: .darkAqua)
        win.backgroundColor = NSColor(srgbRed: 0.05, green: 0.07, blue: 0.12, alpha: 0.96)
        win.isReleasedWhenClosed = false
        win.center()

        super.init(window: win)
        win.delegate = self

        setupUI(in: win)
        populateFieldsFromSettings()
        applyLocalizedCopy()
        refreshPermissionPills()
        selectTab(0)

        statusRefreshTimer = Timer.scheduledTimer(withTimeInterval: 3.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refreshPermissionPills()
            }
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func showAndFocus() {
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        refreshPermissionPills()
        onRequestRefreshData?()
    }

    func focusQuickCommand() {
        showAndFocus()
        window?.makeFirstResponder(quickCommandInput)
    }

    func openSettingsTab(_ index: Int) {
        showAndFocus()
        selectTab(index)
    }

    func setSkyGlideActive(_ active: Bool) {
        isSkyGlideActive = active
        skyGlideCtaButton.setActiveMode(
            active,
            title: active ? strings.exitSkyGlide : strings.enterSkyGlide
        )
        heroCaptionLabel.stringValue = active ? strings.heroCaptionActive : strings.heroCaptionIdle
    }

    func updateDaemonState(_ state: DaemonLifecycleState) {
        daemonState = state
        fullStatus = nil
        refreshPermissionPills()
        refreshStatusPills()
    }

    func updateFullStatus(_ status: StandaloneFullStatus?) {
        fullStatus = status
        refreshPermissionPills()
        refreshStatusPills()
    }

    func updateRunningApps(_ apps: [AppEntry]) {
        let previousSelection = targetAppPopup.selectedItem?.representedObject as? String
        targetAppPopup.removeAllItems()
        targetAppPopup.addItem(withTitle: strings.targetAuto)
        targetAppPopup.lastItem?.representedObject = ""
        for app in apps.prefix(25) {
            targetAppPopup.addItem(withTitle: app.name)
            targetAppPopup.lastItem?.representedObject = app.name
        }
        if let prev = previousSelection, !prev.isEmpty {
            for idx in 0..<targetAppPopup.numberOfItems {
                if (targetAppPopup.item(at: idx)?.representedObject as? String) == prev {
                    targetAppPopup.selectItem(at: idx)
                    break
                }
            }
        }
    }

    func updateHistory(_ runs: [StandaloneHistoryEntry]) {
        if runs.isEmpty {
            historyTextView.string = strings.noRunsYet
            return
        }
        let lines = runs.map { run -> String in
            let msStr = run.totalMs.map { " · \($0)ms" } ?? ""
            let icon = (["ok","verified","executed","filled","preview"].contains(run.status)) ? "●" : "○"
            return "\(icon) [\(run.mode)] \(run.goal) (\(run.status)\(msStr))"
        }
        historyTextView.string = lines.joined(separator: "\n")
    }

    func showFeedback(_ message: String, isError: Bool = false) {
        feedbackLabel.stringValue = message
        feedbackLabel.textColor = isError
            ? AuroraPalette.coral.nsColor
            : AuroraPalette.emerald.nsColor
    }

    // MARK: - UI Construction

    private func setupUI(in win: NSWindow) {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: windowWidth, height: windowHeight))
        root.wantsLayer = true

        glassBackground.frame = root.bounds
        glassBackground.autoresizingMask = [.width, .height]
        glassBackground.material = .hudWindow
        glassBackground.blendingMode = .behindWindow
        glassBackground.state = .active
        glassBackground.appearance = NSAppearance(named: .darkAqua)
        root.addSubview(glassBackground)

        // Subtle dark-space tint over vibrancy
        let tintLayer = CAGradientLayer()
        tintLayer.frame = root.bounds
        tintLayer.colors = [
            NSColor(srgbRed: 0.04, green: 0.06, blue: 0.13, alpha: 0.82).cgColor,
            NSColor(srgbRed: 0.06, green: 0.08, blue: 0.16, alpha: 0.78).cgColor
        ]
        glassBackground.wantsLayer = true
        glassBackground.layer?.addSublayer(tintLayer)

        // 1. Header Bar (y: 604..648)
        headerIconView.frame = NSRect(x: 24, y: 606, width: 38, height: 38)
        headerIconView.imageScaling = .scaleProportionallyUpOrDown
        if let pngURL = Bundle.main.url(forResource: "AppIcon", withExtension: "png"),
           let customImg = NSImage(contentsOf: pngURL) {
            headerIconView.image = customImg
            NSApp.applicationIconImage = customImg
        } else {
            headerIconView.image = NSApp.applicationIconImage
        }
        headerIconView.wantsLayer = true
        headerIconView.layer?.cornerRadius = 9
        headerIconView.layer?.masksToBounds = true
        glassBackground.addSubview(headerIconView)

        titleLabel.frame = NSRect(x: 72, y: 622, width: 120, height: 24)
        titleLabel.font = NSFont.systemFont(ofSize: 20, weight: .bold)
        titleLabel.textColor = .white
        glassBackground.addSubview(titleLabel)

        versionBadge.frame = NSRect(x: 162, y: 625, width: 72, height: 18)
        versionBadge.font = NSFont.systemFont(ofSize: 10.5, weight: .semibold)
        versionBadge.alignment = .center
        versionBadge.textColor = AuroraPalette.cyan.nsColor
        versionBadge.wantsLayer = true
        versionBadge.layer?.cornerRadius = 9
        versionBadge.layer?.backgroundColor = AuroraPalette.cyan.nsColor.withAlphaComponent(0.16).cgColor
        versionBadge.layer?.borderWidth = 0.8
        versionBadge.layer?.borderColor = AuroraPalette.cyan.nsColor.withAlphaComponent(0.45).cgColor
        glassBackground.addSubview(versionBadge)

        subtitleLabel.frame = NSRect(x: 72, y: 604, width: 360, height: 16)
        subtitleLabel.font = NSFont.systemFont(ofSize: 11.5, weight: .regular)
        subtitleLabel.textColor = NSColor.white.withAlphaComponent(0.62)
        glassBackground.addSubview(subtitleLabel)

        localeToggleButton.frame = NSRect(x: windowWidth - 96, y: 612, width: 72, height: 26)
        localeToggleButton.target = self
        localeToggleButton.action = #selector(toggleLocalePressed)
        glassBackground.addSubview(localeToggleButton)

        // 2. Hero Card (y: 448..592)
        heroCard.frame = NSRect(x: 24, y: 446, width: windowWidth - 48, height: 146)
        heroCard.wantsLayer = true
        heroCard.layer?.cornerRadius = 16
        heroCard.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.055).cgColor
        heroCard.layer?.borderWidth = 1.0
        heroCard.layer?.borderColor = AuroraPalette.cyan.nsColor.withAlphaComponent(0.28).cgColor
        glassBackground.addSubview(heroCard)

        skyGlideCtaButton.frame = NSRect(x: 16, y: 84, width: heroCard.bounds.width - 32, height: 46)
        skyGlideCtaButton.target = self
        skyGlideCtaButton.action = #selector(toggleSkyGlidePressed)
        heroCard.addSubview(skyGlideCtaButton)

        heroCaptionLabel.frame = NSRect(x: 18, y: 62, width: heroCard.bounds.width - 36, height: 16)
        heroCaptionLabel.font = NSFont.systemFont(ofSize: 11.2, weight: .medium)
        heroCaptionLabel.textColor = NSColor.white.withAlphaComponent(0.65)
        heroCaptionLabel.alignment = .center
        heroCard.addSubview(heroCaptionLabel)

        // Inline Quick Command Bar
        let cmdContainer = NSView(frame: NSRect(x: 16, y: 14, width: heroCard.bounds.width - 32, height: 36))
        cmdContainer.wantsLayer = true
        cmdContainer.layer?.cornerRadius = 10
        cmdContainer.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.28).cgColor
        cmdContainer.layer?.borderWidth = 0.85
        cmdContainer.layer?.borderColor = NSColor.white.withAlphaComponent(0.14).cgColor
        heroCard.addSubview(cmdContainer)

        quickCommandInput.frame = NSRect(x: 10, y: 7, width: 248, height: 22)
        quickCommandInput.isBordered = false
        quickCommandInput.drawsBackground = false
        quickCommandInput.focusRingType = .none
        quickCommandInput.font = NSFont.systemFont(ofSize: 12.5)
        quickCommandInput.textColor = .white
        quickCommandInput.delegate = self
        cmdContainer.addSubview(quickCommandInput)

        targetAppPopup.frame = NSRect(x: 262, y: 5, width: 114, height: 26)
        targetAppPopup.controlSize = .small
        targetAppPopup.font = NSFont.systemFont(ofSize: 11)
        cmdContainer.addSubview(targetAppPopup)

        quickModePopup.frame = NSRect(x: 380, y: 5, width: 72, height: 26)
        quickModePopup.controlSize = .small
        quickModePopup.font = NSFont.systemFont(ofSize: 11)
        quickModePopup.addItems(withTitles: ["Drive", "Background", "Preview"])
        cmdContainer.addSubview(quickModePopup)

        quickRunButton.frame = NSRect(x: 456, y: 5, width: 40, height: 26)
        quickRunButton.target = self
        quickRunButton.action = #selector(runQuickCommandPressed)
        cmdContainer.addSubview(quickRunButton)

        quickStopButton.frame = NSRect(x: 499, y: 5, width: 37, height: 26)
        quickStopButton.target = self
        quickStopButton.action = #selector(emergencyStopPressed)
        cmdContainer.addSubview(quickStopButton)

        // 3. Status Pills Row (y: 406..432)
        let pillY: CGFloat = 408
        let pillH: CGFloat = 24
        daemonPill.frame = NSRect(x: 24, y: pillY, width: 136, height: pillH)
        daemonPill.target = self
        daemonPill.action = #selector(restartDaemonPressed)
        glassBackground.addSubview(daemonPill)

        axPill.frame = NSRect(x: 168, y: pillY, width: 132, height: pillH)
        axPill.target = self
        axPill.action = #selector(openAccessibilitySettings)
        glassBackground.addSubview(axPill)

        screenPill.frame = NSRect(x: 308, y: pillY, width: 126, height: pillH)
        screenPill.target = self
        screenPill.action = #selector(openScreenRecordingSettings)
        glassBackground.addSubview(screenPill)

        plannerPill.frame = NSRect(x: 442, y: pillY, width: 154, height: pillH)
        plannerPill.target = self
        plannerPill.action = #selector(selectEngineTab)
        glassBackground.addSubview(plannerPill)

        // 4. 3-Tab Segmented Control (y: 366..394)
        tabSegment.frame = NSRect(x: 24, y: 366, width: windowWidth - 48, height: 28)
        tabSegment.segmentCount = 3
        tabSegment.segmentStyle = .rounded
        tabSegment.trackingMode = .selectOne
        tabSegment.selectedSegment = 0
        tabSegment.target = self
        tabSegment.action = #selector(tabChanged)
        let segW = (windowWidth - 48) / 3.0
        for i in 0..<3 { tabSegment.setWidth(segW - 2, forSegment: i) }
        glassBackground.addSubview(tabSegment)

        // 5. Tab Content Card (y: 42..354)
        tabContentHost.frame = NSRect(x: 24, y: 42, width: windowWidth - 48, height: 314)
        tabContentHost.wantsLayer = true
        tabContentHost.layer?.cornerRadius = 14
        tabContentHost.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.045).cgColor
        tabContentHost.layer?.borderWidth = 0.85
        tabContentHost.layer?.borderColor = NSColor.white.withAlphaComponent(0.12).cgColor
        glassBackground.addSubview(tabContentHost)

        buildVoiceTab()
        buildEngineTab()
        buildSystemTab()

        for v in [voiceTabView, engineTabView, systemTabView] {
            v.frame = tabContentHost.bounds
            v.autoresizingMask = [.width, .height]
            tabContentHost.addSubview(v)
        }

        // 6. Footer feedback bar (y: 14..32)
        feedbackLabel.frame = NSRect(x: 28, y: 14, width: windowWidth - 56, height: 18)
        feedbackLabel.font = NSFont.systemFont(ofSize: 11.2, weight: .medium)
        feedbackLabel.textColor = NSColor.white.withAlphaComponent(0.60)
        glassBackground.addSubview(feedbackLabel)

        win.contentView = root
    }

    private func styleFormLabel(_ label: NSTextField, frame: NSRect) {
        label.frame = frame
        label.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        label.textColor = NSColor.white.withAlphaComponent(0.76)
    }

    private func styleTextField(_ field: NSTextField, frame: NSRect) {
        field.frame = frame
        field.font = NSFont.systemFont(ofSize: 12)
        field.isBezeled = true
        field.bezelStyle = .roundedBezel
        field.focusRingType = .none
    }

    private func buildVoiceTab() {
        let w = tabContentHost.bounds.width
        let col1X: CGFloat = 18
        let col2X: CGFloat = 296
        let fieldW: CGFloat = w - col2X - 18
        let leftW: CGFloat = 260

        styleFormLabel(voiceEngineLabel, frame: NSRect(x: col1X, y: 280, width: leftW, height: 16))
        voiceEnginePopup.frame = NSRect(x: col1X, y: 252, width: leftW, height: 24)
        voiceEnginePopup.addItems(withTitles: [
            "Apple SpeechAnalyzer (Offline)",
            "Local Whisper (Metal)",
            "Qwen3-ASR / OpenAI-Compatible",
            "Cloud Realtime (Full-Duplex)"
        ])
        voiceTabView.addSubview(voiceEngineLabel)
        voiceTabView.addSubview(voiceEnginePopup)

        styleFormLabel(speechLangLabel, frame: NSRect(x: col2X, y: 280, width: fieldW, height: 16))
        speechLangPopup.frame = NSRect(x: col2X, y: 252, width: fieldW, height: 24)
        speechLangPopup.addItems(withTitles: ["Auto", "zh-CN", "en", "es", "ru"])
        voiceTabView.addSubview(speechLangLabel)
        voiceTabView.addSubview(speechLangPopup)

        styleFormLabel(speechUrlLabel, frame: NSRect(x: col1X, y: 224, width: leftW, height: 16))
        styleTextField(speechUrlField, frame: NSRect(x: col1X, y: 198, width: leftW, height: 24))
        voiceTabView.addSubview(speechUrlLabel)
        voiceTabView.addSubview(speechUrlField)

        styleFormLabel(speechModelLabel, frame: NSRect(x: col2X, y: 224, width: fieldW, height: 16))
        styleTextField(speechModelField, frame: NSRect(x: col2X, y: 198, width: fieldW, height: 24))
        voiceTabView.addSubview(speechModelLabel)
        voiceTabView.addSubview(speechModelField)

        styleFormLabel(speechKeyLabel, frame: NSRect(x: col1X, y: 168, width: leftW, height: 16))
        styleTextField(speechKeyField, frame: NSRect(x: col1X, y: 142, width: leftW, height: 24))
        voiceTabView.addSubview(speechKeyLabel)
        voiceTabView.addSubview(speechKeyField)

        styleFormLabel(realtimeProviderLabel, frame: NSRect(x: col2X, y: 168, width: fieldW, height: 16))
        realtimeProviderPopup.frame = NSRect(x: col2X, y: 142, width: fieldW, height: 24)
        realtimeProviderPopup.addItems(withTitles: ["qwen-omni", "gemini-live", "openai"])
        voiceTabView.addSubview(realtimeProviderLabel)
        voiceTabView.addSubview(realtimeProviderPopup)

        styleFormLabel(realtimeModelLabel, frame: NSRect(x: col1X, y: 112, width: leftW, height: 16))
        styleTextField(realtimeModelField, frame: NSRect(x: col1X, y: 86, width: leftW, height: 24))
        voiceTabView.addSubview(realtimeModelLabel)
        voiceTabView.addSubview(realtimeModelField)

        styleFormLabel(realtimeVoiceLabel, frame: NSRect(x: col2X, y: 112, width: fieldW, height: 16))
        styleTextField(realtimeVoiceField, frame: NSRect(x: col2X, y: 86, width: fieldW, height: 24))
        voiceTabView.addSubview(realtimeVoiceLabel)
        voiceTabView.addSubview(realtimeVoiceField)

        styleFormLabel(realtimeKeyLabel, frame: NSRect(x: col1X, y: 58, width: leftW, height: 16))
        styleTextField(realtimeKeyField, frame: NSRect(x: col1X, y: 32, width: leftW, height: 24))
        voiceTabView.addSubview(realtimeKeyLabel)
        voiceTabView.addSubview(realtimeKeyField)

        realtimeAudioCheck.frame = NSRect(x: col2X, y: 54, width: fieldW, height: 20)
        realtimeAudioCheck.font = NSFont.systemFont(ofSize: 11.5)
        voiceTabView.addSubview(realtimeAudioCheck)

        testOverlayButton.frame = NSRect(x: col2X, y: 16, width: 130, height: 28)
        testOverlayButton.target = self
        testOverlayButton.action = #selector(testOverlayPressed)
        voiceTabView.addSubview(testOverlayButton)

        voiceSaveButton.frame = NSRect(x: w - 122, y: 16, width: 104, height: 28)
        voiceSaveButton.target = self
        voiceSaveButton.action = #selector(saveSettingsPressed)
        voiceTabView.addSubview(voiceSaveButton)
    }

    private func buildEngineTab() {
        let w = tabContentHost.bounds.width
        let col1X: CGFloat = 18
        let col2X: CGFloat = 296
        let fieldW: CGFloat = w - col2X - 18
        let leftW: CGFloat = 260

        styleFormLabel(plannerProviderLabel, frame: NSRect(x: col1X, y: 276, width: leftW, height: 16))
        plannerProviderPopup.frame = NSRect(x: col1X, y: 248, width: leftW, height: 24)
        plannerProviderPopup.addItems(withTitles: [
            "auto",
            "claude-cli",
            "codex-cli",
            "gemini-cli",
            "antigravity-cli",
            "openai-compatible"
        ])
        engineTabView.addSubview(plannerProviderLabel)
        engineTabView.addSubview(plannerProviderPopup)

        styleFormLabel(defaultModeLabel, frame: NSRect(x: col2X, y: 276, width: fieldW, height: 16))
        defaultModePopup.frame = NSRect(x: col2X, y: 248, width: fieldW, height: 24)
        defaultModePopup.addItems(withTitles: ["drive", "background", "preview"])
        engineTabView.addSubview(defaultModeLabel)
        engineTabView.addSubview(defaultModePopup)

        styleFormLabel(plannerUrlLabel, frame: NSRect(x: col1X, y: 214, width: leftW, height: 16))
        styleTextField(plannerUrlField, frame: NSRect(x: col1X, y: 188, width: leftW, height: 24))
        engineTabView.addSubview(plannerUrlLabel)
        engineTabView.addSubview(plannerUrlField)

        styleFormLabel(plannerModelLabel, frame: NSRect(x: col2X, y: 214, width: fieldW, height: 16))
        styleTextField(plannerModelField, frame: NSRect(x: col2X, y: 188, width: fieldW, height: 24))
        engineTabView.addSubview(plannerModelLabel)
        engineTabView.addSubview(plannerModelField)

        styleFormLabel(plannerKeyLabel, frame: NSRect(x: col1X, y: 152, width: w - 36, height: 16))
        styleTextField(plannerKeyField, frame: NSRect(x: col1X, y: 126, width: w - 36, height: 24))
        engineTabView.addSubview(plannerKeyLabel)
        engineTabView.addSubview(plannerKeyField)

        visionFallbackCheck.frame = NSRect(x: col1X, y: 90, width: w - 36, height: 20)
        visionFallbackCheck.font = NSFont.systemFont(ofSize: 12)
        engineTabView.addSubview(visionFallbackCheck)

        somGridCheck.frame = NSRect(x: col1X, y: 64, width: w - 36, height: 20)
        somGridCheck.font = NSFont.systemFont(ofSize: 12)
        engineTabView.addSubview(somGridCheck)

        warmPlannerButton.frame = NSRect(x: col1X, y: 18, width: 120, height: 28)
        warmPlannerButton.target = self
        warmPlannerButton.action = #selector(warmPlannerPressed)
        engineTabView.addSubview(warmPlannerButton)

        refreshAccountsButton.frame = NSRect(x: col1X + 130, y: 18, width: 132, height: 28)
        refreshAccountsButton.target = self
        refreshAccountsButton.action = #selector(refreshAccountsPressed)
        engineTabView.addSubview(refreshAccountsButton)

        engineSaveButton.frame = NSRect(x: w - 122, y: 18, width: 104, height: 28)
        engineSaveButton.target = self
        engineSaveButton.action = #selector(saveSettingsPressed)
        engineTabView.addSubview(engineSaveButton)
    }

    private func buildSystemTab() {
        let w = tabContentHost.bounds.width
        let x: CGFloat = 18

        hotkeyCheck.frame = NSRect(x: x, y: 274, width: w - 36, height: 20)
        hotkeyCheck.font = NSFont.systemFont(ofSize: 12)
        systemTabView.addSubview(hotkeyCheck)

        overlayGlowCheck.frame = NSRect(x: x, y: 248, width: w - 36, height: 20)
        overlayGlowCheck.font = NSFont.systemFont(ofSize: 12)
        systemTabView.addSubview(overlayGlowCheck)

        yieldMouseCheck.frame = NSRect(x: x, y: 222, width: w - 36, height: 20)
        yieldMouseCheck.font = NSFont.systemFont(ofSize: 12)
        systemTabView.addSubview(yieldMouseCheck)

        riskGuardCheck.frame = NSRect(x: x, y: 196, width: w - 36, height: 20)
        riskGuardCheck.font = NSFont.systemFont(ofSize: 12)
        systemTabView.addSubview(riskGuardCheck)

        blockSensitiveCheck.frame = NSRect(x: x, y: 170, width: w - 36, height: 20)
        blockSensitiveCheck.font = NSFont.systemFont(ofSize: 12)
        systemTabView.addSubview(blockSensitiveCheck)

        styleFormLabel(historyTitleLabel, frame: NSRect(x: x, y: 144, width: w - 36, height: 16))
        systemTabView.addSubview(historyTitleLabel)

        historyScroll.frame = NSRect(x: x, y: 58, width: w - 36, height: 82)
        historyScroll.hasVerticalScroller = true
        historyScroll.borderType = .noBorder
        historyScroll.drawsBackground = true
        historyScroll.backgroundColor = NSColor.black.withAlphaComponent(0.24)
        historyScroll.wantsLayer = true
        historyScroll.layer?.cornerRadius = 8
        historyScroll.layer?.borderWidth = 0.8
        historyScroll.layer?.borderColor = NSColor.white.withAlphaComponent(0.12).cgColor

        historyTextView.frame = historyScroll.bounds
        historyTextView.isEditable = false
        historyTextView.drawsBackground = false
        historyTextView.font = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)
        historyTextView.textColor = NSColor.white.withAlphaComponent(0.84)
        historyTextView.textContainerInset = NSSize(width: 8, height: 6)
        historyScroll.documentView = historyTextView
        systemTabView.addSubview(historyScroll)

        restartDaemonButton.frame = NSRect(x: x, y: 18, width: 128, height: 28)
        restartDaemonButton.target = self
        restartDaemonButton.action = #selector(restartDaemonPressed)
        systemTabView.addSubview(restartDaemonButton)

        openPrivacyButton.frame = NSRect(x: x + 138, y: 18, width: 152, height: 28)
        openPrivacyButton.target = self
        openPrivacyButton.action = #selector(openAccessibilitySettings)
        systemTabView.addSubview(openPrivacyButton)

        systemSaveButton.frame = NSRect(x: w - 122, y: 18, width: 104, height: 28)
        systemSaveButton.target = self
        systemSaveButton.action = #selector(saveSettingsPressed)
        systemTabView.addSubview(systemSaveButton)
    }

    // MARK: - Data Binding & Localization

    private func populateFieldsFromSettings() {
        switch settings.voiceEngine {
        case "local-whisper": voiceEnginePopup.selectItem(at: 1)
        case "openai-compatible": voiceEnginePopup.selectItem(at: 2)
        case "cloud-realtime": voiceEnginePopup.selectItem(at: 3)
        default: voiceEnginePopup.selectItem(at: 0)
        }

        if let idx = ["auto", "zh-CN", "en", "es", "ru"].firstIndex(of: settings.speechLanguage) {
            speechLangPopup.selectItem(at: idx)
        }
        speechUrlField.stringValue = settings.speechBaseUrl
        speechModelField.stringValue = settings.speechModel

        if let idx = ["qwen-omni", "gemini-live", "openai"].firstIndex(of: settings.realtimeProvider) {
            realtimeProviderPopup.selectItem(at: idx)
        }
        realtimeModelField.stringValue = settings.realtimeModel
        realtimeVoiceField.stringValue = settings.realtimeVoice
        realtimeAudioCheck.state = settings.realtimeAudioOutput ? .on : .off

        if let idx = ["auto", "claude-cli", "codex-cli", "gemini-cli", "antigravity-cli", "openai-compatible"].firstIndex(of: settings.plannerProvider) {
            plannerProviderPopup.selectItem(at: idx)
        }
        if let idx = ["drive", "background", "preview"].firstIndex(of: settings.defaultMode) {
            defaultModePopup.selectItem(at: idx)
            quickModePopup.selectItem(at: idx)
        }
        plannerUrlField.stringValue = settings.plannerBaseUrl
        plannerModelField.stringValue = settings.plannerModel
        visionFallbackCheck.state = settings.enableVisionFallback ? .on : .off
        somGridCheck.state = settings.enableSomGrid ? .on : .off

        hotkeyCheck.state = settings.globalHotkeyEnabled ? .on : .off
        overlayGlowCheck.state = settings.overlayEnabled ? .on : .off
        yieldMouseCheck.state = settings.yieldOnMouseMove ? .on : .off
        riskGuardCheck.state = settings.interactiveApproval ? .on : .off
        blockSensitiveCheck.state = settings.blockSensitiveActions ? .on : .off

        updateKeyFieldPlaceholders()
    }

    private func updateKeyFieldPlaceholders() {
        plannerKeyField.placeholderString = StandaloneKeychain.load(.plannerApiKey) != nil
            ? strings.keyPlaceholderSaved : strings.keyPlaceholderEmpty
        speechKeyField.placeholderString = StandaloneKeychain.load(.speechApiKey) != nil
            ? strings.keyPlaceholderSaved : strings.keyPlaceholderEmpty
        realtimeKeyField.placeholderString = StandaloneKeychain.load(.realtimeApiKey) != nil
            ? strings.keyPlaceholderSaved : strings.keyPlaceholderEmpty
    }

    private func applyLocalizedCopy() {
        strings = StandaloneStrings(locale: settings.locale)
        subtitleLabel.stringValue = strings.appSubtitle
        localeToggleButton.setStyledTitle(strings.isZh ? "EN" : "中文")

        setSkyGlideActive(isSkyGlideActive)
        quickCommandInput.placeholderString = strings.quickCommandPlaceholder
        quickRunButton.setStyledTitle(strings.runButton, accent: AuroraPalette.cyan.nsColor)
        quickStopButton.setStyledTitle(strings.stopButton, accent: AuroraPalette.coral.nsColor)

        tabSegment.setLabel(strings.tabVoice, forSegment: 0)
        tabSegment.setLabel(strings.tabEngine, forSegment: 1)
        tabSegment.setLabel(strings.tabSystem, forSegment: 2)

        voiceEngineLabel.stringValue = strings.voiceEngineLabel
        speechLangLabel.stringValue = strings.speechLanguageLabel
        speechUrlLabel.stringValue = strings.speechBaseUrlLabel
        speechModelLabel.stringValue = strings.speechModelLabel
        speechKeyLabel.stringValue = strings.speechApiKeyLabel
        realtimeProviderLabel.stringValue = strings.realtimeProviderLabel
        realtimeModelLabel.stringValue = strings.realtimeModelLabel
        realtimeVoiceLabel.stringValue = strings.realtimeVoiceLabel
        realtimeKeyLabel.stringValue = strings.realtimeApiKeyLabel
        realtimeAudioCheck.title = strings.realtimeAudioOutLabel
        testOverlayButton.setStyledTitle(strings.testOverlayButton)
        voiceSaveButton.setStyledTitle(strings.saveApplyButton, accent: AuroraPalette.cyan.nsColor)

        plannerProviderLabel.stringValue = strings.plannerProviderLabel
        defaultModeLabel.stringValue = strings.defaultModeLabel
        plannerUrlLabel.stringValue = strings.plannerBaseUrlLabel
        plannerModelLabel.stringValue = strings.plannerModelLabel
        plannerKeyLabel.stringValue = strings.plannerApiKeyLabel
        visionFallbackCheck.title = strings.visionFallbackLabel
        somGridCheck.title = strings.somGridLabel
        warmPlannerButton.setStyledTitle(strings.warmPlannerButton)
        refreshAccountsButton.setStyledTitle(strings.refreshAccountsButton)
        engineSaveButton.setStyledTitle(strings.saveApplyButton, accent: AuroraPalette.cyan.nsColor)

        hotkeyCheck.title = strings.hotkeyLabel
        overlayGlowCheck.title = strings.overlayGlowLabel
        yieldMouseCheck.title = strings.yieldMouseLabel
        riskGuardCheck.title = strings.riskGuardLabel
        blockSensitiveCheck.title = strings.blockSensitiveLabel
        historyTitleLabel.stringValue = strings.recentRunsTitle
        restartDaemonButton.setStyledTitle(strings.restartDaemonButton)
        openPrivacyButton.setStyledTitle(strings.openSettingsButton)
        systemSaveButton.setStyledTitle(strings.saveApplyButton, accent: AuroraPalette.cyan.nsColor)

        updateKeyFieldPlaceholders()
        refreshPermissionPills()
        refreshStatusPills()
    }

    private func refreshPermissionPills() {
        let axOk = fullStatus?.accessibilityTrusted ?? AXIsProcessTrusted()
        axPill.configure(
            text: axOk ? strings.axTrusted : strings.axMissing,
            color: axOk ? AuroraPalette.emerald.nsColor : AuroraPalette.amber.nsColor
        )
        let screenOk = fullStatus?.screenRecordingGranted ?? CGPreflightScreenCaptureAccess()
        screenPill.configure(
            text: screenOk ? strings.screenOk : strings.screenMissing,
            color: screenOk ? AuroraPalette.emerald.nsColor : AuroraPalette.amber.nsColor
        )
    }

    private func refreshStatusPills() {
        switch daemonState {
        case .running(let port, _):
            daemonPill.configure(text: "\(strings.daemonReady) :\(port)", color: AuroraPalette.emerald.nsColor)
        case .starting:
            daemonPill.configure(text: strings.daemonStarting, color: AuroraPalette.cyan.nsColor)
        case .stopped, .failed:
            daemonPill.configure(text: strings.daemonError, color: AuroraPalette.rose.nsColor)
        }

        if let st = fullStatus {
            let label = st.plannerModel.isEmpty ? st.plannerProvider : "\(st.plannerProvider) · \(st.plannerModel)"
            plannerPill.configure(
                text: label,
                color: st.plannerReady ? AuroraPalette.sky.nsColor : AuroraPalette.amber.nsColor
            )
        } else {
            plannerPill.configure(text: "\(strings.plannerLabel): \(settings.plannerProvider)", color: AuroraPalette.slate.nsColor)
        }
    }

    private func selectTab(_ index: Int) {
        tabSegment.selectedSegment = index
        voiceTabView.isHidden = (index != 0)
        engineTabView.isHidden = (index != 1)
        systemTabView.isHidden = (index != 2)
    }

    // MARK: - Actions

    @objc private func tabChanged() {
        selectTab(tabSegment.selectedSegment)
    }

    @objc private func selectEngineTab() {
        selectTab(1)
    }

    @objc private func toggleLocalePressed() {
        settings.locale = strings.isZh ? "en" : "zh-CN"
        applyLocalizedCopy()
        onLocaleChanged?(settings.locale)
    }

    @objc private func toggleSkyGlidePressed() {
        onToggleSkyGlideMode?()
    }

    @objc private func runQuickCommandPressed() {
        let text = quickCommandInput.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let selectedApp = (targetAppPopup.selectedItem?.representedObject as? String)
        let appArg = (selectedApp?.isEmpty == false) ? selectedApp : nil
        let modeIdx = quickModePopup.indexOfSelectedItem
        let mode = ["drive", "background", "preview"][max(0, min(2, modeIdx))]
        quickCommandInput.stringValue = ""
        onRunQuickCommand?(text, appArg, mode)
    }

    @objc private func emergencyStopPressed() {
        onEmergencyStop?()
    }

    @objc private func saveSettingsPressed() {
        let engines = ["apple", "local-whisper", "openai-compatible", "cloud-realtime"]
        settings.voiceEngine = engines[max(0, min(engines.count - 1, voiceEnginePopup.indexOfSelectedItem))]
        let langs = ["auto", "zh-CN", "en", "es", "ru"]
        settings.speechLanguage = langs[max(0, min(langs.count - 1, speechLangPopup.indexOfSelectedItem))]
        settings.speechBaseUrl = speechUrlField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.speechModel = speechModelField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)

        let rtProviders = ["qwen-omni", "gemini-live", "openai"]
        settings.realtimeProvider = rtProviders[max(0, min(rtProviders.count - 1, realtimeProviderPopup.indexOfSelectedItem))]
        settings.realtimeModel = realtimeModelField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.realtimeVoice = realtimeVoiceField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.realtimeAudioOutput = (realtimeAudioCheck.state == .on)

        let planners = ["auto", "claude-cli", "codex-cli", "gemini-cli", "antigravity-cli", "openai-compatible"]
        settings.plannerProvider = planners[max(0, min(planners.count - 1, plannerProviderPopup.indexOfSelectedItem))]
        let modes = ["drive", "background", "preview"]
        settings.defaultMode = modes[max(0, min(modes.count - 1, defaultModePopup.indexOfSelectedItem))]
        settings.plannerBaseUrl = plannerUrlField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.plannerModel = plannerModelField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.enableVisionFallback = (visionFallbackCheck.state == .on)
        settings.enableSomGrid = (somGridCheck.state == .on)

        settings.globalHotkeyEnabled = (hotkeyCheck.state == .on)
        settings.overlayEnabled = (overlayGlowCheck.state == .on)
        settings.yieldOnMouseMove = (yieldMouseCheck.state == .on)
        settings.interactiveApproval = (riskGuardCheck.state == .on)
        settings.blockSensitiveActions = (blockSensitiveCheck.state == .on)

        var secrets: [StandaloneSecretKey: String?] = [:]
        let pKey = plannerKeyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if !pKey.isEmpty {
            StandaloneKeychain.save(pKey, for: .plannerApiKey)
            secrets[.plannerApiKey] = pKey
            plannerKeyField.stringValue = ""
        }
        let sKey = speechKeyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if !sKey.isEmpty {
            StandaloneKeychain.save(sKey, for: .speechApiKey)
            secrets[.speechApiKey] = sKey
            speechKeyField.stringValue = ""
        }
        let rKey = realtimeKeyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if !rKey.isEmpty {
            StandaloneKeychain.save(rKey, for: .realtimeApiKey)
            secrets[.realtimeApiKey] = rKey
            realtimeKeyField.stringValue = ""
        }

        updateKeyFieldPlaceholders()
        onSaveSettings?(settings, secrets)
        showFeedback(strings.savedToast)
    }

    @objc private func warmPlannerPressed() {
        onWarmPlanner?()
    }

    @objc private func refreshAccountsPressed() {
        onRefreshAccounts?()
    }

    @objc private func testOverlayPressed() {
        onTestOverlay?()
    }

    @objc private func restartDaemonPressed() {
        onRestartDaemon?()
    }

    @objc private func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc private func openScreenRecordingSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if control === quickCommandInput && commandSelector == #selector(NSResponder.insertNewline(_:)) {
            runQuickCommandPressed()
            return true
        }
        return false
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        // Hide to menu bar instead of terminating so global hotkey & SkyGlide Mode stay alive.
        sender.orderOut(nil)
        return false
    }
}
