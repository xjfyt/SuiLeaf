import XCTest
@testable import SuiLeaf

final class NoteIconTests: XCTestCase {
    private let catalog = NoteIconCatalog("""
    常用\t🌿\t叶子 leaf
    表情\t😄\t笑脸 smile
    自然\t🌿\t植物 herb
    人物\t👩🏽‍💻\t开发 engineer
    常用\t🌿\t香草
    """)

    func testCategoryOrderAndCompleteGraphemes() {
        XCTAssertEqual(catalog.categories, ["常用", "表情", "自然", "人物"])
        XCTAssertEqual(catalog.initialCategory(for: "👩🏽‍💻"), "人物")
        XCTAssertEqual(catalog.initialCategory(for: "🌿"), "常用")
        XCTAssertEqual(catalog.initialCategory(for: "🧸"), "常用")
        XCTAssertEqual(catalog.icons(category: "人物", search: "").map(\.id), ["👩🏽‍💻"])
        XCTAssertEqual(catalog.icons(category: "常用", search: "   ").map(\.id), ["🌿"])
    }

    func testSearchesAllCategoriesWithoutDuplicates() {
        for query in ["🌿", "植物", " HERB ", "自然\tHeRb", "叶子 Leaf", "香草"] {
            XCTAssertEqual(catalog.icons(category: "表情", search: query).map(\.id), ["🌿"])
        }
        XCTAssertTrue(catalog.icons(category: "自然", search: "植物 笑脸").isEmpty)
    }

    func testInvalidRowsCannotBecomeChoices() {
        let invalid = NoteIconCatalog("常用\t\t缺少\n常用\t👟🥾\t二个\n常用\t1\t数字\n常用\t树\t文字\n\t🌳\t缺分类")
        XCTAssertTrue(invalid.categories.isEmpty)
        XCTAssertTrue(invalid.icons(category: "常用", search: "").isEmpty)
    }

    func testBundledCatalogIsAvailableOffline() {
        let bundled = NoteIconCatalog.bundled
        XCTAssertTrue(bundled.categories.contains("常用"))
        XCTAssertGreaterThanOrEqual(bundled.categories.count, 8)
        for category in bundled.categories {
            XCTAssertFalse(bundled.icons(category: category, search: "").isEmpty)
        }
    }
}
