import XCTest
@testable import SuiLeaf

final class NoteComponentsTests: XCTestCase {
    @MainActor
    func testOnlyExistingUnprotectedTableNotesStartInPreview() async {
        let source = "正文" + NoteFields.tableEmbed("table_12")
        let draft = NoteDraft(["id": "n1", "rev": "v1", "kind": "note", "body": source])
        XCTAssertTrue(draft.preview)
        XCTAssertEqual(draft.fields.body, source)
        XCTAssertFalse(draft.dirty)
        draft.preview = false
        draft.fields.body += NoteFields.tableEmbed("ledger")
        XCTAssertFalse(draft.preview)
        XCTAssertEqual(draft.fields.body, source + NoteFields.tableEmbed("ledger"))
        XCTAssertFalse(NoteDraft(["body": source]).preview)
        XCTAssertFalse(NoteDraft(["id": "n1", "locked": true, "body": source]).preview)
        XCTAssertFalse(NoteDraft(["id": "n1", "deleted": true, "body": source]).preview)
        XCTAssertFalse(NoteDraft(["id": "n1", "body": "`![[table:ledger]]`"]).preview)
        let ordinary = NoteDraft(["id": "n1", "body": "普通笔记"])
        XCTAssertFalse(ordinary.preview)
        ordinary.fields.body += NoteFields.tableEmbed("ledger")
        XCTAssertFalse(ordinary.preview)
    }

    func testComponentsFollowSourceOrderAndDeDuplicate() async {
        let source = "资料 ![[table:A_2| 读书记录 ]]，![[table:ledger]]\n![[table:A_2]]"
        let refs = await NoteTableReference.scan(source)
        XCTAssertEqual(refs, [.init(id: "A_2", label: "读书记录"), .init(id: "ledger", label: "")])
    }

    func testIgnoresEscapedCodeAndMalformedReferences() async {
        let source = """
        \\![[table:escaped]]
        ~~~md
        ![[table:example]]
        ~~~
        ``![[table:inline]]`` ![[table:real-id]]
        ![[table:../invalid]] ![[table:unterminated] [[table:missing-bang]]
        ![[table:\(String(repeating: "z", count: 129))]]
        """
        let refs = await NoteTableReference.scan(source)
        XCTAssertEqual(refs.map(\.id), ["real-id"])
    }

    func testBuiltInLedgerUsesItsLibraryName() {
        let refs = [NoteTableReference(id: "ledger", label: "")]
        let entries = NoteTableReference.visible(refs, tables: [["id": "ledger", "title": "收支流水"]])
        XCTAssertEqual(entries.first?.label, "收支账本")
    }

    func testUnresolvedLockedOrDeletedTargetsStayHidden() async {
        let refs = await NoteTableReference.scan("![[table:one|别名]]![[table:two]]![[table:three]]![[table:four]]")
        let entries = NoteTableReference.visible(refs, tables: [
            ["id": "three", "deleted": true],
            ["id": "two", "locked": true],
            ["id": "one", "title": "表格标题", "kind": "table"]
        ])
        XCTAssertEqual(entries, [.init(id: "one", label: "表格标题")])
        XCTAssertTrue(NoteTableReference.visible([], tables: []).isEmpty)
    }
}
