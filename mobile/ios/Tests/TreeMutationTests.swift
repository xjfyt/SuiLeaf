import XCTest
@testable import SuiLeaf

private actor TreeTransport: SuiTransport {
    private var notes: [Object] = [
        ["kind":"note", "id":"page", "rev":"r1", "path":"手记", "updatedAt":"2026-01-02", "treeOrder":1],
        ["kind":"note", "id":"child", "rev":"r2", "path":"手记", "parentId":"page", "updatedAt":"2026-01-01", "treeOrder":0]
    ]
    private var books: [Object] = [["kind":"notebook", "id":"book", "path":"手记", "rev":"r3"]]
    private var token = "first"
    private var failTrash = false
    private(set) var writes = [Object]()

    func start() async throws {}

    func change(_ changes: Object) { notes[1].merge(changes) { _, new in new } }
    func replaceTree() { token = "new-tree" }
    func refuseTrash() { failTrash = true }

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        let plan: Object = ["notes":2, "notebooks":1, "tables":0, "ids":["book","page","child"],
                            "skippedLocked":1, "skippedConflicts":2, "token":"batch"]
        switch request.string("op") {
        case "status": return ["unlocked":true, "vaultId":"local"] as Object
        case "tables": return [Object]()
        case "overview", "sidebar":
            if request.string("op") == "overview" && !request.flag("includeBooks") { throw HostError("缺少笔记本") }
            return ["notes":notes, "notebooks":books, "bookOrder":["项目","手记"], "treeToken":token] as Object
        case "moveTree":
            writes.append(request)
            token += "-moved"
            return ["updated":0, "skippedLocked":0, "skippedConflicts":0]
        case "trashPlan": return plan
        case "trashTree":
            guard !failTrash, request.string("token") == "batch" else { throw HostError("回收范围已变更") }
            writes.append(request)
            notes = notes.map { ["id":$0.string("id"), "kind":"note", "deleted":true] }
            books = []
            token = "removed"
            return plan
        case "lock": return ["unlocked":false]
        default: throw HostError("意外请求")
        }
    }
}

final class TreeMutationTests: XCTestCase {
    private let book = TreeItem(kind: "notebook", id: "book", rev: "r3", path: "手记")
    private let implicitBook = TreeItem(kind: "notebook", id: "", rev: "", path: "项目")
    private let child = TreeItem(kind: "note", id: "child", rev: "r2", path: "手记", parentID: "page")

    func testUndoRequiresTheCompleteSetOfUnchangedTombstones() throws {
        let entries = [["id":"parent", "rev":"a"], ["id":"child", "rev":"b"]]
        let ids: Set<String> = ["parent", "child"]
        let batch = try XCTUnwrap(TreeUndo(["undo":entries], expected: ids))
        let trash: [Object] = [["id":"child", "rev":"b", "deleted":true], ["id":"parent", "rev":"a", "deleted":true]]
        XCTAssertTrue(batch.available(in: trash))
        XCTAssertFalse(batch.available(in: [trash[0]]))
        for change: Object in [["rev":"new"], ["locked":true], ["conflict":true], ["deleted":false]] {
            var latest = trash
            latest[0].merge(change) { _, new in new }
            XCTAssertFalse(batch.available(in: latest))
        }
        XCTAssertNil(TreeUndo(["undo":[entries[0], entries[0]]], expected: ids))
        XCTAssertNil(TreeUndo(["undo":[entries[1]]], expected: ids))
    }

    @MainActor
    func testMoveAndResetUseFreshSnapshotAndKeepRecentOrder() async throws {
        let transport = TreeTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        XCTAssertEqual(model.bookOrder, ["项目","手记"])
        var flushed = 0
        model.flush = { flushed += 1 }
        let signal = model.mutationSignal
        _ = try await model.moveTree(child, to: implicitBook, position: "inside", session: TreeSession(model: model))
        _ = try await model.moveTree(book, to: .root, position: "reset", session: TreeSession(model: model))
        XCTAssertEqual(flushed, 2)
        XCTAssertEqual(model.mutationSignal, signal + 2)
        XCTAssertEqual(model.notes.map { $0.string("id") }, ["page","child"])
        let writes = await transport.writes
        XCTAssertEqual(writes.count, 2)
        let move = try XCTUnwrap(writes.first)
        XCTAssertEqual(move.string("treeToken"), "first")
        XCTAssertEqual(move.string("vaultId"), "local")
        XCTAssertEqual((move["source"] as? Object)?.string("rev"), "r2")
        XCTAssertEqual((move["target"] as? Object)?.string("path"), "项目")
        XCTAssertEqual(writes.last?.string("treeToken"), "first-moved")
        XCTAssertNil(writes.last?["target"])
        await model.lock()
        XCTAssertTrue(model.bookOrder.isEmpty && model.treeToken.isEmpty)
    }

    @MainActor
    func testRechecksTokenParentRevisionAndProtectionBeforeMoving() async {
        for change: Object in [["parentId":"other"], ["rev":"r4"], ["locked":true], ["conflict":true], ["deleted":true], [:]] {
            let transport = TreeTransport()
            let model = SuiModel(bridge: transport)
            await model.didUnlock()
            let session = TreeSession(model: model)
            if change.isEmpty { await transport.replaceTree() } else { await transport.change(change) }
            do {
                _ = try await model.moveTree(child, to: .root, position: "inside", session: session)
                XCTFail("过期的目录身份不能写入")
            } catch {}
            let writes = await transport.writes
            XCTAssertTrue(writes.isEmpty)
        }
    }

    @MainActor
    func testCancelAndStaleConfirmationDoNotDeleteAnything() async throws {
        let transport = TreeTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let plan = try await model.trashPlan(book, session: TreeSession(model: model))
        XCTAssertTrue(plan.message.contains("1 个笔记本"))
        XCTAssertTrue(plan.message.contains("2 篇笔记"))
        XCTAssertTrue(plan.message.contains("全库跳过"))
        await model.refresh()
        do { _ = try await model.trashTree(plan); XCTFail("刷新后需重新确认") } catch {}
        let next = try await model.trashPlan(book, session: TreeSession(model: model))
        model.flush = { throw HostError("模拟保存失败") }
        do { _ = try await model.trashTree(next); XCTFail("草稿保存失败不得回收") } catch {}
        let writes = await transport.writes
        XCTAssertTrue(writes.isEmpty)
        XCTAssertEqual(model.notes.count, 2)
    }

    @MainActor
    func testOnlyAConfirmedSuccessfulBatchRetiresTheCurrentPage() async throws {
        let transport = TreeTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        model.openNote(["id":"child"])
        let current = model.presented?.id
        let plan = try await model.trashPlan(book, session: TreeSession(model: model))
        XCTAssertEqual(model.presented?.id, current)
        let signal = model.mutationSignal
        _ = try await model.trashTree(plan)
        XCTAssertEqual(model.mutationSignal, signal + 1)
        XCTAssertTrue(model.currentNoteID.isEmpty && model.notes.isEmpty)
        XCTAssertNil(model.presented)
        XCTAssertEqual(model.trash.count, 2)
        XCTAssertFalse(model.switching)
        let writes = await transport.writes
        XCTAssertEqual(writes.first?.string("token"), "batch")
        XCTAssertEqual(writes.first?.string("rev"), "r3")
    }

    @MainActor
    func testTrashFailureAndSessionChangeKeepCurrentEditor() async throws {
        let transport = TreeTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        model.openNote(["id":"page"])
        let current = model.presented?.id
        let plan = try await model.trashPlan(book, session: TreeSession(model: model))
        await transport.refuseTrash()
        do { _ = try await model.trashTree(plan); XCTFail("模拟回收冲突应失败") } catch {}
        XCTAssertEqual(model.presented?.id, current)
        XCTAssertFalse(model.switching)
        await model.lock()
        await model.didUnlock()
        do { _ = try await model.trashTree(plan); XCTFail("旧会话不得继续回收") } catch {}
        let writes = await transport.writes
        XCTAssertTrue(writes.isEmpty)
    }
}
