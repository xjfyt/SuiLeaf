import XCTest
@testable import SuiLeaf

final class PreviewTableTests: XCTestCase {
    func testSearchAndSumNeverMutateMarkdown() {
        let input = [["一", "2"], ["二", "0.1"], ["三", "0.2"], ["四", ""], ["五"]]
        let visible = TableProjection(rows: input, column: 1, query: "0.", order: .descending)
        XCTAssertEqual(visible.indices, [2, 1])
        XCTAssertEqual(visible.subtotal, Decimal(string: "0.3"))
        let all = TableProjection(rows: input, column: 1, query: "", order: .ascending)
        XCTAssertEqual(all.indices, [1, 2, 0, 3, 4])
        XCTAssertEqual(all.subtotal, Decimal(string: "2.3"))
        let original = TableProjection(rows: input, column: nil, query: "", order: .original)
        XCTAssertEqual(original.indices, [0, 1, 2, 3, 4])
        XCTAssertNil(original.subtotal)
    }

    func testDoNotMixCurrenciesOrTreatBlankAsZero() {
        let input = [["¥1"], ["0.1"], [""]]
        XCTAssertNil(TableProjection(rows: input, column: 0, query: "", order: .original).subtotal)
        XCTAssertNil(TableProjection(rows: [[""]], column: 0, query: "", order: .original).subtotal)
        XCTAssertEqual(TableProjection(rows: [["0"]], column: 0, query: "", order: .original).subtotal, 0)
    }
}
