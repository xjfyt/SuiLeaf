import Foundation

/// Link and template operations use the vault and page the user acted on.
/// A delayed result can't replace a newer draft, even in the same vault.
@MainActor
struct WritingScope {
    let draft: NoteDraft
    let model: SuiModel
    let vaultID: String
    private let page: UUID?
    private let display: UUID
    private let id: String
    private let rev: String

    init(_ draft: NoteDraft) throws {
        let model = try draft.hostForSession()
        self.draft = draft
        self.model = model
        vaultID = model.status.string("vaultId")
        page = model.presented?.id
        display = draft.displayID
        id = draft.id
        rev = draft.rev
        try check()
    }

    func check() throws {
        try Task.checkCancellation()
        guard try draft.hostForSession() === model, !vaultID.isEmpty,
              model.status.string("vaultId") == vaultID, !model.locking, !model.sealedFailure,
              model.presented?.id == page, !model.switching, !draft.needsPassword,
              draft.displayID == display, draft.id == id, draft.rev == rev
        else { throw CancellationError() }
    }

    private func call(_ op: String, _ fields: Object) async throws -> Any {
        try check()
        var command = fields
        command["op"] = op
        command["vaultId"] = vaultID
        let response = try await model.call(command)
        try check()
        return response
    }

    private func object(_ op: String, _ fields: Object) async throws -> Object {
        guard let result = try await call(op, fields) as? Object else {
            throw EditorFailure("无法核对笔记信息。")
        }
        return result
    }

    func dailyTemplate(for date: String? = nil) async throws -> Object {
        try await object("dailyTemplate", date.map { ["date":$0] } ?? [:])
    }

    func changeTemplate(previous: Object, useCurrent: Bool) async throws {
        var request: Object = ["expectedId":previous.string("id"), "expectedRev":previous.string("rev")]
        if useCurrent {
            guard !id.isEmpty, !rev.isEmpty, !draft.dirty, !draft.saving, draft.password == nil,
                  !draft.record.flag("locked"), !draft.record.flag("conflict") else {
                throw EditorFailure("请先保存一篇未加锁的笔记。")
            }
            request["id"] = id
            request["rev"] = rev
        } else {
            request["id"] = NSNull()
            request["rev"] = NSNull()
        }
        let result = try await object("setDailyTemplate", request)
        guard result.string("id") == (useCurrent ? id : ""),
              result.string("rev") == (useCurrent ? rev : "") else {
            throw EditorFailure("模板已发生变化，请重新查看。")
        }
    }

    func links() async throws -> Object {
        guard !id.isEmpty, !rev.isEmpty, draft.password == nil, !draft.record.flag("locked"),
              !draft.dirty, !draft.record.flag("conflict") else {
            throw EditorFailure("请先保存一篇未加锁的笔记。")
        }
        return try await object("noteLinks", ["id":id, "rev":rev])
    }

    func suggestions(query: String, today: String) async throws -> [Object] {
        var request: Object = ["query":query, "today":today]
        if !id.isEmpty { request["excludeId"] = id }
        guard let rows = try await call("linkSuggestions", request) as? [Object] else {
            throw EditorFailure("未能读取笔记候选。")
        }
        return rows.filter { row in
            !row.flag("deleted") && !row.flag("locked") && !row.flag("conflict")
                && (row.flag("create")
                    ? !row.string("date").isEmpty && row.string("date") != draft.date && draft.password == nil
                    : !row.string("id").isEmpty && row.string("id") != id && !row.string("rev").isEmpty)
        }
    }

    func resolve(_ target: String, revision: String? = nil) async throws -> Object {
        let result = try await object("resolveNoteLink", ["target":target])
        guard !result.string("id").isEmpty, !result.string("rev").isEmpty,
              !result.flag("create"), !result.flag("locked"), !result.flag("deleted"), !result.flag("conflict"),
              revision == nil || (result.string("id") == target && result.string("rev") == revision) else {
            throw EditorFailure("目标已改变，请重新选择。")
        }
        return result
    }

    func insertion(for row: Object) async throws -> String {
        let entry: Object
        if row.flag("create") {
            let date = row.string("date")
            guard !date.isEmpty, date != draft.date, draft.password == nil else { throw CancellationError() }
            entry = try await object("createDailyLink", ["date":date])
            guard entry.string("date") == date else { throw EditorFailure("日记日期已改变。") }
        } else {
            entry = try await resolve(row.string("id"), revision: row.string("rev"))
        }
        let markdown = entry.string("markdown")
        guard !entry.string("id").isEmpty, entry.string("id") != id, !entry.string("rev").isEmpty,
              !entry.flag("create"), markdown.hasPrefix("[["), markdown.hasSuffix("]]") else {
            throw EditorFailure("未能核对笔记链接。")
        }
        return markdown
    }

    func open(_ target: String, revision: String? = nil) async throws {
        let result = try await resolve(target, revision: revision)
        await model.refresh()
        try check()
        guard let current = model.notes.first(where: {
            $0.string("id") == result.string("id") && $0.string("rev") == result.string("rev")
                && !$0.flag("deleted") && !$0.flag("locked") && !$0.flag("conflict")
        }) else { throw EditorFailure("目标已改变，请重新选择。") }
        model.openNote(current)
    }
}
