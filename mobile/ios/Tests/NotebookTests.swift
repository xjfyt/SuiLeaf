import XCTest
@testable import SuiLeaf

final class NotebookTests: XCTestCase {
    private let pages: [Object] = [
        ["id":"first", "kind":"note", "rev":"a", "date":"2024-02-29", "tags":["阅读"], "favorite":true],
        ["id":"second", "kind":"note", "rev":"b", "date":"2024-02-29", "tags":["随笔"]],
        ["id":"third", "kind":"note", "rev":"c", "date":"2024-10-01", "tags":["随笔"]],
        ["id":"custom", "kind":"note", "rev":"d", "date":"2024-10-01", "path":"/日记/2024/2月补遗", "favorite":true],
        ["id":"root", "kind":"note", "rev":"e"],
        ["id":"locked", "kind":"note", "rev":"f", "locked":true, "favorite":true, "path":"应隐藏", "tags":["隐私"]],
        ["id":"trash", "kind":"note", "rev":"g", "deleted":true, "tags":["已删除"]],
        ["id":"table", "kind":"table", "rev":"h", "tags":["数据表"]]
    ]

    func testFoldersPreserveSameDatePagesAndExactPathComponents() {
        let root = NotebookIndex(pages, scope: .tree)
        XCTAssertEqual(root.folders.map(\.name), ["日记"])
        XCTAssertEqual(root.folders.map(\.count), [4])
        XCTAssertEqual(root.notes.map(\.id), ["root"])
        let months = NotebookIndex(pages, scope: .tree, path: ["日记", "2024"])
        XCTAssertEqual(months.folders.first(where: { $0.name == "2月" })?.count, 2)
        XCTAssertEqual(months.folders.first(where: { $0.name == "2月补遗" })?.count, 1)
        let saved = NotebookIndex(pages, scope: .tree, path: ["日记", "2024", "2月"])
        XCTAssertEqual(saved.notes.map(\.id), ["first", "second"])
    }

    func testLockedNotesCannotContributeToTagsFavoritesOrSearch() {
        let recent = NotebookIndex(pages, scope: .recent)
        XCTAssertEqual(Set(recent.tags), ["阅读", "随笔"])
        XCTAssertEqual(recent.notes.count, 5)
        XCTAssertEqual(NotebookIndex(pages, scope: .favorites).notes.map(\.id), ["first", "custom"])
        let protected = NotebookIndex(pages, scope: .sealed)
        XCTAssertEqual(protected.notes.map(\.id), ["locked"])
        XCTAssertTrue(protected.tags.isEmpty)
        XCTAssertTrue(NotebookIndex(pages, scope: .sealed, matches: ["locked":"f"]).notes.isEmpty)
        XCTAssertTrue(NotebookIndex(pages, scope: .recent, matches: ["locked":"f", "trash":"g"]).notes.isEmpty)
    }

    func testQueryIsScopedToTreeAndUsesOnlyCurrentRevisions() {
        let result = NotebookIndex(pages, scope: .tree, path: ["日记", "2024"], tag: "随笔",
                                   matches: ["first":"a", "second":"b", "third":"old", "root":"e"])
        XCTAssertTrue(result.folders.isEmpty)
        XCTAssertEqual(result.notes.map(\.id), ["second"])
        XCTAssertTrue(NotebookIndex(pages, scope: .recent, matches: [:]).notes.isEmpty)
    }
    func testRootCombinesNotebookPathsWithAllUnlockedNotes() {
        let books: [Object] = [
            ["id":"a", "path":"日记"],
            ["id":"b", "path":"空笔记本"],
            ["id":"c", "path":"专题/读书"],
            ["id":"d", "path":"隐藏", "locked":true],
            ["id":"e", "path":"冲突", "conflict":true],
            ["id":"f", "path":"回收", "deleted":true]
        ]
        let root = NotebookIndex(pages, scope: .recent, notebooks: books)
        XCTAssertEqual(root.notes.map(\.id), ["first", "second", "third", "custom", "root"])
        XCTAssertEqual(Set(root.folders.map(\.name)), ["日记", "空笔记本", "专题"])
        XCTAssertEqual(root.folders.first { $0.name == "日记" }?.count, 4)
        XCTAssertEqual(root.folders.first { $0.name == "空笔记本" }?.count, 0)
        XCTAssertEqual(root.folders.first { $0.name == "专题" }?.isNotebook, false)
        let nested = NotebookIndex(pages, scope: .tree, path: ["专题"], notebooks: books)
        XCTAssertEqual(nested.folders.first?.name, "读书")
        XCTAssertEqual(nested.folders.first?.isNotebook, true)
        XCTAssertTrue(nested.notes.isEmpty)
        XCTAssertTrue(NotebookIndex.contains(["空笔记本"], notes: pages, notebooks: books))
        XCTAssertFalse(NotebookIndex.contains(["隐藏"], notes: pages, notebooks: books))
    }

    func testCreateValidatesParentAndRejectsPathOrImplicitFolderCollisions() throws {
        let books: [Object] = [["id":"a", "path":"旅行/春天"]]
        func make(_ name: String, under parent: [String] = []) throws -> [String] {
            try NotebookIndex.newPath(name, parent: parent, notes: pages, notebooks: books)
        }
        XCTAssertEqual(try make("  夏天 ", under: ["旅行"]), ["旅行", "夏天"])
        XCTAssertEqual(try make("春天", under: ["日记"]), ["日记", "春天"])
        XCTAssertThrowsError(try make("春天", under: ["旅行"]))
        XCTAssertThrowsError(try make("一", under: ["已变更"]))
        for invalid in ["", "  ", ".", "..", "日记", "旅行", "旅行/春天", "A\\B", "A\nB"] {
            XCTAssertThrowsError(try make(invalid))
        }
    }

    func testTreeTagFilterIncludesDescendantsWithoutExposingUnrelatedFolders() {
        let tagged = NotebookIndex(pages, scope: .tree, path: ["日记"], tag: "随笔",
                                   notebooks: [["path":"日记/空本"]])
        XCTAssertEqual(tagged.notes.map(\.id), ["second", "third"])
        XCTAssertTrue(tagged.folders.isEmpty)
    }
    func testNotebookRequestsAreRevisionBoundAndCannotRenameAmbiguousPaths() throws {
        let book: Object = ["id":"a", "path":"春天/三月", "rev":"v1"]
        let modified: Object = ["id":"a", "path":"春天/三月", "rev":"v2"]
        let source = try XCTUnwrap(NotebookIdentity(book))
        let create = try NotebookIndex.request(" 四月 ", parent: ["春天"], source: nil, notes: [], notebooks: [book])
        XCTAssertEqual(create.string("op"), "createNotebook")
        XCTAssertEqual(create.string("path"), "春天/四月")
        XCTAssertNil(create["rev"])
        func rename(_ books: [Object]) throws -> Object {
            try NotebookIndex.request("五月", parent: ["春天"], source: source, notes: [], notebooks: books)
        }
        let request = try rename([book])
        XCTAssertEqual(request.string("op"), "renameNotebook")
        XCTAssertEqual(request.string("path"), "春天/三月")
        XCTAssertEqual(request.string("newPath"), "春天/五月")
        XCTAssertEqual(request.string("rev"), "v1")
        XCTAssertThrowsError(try rename([modified]))
        XCTAssertThrowsError(try rename([book, modified]))
        XCTAssertNil(NotebookIndex([], scope: .tree, path: ["春天"], notebooks: [book, modified]).folders.first?.identity)
        XCTAssertThrowsError(try rename([book, ["id":"b", "path":"春天/五月", "rev":"v3"]]))
        XCTAssertNil(NotebookIdentity(["id":"a", "path":"春天", "rev":"1", "locked":true]))
        XCTAssertNil(NotebookIdentity(["id":"a", "path":"春天", "rev":"1", "conflict":true]))
    }

    func testSkippedTotalsAreReportedAsVaultWide() throws {
        XCTAssertNil(NotebookIndex.skippedMessage(["skippedLocked":0, "skippedConflicts":0]))
        let message = try XCTUnwrap(NotebookIndex.skippedMessage(["skippedLocked":2, "skippedConflicts":3]))
        XCTAssertTrue(message.contains("全库"))
        XCTAssertTrue(message.contains("独立加锁 2 项"))
        XCTAssertTrue(message.contains("冲突 3 项"))
    }
}

extension NotebookTests {
    func testHierarchyOpensCurrentDayAndKeepsItsSiblingInOrder() {
        let docs: [Object] = [
            ["kind":"note", "id":"day", "rev":"1", "path":"日记", "parentId":"month",
             "date":"2026-12-29", "title":"散步", "icon":"🌿"],
            ["kind":"note", "id":"other", "rev":"2", "path":"阅读"],
            ["kind":"note", "id":"again", "rev":"3", "path":"日记", "parentId":"month",
             "date":"2026-12-29", "title":"看书"],
            ["kind":"note", "id":"month", "rev":"4", "path":"日记", "parentId":"year", "title":"12月"],
            ["kind":"note", "id":"year", "rev":"5", "path":"日记", "title":"2026年"]
        ]
        let tree = NotebookTree(NotebookIndex(docs, scope: .recent).notes)
        let open = tree.rows(currentID: "day", expansion: [:])
        XCTAssertEqual(open.map(\.id), ["year", "month", "day", "again", "other"])
        XCTAssertEqual(open.map(\.depth), [0, 1, 2, 2, 0])
        XCTAssertEqual(open.map(\.expanded), [true, true, false, false, false])
        XCTAssertEqual(open.first { $0.id == "day" }?.note.icon, "🌿")
        XCTAssertEqual(tree.rows(currentID: "day", expansion: ["month": false]).map(\.id),
                       ["year", "month", "other"])
        XCTAssertEqual(tree.rows(currentID: "other", expansion: [:]).map(\.id), ["year", "other"])
        let book = NotebookIndex(docs, scope: .tree, path: ["日记"])
        XCTAssertEqual(NotebookTree(book.notes).rows(currentID: "", expansion: [:]).map(\.depth), [0, 1, 2, 2])
        let results = NotebookIndex(docs, scope: .tree, path: ["日记"], matches: ["day": "1"])
        XCTAssertEqual(results.notes.map(\.id), ["day"])
    }

    func testTreeOrdersSiblingsWithoutChangingRecentSelectionOrFavorites() {
        let docs: [Object] = [
            ["kind":"note", "id":"later", "parentId":"oct", "treeOrder":7, "favorite":true],
            ["kind":"note", "id":"oct", "parentId":"new", "treeOrder":4],
            ["kind":"note", "id":"new", "treeOrder":2],
            ["kind":"note", "id":"feb", "parentId":"new", "treeOrder":3],
            ["kind":"note", "id":"earlier", "parentId":"oct", "treeOrder":6, "favorite":true],
            ["kind":"note", "id":"old", "treeOrder":0],
            ["kind":"note", "id":"past", "parentId":"old", "treeOrder":1]
        ]
        let recent = NotebookIndex(docs, scope: .recent)
        let tree = NotebookTree(recent.notes)
        XCTAssertEqual(recent.notes.first?.id, "later")
        XCTAssertEqual(NotebookIndex(docs, scope: .favorites).notes.map(\.id), ["later", "earlier"])
        XCTAssertEqual(tree.rows(currentID: "", expansion: [:]).map(\.id),
                       ["old", "new", "feb", "oct", "earlier", "later"])
        XCTAssertEqual(tree.rows(currentID: "past", expansion: [:]).map(\.id), ["old", "past", "new"])
    }

    func testTreeKeepsStableOrderForTiesAndMissingRanks() {
        let docs: [Object] = [
            ["kind":"note", "id":"z"], ["kind":"note", "id":"y", "treeOrder":4],
            ["kind":"note", "id":"a"], ["kind":"note", "id":"b", "treeOrder":4],
            ["kind":"note", "id":"invalid", "treeOrder":-1],
            ["kind":"note", "id":"conflict", "treeOrder":0, "conflict":true]
        ]
        let tree = NotebookTree(NotebookIndex(docs, scope: .tree).notes)
        XCTAssertEqual(tree.rows(currentID: "", expansion: [:]).map(\.id),
                       ["y", "b", "z", "a", "invalid", "conflict"])
    }

    func testProjectionNeverHidesOrReparentsChildrenUnderUnavailableParents() {
        let docs: [Object] = [
            ["kind":"note", "id":"gone", "deleted":true],
            ["kind":"note", "id":"locked", "locked":true, "path":"不显示", "icon":"🌱"],
            ["kind":"note", "id":"conflict", "conflict":true, "parentId":"direct",
             "path":"不显示", "icon":"🌱", "title":"不显示"],
            ["kind":"note", "id":"direct", "parentId":"locked"],
            ["kind":"note", "id":"unknown", "parentId":"missing"],
            ["kind":"note", "id":"orphan", "parentId":"gone"],
            ["kind":"note", "id":"uncertain", "parentId":"conflict"],
            ["kind":"note", "id":"moved", "parentId":"direct", "path":"其他"]
        ]
        let index = NotebookIndex(docs, scope: .recent)
        XCTAssertEqual(index.folders.map(\.name), ["其他"])
        let rows = NotebookTree(index.notes).rows(currentID: "", expansion: [:])
        XCTAssertEqual(rows.map(\.id), ["conflict", "direct", "unknown", "orphan", "uncertain", "moved"])
        XCTAssertTrue(rows.allSatisfy { $0.depth == 0 && !$0.hasChildren })
        XCTAssertNil(rows.first?.note.icon)
        XCTAssertEqual(rows.first?.note.title, "版本待核对")
    }

    func testCycleMembersBecomeRootsAndKeepValidDescendants() {
        let docs: [Object] = [
            ["kind":"note", "id":"ok", "parentId":"a"],
            ["kind":"note", "id":"a", "parentId":"b"],
            ["kind":"note", "id":"b", "parentId":"a"],
            ["kind":"note", "id":"loop", "parentId":"loop"]
        ]
        let tree = NotebookTree(NotebookIndex(docs, scope: .recent).notes)
        let rows = tree.rows(currentID: "ok", expansion: [:])
        XCTAssertEqual(rows.map(\.id), ["a", "ok", "b", "loop"])
        XCTAssertEqual(rows.map(\.depth), [0, 1, 0, 0])
        XCTAssertEqual(tree.rows(currentID: "ok", expansion: ["a":false]).map(\.id), ["a", "b", "loop"])
    }

    func testVirtualLegacyFoldersDoNotSplitUnfiledParentAndChild() {
        let docs: [Object] = [
            ["kind":"note", "id":"parent", "date":"2026-12-28"],
            ["kind":"note", "id":"child", "date":"2026-12-29", "parentId":"parent"]
        ]
        let root = NotebookIndex(docs, scope: .tree)
        XCTAssertTrue(root.folders.isEmpty)
        XCTAssertFalse(NotebookIndex.contains(["日记"], notes: docs, notebooks: []))
        let rows = NotebookTree(root.notes).rows(currentID: "child", expansion: [:])
        XCTAssertEqual(rows.map(\.id), ["parent", "child"])
        XCTAssertEqual(rows.map(\.depth), [0, 1])
    }

    func testIconsAcceptOneGraphemeAndRejectImportedSequencesThatExpandIntoText() {
        XCTAssertEqual(LibraryNote(["icon":"👩🏽‍💻"]).icon, "👩🏽‍💻")
        XCTAssertEqual(LibraryNote(["icon":"1f469-1f3fd-200d-1f4bb"]).icon, "👩🏽‍💻")
        XCTAssertNil(LibraryNote(["icon":"1f334-0061"]).icon)
        XCTAssertNil(LibraryNote(["icon":"1f334--fe0f"]).icon)
        XCTAssertNil(LibraryNote(["icon":"\n"]).icon)
    }

    func testDeepChainUsesStableIDsAndDoesNotRecurse() {
        var docs = [Object]()
        for index in 0..<2048 {
            let previous = index == 0 ? "" : String(index - 1)
            docs.append(["kind":"note", "id":String(index), "parentId":previous, "title":"同名"])
        }
        let tree = NotebookTree(NotebookIndex(docs, scope: .recent).notes)
        let rows = tree.rows(currentID: "2047", expansion: [:])
        XCTAssertEqual(rows.count, 2048)
        XCTAssertEqual(rows.last?.depth, 2047)
        XCTAssertEqual(tree.rows(currentID: "2047", expansion: ["0":false]).map(\.id), ["0"])
    }
}
