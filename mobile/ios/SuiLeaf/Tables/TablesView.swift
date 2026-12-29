import SwiftUI

/// The library gives every document the same list and navigation stack.
struct TableNoteRow: View {
    let note: TableNote

    var body: some View {
        NavigationLink {
            TableDetailView(tableID: note.id)
        } label: {
            HStack(spacing: 12) {
                Image(systemName: note.id == "ledger" ? "book.closed" : "tablecells")
                    .font(.body.weight(.medium))
                    .foregroundStyle(Color.pine).frame(width: 34, height: 34)
                    .background(Color.pine.opacity(0.09), in: RoundedRectangle(cornerRadius: 11))
                    .accessibilityHidden(true)
                Text(verbatim: note.title)
                    .font(.body.weight(.semibold)).foregroundStyle(Color.ink).lineLimit(2)
            }
            .padding(.vertical, 6)
        }
        .privacySensitive()
    }
}

struct TableNote: Identifiable {
    let id: String
    let title: String

    init(_ table: Object) {
        id = table.string("id")
        title = TableData.title(table)
    }
}

struct TableAlerts: View {
    let result: Object
    var body: some View {
        let conflicts = result["excludedConflicts"] as? Int ?? 0
        let errors = result.items("errors").count
        if result.flag("excludedLocked") || conflicts > 0 || errors > 0 {
            VStack(alignment: .leading, spacing: 6) {
                if result.flag("excludedLocked") { Label("已排除独立锁定的记录", systemImage: "lock") }
                if conflicts > 0 {
                    Label("已排除 \(conflicts) 笔冲突，需先核对", systemImage: "arrow.triangle.branch")
                }
                if errors > 0 {
                    Label("\(errors) 个单元格异常，统计可能不完整", systemImage: "exclamationmark.triangle")
                }
            }
            .font(.footnote).foregroundStyle(.secondary)
        }
    }
}

struct LedgerTotals: View {
    let values: Object
    var featured = false

    var body: some View {
        if values.isEmpty {
            Text("暂无可统计的收支")
                .foregroundStyle(.secondary).font(.subheadline)
                .padding(.vertical, featured ? 6 : 0)
        } else {
            ForEach(values.keys.sorted(), id: \.self) { code in
                let item = values[code] as? Object ?? [:]
                VStack(alignment: .leading, spacing: featured ? 12 : 8) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("结余 · \(code)").font(.caption.weight(.medium)).foregroundStyle(.secondary)
                        Text(item.string("balance"))
                            .font(.system(featured ? .largeTitle : .title2, design: .rounded).weight(.semibold))
                            .foregroundStyle(Color.ink)
                            .contentTransition(.numericText())
                    }
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 18) {
                            subtotal(item, income: true)
                            subtotal(item, income: false)
                        }.fixedSize()
                        VStack(alignment: .leading, spacing: 6) {
                            subtotal(item, income: true)
                            subtotal(item, income: false)
                        }
                    }
                }
                .monospacedDigit().accessibilityElement(children: .combine)
            }
        }
    }

    private func subtotal(_ item: Object, income: Bool) -> some View {
        HStack(spacing: 5) {
            Image(systemName: income ? "arrow.down.left.circle.fill" : "arrow.up.right.circle.fill")
                .foregroundStyle(income ? Color.pine : Color.secondary)
                .accessibilityHidden(true)
            Text(income ? "收入" : "支出").foregroundStyle(.secondary)
            Text(item.string(income ? "income" : "expense")).fontWeight(.medium).foregroundStyle(Color.ink)
        }.font(.subheadline)
    }
}
