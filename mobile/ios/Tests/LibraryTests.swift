import XCTest
@testable import SuiLeaf

final class LibraryTests: XCTestCase {
    func testSameDayKeepsEachDocumentAndEarlierYears() {
        let index = DiaryIndex([
            ["id":"a", "date":"2024-02-29"], ["id":"b", "date":"2024-02-29"],
            ["id":"c", "date":"2016-02-29"], ["id":"d", "date":"2020-02-29"],
            ["id":"e", "date":"2028-02-29"], ["id":"f", "date":"2023-02-28"],
            ["id":"g", "date":"2024-02-29", "deleted":true],
            ["id":"h", "date":"2024-02-29", "locked":true],
            ["id":"i", "date":"2020-02-29", "conflict":true], ["id":"j"]
        ])
        XCTAssertEqual(index.entries["2024-02-29"]?.map(\.id), ["a", "b"])
        XCTAssertEqual(index.earlier(on: "2024-02-29").map(\.id), ["d", "c"])
        XCTAssertNil(index.entries[""])
    }

    func testSummaryKeepsLabelsAndHidesDestinations() {
        let source = """
        ## 散步
        - [ ] 去 **公园**，读 *Swift* 和 `code`
        - [x] [地图](https://example.invalid/path?secret=abc) [[id|朋友]] 🌳
        """
        XCTAssertEqual(LibraryNote(["body":source]).preview, "散步 去 公园，读 Swift 和 code 地图 朋友 🌳")
        let truncated = "[长链接](https://example.invalid/" + String(repeating: "x", count: 500)
        XCTAssertEqual(LibraryNote(["body":truncated]).preview, "长链接")
        XCTAssertEqual(LibraryNote(["body":"跳过 https://example.invalid/ 末尾"]).preview, "跳过 末尾")
    }

    func testLockedProjectionIsMetadataOnly() {
        let note = LibraryNote([
            "id":"test", "rev":"v1", "locked":true, "kind":"note", "title":"测试",
            "body":"测试正文", "favorite":true, "path":"示例", "date":"2021-01-01",
            "tags":["示例"], "icon":"1f334"
        ])
        XCTAssertEqual(Set(note.object.keys), ["id", "rev", "locked", "kind"])
        XCTAssertTrue(note.preview.isEmpty)
        XCTAssertFalse(note.favorite)
        XCTAssertNil(note.icon)
        XCTAssertTrue(note.tags.isEmpty)
        XCTAssertEqual(note.id, "test")
        XCTAssertEqual(LibraryNote(["icon":"1f334"]).icon, "🌴")
    }

    func testLocalMonthUsesMondayAndHandlesDaylightSaving() throws {
        let zone = try XCTUnwrap(TimeZone(identifier: "America/New_York"))
        let days = DiaryDays(timeZone: zone)
        let first = try XCTUnwrap(days.calendar.date(from: DateComponents(year: 2024, month: 3, day: 1)))
        let march = days.month(first)
        XCTAssertEqual(march.prefix(while: { $0 == nil }).count, 4)
        let keys = march.compactMap { $0 }.map(days.key)
        XCTAssertEqual(Set(keys).count, 31)
        XCTAssertEqual(keys.first, "2024-03-01")
        XCTAssertEqual(keys.last, "2024-03-31")
        XCTAssertEqual(days.month(days.moved(first, months: -1)).compactMap { $0 }.count, 29)
        XCTAssertEqual(days.key(days.moved(first, months: -3)), "2023-12-01")
    }

    func testDateKeyUsesDeviceWallClock() throws {
        let instant = Date(timeIntervalSince1970: 0)
        let pacific = DiaryDays(timeZone: try XCTUnwrap(TimeZone(secondsFromGMT: -28800)))
        let east = DiaryDays(timeZone: try XCTUnwrap(TimeZone(secondsFromGMT: 28800)))
        XCTAssertEqual(pacific.key(instant), "1969-12-31")
        XCTAssertEqual(east.key(instant), "1970-01-01")
    }
}
