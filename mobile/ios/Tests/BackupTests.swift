import XCTest
@testable import SuiLeaf

final class BackupTests: XCTestCase {
    private let source = URL(fileURLWithPath: "/test-folder", isDirectory: true)

    func testExportAndBackupCreateDistinctChildren() {
        let first = BackupFiles.Transfer.backup.request(in: source)
        let second = BackupFiles.Transfer.backup.request(in: source)
        let exported = BackupFiles.Transfer.export.request(in: source)
        XCTAssertEqual(first.string("op"), "backup")
        XCTAssertEqual(exported.string("op"), "export")
        XCTAssertNotEqual(first.string("path"), second.string("path"))
        XCTAssertTrue(first.string("path").hasSuffix(".suileaf"))
        XCTAssertFalse(exported.string("path").hasSuffix(".suileaf"))
        for item in [first, second, exported] {
            XCTAssertEqual(URL(fileURLWithPath: item.string("path")).deletingLastPathComponent().path, source.path)
        }
    }

    func testImportConfirmationRequiresTheOriginalSessionAndFingerprint() throws {
        for format in [BackupFiles.Transfer.siyuan, .markdown] {
            let preview = format.request(in: source)
            XCTAssertEqual(preview.string("op"), "importPreview")
            let digest = String(repeating: "a9", count: 32)
            let draft = BackupFiles.Preview(source: source, format: format, report: ["fingerprint": digest], epoch: 1)
            let command = try draft.request(at: 1)
            XCTAssertEqual(command.string("op"), "import")
            XCTAssertEqual(command.string("format"), format.rawValue)
            XCTAssertEqual(command.string("path"), source.path)
            XCTAssertEqual(command.string("fingerprint"), digest)
            XCTAssertThrowsError(try draft.request(at: 2)) { XCTAssertTrue($0 is CancellationError) }
            let incomplete = BackupFiles.Preview(source: source, format: format, report: [:], epoch: 1)
            XCTAssertThrowsError(try incomplete.request(at: 1))
            let bad = BackupFiles.Preview(source: source, format: format, report: ["fingerprint": "not-hex"], epoch: 1)
            XCTAssertThrowsError(try bad.request(at: 1))
        }
    }

    func testInvalidPathsNeverReachTheBridge() {
        for path in ["", "relative", "/dir/../another", "/dir\0file"] {
            XCTAssertThrowsError(try BackupFiles.coordinate(["op": "import", "path": path]) { _ in
                XCTFail("不可向共享核心传递越界路径")
            })
        }
    }

    func testRecoveryCodeAndPasswordAreMutuallyExclusive() throws {
        let file = source.appendingPathComponent("fixture.suileaf")
        let secret = UUID().uuidString
        var credentials = BackupFiles.RestoreCredentials(password: secret)
        let direct = try XCTUnwrap(credentials.request(for: file))
        XCTAssertEqual(direct.string("password"), secret)
        XCTAssertNil(direct["code"])
        XCTAssertNil(direct["newPassword"])

        credentials.usingCode = true
        XCTAssertNil(credentials.request(for: file))
        credentials.code = UUID().uuidString
        XCTAssertNil(credentials.request(for: file))
        credentials.confirmation = secret
        let recovery = try XCTUnwrap(credentials.request(for: file))
        XCTAssertNil(recovery["password"])
        XCTAssertEqual(recovery.string("code"), credentials.code)
        XCTAssertEqual(recovery.string("newPassword"), secret)
        credentials.password = "short"
        credentials.confirmation = credentials.password
        XCTAssertNil(credentials.request(for: file))
    }

    func testOfflineRestoreRejectsDirectoriesAndDoesNotSwallowCoreErrors() throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        XCTAssertThrowsError(try BackupFiles.coordinate(["op": "restoreBackup", "path": root.path]) { _ in
            XCTFail("目录不应作为备份文件打开")
        })
        let file = root.appendingPathComponent("test.suileaf")
        try Data([1, 2, 3]).write(to: file, options: .withoutOverwriting)
        enum Rejection: Error { case corrupt }
        XCTAssertThrowsError(try BackupFiles.coordinate(["op": "restoreBackup", "path": file.path]) { _ -> Bool in
            throw Rejection.corrupt
        }) { XCTAssertTrue($0 is Rejection) }
        XCTAssertEqual(try Data(contentsOf: file), Data([1, 2, 3]))
    }
}
