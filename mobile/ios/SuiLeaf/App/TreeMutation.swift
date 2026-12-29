import Foundation

/// Bind a drag or menu action to the view that exposed its source.
struct TreeSession: Equatable {
    let epoch: Int
    let vaultID: String
    let generation: Int
    let pageID: UUID?
    private let owner: ObjectIdentifier
    private let browsing: Bool
    private let noteID: String
    fileprivate let token: String

    @MainActor init(model: SuiModel) {
        owner = ObjectIdentifier(model)
        epoch = model.sessionEpoch
        vaultID = model.status.string("vaultId")
        generation = model.generation
        pageID = model.presented?.id
        noteID = model.currentNoteID
        browsing = model.showLibrary
        token = model.treeToken
    }

    @MainActor func check(_ model: SuiModel) throws {
        guard !Task.isCancelled, model.canEditTree, !vaultID.isEmpty, model.status.flag("unlocked"),
              owner == ObjectIdentifier(model), epoch == model.sessionEpoch,
              vaultID == model.status.string("vaultId"), browsing == model.showLibrary,
              pageID == model.presented?.id else { throw CancellationError() }
        guard self == TreeSession(model: model) else { throw HostError("目录有变化，请重新选择。") }
    }
}

private extension TreeItem {
    var payload: Object {
        kind == "root" ? ["kind":"root"] : ["kind":kind, "id":id, "rev":rev, "path":path]
    }

    /// A pathname by itself identifies only a visible implicit notebook.
    func matches(_ snapshot: Object) -> Bool {
        switch kind {
        case "root": return id.isEmpty && rev.isEmpty && path.isEmpty && parentID.isEmpty
        case "note", "notebook":
            let isBook = kind == "notebook"
            let items = snapshot.items(isBook ? "notebooks" : "notes")
            let matches = items.filter { $0.string(isBook ? "path" : "id") == (isBook ? path : id) }
            if isBook {
                guard !path.isEmpty, parentID.isEmpty else { return false }
                if id.isEmpty {
                    return rev.isEmpty && matches.isEmpty &&
                        (snapshot["bookOrder"] as? [String])?.contains(path) == true
                }
            }
            guard !id.isEmpty, !rev.isEmpty, matches.count == 1, let item = matches.first else { return false }
            return item.string("kind") == kind && item.string("id") == id && item.string("rev") == rev
                && item.string("path") == path && item.string("parentId") == parentID
                && !item.flag("locked") && !item.flag("deleted") && !item.flag("conflict")
        default: return false
        }
    }

    func trashRequest(_ op: String, session: TreeSession) -> Object {
        var request = payload
        request["op"] = op
        request["vaultId"] = session.vaultID
        return request
    }
}

private func skippedItems(_ report: Object) -> String? {
    var parts = [String]()
    if let locked = report["skippedLocked"] as? Int, locked > 0 { parts.append("独立加锁 \(locked) 项") }
    if let conflicts = report["skippedConflicts"] as? Int, conflicts > 0 { parts.append("版本冲突 \(conflicts) 项") }
    return parts.isEmpty ? nil : "全库跳过" + parts.joined(separator: "、") + "。"
}

struct TreeTrashPlan: Identifiable {
    let id = UUID()
    let source: TreeItem
    let message: String
    fileprivate let session: TreeSession
    fileprivate let token: String
    fileprivate let ids: Set<String>

    fileprivate init(_ result: Object, source: TreeItem, session: TreeSession) throws {
        let token = result.string("token")
        guard !token.isEmpty, let rows = result["ids"] as? [String], !rows.isEmpty,
              !rows.contains(""), Set(rows).count == rows.count, source.id.isEmpty || rows.contains(source.id)
        else { throw HostError("未能核对回收范围，请刷新目录。") }
        var remaining = rows.count
        var parts = [String]()
        for (key, label) in [("notebooks","个笔记本"), ("notes","篇笔记"), ("tables","张表格")] {
            guard let count = result[key] as? Int, (0...remaining).contains(count) else {
                throw HostError("未能核对回收数量，请刷新目录。")
            }
            remaining -= count
            if count > 0 { parts.append("\(count) \(label)") }
        }
        guard remaining == 0 else { throw HostError("回收数量有变化，请重新选择。") }
        self.source = source
        self.session = session
        self.token = token
        ids = Set(rows)
        message = "将移入回收站的内容包括" + parts.joined(separator: "、") + "。可在设置中恢复。"
            + (skippedItems(result).map { "\n" + $0 } ?? "")
    }
}

/// The core authenticates the complete list in its original order. Never
/// reconstruct a batch from individually selected entries in the recycle bin.
struct TreeUndo: Identifiable {
    let id = UUID()
    private let revisions: [[String: String]]
    var count: Int { revisions.count }

    init?(_ result: Object, expected: Set<String>) {
        guard let entries = result["undo"] as? [[String: String]], !entries.isEmpty,
              entries.count == expected.count, Set(entries.compactMap { $0["id"] }) == expected,
              entries.allSatisfy({ $0["rev"]?.isEmpty == false && $0.count == 2 }) else { return nil }
        revisions = entries
    }

    func available(in trash: [Object]) -> Bool {
        var heads: [String: String] = [:]
        for item in trash where item.flag("deleted") && !item.flag("locked") && !item.flag("conflict") {
            heads[item.string("id")] = item.string("rev")
        }
        return revisions.allSatisfy { heads[$0["id"] ?? ""] == $0["rev"] }
    }

    fileprivate func request(_ vault: String) -> Object {
        ["op":"undoTrash", "vaultId":vault, "items":revisions]
    }
}

extension SuiModel {
    /// The sidebar contains no bodies. Revalidate identity after flushing, then
    /// send the core's own token to be checked again under the write lock.
    private func checkedTree(_ source: TreeItem, target: TreeItem? = nil, session: TreeSession) async throws -> String {
        try session.check(self)
        guard source.kind != "root", source != target else { throw HostError("请选择其他位置。") }
        try await flush?()
        try session.check(self)
        let snapshot = try await object(["op":"sidebar", "vaultId":session.vaultID])
        try session.check(self)
        let token = snapshot.string("treeToken")
        guard !token.isEmpty, token == session.token, source.matches(snapshot), target?.matches(snapshot) != false else {
            throw HostError("目录有变化，请刷新后重新选择。")
        }
        return token
    }

    func moveTree(_ source: TreeItem, to target: TreeItem, position: String, session: TreeSession) async throws -> String? {
        let valid = switch position {
        case "before", "after": source.kind == target.kind
        case "inside": source.accepts(target)
        case "reset": target == .root
        default: false
        }
        guard valid, source.movable else { throw HostError("请选择有效的移动位置。") }
        let token = try await checkedTree(source, target: target, session: session)
        var request: Object = ["op":"moveTree", "vaultId":session.vaultID, "treeToken":token,
                               "source":source.payload, "position":position]
        if position != "reset" { request["target"] = target.payload }
        let result = try await commitTree(request, session: session)
        guard let updated = result["updated"] as? Int, updated >= 0 else {
            throw HostError("未能核对移动结果，请刷新目录。")
        }
        return skippedItems(result)
    }

    func trashPlan(_ source: TreeItem, session: TreeSession) async throws -> TreeTrashPlan {
        _ = try await checkedTree(source, session: session)
        let result = try await object(source.trashRequest("trashPlan", session: session))
        try session.check(self)
        return try TreeTrashPlan(result, source: source, session: session)
    }

    func trashTree(_ plan: TreeTrashPlan) async throws -> String? {
        _ = try await checkedTree(plan.source, session: plan.session)
        var request = plan.source.trashRequest("trashTree", session: plan.session)
        request["token"] = plan.token
        let result = try await commitTree(request, session: plan.session, removing: plan.ids)
        guard result.string("token") == plan.token, let ids = result["ids"] as? [String],
              Set(ids) == plan.ids, ids.count == plan.ids.count else {
            throw HostError("未能核对回收结果，请在回收站查看。")
        }
        return skippedItems(result)
    }

    func undoTrash(_ batch: TreeUndo) async throws {
        let session = TreeSession(model: self)
        try session.check(self)
        try await flush?()
        try session.check(self)
        guard treeUndo?.id == batch.id, batch.available(in: trash) else {
            throw HostError("回收站已变化，请重新核对。")
        }
        _ = try await commitTree(batch.request(session.vaultID), session: session)
    }
}
