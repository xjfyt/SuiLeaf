import XCTest
@testable import SuiLeaf

final class MarkdownPreviewTests: XCTestCase {
    func testChineseDiaryFormattingAndLineEndings() {
        let body = "# 风景 🌿\r\n\r\n> 山色\r\n> 映在水里\r\n\r\n---\r\n- [x] 整理照片\r\n  2. 出发"
        XCTAssertEqual(PreviewBlock.parse(body), [
            .heading(1, "风景 🌿"), .quote("山色\n映在水里"), .rule,
            .item(indent: 0, marker: "☑", text: "整理照片"),
            .item(indent: 2, marker: "2.", text: "出发")
        ])
    }

    func testTableEscapedPipeAndWikiLabel() {
        let table = """
        | 描述 | 备注 | 金额 |
        | :--- | :---: | ---: |
        | [[abc|周记]] | 茶\\|水 | 0 |
        | 空白 |  |  |
        """
        XCTAssertEqual(PreviewBlock.parse(table), [
            .table(header: ["描述", "备注", "金额"], alignment: [.left, .center, .right],
                   rows: [["[[abc|周记]]", "茶|水", "0"], ["空白", "", ""]])
        ])
    }

    func testEmbedsAndCodeFences() {
        let source = """
        看![照片](asset://Pic_12-3)吧
        ![[table:ledger|月表]]
        ~~~md
        ![示例](asset://Private)
        ~~~
        """
        XCTAssertEqual(PreviewBlock.parse(source), [
            .paragraph("看"), .asset(id: "Pic_12-3", description: "照片"), .paragraph("吧"),
            .dataTable(id: "ledger", label: "月表"),
            .code(language: "md", source: "![示例](asset://Private)")
        ])
    }

    func testUntrustedLinksDoNotOpenResources() throws {
        let invalid = [
            "asset://../notes", "asset://abc/file", "asset://A?name=B", "asset://" + String(repeating: "a", count: 129),
            "file:///tmp/example", "javascript:alert(1)", "https://name:pass@example.invalid",
            "suileaf-note://remote?target=abc", "suileaf-note://local?target=table:.."
        ]
        for raw in invalid {
            let url = try XCTUnwrap(URL(string: raw))
            XCTAssertEqual(PreviewRoute(url), .blocked, raw)
        }
        let local = try XCTUnwrap(URL(string: "asset://Pic_12-3"))
        XCTAssertEqual(PreviewRoute(local), .asset("Pic_12-3"))
        let web = try XCTUnwrap(URL(string: "https://example.invalid/p.png"))
        XCTAssertEqual(PreviewRoute(web), .confirm(web))
    }

    func testNavigationAndExternalImages() throws {
        let line = "**晴天** [[晨间散步|笔记]]，![地图](https://example.invalid/p.png)"
        XCTAssertEqual(PreviewBlock.parse(line), [.paragraph(line)])
        let styled = PreviewInline.format(line)
        XCTAssertEqual(String(styled.characters), "晴天 笔记，外部图片 · 地图")
        let url = try XCTUnwrap(URL(string: "https://example.invalid/p.png"))
        let routes = styled.runs.compactMap { $0.link.map(PreviewRoute.init) }
        XCTAssertEqual(routes, [.note("晨间散步"), .confirm(url)])
        let unsafe = PreviewInline.format("[不要访问](file:///tmp/secret)")
        XCTAssertTrue(unsafe.runs.allSatisfy { $0.link == nil })
    }
}
