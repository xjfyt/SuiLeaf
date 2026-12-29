import Foundation

/// A read-only projection. The editor always saves the original Markdown.
enum PreviewBlock: Equatable, Sendable {
    enum Column: Equatable, Sendable { case left, center, right }

    case heading(Int, String)
    case paragraph(String)
    case quote(String)
    case rule
    case code(language: String, source: String)
    case item(indent: Int, marker: String, text: String)
    case table(header: [String], alignment: [Column], rows: [[String]], widths: [Int] = [])
    case asset(id: String, description: String)
    case dataTable(id: String, label: String)

    static func parse(_ source: String) -> [Self] {
        let lines = source.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).map(String.init)
        var blocks: [Self] = []
        var index = 0
        while index < lines.count {
            guard !Task.isCancelled else { return [] }
            let raw = lines[index]
            let text = raw.trimmingCharacters(in: .whitespaces)
            index += 1
            guard let first = text.first else { continue }
            if first == "`" || first == "~" {
                let fence = text.prefix(while: { $0 == first })
                if fence.count >= 3 {
                    let start = index
                    while index < lines.count {
                        let line = lines[index].trimmingCharacters(in: .whitespaces)
                        if line.hasPrefix(fence), line.allSatisfy({ $0 == first }) { break }
                        index += 1
                    }
                    let language = text.dropFirst(fence.count).trimmingCharacters(in: .whitespaces)
                    let body = lines[start..<index].joined(separator: "\n")
                    blocks.append(.code(language: language, source: body))
                    if index < lines.count { index += 1 }
                    continue
                }
            }
            if first == "#" {
                let hashes = text.prefix(while: { $0 == "#" }).count
                let title = text.dropFirst(hashes)
                if hashes <= 6 && title.first?.isWhitespace == true {
                    blocks.append(.heading(hashes, title.trimmingCharacters(in: .whitespaces)))
                    continue
                }
            }
            if first == ">" {
                var quotes = [text.dropFirst().trimmingCharacters(in: .whitespaces)]
                while index < lines.count {
                    let next = lines[index].trimmingCharacters(in: .whitespaces)
                    guard next.hasPrefix(">") else { break }
                    quotes.append(next.dropFirst().trimmingCharacters(in: .whitespaces))
                    index += 1
                }
                blocks.append(.quote(quotes.joined(separator: "\n")))
                continue
            }
            if "-*_".contains(first), text.allSatisfy({ $0 == first || $0.isWhitespace }),
               text.filter({ $0 == first }).count >= 3 {
                blocks.append(.rule)
                continue
            }
            if index < lines.count, text.contains("|"), lines[index].contains("|"),
               lines[index].contains("-") {
                let title = MarkdownTable.Line(text, decoding: true)
                let header = title.cells
                let markers = cells(lines[index])
                let columns = markers.compactMap(column)
                if title.hasSeparator && !header.isEmpty && columns.count == markers.count && header.count == columns.count {
                    index += 1
                    var rows: [[String]] = []
                    while index < lines.count, lines[index].contains("|") {
                        guard !Task.isCancelled else { return [] }
                        let line = MarkdownTable.Line(lines[index], decoding: true)
                        guard line.hasSeparator else { break }
                        rows.append(line.cells)
                        index += 1
                    }
                    blocks.append(.table(header: header, alignment: columns, rows: rows,
                                         widths: MarkdownTable.widths(for: markers)))
                    continue
                }
            }
            if let item = listItem(text, indent: raw.prefix(while: \.isWhitespace).count) {
                blocks.append(item)
            } else {
                appendContent(raw, to: &blocks)
            }
        }
        return blocks
    }

    private static func listItem(_ text: String, indent: Int) -> Self? {
        guard let separator = text.firstIndex(where: \.isWhitespace) else { return nil }
        let prefix = text[..<separator]
        let unordered = ["-", "*", "+"].contains(String(prefix))
        let ordered = prefix.count > 1 && (prefix.last == "." || prefix.last == ")")
            && prefix.dropLast().allSatisfy(\.isNumber)
        guard unordered || ordered else { return nil }
        var body = text[separator...].trimmingCharacters(in: .whitespaces)
        var marker = unordered ? "•" : String(prefix)
        if body.hasPrefix("[ ] ") || body.hasPrefix("[x] ") || body.hasPrefix("[X] ") {
            marker = body.hasPrefix("[ ] ") ? "☐" : "☑"
            body = String(body.dropFirst(4))
        }
        return .item(indent: min(indent, 12), marker: marker, text: body)
    }

    static func column(_ value: String) -> Column? {
        let dashes = value.trimmingCharacters(in: CharacterSet(charactersIn: ":"))
        guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
        if value.last == ":" { return value.first == ":" ? .center : .right }
        return .left
    }

    /// Preserve escaped separators, inline code and the label separator in wiki references.
    private static func cells(_ line: String) -> [String] {
        MarkdownTable.Line(line, decoding: true).cells
    }

    private static let embeds = try? NSRegularExpression(
        pattern: #"(?<!\\)!\[([^\]]*)\]\(asset://([a-zA-Z0-9_-]{1,128})\)|(?<!\\)!\[\[table:([a-zA-Z0-9_-]{1,128})(?:\|([^\]]+))?\]\]"#
    )

    private static func appendContent(_ line: String, to blocks: inout [Self]) {
        var cursor = line.startIndex
        let whole = NSRange(line.startIndex..<line.endIndex, in: line)
        for match in embeds?.matches(in: line, range: whole) ?? [] {
            guard let range = Range(match.range, in: line) else { continue }
            let prefix = line[cursor..<range.lowerBound]
            guard prefix.filter({ $0 == "`" }).count.isMultiple(of: 2) else { continue }
            if !prefix.allSatisfy(\.isWhitespace) { blocks.append(.paragraph(String(prefix))) }
            func capture(_ n: Int) -> String {
                guard let piece = Range(match.range(at: n), in: line) else { return "" }
                return String(line[piece])
            }
            if match.range(at: 2).location != NSNotFound {
                blocks.append(.asset(id: capture(2), description: capture(1)))
            } else {
                blocks.append(.dataTable(id: capture(3), label: capture(4)))
            }
            cursor = range.upperBound
        }
        if !line[cursor...].allSatisfy(\.isWhitespace) {
            blocks.append(.paragraph(String(line[cursor...])))
        }
    }
}
