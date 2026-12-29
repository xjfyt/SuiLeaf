import Foundation
import Combine

struct NoteFields: Equatable {
    var title: String
    var body: String
    var path: String
    var icon: String
    var tags: String
    var favorite: Bool

    init(_ object: Object) {
        title = object.string("title")
        body = object.string("body")
        path = object.string("path")
        icon = object.string("icon")
        tags = (object["tags"] as? [String] ?? []).joined(separator: "，")
        favorite = object.flag("favorite")
    }

    static func tableEmbed(_ id: String) -> String { "\n![[table:\(id)]]\n" }

    func merging(into record: Object, original: Object? = nil) -> Object {
        let metadata: Set<String> = ["id", "rev", "kind", "locked", "deleted", "conflict", "updatedAt",
                                     "storedPath", "treeOrder", "diaryTree", "parentRev"]
        var data = (original ?? record).filter { !metadata.contains($0.key) }
        data["title"] = title
        data["body"] = body
        // Older imports may have a projected notebook path in the directory snapshot.
        // Keep the original storage path on edit, without touching sourcePath provenance.
        if path != record.string("path") || original == nil { data["path"] = path }
        if icon != record.string("icon") { data["icon"] = icon }
        data["tags"] = tags.components(separatedBy: CharacterSet(charactersIn: ",，"))
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        data["favorite"] = favorite
        return data
    }
}

struct EditorFailure: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

@MainActor
final class NoteDraft: ObservableObject {
    @Published private(set) var record: Object
    @Published var preview: Bool
    @Published private(set) var displayID = UUID()
    @Published var fields: NoteFields {
        didSet { if oldValue != fields { schedule() } }
    }
    @Published private(set) var saved: NoteFields
    @Published private(set) var saving = false
    @Published private(set) var lastSaveError: String?
    @Published private(set) var password: String?
    @Published var busy = false
    @Published var alert: String?
    private var debounce: Task<Void, Never>?
    private var flight: Task<Void, Error>?
    private weak var host: SuiModel?
    private var epoch = -1
    private var retired = false
    private var templateSource: (vaultID: String, id: String, revision: String)?
    private let parentRevision: String?

    init(_ object: Object, parentRevision: String? = nil) {
        self.parentRevision = parentRevision
        // 每个页面只在初次建立草稿时判断。保存、插入、恢复和库内刷新都不切换模式。
        preview = NoteTableReference.opensInPreview(object)
        record = object
        fields = NoteFields(object)
        saved = NoteFields(object)
    }

    var id: String { record.string("id") }
    var rev: String { record.string("rev") }
    var date: String { record.string("date") }
    var parentID: String { record.string("parentId") }
    var creatingDiary: Bool { id.isEmpty && parentID.isEmpty && !date.isEmpty && fields.path.isEmpty }
    var needsPassword: Bool { record.flag("locked") && password == nil }
    var dirty: Bool { fields != saved }

    func attach(_ model: SuiModel) {
        host = model
        epoch = model.sessionEpoch
    }

    /// A template is a starting point. Opening and leaving a day without typing
    /// must not save a note, and a late read must never overwrite IME input.
    func prepareDiary(canApply: () -> Bool) async throws {
        guard creatingDiary, fields.body.isEmpty, !dirty, !saving, password == nil,
              templateSource == nil, canApply() else { return }
        let scope = try WritingScope(self)
        let template = try await scope.dailyTemplate(for: date)
        let body = template.string("body")
        guard !body.isEmpty, !template.string("id").isEmpty, !template.string("rev").isEmpty,
              creatingDiary, fields.body.isEmpty, !dirty, !saving, password == nil, canApply() else { return }
        templateSource = (scope.vaultID, template.string("id"), template.string("rev"))
        saved.body = body
        fields = saved
    }

    func clear() {
        debounce?.cancel()
        epoch = -1
        host = nil
        password = nil
        preview = false
        load([:])
    }

    func hostForSession() throws -> SuiModel {
        guard let host, host.unlocked, host.sessionEpoch == epoch else { throw CancellationError() }
        return host
    }

    // 只在关闭文档库、回到原页时采用新的库内版本。普通同步刷新不触发此路径。
    @discardableResult
    func adoptLibraryRecord(_ latest: Object) -> Bool {
        guard (try? hostForSession()) != nil, !retired, !busy, !dirty, !saving, flight == nil,
              !id.isEmpty, latest.string("kind") == "note", latest.string("id") == id,
              !latest.string("rev").isEmpty, latest.string("rev") != rev,
              !latest.flag("deleted"), !latest.flag("conflict") else { return false }
        password = nil
        load(LibraryNote(latest).object)
        return true
    }

    private func schedule() {
        debounce?.cancel()
        guard !retired, dirty, !needsPassword, host != nil else { return }
        debounce = Task { [weak self] in
            do {
                try await Task.sleep(for: .milliseconds(850))
                try await self?.flush()
            } catch {
                // 输入取消防抖时不弹窗，实际写入失败会保留原文并显示重试入口。
            }
        }
    }

    // 一个写请求对应一个快照。写入中发生的新输入保留到下一版，
    // 手动保存、退出及锁屏请求共用当前任务，不能并发复用同一修订号。
    func flush(copy: Bool = false) async throws {
        while let current = flight { try await current.value }
        guard !retired, dirty, !needsPassword else { return }
        let task = Task<Void, Error> {
            saving = true
            defer { flight = nil; saving = false }
            do {
                if copy { try await write(copy: true) }
                while dirty { try await write(copy: false) }
            } catch {
                lastSaveError = error.localizedDescription
                throw error
            }
        }
        flight = task
        try await task.value
    }

    func copyAfterFailure() async throws {
        guard flight == nil, lastSaveError != nil else { return }
        debounce?.cancel()
        try await flush(copy: true)
    }

    private func write(copy: Bool) async throws {
        var snapshot = fields
        let currentID = id
        let currentRev = rev
        // Imported notes may have a virtual path, a decoded icon and omitted parent
        // metadata in the library. Never persist that projection over the original.
        let original: Object?
        if !currentID.isEmpty, !copy, record["siyuanId"] != nil || record["storedPath"] != nil {
            original = try await hostForSession().originalForSave(
                id: currentID, revision: currentRev, password: password
            )
            _ = try hostForSession()
            guard id == currentID, rev == currentRev else { throw CancellationError() }
        } else {
            original = nil
        }
        var data = snapshot.merging(into: record, original: original)
        var parameters: Object = ["op": "save", "kind": "note"]
        if copy {
            // A failed child creation may no longer be authorized to attach to its parent.
            data.removeValue(forKey: "parentId")
        } else if !currentID.isEmpty {
            parameters["id"] = currentID
            parameters["rev"] = currentRev
        } else if !parentID.isEmpty {
            guard let parentRevision, !parentRevision.isEmpty else {
                throw EditorFailure("请重新选择上级文档。")
            }
            parameters["parentRev"] = parentRevision
            data.removeValue(forKey: "path")
        } else if creatingDiary {
            parameters["diaryTree"] = true
            data.removeValue(forKey: "path")
        }
        if !copy, currentID.isEmpty, let source = templateSource {
            guard try hostForSession().status.string("vaultId") == source.vaultID else {
                throw CancellationError()
            }
            parameters["vaultId"] = source.vaultID
            parameters["templateId"] = source.id
            parameters["templateRev"] = source.revision
        }
        parameters["data"] = data
        if let password { parameters["password"] = password }
        var updated = try await hostForSession().object(parameters)
        _ = try hostForSession()
        guard id == currentID, rev == currentRev, updated.string("kind") == "note",
              !updated.string("id").isEmpty, !updated.string("rev").isEmpty,
              copy || currentID.isEmpty || updated.string("id") == currentID
        else { throw EditorFailure("保存结果与当前笔记不一致，请保留草稿。") }
        if original != nil && snapshot.path == record.string("path") {
            for key in ["path", "storedPath", "sourcePath", "parentId"] { updated[key] = record[key] }
        }
        let previousPath = snapshot.path
        if let path = updated["path"] as? String { snapshot.path = path }
        templateSource = nil
        record = updated
        saved = snapshot
        if snapshot.path != previousPath && fields.path == previousPath { fields.path = snapshot.path }
        lastSaveError = nil
    }

    func unlock(_ key: String) async throws {
        guard needsPassword, !key.isEmpty else { return }
        var request = requestFor("get")
        request["password"] = key
        let output = try await checkedObject(request)
        guard output.string("kind") == "note", !output.flag("deleted"), output.flag("locked")
        else { throw EditorFailure("笔记状态已改变，请关闭后重新打开。") }
        password = key
        load(output)
    }

    func protect(_ next: String?) async throws {
        _ = try hostForSession()
        // 空白笔记可在输入任何内容前先设置密码，第一版直接采用独立保护。
        if id.isEmpty && flight == nil && !dirty {
            password = next
            return
        }
        try await flush()
        var request = requestFor("protect", withRevision: true)
        request.removeValue(forKey: "password")
        if let password { request["oldPassword"] = password }
        if let next { request["newPassword"] = next }
        let updated = try await checkedObject(request)
        password = next
        load(updated)
        await host?.refresh()
    }

    func restore(_ target: String) async throws {
        try await flush()
        var request = requestFor("restore", withRevision: true)
        request["targetRev"] = target
        let updated = try await checkedObject(request)
        load(updated)
        await host?.refresh()
    }

    func delete() async throws {
        try await flush()
        guard !retired, !id.isEmpty else { return }
        // 切回空页时宿主还会要求保存一次。删除期间暂停防抖，删除成功后永久停止写入。
        retired = true
        debounce?.cancel()
        do {
            _ = try await hostForSession().call(requestFor("delete", withRevision: true))
        } catch {
            retired = false
            schedule()
            throw error
        }
        _ = try hostForSession()
        await host?.refresh()
        _ = try hostForSession()
    }

    func history() async throws -> [Object] {
        try await flush()
        let current = rev
        let result = try await hostForSession().call(requestFor("history"))
        _ = try hostForSession()
        guard current == rev, let entries = result as? [Object] else { throw CancellationError() }
        return entries.filter { $0.string("id") == id && !$0.flag("deleted") }
    }

    func readAsset(_ assetID: String) async throws -> Object {
        let current = rev
        var get: Object = ["op": "get", "id": assetID]
        if let password { get["password"] = password }
        let asset = try await hostForSession().object(get)
        _ = try hostForSession()
        guard rev == current, asset.string("kind") == "asset", asset.string("id") == assetID,
              !asset.flag("deleted") else { throw EditorFailure("附件不可读取。") }
        return asset
    }

    func addAsset(_ attachment: IncomingAsset) async throws -> String {
        try await flush()
        let current = rev
        var save: Object = ["op": "save", "kind": "asset", "data": attachment.fields]
        if let password { save["password"] = password }
        let asset = try await hostForSession().object(save)
        _ = try hostForSession()
        guard rev == current, !asset.string("id").isEmpty, asset.string("kind") == "asset"
        else { throw EditorFailure("附件写入未确认。") }
        return attachment.markdown(assetID: asset.string("id"))
    }

    private func requestFor(_ op: String, withRevision: Bool = false) -> Object {
        var request: Object = ["op": op, "id": id]
        if withRevision { request["rev"] = rev }
        if let password { request["password"] = password }
        return request
    }

    private func checkedObject(_ request: Object) async throws -> Object {
        let expected = rev
        let result = try await hostForSession().object(request)
        _ = try hostForSession()
        guard expected == rev, result.string("id") == id, !result.string("rev").isEmpty
        else { throw EditorFailure("笔记版本已改变，请重新打开。") }
        return result
    }

    private func load(_ object: Object) {
        templateSource = nil
        displayID = UUID()
        record = object
        saved = NoteFields(object)
        fields = saved
        lastSaveError = nil
    }
}
