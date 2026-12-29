import Network
import SwiftUI

/// Only the encrypted core retains credentials and decides whether an automatic run is due.
struct SyncSchedule: Equatable {
    var epoch: Int
    var active: Bool
    var configured: Bool
    var automatic: Bool
    var online: Bool
    var busy: Bool
    var mutation: Int

    var operation: String? {
        guard active && configured else { return nil }
        if busy { return "status" }
        return automatic && online ? "tick" : nil
    }
}

@MainActor
private final class Connectivity: ObservableObject {
    @Published private(set) var online = false
    private var monitor: NWPathMonitor?

    func watch(_ enabled: Bool) {
        if !enabled {
            monitor?.cancel()
            monitor = nil
            online = false
            return
        }
        guard monitor == nil else { return }
        let path = NWPathMonitor()
        monitor = path
        path.pathUpdateHandler = { [weak self, weak path] current in
            let available = current.status == .satisfied
            Task { @MainActor [weak self, weak path] in
                guard let self, let path, self.monitor === path else { return }
                self.online = available
            }
        }
        path.start(queue: DispatchQueue(label: "SuiLeaf.connectivity"))
    }
}

/// The scene owns exactly one coordinator. Foreground transitions and network changes
/// restart the task. The Rust service serializes mutations and runs transport separately.
@MainActor
struct SyncCoordinator: View {
    @ObservedObject var model: SuiModel
    @Environment(\.scenePhase) private var phase
    @StateObject private var network = Connectivity()

    private var schedule: SyncSchedule {
        let busy = model.status.flag("syncing")
        return SyncSchedule(
            epoch: model.sessionEpoch,
            active: model.unlocked && !model.locking && !model.sealedFailure && phase == .active,
            configured: model.hasPassword && model.status.flag("configured"),
            automatic: model.status.flag("autoSync"),
            online: network.online,
            busy: busy,
            mutation: busy ? 0 : model.mutationSignal
        )
    }

    var body: some View {
        let current = schedule
        Color.clear.frame(width: 0, height: 0)
            .accessibilityHidden(true)
            .onChange(of: current.active && current.configured && current.automatic,
                      initial: true) { _, enabled in network.watch(enabled) }
            .onDisappear { network.watch(false) }
            .task(id: current) { await drive(current) }
            .onChange(of: model.status.flag("syncing")) { old, new in
                if old && !new && model.unlocked && phase == .active {
                    Task { await model.refresh() }
                }
            }
    }

    private func drive(_ snapshot: SyncSchedule) async {
        guard let operation = snapshot.operation else { return }
        // Debounce bursts of local saves. Poll only while a job is running.
        if !snapshot.busy && snapshot.mutation != 0 {
            try? await Task.sleep(for: .seconds(2))
        }
        while !Task.isCancelled && schedule == snapshot {
            do {
                let value = try await model.object(["op": operation])
                guard !Task.isCancelled, snapshot == schedule else { return }
                model.applySyncStatus(value)
                guard value.flag("syncing") == snapshot.busy else { return }
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled, snapshot == schedule else { return }
                model.report(error)
                return
            }
            try? await Task.sleep(for: .seconds(snapshot.busy ? 1 : 30))
        }
    }
}
