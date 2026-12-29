import SwiftUI

/// A locked page must not contribute titles, folder names, snippets or dates to any view.
struct LibraryNote: Identifiable {
    let object: Object

    init(_ source: Object) {
        if source.flag("locked") || source.flag("deleted") || source.flag("conflict") {
            let allowed = ["id", "rev", "kind", "locked", "deleted", "conflict"]
            object = source.filter { allowed.contains($0.key) }
        } else {
            object = source
        }
    }

    var id: String { object.string("id") }
    var date: String { object.string("date") }
    var path: String { object.string("path") }
    var parentID: String { object.string("parentId") }
    var tags: [String] { object["tags"] as? [String] ?? [] }
    var locked: Bool { object.flag("locked") }
    var favorite: Bool { object.flag("favorite") }

    var title: String {
        if locked { return "独立加锁的笔记" }
        if object.flag("conflict") { return "版本待核对" }
        let text = object.string("title").trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? (date.isEmpty ? "未命名笔记" : date) : text
    }

    var preview: String {
        let text = PreviewBlock.parse(String(object.string("body").prefix(384))).compactMap { block -> String? in
            switch block {
            case let .heading(_, text), let .paragraph(text), let .quote(text), let .item(_, _, text),
                 let .code(_, text), let .asset(_, text), let .dataTable(_, text): return text
            case let .table(header, _, _, _): return header.joined(separator: " · ")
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
        if raw.count == 1 {
            guard let first = raw.unicodeScalars.first, !CharacterSet.controlCharacters.contains(first),
                  !CharacterSet.whitespacesAndNewlines.contains(first) else { return nil }
            return raw
        }
        let codes = raw.split(separator: "-", omittingEmptySubsequences: false)
        let scalars = codes.compactMap { UInt32($0, radix: 16).flatMap(UnicodeScalar.init) }
        guard scalars.count == codes.count, let first = scalars.first,
              first.properties.isEmoji else { return nil }
        let decoded = String(String.UnicodeScalarView(scalars))
        return decoded.count == 1 ? decoded : nil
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
        .buttonStyle(LeafPressStyle(row: true)).privacySensitive()
        .contextMenu { DocumentActions(note: note) }
    }
}

/// Disclosure, opening the page and creating a child are separate actions.
/// A collapsed page remains directly editable.
struct NotebookTreeRow: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    let row: NotebookTree.Row
    let list: TreeList
    let selected: Bool
    let chooseIcon: () -> Void
    let toggle: () -> Void
    private var note: LibraryNote { row.note }
    private var indent: CGFloat { CGFloat(min(row.depth, 5)) * (typeSize.isAccessibilitySize ? 8 : 14) }

    var body: some View {
        HStack(spacing: 0) {
            if row.hasChildren {
                Button {
                    withAnimation(reduceMotion ? nil : LeafMotion.selection) { toggle() }
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.caption.weight(.semibold))
                        .rotationEffect(.degrees(row.expanded ? 90 : 0))
                        .foregroundStyle(.secondary)
                        .frame(width: 38, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel((row.expanded ? "收起" : "展开") + note.title)
            } else {
                Color.clear.frame(width: 38, height: 1).accessibilityHidden(true)
            }

            Button(action: chooseIcon) {
                symbol.frame(width: 40, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel("设置\(note.title)的图标")
            .disabled(note.object.flag("conflict"))

            Button { model.openNote(note.object) } label: {
                HStack(spacing: 8) {
                    Text(verbatim: displayTitle)
                        .font(.body.weight(selected ? .semibold : .regular))
                        .foregroundStyle(selected ? Color.pine : Color.ink)
                        .lineLimit(typeSize.isAccessibilitySize ? 3 : 2)
                    if note.favorite {
                        Image(systemName: "star.fill").font(.caption)
                            .foregroundStyle(.orange).accessibilityLabel("收藏")
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(LeafPressStyle(row: true))
            .disabled(note.object.flag("conflict"))
            .accessibilityValue("第 \(row.depth + 1) 级")
            .accessibilityAddTraits(selected ? .isSelected : [])

            if !note.object.flag("conflict") && !note.locked && !note.object.string("rev").isEmpty {
                Button { model.createChild(of: note.object) } label: {
                    Image(systemName: "plus").font(.body.weight(.medium))
                        .foregroundStyle(Color.pine)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("在\(note.title)下新建子文档")
            }
        }
        .buttonStyle(LeafPressStyle())
        .padding(.leading, indent)
        .background(Color.pine.opacity(selected ? 0.10 : 0), in: RoundedRectangle(cornerRadius: 14))
        .contextMenu {
            DocumentActions(note: note, chooseIcon: chooseIcon)
            if row.hasChildren && !note.object.flag("conflict") {
                Button(row.expanded ? "收起子文档" : "展开子文档",
                       systemImage: row.expanded ? "chevron.up" : "chevron.down", action: toggle)
            }
            TreeMenu(list: list, item: TreeItem(note: note))
        }
        .privacySensitive()
    }

    private var displayTitle: String {
        if note.date.isEmpty && note.object.string("title").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            let summary = note.preview
            if !summary.isEmpty { return summary }
        }
        return note.title
    }

    private var symbol: some View {
        Group {
            if let icon = note.icon {
                Text(verbatim: icon)
            } else if note.object.flag("conflict") {
                Image(systemName: "exclamationmark.triangle")
            } else {
                Image(systemName: note.date.isEmpty ? "doc.text" : "book.closed")
            }
        }
        .font(.body.weight(.medium))
        .foregroundStyle(Color.pine)
        .frame(minWidth: 22)
        .accessibilityHidden(true)
    }
}

/// Resolve the exact visible revision again when the user commits a long-press action.
struct DocumentActions: View {
    @EnvironmentObject private var model: SuiModel
    let note: LibraryNote
    var chooseIcon: (() -> Void)?

    var body: some View {
        if !note.locked && !note.object.flag("conflict") && !note.object.flag("deleted") {
            Button("打开笔记", systemImage: "doc.text") {
                if let latest = resolve() { model.openNote(latest.object) }
            }
            Button("新建子文档", systemImage: "doc.badge.plus") {
                if let latest = resolve() { model.createChild(of: latest.object) }
            }
            if let chooseIcon {
                Button("更换图标", systemImage: "face.smiling") {
                    if resolve() != nil { chooseIcon() }
                }
            }
            Button("复制笔记引用", systemImage: "link") {
                guard let latest = resolve() else { return }
                let reference = "[[\(latest.id)|\(IncomingAsset.label(latest.title))]]"
                UIPasteboard.general.setItems([["public.utf8-plain-text":reference]],
                                               options: [.localOnly:true, .expirationDate:Date().addingTimeInterval(300)])
            }
        }
    }

    private func resolve() -> LibraryNote? {
        guard model.unlocked, !model.locking, !model.sealedFailure, !model.switching else { return nil }
        return note.current(in: model.notes)
    }
}

extension LibraryNote {
    func current(in notes: [Object]) -> LibraryNote? {
        guard !id.isEmpty, !object.string("rev").isEmpty, !locked, !object.flag("conflict"),
              !object.flag("deleted"), let latest = notes.first(where: { $0.string("id") == id }),
              latest.string("kind") == "note", latest.string("rev") == object.string("rev"),
              !latest.flag("locked"), !latest.flag("conflict"), !latest.flag("deleted") else { return nil }
        return LibraryNote(latest)
    }
}
