import XCTest
@testable import SuiLeaf

private actor MockVault: SuiTransport {
    var opened = true
    private(set) var reads = 0
    private(set) var locks = 0

    func start() async throws {}

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        switch request.string("op") {
        case "status": return ["unlocked":opened, "exists":true, "vaultId":"fake"] as Object
        case "notebooks": return [["id":"test","path":"读书"]]
        case "appearance": return ["mode":"system", "accent":"blue"]
        case "setAppearance": return request
        case "overview":
            reads += 1
            return [
                ["kind":"note","id":"a","date":"2026-01-05"],
                ["kind":"note","id":"b","date":"2026-01-05"],
                ["kind":"row","id":"c","locked":true],
                ["kind":"note","id":"d","deleted":true]
            ] as [Object]
        case "tables": return [["id":"ledger","kind":"table"]]
        case "lock":
            locks += 1
            opened = false
            return ["unlocked":false, "exists":true]
        case "verifyPassword":
            guard request.string("password") == "test-only" else { throw HostError("密码不正确") }
            return Object()
        default: throw HostError("意外的桥接请求")
        }
    }
}

final class VaultSessionTests: XCTestCase {
    @MainActor
    func testBackgroundDuringOpeningDoesNotPublishVaultContents() async {
        let bridge = MockVault()
        let model = SuiModel(bridge: bridge)
        await model.lock(privateOnFailure: true)
        await model.didUnlock()
        let locks = await bridge.locks
        let reads = await bridge.reads
        XCTAssertEqual(locks, 1)
        XCTAssertEqual(reads, 0)
        XCTAssertFalse(model.unlocked)
        XCTAssertTrue(model.notes.isEmpty)
    }

    func testBridgeRejectsInvalidResponsesAndRevokedRequests() throws {
        XCTAssertThrowsError(try LocalBridge.unpack(Data("[]".utf8)))
        XCTAssertThrowsError(try LocalBridge.unpack(Data(#"{"ok":true}"#.utf8)))
        XCTAssertThrowsError(try LocalBridge.unpack(Data(#"{"ok":false,"error":"错误"}"#.utf8)))
        let value = try LocalBridge.unpack(Data(#"{"ok":true,"data":{"exists":true}}"#.utf8))
        XCTAssertEqual((value as? Object)?.flag("exists"), true)
        let access = SessionPermit()
        try access.check()
        access.revoke()
        XCTAssertThrowsError(try access.check())
    }

    @MainActor
    func testLockRetiresAllSessionViewsAndIgnoresForeignStatus() async throws {
        let model = SuiModel(bridge: MockVault())
        await model.didUnlock()
        XCTAssertEqual(model.notes.count, 2)
        XCTAssertEqual(model.lockedRows.count, 1)
        XCTAssertEqual(model.trash.count, 1)
        XCTAssertEqual(model.tables.count, 1)
        model.applySyncStatus(["unlocked":true, "vaultId":"different", "syncing":true])
        XCTAssertFalse(model.status.flag("syncing"))
        model.openNote(try XCTUnwrap(model.notes.first))
        model.recoveryCode = "synthetic-test-value"
        let epoch = model.sessionEpoch
        await model.lock()
        XCTAssertFalse(model.unlocked)
        XCTAssertNil(model.presented)
        XCTAssertNil(model.recoveryCode)
        XCTAssertTrue(model.notes.isEmpty && model.lockedRows.isEmpty && model.trash.isEmpty && model.tables.isEmpty)
        XCTAssertNotEqual(epoch, model.sessionEpoch)
    }

    @MainActor
    func testFlushFailurePreventsDismissalAndRequiresPassword() async throws {
        let bridge = MockVault()
        let model = SuiModel(bridge: bridge)
        await model.didUnlock()
        model.openNote(try XCTUnwrap(model.notes.first))
        model.flush = { throw HostError("模拟磁盘空间不足") }
        await model.lock(privateOnFailure: true)
        let count = await bridge.locks
        XCTAssertEqual(count, 0)
        XCTAssertTrue(model.sealedFailure)
        XCTAssertNotNil(model.presented)
        do {
            _ = try await model.call(["op":"list"])
            XCTFail("安全遮罩状态只应允许密码验证")
        } catch is CancellationError {}
        do {
            try await model.returnToUnsavedDraft(password: "incorrect")
            XCTFail("错误密码不能返回未保存内容")
        } catch {}
        XCTAssertTrue(model.sealedFailure)
        try await model.returnToUnsavedDraft(password: "test-only")
        XCTAssertFalse(model.sealedFailure)
        XCTAssertNotNil(model.presented)
        model.flush = nil
        await model.lock()
        XCTAssertFalse(model.unlocked)
    }

    @MainActor
    func testPageSwitchFlushesAndRetainsFailedDraft() async throws {
        let model = SuiModel(bridge: MockVault())
        await model.didUnlock()
        XCTAssertEqual(model.notebooks.first?.string("path"), "读书")
        model.openNote(try XCTUnwrap(model.notes.first))
        let draftID = model.presented?.id
        model.flush = { throw HostError("写入失败") }
        await model.switchToNote([:])
        XCTAssertEqual(draftID, model.presented?.id)
        XCTAssertEqual(model.message, "写入失败")
        model.flush = {}
        await model.switchToNote(["path":"读书"])
        XCTAssertNotEqual(model.presented?.id, draftID)
        XCTAssertEqual(model.presented?.note.string("path"), "读书")
        XCTAssertNil(model.flush)
        await model.lock()
        XCTAssertTrue(model.notebooks.isEmpty)
    }

    @MainActor
    func testAppearanceAvailableWhenLocked() async {
        let model = SuiModel(bridge: MockVault())
        await model.start()
        XCTAssertEqual(model.appearance, LeafAppearance())
        let next = LeafAppearance(mode: .abyss, accent: .violet)
        await model.setAppearance(next)
        XCTAssertEqual(model.appearance, next)
        XCTAssertEqual(LeafAppearance(["mode":"future", "accent":"unknown"]), LeafAppearance())
    }

    @MainActor
    func testDraftRequiresExplicitSaveBeforeLeaving() async throws {
        let model = SuiModel(bridge: MockVault())
        await model.didUnlock()
        let form = UUID()
        model.markDraft(form, dirty: true)
        await model.lock(privateOnFailure: true)
        XCTAssertTrue(model.unlocked && model.sealedFailure)
        try await model.returnToUnsavedDraft(password: "test-only")
        model.markDraft(form, dirty: false)
        await model.lock()
        XCTAssertFalse(model.unlocked)
    }

    /// The single process-wide Rust bridge is opened only by this test, under a disposable root.
    @MainActor
    func testNativeRoundTripAndRecovery() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let model = SuiModel(bridge: LocalBridge(root: root))
        await model.start()
        XCTAssertTrue(model.ready)
        XCTAssertTrue(model.unlocked && model.autoOpen && model.canRestore)
        XCTAssertFalse(model.hasPassword)
        let privateRoot = root.appendingPathComponent("SuiLeaf", isDirectory: true)
        XCTAssertTrue(try privateRoot.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
        XCTAssertTrue(FileManager.default.fileExists(atPath: privateRoot.appendingPathComponent("vault").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: privateRoot.appendingPathComponent(".vault.local-access").path))
        let theme = LeafAppearance(mode: .abyss, accent: .rose)
        await model.setAppearance(theme)
        XCTAssertEqual(model.appearance, theme)
        try await model.prepareRestore()
        XCTAssertFalse(model.status.flag("exists"))
        try await model.openLocal()
        XCTAssertTrue(model.unlocked && model.autoOpen && model.canRestore)
        let password = UUID().uuidString
        try await model.setPassword(newPassword: password)
        let code = try XCTUnwrap(model.recoveryCode)
        model.recoveryCode = nil
        XCTAssertTrue(model.hasPassword)
        XCTAssertFalse(model.canRestore || model.autoOpen)
        try await model.setAutoOpen(true, password: password)
        await model.lock()
        XCTAssertFalse(model.unlocked)
        try await model.openLocal()
        try await model.setAutoOpen(false, password: password)
        await model.lock()
        XCTAssertFalse(model.autoOpen)
        _ = try await model.object(["op":"unlock", "password":password])
        await model.didUnlock()
        _ = try await model.object(["op":"createNotebook", "path":"小记"])
        await model.refresh()
        let folders = NotebookIndex([], scope: .recent, notebooks: model.notebooks).folders
        let folder = try XCTUnwrap(folders.first)
        let target = NotebookIconTarget(path: ["小记"], folder: folder, epoch: model.sessionEpoch,
                                        vaultID: model.status.string("vaultId"))
        let revision = model.mutationSignal
        let book = try await model.object(target.request("🎐", notes: [], notebooks: model.notebooks))
        XCTAssertGreaterThan(model.mutationSignal, revision)
        _ = try await model.object(["op":"renameNotebook", "path":"小记", "newPath":"随笔",
                                    "rev":book.string("rev")])
        await model.refresh()
        XCTAssertEqual(model.notebooks.first?.string("path"), "随笔")
        XCTAssertEqual(model.notebooks.first?.string("icon"), "🎐")
        XCTAssertTrue(model.notes.isEmpty)
        let entryPassword = UUID().uuidString
        let saved = try await model.object([
            "op":"save", "kind":"note", "password":entryPassword,
            "data":["title":"临时日记","date":"2026-03-02","body":"纸飞机 🪁"]
        ])
        let id = try XCTUnwrap(saved["id"] as? String)
        await model.refresh()
        let metadata = try XCTUnwrap(model.notes.first)
        XCTAssertTrue(metadata.flag("locked"))
        XCTAssertTrue(metadata.string("body").isEmpty && metadata.string("title").isEmpty)
        await model.lock()
        _ = try await model.object(["op":"recover", "code":code, "newPassword":UUID().uuidString])
        await model.didUnlock()
        do {
            _ = try await model.object(["op":"get","id":id])
            XCTFail("恢复库密码后仍需独立密码")
        } catch {}
        let content = try await model.object(["op":"get", "id":id, "password":entryPassword])
        XCTAssertEqual(content.string("body"), "纸飞机 🪁")
        try await checkDocumentTree(model)
        await model.lock()
    }

    @MainActor
    private func checkDocumentTree(_ model: SuiModel) async throws {
        let diary = NoteDraft(["date":"2030-05-28"])
        diary.attach(model)
        diary.fields.body = "春雨"
        try await diary.flush()
        XCTAssertEqual(diary.fields.path, "日记")
        let month = try await model.object(["op":"get", "id":diary.parentID])
        XCTAssertEqual(month.string("title"), "5月")
        let year = try await model.object(["op":"get", "id":month.string("parentId")])
        XCTAssertEqual(year.string("title"), "2030年")
        diary.fields.title = "晴朗"
        try await diary.flush()
        XCTAssertEqual(diary.parentID, month.string("id"))
        await model.refresh()
        model.createChild(of: diary.record)
        let page = try XCTUnwrap(model.presented)
        XCTAssertEqual(page.parentRevision, diary.rev)
        let child = NoteDraft(page.note, parentRevision: page.parentRevision)
        child.attach(model)
        child.fields.title = "早市"
        child.fields.body = "麦面包"
        try await child.flush()
        XCTAssertEqual(child.fields.path, "日记")
        await model.refresh()
        let old = LibraryNote(child.record)
        try await model.setDocumentIcon("🥖", on: old)
        let saved = try await model.object(["op":"get", "id":child.id])
        XCTAssertEqual(saved.string("parentId"), diary.id)
        XCTAssertEqual(saved.string("icon"), "🥖")
        XCTAssertEqual(saved.string("body"), "麦面包")
        for (key, expected) in [("面包", [child.id]), ("纸飞机", [])] {
            let request = QuickRequest(query:key, scope:.all, vault:model.status.string("vaultId"),
                                       epoch:model.sessionEpoch, generation:model.generation)
            let response = try await model.call(request.command)
            let hits = try XCTUnwrap(response as? [Object])
            XCTAssertEqual(request.results(hits, current:model.notes).map(\.id), expected)
            XCTAssertTrue(hits.allSatisfy { $0["body"] == nil })
        }
        do {
            try await model.setDocumentIcon("☀️", on: old)
            XCTFail("旧修订不能覆盖新图标")
        } catch {}
        model.createChild(of: old.object)
        XCTAssertEqual(model.presented?.id, page.id)
        XCTAssertNotNil(model.message)
        let tree = NotebookTree(model.notes.map(LibraryNote.init))
        let chain = tree.rows(currentID: child.id, expansion: [:])
        XCTAssertEqual(chain.map(\.depth), [0, 1, 2, 3])
        XCTAssertEqual(chain.last?.note.icon, "🥖")
        try await checkTreeMoves(model)
        try await checkWritingTools(model)
        let imported = try await model.object([
            "op":"save", "kind":"note", "data":["siyuanId":"local-fixture", "icon":"1f33f", "title":"散记"]
        ])
        await model.refresh()
        model.openNote(imported)
        let projected = try XCTUnwrap(model.presented?.note)
        XCTAssertEqual(projected.string("icon"), "🌿")
        let editing = NoteDraft(projected)
        editing.attach(model)
        model.flush = { try await editing.flush() }
        editing.fields.body = "锁定前的输入"
        await model.lock()
        XCTAssertFalse(model.unlocked)
        XCTAssertFalse(editing.dirty)
        XCTAssertEqual(editing.record.string("icon"), "1f33f")
    }

    @MainActor
    private func checkTreeMoves(_ model: SuiModel) async throws {
        let book = try await model.object(["op":"createNotebook", "path":"练习"])
        let destination = TreeItem(kind: "notebook", id: book.string("id"), rev: book.string("rev"), path: "练习")
        let first = try await model.object(["op":"save", "kind":"note", "data":["path":"练习","title":"5月"]])
        let next = try await model.object(["op":"save", "kind":"note", "data":["title":"10月"]])
        await model.refresh()
        let source = try XCTUnwrap(TreeItem(note: LibraryNote(next)))
        _ = try await model.moveTree(source, to: destination, position: "inside", session: TreeSession(model: model))
        let moved = try XCTUnwrap(model.notes.first { $0.string("id") == source.id })
        XCTAssertEqual(moved.string("path"), destination.path)
        let current = try XCTUnwrap(TreeItem(note: LibraryNote(moved)))
        let target = try XCTUnwrap(TreeItem(note: LibraryNote(first)))
        _ = try await model.moveTree(current, to: target, position: "before", session: TreeSession(model: model))
        let pages = NotebookIndex(model.notes, scope: .tree, path: ["练习"]).notes
        XCTAssertEqual(NotebookTree(pages).rows(currentID: "", expansion: [:]).map(\.id), [current.id, target.id])
        let plan = try await model.trashPlan(destination, session: TreeSession(model: model))
        XCTAssertEqual(NotebookIndex(model.notes, scope: .tree, path: ["练习"]).notes.count, 2)
        _ = try await model.trashTree(plan)
        XCTAssertFalse(model.bookOrder.contains("练习"))
        XCTAssertEqual(model.trash.filter { [target.id, current.id].contains($0.string("id")) }.count, 2)
        let undo = try XCTUnwrap(model.treeUndo)
        XCTAssertEqual(undo.count, 3)
        try await model.undoTrash(undo)
        XCTAssertNil(model.treeUndo)
        XCTAssertTrue(model.bookOrder.contains("练习"))
        XCTAssertEqual(NotebookIndex(model.notes, scope: .tree, path: ["练习"]).notes.count, 2)
    }

    @MainActor
    private func checkWritingTools(_ model: SuiModel) async throws {
        let source = NoteDraft([:])
        source.attach(model)
        source.fields.title = "每日记录"
        source.fields.body = "{{date}} · {{weekday}}"
        try await source.flush()
        let scope = try WritingScope(source)
        let previous = try await scope.dailyTemplate()
        try await scope.changeTemplate(previous: previous, useCurrent: true)
        let day = NoteDraft(["date":"2028-02-29"])
        day.attach(model)
        try await day.prepareDiary { true }
        XCTAssertEqual(day.fields.body, "2028-02-29 · 星期二")
        XCTAssertFalse(day.dirty)
        try await day.flush()
        XCTAssertTrue(day.id.isEmpty)
        let candidates = try await WritingScope(day).suggestions(query: "每日记录", today: day.date)
        let target = try XCTUnwrap(candidates.first)
        let link = try await WritingScope(day).insertion(for: target)
        day.fields.body += "\n" + link
        try await day.flush()
        let references = try await WritingScope(day).links()
        XCTAssertEqual(references.items("outgoing").map { $0.string("id") }, [source.id])
        let backlinks = try await scope.links()
        XCTAssertEqual(backlinks.items("incoming").map { $0.string("id") }, [day.id])
        let same = NoteDraft(["date":day.date])
        same.attach(model)
        try await same.prepareDiary { true }
        XCTAssertEqual(same.fields.body, "")
        let after = try await scope.suggestions(query: "明天", today: day.date)
        let choice = try XCTUnwrap(after.first)
        XCTAssertTrue(choice.flag("create"))
        XCTAssertEqual(choice.string("date"), "2028-03-01")
        let daily = try await scope.insertion(for: choice)
        let another = try await scope.insertion(for: choice)
        XCTAssertEqual(daily, another)
        let stale = NoteDraft(["date":"2028-03-03"])
        stale.attach(model)
        try await stale.prepareDiary { true }
        stale.fields.body += "\n不丢草稿"
        let current = try await scope.dailyTemplate()
        try await scope.changeTemplate(previous: current, useCurrent: false)
        do { try await stale.flush(); XCTFail("停用模板后，旧草稿不应直接写入") } catch {}
        XCTAssertTrue(stale.dirty && stale.id.isEmpty && stale.fields.body.contains("不丢草稿"))
        stale.clear()
        await model.refresh()
        model.openNote(source.record)
        model.openNote(day.record)
        await model.goBack()
        XCTAssertEqual(model.presented?.note.string("id"), source.id)
        await model.goForward()
        XCTAssertEqual(model.presented?.note.string("id"), day.id)
    }
}
