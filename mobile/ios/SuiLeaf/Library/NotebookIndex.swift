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
    let icon: String?

    init?(_ item: Object) {
        id = item.string("id")
        revision = item.string("rev")
        path = NotebookIndex.notebookPath(item)
        icon = LibraryNote(item).icon
        guard !id.isEmpty, !revision.isEmpty, !path.isEmpty else { return nil }
    }
}

struct NotebookFolder: Identifiable {
    let name: String
    let count: Int
    let isNotebook: Bool
    let identity: NotebookIdentity?
    let allowsIcon: Bool
    var id: String { name }
}

/// The picker can outlive the notebook row. Resolve the same head again on selection.
struct NotebookIconTarget: Identifiable {
    let id = UUID()
    let path: [String]
    let folder: NotebookFolder
    let epoch: Int
    let vaultID: String

    func request(_ icon: String, notes: [Object], notebooks: [Object]) throws -> Object {
        let matches = notebooks.filter { NotebookIndex.notebookPath($0) == path }
        guard folder.allowsIcon, !vaultID.isEmpty, path.last == folder.name,
              NotebookIndex.contains(path, notes: notes, notebooks: notebooks),
              folder.isNotebook
                ? folder.identity != nil && matches.count == 1
                    && matches.first.flatMap(NotebookIdentity.init) == folder.identity
                : matches.isEmpty && !icon.isEmpty
        else { throw HostError("笔记本有变化，请刷新后重试。") }
        var result: Object = ["op":"setNotebookIcon", "path":path.joined(separator: "/"),
                              "vaultId":vaultID, "rev":NSNull(), "icon":NSNull()]
        if let source = folder.identity { result["rev"] = source.revision }
        if !icon.isEmpty { result["icon"] = icon }
        return result
    }
}

/// A logical notebook path never becomes a file URL. Match whole components so
/// that e.g. "阅读/2025" and "阅读/2025补遗" stay separate.
struct NotebookIndex {
    let folders: [NotebookFolder]
    let notes: [LibraryNote]
    let tags: [String]

    static func components(_ note: LibraryNote, hasChildren: Bool = false) -> [String] {
        guard !note.locked else { return [] }
        let parts = note.path.split(separator: "/").map(String.init)
        // Only legacy stand-alone entries get a virtual calendar path. A dated
        // child and its parent must remain in the same real notebook.
        guard parts.isEmpty, !note.date.isEmpty, note.parentID.isEmpty, !hasChildren else { return parts }
        let day = note.date.split(separator: "-")
        guard day.count == 3, day[0].count == 4,
              let month = Int(day[1]), (1...12).contains(month) else { return [] }
        return ["日记", String(day[0]), "\(month)月"]
    }

    static func notebookPath(_ item: Object) -> [String] {
        guard !item.flag("locked"), !item.flag("deleted"), !item.flag("conflict") else { return [] }
        return item.string("path").split(separator: "/").map(String.init)
    }

    private static func unfiledParentIDs(_ notes: [Object]) -> Set<String> {
        var ids = Set<String>()
        for note in notes where note.string("kind") == "note" && !note.flag("locked")
            && !note.flag("deleted") && !note.flag("conflict") && note.string("path").isEmpty {
            let parent = note.string("parentId")
            if !parent.isEmpty { ids.insert(parent) }
        }
        return ids
    }

    static func contains(_ path: [String], notes: [Object], notebooks: [Object]) -> Bool {
        if path.isEmpty { return true }
        if notebooks.contains(where: { notebookPath($0).starts(with: path) }) { return true }
        let parents = unfiledParentIDs(notes)
        return notes.contains { item in
            item.string("kind") == "note" && !item.flag("deleted") &&
                components(LibraryNote(item), hasChildren: parents.contains(item.string("id"))).starts(with: path)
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

    static func bookRanks(_ paths: [String]) -> [String: Int] {
        Dictionary(paths.enumerated().map { ($0.element, $0.offset) }, uniquingKeysWith: min)
    }

    static func precedes(_ a: String, _ b: String, ranks: [String: Int]) -> Bool {
        let first = ranks[a] ?? .max, second = ranks[b] ?? .max
        return first == second ? a.localizedStandardCompare(b) == .orderedAscending : first < second
    }

    init(_ objects: [Object], scope: NotebookScope, path: [String] = [], tag: String = "",
         matches: [String: String]? = nil, notebooks: [Object] = [], bookOrder: [String] = []) {
        var counts: [String: Int] = [:]
        var explicit = Set<String>()
        var physical = Set<String>()
        var identities: [String: NotebookIdentity] = [:]
        var visible: [LibraryNote] = []
        var allTags = Set<String>()
        let browsing = tag.isEmpty && matches == nil && (scope == .recent || scope == .tree)
        let parents: Set<String> = scope == .tree || browsing ? Self.unfiledParentIDs(objects) : []
        if browsing {
            for item in notebooks {
                let parts = Self.notebookPath(item)
                guard parts.starts(with: path), parts.count > path.count else { continue }
                let name = parts[path.count]
                physical.insert(name)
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
                let parts = Self.components(note, hasChildren: parents.contains(note.id))
                guard parts.starts(with: path) else { continue }
                if browsing && parts.count > path.count {
                    if !note.path.isEmpty { physical.insert(parts[path.count]) }
                    counts[parts[path.count], default: 0] += 1
                    // Root doubles as the chronological list across all notebooks.
                    if scope == .tree { continue }
                }
            }
            visible.append(note)
        }
        let ranks = Self.bookRanks(bookOrder)
        let prefix = path.isEmpty ? "" : path.joined(separator: "/") + "/"
        folders = counts.keys.sorted { Self.precedes(prefix + $0, prefix + $1, ranks: ranks) }
            .map { NotebookFolder(name: $0, count: counts[$0, default: 0], isNotebook: explicit.contains($0),
                                   identity: identities[$0],
                                   allowsIcon: explicit.contains($0) ? identities[$0] != nil : physical.contains($0)) }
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

/// Build only from the visible snapshot. Missing, protected and cross-book
/// parents never hide a readable child or determine its displayed path.
struct NotebookTree {
    struct Row: Identifiable {
        let note: LibraryNote
        let depth: Int
        let hasChildren: Bool
        let expanded: Bool
        var id: String { note.id }
    }

    private let pages: [String: LibraryNote]
    private let parent: [String: String]
    private let roots: [String]
    private let children: [String: [String]]
    private let recentChild: String?

    init(_ notes: [LibraryNote]) {
        var pages: [String: LibraryNote] = [:]
        var parent: [String: String] = [:]
        for note in notes where !note.id.isEmpty && !note.locked && !note.object.flag("deleted") {
            pages[note.id] = note
        }
        for note in pages.values where !note.parentID.isEmpty && !note.object.flag("conflict") {
            guard let owner = pages[note.parentID], !owner.object.flag("conflict"),
                  owner.path == note.path else { continue }
            parent[note.id] = owner.id
        }

        // Iterative walks also handle arbitrarily deep imports. Cut only
        // edges inside a cycle, leaving healthy descendants attached.
        var visited = Set<String>()
        for start in pages.keys where !visited.contains(start) {
            var chain: [String] = []
            var cursor = start
            while visited.insert(cursor).inserted {
                chain.append(cursor)
                guard let next = parent[cursor] else { break }
                cursor = next
            }
            if parent[cursor] != nil, let first = chain.firstIndex(of: cursor) {
                for id in chain[first...] { parent[id] = nil }
            }
        }

        // Build in recent-edit order as a stable fallback for older snapshots.
        var roots: [String] = []
        var children: [String: [String]] = [:]
        visited.removeAll(keepingCapacity: true)
        for note in notes where pages[note.id] != nil {
            var id = note.id
            while visited.insert(id).inserted {
                guard let owner = parent[id] else { roots.append(id); break }
                children[owner, default: []].append(id)
                id = owner
            }
        }
        // The core ranks visible siblings. Keep the original input for auto-expansion.
        func rank(_ id: String) -> Int {
            guard let value = pages[id]?.object["treeOrder"] as? Int, value >= 0 else { return .max }
            return value
        }
        func ordered(_ siblings: [String]) -> [String] {
            guard siblings.count > 1 else { return siblings }
            return siblings.sorted { rank($0) < rank($1) }
        }
        self.pages = pages
        self.parent = parent
        self.roots = ordered(roots)
        self.children = children.mapValues(ordered)
        recentChild = notes.first { parent[$0.id] != nil }?.id
    }

    func rows(currentID: String, expansion: [String: Bool]) -> [Row] {
        var reveal = Set<String>()
        var cursor = pages[currentID] != nil ? currentID : recentChild
        while let id = cursor {
            reveal.insert(id)
            cursor = parent[id]
        }

        var rows: [Row] = []
        var pending = roots.reversed().map { ($0, 0) }
        while let (id, depth) = pending.popLast(), let note = pages[id] {
            let nested = children[id] ?? []
            let expanded = !nested.isEmpty && (expansion[id] ?? reveal.contains(id))
            rows.append(Row(note: note, depth: depth, hasChildren: !nested.isEmpty, expanded: expanded))
            if expanded {
                for child in nested.reversed() { pending.append((child, depth + 1)) }
            }
        }
        return rows
    }
}
