import AppKit
import Darwin
import Foundation

private struct StdinCommand: Decodable, Sendable {
    let cmd: String
    let visible: Bool?
    let locale: String?
}

@MainActor
final class SkyGlideOverlayAppDelegate: NSObject, NSApplicationDelegate {
    private let client: OverlayClient
    private let windowGlowOverlay: WindowGlowOverlayController
    private let pointerOverlay: PointerOverlayController
    private let statusHud: StatusHudPanelController
    private let approvalHud: ApprovalHudPanelController
    private let voicePanel: VoicePanelController
    private var stopMonitor: GlobalStopMonitor?
    private var sigTermSource: DispatchSourceSignal?
    private var sigIntSource: DispatchSourceSignal?
    private var parentWatchTimer: DispatchSourceTimer?
    private var stdinThread: Thread?
    private let watchParent: Bool
    private let parentPid: Int32?
    private var isQuitting = false

    init(port: Int, token: String, locale: String, watchParent: Bool, parentPid: Int32?) {
        self.watchParent = watchParent
        self.parentPid = parentPid
        let apiClient = OverlayClient(port: port, controlToken: token)
        self.client = apiClient
        self.windowGlowOverlay = WindowGlowOverlayController(locale: locale)
        self.pointerOverlay = PointerOverlayController()
        self.statusHud = StatusHudPanelController(locale: locale) {
            Task {
                await apiClient.stop(reason: "HUD Stop button clicked")
            }
        }
        self.approvalHud = ApprovalHudPanelController(locale: locale) { approvalId, decision in
            Task {
                await apiClient.respondApproval(approvalId: approvalId, decision: decision)
            }
        }
        self.voicePanel = VoicePanelController(client: apiClient, locale: locale)
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        installSignalHandlers()

        let monitor = GlobalStopMonitor { [weak self] in
            guard let self else { return }
            self.statusHud.showStoppedToast(reason: "Esc×2")
            Task {
                await self.client.stop(reason: "global double-Esc emergency stop")
            }
        }
        monitor.start()
        self.stopMonitor = monitor

        let apiClient = client
        Task { [weak self] in
            await apiClient.startEventStream(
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
                    }
                },
                onConnectionChanged: { [weak self] connected in
                    let state = connected ? "connected" : "disconnected"
                    fputs("[skyglide-overlay] SSE \(state)\n", stderr)
                    fflush(stderr)
                    if connected {
                        Task { @MainActor [weak self] in
                            self?.voicePanel.preloadDaemonConfig()
                        }
                    }
                }
            )
        }

        startStdinLoop()
        if watchParent {
            startParentWatchdog()
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        parentWatchTimer?.cancel()
        parentWatchTimer = nil
        stopMonitor?.stop()
        voicePanel.shutdown()
        let apiClient = client
        Task {
            await apiClient.stopEventStream()
        }
    }

    private func installSignalHandlers() {
        signal(SIGTERM, SIG_IGN)
        let term = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        term.setEventHandler { [weak self] in
            self?.gracefulQuit()
        }
        term.resume()
        self.sigTermSource = term

        signal(SIGINT, SIG_IGN)
        let intr = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
        intr.setEventHandler { [weak self] in
            self?.gracefulQuit()
        }
        intr.resume()
        self.sigIntSource = intr
    }

    private func startStdinLoop() {
        let shouldWatchParent = self.watchParent
        let thread = Thread { [weak self] in
            while let line = readLine(strippingNewline: true) {
                let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty, let data = trimmed.data(using: .utf8) else { continue }
                if let command = try? JSONDecoder().decode(StdinCommand.self, from: data) {
                    Task { @MainActor [weak self] in
                        self?.handleStdinCommand(command)
                    }
                }
            }
            if shouldWatchParent {
                fputs("[skyglide-overlay] parent stdin closed (EOF); exiting\n", stderr)
                fflush(stderr)
                Task { @MainActor [weak self] in
                    self?.gracefulQuit()
                }
            }
            // When SKYGLIDE_WATCH_PARENT is unset (standalone testing), stdin EOF
            // does not force exit; explicit `quit` command or SIGTERM terminates cleanly.
        }
        thread.name = "skyglide-overlay-stdin"
        thread.start()
        self.stdinThread = thread
    }

    private func startParentWatchdog() {
        let expectedParentPid = self.parentPid
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(
            deadline: .now() + .seconds(1),
            repeating: .seconds(1),
            leeway: .milliseconds(100)
        )
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            var parentDead = (getppid() <= 1)
            if !parentDead, let ppid = expectedParentPid, ppid > 1 {
                if kill(ppid, 0) == -1 && errno == ESRCH {
                    parentDead = true
                }
            }
            if parentDead {
                fputs("[skyglide-overlay] parent process exited; terminating\n", stderr)
                fflush(stderr)
                self.gracefulQuit()
            }
        }
        timer.resume()
        self.parentWatchTimer = timer
    }

    private func handleStdinCommand(_ command: StdinCommand) {
        switch command.cmd {
        case "show_voice":
            voicePanel.show()
        case "hide_voice":
            voicePanel.hide()
        case "toggle_voice":
            voicePanel.toggle()
        case "set_visible":
            let visible = command.visible ?? true
            windowGlowOverlay.setVisible(visible)
            pointerOverlay.setVisible(visible)
            statusHud.setVisible(visible)
            approvalHud.setVisible(visible)
        case "set_locale":
            if let loc = command.locale, !loc.isEmpty {
                windowGlowOverlay.setLocale(loc)
                statusHud.setLocale(loc)
                approvalHud.setLocale(loc)
                voicePanel.setLocale(loc)
            }
        case "quit":
            gracefulQuit()
        default:
            break
        }
    }

    private func gracefulQuit() {
        guard !isQuitting else { return }
        isQuitting = true
        parentWatchTimer?.cancel()
        parentWatchTimer = nil
        stopMonitor?.stop()
        voicePanel.shutdown()
        approvalHud.hideImmediately()
        statusHud.hideImmediately()
        windowGlowOverlay.cleanup()
        pointerOverlay.cleanup()
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + .seconds(1)) {
            _exit(0)
        }
        Task {
            await client.stopEventStream()
            await MainActor.run {
                NSApp.terminate(nil)
            }
        }
    }
}

let env = ProcessInfo.processInfo.environment
let port = Int(env["SKYGLIDE_PORT"] ?? "") ?? 17420
let token = env["SKYGLIDE_CONTROL_TOKEN"] ?? ""
let locale = env["SKYGLIDE_LOCALE"] ?? Locale.current.identifier
let watchParentRaw = (env["SKYGLIDE_WATCH_PARENT"] ?? "")
    .trimmingCharacters(in: .whitespacesAndNewlines)
    .lowercased()
let watchParent = (watchParentRaw == "1" || watchParentRaw == "true" || watchParentRaw == "yes")
let parentPid: Int32? = {
    guard
        let raw = env["SKYGLIDE_PARENT_PID"],
        let parsed = Int32(raw.trimmingCharacters(in: .whitespacesAndNewlines)),
        parsed > 1
    else {
        return nil
    }
    return parsed
}()

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = SkyGlideOverlayAppDelegate(
    port: port,
    token: token,
    locale: locale,
    watchParent: watchParent,
    parentPid: parentPid
)
app.delegate = delegate
app.run()
