import Foundation

/// Only identities from this directory snapshot can be proposed for a move.
struct TreeItem: Hashable {
    let kind: String
    let id: String
    let rev: String
    let path: String
    let parentID: String

    init(kind: String, id: String, rev: String, path: String, parentID: String = "") {
        self.kind = kind
        self.id = id
        self.rev = rev
        self.path = path
        self.parentID = parentID
    }

    static let root = TreeItem(kind: "root", id: "", rev: "", path: "")

    init?(note: LibraryNote) {
        guard !note.id.isEmpty, !note.locked, !note.object.flag("deleted"), !note.object.flag("conflict"),
              note.object.string("kind") == "note", !note.object.string("rev").isEmpty else { return nil }
        self.init(kind: "note", id: note.id, rev: note.object.string("rev"), path: note.path, parentID: note.parentID)
    }

    init?(folder: NotebookFolder, parent: [String]) {
        // Exclude virtual calendar folders and ambiguous heads.
        guard folder.allowsIcon else { return nil }
        self.init(kind: "notebook", id: folder.identity?.id ?? "", rev: folder.identity?.revision ?? "",
                  path: (parent + [folder.name]).joined(separator: "/"))
    }

    var movable: Bool { !id.isEmpty && !rev.isEmpty }

    private var container: String {
        kind == "notebook" ? path.split(separator: "/").dropLast().joined(separator: "/") : path
    }

    func sibling(of other: Self) -> Bool {
        kind == other.kind && container == other.container && parentID == other.parentID
    }

    func accepts(_ destination: Self) -> Bool {
        switch destination.kind {
        case "root":
            return !container.isEmpty || !parentID.isEmpty
        case "notebook":
            if kind == "notebook" && (destination.path == path || destination.path.hasPrefix(path + "/")) {
                return false
            }
            return !destination.path.isEmpty && (destination.path != container || !parentID.isEmpty)
        case "note":
            return kind == "note" && id != destination.id && parentID != destination.id
        default: return false
        }
    }
}

enum TreeAction: Equatable {
    case move(TreeItem, TreeItem, String)
    case choose(TreeItem)
    case trash(TreeItem)
}

/// SwiftUI's onMove indices refer to the flattened rows, including non-draggable
/// entries. Reorder siblings as complete branches, never using a child as a proxy.
struct TreeList {
    let items: [TreeItem?]
    let send: (TreeAction) -> Void

    func step(_ source: TreeItem, up: Bool) -> TreeAction? {
        guard source.movable, let index = items.firstIndex(of: source) else { return nil }
        let range = up ? items[..<index] : items[(index + 1)...]
        let siblings = range.lazy.compactMap { $0 }.filter { $0.sibling(of: source) }
        guard let other = up ? siblings.last : siblings.first else { return nil }
        return .move(source, other, up ? "before" : "after")
    }

    func drag(_ offsets: IndexSet, to destination: Int) {
        guard offsets.count == 1, let index = offsets.first, items.indices.contains(index),
              let source = items[index], source.movable, (0...items.count).contains(destination),
              destination != index, destination != index + 1 else { return }
        let down = destination > index
        let edge = down ? destination - 1 : destination
        guard let adjacent = items[edge], adjacent.kind == source.kind else { return }
        let range = down ? items[(index + 1)..<destination] : items[destination..<index]
        // At a branch boundary the visible row may be the last expanded child.
        // Prefer the sibling we actually crossed, keeping its subtree together.
        let siblings = range.lazy.compactMap { $0 }.filter { $0.sibling(of: source) }
        let target = (down ? siblings.last : siblings.first) ?? adjacent
        if source.kind == "note" && !target.sibling(of: source) {
            let parents = Dictionary(items.compactMap { $0 }.map { ($0.id, $0.parentID) },
                                     uniquingKeysWith: { first, _ in first })
            var cursor = target.parentID
            var visited = Set<String>()
            while !cursor.isEmpty {
                guard cursor != source.id, visited.insert(cursor).inserted else { return }
                cursor = parents[cursor] ?? ""
            }
        }
        send(.move(source, target, down ? "after" : "before"))
    }
}

/// Resolve candidates once per picker. Retain labels and identities only.
struct TreePicker: Identifiable {
    struct Choice {
        let item: TreeItem
        let title: String
        let subtitle: String

        func matches(_ query: String) -> Bool {
            query.isEmpty || title.localizedStandardContains(query) || subtitle.localizedStandardContains(query)
        }
    }

    let id = UUID()
    let source: TreeItem
    let session: TreeSession
    let books: [Choice]
    let pages: [Choice]

    init(source: TreeItem, session: TreeSession, notes: [Object], notebooks: [Object], bookOrder: [String]) {
        self.source = source
        self.session = session
        let explicit = Dictionary(grouping: notebooks) { NotebookIndex.notebookPath($0).joined(separator: "/") }
        var paths = Set(explicit.keys)
        let visible = notes.compactMap { raw -> (TreeItem, String)? in
            let note = LibraryNote(raw)
            guard let item = TreeItem(note: note) else { return nil }
            paths.insert(item.path)
            return (item, note.title)
        }
        let ranks = NotebookIndex.bookRanks(bookOrder)
        paths.formUnion(bookOrder)
        books = paths.filter { !$0.isEmpty }.sorted { NotebookIndex.precedes($0, $1, ranks: ranks) }
            .compactMap { path in
                let entries = explicit[path] ?? []
                guard entries.count <= 1 else { return nil }
                let identity = entries.first.flatMap(NotebookIdentity.init)
                guard entries.isEmpty || identity != nil else { return nil }
                let item = TreeItem(kind: "notebook", id: identity?.id ?? "", rev: identity?.revision ?? "", path: path)
                guard source.accepts(item) else { return nil }
                return Choice(item: item, title: path, subtitle: "")
            }
        guard source.kind == "note" else { pages = []; return }
        let byID = Dictionary(visible.map { ($0.0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let children = Dictionary(grouping: visible, by: { $0.0.parentID })
        var excluded = Set<String>()
        var pending = [source.id]
        while let id = pending.popLast() {
            guard excluded.insert(id).inserted else { continue }
            for child in children[id] ?? [] { pending.append(child.0.id) }
        }
        pages = visible.compactMap { item, title in
            guard !excluded.contains(item.id), source.accepts(item) else { return nil }
            var crumbs: [String] = []
            var parentID = item.parentID
            while let (parent, label) = byID[parentID], crumbs.count < 5 {
                crumbs.append(label)
                parentID = parent.parentID
            }
            if !item.path.isEmpty { crumbs.append(item.path) }
            return Choice(item: item, title: title, subtitle: crumbs.reversed().joined(separator: " / "))
        }
    }
}
