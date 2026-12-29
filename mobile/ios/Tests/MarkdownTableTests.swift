import SwiftUI
import UIKit
import XCTest
@testable import SuiLeaf

final class MarkdownTableTests: XCTestCase {
    private func locate(_ source: String, at fragment: String) throws -> MarkdownTable {
        let offset = (source as NSString).range(of: fragment).location
        return try XCTUnwrap(MarkdownTable.locate(in: source, selection: NSRange(location: offset, length: 0)))
    }

    func testUTF16CaretAndTableBoundariesPreserveSurroundingText() throws {
        let body = "| 品名 | 金额 |\r\n| --- | ---: |\r\n| 茶 | 8 |\r\n| 🍞 | 12 |"
        let source = "清单 👩🏽‍💻\r\n" + body + "\r\n小结"
        let table = try locate(source, at: "12")
        XCTAssertEqual(table.column, 1)
        XCTAssertEqual(table.row, 1)
        XCTAssertNil(try locate(source, at: "品名").row)
        XCTAssertNil(try locate(source, at: "---:").row)
        XCTAssertEqual(table.range, (source as NSString).range(of: body))
        XCTAssertEqual(table.markdown.components(separatedBy: "\r\n").count, 4)
        XCTAssertEqual((source as NSString).replacingCharacters(in: table.range, with: ""), "清单 👩🏽‍💻\r\n\r\n小结")
    }

    func testEscapedPipesAndInlineMarkupSurviveEditing() throws {
        let source = """
        | 项目 | 说明 | 代码 | 数量 |
        | --- | --- | --- | --- |
        | [[abc|周记]] | 茶\\|水 | `x|y` | 3 |
        """
        var table = try locate(source, at: "数量")
        XCTAssertEqual(table.column, 3)
        XCTAssertEqual(table.rows, [["[[abc|周记]]", "茶\\|水", "`x|y`", "3"]])
        table.widths = [80, 96, 128, 64]
        let edited = try locate(table.markdown, at: "3")
        XCTAssertEqual(edited.column, 3)
        XCTAssertEqual(edited.rows, table.rows)
    }

    func testWidthsRoundTripWithAlignmentAndResetInPreview() throws {
        let source = "| 名 | 值 |\n| :------: | --------: |\n| 茶 | 2 |"
        var table = try locate(source, at: "茶")
        XCTAssertEqual(table.widths, [48, 64])
        XCTAssertEqual(table.alignment, [.center, .right])
        table.widths = [800, 120]
        XCTAssertEqual(try locate(table.markdown, at: "茶").widths, table.widths)
        XCTAssertEqual(PreviewBlock.parse(table.markdown), [
            .table(header: ["名", "值"], alignment: [.center, .right], rows: [["茶", "2"]], widths: [800, 120])
        ])
        table.widths = []
        XCTAssertTrue(table.markdown.contains("| :---: | ---: |"))
        XCTAssertEqual(PreviewBlock.parse(table.markdown), [
            .table(header: ["名", "值"], alignment: [.center, .right], rows: [["茶", "2"]])
        ])
    }

    func testMixedOrInvalidWidthsFallBackToAutomaticForEveryColumn() throws {
        for count in [3, 5, 101] {
            let source = "| 名 | 值 |\n| ------ | \(String(repeating: "-", count: count)) |\n| 茶 | 2 |"
            XCTAssertEqual(try locate(source, at: "茶").widths, [])
            XCTAssertEqual(PreviewBlock.parse(source), [
                .table(header: ["名", "值"], alignment: [.left, .left], rows: [["茶", "2"]])
            ])
        }
    }

    func testFencedExamplesAndOutOfBoundsCaretsAreNotEditableTables() throws {
        let body = "| 日期 | 金额 |\n| --- | --- |\n| 周一 | 9 |"
        for fence in ["```", "~~~"] {
            let source = fence + "markdown\n" + body + "\n" + fence + "\n\n" + body
            let first = (source as NSString).range(of: "周一").location
            XCTAssertNil(MarkdownTable.locate(in: source, selection: NSRange(location: first, length: 0)))
            let last = (source as NSString).range(of: "周一", options: .backwards).location
            XCTAssertNotNil(MarkdownTable.locate(in: source, selection: NSRange(location: last, length: 0)))
        }
        let invalid = NSRange(location: body.utf16.count + 1, length: 0)
        XCTAssertNil(MarkdownTable.locate(in: body, selection: invalid))
    }

    func testColumnEditsPreserveWidthsAndCellSyntax() throws {
        var table = try locate("| 茶 | 水 |\n| ------ | ------: |\n| 3 | 4 |", at: "4")
        table.insertColumn(at: 1)
        XCTAssertEqual(table.rows, [["3", "", "4"]])
        XCTAssertEqual(table.widths, [48, 136, 48])
        table.selectedCell = "x|y"
        XCTAssertFalse(table.validCell)
        table.selectedCell = "[[abc|周记]]"
        XCTAssertTrue(table.validCell)
        table.deleteColumn()
        XCTAssertEqual(table.rows, [["3", "4"]])
        XCTAssertEqual(table.widths, [48, 48])
        XCTAssertEqual(table.alignment, [.left, .right])
    }

    @MainActor func testDeleteOnlySelectedTableAndRefuseStaleSession() async throws {
        let source = "之前\n| 描述 |\n| --- |\n| 雨 |\n[[abc|之后]]"
        var body = source
        let view = UITextView()
        let tools = MarkdownTools()
        let input = MarkdownInput(source: Binding(get: { body }, set: { body = $0 }),
                                  tools: tools, readOnly: false)
        let delegate = input.makeCoordinator()
        tools.input = view
        view.text = source
        view.selectedRange = NSRange(location: (source as NSString).range(of: "雨").location, length: 0)
        view.delegate = delegate
        let session = try XCTUnwrap(MarkdownTableSession(view))
        view.selectedRange = NSRange(location: 0, length: 0)
        XCTAssertFalse(session.apply(nil))
        XCTAssertEqual(body, source)
        view.selectedRange = NSRange(location: (source as NSString).range(of: "雨").location, length: 0)
        XCTAssertTrue(try XCTUnwrap(MarkdownTableSession(view)).apply(nil))
        XCTAssertEqual(body, "之前\n\n[[abc|之后]]")
        withExtendedLifetime(delegate) {}
    }
}
