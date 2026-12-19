import AppKit
import Foundation

@MainActor
final class GlobalStopMonitor {
    private var globalMonitor: Any?
    private var localMonitor: Any?
    private var lastEscapeTime: TimeInterval = 0
    private let doublePressThreshold: TimeInterval = 0.45
    private let onEmergencyStop: @MainActor () -> Void

    init(onEmergencyStop: @escaping @MainActor () -> Void) {
        self.onEmergencyStop = onEmergencyStop
    }

    func start() {
        stop()

        globalMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard event.keyCode == 53, !event.isARepeat else { return }
            let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
            guard mods.isEmpty else { return }
            Task { @MainActor [weak self] in
                self?.recordEscapePress()
            }
        }

        localMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            if event.keyCode == 53, !event.isARepeat {
                let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
                if mods.isEmpty {
                    self?.recordEscapePress()
                }
            }
            return event
        }
    }

    func stop() {
        if let globalMonitor {
            NSEvent.removeMonitor(globalMonitor)
            self.globalMonitor = nil
        }
        if let localMonitor {
            NSEvent.removeMonitor(localMonitor)
            self.localMonitor = nil
        }
    }

    private func recordEscapePress() {
        let now = ProcessInfo.processInfo.systemUptime
        if lastEscapeTime > 0 && (now - lastEscapeTime) <= doublePressThreshold {
            lastEscapeTime = 0
            onEmergencyStop()
        } else {
            lastEscapeTime = now
        }
    }
}
