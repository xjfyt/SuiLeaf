import SwiftUI

enum QuickScope: String, CaseIterable {
    case all, notes, journal, favorite

    var title: String {
        switch self {
        case .all: "全部"
        case .notes: "笔记"
        case .journal: "日记"
        case .favorite: "收藏"
        }
    }

    func includes(_ note: LibraryNote) -> Bool {
        switch self {
        case .all: true
        case .notes: note.date.isEmpty
        case .journal: !note.date.isEmpty
        case .favorite: note.favorite
        }
    }
}

/// Results carry no body or credentials. A different query, session or catalog retires all old rows.
struct QuickRequest: Hashable {
    let query: String
    let scope: QuickScope
    let vault: String
    let epoch: Int
    let generation: Int

    var command: Object {
        ["op":"quickFind", "query":query, "vaultId":vault, "scope":scope.rawValue]
    }

    func results(_ hits: [Object], current: [Object]) -> [QuickMatch] {
        var revisions = [String:String]()
        for item in current where item.string("kind") == "note" &&
            !item.flag("deleted") && !item.flag("locked") && !item.flag("conflict") {
            revisions[item.string("id")] = item.string("rev")
        }
        var seen = Set<String>()
        return hits.compactMap { hit in
            let note = LibraryNote(hit)
            guard hit.string("kind") == "note", !note.id.isEmpty, !hit.string("rev").isEmpty,
                  !note.locked, !hit.flag("deleted"), !hit.flag("conflict"),
                  revisions[note.id] == hit.string("rev"), scope.includes(note),
                  seen.insert(note.id).inserted else { return nil }
            return QuickMatch(note: note, snippet: query.isEmpty ? "" : String(hit.string("snippet").prefix(160)))
        }
    }
}

struct QuickMatch: Identifiable {
    let note: LibraryNote
    let snippet: String
    var id: String { note.id }
}

struct QuickSearch: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var still
    @Namespace private var marker
    @State private var text = ""
    @State private var scope: QuickScope = .all
    @State private var completed: QuickRequest?
    @State private var rows: [QuickMatch] = []
    @State private var tables: [TableNote] = []
    @State private var failure: String?
    @State private var tableID: String?
    @FocusState private var focused: Bool

    private var request: QuickRequest {
        QuickRequest(query: text.trimmingCharacters(in: .whitespacesAndNewlines), scope: scope,
                     vault: model.status.string("vaultId"), epoch: model.sessionEpoch, generation: model.generation)
    }

    private var active: Bool {
        model.unlocked && !model.locking && !model.sealedFailure && !model.switching
    }

    var body: some View {
        let current = request
        NavigationStack {
            VStack(spacing: 0) {
                field
                Divider()
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        if current.query.isEmpty && scope == .all {
                            actions
                        }
                        if completed != current {
                            ProgressView().frame(maxWidth: .infinity).padding()
                        } else if let failure {
                            Label(failure, systemImage: "exclamationmark.circle")
                                .font(.subheadline).foregroundStyle(.secondary).padding()
                        } else {
                            contents(current)
                        }
                    }
                    .padding(.horizontal, 9)
                    .padding(.bottom, 10)
                }
                .id(current)
                .scrollDismissesKeyboard(.interactively)
                Divider()
                scopes
            }
            .background(Color.surface)
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(item: $tableID) { id in
                TableDetailView(tableID: id).toolbar(.visible, for: .navigationBar)
            }
            .task(id: current) { await lookup(current) }
            .onAppear { focused = true }
        }
        .tint(Color.pine)
        .privacySensitive()
        .disabled(!active)
        .presentationDetents([.large])
    }

    private var field: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("搜索笔记", text: $text)
                .font(.title3).focused($focused)
                .autocorrectionDisabled().textInputAutocapitalization(.never)
                .submitLabel(.search)
                .onSubmit {
                    guard completed == request else { return }
                    if let first = rows.first { open(first.note) }
                    else if let table = tables.first { openTable(table.id) }
                }
            if !text.isEmpty {
                Button { text = ""; focused = true } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                        .frame(width: 34, height: 44)
                }.accessibilityLabel("清空搜索")
            }
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.body.weight(.medium))
                    .foregroundStyle(Color.ink).frame(width: 34, height: 34)
                    .leafGlassSurface(radius: 17, interactive: true)
                    .frame(width: 44, height: 44)
            }
            .accessibilityLabel("关闭搜索")
            .keyboardShortcut(.cancelAction)
        }
        .buttonStyle(LeafPressStyle())
        .padding(.leading, 20).padding(.trailing, 10).padding(.vertical, 12)
    }

    @ViewBuilder private var actions: some View {
        heading("快捷操作")
        Button { model.openNote([:]) } label: {
            actionLabel("新建笔记", "square.and.pencil")
        }
        .buttonStyle(LeafPressStyle(row: true))
        .keyboardShortcut("n")
        Button {
            let day = DiaryDays().key(.now)
            let today = DiaryIndex(model.notes).entries[day]?.first
            model.openNote(today?.object ?? ["date":day])
        } label: {
            actionLabel("今天的日记", "calendar")
        }
        .buttonStyle(LeafPressStyle(row: true))
    }

    private func actionLabel(_ title: String, _ icon: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).frame(width: 24)
            Text(title).fontWeight(.medium)
        }
        .foregroundStyle(Color.ink)
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func heading(_ value: String) -> some View {
        Text(value).font(.subheadline.weight(.medium)).foregroundStyle(.secondary)
            .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 5)
    }

    @ViewBuilder private func contents(_ snapshot: QuickRequest) -> some View {
        if !rows.isEmpty {
            heading(snapshot.query.isEmpty ? "最近修改" : "搜索结果")
            ForEach(rows) { row in
                Button { open(row.note) } label: {
                    resultLabel(row)
                }
                .buttonStyle(LeafPressStyle(row: true))
                .contextMenu { DocumentActions(note: row.note) }
            }
        }
        if !tables.isEmpty {
            heading("表格笔记")
            ForEach(tables) { table in
                Button { openTable(table.id) } label: {
                    actionLabel(table.title, "tablecells")
                }
                .buttonStyle(LeafPressStyle(row: true))
            }
        }
        if tables.isEmpty && rows.isEmpty && (!snapshot.query.isEmpty || snapshot.scope != .all) {
            Text(snapshot.query.isEmpty ? "还没有这类笔记" : "没有相关笔记")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity).padding(.vertical, 44)
        }
    }

    private func resultLabel(_ row: QuickMatch) -> some View {
        let note = row.note
        return HStack(spacing: 12) {
            Group {
                if let icon = note.icon { Text(verbatim: icon) }
                else { Image(systemName: note.date.isEmpty ? "doc.text" : "book.closed") }
            }
            .frame(width: 24).foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: note.title).foregroundStyle(Color.ink).lineLimit(1)
                if !row.snippet.isEmpty && row.snippet != note.title {
                    Text(verbatim: row.snippet).lineLimit(1).font(.footnote).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !note.path.isEmpty {
                Text(verbatim: note.path).lineLimit(1).truncationMode(.head)
                    .foregroundStyle(.secondary).font(.footnote).frame(maxWidth: 94, alignment: .trailing)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 6)
        .frame(minHeight: 46)
        .contentShape(Rectangle())
    }

    private var scopes: some View {
        HStack(spacing: 2) {
            ForEach(QuickScope.allCases, id: \.self) { choice in
                let selected = choice == scope
                Button {
                    withAnimation(still ? nil : LeafMotion.selection) { scope = choice }
                } label: {
                    Text(choice.title)
                        .font(.subheadline.weight(selected ? .semibold : .regular))
                        .foregroundStyle(selected ? Color.pine : .secondary)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background {
                            if selected {
                                Capsule().fill(Color.pine.opacity(0.12)).matchedGeometryEffect(id: "scope", in: marker)
                            }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(LeafPressStyle())
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(4).leafGlassSurface(radius: 26)
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    private func open(_ note: LibraryNote) {
        guard active, completed == request, let latest = note.current(in: model.notes) else { return }
        model.openNote(latest.object)
    }

    private func openTable(_ id: String) {
        guard active, completed == request,
              TableData.noteTables(model.tables, matching: request.query).contains(where: { $0.string("id") == id })
        else { return }
        focused = false
        tableID = id
    }

    @MainActor private func lookup(_ snapshot: QuickRequest) async {
        rows = []
        tables = []
        completed = nil
        failure = nil
        guard active, !snapshot.vault.isEmpty else { return }
        do {
            guard snapshot.query.utf8.count <= 1024 else { throw HostError("搜索内容过长，请缩短后重试。") }
            if !snapshot.query.isEmpty { try await Task.sleep(for: .milliseconds(160)) }
            guard active, snapshot == request, !Task.isCancelled else { return }
            guard let results = try await model.call(snapshot.command) as? [Object] else {
                throw HostError("无法读取搜索结果，请重试。")
            }
            guard !Task.isCancelled, active, snapshot == request else { return }
            rows = snapshot.results(results, current: model.notes)
            if !snapshot.query.isEmpty && snapshot.scope == .all {
                tables = TableData.noteTables(model.tables, matching: snapshot.query).map(TableNote.init)
            }
            completed = snapshot
        } catch {
            guard !Task.isCancelled, snapshot == request, active else { return }
            failure = error.localizedDescription
            completed = snapshot
        }
    }
}
