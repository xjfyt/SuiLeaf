import XCTest
@testable import SuiLeaf

final class QuickAccessTests: XCTestCase {
    private let book: Object = ["id":"j", "path":"日记", "rev":"1", "icon":"🌅"]
    private let note: Object = ["id":"p", "kind":"note", "path":"日记", "rev":"2",
                                "date":"2026-12-29", "title":"天晴", "favorite":true]

    func testNotebookIconsMatchOneHeadAndResetExplicitly() throws {
        let folder = try XCTUnwrap(NotebookIndex([note], scope: .recent, notebooks: [book]).folders.first)
        XCTAssertEqual(folder.identity?.icon, "🌅")
        let target = NotebookIconTarget(path:["日记"], folder:folder, epoch:1, vaultID:"vault")
        let change = try target.request("📘", notes:[note], notebooks:[book])
        XCTAssertEqual(change.string("op"), "setNotebookIcon")
        XCTAssertEqual(change.string("icon"), "📘")
        XCTAssertEqual(change.string("rev"), "1")
        XCTAssertEqual(change.string("vaultId"), "vault")
        XCTAssertTrue(try target.request("", notes: [note], notebooks: [book])["icon"] is NSNull)
        var other = book
        other["id"] = "replacement"
        XCTAssertThrowsError(try target.request("🎨", notes:[note], notebooks:[other]))
        XCTAssertThrowsError(try target.request("🎨", notes:[note], notebooks:[book, other]))
        XCTAssertThrowsError(try target.request("🎨", notes:[note], notebooks:[]))
    }

    func testImplicitNotebookIconsCannotOverwriteNewlyArrivedRecords() throws {
        let folder = try XCTUnwrap(NotebookIndex([note], scope: .recent).folders.first)
        let target = NotebookIconTarget(path:["日记"], folder:folder, epoch:1, vaultID:"v")
        XCTAssertTrue(try target.request("📘", notes:[note], notebooks:[])["rev"] is NSNull)
        XCTAssertThrowsError(try target.request("📘", notes:[note], notebooks:[book]))
        XCTAssertThrowsError(try target.request("📘", notes:[], notebooks:[]))
        XCTAssertThrowsError(try target.request("", notes:[note], notebooks:[]))
    }

    func testDisplayOnlyDatesDoNotCreateDirectoriesOnIconTap() throws {
        var virtual = note
        virtual.removeValue(forKey: "path")
        let group = try XCTUnwrap(NotebookIndex([virtual], scope: .recent).folders.first)
        XCTAssertFalse(group.allowsIcon)
        let physical = try XCTUnwrap(NotebookIndex([virtual, note], scope: .recent).folders.first)
        XCTAssertTrue(physical.allowsIcon)
    }

    func testQuickFindRejectsStaleHiddenAndRepeatedHits() {
        let query = QuickRequest(query:"晴", scope:.all, vault:"v", epoch:0, generation:4)
        XCTAssertEqual(query.command.string("op"), "quickFind")
        XCTAssertEqual(query.command.string("vaultId"), "v")
        XCTAssertEqual(query.results([note, note], current:[note]).map(\.id), ["p"])
        XCTAssertTrue(query.results([note], current:[]).isEmpty)
        for key in ["locked","conflict","deleted"] {
            var changed = note
            changed[key] = true
            XCTAssertTrue(query.results([changed], current:[note]).isEmpty)
            XCTAssertTrue(query.results([note], current:[changed]).isEmpty)
            XCTAssertNil(LibraryNote(note).current(in: [changed]))
        }
        var edited = note
        edited["rev"] = "3"
        XCTAssertTrue(query.results([note], current:[edited]).isEmpty)
        XCTAssertNil(LibraryNote(note).current(in: [edited]))
    }

    func testScopesMatchTheSameVisibleRevision() {
        let standard: Object = ["id":"n","kind":"note","rev":"a"]
        func results(_ scope: QuickScope) -> [String] {
            let request = QuickRequest(query:"", scope:scope, vault:"v", epoch:0, generation:4)
            return request.results([standard, note], current:[note, standard]).map(\.id)
        }
        XCTAssertEqual(results(.all), ["n", "p"])
        XCTAssertEqual(results(.notes), ["n"])
        XCTAssertEqual(results(.journal), ["p"])
        XCTAssertEqual(results(.favorite), ["p"])
    }

    func testSwitchIsScopedToOneConfiguredDeviceAndNeverChangesCredentials() throws {
        let status: Object = ["vaultId":"v", "syncRevision":"r", "unlocked":true, "hasPassword":true,
                              "configured":true, "endpoint":"https://example.invalid", "secretKey":"unused"]
        let intent = try XCTUnwrap(SyncPreference(status))
        let command = intent.command(true)
        XCTAssertEqual(Set(command.keys), ["op","autoSync","vaultId","syncRevision"])
        XCTAssertEqual(command.string("op"), "setAutoSync")
        XCTAssertEqual(command.string("syncRevision"), "r")
        XCTAssertTrue(command.flag("autoSync"))
        for field in ["vaultId", "unlocked", "hasPassword", "configured", "syncRevision"] {
            XCTAssertNil(SyncPreference(status.filter { $0.key != field }))
        }
        var changed = status
        changed["syncing"] = true
        XCTAssertNil(SyncPreference(changed))
        changed["syncing"] = false
        changed["syncRevision"] = "r2"
        XCTAssertNotEqual(SyncPreference(changed), intent)
    }
}
