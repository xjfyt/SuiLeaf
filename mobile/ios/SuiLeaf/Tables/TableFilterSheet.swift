import SwiftUI

private typealias FilterObject = [String: Any]

private struct FilterColumn: Identifiable {
    let id: String
    let title: String
    let kind: String

    init(_ value: FilterObject) {
        id = value.string("id")
        let label = value.string("name")
        title = label.isEmpty ? id : label
        kind = value.string("kind")
    }

    var numeric: Bool { ["number", "money", "formula"].contains(kind) }

    var operators: [String] {
        var codes = ["eq", "ne"]
        if numeric || kind == "date" || kind == "month" {
            codes += ["gt", "gte", "lt", "lte", "between"]
        } else if kind != "checkbox" {
            codes.append("contains")
        }
        if kind != "checkbox" { codes.append("in") }
        return codes + ["isEmpty", "notEmpty"]
    }

    var summaries: [String] {
        ["", "none"] + (numeric ? ["sum", "average", "min", "max"] : []) + ["count", "filled", "empty", "unique"]
    }
}

private struct FilterSortKey: Identifiable, Equatable {
    let id = UUID()
    var column: String
    var descending: Bool
}

private struct FilterCondition: Identifiable, Equatable {
    let id = UUID()
    var column: String
    var op = "eq"
    var input = ""
    var end = ""
    var checked = true

    init(column: String) {
        self.column = column
    }

    init(_ value: FilterObject) {
        column = value.string("column")
        op = value.string("op")
        if let operands = value["value"] as? [Any] {
            let parts = operands.map { String(describing: $0) }
            if op == "between" {
                input = parts.first ?? ""
                end = parts.dropFirst().first ?? ""
            } else {
                input = parts.joined(separator: "\n")
            }
        } else if let operand = value["value"], !(operand is NSNull) {
            input = String(describing: operand)
            checked = operand as? Bool ?? true
        }
    }

    func json(checkbox: Bool) -> FilterObject {
        var rule: FilterObject = ["column": column, "op": op]
        switch op {
        case "isEmpty", "notEmpty": break
        case "between": rule["value"] = [input, end]
        case "in": rule["value"] = input.components(separatedBy: .newlines).filter { !$0.isEmpty }
        default:
            if checkbox {
                rule["value"] = checked
            } else {
                rule["value"] = input
            }
        }
        return rule
    }
}

private let filterLabels = [
    "eq": "等于", "ne": "不等于", "in": "其中之一", "contains": "包含",
    "gt": "大于", "gte": "大于等于", "lt": "小于", "lte": "小于等于",
    "between": "范围内", "isEmpty": "为空", "notEmpty": "非空",
    "": "按表格设置", "none": "不统计", "sum": "求和", "average": "平均值", "min": "最小值", "max": "最大值",
    "count": "总行数", "filled": "非空数", "empty": "空白数", "unique": "不同值数"
]

/// 视图只存取数条件，筛选、分组和精确金额计算交给共享核心。
struct TableFilterSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    private let columns: [FilterColumn]
    private let tableRevision: [String]
    @State private var initialRevision: [String]
    @State private var original: FilterObject
    private let onApply: (FilterObject, String?) async throws -> Void
    @State private var conditions: [FilterCondition]
    @State private var sort: [FilterSortKey]
    @State private var all: Bool
    @State private var group: String
    @State private var summaries: [String: String]
    @State private var name = ""
    @State private var applying = false
    @State private var changed = false
    @State private var errorText: String?

    init(table: [String: Any], view: [String: Any],
         onApply: @escaping ([String: Any], String?) async throws -> Void) {
        columns = table.items("columns").map(FilterColumn.init)
        let identity = [table.string("id"), table.string("rev")]
        tableRevision = identity
        _initialRevision = State(initialValue: identity)
        _original = State(initialValue: view)
        self.onApply = onApply
        _conditions = State(initialValue: view.items("filters").map { FilterCondition($0) })
        _sort = State(initialValue: view.items("sort").map {
            FilterSortKey(column: $0.string("column"), descending: $0.flag("desc"))
        })
        _all = State(initialValue: view.string("match") != "any")
        _group = State(initialValue: view.string("groupBy"))
        _summaries = State(initialValue: view["summaries"] as? [String: String] ?? [:])
    }

    var body: some View {
        NavigationStack {
            Form {
                conditionSection.listRowBackground(Color.surface)
                sortSection.listRowBackground(Color.surface)
                summarySection.listRowBackground(Color.surface)
                savedViewSection.listRowBackground(Color.surface)
                Button {
                    conditions = []
                    sort = []
                    group = ""
                    all = true
                    summaries = [:]
                } label: {
                    Label("重置条件与统计", systemImage: "arrow.counterclockwise")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .listRowBackground(Color.clear)
            }
            .scrollContentBackground(.hidden)
            .background(Color.paper)
            .tint(Color.pine)
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("筛选与统计")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if applying { ProgressView() }
                    else { Button("应用") { apply(save: false) } }
                }
            }
            .disabled(applying)
            .interactiveDismissDisabled(applying)
            .alert("无法应用视图", isPresented: Binding(
                get: { errorText != nil }, set: { if !$0 { errorText = nil } }
            )) {
                Button("好", role: .cancel) {}
            } message: { Text(errorText ?? "") }
        }
        .onChange(of: conditions) { changed = true }
        .onChange(of: sort) { changed = true }
        .onChange(of: group) { changed = true }
        .onChange(of: all) { changed = true }
        .onChange(of: summaries) { changed = true }
        .keepDraftWhileLocked(changed || !name.isEmpty || applying)
    }

    private var savedViewSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 12) {
                TextField("新视图名称", text: $name)
                    .submitLabel(.done)
                    .foregroundStyle(Color.ink)
                if !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Button { apply(save: true) } label: {
                        Label("另存并应用", systemImage: "bookmark.fill")
                            .font(.subheadline.weight(.medium))
                    }
                    .leafGlassAction()
                }
            }
            .padding(.vertical, 4)
        } header: {
            FilterHeading(title: "保存为视图", symbol: "bookmark")
        } footer: {
            Text("直接应用只影响本次查看。填写名称可另存到视图菜单。")
        }
    }

    private var conditionSection: some View {
        Section {
            if conditions.count > 1 {
                if typeSize.isAccessibilitySize {
                    matchPicker.pickerStyle(.menu)
                } else {
                    matchPicker.pickerStyle(.segmented)
                }
            }
            ForEach($conditions) { $condition in
                let conditionID = condition.id
                ConditionEditor(rule: $condition, columns: columns) {
                    conditions.removeAll { $0.id == conditionID }
                }
            }
            Menu {
                ForEach(columns) { field in
                    Button(field.title) { conditions.append(FilterCondition(column: field.id)) }
                }
            } label: {
                Label("添加条件", systemImage: "plus")
            }
        } header: {
            FilterHeading(title: "筛选", symbol: "line.3.horizontal.decrease.circle", count: conditions.count)
        }
    }

    private var matchPicker: some View {
        Picker("条件组合", selection: $all) {
            Text("全部满足").tag(true)
            Text("满足任一").tag(false)
        }
    }

    private var sortSection: some View {
        Section {
            ForEach($sort) { $key in
                let keyID = key.id
                let layout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading))
                    : AnyLayout(HStackLayout())
                layout {
                    Text(columns.first { $0.id == key.column }?.title ?? key.column)
                        .foregroundStyle(Color.ink)
                    HStack {
                        if !typeSize.isAccessibilitySize { Spacer() }
                        Picker("排序方向", selection: $key.descending) {
                            Label("升序", systemImage: "arrow.up").tag(false)
                            Label("降序", systemImage: "arrow.down").tag(true)
                        }.labelsHidden().pickerStyle(.menu)
                        if typeSize.isAccessibilitySize { Spacer() }
                        FilterRemoveButton(label: "移除排序") {
                            sort.removeAll { $0.id == keyID }
                        }
                    }
                }
            }.onMove { sort.move(fromOffsets: $0, toOffset: $1) }
            if sort.count < columns.count {
                Menu {
                    ForEach(columns) { field in
                        if !sort.contains(where: { $0.column == field.id }) {
                            Button(field.title) {
                                sort.append(FilterSortKey(column: field.id, descending: false))
                            }
                        }
                    }
                } label: {
                    Label("添加排序列", systemImage: "plus")
                }
            }
        } header: {
            FilterHeading(title: "排序优先级", symbol: "arrow.up.arrow.down", count: sort.count)
        }
    }

    private var summarySection: some View {
        Section {
            Picker("分组", selection: $group) {
                Text("不分组").tag("")
                if columns.contains(where: { $0.id == "date" && $0.kind == "date" }) {
                    Text("按月").tag("month")
                    Text("按年").tag("year")
                }
                ForEach(columns) { field in
                    if !["month", "year"].contains(field.id) {
                        Text(field.title).tag(field.id)
                    }
                }
            }
            DisclosureGroup {
                ForEach(columns) { field in
                    Picker(field.title, selection: Binding(
                        get: { summaries[field.id] ?? "" },
                        set: { summaries[field.id] = $0.isEmpty ? nil : $0 }
                    )) {
                        ForEach(field.summaries, id: \.self) { key in
                            Text(filterLabels[key] ?? key).tag(key)
                        }
                    }
                }
            } label: {
                Text("各列统计").foregroundStyle(Color.ink)
            }
        } header: {
            FilterHeading(title: "汇总", symbol: "sum")
        }
    }

    private func apply(save: Bool) {
        guard !applying else { return }
        guard initialRevision == tableRevision else {
            errorText = TableData.Problem.changed.localizedDescription
            return
        }
        var view = original
        view["filters"] = conditions.map { rule in
            rule.json(checkbox: columns.first(where: { $0.id == rule.column })?.kind == "checkbox")
        }
        view["match"] = all ? "all" : "any"
        view["groupBy"] = group.isEmpty ? nil : group
        view["sort"] = sort.map { ["column": $0.column, "desc": $0.descending] as FilterObject }
        view["summaries"] = summaries
        let title = save ? name.trimmingCharacters(in: .whitespacesAndNewlines) : nil
        applying = true
        Task { @MainActor in
            defer { applying = false }
            do {
                try await onApply(view, title)
                dismiss()
            } catch {
                errorText = error.localizedDescription
            }
        }
    }
}

private struct FilterHeading: View {
    let title: String
    let symbol: String
    var count = 0

    var body: some View {
        HStack {
            Image(systemName: symbol).foregroundStyle(Color.pine).accessibilityHidden(true)
            Text(title).foregroundStyle(Color.ink)
            if count > 0 {
                Text("\(count)").monospacedDigit().foregroundStyle(.secondary)
            }
        }
        .font(.subheadline.weight(.semibold))
        .accessibilityElement(children: .combine)
    }
}

private struct FilterRemoveButton: View {
    let label: String
    let remove: () -> Void

    var body: some View {
        Button(action: remove) {
            Image(systemName: "minus.circle")
                .foregroundStyle(.secondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(label)
    }
}

private struct ConditionEditor: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Binding var rule: FilterCondition
    let columns: [FilterColumn]
    let remove: () -> Void

    var body: some View {
        let field = columns.first(where: { $0.id == rule.column })
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
            : AnyLayout(HStackLayout())
        VStack(alignment: .leading, spacing: 8) {
            layout {
                Text(field?.title ?? "原列已移除").font(.headline).foregroundStyle(Color.ink)
                HStack {
                    if !typeSize.isAccessibilitySize { Spacer() }
                    if let field {
                        Picker("条件", selection: $rule.op) {
                            ForEach(field.operators, id: \.self) { op in
                                Text(filterLabels[op] ?? op).tag(op)
                            }
                        }.labelsHidden().pickerStyle(.menu)
                    }
                    if typeSize.isAccessibilitySize { Spacer() }
                    FilterRemoveButton(label: "移除条件", remove: remove)
                }
            }
            if let field, !["isEmpty", "notEmpty"].contains(rule.op) {
                if field.kind == "checkbox" {
                    Toggle("已勾选", isOn: $rule.checked)
                } else {
                    operands(field).textFieldStyle(.roundedBorder)
                }
            }
        }.padding(.vertical, 4)
    }

    @ViewBuilder private func operands(_ field: FilterColumn) -> some View {
        let date = field.kind == "date" || field.kind == "month"
        let hint = field.kind == "month" ? "YYYY-MM" : (date ? "YYYY-MM-DD" : "值")
        if rule.op == "in" {
            TextField("每行输入一个值", text: $rule.input, axis: .vertical)
                .lineLimit(2...6)
        } else if field.id == "direction" && field.kind == "select" {
            let direction = Picker("方向", selection: $rule.input) {
                Text("请选择").tag("")
                Text("收入").tag("income")
                Text("支出").tag("expense")
            }
            if typeSize.isAccessibilitySize {
                direction.pickerStyle(.menu)
            } else {
                direction.pickerStyle(.segmented)
            }
        } else {
            TextField(rule.op == "between" ? "下限 · " + hint : hint, text: $rule.input)
                .keyboardType(date || field.numeric ? .numbersAndPunctuation : .default)
            if rule.op == "between" {
                TextField("上限 · " + hint, text: $rule.end)
                    .keyboardType(date || field.numeric ? .numbersAndPunctuation : .default)
            }
            if date {
                let layout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading))
                    : AnyLayout(HStackLayout())
                layout {
                    Button("本月") { setRange(.month, 0, field.kind) }
                    Button("上月") { setRange(.month, -1, field.kind) }
                    Button("今年") { setRange(.year, 0, field.kind) }
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
            }
        }
    }

    // 用本地公历日期，避免 UTC 转换改变所属日期。核心按闭区间比较。
    private func setRange(_ unit: Calendar.Component, _ offset: Int, _ kind: String) {
        let calendar = Calendar(identifier: .gregorian)
        guard let date = calendar.date(byAdding: unit, value: offset, to: Date()),
              let range = calendar.dateInterval(of: unit, for: date),
              let last = calendar.date(byAdding: .day, value: -1, to: range.end) else { return }
        let formatter = TableData.dateFormat()
        if kind == "month" { formatter.dateFormat = "yyyy-MM" }
        rule.op = "between"
        rule.input = formatter.string(from: range.start)
        rule.end = formatter.string(from: last)
    }
}
