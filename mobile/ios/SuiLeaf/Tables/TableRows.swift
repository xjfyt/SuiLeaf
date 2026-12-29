import SwiftUI

struct TableSummary: View {
    let table: Object
    let result: Object
    let values: Object

    private var columns: [Object] {
        table.items("columns").filter { values.keys.contains($0.string("id")) }
    }

    private func op(_ field: String) -> String {
        let label = (result["summaryOps"] as? Object)?.string(field) ?? ""
        return [
            "sum": "合计", "average": "均值", "min": "最小", "max": "最大", "count": "计数",
            "empty": "空白", "filled": "有效", "unique": "去重"
        ][label] ?? "统计"
    }

    var body: some View {
        let fields = columns
        ForEach(fields.indices, id: \.self) { index in
            let column = fields[index]
            let key = column.string("id")
            let output = TableData.display(values[key])
            LabeledContent("\(column.string("name")) · \(op(key))", value: output.isEmpty ? "—" : output)
                .font(.subheadline.monospacedDigit())
        }
    }
}

struct TableRowCard: View {
    let row: Object
    let ledger: Bool
    let columns: [Object]

    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .body) private var iconSide: CGFloat = 34

    private var stacked: Bool { typeSize.isAccessibilitySize }

    var body: some View {
        Group {
            if ledger { ledgerRecord }
            else { customRecord }
        }
        .padding(.vertical, 5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private var ledgerRecord: some View {
        let income = row.string("direction") == "income"
        let amount = TableData.display(row["amount"])
        let tint = income ? Color.pine : Color.secondary
        let layout = stacked
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 7))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        return layout {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: income ? "arrow.down.left" : "arrow.up.right")
                    .font(.footnote.bold()).foregroundStyle(tint)
                    .frame(width: iconSide, height: iconSide)
                    .background(tint.opacity(0.1), in: Circle())
                    .accessibilityLabel(income ? "收入" : "支出")
                VStack(alignment: .leading, spacing: 4) {
                    Text(row.string("category").isEmpty ? "未分类" : row.string("category"))
                        .font(.body.weight(.medium)).foregroundStyle(Color.ink)
                    Text([row.string("date"), row.string("memo")].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.caption).foregroundStyle(.secondary).lineLimit(stacked ? nil : 2)
                }
            }
            if !stacked { Spacer(minLength: 0) }
            VStack(alignment: stacked ? .leading : .trailing, spacing: 4) {
                Text(amount.isEmpty ? "—" : "\(income ? "+" : "−")\(amount)")
                    .font(.system(.headline, design: .rounded)).monospacedDigit()
                    .foregroundStyle(income ? Color.pine : Color.ink)
                Text(row.string("currency")).font(.caption).foregroundStyle(.secondary)
            }
            .layoutPriority(1)
        }
    }

    private var customRecord: some View {
        let fields = columns.filter { !TableData.display(row[$0.string("id")]).isEmpty }.prefix(4)
        return VStack(alignment: .leading, spacing: 7) {
            if fields.isEmpty { Text("空白记录").foregroundStyle(.secondary) }
            ForEach(fields.indices, id: \.self) { index in
                let item = fields[index]
                LabeledContent {
                    Text(TableData.display(row[item.string("id")]))
                        .foregroundStyle(Color.ink).lineLimit(stacked ? nil : 2).monospacedDigit()
                } label: {
                    Text(item.string("name")).font(.subheadline).foregroundStyle(.secondary)
                }
            }
        }
    }
}

/// A single two-axis viewport keeps header and body on the same horizontal offset.
struct TableGrid: View {
    let table: Object
    let result: Object
    let edit: (Object) -> Void
    @ScaledMetric(relativeTo: .body) private var numericWidth: CGFloat = 135
    @ScaledMetric(relativeTo: .body) private var textWidth: CGFloat = 156
    @ScaledMetric(relativeTo: .body) private var rowHeight: CGFloat = 54
    @Environment(\.dynamicTypeSize) private var typeSize

    private var columns: [Object] {
        let all = table.items("columns")
        guard let order = result["columns"] as? [String] else { return all }
        return order.compactMap { id in all.first { $0.string("id") == id } }
    }

    var body: some View {
        let fields = columns
        let rows = result.items("rows")
        ScrollView([.horizontal, .vertical]) {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                Section {
                    ForEach(rows.indices, id: \.self) { i in
                        Button { edit(rows[i]) } label: {
                            strip(fields, row: rows[i])
                                .background(i.isMultiple(of: 2) ? Color.pine.opacity(0.04) : Color.clear)
                        }.buttonStyle(.plain)
                    }
                } header: {
                    strip(fields, row: nil)
                        .font(.subheadline.weight(.semibold)).foregroundStyle(Color.pine)
                        .background(Color.surface)
                }
            }
        }
        .background(Color.surface)
        .coordinateSpace(name: "SuiLeafTableViewport")
    }

    private func strip(_ fields: [Object], row: Object?) -> some View {
        // At accessibility sizes a pinned first column would obscure the full viewport.
        let pinFirst = !typeSize.isAccessibilitySize
        return HStack(spacing: 0) {
            ForEach(fields.indices, id: \.self) { index in
                let column = fields[index]
                let id = column.string("id")
                let numeric = ["money", "number", "formula"].contains(column.string("kind"))
                Text(row.map { cell($0, id: id) } ?? column.string("name"))
                    .monospacedDigit().lineLimit(2)
                    .padding(.horizontal, 9)
                    .frame(width: numeric ? numericWidth : textWidth, height: rowHeight, alignment: numeric ? .trailing : .leading)
                    .overlay(Rectangle().stroke(Color.secondary.opacity(0.14), lineWidth: 0.5))
                    .background(row == nil || index == 0 ? Color.paper : Color.clear)
                    .visualEffect { content, geometry in
                        let left = geometry.frame(in: .named("SuiLeafTableViewport")).minX
                        return content.offset(x: pinFirst && index == 0 ? max(0, -left) : 0)
                    }
                    .zIndex(index == 0 ? 1 : 0)
            }
        }.contentShape(Rectangle())
    }

    private func cell(_ row: Object, id: String) -> String {
        let text = TableData.display(row[id])
        if table.string("id") == "ledger" {
            if id == "direction" { return text == "income" ? "收入" : "支出" }
            if id == "noteId" { return text.isEmpty ? "" : "已关联" }
        }
        return text
    }
}
