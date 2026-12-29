import XCTest
@testable import SuiLeaf

private actor TableNoteTransport: SuiTransport {
    private(set) var writes: [Object] = []
    private var tables: [Object] = [["id": "ledger", "kind": "table", "title": "收支流水"]]
    private let conflict: Bool

    init(conflict: Bool = false) { self.conflict = conflict }
    func start() async throws {}

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        switch request.string("op") {
        case "status": return ["unlocked": true, "vaultId": "fixture"] as Object
        case "overview", "notebooks": return [Object]()
        case "tables": return tables
        case "save":
            writes.append(request)
            var data = try XCTUnwrap(request["data"] as? Object)
            data["id"] = "table_\(writes.count)"
            data["kind"] = request.string("kind")
            data["rev"] = "rev_\(writes.count)"
            var listing = data
            if conflict { listing["conflict"] = true }
            tables.append(listing)
            return data
        default: throw HostError("意外调用")
        }
    }
}

final class TableTests: XCTestCase {
    let ledger: Object = ["id": "ledger"]

    @MainActor
    func testNewTableNoteCanBeLinkedAndEditedAfterRefresh() async throws {
        let transport = TableNoteTransport()
        let model = SuiModel(bridge: transport)
        await model.didUnlock()
        let table = try await TableData.createNoteTable(model: model)
        XCTAssertEqual(model.tables.map { $0.string("id") }, ["ledger", "table_1"])
        XCTAssertEqual(model.tables.map(TableData.title), ["收支账本", "未命名表格"])
        XCTAssertEqual(table.string("id"), "table_1")
        let columns = table.items("columns")
        XCTAssertEqual(columns.map { $0.string("name") }, ["项目", "数量", "备注"])
        XCTAssertEqual(columns.map { $0.string("kind") }, ["text", "number", "text"])
        XCTAssertEqual(columns.first { $0.string("id") == "quantity" }?.string("summary"), "sum")
        let writes = await transport.writes
        XCTAssertEqual(writes.count, 1)
        XCTAssertNil(writes.first?["id"])
        XCTAssertNil(writes.first?["rev"])
        XCTAssertEqual(writes.first?.string("kind"), "table")

        var edited = table
        edited["title"] = "清单"
        let update = try TableData.save(edited, kind: "table")
        XCTAssertEqual(update.string("id"), "table_1")
        XCTAssertEqual(update.string("rev"), "rev_1")
        let record = try TableData.save(["quantity": "2.5"], kind: "row", table: table)
        XCTAssertEqual((record["data"] as? Object)?.string("tableId"), "table_1")
    }

    @MainActor
    func testTableNoteNeverLinksAnInaccessibleTable() async {
        let transport = TableNoteTransport(conflict: true)
        let model = SuiModel(bridge: transport)
        do {
            _ = try await TableData.createNoteTable(model: model)
            XCTFail("资料库未解锁时不应新建表格")
        } catch {
            XCTAssertTrue(error is CancellationError)
        }
        let beforeUnlock = await transport.writes
        XCTAssertTrue(beforeUnlock.isEmpty)
        await model.didUnlock()
        do {
            _ = try await TableData.createNoteTable(model: model)
            XCTFail("已发生冲突的表格不能插入正文")
        } catch {
            XCTAssertTrue(error is HostError)
        }
        let afterConflict = await transport.writes
        XCTAssertEqual(afterConflict.count, 1)
    }

    func testTableTitlesAreSearchableWithoutReadingRowsOrLockedRecords() {
        let tables: [Object] = [
            ["id": "ledger", "title": "收支流水"],
            ["id": "books", "title": "Reading 阅读"],
            ["id": "old", "title": "阅读", "deleted": true],
            ["id": "locked", "title": "阅读", "locked": true],
            ["id": "unresolved", "title": "阅读", "conflict": true]
        ]
        func matches(_ query: String) -> [String] {
            TableData.noteTables(tables, matching: query).map { $0.string("id") }
        }
        XCTAssertEqual(matches(" \n"), ["ledger", "books"])
        XCTAssertEqual(matches("账本"), ["ledger"])
        XCTAssertEqual(matches("流水"), ["ledger"])
        XCTAssertEqual(matches("阅读"), ["books"])
        XCTAssertEqual(matches(" read "), ["books"])
        XCTAssertTrue(matches("不存在").isEmpty)
    }

    func testMonthBoundariesAreLocalGregorianDays() throws {
        let leapDay = try XCTUnwrap(TableData.date("2024-02-29"))
        XCTAssertEqual(TableData.day(leapDay), "2024-02-29")
        let filters = TableData.thisMonth(leapDay).items("filters")
        XCTAssertEqual(filters.first?["value"] as? [String], ["2024-02-01", "2024-02-29"])
        XCTAssertNil(TableData.date("2023-02-29"))
        XCTAssertNil(TableData.date("2025-1-01"))
    }

    func testLedgerPreservesFractionAndChecksRevision() throws {
        var source: Object = [
            "id": "example", "kind": "row", "locked": true, "direction": "income",
            "date": "2024-02-29", "amount": "9007199254740993.11", "currency": "cny"
        ]
        XCTAssertThrowsError(try TableData.save(source, kind: "row", table: ledger))
        source["rev"] = "original"
        let request = try TableData.save(source, kind: "row", table: ledger)
        XCTAssertEqual(request.string("rev"), "original")
        let payload = try XCTUnwrap(request["data"] as? Object)
        XCTAssertEqual(payload.string("amount"), "9007199254740993.11")
        XCTAssertEqual(payload.string("currency"), "CNY")
        XCTAssertEqual(payload.string("tableId"), "ledger")
        XCTAssertNil(payload["rev"])
        XCTAssertNil(payload["locked"])
        XCTAssertNil(payload["id"])
    }

    func testInvalidAmountsDoNotSubmit() {
        for amount in ["", "-12", "1e5", "NaN", "1.2.3", "¥14", "不详"] {
            let source: Object = [
                "direction": "expense", "date": "2025-12-20", "amount": amount, "currency": "CNY"
            ]
            XCTAssertThrowsError(try TableData.save(source, kind: "row", table: ledger))
        }
    }

    func testRowUsesComputedFieldsOnlyForDisplay() throws {
        let table: Object = [
            "id": "summary", "columns": [
                ["id": "tag", "kind": "multiSelect"],
                ["id": "input", "kind": "number"],
                ["id": "output", "kind": "number", "formula": "input + 1"]
            ]
        ]
        let row: Object = [
            "tag": ["一", ""], "input": "0", "output": "1", "source": ["year": "2026"]
        ]
        let request = try TableData.save(row, kind: "row", table: table)
        let payload = try XCTUnwrap(request["data"] as? Object)
        XCTAssertNil(payload["output"])
        XCTAssertEqual(payload.string("input"), "0")
        XCTAssertEqual(payload["tag"] as? [String], ["一"])
        XCTAssertEqual((payload["source"] as? Object)?.string("year"), "2026")
        XCTAssertNil(request["rev"])
        XCTAssertNil(request["id"])
        XCTAssertEqual(TableData.display(NSNull()), "")
        XCTAssertEqual(TableData.display(NSNumber(value: 0)), "0")
        XCTAssertEqual(TableData.display(NSNumber(value: false)), "否")
    }

    func testOnlyBoundLocalAttachmentURLsCanOpen() {
        XCTAssertEqual(TableAttachmentField.assetID("asset://r_1-2"), "r_1-2")
        for other in ["file:///tmp", "https://example.invalid/a", "asset://../a", "asset://", "asset://a?key",
                      "asset://" + String(repeating: "A", count: 129)] {
            XCTAssertNil(TableAttachmentField.assetID(other))
        }
    }

    func testOnlyBuiltInTableMaySaveFirstViewWithoutRevision() throws {
        let request = try TableData.save(ledger, kind: "table")
        XCTAssertEqual(request.string("id"), "ledger")
        XCTAssertNil(request["rev"])
        XCTAssertThrowsError(try TableData.save(["id": "other"], kind: "table"))
    }
}
