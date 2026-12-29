import SwiftUI

/// Session-only history. Never retain titles, contents or credentials here.
struct NotePosition: Equatable {
    let id: String
    let rev: String
    let selection: NSRange
    let offset: CGFloat
    let preview: Bool
    var block: Int? = nil
}

struct OpenPage: Identifiable {
    let id = UUID()
    let note: Object
    // New children carry the clicked parent's revision outside the document.
    let parentRevision: String?
    let position: NotePosition?
}

@MainActor
final class SuiModel: ObservableObject {
    @Published private(set) var ready = false
    @Published private(set) var startFailed = false
    @Published private(set) var unlocked = false
    @Published private(set) var status: Object = [:]
    @Published private(set) var appearance = LeafAppearance()
    @Published private(set) var savingAppearance = false
    @Published private(set) var notes: [Object] = []
    @Published private(set) var notebooks: [Object] = []
    @Published private(set) var bookOrder: [String] = []
    private(set) var treeToken = ""
    @Published private(set) var tables: [Object] = []
    @Published private(set) var trash: [Object] = []
    @Published private(set) var treeUndo: TreeUndo?
    @Published private(set) var lockedRows: [Object] = []
    @Published private(set) var sessionEpoch = 0
    @Published private(set) var generation = 0
    @Published private(set) var mutationSignal = 0
    @Published private(set) var locking = false
    @Published private(set) var sealedFailure = false
    @Published private(set) var restoringLocal = false
    @Published private(set) var changingAccess = false
    @Published private(set) var presented: OpenPage?
    var currentNoteID = ""
    @Published private(set) var switching = false
    @Published var showLibrary = false
    @Published var showSearch = false
    @Published var message: String?
    @Published var recoveryCode: String?
    var flush: (() async throws -> Void)?
    var capturePosition: (() -> NotePosition?)?
    private enum Direction { case back, forward }
    private var previous: [NotePosition] = []
    private var next: [NotePosition] = []
    var canGoBack: Bool { !previous.isEmpty }
    var canGoForward: Bool { !next.isEmpty }
    private let bridge: SuiTransport
    private var permit = SessionPermit()
    private var refreshID = 0
    private var booting = false
    private var lockRequested = false
    private var resumeLocal = false
    private var accessWaiters: [CheckedContinuation<Void, Never>] = []
    private var unsavedForms = Set<UUID>()

    func markDraft(_ id: UUID, dirty: Bool) {
        if dirty { unsavedForms.insert(id) }
        else { unsavedForms.remove(id) }
    }

    init(bridge: SuiTransport = LocalBridge()) { self.bridge = bridge }

    var autoOpen: Bool { status.flag("autoOpen") }
    var hasPassword: Bool {
        // A legacy vault without explicit access flags always keeps its password gate.
        status["hasPassword"] as? Bool ?? (status["exists"] as? Bool != false)
    }
    var canRestore: Bool {
        unlocked && autoOpen && !hasPassword && status.flag("canRestore")
    }

    private func finishAccess() {
        changingAccess = false
        let waiting = accessWaiters
        accessWaiters.removeAll()
        for waiter in waiting { waiter.resume() }
    }

    func start() async {
        guard !booting, !ready else { return }
        booting = true
        startFailed = false
        defer { booting = false }
        do {
            try await bridge.start()
            status = try await object(["op": "status"])
            appearance = LeafAppearance(try await object(["op":"appearance"]))
            if status.flag("unlocked") {
                await didUnlock()
            } else if status["exists"] as? Bool == false || autoOpen {
                try await openLocal()
            }
            ready = true
        } catch {
            startFailed = true
            report(error)
        }
    }

    /// This is only entered at startup, on an explicit Continue action, or to
    /// resume a local session that the system closed on a background transition.
    func openLocal() async throws {
        guard !unlocked, !locking, !sealedFailure, !changingAccess,
              autoOpen || status["exists"] as? Bool == false else { throw CancellationError() }
        changingAccess = true
        defer { finishAccess() }
        let result: Object
        do {
            result = try await object(["op":"openLocal"])
        } catch {
            guard !(error is CancellationError), status.flag("exists"), hasPassword else { throw error }
            // A missing device key cannot permanently block the password fallback.
            status["autoOpen"] = false
            report(HostError("本机直接打开不可用，请输入主密码。"))
            return
        }
        let snapshot = result["status"] as? Object ?? result
        guard snapshot["unlocked"] is Bool else { throw HostError("本机笔记库未能打开。") }
        status = snapshot
        restoringLocal = false
        resumeLocal = false
        if snapshot.flag("unlocked") {
            await didUnlock()
        } else if !snapshot.flag("exists") {
            throw HostError("本机笔记库未能打开。")
        }
    }

    func resumeIfNeeded() async {
        guard UIApplication.shared.applicationState == .active, !restoringLocal else { return }
        if !ready { await start(); return }
        guard resumeLocal, !unlocked, autoOpen, !changingAccess, !locking else { return }
        resumeLocal = false
        do { try await openLocal() } catch { report(error) }
    }

    func setPassword(newPassword: String, password: String = "") async throws {
        let first = !hasPassword
        guard newPassword.count >= 8, first || !password.isEmpty else {
            throw HostError("请检查当前密码，新密码至少需要 8 个字符。")
        }
        var request: Object = ["op":"setPassword", "newPassword":newPassword]
        if !first { request["password"] = password }
        try await changeAccess(request, expectsCode: first)
    }

    func setAutoOpen(_ enabled: Bool, password: String) async throws {
        guard hasPassword, !password.isEmpty else { throw HostError("请先设置并验证主密码。") }
        try await changeAccess(["op":enabled ? "allowLocal" : "requirePassword", "password":password])
    }

    private func changeAccess(_ request: Object, expectsCode: Bool = false) async throws {
        guard unlocked, !locking, !sealedFailure, !changingAccess, !switching else { throw CancellationError() }
        let epoch = sessionEpoch
        let id = status.string("vaultId")
        guard !id.isEmpty else { throw HostError("未能核对本机笔记库。") }
        changingAccess = true
        refreshID &+= 1
        defer { finishAccess() }
        var scoped = request
        scoped["vaultId"] = id
        let result = try await object(scoped)
        var snapshot = result["status"] as? Object ?? result
        snapshot.removeValue(forKey: "recoveryCode")
        guard unlocked, !locking, !sealedFailure, epoch == sessionEpoch, snapshot.flag("unlocked"),
              snapshot.string("vaultId") == id, status.string("vaultId") == id else { throw CancellationError() }
        status = snapshot
        if expectsCode {
            let code = result.string("recoveryCode")
            guard !code.isEmpty else { throw HostError("已启用主密码，但未收到恢复码，请妥善保管主密码。") }
            recoveryCode = code
        }
    }

    func prepareRestore() async throws {
        guard canRestore, !switching, !changingAccess, !locking, !sealedFailure, unsavedForms.isEmpty else {
            throw HostError("只能从尚无内容的本机笔记库接入，现有内容将保留。")
        }
        let epoch = sessionEpoch
        changingAccess = true
        defer { finishAccess() }
        try await flush?()
        guard epoch == sessionEpoch, canRestore, !locking, !sealedFailure, unsavedForms.isEmpty else {
            throw CancellationError()
        }
        let result: Object
        do {
            result = try await object(["op":"prepareRestore", "vaultId":status.string("vaultId")])
        } catch {
            // Parking an empty vault closes the underlying handle before moving
            // files. A failed move must not leave an editor with a stale handle.
            let current = try? await object(["op":"status"])
            guard epoch == sessionEpoch else { throw CancellationError() }
            if let current, current.flag("unlocked"), current.string("vaultId") == status.string("vaultId") {
                status = current
            } else {
                permit.revoke()
                permit = SessionPermit()
                if let current, current["unlocked"] as? Bool == false, current["exists"] is Bool {
                    closeSession(current)
                } else {
                    closeSession([:])
                    ready = false
                    startFailed = true
                }
                report(error)
            }
            throw error
        }
        let snapshot = result["status"] as? Object ?? result
        guard epoch == sessionEpoch, snapshot["exists"] as? Bool == false, !snapshot.flag("unlocked") else {
            throw HostError("未能核对本机空库，请保留原件并重试。")
        }
        permit.revoke()
        permit = SessionPermit()
        closeSession(snapshot, restoring: true)
    }

    func call(_ request: Object) async throws -> Any {
        try await dispatch(request, flushingImport: false)
    }

    // An imported draft can carry a projected path. The lock flush must retrieve
    // its own original without allowing any other reads while the session closes.
    func originalForSave(id: String, revision: String, password: String?) async throws -> Object {
        guard unlocked, !sealedFailure, !id.isEmpty, !revision.isEmpty else { throw CancellationError() }
        var request: Object = ["op":"get", "id":id]
        if let password { request["password"] = password }
        guard let note = try await dispatch(request, flushingImport: id == currentNoteID) as? Object,
              note.string("id") == id, note.string("rev") == revision,
              note.string("kind") == "note", !note.flag("deleted"), !note.flag("conflict") else {
            throw HostError("导入的文档已发生变化，请保留草稿并刷新。")
        }
        return note
    }

    private func dispatch(_ request: Object, flushingImport: Bool) async throws -> Any {
        let ticket = permit
        let op = request.string("op")
        guard !sealedFailure || op == "verifyPassword" || (op == "verifyLocal" && autoOpen && !hasPassword)
        else { throw CancellationError() }
        guard !locking || op == "save" || (flushingImport && op == "get" && request.string("id") == currentNoteID)
        else { throw CancellationError() }
        if ["unlock", "create", "recover", "bootstrap", "restoreBackup", "openLocal"].contains(op) {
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
        if ["save","delete","restore","protect","csvImport","import","resolve","createNotebook","renameNotebook",
            "setNotebookIcon","createDailyLink","moveTree","trashTree","undoTrash"].contains(op) {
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
                resumeLocal = autoOpen
                lockRequested = false
                return
            }
            status = newStatus
            restoringLocal = false
            resumeLocal = false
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
        guard unlocked, !locking, !changingAccess, snapshot.flag("unlocked"),
              status.string("vaultId") == snapshot.string("vaultId") else { return }
        status = snapshot
    }

    func refresh() async {
        guard unlocked, !locking, !sealedFailure else { return }
        refreshID &+= 1
        let id = refreshID
        do {
            // Get the directory and its order in the same read. Older cores return a flat list.
            let overview = try await call(["op":"overview", "includeBooks":true])
            let directory = overview as? Object
            let objects: [Object]
            let bookList: [Object]
            if let directory, let rows = directory["notes"] as? [Object],
               let books = directory["notebooks"] as? [Object] {
                objects = rows
                bookList = books
            } else if let rows = overview as? [Object],
                      let books = try await call(["op":"notebooks"]) as? [Object] {
                objects = rows
                bookList = books
            } else {
                throw HostError("无法读取资料目录。")
            }
            guard let tableList = try await call(["op":"tables"]) as? [Object] else {
                throw HostError("无法读取资料目录。")
            }
            let snapshot = try await object(["op":"status"])
            guard unlocked, !locking, !sealedFailure, id == refreshID, snapshot.flag("unlocked"),
                  status.string("vaultId") == snapshot.string("vaultId") else { return }
            let live = objects.filter { !$0.flag("deleted") }
            notes = live.filter { $0.string("kind") == "note" }
                .sorted { $0.string("updatedAt") > $1.string("updatedAt") }
            if canGoBack || canGoForward {
                let available = Set(notes.lazy.filter { Self.readable($0) }.map { $0.string("id") })
                previous.removeAll { !available.contains($0.id) }
                next.removeAll { !available.contains($0.id) }
                skipCurrent(currentNoteID)
            }
            notebooks = bookList
            bookOrder = directory?["bookOrder"] as? [String] ?? []
            treeToken = directory?.string("treeToken") ?? ""
            tables = tableList.filter { !$0.flag("deleted") }
            trash = objects.filter { $0.flag("deleted") }
            if treeUndo?.available(in: trash) == false { treeUndo = nil }
            lockedRows = live.filter { $0.string("kind") == "row" && $0.flag("locked") }
            status = snapshot
            generation &+= 1
        } catch { report(error) }
    }

    func createChild(of parent: Object) {
        guard parent.string("kind") == "note", !parent.flag("locked"), !parent.flag("deleted"),
              !parent.flag("conflict"), !parent.string("id").isEmpty, !parent.string("rev").isEmpty else { return }
        openNote(["parentId":parent.string("id")], parentRevision: parent.string("rev"))
    }

    var canEditTree: Bool {
        unlocked && !locking && !sealedFailure && !switching && !changingAccess && unsavedForms.isEmpty
    }

    /// Keep the page stable while the core checks the tree and commits. Never retire
    /// an open draft for a failed write or a confirmation from another session.
    func commitTree(_ request: Object, session: TreeSession, removing ids: Set<String> = []) async throws -> Object {
        try session.check(self)
        switching = true
        defer { switching = false }
        let result = try await object(request)
        guard sessionEpoch == session.epoch, status.string("vaultId") == session.vaultID,
              unlocked, !locking, !sealedFailure else { throw CancellationError() }
        if !ids.isEmpty,
           result.string("token") == request.string("token"),
           let removed = result["ids"] as? [String], removed.count == ids.count, Set(removed) == ids {
            treeUndo = TreeUndo(result, expected: ids)
            if presented?.id == session.pageID, ids.contains(currentNoteID) {
                flush = nil
                capturePosition = nil
                currentNoteID = ""
                // The initial editor can acquire an ID on first save while presented is nil.
                presented = presented == nil ? OpenPage(note: [:], parentRevision: nil, position: nil) : nil
            }
        }
        await refresh()
        guard sessionEpoch == session.epoch, status.string("vaultId") == session.vaultID,
              unlocked, !locking, !sealedFailure else { throw CancellationError() }
        guard generation != session.generation else { throw HostError("已保存，请下拉刷新目录核对结果。") }
        return result
    }

    func setDocumentIcon(_ icon: String, on note: LibraryNote) async throws {
        let epoch = sessionEpoch
        let revision = note.object.string("rev")
        guard unlocked, !locking, !sealedFailure, !switching, !note.id.isEmpty, !revision.isEmpty,
              !note.locked, !note.object.flag("conflict"), !note.object.flag("deleted"),
              note.object.string("icon") != icon else { return }
        try await flush?()
        guard unlocked, !locking, !sealedFailure, epoch == sessionEpoch else { throw CancellationError() }
        // Only read a full, live note. A tree snapshot can be projected or stale.
        let latest = try await object(["op":"get","id":note.id])
        guard unlocked, !locking, !sealedFailure, epoch == sessionEpoch else { throw CancellationError() }
        guard latest.string("id") == note.id, latest.string("rev") == revision, latest.string("kind") == "note",
              !latest.flag("deleted"), !latest.flag("locked"), !latest.flag("conflict") else {
            throw HostError("文档已发生变化，请刷新后重试。")
        }
        var fields = latest
        fields["icon"] = icon
        let saved = try await object(["op":"save", "id":note.id, "rev":revision, "kind":"note", "data":fields])
        guard epoch == sessionEpoch else { throw CancellationError() }
        guard saved.string("id") == note.id, !saved.string("rev").isEmpty, saved.string("icon") == icon
        else { throw HostError("未能核对图标，请刷新后重试。") }
        await refresh()
    }

    func openNote(_ note: Object, parentRevision: String? = nil) {
        guard unlocked, !locking, !sealedFailure, !switching else { return }
        if flush == nil { select(note, parentRevision: parentRevision); return }
        let epoch = sessionEpoch
        Task {
            guard sessionEpoch == epoch else { return }
            await switchToNote(note, parentRevision: parentRevision)
        }
    }

    /// Commit the current editor before replacing its view identity. A failed write
    /// must leave the same draft on screen. Never carry decrypted protected data across.
    func switchToNote(_ note: Object, parentRevision: String? = nil) async {
        await navigate(note, parentRevision: parentRevision)
    }

    func goBack() async {
        guard let target = previous.last else { return }
        await navigate(["id":target.id], direction: .back)
    }

    func goForward() async {
        guard let target = next.last else { return }
        await navigate(["id":target.id], direction: .forward)
    }

    nonisolated private static func readable(_ note: Object) -> Bool {
        note.string("kind") == "note" && !note.string("id").isEmpty && !note.string("rev").isEmpty
            && !note.flag("locked") && !note.flag("deleted") && !note.flag("conflict")
    }

    private func navigate(_ note: Object, parentRevision: String? = nil, direction: Direction? = nil) async {
        guard unlocked, !locking, !sealedFailure, !switching, !changingAccess else { return }
        let epoch = sessionEpoch
        let vault = status.string("vaultId")
        let page = presented?.id
        var active: Bool {
            epoch == sessionEpoch && vault == status.string("vaultId") && presented?.id == page
                && unlocked && !locking && !sealedFailure && !Task.isCancelled
        }
        switching = true
        defer { switching = false }
        do {
            try await flush?()
            guard active else { return }
            if let direction {
                // Check access even when our directory still has a readable, cached page.
                let id = note.string("id")
                guard !vault.isEmpty else { throw HostError("未能核对本机笔记库。") }
                let metadata = try await object(["op":"metadata", "id":id, "vaultId":vault])
                guard active else { return }
                guard metadata.string("id") == id, metadata["locked"] is Bool, metadata["deleted"] is Bool
                else { throw HostError("未能核对笔记状态，请刷新后重试。") }
                guard Self.readable(metadata) else {
                    notes.removeAll { $0.string("id") == id }
                    previous.removeAll { $0.id == id }
                    next.removeAll { $0.id == id }
                    skipCurrent(currentNoteID)
                    await refresh()
                    throw HostError("这篇笔记已不可访问。")
                }
                let rev = metadata.string("rev")
                let matches: (Object) -> Bool = {
                    $0.string("id") == id && $0.string("rev") == rev && Self.readable($0)
                }
                // Keep the projected notebook path and icon when a save or sync changed the revision.
                if !notes.contains(where: matches) { await refresh() }
                guard active else { return }
                guard (direction == .back ? previous.last : next.last)?.id == id,
                      notes.contains(where: matches)
                else { throw HostError("笔记已变更，请重新选择。") }
            }
            select(note, parentRevision: parentRevision, direction: direction)
        } catch {
            guard active else { return }
            showLibrary = false
            showSearch = false
            report(error)
        }
    }

    private func leavingPosition() -> NotePosition? {
        guard !currentNoteID.isEmpty, presented?.note.flag("locked") != true,
              presented?.note.flag("conflict") != true,
              !trash.contains(where: { $0.string("id") == currentNoteID }) else { return nil }
        if let capturePosition {
            guard let value = capturePosition(), value.id == currentNoteID, !value.rev.isEmpty else { return nil }
            return value
        }
        guard let page = presented, page.note.string("id") == currentNoteID, Self.readable(page.note) else { return nil }
        return page.position ?? NotePosition(id: currentNoteID, rev: page.note.string("rev"),
                                             selection: NSRange(location: 0, length: 0), offset: 0, preview: false)
    }

    private func skipCurrent(_ id: String) {
        while previous.last?.id == id { previous.removeLast() }
        while next.last?.id == id { next.removeLast() }
    }

    private func select(_ note: Object, parentRevision: String?, direction: Direction? = nil) {
        let id = note.string("id")
        let selected: Object
        if let parentRevision {
            let parentID = note.string("parentId")
            guard id.isEmpty, !parentID.isEmpty, !parentRevision.isEmpty,
                  let parent = notes.first(where: { $0.string("id") == parentID }),
                  !parent.flag("locked"), !parent.flag("deleted"), !parent.flag("conflict"),
                  parent.string("rev") == parentRevision else {
                showLibrary = false
                showSearch = false
                report(HostError("上级文档已发生变化，请刷新后再试。"))
                return
            }
            selected = ["path":parent.string("path"), "parentId":parentID]
        } else if id.isEmpty {
            selected = note
        } else {
            guard let current = notes.first(where: { $0.string("id") == id }) else {
                report(HostError("笔记已变更，请重新选择。"))
                return
            }
            selected = LibraryNote(current).object
        }
        // Mutate both stacks only after saving and resolving the target. New navigation forks history.
        var position: NotePosition?
        if direction == .back { position = previous.popLast() }
        if direction == .forward { position = next.popLast() }
        if currentNoteID != id {
            if direction == nil { next.removeAll() }
            if let leaving = leavingPosition() {
                if direction == .back { next.append(leaving) }
                else {
                    previous.append(leaving)
                    if previous.count > 100 { previous.removeFirst() }
                }
            }
        }
        skipCurrent(id)
        if position?.rev != selected.string("rev") { position = nil }
        capturePosition = nil
        flush = nil
        showLibrary = false
        showSearch = false
        currentNoteID = id
        presented = OpenPage(note: selected, parentRevision: parentRevision, position: position)
    }

    func report(_ error: Error) {
        if error is CancellationError { return }
        message = error.localizedDescription
    }

    private func closeSession(_ snapshot: Object, restoring: Bool = false) {
        previous.removeAll()
        next.removeAll()
        capturePosition = nil
        presented = nil
        currentNoteID = ""
        showLibrary = false
        showSearch = false
        flush = nil
        notes.removeAll()
        notebooks.removeAll()
        bookOrder.removeAll()
        treeToken = ""
        tables.removeAll()
        trash.removeAll()
        treeUndo = nil
        lockedRows.removeAll()
        message = nil
        recoveryCode = nil
        status = snapshot
        restoringLocal = restoring
        resumeLocal = false
        sessionEpoch &+= 1
        unlocked = false
    }

    /// A failed flush keeps the editor alive behind an opaque, password-gated window.
    func lock(privateOnFailure: Bool = false) async {
        // Do not revoke a pending first-password receipt. The privacy window
        // stays opaque throughout the wait, including background transitions.
        while unlocked && changingAccess {
            await withCheckedContinuation { accessWaiters.append($0) }
        }
        if !unlocked {
            if privateOnFailure { lockRequested = true }
            return
        }
        guard !locking, !sealedFailure else { return }
        locking = true
        defer { locking = false }
        do {
            try await flush?()
            guard !privateOnFailure || recoveryCode == nil else {
                throw HostError("请先记录离线恢复码。")
            }
            guard unsavedForms.isEmpty else { throw HostError("请先保存或取消当前表单。") }
            permit.revoke()
            permit = SessionPermit()
            let closed = try await bridge.send(["op":"lock"], permit: permit)
            guard let closed = closed as? Object, !closed.flag("unlocked") else {
                throw HostError("锁定尚未完成。")
            }
            closeSession(closed)
            resumeLocal = privateOnFailure && autoOpen
        } catch {
            sealedFailure = privateOnFailure || UIApplication.shared.applicationState != .active
            report(error)
        }
    }

    func returnToUnsavedDraft(password: String) async throws {
        guard sealedFailure, !locking else { throw CancellationError() }
        let epoch = sessionEpoch
        if autoOpen && !hasPassword {
            _ = try await object(["op":"verifyLocal", "vaultId":status.string("vaultId")])
        } else {
            _ = try await object(["op":"verifyPassword", "password": password])
        }
        guard UIApplication.shared.applicationState != .background, epoch == sessionEpoch, sealedFailure
        else { throw CancellationError() }
        sealedFailure = false
        message = nil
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
