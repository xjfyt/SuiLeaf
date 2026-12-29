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
