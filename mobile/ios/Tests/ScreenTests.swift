import SwiftUI
import XCTest
@testable import SuiLeaf

/// All identifiers, amounts, and text on these screens are fixtures. No vault or network access.
private struct ScreenFixture: SuiTransport {
    actor QueryCounter {
        private(set) var count = 0
        func complete() { count += 1 }
    }

    let note: Object
    let localOnly: Bool
    let queries = QueryCounter()

    init(localOnly: Bool = false) {
        self.localOnly = localOnly
        let day = DiaryDays().key(.now)
        note = [
            "kind":"note", "id":"first", "rev":"a", "date":day, "title":"沿着河岸走了五公里",
            "body":"风比昨天温和，路过书店，买了一本旧诗集。\n\n## 明日计划\n- [ ] 读完第一章",
            "updatedAt":day, "tags":["散步","阅读"], "favorite":true,
            "path":"日记", "parentId":"month", "icon":"👟"
        ]
    }

    func start() async throws {}

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try permit.check()
        switch request.string("op") {
        case "status":
            return ["unlocked":true, "exists":true, "vaultId":"fixture", "canRestore":localOnly,
                    "autoOpen":localOnly, "hasPassword":!localOnly, "configured":!localOnly,
                    "autoSync":!localOnly, "syncRevision":"fixture-rev"] as Object
        case "notebooks":
            if localOnly { return [Object]() }
            return [["id":"bound", "path":"旅行", "rev":"c", "icon":"🧳"], ["id":"diary", "path":"日记", "rev":"v", "icon":"🌅"]]
        case "overview":
            if localOnly { return [Object]() }
            let parts = note.string("date").split(separator: "-")
            return [note, [
                "kind":"note", "id":"year", "rev":"a1", "title":"\(parts[0])年", "path":"日记", "icon":"📔"
            ], [
                "kind":"note", "id":"month", "rev":"a2", "parentId":"year",
                "title":"\(Int(parts[1]) ?? 1)月", "path":"日记", "icon":"🗓️"
            ], [
                "kind":"note", "id":"second", "rev":"b", "title":"本月阅读清单",
                "body":"散文和传记各一本。", "path":"阅读", "tags":["清单"]
            ]]
        case "quickFind":
            let records = try await send(["op":"overview"], permit: permit) as? [Object] ?? []
            return records.map { $0.filter { $0.key != "body" } }
        case "query":
            await queries.complete()
            return [
                "ledger":["CNY":["income":"0.00", "expense":"28.50", "balance":"-28.50"]],
                "rows":[["id":"r", "date":note.string("date"), "direction":"expense", "category":"书籍",
                         "amount":"28.50", "currency":"CNY", "memo":"旧诗集"]],
                "visible":1, "total":1
            ] as Object
        case "tables":
            return [
                ["id":"ledger", "kind":"table", "title":"收支账本", "columns":[
                    ["id":"date", "name":"日期", "kind":"date"],
                    ["id":"category", "name":"分类", "kind":"text"],
                    ["id":"amount", "name":"金额", "kind":"money"]
                ]],
                ["id":"books", "kind":"table", "title":"书架",
                 "columns":[["id":"name"], ["id":"author"]], "views":[["id":"all"]]]
            ] as [Object]
        default: throw HostError("未支持的测试请求")
        }
    }
}

final class ScreenTests: XCTestCase {
    /// Capture only the hosted view in an ephemeral window. This excludes the system UI.
    @MainActor
    func testChineseScreensRenderInSimulator() async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        defer {
            window.isHidden = true
            window.rootViewController = nil
        }
        let fixture = ScreenFixture()
        let model = SuiModel(bridge: fixture)
        await model.didUnlock()
        XCTAssertEqual(model.notes.count, 4)
        model.currentNoteID = fixture.note.string("id")
        let empty = SuiModel(bridge: ScreenFixture(localOnly: true))
        await empty.didUnlock()
        var linked = fixture.note
        linked["body"] = fixture.note.string("body") + "\n\n![[table:books]]"
        let screens: [(String, AnyView)] = [
            ("LocalSettings", AnyView(NavigationStack { SettingsView() }.environmentObject(empty))),
            ("SetPassword", AnyView(NavigationStack {
                CredentialForm(action: .initialPassword, vaultID: "fixture", epoch: empty.sessionEpoch)
            }.environmentObject(empty))),
            ("UnlockDark", AnyView(Welcome())),
            ("Home", AnyView(WritingDesk())),
            ("Editor", AnyView(NoteEditor(note: fixture.note))),
            ("EditorDark", AnyView(NoteEditor(note: fixture.note))),
            ("Notebook", AnyView(NotebookView())),
            ("NotebookDark", AnyView(NotebookView())),
            ("Search", AnyView(QuickSearch())),
            ("SearchDark", AnyView(QuickSearch())),
            ("Icons", AnyView(NoteIconPicker(current: "👟") { _ in })),
            ("IconsDark", AnyView(NoteIconPicker(current: "👟") { _ in })),
            ("TableLink", AnyView(NoteEditor(note: linked))),
            ("Ledger", AnyView(NavigationStack { TableDetailView(tableID: "ledger") })),
            ("Calendar", AnyView(NavigationStack { DiaryCalendarView() })),
            ("Settings", AnyView(NavigationStack { SettingsView() })),
            ("LargeType", AnyView(NoteEditor(note: fixture.note).dynamicTypeSize(.accessibility2)))
        ]
        for (name, screen) in screens {
            let counter = await fixture.queries.count
            let view = screen.environmentObject(model)
                .environment(\.locale, Locale(identifier: "zh_Hans_CN"))
                .leafAppearance(LeafAppearance(mode: name.hasSuffix("Dark") ? .abyss : .light,
                                               accent: name == "TableLink" ? .violet : .blue))
            let host = UIHostingController(rootView: view)
            host.overrideUserInterfaceStyle = name.hasSuffix("Dark") ? .dark : .light
            UIView.performWithoutAnimation {
                window.rootViewController = host
                window.isHidden = false
                host.view.layoutIfNeeded()
            }
            // Wait for the synthetic ledger read, then let SwiftUI commit its response.
            if name == "Ledger" {
                for _ in 0..<80 {
                    if await fixture.queries.count > counter { break }
                    try await Task.sleep(for: .milliseconds(50))
                }
                let completed = await fixture.queries.count
                XCTAssertGreaterThan(completed, counter, name)
            }
            try await Task.sleep(for: .milliseconds(420))
            if name == "Calendar" || name == "Notebook" || name == "Search" {
                let after = await fixture.queries.count
                XCTAssertEqual(after, counter, "普通文档、搜索和日历不应读取流水")
            }
            host.view.layoutIfNeeded()
            let bounds = host.view.bounds
            XCTAssertGreaterThan(bounds.width, 0)
            XCTAssertGreaterThan(bounds.height, 0)
            let image = UIGraphicsImageRenderer(bounds: bounds).image { _ in
                XCTAssertTrue(host.view.drawHierarchy(in: bounds, afterScreenUpdates: true))
            }
            let attachment = XCTAttachment(image: image)
            attachment.name = name
            attachment.lifetime = .keepAlways
            add(attachment)
            XCTAssertNil(model.message)
            window.isHidden = true
            window.rootViewController = nil
        }
    }
}
