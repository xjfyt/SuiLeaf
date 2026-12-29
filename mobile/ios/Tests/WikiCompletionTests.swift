import XCTest
@testable import SuiLeaf

final class WikiCompletionTests: XCTestCase {
    func testOpenPairReplacesOnlyItsOwnSpan() throws {
        for (prefix, suffix) in [("[[", "]]"), ("【【", "】】"), ("[[", "")] {
            let left = "🍞 读过 [[书]]\n🌻 今天 "
            let body = left + prefix + "昨天" + suffix + " 的计划"
            let caret = (left + prefix + "昨天").utf16.count
            let prompt = try XCTUnwrap(WikiPrompt(source: body, caret: caret))
            XCTAssertEqual(prompt.query, "昨天")
            XCTAssertEqual((body as NSString).replacingCharacters(in: prompt.range, with: "[[id|标题]]"),
                           left + "[[id|标题]] 的计划")
        }
        XCTAssertEqual(WikiPrompt(source: "[[", caret: 2)?.query, "")
    }

    func testRejectsComposedCharacterSplitsAndNonNoteTargets() {
        for source in ["正文", "![[", "\\[[", "[[昨天]]", "[[前\n后", "[[abc|", "[[table:books",
                       "[[block:a", "~~~markdown\n[[", "`[["] {
            XCTAssertNil(WikiPrompt(source: source, caret: source.utf16.count), source)
        }
        XCTAssertNil(WikiPrompt(source: "[[笔记|别名]]", caret: 3))
        XCTAssertNil(WikiPrompt(source: "[[笔记|别名]]", caret: 4))
        XCTAssertNil(WikiPrompt(source: "【【笔记】】", caret: 3))
        XCTAssertNotNil(WikiPrompt(source: "[[新 和 [[旧]]", caret: 3))
        XCTAssertNil(WikiPrompt(source: "[[🌻", caret: 3))
        XCTAssertNil(WikiPrompt(source: "[[a\u{0301}", caret: 3))
        XCTAssertNil(WikiPrompt(source: "[[", caret: Int.max))
    }

    func testPreviewRoutesInternalSchemesOnlyInsideTheApp() throws {
        for raw in ["note://abcd_12", "suileaf://note/abcd_12"] {
            XCTAssertEqual(PreviewRoute(try XCTUnwrap(URL(string: raw))), .note(raw))
        }
        for raw in ["note://x/y", "note://x?user=abc", "suileaf://note/../x", "suileaf://sync/x"] {
            XCTAssertEqual(PreviewRoute(try XCTUnwrap(URL(string: raw))), .blocked)
        }
    }
}
