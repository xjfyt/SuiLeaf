import XCTest
@testable import SuiLeaf

/// Only operation names are recorded. No keychain, files or shared Rust session.
private actor LocalAccessFixture: SuiTransport {
    private var exists: Bool
    private var local: Bool
    private var password: String?
    private var opened = false
    private var failStatusOnce = false
    private var nextParkingWillClose: Bool?
    private let containsNote: Bool
    private(set) var calls: [String] = []

    init(existing: Bool = false, local: Bool = false, password: String? = nil, containsNote: Bool = false) {
        exists = existing
        self.local = local
        self.password = password
        self.containsNote = containsNote
    }

    private var status: Object {
        ["exists":exists, "unlocked":opened, "vaultId":exists ? "fixture" : "",
         "hasPassword":password != nil, "autoOpen":local,
         "canRestore":opened && local && password == nil && !containsNote]
    }

    func start() async throws {}

    func interruptNextStatus() { failStatusOnce = true }
    func interruptNextParking(closing: Bool) { nextParkingWillClose = closing }

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        let operation = request.string("op")
        calls.append(operation)
        switch operation {
        case "status":
            if failStatusOnce {
                failStatusOnce = false
                throw HostError("设备尚未解锁")
            }
            return status
        case "appearance": return ["mode":"light", "accent":"blue"]
        case "openLocal":
            guard !exists || local else { return status }
            exists = true
            opened = true
            local = true
            return status
        case "lock":
            opened = false
            return status
        case "overview", "tables", "notebooks":
            guard opened else { throw HostError("锁定时访问目录") }
            if operation == "overview" && containsNote {
                return [["kind":"note", "id":"n1", "rev":"v1", "locked":true]] as [Object]
            }
            return [Object]()
        case "verifyLocal":
            guard opened, local else { throw HostError("本机未获授权") }
            return status
        case "prepareRestore":
            guard status.flag("canRestore") else { throw HostError("不能替换已有资料") }
            if let closing = nextParkingWillClose {
                nextParkingWillClose = nil
                opened = !closing
                throw HostError("无法移动空白库")
            }
            exists = false
            opened = false
            local = false
            return status
        case "setPassword", "allowLocal", "requirePassword", "verifyPassword":
            guard opened else { throw HostError("未打开笔记库") }
            if let password, password != request.string("password") { throw HostError("验证失败") }
            if operation == "setPassword" {
                let first = password == nil
                let next = request.string("newPassword")
                guard next.count >= 8 else { throw HostError("密码过短") }
                password = next
                local = false
                var result = status
                if first { result["recoveryCode"] = UUID().uuidString }
                return result
            }
            guard password != nil else { throw HostError("没有设置密码") }
            if operation != "verifyPassword" { local = operation == "allowLocal" }
            return status
        default: throw HostError("未预期的操作")
        }
    }
}

final class LocalAccessTests: XCTestCase {
    @MainActor
    func testStartFailureCanBeRetriedAfterDismissingAlert() async {
        let fixture = LocalAccessFixture()
        await fixture.interruptNextStatus()
        let model = SuiModel(bridge: fixture)
        await model.start()
        model.message = nil
        XCTAssertTrue(model.startFailed)
        XCTAssertFalse(model.ready || model.unlocked)
        await model.start()
        XCTAssertTrue(model.ready && model.unlocked)
        XCTAssertFalse(model.startFailed)
    }

    @MainActor
    func testParkingFailureRetainsReopenedOriginalSession() async {
        let fixture = LocalAccessFixture()
        let model = SuiModel(bridge: fixture)
        await model.start()
        let epoch = model.sessionEpoch
        await fixture.interruptNextParking(closing: false)
        do {
            try await model.prepareRestore()
            XCTFail("写入失败时不能进入恢复")
        } catch {}
        XCTAssertTrue(model.unlocked && model.canRestore)
        XCTAssertFalse(model.restoringLocal)
        XCTAssertEqual(model.sessionEpoch, epoch)
        let calls = await fixture.calls
        XCTAssertEqual(calls.suffix(2), ["prepareRestore", "status"])
    }

    @MainActor
    func testParkingFailureRetiresClosedSessionAndPreservesLocalVault() async throws {
        let fixture = LocalAccessFixture()
        let model = SuiModel(bridge: fixture)
        await model.start()
        let epoch = model.sessionEpoch
        await fixture.interruptNextParking(closing: true)
        do {
            try await model.prepareRestore()
            XCTFail("空白库保留失败时不能进入恢复")
        } catch {}
        XCTAssertFalse(model.unlocked || model.restoringLocal)
        XCTAssertNotEqual(model.sessionEpoch, epoch)
        XCTAssertTrue(model.status.flag("exists") && model.autoOpen)
        XCTAssertNotNil(model.message)
        try await model.openLocal()
        XCTAssertTrue(model.unlocked && model.canRestore)
    }

    @MainActor
    func testFirstLaunchOpensOnceAndManualLockRequiresExplicitResume() async throws {
        let fixture = LocalAccessFixture()
        let model = SuiModel(bridge: fixture)
        await model.start()
        XCTAssertTrue(model.ready && model.unlocked && model.autoOpen && model.canRestore)
        XCTAssertFalse(model.hasPassword)
        XCTAssertNil(model.recoveryCode)
        await model.lock()
        await model.start()
        XCTAssertFalse(model.unlocked)
        let before = await fixture.calls
        XCTAssertEqual(before.filter { $0 == "openLocal" }.count, 1)
        XCTAssertFalse(before.contains("create"))
        try await model.openLocal()
        XCTAssertTrue(model.unlocked)
    }

    @MainActor
    func testExistingPasswordVaultStaysLockedWithoutLocalPermission() async {
        let fixture = LocalAccessFixture(existing: true, password: UUID().uuidString)
        let model = SuiModel(bridge: fixture)
        await model.start()
        XCTAssertTrue(model.ready && model.hasPassword)
        XCTAssertFalse(model.autoOpen || model.unlocked || model.canRestore)
        let calls = await fixture.calls
        XCTAssertTrue(Set(calls).isDisjoint(with: ["create", "openLocal", "unlock", "overview"]))
    }

    @MainActor
    func testAuthorizedLocalOpeningPreservesPasswordAndIndependentLocks() async {
        let fixture = LocalAccessFixture(existing: true, local: true, password: UUID().uuidString, containsNote: true)
        let model = SuiModel(bridge: fixture)
        await model.start()
        XCTAssertTrue(model.unlocked && model.hasPassword && model.autoOpen)
        XCTAssertFalse(model.canRestore)
        XCTAssertEqual(model.notes.first?.flag("locked"), true)
        let calls = await fixture.calls
        XCTAssertFalse(calls.contains("get"))
    }

    @MainActor
    func testFirstPasswordRecoveryCodeAndReversibleLocalAccess() async throws {
        let fixture = LocalAccessFixture()
        let model = SuiModel(bridge: fixture)
        await model.start()
        let key = UUID().uuidString
        try await model.setPassword(newPassword: key)
        XCTAssertTrue(model.hasPassword && model.unlocked)
        XCTAssertFalse(model.autoOpen || model.canRestore)
        XCTAssertFalse(try XCTUnwrap(model.recoveryCode).isEmpty)
        XCTAssertNil(model.status["recoveryCode"])
        model.recoveryCode = nil
        do {
            try await model.setAutoOpen(true, password: UUID().uuidString)
            XCTFail("错误口令不能授予本机免密权限")
        } catch {}
        XCTAssertFalse(model.autoOpen)
        try await model.setAutoOpen(true, password: key)
        XCTAssertTrue(model.autoOpen && model.hasPassword)
        try await model.setAutoOpen(false, password: key)
        XCTAssertFalse(model.autoOpen)
        try await model.setPassword(newPassword: UUID().uuidString, password: key)
        XCTAssertNil(model.recoveryCode)
        XCTAssertTrue(model.hasPassword)
    }

    @MainActor
    func testEmptyLocalVaultCanReturnFromRestoreWithoutCreatingAPassword() async throws {
        let model = SuiModel(bridge: LocalAccessFixture())
        await model.start()
        let epoch = model.sessionEpoch
        try await model.prepareRestore()
        XCTAssertTrue(model.restoringLocal)
        XCTAssertFalse(model.unlocked || model.status.flag("exists"))
        XCTAssertNotEqual(epoch, model.sessionEpoch)
        try await model.openLocal()
        XCTAssertTrue(model.unlocked && model.canRestore)
        XCTAssertFalse(model.restoringLocal || model.hasPassword)
    }

    @MainActor
    func testSavedLocalNotesCannotBeReplacedByRestore() async {
        let model = SuiModel(bridge: LocalAccessFixture(existing: true, local: true, containsNote: true))
        await model.start()
        XCTAssertFalse(model.canRestore)
        do {
            try await model.prepareRestore()
            XCTFail("非空库不能开始换机恢复")
        } catch {}
        XCTAssertTrue(model.unlocked)
        XCTAssertFalse(model.restoringLocal)
        XCTAssertEqual(model.notes.count, 1)
    }

    @MainActor
    func testUnsavedDraftRequiresLocalVerificationWithoutPassword() async throws {
        let fixture = LocalAccessFixture()
        let model = SuiModel(bridge: fixture)
        await model.start()
        model.flush = { throw HostError("模拟保存失败") }
        await model.lock(privateOnFailure: true)
        XCTAssertTrue(model.sealedFailure && model.unlocked)
        try await model.returnToUnsavedDraft(password: "")
        XCTAssertFalse(model.sealedFailure)
        let calls = await fixture.calls
        XCTAssertTrue(calls.contains("verifyLocal"))
        XCTAssertFalse(calls.contains("verifyPassword"))
    }
}
