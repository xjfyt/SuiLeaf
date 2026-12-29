import XCTest
@testable import SuiLeaf

private actor NavigationVault: SuiTransport {
    private var pages: [Object] = ["a", "b", "c"].map { id in
        ["kind":"note", "id":id, "rev":"1", "body":"书📘签", "locked":false, "deleted":false]
    }

    func start() async throws {}

    func update(_ id: String, with fields: Object) {
        guard let index = pages.firstIndex(where: { $0.string("id") == id }) else { return }
        pages[index].merge(fields) { _, new in new }
    }

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        switch request.string("op") {
        case "status": return ["unlocked":true, "exists":true, "vaultId":"synthetic"] as Object
        case "notebooks", "tables": return [Object]()
        case "overview": return pages
        case "metadata":
            guard request.string("vaultId") == "synthetic",
                  let page = pages.first(where: { $0.string("id") == request.string("id") })
            else { throw HostError("无法读取测试记录") }
            return page.filter { $0.key != "body" }
        case "lock": return ["unlocked":false]
        case "createDailyLink": return Object()
        default: throw HostError("意外的桥接请求")
        }
    }
}

final class NavigationHistoryTests: XCTestCase {
    private let location = NotePosition(id: "a", rev: "1", selection: NSRange(location: 1, length: 2),
                                        offset: 125, preview: true, block: 4)

    @MainActor
    func testRestoresOnlyPositionsAndForksOnSuccessfulOpen() async {
        let model = SuiModel(bridge: NavigationVault())
        await model.didUnlock()
        model.openNote(["id":"a"])
        model.capturePosition = { self.location }
        await model.switchToNote(["id":"b"])
        XCTAssertTrue(model.canGoBack)
        let b = model.presented?.id
        model.flush = { throw HostError("保存失败") }
        await model.goBack()
        XCTAssertEqual(model.presented?.id, b)
        XCTAssertTrue(model.canGoBack)
        XCTAssertFalse(model.canGoForward)
        model.flush = {}
        await model.goBack()
        XCTAssertEqual(model.presented?.position, location)
        XCTAssertFalse(model.canGoBack)
        await model.goForward()
        XCTAssertEqual(model.currentNoteID, "b")
        await model.goBack()
        XCTAssertEqual(model.presented?.position, location)
        await model.switchToNote(["id":"unavailable"])
        XCTAssertEqual(model.currentNoteID, "a")
        XCTAssertTrue(model.canGoForward)
        await model.switchToNote(["id":"c"])
        XCTAssertFalse(model.canGoForward)
        XCTAssertTrue(model.canGoBack)
        model.capturePosition = { nil }
        await model.lock()
        XCTAssertFalse(model.canGoBack || model.canGoForward)
        XCTAssertNil(model.capturePosition)
    }

    @MainActor
    func testRevisionChangeReopensLatestWithoutOldSelection() async {
        let bridge = NavigationVault()
        let model = SuiModel(bridge: bridge)
        await model.didUnlock()
        model.openNote(["id":"a"])
        model.capturePosition = { self.location }
        await model.switchToNote(["id":"b"])
        await bridge.update("a", with: ["rev":"2", "body":"新"])
        await model.goBack()
        XCTAssertEqual(model.currentNoteID, "a")
        XCTAssertEqual(model.presented?.note.string("body"), "新")
        XCTAssertNil(model.presented?.position)
    }

    @MainActor
    func testFirstSaveGetsAnIdentityButLockDuringNavigationCancelsTheSwitch() async {
        let model = SuiModel(bridge: NavigationVault())
        await model.didUnlock()
        model.openNote([:])
        model.flush = { [weak model] in model?.currentNoteID = "a" }
        model.capturePosition = { self.location }
        await model.switchToNote(["id":"b"])
        XCTAssertTrue(model.canGoBack)
        model.flush = { [weak model] in
            model?.flush = nil
            await model?.lock()
        }
        await model.goBack()
        XCTAssertFalse(model.unlocked)
        XCTAssertNil(model.presented)
        XCTAssertFalse(model.canGoBack || model.canGoForward)
    }

    @MainActor
    func testInaccessibleTargetNeverOpensFromDirectoryCache() async {
        for key in ["locked", "deleted", "conflict"] {
            let bridge = NavigationVault()
            let model = SuiModel(bridge: bridge)
            await model.didUnlock()
            model.openNote(["id":"a"])
            await model.switchToNote(["id":"b"])
            await bridge.update("a", with: [key:true])
            await model.goBack()
            XCTAssertEqual(model.currentNoteID, "b")
            XCTAssertFalse(model.canGoBack || model.canGoForward)
        }
    }

    @MainActor
    func testProtectedPageSkippedAndBackgroundRefreshPrunesHistory() async throws {
        let bridge = NavigationVault()
        await bridge.update("b", with: ["locked":true])
        let model = SuiModel(bridge: bridge)
        await model.didUnlock()
        model.openNote(["id":"a"])
        await model.switchToNote(["id":"b"])
        await model.switchToNote(["id":"c"])
        await model.goBack()
        XCTAssertEqual(model.currentNoteID, "a")
        XCTAssertTrue(model.canGoForward)
        await bridge.update("c", with: ["deleted":true])
        await model.refresh()
        XCTAssertFalse(model.canGoForward)
        let signal = model.mutationSignal
        _ = try await model.call(["op":"createDailyLink", "vaultId":"synthetic", "date":"2026-12-29"])
        XCTAssertEqual(model.mutationSignal, signal + 1)
    }
}
