import XCTest
@testable import SuiLeaf

final class TreeItemTests: XCTestCase {
    private func page(_ id: String, in parent: String = "") -> TreeItem {
        TreeItem(kind: "note", id: id, rev: id + "-version", path: "手记", parentID: parent)
    }

    func testMovingExpandedRowsKeepsWholeBranchesAndRejectsInvalidDrops() {
        let first = page("first"), second = page("second"), third = page("third")
        let child = page("child", in: first.id), nested = page("nested", in: child.id)
        var actions = [TreeAction]()
        let list = TreeList(items: [first, child, nested, second, third, nil]) { actions.append($0) }
        list.drag([3], to: 0)
        list.drag([0], to: 5)
        list.drag([0], to: 3)
        list.drag([1, 2], to: 0)
        list.drag([3], to: 4)
        list.drag([5], to: 1)
        list.drag([3], to: 6)
        list.drag([1], to: 8)
        XCTAssertEqual(actions, [.move(second, first, "before"), .move(first, third, "after")])
        XCTAssertEqual(list.step(second, up: true), .move(second, first, "before"))
        XCTAssertEqual(list.step(first, up: false), .move(first, second, "after"))
        XCTAssertNil(list.step(child, up: false))
        XCTAssertNil(list.step(third, up: false))
    }

    func testDraggingToAnotherParentUsesTheTargetRevision() {
        let first = page("first"), second = page("second")
        let child = page("child", in: first.id), peer = page("peer", in: second.id)
        var actions = [TreeAction]()
        let list = TreeList(items: [first, child, second, peer]) { actions.append($0) }
        list.drag([1], to: 4)
        XCTAssertEqual(actions, [.move(child, peer, "after")])
    }

    func testOrderedNotebookPathsRespectParentAndExcludeVirtualSources() throws {
        let books: [Object] = [["path":"乙", "id":"b", "rev":"r"], ["path":"甲", "id":"a", "rev":"s"],
                               ["path":"乙/三", "id":"3", "rev":"t"]]
        let docs: [Object] = [["kind":"note", "id":"p", "path":"乙/二"], ["kind":"note", "id":"v", "date":"2025-04-01"]]
        let order = ["乙", "甲", "乙/二", "乙/三"]
        let root = NotebookIndex(docs, scope: .tree, notebooks: books, bookOrder: order)
        XCTAssertEqual(root.folders.map(\.name), ["乙", "甲", "日记"])
        XCTAssertNil(TreeItem(folder: root.folders[2], parent: []))
        let inner = NotebookIndex(docs, scope: .tree, path: ["乙"], notebooks: books, bookOrder: order)
        XCTAssertEqual(inner.folders.map(\.name), ["二", "三"])
        let implicit = try XCTUnwrap(TreeItem(folder: inner.folders[0], parent: ["乙"]))
        let explicit = try XCTUnwrap(TreeItem(folder: inner.folders[1], parent: ["乙"]))
        XCTAssertFalse(implicit.movable)
        XCTAssertTrue(explicit.movable)
        XCTAssertEqual(TreeList(items: [implicit, explicit], send: { _ in }).step(explicit, up: true),
                       .move(explicit, implicit, "before"))
    }

    @MainActor
    func testPickerExcludesSelfDescendantsUnauthorizedRowsAndDuplicateBooks() async {
        let session = TreeSession(model: SuiModel())
        let notes: [Object] = [
            ["kind":"note", "id":"year", "title":"2024", "rev":"r", "path":"手记"],
            ["kind":"note", "id":"source", "rev":"r", "path":"手记", "parentId":"year"],
            ["kind":"note", "id":"sub", "rev":"r", "path":"手记", "parentId":"source"],
            ["kind":"note", "id":"other", "rev":"r", "path":"手记", "parentId":"sub"],
            ["kind":"note", "id":"hidden", "rev":"r", "locked":true, "path":"保密"],
            ["kind":"note", "id":"target", "rev":"r", "title":"2月", "path":"手记", "parentId":"year"]
        ]
        let books: [Object] = [["path":"重名", "id":"n1", "rev":"r"], ["path":"重名", "id":"n2", "rev":"s"]]
        let order = ["手记","手记/子本","手记/子本/分支","别处","重名"]
        let picker = TreePicker(source: page("source", in: "year"), session: session, notes: notes,
                                notebooks: books, bookOrder: order)
        XCTAssertTrue(picker.source.accepts(.root))
        XCTAssertEqual(picker.books.map(\.title), Array(order.prefix(4)))
        XCTAssertEqual(picker.pages.map(\.title), ["2月"])
        XCTAssertTrue(picker.pages[0].matches("2024"))
        let book = TreeItem(kind: "notebook", id: "book", rev: "r", path: "手记")
        let other = TreePicker(source: book, session: session, notes: notes, notebooks: books, bookOrder: order)
        XCTAssertFalse(other.source.accepts(.root))
        XCTAssertTrue(other.pages.isEmpty)
        XCTAssertEqual(other.books.map(\.title), ["别处"])
    }
}
