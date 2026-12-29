import SwiftUI
import UIKit
import XCTest
@testable import SuiLeaf

final class MarkdownMenuTests: XCTestCase {
    @MainActor
    private final class Editor {
        let view = UITextView()
        let tools = MarkdownTools()
        var allowed = true
        var text = "上午写作 👩🏽‍💻"
        lazy var delegate: MarkdownInput.Coordinator = {
            let content = Binding(get: { [weak self] in self?.text ?? "" }, set: { [weak self] in self?.text = $0 })
            let input = MarkdownInput(source: content, tools: tools, readOnly: false,
                                      canFormat: { [weak self] in self?.allowed == true })
            return input.makeCoordinator()
        }()

        init() {
            tools.input = view
            view.text = text
            view.selectedRange = (text as NSString).range(of: "写作 👩🏽‍💻")
            view.delegate = delegate
        }

        func menu() -> UIMenu? {
            let native = UIAction(title: "复制") { _ in }
            return delegate.textView(view, editMenuForTextIn: view.selectedRange, suggestedActions: [native])
        }

        func command(_ name: String) throws -> UIAction {
            let group = try XCTUnwrap(menu()?.children.first { $0.title == "格式" } as? UIMenu)
            let commands = group.children.compactMap { $0 as? UIMenu }.flatMap(\.children)
            return try XCTUnwrap(commands.first { $0.title == name } as? UIAction)
        }

        func run(_ action: UIAction) {
            let button = UIButton()
            button.addAction(action, for: .primaryActionTriggered)
            button.sendActions(for: .primaryActionTriggered)
        }
    }

    @MainActor func testKeepsNativeActionsAndFormatsOnlyTheComposedSelection() async throws {
        let editor = Editor()
        let selector = NSSelectorFromString("textView:editMenuForTextInRange:suggestedActions:")
        XCTAssertTrue(editor.delegate.responds(to: selector))
        XCTAssertEqual(editor.menu()?.children.map(\.title), ["复制", "格式"])
        editor.run(try editor.command("粗体"))
        XCTAssertEqual(editor.view.text, "上午**写作 👩🏽‍💻**")
        XCTAssertEqual((editor.view.text as NSString).substring(with: editor.view.selectedRange), "写作 👩🏽‍💻")
    }

    @MainActor func testFormattingHiddenDuringCompositionForReadOnlyAndAfterSessionEnds() async throws {
        let editor = Editor()
        editor.tools.composing = true
        XCTAssertNil(editor.menu())
        editor.tools.composing = false
        editor.view.isEditable = false
        XCTAssertNil(editor.menu())
        editor.view.isEditable = true
        editor.view.selectedRange = NSRange(location: 0, length: 2)
        let before = editor.text
        let old = try editor.command("待办")
        editor.allowed = false
        editor.run(old)
        XCTAssertEqual(editor.view.text, before)
        XCTAssertNil(editor.menu())
    }

    @MainActor func testMenuCannotFormatAnUpdatedSelectionOrAnotherPage() async throws {
        let editor = Editor()
        let before = editor.text
        let old = try editor.command("删除线")
        editor.view.selectedRange = NSRange(location: 0, length: 2)
        editor.run(old)
        XCTAssertEqual(editor.view.text, before)
        let next = try editor.command("代码")
        editor.tools.input = nil
        editor.run(next)
        XCTAssertEqual(editor.view.text, before)
    }

    @MainActor func testInsertionPointFormatsCurrentLineWithoutPlaceholder() async throws {
        let editor = Editor()
        editor.view.selectedRange = NSRange(location: 1, length: 0)
        editor.run(try editor.command("待办"))
        XCTAssertEqual(editor.view.text, "- [ ] 上午写作 👩🏽‍💻")
        XCTAssertEqual(editor.view.selectedRange, NSRange(location: 7, length: 0))
    }
}
