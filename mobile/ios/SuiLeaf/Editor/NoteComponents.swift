import SwiftUI

/// 编辑区只索引表格入口。始终通过当前可见的表格清单解析名称和访问范围。
struct NoteComponents: View {
    let source: String
    let tables: [Object]
    let open: (String) -> Void
    @State private var references: [NoteTableReference] = []

    var body: some View {
        let entries = NoteTableReference.visible(references, tables: tables)
        VStack(spacing: 0) {
            if !entries.isEmpty {
                ScrollView(.horizontal) {
                    LeafGlassGroup(spacing: 8) {
                        HStack(spacing: 10) {
                            ForEach(entries) { entry in
                                Button {
                                    open(entry.id)
                                } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: "tablecells")
                                            .foregroundStyle(Color.pine)
                                        Text(verbatim: entry.label)
                                            .foregroundStyle(Color.ink)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                            .frame(maxWidth: 220, alignment: .leading)
                                            .fixedSize(horizontal: true, vertical: false)
                                    }
                                    .font(.subheadline.weight(.medium))
                                    .frame(minHeight: 32)
                                }
                                .leafGlassAction()
                                .accessibilityLabel(entry.label)
                                .accessibilityHint("打开笔记中的数据表")
                            }
                        }
                        .padding(.horizontal, 22)
                        .padding(.vertical, 6)
                    }
                }
                .scrollIndicators(.hidden)
                .fixedSize(horizontal: false, vertical: true)
                .tint(Color.pine)
                .background(Color.surface)
            }
        }
        .task(id: source) {
            // 连续输入和组词时合并刷新，解析放在主线程之外。
            if source.isEmpty {
                references = []
                return
            }
            do { try await Task.sleep(for: .milliseconds(200)) } catch { return }
            let updated = await NoteTableReference.scan(source)
            guard !Task.isCancelled else { return }
            if references != updated { references = updated }
        }
    }
}

struct NoteTableReference: Identifiable, Equatable, Sendable {
    let id: String
    let label: String

    static func visible(_ refs: [Self], tables: [Object]) -> [Self] {
        guard !refs.isEmpty else { return [] }
        var titles: [String: String] = [:]
        for table in tables where !table.flag("locked") && !table.flag("deleted") {
            guard table.string("kind").isEmpty || table.string("kind") == "table" else { continue }
            let id = table.string("id")
            titles[id] = id == "ledger" ? TableData.title(table)
                : table.string("title").trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return refs.compactMap { ref in
            guard let title = titles[ref.id] else { return nil }
            let name = title.isEmpty ? ref.label : title
            return Self(id: ref.id, label: name.isEmpty ? "数据表" : name)
        }
    }

    // 扫描转义、行内代码的反引号和表格引用。无须生成整篇 Markdown 块与附件。
    private static let token = try? NSRegularExpression(
        pattern: #"\\.|`+|!\[\[table:([a-zA-Z0-9_-]{1,128})(?:\|([^\]\r\n]+))?\]\]"#
    )

    static func opensInPreview(_ note: Object) -> Bool {
        guard !note.string("id").isEmpty, !note.flag("locked"), !note.flag("deleted") else { return false }
        return !references(in: note.string("body"), firstOnly: true).isEmpty
    }

    static func scan(_ source: String) async -> [Self] {
        references(in: source, firstOnly: false)
    }

    private static func references(in source: String, firstOnly: Bool) -> [Self] {
        guard source.contains("![[table:"), let token, !Task.isCancelled else { return [] }
        var found = [Self]()
        var seen = Set<String>()
        var fence: (marker: Character, length: Int)?
        source.enumerateLines { line, stop in
            if Task.isCancelled { stop = true; return }
            let text = line.drop(while: \.isWhitespace)
            guard let first = text.first else { return }
            if let active = fence {
                let closing = text.prefix { $0 == active.marker }
                if closing.count >= active.length && text.dropFirst(closing.count).allSatisfy(\.isWhitespace) {
                    fence = nil
                }
                return
            }
            if first == "`" || first == "~" {
                let count = text.prefix { $0 == first }.count
                if count >= 3 {
                    fence = (first, count)
                    return
                }
            }
            guard text.contains("![[table:") else { return }
            var inline = 0
            let range = NSRange(line.startIndex..<line.endIndex, in: line)
            for match in token.matches(in: line, range: range) {
                if Task.isCancelled { stop = true; return }
                if let target = Range(match.range(at: 1), in: line) {
                    guard inline == 0 else { continue }
                    let id = String(line[target])
                    guard seen.insert(id).inserted else { continue }
                    let label = Range(match.range(at: 2), in: line).map {
                        line[$0].trimmingCharacters(in: .whitespaces)
                    } ?? ""
                    found.append(Self(id: id, label: label))
                    if firstOnly { stop = true; return }
                } else if let run = Range(match.range, in: line), line[run].first == "`" {
                    if inline == 0 { inline = match.range.length }
                    else if inline == match.range.length { inline = 0 }
                }
            }
        }
        return found
    }
}
