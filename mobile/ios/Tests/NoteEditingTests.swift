import XCTest
@testable import SuiLeaf

final class NoteEditingTests: XCTestCase {
    func testSlashOnlyOnAnEmptyLine() {
        let caret = NSRange(location: 3, length: 0)
        XCTAssertEqual(MarkdownEdit.slash(in: "甲\n/\n乙", caret: caret), NSRange(location: 2, length: 1))
        XCTAssertNil(MarkdownEdit.slash(in: "ab/", caret: caret))
        XCTAssertNil(MarkdownEdit.slash(in: "甲\n/乙", caret: caret))
    }

    func testWrapSelectedChineseAndComposedEmoji() throws {
        let text = "晴天\n👩🏽‍💻工作"
        let selection = (text as NSString).range(of: "👩🏽‍💻工作")
        let edit = try XCTUnwrap(MarkdownEdit.plan(
            .wrap("**", "**", "标题"), in: text, range: selection
        ))
        let after = (text as NSString).replacingCharacters(in: edit.range, with: edit.replacement)
        XCTAssertEqual(after, "晴天\n**👩🏽‍💻工作**")
        XCTAssertEqual((after as NSString).substring(with: edit.selection), "👩🏽‍💻工作")
    }

    func testRejectSplitSurrogateOrOutOfBounds() {
        XCTAssertNil(MarkdownEdit.plan(.insert("!"), in: "🍀", range: NSRange(location: 1, length: 0)))
        XCTAssertNil(MarkdownEdit.plan(.insert("!"), in: "👩🏽‍💻", range: NSRange(location: 2, length: 0)))
        XCTAssertNil(MarkdownEdit.plan(.insert("!"), in: "a\u{0300}", range: NSRange(location: 0, length: 1)))
        XCTAssertNil(MarkdownEdit.plan(.insert("!"), in: "空", range: NSRange(location: 1, length: Int.max)))
        XCTAssertNil(MarkdownEdit.plan(.block("- "), in: "", range: NSRange(location: 2, length: 0)))
    }

    func testMultilineListToggleDoesNotModifyFollowingLine() throws {
        let text = "甲\n乙\n丙"
        let range = NSRange(location: 0, length: 3)
        let action = MarkdownEdit.Action.block("- [ ] ")
        let edit = try XCTUnwrap(MarkdownEdit.plan(action, in: text, range: range))
        let after = (text as NSString).replacingCharacters(in: edit.range, with: edit.replacement)
        XCTAssertEqual(after, "- [ ] 甲\n- [ ] 乙\n丙")
        let undo = try XCTUnwrap(MarkdownEdit.plan(action, in: after, range: edit.selection))
        XCTAssertEqual((after as NSString).replacingCharacters(in: undo.range, with: undo.replacement), text)
    }

    func testMarkEmptyLineAndSelectPlaceholder() throws {
        let empty = NSRange(location: 0, length: 0)
        let header = try XCTUnwrap(MarkdownEdit.plan(.block("## "), in: "", range: empty))
        XCTAssertEqual(header.replacement, "## ")
        XCTAssertEqual(header.selection, NSRange(location: 3, length: 0))
        let link = try XCTUnwrap(MarkdownEdit.plan(.wrap("[", "](https://)", "链接"), in: "", range: empty))
        XCTAssertEqual((link.replacement as NSString).substring(with: link.selection), "链接")
    }
}
