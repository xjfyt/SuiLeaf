import SwiftUI
import UniformTypeIdentifiers

private struct RowEdit: Identifiable {
    let id = UUID()
    let table: Object
    let row: Object
}

struct TableDetailView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dynamicTypeSize) private var typeSize
    let tableID: String
    let followSource: ((String) -> Void)?

    init(tableID: String, followSource: ((String) -> Void)? = nil) {
        self.tableID = tableID
        self.followSource = followSource
    }

    @State private var result: Object = [:]
    @State private var active: Object = [:]
    @State private var serial = 0
    @State private var issue: String?
    @State private var filter = false
    @State private var schema = false
    @State private var editing: RowEdit?
    @State private var grid = false
    @State private var exporting = false
    @State private var confirm = false
    @State private var csv: TableCSV?
    @State private var rowRequest: UUID?

    private var table: Object { model.tables.first { $0.string("id") == tableID } ?? [:] }
    private var ledger: Bool { tableID == "ledger" }
    private var title: String { TableData.title(table) }
    private var viewTitle: String {
        if active.isEmpty { return "全部记录" }
        if active.string("name").isEmpty { return "临时视图" }
        return active.string("name")
    }
    private var requestID: String { "\(tableID)/\(model.generation)/\(serial)" }

    var body: some View {
        Group {
            if table.isEmpty || table.flag("locked") || table.flag("conflict") {
                ContentUnavailableView("数据表暂时不可访问", systemImage: "tablecells.badge.ellipsis")
            } else {
                tableContent
                    .toolbar {
                        ToolbarItemGroup(placement: .topBarTrailing) {
                            Button("添加", systemImage: "plus") { editing = RowEdit(table: table, row: [:]) }
                            moreMenu
                        }
                    }
            }
        }
        .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
        .task(id: requestID) { await readTable() }
        .sheet(item: $editing) { entry in TableEntryForm(table: entry.table, row: entry.row) }
        .navigationDestination(isPresented: $schema) {
            TableSchemaSheet(table: table) { changed in
                _ = try await model.call(TableData.save(changed, kind: "table"))
                await model.refresh()
            }
        }
        .sheet(isPresented: $filter) {
            TableFilterSheet(table: table, view: active, onApply: applyView)
        }
        .confirmationDialog("将导出明文 CSV，独立锁定和冲突行不参与", isPresented: $confirm, titleVisibility: .visible) {
            Button("当前视图 · \(result["visible"] as? Int ?? 0) 行") { export(active) }
            if !active.isEmpty { Button("全表 · \(result["total"] as? Int ?? 0) 行") { export([:]) } }
        }
        .fileExporter(isPresented: $exporting, document: csv, contentType: .commaSeparatedText,
                      defaultFilename: "SuiLeaf") { output in
            csv = nil
            if case let .failure(error) = output { model.report(error) }
        }
    }

    private var viewSelector: some View {
        Menu {
            Button("全部记录", systemImage: "list.bullet") { select([:]) }
            if ledger {
                Button("本月", systemImage: "calendar") {
                    select(TableData.thisMonth().merging(["name": "本月"]) { _, value in value })
                }
            }
            let views = table.items("views")
            if !views.isEmpty {
                Section("已保存的视图") {
                    ForEach(views.indices, id: \.self) { index in
                        Button(views[index].string("name")) { select(views[index]) }
                    }
                }
            }
        } label: {
            HStack(spacing: 8) {
                Text(viewTitle).font(.subheadline.weight(.semibold)).lineLimit(1)
                Image(systemName: "chevron.down").font(.caption.bold())
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
            .frame(minHeight: 44)
            .contentShape(Capsule())
            .leafGlassSurface(radius: 24, interactive: true)
        }
    }

    private var viewControls: some View {
        let visible = result["visible"] as? Int ?? 0
        let total = result["total"] as? Int ?? 0
        let count = active.items("filters").count
        return LeafGlassGroup {
            HStack(spacing: 12) {
                viewSelector
                Spacer(minLength: 0)
                if !result.isEmpty && !typeSize.isAccessibilitySize {
                    Text("\(visible) / \(total)")
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(.secondary)
                        .contentTransition(.numericText())
                        .accessibilityLabel("共 \(total) 条，显示 \(visible) 条")
                }
                Button { filter = true } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "line.3.horizontal.decrease")
                        if !typeSize.isAccessibilitySize {
                            Text(count > 0 ? "筛选 \(count)" : "筛选")
                        }
                    }
                    .font(.subheadline.weight(.semibold)).frame(minHeight: 30)
                }
                .leafGlassAction(prominent: count > 0)
                .accessibilityLabel(count > 0 ? "筛选，已设置 \(count) 个条件" : "筛选和统计")
                .fixedSize()
            }
        }
        .padding(.horizontal, 20).padding(.vertical, 8)
    }

    private var tableContent: some View {
        VStack(spacing: 0) {
            viewControls
            if let issue {
                ContentUnavailableView("读取表格失败", systemImage: "exclamationmark.triangle",
                                       description: Text(issue))
                Button("清除条件并重试") { select([:]) }.leafGlassAction().padding()
            } else if result.isEmpty {
                Spacer()
                ProgressView()
                Spacer()
            } else if grid {
                TableAlerts(result: result).padding(.horizontal)
                TableGrid(table: table, result: result, edit: startEditing)
            } else {
                list
            }
        }.background(Color.paper)
    }

    private var list: some View {
        List {
            Section {
                TableAlerts(result: result)
                if ledger {
                    LedgerTotals(values: result["ledger"] as? Object ?? [:], featured: true)
                }
                TableSummary(table: table, result: result, values: result["summaries"] as? Object ?? [:])
                if !active.items("filters").isEmpty {
                    DisclosureGroup("核对全表合计") {
                        if ledger { LedgerTotals(values: result["ledgerTotals"] as? Object ?? [:]) }
                        TableSummary(table: table, result: result, values: result["totals"] as? Object ?? [:])
                    }
                }
                let errors = result.items("errors")
                if !errors.isEmpty {
                    DisclosureGroup("查看异常单元格") {
                        ForEach(0..<min(20, errors.count), id: \.self) { index in
                            let problem = errors[index]
                            Button {
                                startEditing(["id": problem.string("rowId")])
                            } label: {
                                Text("\(problem.string("column")) · \(problem.string("message"))")
                                    .font(.footnote)
                            }
                        }
                    }
                }
            }.listRowBackground(Color.surface)
            let groups = result.items("groups")
            if !groups.isEmpty {
                ForEach(groups.indices, id: \.self) { index in
                    let group = groups[index]
                    Section {
                        DisclosureGroup {
                            records(group.items("rows"))
                        } label: {
                            Text("\(groupTitle(group)) · \(group["count"] as? Int ?? 0) 条")
                        }
                        if ledger { LedgerTotals(values: group["ledger"] as? Object ?? [:]) }
                        TableSummary(table: table, result: result, values: group["summaries"] as? Object ?? [:])
                    }.listRowBackground(Color.surface)
                }
            } else if result.items("rows").isEmpty {
                emptyState.listRowBackground(Color.clear)
            } else {
                Section("明细") { records(result.items("rows")) }
                    .listRowBackground(Color.surface)
            }
        }
        .contentMargins(.top, 8, for: .scrollContent)
        .scrollContentBackground(.hidden)
        .refreshable { await model.refresh() }
    }

    private var emptyState: some View {
        let filtered = !active.items("filters").isEmpty
        return ContentUnavailableView {
            Label(filtered ? "没有匹配的记录" : "还没有记录", systemImage: "tablecells")
        } description: {
            if !filtered && !ledger {
                Text(table.items("columns").prefix(4).map { $0.string("name") }.joined(separator: " · "))
            }
        } actions: {
            if filtered {
                Button("清除筛选") { select([:]) }.leafGlassAction()
            } else {
                Button {
                    editing = RowEdit(table: table, row: [:])
                } label: {
                    Label(ledger ? "记一笔" : "添加一行", systemImage: "plus")
                }
                .leafGlassAction(prominent: true)
                if !ledger {
                    Button("设置表名和列") { schema = true }.buttonStyle(.borderless)
                }
            }
        }
    }

    private func groupTitle(_ group: Object) -> String {
        let name = TableData.display(group["key"])
        if ledger && active.string("groupBy") == "direction" {
            if name == "income" { return "收入" }
            if name == "expense" { return "支出" }
        }
        return name.isEmpty ? "未填写" : name
    }

    private func records(_ rows: [Object]) -> some View {
        let columns = table.items("columns")
        return ForEach(rows.indices, id: \.self) { index in
            let row = rows[index]
            HStack {
                Button { startEditing(row) } label: {
                    TableRowCard(row: row, ledger: ledger, columns: columns)
                }.buttonStyle(.plain)
                if ledger, !row.string("noteId").isEmpty {
                    Button("来源笔记", systemImage: "doc.text") {
                        if let followSource {
                            followSource(row.string("noteId"))
                        } else if let note = model.notes.first(where: { $0.string("id") == row.string("noteId") }) {
                            model.openNote(note)
                        } else { model.report(HostError("来源笔记暂时无法打开。")) }
                    }.labelStyle(.iconOnly).buttonStyle(.borderless)
                }
            }
        }
    }

    private var moreMenu: some View {
        Menu {
            Button(grid ? "切换到列表" : "查看宽表", systemImage: grid ? "list.bullet" : "tablecells") {
                grid.toggle()
            }
            if !ledger {
                Button("表名、列和公式", systemImage: "slider.horizontal.3") { schema = true }
            }
            Button("导出 CSV", systemImage: "square.and.arrow.up") { confirm = true }
                .disabled(result.isEmpty)
        } label: { Label("更多", systemImage: "ellipsis") }
    }

    @MainActor private func readTable() async {
        let expected = requestID
        issue = nil
        guard !table.isEmpty, !table.flag("locked"), !table.flag("conflict") else { result = [:]; return }
        do {
            let response = try await model.object(["op": "query", "tableId": tableID, "view": active])
            guard !Task.isCancelled, expected == requestID else { return }
            result = response
        } catch {
            if !Task.isCancelled && expected == requestID {
                result = [:]
                issue = error.localizedDescription
            }
        }
    }

    private func select(_ view: Object) {
        active = view
        result = [:]
        serial &+= 1
    }

    @MainActor private func applyView(_ view: Object, saveAs: String?) async throws {
        var updated = table
        var next = view
        next["id"] = nil
        next["name"] = nil
        _ = try await model.object(["op": "query", "tableId": tableID, "view": next])
        guard table.string("rev") == updated.string("rev"), !table.isEmpty else { throw TableData.Problem.changed }
        if let name = saveAs {
            next["id"] = UUID().uuidString
            next["name"] = name
            updated["views"] = updated.items("views") + [next]
            _ = try await model.call(TableData.save(updated, kind: "table"))
            await model.refresh()
        }
        select(next)
    }

    /// Fetch original values, because the projection can hide fields or show a formula error as null.
    private func startEditing(_ selection: Object) {
        let token = UUID()
        rowRequest = token
        let original = table
        Task { @MainActor in
            do {
                let row = try await model.object(["op": "get", "id": selection.string("id")])
                guard rowRequest == token else { return }
                guard row.string("tableId") == tableID, row.string("kind") == "row",
                      row.string("id") == selection.string("id"),
                      selection.string("rev").isEmpty || row.string("rev") == selection.string("rev"),
                      !row.flag("deleted"), !row.flag("locked"), !row.flag("conflict"),
                      original.string("rev") == table.string("rev")
                else { throw TableData.Problem.changed }
                editing = RowEdit(table: original, row: row)
            } catch { model.report(error) }
        }
    }

    private func export(_ view: Object) {
        let expectedCount = result[view.isEmpty ? "total" : "visible"] as? Int
        let expected = requestID
        Task { @MainActor in
            do {
                let file = try await model.object(["op": "csvExport", "tableId": tableID, "view": view])
                guard expected == requestID, expectedCount == file["count"] as? Int else {
                    throw TableData.Problem.changed
                }
                guard file.items("errors").isEmpty else {
                    throw HostError("发现异常单元格，直接导出会丢失这些原始值。请先检查列和公式。")
                }
                csv = TableCSV(text: file.string("text"))
                exporting = true
            } catch { model.report(error) }
        }
    }
}
