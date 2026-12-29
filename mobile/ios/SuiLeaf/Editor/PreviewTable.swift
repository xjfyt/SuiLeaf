import SwiftUI

/// 普通 Markdown 表的临时视图。所有操作只生成行序号，不重排正文。
struct TableProjection {
    let indices: [Int]
    let subtotal: Decimal?

    enum Order: String, CaseIterable {
        case original = "原序"
        case ascending = "升序"
        case descending = "降序"
    }

    init(rows: [[String]], column: Int?, query: String, order: Order) {
        func value(_ row: Int) -> String {
            guard let column, rows[row].indices.contains(column) else { return "" }
            return rows[row][column]
        }
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        var visible = rows.indices.filter { row in
            if needle.isEmpty { return true }
            if column != nil { return value(row).localizedCaseInsensitiveContains(needle) }
            return rows[row].contains { $0.localizedCaseInsensitiveContains(needle) }
        }
        var amounts: [Int: Decimal] = [:]
        var aggregate = Decimal.zero
        var numeric = column != nil
        var exact = true
        if column != nil {
            for i in visible {
                let text = value(i).trimmingCharacters(in: .whitespacesAndNewlines)
                if text.isEmpty { continue }
                guard text.utf8.count <= 38,
                      text.range(of: #"^[+-]?[0-9]+(?:\.[0-9]+)?$"#, options: .regularExpression) != nil,
                      var parsed = Decimal(string: text, locale: Locale(identifier: "en_US_POSIX"))
                else { numeric = false; break }
                amounts[i] = parsed
                var next = Decimal.zero
                if NSDecimalAdd(&next, &aggregate, &parsed, .plain) != .noError { exact = false }
                aggregate = next
            }
        }
        if column != nil, order != .original {
            visible.sort { a, b in
                let x = value(a)
                let y = value(b)
                if x.isEmpty || y.isEmpty { return !x.isEmpty && y.isEmpty }
                if numeric, let left = amounts[a], let right = amounts[b] {
                    return order == .ascending ? left < right : left > right
                }
                return x.localizedStandardCompare(y) == (order == .ascending ? .orderedAscending : .orderedDescending)
            }
        }
        indices = visible
        subtotal = numeric && exact && !amounts.isEmpty ? aggregate : nil
    }
}

struct PreviewTable: View {
    let header: [String]
    let alignment: [PreviewBlock.Column]
    let rows: [[String]]
    let widths: [Int]
    @ScaledMetric(relativeTo: .subheadline) private var cellWidth: CGFloat = 134
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceTransparency) private var opaque
    @State private var column: Int?
    @State private var query = ""
    @State private var order = TableProjection.Order.original
    @State private var expanded = false

    var body: some View {
        let result = TableProjection(rows: rows, column: column, query: query, order: order)
        VStack(alignment: .leading, spacing: 12) {
            controls(result)
            if expanded {
                filters
            }
            grid(result)
            if expanded, let subtotal = result.subtotal {
                LabeledContent("筛选小计") {
                    Text(verbatim: NSDecimalNumber(decimal: subtotal).stringValue)
                        .foregroundStyle(Color.pine)
                        .font(.headline)
                        .monospacedDigit()
                        .fixedSize(horizontal: false, vertical: true)
                }
                .font(.subheadline.weight(.medium))
                .padding(.horizontal, 4)
            }
        }
        .lineSpacing(3)
        .tint(Color.pine)
        .padding(.vertical, 4)
    }

    private func controls(_ result: TableProjection) -> some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            Button {
                expanded.toggle()
                if !expanded {
                    column = nil
                    query = ""
                    order = .original
                }
            } label: {
                Label(expanded ? "清除筛选" : "筛选与小计",
                      systemImage: expanded ? "xmark" : "line.3.horizontal.decrease")
                    .foregroundStyle(Color.pine)
                    .font(.subheadline.weight(.medium))
                    .frame(minHeight: 30)
            }
            .leafGlassAction()
            if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
            Text("\(result.indices.count) / \(rows.count) 行")
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .accessibilityLabel("共 \(rows.count) 行，当前显示 \(result.indices.count) 行")
        }
    }

    private var filters: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 8))
        return VStack(alignment: .leading, spacing: 10) {
            layout {
                Picker("筛选列", selection: $column) {
                    Text("全部列").tag(nil as Int?)
                    ForEach(header.indices, id: \.self) { index in
                        Text(verbatim: header[index].isEmpty ? "第 \(index + 1) 列" : header[index])
                            .tag(Optional(index))
                    }
                }
                .pickerStyle(.menu)
                .lineLimit(1)
                .frame(minHeight: 44)
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)
                    TextField("包含文字", text: $query)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .submitLabel(.done)
                        .textFieldStyle(.plain)
                    if !query.isEmpty {
                        Button { query = "" } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(.secondary)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("清除关键词")
                    }
                }
                .padding(.horizontal, 12)
                .frame(minWidth: 134, minHeight: 44)
                .background(Color.paper, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .layoutPriority(1)
            }
            if column != nil {
                let options = Picker("排序", selection: $order) {
                    ForEach(TableProjection.Order.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                if typeSize.isAccessibilitySize {
                    options.pickerStyle(.menu)
                } else {
                    options.pickerStyle(.segmented)
                }
            }
        }
        .font(.subheadline)
    }

    private func grid(_ result: TableProjection) -> some View {
        let outline = RoundedRectangle(cornerRadius: 14, style: .continuous)
        return VStack(alignment: .leading, spacing: 0) {
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 0) {
                    row(header, heading: true)
                        .fontWeight(.semibold)
                        .background(Color.paper)
                    ForEach(result.indices, id: \.self) { index in
                        Divider()
                        row(rows[index], heading: false)
                    }
                }
                .font(.subheadline)
                .monospacedDigit()
            }
            if result.indices.isEmpty {
                Text(query.isEmpty ? "暂无记录" : "没有符合条件的记录")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .padding()
                    .frame(maxWidth: .infinity)
            }
        }
        .background(Color.surface)
        .clipShape(outline)
        .overlay { outline.strokeBorder(Color(uiColor: opaque ? .opaqueSeparator : .separator), lineWidth: 0.5) }
    }

    private func row(_ values: [String], heading: Bool) -> some View {
        let minimumWidth = cellWidth
        let columnCount = CGFloat(max(header.count, 1))
        return HStack(alignment: .top, spacing: 0) {
            ForEach(header.indices, id: \.self) { index in
                let align = alignment[index]
                let text = values.indices.contains(index) ? values[index] : ""
                Text(PreviewInline.format(text))
                    .foregroundStyle(heading && column == index ? Color.pine : Color.ink)
                    .multilineTextAlignment(align == .left ? .leading : align == .right ? .trailing : .center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .containerRelativeFrame(.horizontal, alignment: align == .left ? .leading : align == .right ? .trailing : .center) { available, _ in
                        widths.indices.contains(index) ? CGFloat(widths[index]) : max(minimumWidth, available / columnCount)
                    }
                    .accessibilityAddTraits(heading ? .isHeader : [])
            }
        }
    }
}
