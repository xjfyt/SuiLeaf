import SwiftUI

struct NotebookView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @State private var filter: NotebookScope = .recent
    @State private var path: [String] = []
    @State private var expansion: [String: Bool] = [:]
    @State private var tag = ""
    @State private var searching = false
    @State private var openedTable: String?
    @State private var showingSettings = false
    @State private var importing = false
    @State private var importedID: String?
    @State private var creating = false
    @State private var createIssue: String?
    @State private var choosingIcon: LibraryNote?
    @State private var iconIssue: String?
    @State private var changingIcon = false
    @StateObject private var changes = TreeChanges()
    @State private var arranging: EditMode = .inactive

    private var scope: NotebookScope { path.isEmpty ? filter : .tree }

    var body: some View {
        let index = NotebookIndex(model.notes, scope: scope, path: path, tag: tag, notebooks: model.notebooks,
                                  bookOrder: model.bookOrder)
        let session = TreeSession(model: model)
        let arrange: (TreeAction) -> Void = { changes.receive($0, session: session, model: model) }
        NavigationStack {
            List {
                Button { searching = true } label: {
                    Label("搜索笔记", systemImage: "magnifyingglass")
                        .font(.body).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .padding(.horizontal, 16).contentShape(Capsule())
                }
                .leafGlassSurface(radius: 24, interactive: true)
                .buttonStyle(LeafPressStyle(row: true))
                .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                .keyboardShortcut("p")
                if !path.isEmpty {
                    breadcrumbs
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
                if !tag.isEmpty || filter != .recent { activeFilter }
                if filter == .recent && tag.isEmpty {
                    NotebookDirectory(path: $path, folders: index.folders, arrange: arrange)
                }
                listing(index, arrange: arrange)
            }
            .listStyle(.insetGrouped)
            .environment(\.editMode, $arranging)
            .listSectionSpacing(14)
            .scrollDismissesKeyboard(.interactively)
            .scrollContentBackground(.hidden).background(Color.paper)
            .navigationTitle("文档")
            .navigationBarTitleDisplayMode(.inline)
            .autocorrectionDisabled()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭目录", systemImage: "xmark") }
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if arranging.isEditing {
                        Button("完成") { arranging = .inactive }
                    } else {
                        NavigationLink { DiaryCalendarView() } label: { Label("日记日历", systemImage: "calendar") }
                        moreMenu(index)
                        if scope != .sealed {
                            Button(action: compose) { Label("新建笔记", systemImage: "square.and.pencil") }
                        }
                    }
                }
            }
            .navigationDestination(item: $openedTable) { id in TableDetailView(tableID: id) }
            .sheet(isPresented: $showingSettings) {
                NavigationStack { SettingsView() }
                    .presentationDragIndicator(.visible)
                    .leafAppearance(model.appearance)
                    .leafSettingsSize()
            }
            .sheet(isPresented: $searching) {
                QuickSearch()
                    .presentationDragIndicator(.visible)
                    .leafAppearance(model.appearance)
            }
            .sheet(isPresented: $importing, onDismiss: openImport) {
                TableImportSheet { importedID = $0 }
            }
            .sheet(item: $choosingIcon) { note in
                NoteIconPicker(current: note.object.string("icon")) { icon in
                    setIcon(icon, on: note)
                }.leafAppearance(model.appearance)
            }
            .disabled(changingIcon)
            .modifier(TreeDialogs(changes: changes))
            .alert("图标未更新", isPresented: Binding(get: { iconIssue != nil },
                                                 set: { if !$0 { iconIssue = nil } })) {
                Button("知道了") {}
            } message: { Text(iconIssue ?? "") }
            .alert("无法新建表格", isPresented: Binding(get: { createIssue != nil },
                                                     set: { if !$0 { createIssue = nil } })) {
                Button("知道了") {}
            } message: { Text(createIssue ?? "") }
            .onChange(of: model.generation) { _, _ in
                if !index.tags.contains(tag) { tag = "" }
                if !NotebookIndex.contains(path, notes: model.notes, notebooks: model.notebooks) { path = [] }
            }
            .refreshable { await model.refresh() }
        }
        .tint(Color.pine)
        .interactiveDismissDisabled(changingIcon || changes.busy)
    }

    private func openImport() {
        defer { importedID = nil }
        guard let importedID, model.unlocked, !model.locking,
              model.tables.contains(where: { $0.string("id") == importedID }) else { return }
        openedTable = importedID
    }

    private func setIcon(_ icon: String, on note: LibraryNote) {
        guard !changingIcon else { return }
        let epoch = model.sessionEpoch
        changingIcon = true
        Task { @MainActor in
            defer { changingIcon = false }
            do {
                guard epoch == model.sessionEpoch else { return }
                try await model.setDocumentIcon(icon, on: note)
            } catch is CancellationError {
                return
            } catch {
                guard model.unlocked, !model.locking, epoch == model.sessionEpoch else { return }
                iconIssue = error.localizedDescription
            }
        }
    }

    private func createTable() {
        guard !creating else { return }
        let epoch = model.sessionEpoch
        creating = true
        Task { @MainActor in
            defer { creating = false }
            do {
                let saved = try await TableData.createNoteTable(model: model)
                guard model.unlocked, !model.locking, epoch == model.sessionEpoch else { return }
                openedTable = saved.string("id")
            } catch is CancellationError {
                return
            } catch {
                guard model.unlocked, epoch == model.sessionEpoch else { return }
                createIssue = error.localizedDescription
            }
        }
    }

    private func moreMenu(_ index: NotebookIndex) -> some View {
        Menu {
            // Explicit handles remain usable when a long press opens the context menu.
            if filter == .recent && tag.isEmpty && (index.folders.count > 1 || index.notes.count > 1) {
                Button("拖动排序", systemImage: "arrow.up.arrow.down") { arranging = .active }
            }
            Section {
                Button("新建表格笔记", systemImage: "tablecells.badge.ellipsis", action: createTable)
                    .disabled(creating)
                Button("导入 CSV 或 TSV", systemImage: "square.and.arrow.down") { importing = true }
                    .disabled(creating)
            }
            Section {
                ForEach([NotebookScope.recent, .favorites, .sealed], id: \.self) { choice in
                    Button {
                        path = []
                        filter = choice
                        tag = ""
                    } label: { Label(choice.rawValue, systemImage: choice.symbol) }
                }
            }
            if !index.tags.isEmpty {
                Picker("按标签筛选", selection: $tag) {
                    Text("全部标签").tag("")
                    ForEach(index.tags, id: \.self) { Text(verbatim: $0).tag($0) }
                }
            }
            Section {
                Button("设置", systemImage: "gearshape") { showingSettings = true }
            }
        } label: {
            if creating { ProgressView() }
            else { Label("更多与筛选", systemImage: "ellipsis") }
        }
    }

    private var activeFilter: some View {
        Button {
            filter = .recent
            tag = ""
        } label: {
            HStack(spacing: 8) {
                Image(systemName: tag.isEmpty ? filter.symbol : "tag")
                if filter != .recent { Text(filter.rawValue) }
                if !tag.isEmpty { Text(verbatim: tag).lineLimit(2) }
                Spacer()
                Image(systemName: "xmark.circle.fill").symbolRenderingMode(.hierarchical)
            }
            .font(.subheadline.weight(.medium)).foregroundStyle(Color.pine)
        }
        .accessibilityHint("清除筛选")
        .listRowBackground(Color.surface)
    }

    @ViewBuilder
    private func listing(_ index: NotebookIndex, arrange: @escaping (TreeAction) -> Void) -> some View {
        let root = path.isEmpty && filter == .recent && tag.isEmpty
        let tables = root ? TableData.noteTables(model.tables, matching: "").map(TableNote.init) : []
        let showLocked = root && !model.lockedRows.isEmpty
        let count = index.notes.count + tables.count
        if count > 0 || showLocked {
            Section {
                if filter == .recent && tag.isEmpty {
                    let active = model.currentNoteID
                    let rows = NotebookTree(index.notes).rows(currentID: active, expansion: expansion)
                    let list = TreeList(items: rows.map { TreeItem(note: $0.note) }, send: arrange)
                    ForEach(rows) { row in
                        NotebookTreeRow(row: row, list: list, selected: row.id == active, chooseIcon: { choosingIcon = row.note }) {
                            expansion[row.id] = !row.expanded
                        }
                        .moveDisabled(TreeItem(note: row.note) == nil)
                        .listRowInsets(EdgeInsets(top: 2, leading: 6, bottom: 2, trailing: 6))
                    }
                    .onMove(perform: list.drag)
                } else {
                    // Favorites and tags must reveal matches even if ancestors are collapsed.
                    ForEach(index.notes) { note in LibraryNoteRow(note: note) }
                }
                ForEach(tables) { table in TableNoteRow(note: table) }
                if showLocked { LockedTableRows() }
            } header: {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(scope.rawValue)
                    Text("\(count)").monospacedDigit()
                }
                .font(.subheadline).textCase(nil).accessibilityElement(children: .combine)
            }
            .listRowBackground(Color.surface)
        } else if index.folders.isEmpty || !tag.isEmpty {
            let filtered = !tag.isEmpty
            ContentUnavailableView {
                Label(filtered ? "未找到笔记" : scope.emptyTitle,
                      systemImage: filtered ? "magnifyingglass" : scope.symbol)
            } description: {
                if !filtered && scope == .favorites {
                    Text("在笔记中点亮星标，就能在这里找到它。")
                } else if !filtered && scope == .sealed {
                    Text("为笔记设置独立密码后，标题与摘要会一并隐藏。")
                }
            } actions: {
                if filtered {
                    Button("清除筛选") {
                        tag = ""
                    }.leafGlassAction()
                } else if scope == .recent || scope == .tree {
                    Button("新建笔记", systemImage: "square.and.pencil", action: compose)
                        .leafGlassAction(prominent: true)
                }
            }.listRowBackground(Color.clear)
        }
    }

    private var breadcrumbs: some View {
        ScrollViewReader { reader in
            ScrollView(.horizontal) {
                HStack(spacing: 9) {
                    Button("全部目录") { path = [] }.fontWeight(.medium)
                    ForEach(Array(path.enumerated()), id: \.offset) { offset, component in
                        Image(systemName: "chevron.right").font(.caption2)
                            .foregroundStyle(.secondary).accessibilityHidden(true)
                        Group {
                            if offset + 1 == path.count {
                                Text(verbatim: component).fontWeight(.semibold).foregroundStyle(Color.ink)
                            } else {
                                Button(component) { path = Array(path.prefix(offset + 1)) }
                            }
                        }.id(offset)
                    }
                }.font(.subheadline).buttonStyle(.borderless).frame(minHeight: 44)
                    .padding(.horizontal, 16)
            }
            .scrollIndicators(.hidden)
            .leafGlassSurface(radius: 22)
            .privacySensitive()
            .onChange(of: path, initial: true) { _, parts in
                if !parts.isEmpty { reader.scrollTo(parts.count - 1, anchor: .trailing) }
            }
        }
    }

    private func compose() {
        var note: Object = [:]
        if scope == .tree && !path.isEmpty { note["path"] = path.joined(separator: "/") }
        if scope == .favorites { note["favorite"] = true }
        if !tag.isEmpty { note["tags"] = [tag] }
        model.openNote(note)
    }

}

private extension View {
    @ViewBuilder func leafSettingsSize() -> some View {
        if #available(iOS 18, *) { presentationSizing(.form) }
        else { self }
    }
}
