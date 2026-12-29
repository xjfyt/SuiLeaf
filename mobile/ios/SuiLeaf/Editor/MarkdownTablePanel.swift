import SwiftUI
import UIKit

/// 弹层可能跨过一次切换或锁定。仅允许把结果交给打开弹层时的同一个正文、同一处选区。
@MainActor
final class MarkdownTableSession: Identifiable {
    weak var input: UITextView?
    private let selection: NSRange
    private let original: String
    let table: MarkdownTable
    let creating: Bool

    init?(_ input: UITextView) {
        guard let selection = input.singleSelection,
              let owner = input.delegate as? MarkdownInput.Coordinator,
              owner.canApply(in: input, range: selection),
              MarkdownEdit.plan(.insert(""), in: input.text, range: selection) != nil else { return nil }
        self.input = input
        self.selection = selection
        let source = input.text ?? ""
        original = source
        if let found = MarkdownTable.locate(in: source, selection: selection) {
            table = found
            creating = false
        } else {
            // 不以空表覆盖高亮文字。只有单独成行的斜杠命令会被替换。
            let insertion = MarkdownEdit.slash(in: source, caret: selection)
                ?? NSRange(location: NSMaxRange(selection), length: 0)
            let newline = source.contains("\r\n") ? "\r\n" : "\n"
            table = .blank(rows: 3, columns: 3, at: insertion, newline: newline)
            creating = true
        }
    }

    var isCurrent: Bool {
        guard let input, let owner = input.delegate as? MarkdownInput.Coordinator else { return false }
        return owner.canApply(in: input, range: selection) && original.utf16.elementsEqual(input.text.utf16)
    }

    func prepareReference() -> Bool {
        guard creating, isCurrent, let input else { return false }
        input.selectedRange = table.range
        return true
    }

    func apply(_ updated: MarkdownTable?) -> Bool {
        guard isCurrent, let input, let owner = input.delegate as? MarkdownInput.Coordinator,
              updated != nil || !creating else { return false }
        var value = updated?.markdown ?? ""
        if !creating, updated != nil, value == table.markdown { return true }
        let range = table.range
        if creating, let part = Range(range, in: original) {
            let before = original[..<part.lowerBound]
            let after = original[part.upperBound...]
            if let last = before.last, !last.isNewline { value = table.newline + value }
            if let first = after.first, !first.isNewline { value += table.newline }
        }
        input.selectedRange = range
        if updated == nil { input.deleteBackward() } else { input.insertText(value) }
        owner.textViewDidChange(input)
        input.scrollRangeToVisible(input.selectedRange)
        return true
    }
}

struct MarkdownTablePanel: View {
    let session: MarkdownTableSession
    let link: (Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var table: MarkdownTable
    @State private var deleteTable = false
    @State private var stale = false

    init(session: MarkdownTableSession, link: @escaping (Bool) -> Void) {
        self.session = session
        self.link = link
        _table = State(initialValue: session.table)
    }

    var body: some View {
        NavigationStack {
            Form {
                if session.creating {
                    dimensions
                    Section {
                        Button { link(true); dismiss() } label: {
                            Label("新建数据表", systemImage: "plus.square.on.square")
                        }
                        Button { link(false); dismiss() } label: {
                            Label("引用已有数据表", systemImage: "square.grid.2x2")
                        }
                    } footer: {
                        Text("数据表独立保存，支持类型、筛选与统计。")
                    }
                } else {
                    Section {
                        grid.disabled(!table.validCell)
                        TextField(table.row == nil ? "列名" : "单元格内容", text: $table.selectedCell)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                    } footer: {
                        if table.validCell {
                            Text("轻点单元格编辑内容或调整行列。")
                        } else {
                            Text("请使用单行内容，补全链接或代码，竖线可写成 \\|。").foregroundStyle(.orange)
                        }
                    }
                    columnControls
                    structure.disabled(!table.validCell)
                    Section {
                        Button("删除整张表格", role: .destructive) { deleteTable = true }
                            .confirmationDialog("从正文中删除这张表格及全部行列？", isPresented: $deleteTable,
                                                titleVisibility: .visible) {
                                Button("删除整张表格", role: .destructive) { save(nil) }
                            }
                    }
                }
            }
            .navigationTitle(session.creating ? "插入表格" : "编辑表格")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭", systemImage: "xmark") }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(session.creating ? "插入" : "完成") { save(table) }
                        .disabled(!table.validCell)
                }
            }
            .alert("正文或选区已变化，请重新选择表格。", isPresented: $stale) {
                Button("关闭") { dismiss() }
            }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .tint(.pine)
    }

    private func save(_ edited: MarkdownTable?) {
        if session.apply(edited) { dismiss() } else { stale = true }
    }

    private var dimensions: some View {
        Section("普通表格") {
            grid
            Stepper("列数　\(table.header.count)", value: Binding(
                get: { table.header.count }, set: { resize(rows: table.rows.count, columns: $0) }
            ), in: 1...12)
            Stepper("数据行　\(table.rows.count)", value: Binding(
                get: { table.rows.count }, set: { resize(rows: $0, columns: table.header.count) }
            ), in: 1...20)
        }
    }

    private func resize(rows: Int, columns: Int) {
        table = .blank(rows: rows, columns: columns, at: table.range, newline: table.newline)
    }

    private var grid: some View {
        ScrollViewReader { proxy in
            ScrollView([.horizontal, .vertical]) {
                LazyVStack(alignment: .leading, spacing: 1) {
                    gridLine(nil)
                    ForEach(table.rows.indices, id: \.self) { row in
                        gridLine(row)
                    }
                }
                .background(Color.secondary.opacity(0.16))
            }
            .frame(height: CGFloat(min(table.rows.count + 1, 4)) * 45)
            .onAppear { proxy.scrollTo(cellID(table.row, table.column), anchor: .center) }
            .onChange(of: table.column) { _, index in proxy.scrollTo(cellID(table.row, index), anchor: .center) }
            .onChange(of: table.row) { _, row in proxy.scrollTo(cellID(row, table.column), anchor: .center) }
        }
        .clipShape(RoundedRectangle(cornerRadius: 10))
    }

    private func cellID(_ row: Int?, _ column: Int) -> String { "\(row ?? -1)-\(column)" }

    private func gridLine(_ row: Int?) -> some View {
        let values = row.map { table.rows[$0] } ?? table.header
        return HStack(spacing: 1) {
            ForEach(values.indices, id: \.self) { index in
                let selected = !session.creating && index == table.column && row == table.row
                let width = table.widths.indices.contains(index) ? CGFloat(table.widths[index]) : 96
                let alignment = table.alignment[index]
                Button {
                    table.row = row
                    table.column = index
                } label: {
                    Text(verbatim: values[index]).lineLimit(1)
                        .font(.subheadline.weight(row == nil ? .semibold : .regular))
                        .foregroundStyle(selected ? Color.pine : Color.ink)
                        .padding(.horizontal, 8)
                        .frame(width: width, height: 44,
                               alignment: alignment == .left ? .leading : alignment == .right ? .trailing : .center)
                        .background(selected ? Color.pine.opacity(0.15) : row == nil ? Color.paper : Color.surface)
                        .contentShape(Rectangle())
                }
                .id(cellID(row, index))
                .buttonStyle(.plain)
                .disabled(session.creating)
                .accessibilityLabel("\(row.map { "第 \($0 + 1) 行" } ?? "表头") 第 \(index + 1) 列 \(values[index])")
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
    }

    private var columnControls: some View {
        Section("第 \(table.column + 1) 列") {
            Picker("对齐", selection: Binding(get: { table.alignment[table.column] },
                                             set: { table.alignment[table.column] = $0 })) {
                Text("居左").tag(PreviewBlock.Column.left)
                Text("居中").tag(PreviewBlock.Column.center)
                Text("居右").tag(PreviewBlock.Column.right)
            }.pickerStyle(.segmented)
            LabeledContent("列宽") {
                Text(table.widths.isEmpty ? "自动" : String(table.widths[table.column])).monospacedDigit()
            }
            Slider(value: Binding(
                get: { table.widths.isEmpty ? 136.0 : Double(table.widths[table.column]) },
                set: { width in
                    if table.widths.isEmpty { table.widths = Array(repeating: 136, count: table.header.count) }
                    table.widths[table.column] = Int(width)
                }
            ), in: 48...800, step: 8)
            .accessibilityLabel("列宽")
            .accessibilityValue(table.widths.isEmpty ? "自动" : String(table.widths[table.column]))
            if !table.widths.isEmpty {
                Button("全部恢复自动列宽") { table.widths = [] }
            }
        }
    }

    private var structure: some View {
        Section {
            Menu {
                if let row = table.row {
                    Button("上方插入一行") { insertRow(row) }
                }
                Button("下方插入一行") { insertRow((table.row ?? -1) + 1) }
                if let row = table.row {
                    Button("删除此行", role: .destructive) {
                        table.rows.remove(at: row)
                        table.row = table.rows.isEmpty ? nil : min(row, table.rows.count - 1)
                    }
                }
            } label: {
                Label(table.row.map { "第 \($0 + 1) 行" } ?? "表头", systemImage: "rectangle.split.3x1")
            }
            Menu {
                Button("左侧插入一列") { table.insertColumn(at: table.column) }
                Button("右侧插入一列") { table.insertColumn(at: table.column + 1) }
                if table.header.count > 1 {
                    Button("删除此列", role: .destructive) { table.deleteColumn() }
                }
            } label: {
                Label("第 \(table.column + 1) 列", systemImage: "rectangle.split.1x2")
            }
        }
    }

    private func insertRow(_ index: Int) {
        table.rows.insert(Array(repeating: "", count: table.header.count), at: index)
        table.row = index
    }
}
