import SwiftUI

/// A locked page must not contribute titles, folder names, snippets or dates to any view.
struct LibraryNote: Identifiable {
    let object: Object

    init(_ source: Object) {
        if source.flag("locked") || source.flag("deleted") {
            let allowed = ["id", "rev", "kind", "locked", "deleted", "conflict"]
            object = source.filter { allowed.contains($0.key) }
        } else {
            object = source
        }
    }

    var id: String { object.string("id") }
    var date: String { object.string("date") }
    var path: String { object.string("path") }
    var tags: [String] { object["tags"] as? [String] ?? [] }
    var locked: Bool { object.flag("locked") }
    var favorite: Bool { object.flag("favorite") }

    var title: String {
        if locked { return "独立加锁的笔记" }
        let text = object.string("title").trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? (date.isEmpty ? "未命名笔记" : date) : text
    }

    var preview: String {
        let text = PreviewBlock.parse(String(object.string("body").prefix(384))).compactMap { block -> String? in
            switch block {
            case let .heading(_, text), let .paragraph(text), let .quote(text), let .item(_, _, text),
                 let .code(_, text), let .asset(_, text), let .dataTable(_, text): return text
            case let .table(header, _, _): return header.joined(separator: " · ")
            case .rule: return nil
            }
        }.joined(separator: "\n")
        let labels = text
            .replacingOccurrences(of: #"\[\[[^\]|]+\|([^\]]+)\]\]"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"!?\[([^\]\n]*)\]\([^\n)]*(?:\)|$)"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"(?i)<?(?:[a-z][a-z0-9+.-]*://|mailto:|www\.)[^\s<>，。！？]*>?"#,
                                  with: "", options: .regularExpression)
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        let inline = try? AttributedString(markdown: labels, options: options)
        let plain = inline.map { String($0.characters) } ?? labels
        return String(plain.split(whereSeparator: \.isWhitespace).joined(separator: " ").prefix(128))
    }

    var icon: String? {
        let raw = object.string("icon")
        if raw.isEmpty || raw.utf8.count > 48 { return nil }
        if raw.count == 1 { return raw }
        let codes = raw.split(separator: "-")
        let scalars = codes.compactMap { UInt32($0, radix: 16).flatMap(UnicodeScalar.init) }
        guard scalars.count == codes.count, let first = scalars.first,
              first.properties.isEmoji else { return nil }
        return String(String.UnicodeScalarView(scalars))
    }
}

struct LibraryNoteRow: View {
    @EnvironmentObject private var model: SuiModel
    let note: LibraryNote

    var body: some View {
        Button {
            guard let latest = model.notes.first(where: { $0.string("id") == note.id }) else {
                model.report(HostError("这篇笔记已变更，请刷新后再试。"))
                return
            }
            model.openNote(LibraryNote(latest).object)
        } label: {
            HStack(alignment: .top, spacing: 12) {
                Group {
                    if let icon = note.icon { Text(icon) }
                    else {
                        Image(systemName: note.locked ? "lock.fill" : note.date.isEmpty ? "doc.text" : "book.closed")
                    }
                }
                .font(.body.weight(.medium))
                .foregroundStyle(Color.pine).frame(width: 34, height: 34)
                .background(Color.pine.opacity(0.09), in: RoundedRectangle(cornerRadius: 11))
                .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 6) {
                        Text(verbatim: note.title)
                            .font(.body.weight(.semibold)).foregroundStyle(Color.ink).lineLimit(2)
                        if note.favorite {
                            Image(systemName: "star.fill").font(.caption)
                                .foregroundStyle(.orange).accessibilityLabel("收藏")
                        }
                    }
                    let summary = note.preview
                    if !summary.isEmpty {
                        Text(verbatim: summary).lineLimit(2).lineSpacing(3)
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    if note.locked {
                        Text("需要笔记密码 · \(String(note.id.prefix(6)))")
                            .font(.caption).foregroundStyle(.secondary)
                    } else if !note.date.isEmpty && note.title != note.date {
                        Text(verbatim: note.date).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                    if note.object.flag("conflict") {
                        Label("版本待核对", systemImage: "exclamationmark.triangle").font(.caption)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                    .padding(.top, 10).accessibilityHidden(true)
            }
            .padding(.vertical, 6).contentShape(Rectangle())
        }
        .buttonStyle(.plain).privacySensitive()
    }
}
