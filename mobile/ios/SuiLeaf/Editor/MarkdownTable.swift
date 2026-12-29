import Foundation

/// 编辑时保留每个单元格的 Markdown 源码。只替换表格的 UTF-16 范围，不重写整篇笔记。
struct MarkdownTable {
    typealias Column = PreviewBlock.Column

    var header: [String]
    var rows: [[String]]
    var alignment: [Column]
    var widths: [Int] = []
    var column = 0
    var row: Int?
    let range: NSRange
    let newline: String

    static func blank(rows: Int, columns: Int, at range: NSRange, newline: String) -> Self {
        Self(header: (1...columns).map { "列\($0)" },
             rows: Array(repeating: Array(repeating: "", count: columns), count: rows),
             alignment: Array(repeating: .left, count: columns), range: range, newline: newline)
    }

    var selectedCell: String {
        get { row.map { rows[$0][column] } ?? header[column] }
        set {
            if let row { rows[row][column] = newValue }
            else { header[column] = newValue }
        }
    }

    var validCell: Bool {
        let cell = selectedCell
        return !cell.contains(where: \.isNewline)
            && Line("| \(cell) |").cells == [cell.trimmingCharacters(in: .whitespaces)]
    }

    var markdown: String {
        func line(_ values: [String]) -> String { "| " + values.joined(separator: " | ") + " |" }
        let markers = alignment.indices.map { index in
            let count = widths.indices.contains(index) ? widths[index] / 8 : 3
            let bar = String(repeating: "-", count: count)
            switch alignment[index] {
            case .left: return bar
            case .center: return ":" + bar + ":"
            case .right: return bar + ":"
            }
        }
        return ([line(header), line(markers)] + rows.map(line)).joined(separator: newline)
    }

    static func widths(for markers: [String]) -> [Int] {
        let units = markers.map { $0.filter { $0 == "-" }.count }
        return units.allSatisfy { (6...100).contains($0) } ? units.map { $0 * 8 } : []
    }

    /// 同一组分隔符用于预览、改列和将插入点定位到单元格。
    struct Line {
        var cells: [String] = []
        var starts: [Int] = []
        var hasSeparator = false

        init(_ source: String, decoding: Bool = false) {
            let text = source.trimmingCharacters(in: .whitespaces)
            var offset = source.prefix(while: \.isWhitespace).utf16.count
            let origin = offset
            var start = offset
            var value = ""
            var code = 0
            var wiki = false
            var escaped = false
            var remaining = text[...]
            func push() {
                cells.append(value.trimmingCharacters(in: .whitespaces))
                starts.append(start)
                value = ""
            }
            while let ch = remaining.popFirst() {
                defer { offset += ch.utf16.count }
                if escaped {
                    if !decoding || ch != "|" { value.append("\\") }
                    value.append(ch)
                    escaped = false
                } else if ch == "\\" {
                    escaped = true
                } else if ch == "`" {
                    let run = remaining.prefix { $0 == ch }
                    if code == 0 { code = 1 + run.count }
                    else if code == 1 + run.count { code = 0 }
                    value.append(ch)
                    value.append(contentsOf: run)
                    offset += run.count
                    remaining = remaining.dropFirst(run.count)
                } else if ch == "|" && code == 0 && !wiki {
                    hasSeparator = true
                    if offset > origin { push() }
                    start = offset + 1
                } else {
                    if code == 0 && ch == "[" && remaining.first == "[" { wiki = true }
                    if code == 0 && ch == "]" && remaining.first == "]" { wiki = false }
                    value.append(ch)
                }
            }
            if escaped { value.append("\\") }
            if !value.isEmpty { push() }
        }
    }

    static func locate(in text: String, selection: NSRange) -> Self? {
        guard selection.location >= 0, selection.length >= 0, selection.location <= text.utf16.count,
              selection.length <= text.utf16.count - selection.location,
              let selected = Range(selection, in: text) else { return nil }
        let lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        var fence: Substring?
        for i in lines.indices where i + 1 < lines.count {
            if lines[i].startIndex > selected.lowerBound { break }
            let content = lines[i].drop(while: \.isWhitespace)
            if let marker = fence {
                if content.hasPrefix(marker), content.dropFirst(marker.count).allSatisfy(\.isWhitespace) {
                    fence = nil
                }
                continue
            }
            if let first = content.first, first == "`" || first == "~" {
                let marker = content.prefix(while: { $0 == first })
                if marker.count >= 3 { fence = marker; continue }
            }
            guard lines[i].contains("|"), lines[i + 1].contains("|"), lines[i + 1].contains("-"),
                  !lines[i].hasPrefix("    "), !content.hasPrefix(">") else { continue }
            let markers = Line(String(lines[i + 1])).cells
            let alignment = markers.compactMap(PreviewBlock.column)
            guard !alignment.isEmpty, markers.count == alignment.count else { continue }
            let title = Line(String(lines[i]))
            let header = title.cells
            guard title.hasSeparator, header.count == alignment.count else { continue }
            var end = i + 1
            var rows = [[String]]()
            while end + 1 < lines.count, lines[end + 1].contains("|") {
                let line = Line(String(lines[end + 1]))
                guard line.hasSeparator, line.cells.count == header.count else { break }
                rows.append(line.cells)
                end += 1
            }
            guard selected.upperBound <= lines[end].endIndex else { continue }
            let active = (i...end).last { lines[$0].startIndex <= selected.lowerBound } ?? i
            let offset = text[lines[active].startIndex..<selected.lowerBound].utf16.count
            let column = Line(String(lines[active])).starts.lastIndex { $0 <= offset } ?? 0
            return Self(header: header, rows: rows, alignment: alignment, widths: widths(for: markers),
                        column: column, row: active > i + 1 ? active - i - 2 : nil,
                        range: NSRange(lines[i].startIndex..<lines[end].endIndex, in: text),
                        newline: String(text[lines[i].endIndex]))
        }
        return nil
    }

    mutating func insertColumn(at index: Int) {
        header.insert("新列", at: index)
        alignment.insert(.left, at: index)
        if !widths.isEmpty { widths.insert(136, at: index) }
        for i in rows.indices { rows[i].insert("", at: index) }
        column = index
    }

    mutating func deleteColumn() {
        guard header.count > 1 else { return }
        header.remove(at: column)
        alignment.remove(at: column)
        if !widths.isEmpty { widths.remove(at: column) }
        for i in rows.indices { rows[i].remove(at: column) }
        column = min(column, header.count - 1)
    }
}
