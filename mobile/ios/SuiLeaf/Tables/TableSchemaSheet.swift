import Foundation
import SwiftUI

/// The owner supplies the original revision to the service after accepting this draft.
struct TableSchemaSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var title: String
    @State private var columns: [SchemaColumn]
    @State private var saving = false
    @State private var changed = false
    @State private var issue: String?
    @State private var confirmTypeChanges = false
    @State private var confirmDiscard = false

    // Keep the revision that opened this page even when sync refreshes its parent.
    @State private var original: [String: Any]
    private let onSave: ([String: Any]) async throws -> Void

    init(table: [String: Any], onSave: @escaping ([String: Any]) async throws -> Void) {
        _original = State(initialValue: table)
        self.onSave = onSave
        _title = State(initialValue: table["title"] as? String ?? "")
        let fields = table["columns"] as? [[String: Any]] ?? []
        _columns = State(initialValue: table.isEmpty ? [SchemaColumn(name: "项目")] : fields.map(SchemaColumn.init(json:)))
    }

    private var saveButton: some View {
        Button {
            if columns.contains(where: \.typeChanged) {
                confirmTypeChanges = true
            } else {
                save()
            }
        } label: {
            if saving {
                ProgressView()
            } else {
                Text(original.isEmpty ? "创建" : "保存").bold()
            }
        }
        .disabled(saving)
        .confirmationDialog("已有记录会按新类型显示。请核对原值和相关公式。", isPresented: $confirmTypeChanges, titleVisibility: .visible) {
            Button("保存列类型更改", action: save)
            Button("取消", role: .cancel) {}
        }
    }

    var body: some View {
        Form {
            Section("笔记标题") {
                HStack(spacing: 12) {
                    Image(systemName: "tablecells")
                        .foregroundStyle(Color.pine)
                        .accessibilityHidden(true)
                    TextField("例如每月开支", text: $title)
                        .font(.title3.weight(.medium))
                        .foregroundStyle(Color.ink)
                        .accessibilityLabel("笔记标题")
                }
                .padding(.vertical, 5)
            }
            .listRowBackground(Color.surface)
            Section {
                ForEach($columns) { $field in
                    NavigationLink {
                        SchemaColumnEditor(field: $field, fields: columns)
                    } label: {
                        SchemaColumnLabel(field: field)
                    }
                    .deleteDisabled(field.existing || columns.count == 1)
                }
                .onMove { columns.move(fromOffsets: $0, toOffset: $1) }
                .onDelete { offsets in
                    for index in offsets.reversed() where columns.count > 1 && !columns[index].existing {
                        columns.remove(at: index)
                    }
                }
            } header: {
                HStack {
                    Text("\(columns.count) 列").monospacedDigit()
                    Spacer()
                    EditButton()
                }
            } footer: {
                Text("轻点列名设置类型和汇总。拖动可排序，左滑可移除新增列。")
            }
            .listRowBackground(Color.surface)
            Button {
                columns.append(SchemaColumn(name: ""))
            } label: {
                Label("添加列", systemImage: "plus")
                    .font(.body.weight(.medium))
                    .frame(maxWidth: .infinity, minHeight: 36)
            }
            .leafGlassAction()
            .disabled(columns.count >= 512)
            .listRowInsets(EdgeInsets())
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
        }
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .scrollDismissesKeyboard(.interactively)
        .disabled(saving)
        .navigationTitle(original.isEmpty ? "新建表格笔记" : "表格笔记设置")
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(changed || saving)
        .toolbar {
            if changed {
                ToolbarItem(placement: .topBarLeading) {
                    Button("取消") { confirmDiscard = true }
                        .disabled(saving)
                        .confirmationDialog("放弃尚未保存的修改？", isPresented: $confirmDiscard, titleVisibility: .visible) {
                            Button("放弃修改", role: .destructive) { dismiss() }
                            Button("继续编辑", role: .cancel) {}
                        }
                }
            }
            ToolbarItem(placement: .confirmationAction) { saveButton }
        }
        .alert("表格笔记未保存", isPresented: Binding(
            get: { issue != nil },
            set: { if !$0 { issue = nil } }
        )) {
            Button("继续编辑", role: .cancel) {}
        } message: {
            Text(issue ?? "")
        }
        .tint(Color.pine)
        .onChange(of: title) { changed = true }
        .onChange(of: columns) { changed = true }
        .keepDraftWhileLocked(changed || saving)
        .interactiveDismissDisabled(saving || changed)
    }

    private func save() {
        guard !saving else { return }
        let cleanTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanTitle.isEmpty else {
            issue = "请填写笔记标题。"
            return
        }
        guard (1...512).contains(columns.count) else {
            issue = "每张表需包含 1 到 512 列。"
            return
        }
        if !original.isEmpty {
            guard original["locked"] as? Bool != true,
                  original["deleted"] as? Bool != true,
                  original["conflict"] as? Bool != true else {
                issue = "笔记已锁定、被移入回收站或存在冲突，请先检查笔记状态。"
                return
            }
            guard let stored = original["columns"] as? [[String: Any]],
                  stored.count == columns.filter(\.existing).count else {
                issue = "列定义不完整，请重新打开这篇笔记。"
                return
            }
        }
        let ids = Set(columns.map(\.key))
        guard ids.count == columns.count, !ids.contains("") else {
            issue = "列标识缺失或重复，请检查导入的表格笔记。"
            return
        }
        var names = Set<String>()
        for (offset, field) in columns.enumerated() {
            let name = field.trimmedName
            guard !name.isEmpty else {
                issue = "请填写第 \(offset + 1) 列的名称。"
                return
            }
            guard names.insert(name).inserted else {
                issue = "第 \(offset + 1) 列的名称与其他列重复。"
                return
            }
            if field.kind == "formula" && field.expression.isEmpty {
                issue = "请给第 \(offset + 1) 列填写公式。"
                return
            }
            if field.numeric && field.expression.utf8.count > 4096 {
                issue = "第 \(offset + 1) 列的公式超过 4096 字节。"
                return
            }
        }
        var result = original
        result["title"] = cleanTitle
        result["columns"] = columns.map { $0.json(fields: columns) }
        if result["views"] == nil { result["views"] = [] as [[String: Any]] }
        saving = true
        Task { @MainActor in
            do {
                try await onSave(result)
                dismiss()
            } catch {
                saving = false
                issue = error.localizedDescription
            }
        }
    }
}

private struct SchemaColumn: Identifiable, Equatable {
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.id == rhs.id && lhs.name == rhs.name && lhs.kind == rhs.kind &&
            lhs.formula == rhs.formula && lhs.summary == rhs.summary && lhs.options == rhs.options
    }

    static let kinds = [
        ("text", "文本", "text.alignleft"), ("number", "数字", "number"),
        ("money", "金额", "banknote"), ("date", "日期", "calendar"),
        ("month", "月份", "calendar.badge.clock"), ("select", "单选", "circle.inset.filled"),
        ("multiSelect", "多选", "checklist"), ("checkbox", "勾选", "checkmark.square"),
        ("attachment", "附件", "paperclip"), ("formula", "公式", "function")
    ]
    static let summaries = [
        ("", "不汇总"), ("count", "总行数"), ("filled", "非空数"),
        ("empty", "空白数"), ("unique", "唯一值数")
    ]
    static let aggregates = [("sum", "求和"), ("average", "平均值"), ("min", "最小值"), ("max", "最大值")]

    // UI identity stays separate from persisted keys, including malformed imported keys.
    let id = UUID()
    let key: String
    let original: [String: Any]
    var name: String
    var kind: String
    var formula: String
    var summary: String
    var options: String
    var existing: Bool { !original.isEmpty }
    var typeChanged: Bool { existing && original["kind"] as? String != kind }
    var numeric: Bool { ["number", "money", "formula"].contains(kind) }
    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    var expression: String { formula.trimmingCharacters(in: .whitespacesAndNewlines) }
    var symbol: String { Self.kinds.first { $0.0 == kind }?.2 ?? "questionmark.square" }
    var summaryChoices: [(String, String)] { Self.summaries + (numeric ? Self.aggregates : []) }
    var description: String {
        let label = Self.kinds.first { $0.0 == kind }?.1 ?? kind
        guard !summary.isEmpty, let mode = summaryChoices.first(where: { $0.0 == summary }) else { return label }
        return label + " · " + mode.1
    }

    init(name: String) {
        self.init(json: [:])
        self.name = name
    }

    init(json: [String: Any]) {
        original = json
        key = json.isEmpty ? "c_" + UUID().uuidString.replacingOccurrences(of: "-", with: "") : json["id"] as? String ?? ""
        name = json["name"] as? String ?? ""
        kind = json["kind"] as? String ?? "text"
        formula = json["formula"] as? String ?? ""
        summary = json["summary"] as? String ?? ""
        options = (json["options"] as? [String] ?? []).joined(separator: "\n")
    }

    func json(fields: [SchemaColumn]) -> [String: Any] {
        var value = original
        value["id"] = key
        value["name"] = trimmedName
        value["kind"] = kind
        value["summary"] = summary.isEmpty ? nil : summary
        value["formula"] = numeric && !expression.isEmpty ? updatedReferences(fields) : nil
        if ["select", "multiSelect"].contains(kind) {
            let initial = (original["options"] as? [String] ?? []).joined(separator: "\n")
            if initial != options {
                var seen = Set<String>()
                value["options"] = options.components(separatedBy: .newlines)
                    .map { $0.trimmingCharacters(in: .whitespaces) }
                    .filter { !$0.isEmpty && seen.insert($0).inserted }
            }
        }
        return value
    }

    // Resolve old references in one pass so swapping two labels cannot redirect a formula.
    private func updatedReferences(_ fields: [SchemaColumn]) -> String {
        guard formula == original["formula"] as? String else { return expression }
        let keys = Set(fields.map(\.key))
        var renames = [String: String]()
        for field in fields {
            if let previous = field.original["name"] as? String, previous != field.trimmedName,
               !previous.isEmpty, !keys.contains(previous) {
                renames[previous] = "[\(field.key)]"
            }
        }
        guard !renames.isEmpty,
              let references = try? NSRegularExpression(pattern: #"\[([^\]]+)\]|[\p{L}_][\p{L}\p{N}_]*"#)
        else { return expression }
        let text = expression as NSString
        let output = NSMutableString(string: expression)
        for match in references.matches(in: expression, range: NSRange(location: 0, length: text.length)).reversed() {
            let bracketed = match.range(at: 1).location != NSNotFound
            if !bracketed && text.substring(from: NSMaxRange(match.range)).drop(while: { $0.isWhitespace }).first == "(" {
                continue
            }
            let name = text.substring(with: bracketed ? match.range(at: 1) : match.range)
            if let replacement = renames[name.trimmingCharacters(in: .whitespaces)] {
                output.replaceCharacters(in: match.range, with: replacement)
            }
        }
        return output as String
    }
}

private struct SchemaColumnLabel: View {
    let field: SchemaColumn
    @ScaledMetric(relativeTo: .body) private var symbolWidth: CGFloat = 26

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: field.symbol)
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(Color.pine)
                .frame(width: symbolWidth)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(field.trimmedName.isEmpty ? "未命名列" : field.trimmedName)
                    .font(.body.weight(.medium))
                    .foregroundStyle(Color.ink)
                Text(field.description).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}

private struct SchemaColumnEditor: View {
    @Binding var field: SchemaColumn
    let fields: [SchemaColumn]

    var body: some View {
        Form {
            Section("列名称") {
                TextField("输入列名", text: $field.name)
                    .font(.title3.weight(.medium))
                    .foregroundStyle(Color.ink)
                    .padding(.vertical, 5)
                    .accessibilityLabel("列名")
            }
            .listRowBackground(Color.surface)
            Section {
                Picker(selection: $field.kind) {
                    ForEach(SchemaColumn.kinds, id: \.0) { kind in
                        Label(kind.1, systemImage: kind.2).tag(kind.0)
                    }
                } label: {
                    Label("列类型", systemImage: "rectangle.split.3x1")
                }
                .onChange(of: field.kind) {
                    if !field.summaryChoices.contains(where: { $0.0 == field.summary }) {
                        field.summary = ""
                    }
                }
                Picker(selection: $field.summary) {
                    ForEach(field.summaryChoices, id: \.0) { item in
                        Text(item.1).tag(item.0)
                    }
                } label: {
                    Label("列底统计", systemImage: "sum")
                }
            }
            .listRowBackground(Color.surface)
            if field.numeric {
                Section {
                    TextField("例如 [数量] * [单价]", text: $field.formula, axis: .vertical)
                        .lineLimit(2...6)
                        .font(.system(.body, design: .monospaced))
                        .foregroundStyle(Color.ink)
                        .accessibilityLabel("行公式")
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                    let preview = fields.reduce(field.formula) { text, column in
                        text.replacingOccurrences(of: "[\(column.key)]", with: "[\(column.trimmedName)]")
                    }
                    if preview != field.formula {
                        Text(verbatim: preview).font(.subheadline.monospaced()).foregroundStyle(.secondary)
                    }
                    let candidates = fields.filter { $0.id != field.id && $0.numeric && !$0.trimmedName.isEmpty }
                    if !candidates.isEmpty {
                        Menu {
                            ForEach(candidates) { candidate in
                                Button(candidate.trimmedName) {
                                    let name = candidate.trimmedName
                                    let useID = name.contains("]") || fields.contains { $0.key == name }
                                    field.formula += "[\(useID ? candidate.key : name)]"
                                }
                            }
                        } label: {
                            Label("插入列引用", systemImage: "plus.circle")
                        }
                    }
                } header: {
                    Text(field.kind == "formula" ? "行公式" : "行公式（可选）")
                } footer: {
                    Text("可用四则运算、IF、ROUND、COALESCE 和 SUM。填入公式后将按行计算结果。")
                }
                .listRowBackground(Color.surface)
            }
            if field.kind == "select" || field.kind == "multiSelect" {
                Section {
                    TextField("每行填写一个选项", text: $field.options, axis: .vertical)
                        .lineLimit(3...8)
                        .foregroundStyle(Color.ink)
                        .accessibilityLabel("常用选项，每行一个")
                } header: {
                    Text("常用选项")
                } footer: {
                    Text("录入时可直接选择，也能填写其他内容。")
                }
                .listRowBackground(Color.surface)
            }
        }
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(field.trimmedName.isEmpty ? "列设置" : field.trimmedName)
        .navigationBarTitleDisplayMode(.inline)
    }
}
