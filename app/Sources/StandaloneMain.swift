import AppKit
import Darwin
import Foundation

@MainActor
final class SkyGlideStandaloneAppDelegate: NSObject, NSApplicationDelegate {
    private var settings: StandaloneSettings
    private var strings: StandaloneStrings
    private let daemonManager = DaemonManager()
    private var overlayClient: OverlayClient
    private let controlClient: StandaloneControlClient

    private let windowGlowOverlay: WindowGlowOverlayController
    private let pointerOverlay: PointerOverlayController
    private var statusHud: StatusHudPanelController!
    private var approvalHud: ApprovalHudPanelController!
    private var voicePanel: VoicePanelController
    private var stopMonitor: GlobalStopMonitor?
    private var hotkeyMonitor: GlobalHotkeyMonitor?
    private var mainWindow: SkyGlideMainWindowController!

    private var statusItem: NSStatusItem?
    private var toggleModeMenuItem: NSMenuItem?
    private var openWindowMenuItem: NSMenuItem?
    private var stopMenuItem: NSMenuItem?
    private var quitMenuItem: NSMenuItem?

    private var sigTermSource: DispatchSourceSignal?
    private var sigIntSource: DispatchSourceSignal?
    private var isQuitting = false

    override init() {
        let loaded = StandaloneConfigStore.load()
        self.settings = loaded
        self.strings = StandaloneStrings(locale: loaded.locale)

        let initialPort = daemonManager.port
        let initialToken = daemonManager.controlToken
        let apiClient = OverlayClient(port: initialPort, controlToken: initialToken)
        self.overlayClient = apiClient
        self.controlClient = StandaloneControlClient(port: initialPort, controlToken: initialToken)

        self.windowGlowOverlay = WindowGlowOverlayController(locale: loaded.locale)
        self.pointerOverlay = PointerOverlayController()
        self.voicePanel = VoicePanelController(client: apiClient, locale: loaded.locale)
        super.init()
        // Resolve the current client at action time. Restart rotates the control token.
        self.statusHud = StatusHudPanelController(locale: settings.locale) { [weak self] in
            guard let client = self?.overlayClient else { return }
            Task { await client.stop(reason: "HUD Stop button clicked") }
        }
        self.approvalHud = ApprovalHudPanelController(locale: settings.locale) { [weak self] approvalId, decision in
            guard let client = self?.overlayClient else { return }
            Task { await client.respondApproval(approvalId: approvalId, decision: decision) }
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        setupApplicationMenu()
        setupStatusBarItem()
        installSignalHandlers()

        mainWindow = SkyGlideMainWindowController(settings: settings)
        wireMainWindowCallbacks()
        wireVoicePanelCallbacks()

        // Global Esc×2 emergency stop
        let monitor = GlobalStopMonitor { [weak self] in
            guard let self else { return }
            self.statusHud.showStoppedToast(reason: "Esc×2")
            let client = self.overlayClient
            Task { await client.stop(reason: "global double-Esc emergency stop") }
        }
        monitor.start()
        self.stopMonitor = monitor

        // Global ⌥ Space hotkey to toggle SkyGlide Mode from any macOS app
        let hotkey = GlobalHotkeyMonitor { [weak self] in
            self?.toggleSkyGlideMode()
        }
        if settings.globalHotkeyEnabled {
            hotkey.start()
        }
        self.hotkeyMonitor = hotkey

        // Start embedded skyglide-daemon
        daemonManager.onStateChanged = { [weak self] state in
            guard let self else { return }
            self.mainWindow.updateDaemonState(state)
            if case .running(let port, _) = state {
                self.reconnectClients(port: port, token: self.daemonManager.controlToken)
            } else if case .failed(let msg) = state {
                self.mainWindow.showFeedback(msg, isError: true)
            }
        }
        daemonManager.start(settings: settings)

        mainWindow.showAndFocus()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        mainWindow.showAndFocus()
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        cleanupAndShutdown()
    }

    // MARK: - Wiring

    private func wireVoicePanelCallbacks() {
        voicePanel.onVisibilityChanged = { [weak self] visible in
            guard let self else { return }
            self.mainWindow?.setSkyGlideActive(visible)
            self.updateStatusBarAppearance(active: visible)
        }
    }

    private func wireMainWindowCallbacks() {
        mainWindow.onToggleSkyGlideMode = { [weak self] in
            self?.toggleSkyGlideMode()
        }
        mainWindow.onRunQuickCommand = { [weak self] text, app, mode in
            guard let self else { return }
            let client = self.overlayClient
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.mainWindow.showFeedback(self.strings.isZh ? "正在执行: \(text)" : "Running: \(text)")
                do {
                    let res = try await client.dispatchVoice(text: text, app: app, mode: mode)
                    let ms = res.telemetry?.totalMs.map { " · \($0)ms" } ?? ""
                    let ok = res.status == "ok" || res.status == "preview"
                    let label = ok ? res.telemetry?.completion ?? res.status ?? "unknown" : res.status ?? "unknown"
                    let detail = ok || label == "draft" ? res.summary : res.reason
                    let summary = "[\(label)] " + (detail ?? "")
                    self.mainWindow.showFeedback("\(summary)\(ms)", isError: !ok && label != "draft")
                    await self.refreshDashboardData()
                } catch {
                    self.mainWindow.showFeedback(error.localizedDescription, isError: true)
                }
            }
        }
        mainWindow.onEmergencyStop = { [weak self] in
            guard let self else { return }
            self.statusHud.showStoppedToast(reason: "Stop")
            let client = self.overlayClient
            Task { await client.stop(reason: "Standalone client Stop button") }
        }
        mainWindow.onSaveSettings = { [weak self] newSettings, secrets in
            guard let self else { return }
            self.settings = newSettings
            StandaloneConfigStore.save(newSettings)
            if newSettings.globalHotkeyEnabled {
                self.hotkeyMonitor?.start()
            } else {
                self.hotkeyMonitor?.stop()
            }
            self.windowGlowOverlay.setVisible(newSettings.overlayEnabled)
            self.pointerOverlay.setVisible(newSettings.overlayEnabled)
            self.statusHud.setVisible(newSettings.overlayEnabled)
            self.approvalHud.setVisible(newSettings.overlayEnabled)

            let ctrl = self.controlClient
            Task { @MainActor [weak self] in
                _ = await ctrl.applySettings(newSettings, secrets: secrets)
                await self?.refreshDashboardData()
            }
        }
        mainWindow.onLocaleChanged = { [weak self] newLocale in
            guard let self else { return }
            self.settings.locale = newLocale
            self.strings = StandaloneStrings(locale: newLocale)
            StandaloneConfigStore.save(self.settings)
            self.windowGlowOverlay.setLocale(newLocale)
            self.statusHud.setLocale(newLocale)
            self.approvalHud.setLocale(newLocale)
            self.voicePanel.setLocale(newLocale)
            self.updateStatusBarAppearance(active: self.voicePanel.isPanelOpen)
        }
        mainWindow.onWarmPlanner = { [weak self] in
            guard let self else { return }
            let ctrl = self.controlClient
            Task { @MainActor [weak self] in
                let ok = await ctrl.warmPlanner()
                self?.mainWindow.showFeedback(
                    ok
                        ? (self?.strings.isZh == true ? "规划器预热已触发" : "Planner warm-up triggered")
                        : (self?.strings.isZh == true ? "规划器预热失败" : "Planner warm-up failed"),
                    isError: !ok
                )
                await self?.refreshDashboardData()
            }
        }
        mainWindow.onRefreshAccounts = { [weak self] in
            guard let self else { return }
            let ctrl = self.controlClient
            Task { @MainActor [weak self] in
                let ok = await ctrl.refreshAccounts()
                self?.mainWindow.showFeedback(
                    ok
                        ? (self?.strings.isZh == true ? "本地 CLI 账号已刷新" : "Local CLI accounts refreshed")
                        : (self?.strings.isZh == true ? "刷新账号失败" : "Failed to refresh accounts"),
                    isError: !ok
                )
                await self?.refreshDashboardData()
            }
        }
        mainWindow.onTestOverlay = { [weak self] in
            guard let self else { return }
            let ctrl = self.controlClient
            Task { _ = await ctrl.triggerOverlayTest() }
        }
        mainWindow.onRestartDaemon = { [weak self] in
            guard let self else { return }
            self.mainWindow.showFeedback(self.strings.isZh ? "正在重启守护进程…" : "Restarting daemon…")
            self.daemonManager.start(settings: self.settings)
        }
        mainWindow.onRequestRefreshData = { [weak self] in
            Task { @MainActor [weak self] in
                await self?.refreshDashboardData()
            }
        }
    }

    private func reconnectClients(port: Int, token: String) {
        let oldClient = overlayClient
        Task { await oldClient.stopEventStream() }

        let newClient = OverlayClient(port: port, controlToken: token)
        self.overlayClient = newClient

        // Recreate voicePanel bound to the fresh OverlayClient if port/token changed
        let wasOpen = voicePanel.isPanelOpen
        voicePanel.shutdown()
        voicePanel = VoicePanelController(client: newClient, locale: settings.locale)
        wireVoicePanelCallbacks()
        if wasOpen {
            voicePanel.show()
        }

        Task { [weak self] in
            guard let self else { return }
            await self.controlClient.updateConnection(port: port, controlToken: token)
            await newClient.startEventStream(
                onHint: { [weak self] hint in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        self.windowGlowOverlay.handle(hint: hint)
                        self.pointerOverlay.handle(hint: hint)
                        self.statusHud.handle(hint: hint)
                        self.approvalHud.handle(hint: hint)
                        self.voicePanel.handle(hint: hint)
                    }
                },
                onConfigUpdated: { [weak self] cfg in
                    Task { @MainActor [weak self] in
                        self?.voicePanel.applyDaemonConfig(cfg)
                    }
                },
                onRunEvent: { [weak self] runEvent in
                    Task { @MainActor [weak self] in
                        self?.voicePanel.handle(runEvent: runEvent)
                        if case .runFinished = runEvent {
                            await self?.refreshDashboardData()
                        }
                    }
                },
                onConnectionChanged: { [weak self] connected in
                    if connected {
                        Task { @MainActor [weak self] in
                            self?.voicePanel.preloadDaemonConfig()
                            await self?.refreshDashboardData()
                        }
                    }
                }
            )
        }
    }

    private func refreshDashboardData() async {
        let status = await controlClient.fetchFullStatus()
        let apps = await overlayClient.fetchApps()
        let history = await controlClient.fetchHistory(limit: 8)
        mainWindow.updateFullStatus(status)
        mainWindow.updateRunningApps(apps)
        mainWindow.updateHistory(history)
    }

    // MARK: - SkyGlide Mode Control

    @objc private func toggleSkyGlideMode() {
        voicePanel.toggle()
        let active = voicePanel.isPanelOpen
        mainWindow.setSkyGlideActive(active)
        updateStatusBarAppearance(active: active)
    }

    // MARK: - Menu Bar & System Menu

    private func setupStatusBarItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let btn = item.button {
            let cfg = NSImage.SymbolConfiguration(pointSize: 14, weight: .semibold)
            btn.image = NSImage(systemSymbolName: "paperplane.circle.fill", accessibilityDescription: "SkyGlide")?
                .withSymbolConfiguration(cfg)
            btn.image?.isTemplate = true
        }

        let menu = NSMenu()
        let toggleItem = NSMenuItem(title: strings.menuEnter, action: #selector(toggleSkyGlideMode), keyEquivalent: "")
        toggleItem.target = self
        menu.addItem(toggleItem)

        let openItem = NSMenuItem(title: strings.menuOpenWindow, action: #selector(openMainWindowFromMenu), keyEquivalent: "")
        openItem.target = self
        menu.addItem(openItem)

        menu.addItem(.separator())

        let stopItem = NSMenuItem(title: strings.menuEmergencyStop, action: #selector(emergencyStopFromMenu), keyEquivalent: "")
        stopItem.target = self
        menu.addItem(stopItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: strings.menuQuit, action: #selector(quitFromMenu), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        item.menu = menu
        self.statusItem = item
        self.toggleModeMenuItem = toggleItem
        self.openWindowMenuItem = openItem
        self.stopMenuItem = stopItem
        self.quitMenuItem = quitItem
    }

    private func updateStatusBarAppearance(active: Bool) {
        toggleModeMenuItem?.title = active ? strings.menuExit : strings.menuEnter
        openWindowMenuItem?.title = strings.menuOpenWindow
        stopMenuItem?.title = strings.menuEmergencyStop
        quitMenuItem?.title = strings.menuQuit

        if let btn = statusItem?.button {
            let symbol = active ? "waveform.circle.fill" : "paperplane.circle.fill"
            let cfg = NSImage.SymbolConfiguration(pointSize: 14, weight: .semibold)
            btn.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "SkyGlide")?
                .withSymbolConfiguration(cfg)
            btn.image?.isTemplate = !active
            btn.contentTintColor = active ? AuroraPalette.cyan.nsColor : nil
        }
    }

    private func setupApplicationMenu() {
        let mainMenu = NSMenu()

        let appMenuItem = NSMenuItem()
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "About SkyGlide", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        let toggleItem = NSMenuItem(title: "Toggle SkyGlide Mode", action: #selector(toggleSkyGlideMode), keyEquivalent: "k")
        toggleItem.target = self
        appMenu.addItem(toggleItem)
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Hide SkyGlide", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        appMenu.addItem(withTitle: "Quit SkyGlide", action: #selector(quitFromMenu), keyEquivalent: "q")
        appMenuItem.submenu = appMenu
        mainMenu.addItem(appMenuItem)

        // Standard Edit menu so Cmd+C / Cmd+V / Cmd+A work in all text & API key fields
        let editMenuItem = NSMenuItem()
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenuItem.submenu = editMenu
        mainMenu.addItem(editMenuItem)

        NSApp.mainMenu = mainMenu
    }

    @objc private func openMainWindowFromMenu() {
        mainWindow.showAndFocus()
    }

    @objc private func emergencyStopFromMenu() {
        statusHud.showStoppedToast(reason: "Stop")
        let client = overlayClient
        Task { await client.stop(reason: "Menu bar emergency stop") }
    }

    @objc private func quitFromMenu() {
        gracefulQuit()
    }

    // MARK: - Signal Handling & Clean Shutdown

    private func installSignalHandlers() {
        signal(SIGTERM, SIG_IGN)
        let term = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        term.setEventHandler { [weak self] in self?.gracefulQuit() }
        term.resume()
        self.sigTermSource = term

        signal(SIGINT, SIG_IGN)
        let intr = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
        intr.setEventHandler { [weak self] in self?.gracefulQuit() }
        intr.resume()
        self.sigIntSource = intr
    }

    private func cleanupAndShutdown() {
        hotkeyMonitor?.stop()
        stopMonitor?.stop()
        voicePanel.shutdown()
        approvalHud.hideImmediately()
        statusHud.hideImmediately()
        windowGlowOverlay.cleanup()
        pointerOverlay.cleanup()
        daemonManager.stop()
        let client = overlayClient
        Task { await client.stopEventStream() }
    }

    private func gracefulQuit() {
        guard !isQuitting else { return }
        isQuitting = true
        cleanupAndShutdown()
        NSApp.terminate(nil)
    }
}

@main
struct SkyGlideStandaloneEntry {
    @MainActor
    static func main() {
        if CommandLine.arguments.dropFirst().first == "--check-engine" {
            // CLI-only smoke test for the installed bundle, without opening UI or reading keys.
            let manager = DaemonManager()
            manager.start(settings: StandaloneSettings(), diagnostic: true)
            let deadline = Date().addingTimeInterval(12)
            while manager.state == .starting && Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            }
            let result = manager.state
            manager.stop()
            guard case .running(let port, let version) = result else {
                fputs("SkyGlide engine check failed: \(result)\n", stderr)
                exit(1)
            }
            print("SkyGlide \(version) standalone engine OK on :\(port) (stopped)")
            return
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let delegate = SkyGlideStandaloneAppDelegate()
        app.delegate = delegate
        app.run()
    }
}
