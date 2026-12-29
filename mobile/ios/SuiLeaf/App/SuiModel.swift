import SwiftUI

struct OpenPage: Identifiable {
    let id = UUID()
    let note: Object
}

@MainActor
final class SuiModel: ObservableObject {
    @Published private(set) var ready = false
    @Published private(set) var unlocked = false
    @Published private(set) var status: Object = [:]
    @Published private(set) var appearance = LeafAppearance()
    @Published private(set) var savingAppearance = false
    @Published private(set) var notes: [Object] = []
    @Published private(set) var notebooks: [Object] = []
    @Published private(set) var tables: [Object] = []
    @Published private(set) var trash: [Object] = []
    @Published private(set) var lockedRows: [Object] = []
    @Published private(set) var sessionEpoch = 0
    @Published private(set) var generation = 0
    @Published private(set) var mutationSignal = 0
    @Published private(set) var locking = false
    @Published private(set) var sealedFailure = false
    @Published private(set) var presented: OpenPage?
    @Published private(set) var switching = false
    @Published var showLibrary = false
    @Published var message: String?
    @Published var recoveryCode: String?
    var flush: (() async throws -> Void)?
    private let bridge: SuiTransport
    private var permit = SessionPermit()
    private var refreshID = 0
    private var booting = false
    private var lockRequested = false
    private var unsavedForms = Set<UUID>()

    func markDraft(_ id: UUID, dirty: Bool) {
        if dirty { unsavedForms.insert(id) }
        else { unsavedForms.remove(id) }
    }

    init(bridge: SuiTransport = LocalBridge()) { self.bridge = bridge }

    func start() async {
        guard !booting, !ready else { return }
        booting = true
        defer { booting = false }
        do {
            try await bridge.start()
            status = try await object(["op": "status"])
            appearance = LeafAppearance(try await object(["op":"appearance"]))
            ready = true
        } catch {
            report(error)
        }
    }

    func call(_ request: Object) async throws -> Any {
        let ticket = permit
        let op = request.string("op")
        guard !sealedFailure || op == "verifyPassword" else { throw CancellationError() }
        guard !locking || op == "save" else { throw CancellationError() }
        if ["unlock", "create", "recover", "bootstrap", "restoreBackup"].contains(op) {
            guard !unlocked, UIApplication.shared.applicationState != .background else {
                throw CancellationError()
            }
            // Only a new request may override a background lock. Returning to the app
            // must not approve a slower unlock or restore that is still in progress.
            lockRequested = false
        }
        let result: Any
        do {
            result = try await bridge.send(request, permit: ticket)
        } catch {
            try ticket.check()
            throw error
        }
        try ticket.check()
        if ["save","delete","restore","protect","csvImport","import","resolve","createNotebook","renameNotebook"].contains(op) {
            mutationSignal &+= 1
        }
        return result
    }

    func setAppearance(_ next: LeafAppearance) async {
        guard !savingAppearance, next != appearance else { return }
        savingAppearance = true
        defer { savingAppearance = false }
        do {
            appearance = LeafAppearance(try await object(next.request))
        } catch { report(error) }
    }

    func object(_ request: Object) async throws -> Object {
        guard let reply = try await call(request) as? Object else {
            throw HostError("本机存储返回了非预期格式。")
        }
        return reply
    }

    func didUnlock() async {
        do {
            let newStatus = try await object(["op":"status"])
            guard newStatus.flag("unlocked") else { throw HostError("资料库尚未解锁。") }
            guard !lockRequested else {
                status = try await object(["op":"lock"])
                lockRequested = false
                return
            }
            status = newStatus
            unlocked = true
            await refresh()
        } catch {
            report(error)
        }
    }

    func refreshAfterRecoveryError() async {
        guard !unlocked, !locking else { return }
        do {
            let current = try await object(["op":"status"])
            if current.flag("unlocked") { await didUnlock() }
            else { status = current }
        } catch { report(error) }
    }

    func applySyncStatus(_ snapshot: Object) {
        guard unlocked, !locking, snapshot.flag("unlocked"),
              status.string("vaultId") == snapshot.string("vaultId") else { return }
        status = snapshot
    }

    func refresh() async {
        guard unlocked, !locking, !sealedFailure else { return }
        refreshID &+= 1
        let id = refreshID
        do {
            guard let objects = try await call(["op":"overview"]) as? [Object],
                  let bookList = try await call(["op":"notebooks"]) as? [Object],
                  let tableList = try await call(["op":"tables"]) as? [Object] else {
                throw HostError("无法读取资料目录。")
            }
            let snapshot = try await object(["op":"status"])
            guard unlocked, !locking, !sealedFailure, id == refreshID, snapshot.flag("unlocked"),
                  status.string("vaultId") == snapshot.string("vaultId") else { return }
            let live = objects.filter { !$0.flag("deleted") }
            notes = live.filter { $0.string("kind") == "note" }
                .sorted { $0.string("updatedAt") > $1.string("updatedAt") }
            notebooks = bookList
            tables = tableList.filter { !$0.flag("deleted") }
            trash = objects.filter { $0.flag("deleted") }
            lockedRows = live.filter { $0.string("kind") == "row" && $0.flag("locked") }
            status = snapshot
            generation &+= 1
        } catch { report(error) }
    }

    func openNote(_ note: Object) {
        guard unlocked, !locking, !sealedFailure, !switching else { return }
        if flush == nil { select(note); return }
        Task { await switchToNote(note) }
    }

    /// Commit the current editor before replacing its view identity. A failed write
    /// must leave the same draft on screen. Never carry decrypted protected data across.
    func switchToNote(_ note: Object) async {
        guard unlocked, !locking, !sealedFailure, !switching else { return }
        let epoch = sessionEpoch
        switching = true
        defer { switching = false }
        do {
            try await flush?()
            guard epoch == sessionEpoch, unlocked, !locking, !sealedFailure else { return }
            select(note)
        } catch {
            guard epoch == sessionEpoch else { return }
            showLibrary = false
            report(error)
        }
    }

    private func select(_ note: Object) {
        let id = note.string("id")
        let selected: Object
        if id.isEmpty {
            selected = note
        } else {
            guard let current = notes.first(where: { $0.string("id") == id }) else {
                report(HostError("笔记已变更，请重新选择。"))
                return
            }
            selected = LibraryNote(current).object
        }
        flush = nil
        showLibrary = false
        presented = OpenPage(note: selected)
    }

    func report(_ error: Error) {
        if error is CancellationError { return }
        message = error.localizedDescription
    }

    /// A failed flush keeps the editor alive behind an opaque, password-gated window.
    func lock(privateOnFailure: Bool = false) async {
        if !unlocked {
            if privateOnFailure { lockRequested = true }
            return
        }
        guard !locking, !sealedFailure else { return }
        locking = true
        defer { locking = false }
        do {
            try await flush?()
            guard unsavedForms.isEmpty else { throw HostError("请先保存或取消当前表单。") }
            permit.revoke()
            permit = SessionPermit()
            let closed = try await bridge.send(["op":"lock"], permit: permit)
            guard let closed = closed as? Object, !closed.flag("unlocked") else {
                throw HostError("锁定尚未完成。")
            }
            presented = nil
            showLibrary = false
            flush = nil
            notes.removeAll()
            notebooks.removeAll()
            tables.removeAll()
            trash.removeAll()
            lockedRows.removeAll()
            message = nil
            recoveryCode = nil
            status = closed
            sessionEpoch &+= 1
            unlocked = false
        } catch {
            sealedFailure = privateOnFailure || UIApplication.shared.applicationState != .active
            report(error)
        }
    }

    func returnToUnsavedDraft(password: String) async throws {
        guard sealedFailure, !locking else { throw CancellationError() }
        _ = try await object(["op":"verifyPassword", "password": password])
        guard UIApplication.shared.applicationState != .background else { throw CancellationError() }
        sealedFailure = false
    }
}

/// Data-entry forms require an explicit save. A private lock cannot silently discard those fields.
private struct DraftGuard: ViewModifier {
    @EnvironmentObject private var model: SuiModel
    @State private var id = UUID()
    let dirty: Bool

    func body(content: Content) -> some View {
        content
            .onChange(of: dirty, initial: true) { _, changed in model.markDraft(id, dirty: changed) }
            .onDisappear { model.markDraft(id, dirty: false) }
    }
}

extension View {
    func keepDraftWhileLocked(_ dirty: Bool) -> some View { modifier(DraftGuard(dirty: dirty)) }
}
