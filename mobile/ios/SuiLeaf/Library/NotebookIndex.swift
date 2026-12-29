import Foundation

enum NotebookScope: String, CaseIterable, Hashable {
    case recent = "全部笔记", tree = "当前目录", favorites = "收藏", sealed = "已加锁"

    var symbol: String {
        switch self {
        case .recent: "doc.on.doc"
        case .tree: "folder"
        case .favorites: "star"
        case .sealed: "lock"
        }
    }

    var emptyTitle: String {
        switch self {
        case .recent: "还没有笔记"
        case .tree: "这个目录是空的"
        case .favorites: "还没有收藏的笔记"
        case .sealed: "还没有独立加锁的笔记"
        }
    }
}

struct NotebookIdentity: Equatable {
    let id: String
    let revision: String
    let path: [String]

    init?(_ item: Object) {
        id = item.string("id")
        revision = item.string("rev")
        path = NotebookIndex.notebookPath(item)
        guard !id.isEmpty, !revision.isEmpty, !path.isEmpty else { return nil }
    }
}

struct NotebookFolder: Identifiable {
    let name: String
    let count: Int
    let isNotebook: Bool
    let identity: NotebookIdentity?
    var id: String { name }
}

/// A logical notebook path never becomes a file URL. Match whole components so
/// that e.g. "阅读/2025" and "阅读/2025补遗" stay separate.
struct NotebookIndex {
    let folders: [NotebookFolder]
    let notes: [LibraryNote]
    let tags: [String]

    static func components(_ note: LibraryNote) -> [String] {
        guard !note.locked else { return [] }
        let parts = note.path.split(separator: "/").map(String.init)
        guard parts.isEmpty, !note.date.isEmpty else { return parts }
        let day = note.date.split(separator: "-")
        guard day.count == 3, day[0].count == 4,
              let month = Int(day[1]), (1...12).contains(month) else { return [] }
        return ["日记", String(day[0]), "\(month)月"]
    }

    static func notebookPath(_ item: Object) -> [String] {
        guard !item.flag("locked"), !item.flag("deleted"), !item.flag("conflict") else { return [] }
        return item.string("path").split(separator: "/").map(String.init)
    }

    static func contains(_ path: [String], notes: [Object], notebooks: [Object]) -> Bool {
        if path.isEmpty { return true }
        if notebooks.contains(where: { notebookPath($0).starts(with: path) }) { return true }
        return notes.contains { item in
            item.string("kind") == "note" && !item.flag("deleted") &&
                components(LibraryNote(item)).starts(with: path)
        }
    }

    static func newPath(_ draft: String, parent: [String], notes: [Object], notebooks: [Object]) throws -> [String] {
        let name = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { throw HostError("请输入笔记本名称。") }
        guard name != ".", name != "..", !name.contains("/"), !name.contains("\\"),
              name.rangeOfCharacter(from: .controlCharacters) == nil else {
            throw HostError("请输入单个名称，不能包含斜杠或换行。")
        }
        guard name.unicodeScalars.count <= 128, parent.count < 32,
              (parent + [name]).joined(separator: "/").utf8.count <= 1024 else {
            throw HostError("名称或目录层级过长，请缩短名称或选择上级目录。")
        }
        guard contains(parent, notes: notes, notebooks: notebooks) else {
            throw HostError("上级目录已变更，请返回文档目录重试。")
        }
        let proposed = parent + [name]
        guard !contains(proposed, notes: notes, notebooks: notebooks) else {
            throw HostError("当前目录已有同名笔记本或文件夹。")
        }
        return proposed
    }

    init(_ objects: [Object], scope: NotebookScope, path: [String] = [], tag: String = "",
         matches: [String: String]? = nil, notebooks: [Object] = []) {
        var counts: [String: Int] = [:]
        var explicit = Set<String>()
        var identities: [String: NotebookIdentity] = [:]
        var visible: [LibraryNote] = []
        var allTags = Set<String>()
        let browsing = tag.isEmpty && matches == nil && (scope == .recent || scope == .tree)
        if browsing {
            for item in notebooks {
                let parts = Self.notebookPath(item)
                guard parts.starts(with: path), parts.count > path.count else { continue }
                let name = parts[path.count]
                counts[name] = 0
                if parts.count == path.count + 1 {
                    // Duplicate heads cannot be selected for an unambiguous rename.
                    identities[name] = explicit.insert(name).inserted ? NotebookIdentity(item) : nil
                }
            }
        }
        for item in objects where !item.flag("deleted") && item.string("kind") == "note" {
            let note = LibraryNote(item)
            if note.locked {
                if scope == .sealed && matches == nil { visible.append(note) }
                continue
            }
            guard scope != .sealed else { continue }
            allTags.formUnion(note.tags.filter { !$0.isEmpty })
            guard tag.isEmpty || note.tags.contains(tag) else { continue }
            if let matches {
                let rev = item.string("rev")
                guard !rev.isEmpty, matches[note.id] == rev else { continue }
            }
            if scope == .favorites && !note.favorite { continue }
            if scope == .tree || browsing {
                let parts = Self.components(note)
                guard parts.starts(with: path) else { continue }
                if browsing && parts.count > path.count {
                    counts[parts[path.count], default: 0] += 1
                    // Root doubles as the chronological list across all notebooks.
                    if scope == .tree { continue }
                }
            }
            visible.append(note)
        }
        folders = counts.keys.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
            .map { NotebookFolder(name: $0, count: counts[$0, default: 0], isNotebook: explicit.contains($0),
                                   identity: identities[$0]) }
        notes = visible
        tags = allTags.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }
}

extension NotebookIndex {
    static func request(_ draft: String, parent: [String], source: NotebookIdentity?,
                        notes: [Object], notebooks: [Object]) throws -> Object {
        let path = try newPath(draft, parent: parent, notes: notes, notebooks: notebooks).joined(separator: "/")
        guard let source else { return ["op":"createNotebook", "path":path] }
        let current = notebooks.filter { notebookPath($0) == source.path }
        guard parent == Array(source.path.dropLast()), current.count == 1,
              current.first.flatMap(NotebookIdentity.init) == source else {
            throw HostError("笔记本已变更或有版本冲突，请刷新后重试。")
        }
        return ["op":"renameNotebook", "path":source.path.joined(separator: "/"),
                "newPath":path, "rev":source.revision]
    }

    static func skippedMessage(_ response: Object) -> String? {
        // These totals cover the vault. Locked records do not expose their membership.
        var counts: [String] = []
        for (key, title) in [("skippedLocked", "独立加锁"), ("skippedConflicts", "冲突"), ("skippedDeleted", "已删除")] {
            if let count = response[key] as? Int, count > 0 {
                counts.append("\(title) \(count) 项")
            }
        }
        guard !counts.isEmpty else { return nil }
        return "已改名。全库跳过\(counts.joined(separator: "、"))，这些内容保留原路径。"
    }
}
