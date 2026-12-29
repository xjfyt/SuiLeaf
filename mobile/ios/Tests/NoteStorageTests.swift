import XCTest
@testable import SuiLeaf

private actor NoteTransport: SuiTransport {
    private(set) var writes: [Object] = []
    private(set) var deletions: [Object] = []
    private var fail = false

    func start() async throws {}
    func failNext() { fail = true }

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        switch request.string("op") {
        case "status": return ["unlocked": true]
        case "overview", "tables", "notebooks": return [Object]()
        case "delete":
            deletions.append(request)
            return ["deleted": true]
        case "save":
            writes.append(request)
            if fail {
                fail = false
                throw HostError("模拟磁盘写入失败")
            }
            var data = try XCTUnwrap(request["data"] as? Object)
            data["id"] = "note_1"
            data["kind"] = "note"
            data["rev"] = "revision_\(writes.count)"
            return data
        default: throw HostError("意外调用")
        }
    }
}

final class NoteStorageTests: XCTestCase {
    @MainActor
    func testIncrementalSavingAndNoEmptyDiary() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let draft = NoteDraft(["date": "2026-03-02", "extensions": ["preserved": true]])
        draft.attach(model)
        try await draft.flush()
        let none = await transport.writes
        XCTAssertTrue(none.isEmpty)
        draft.fields.body = "正文"
        let first = Task { try await draft.flush() }
        let second = Task { try await draft.flush() }
        try await first.value
        try await second.value
        XCTAssertEqual(draft.id, "note_1")
        draft.fields.tags = "随笔， 笔记, "
        try await draft.flush()
        let writes = await transport.writes
        XCTAssertEqual(writes.count, 2)
        XCTAssertNil(writes.first?["rev"])
        XCTAssertEqual(writes.first?.flag("diaryTree"), true)
        XCTAssertNil(writes.last?["diaryTree"])
        XCTAssertEqual(writes.last?.string("rev"), "revision_1")
        let payload = try XCTUnwrap(writes.last?["data"] as? Object)
        XCTAssertEqual(payload.string("date"), "2026-03-02")
        XCTAssertEqual(payload["tags"] as? [String], ["随笔", "笔记"])
        XCTAssertEqual((payload["extensions"] as? Object)?.flag("preserved"), true)
        XCTAssertNil(payload["rev"])
        XCTAssertFalse(draft.dirty)
        draft.clear()
        XCTAssertEqual(draft.fields.body, "")
    }

    @MainActor
    func testChildRevisionDoesNotLeakIntoDataOrLaterSaves() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let page = NoteDraft(["parentId":"P", "path":"行程"], parentRevision: "r2")
        page.attach(model)
        try await page.flush()
        let initial = await transport.writes
        XCTAssertTrue(initial.isEmpty)
        page.fields.title = "山路"
        page.fields.icon = "⛰️"
        try await page.flush()
        page.fields.icon = ""
        try await page.flush()
        let writes = await transport.writes
        XCTAssertEqual(writes.count, 2)
        XCTAssertEqual(writes[0].string("parentRev"), "r2")
        XCTAssertNil(writes[1]["parentRev"])
        let first = try XCTUnwrap(writes[0]["data"] as? Object)
        let last = try XCTUnwrap(writes[1]["data"] as? Object)
        XCTAssertNil(first["parentRev"])
        XCTAssertNil(first["path"])
        XCTAssertEqual(first.string("parentId"), "P")
        XCTAssertEqual(first.string("icon"), "⛰️")
        XCTAssertEqual(last.string("parentId"), "P")
        XCTAssertEqual(last["icon"] as? String, "")
    }

    @MainActor
    func testDetachedCopyKeepsTextAfterParentChange() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let page = NoteDraft(["parentId":"p", "path":"行程"], parentRevision: "r2")
        page.attach(model)
        await transport.failNext()
        page.fields.body = "仍有草稿"
        do { try await page.flush(); XCTFail("过期操作应失败") } catch {}
        XCTAssertTrue(page.dirty)
        try await page.copyAfterFailure()
        let writes = await transport.writes
        let copy = try XCTUnwrap(writes.last)
        let data = try XCTUnwrap(copy["data"] as? Object)
        XCTAssertNil(copy["parentRev"])
        XCTAssertNil(data["parentId"])
        XCTAssertEqual(data.string("body"), "仍有草稿")
        XCTAssertEqual(data.string("path"), "行程")
    }

    func testEditingANoteNeverStoresTheDirectoryRank() {
        let source: Object = ["id":"daily", "treeOrder":0, "parentId":"month", "date":"2026-01-02"]
        var fields = NoteFields(source)
        fields.body = "补记"
        let saved = fields.merging(into: source)
        XCTAssertNil(saved["treeOrder"])
        XCTAssertEqual(saved.string("date"), "2026-01-02")
        XCTAssertEqual(saved.string("parentId"), "month")
    }

    func testEditingAnImportedChildPreservesOriginalPath() {
        let source: Object = ["id":"i","path":"行程","storedPath":"行程/夏天",
                              "sourcePath":"行程/夏天","parentId":"p","icon":"🌿"]
        let original: Object = ["id":"i","path":"行程/夏天","parentId":"p","icon":"1f33f"]
        var fields = NoteFields(source)
        fields.title = "云朵"
        let data = fields.merging(into: source, original: original)
        XCTAssertEqual(data.string("path"), "行程/夏天")
        XCTAssertNil(data["sourcePath"])
        XCTAssertEqual(data.string("icon"), "1f33f")
        XCTAssertNil(data["storedPath"])
        XCTAssertEqual(data.string("parentId"), "p")
    }

    @MainActor
    func testFailedWritePreservesBodyAndRevision() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let draft = NoteDraft(["id": "note_1", "rev": "base", "kind": "note"])
        draft.attach(model)
        draft.fields.body = "待保存的内容"
        await transport.failNext()
        do {
            try await draft.flush()
            XCTFail("模拟错误应该传回调用者")
        } catch {
            XCTAssertTrue(draft.dirty)
            XCTAssertEqual(draft.rev, "base")
            XCTAssertEqual(draft.fields.body, "待保存的内容")
        }
        try await draft.flush()
        XCTAssertNil(draft.lastSaveError)
        XCTAssertFalse(draft.dirty)
    }

    @MainActor
    func testNewPrivateNoteHasProtectionOnFirstWrite() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let draft = NoteDraft([:])
        draft.attach(model)
        let simulatedPassword = UUID().uuidString
        try await draft.protect(simulatedPassword)
        draft.fields.body = "合成测试"
        try await draft.flush()
        let writes = await transport.writes
        XCTAssertEqual(writes.count, 1)
        XCTAssertEqual(writes.first?.string("password"), simulatedPassword)
        XCTAssertNil((writes.first?["data"] as? Object)?["password"])
        draft.clear()
        XCTAssertNil(draft.password)
    }

    @MainActor
    func testLibraryRenameRefreshesCleanDraftAndRejectsOverwritingLocalChanges() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let draft = NoteDraft(["id": "note_1", "kind": "note", "rev": "v1", "path": "旧名", "body": "随笔"])
        draft.attach(model)
        var updated: Object = ["id": "note_1", "kind": "note", "rev": "v2", "path": "新名", "body": "随笔"]
        XCTAssertTrue(draft.adoptLibraryRecord(updated))
        XCTAssertEqual(draft.fields.path, "新名")
        XCTAssertFalse(draft.dirty)
        draft.fields.body = "尚未保存"
        updated["rev"] = "v3"
        XCTAssertFalse(draft.adoptLibraryRecord(updated))
        XCTAssertEqual(draft.fields.body, "尚未保存")
        try await draft.flush()
        let requests = await transport.writes
        XCTAssertEqual(requests.last?.string("rev"), "v2")
    }

    @MainActor
    func testReturningFromLibraryDropsPlaintextIfNowLocked() async {
        let model = SuiModel(bridge: NoteTransport())
        await model.didUnlock()
        let draft = NoteDraft(["id": "note_1", "kind": "note", "rev": "v1", "body": "原文"])
        draft.attach(model)
        let locked: Object = ["id": "note_1", "kind": "note", "rev": "v2", "locked": true, "body": "不应泄露"]
        XCTAssertTrue(draft.adoptLibraryRecord(locked))
        XCTAssertTrue(draft.needsPassword)
        XCTAssertEqual(draft.fields.body, "")
        XCTAssertNil(draft.record["body"])
    }

    @MainActor
    func testDeletePreventsLateInputBeingSavedWhenReturningToBlankPage() async throws {
        let transport = NoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let draft = NoteDraft([:])
        draft.attach(model)
        model.flush = { try await draft.flush() }
        draft.fields.body = "删除前的正文"
        try await draft.delete()
        draft.fields.body = "输入法迟到的回调"
        try await model.flush?()
        let deletions = await transport.deletions
        let writes = await transport.writes
        XCTAssertEqual(deletions.count, 1)
        XCTAssertEqual(deletions.first?.string("id"), "note_1")
        XCTAssertEqual(deletions.first?.string("rev"), "revision_1")
        XCTAssertEqual(writes.count, 1)
    }

    func testTableEmbedProducesStandaloneMarkdownBlock() async {
        let source = "上文" + NoteFields.tableEmbed("table_12") + "下文"
        let tables = await NoteTableReference.scan(source)
        XCTAssertEqual(tables.map(\.id), ["table_12"])
        XCTAssertEqual(source, "上文\n![[table:table_12]]\n下文")
    }

    func testAttachmentNameDoesNotInjectSecondLink() {
        let asset = IncomingAsset(name: "图](asset://bad)[注\n.png", mime: "image/png", bytes: Data())
        let text = asset.markdown(assetID: "pic1")
        XCTAssertFalse(text.contains("\n"))
        XCTAssertFalse(text.contains("](asset://bad)"))
        XCTAssertTrue(text.hasSuffix("](asset://pic1)"))
    }
}
