import SwiftUI

private struct NotebookSearch: Equatable {
    let text: String
    let generation: Int
    let epoch: Int
    let sealed: Bool
}

struct NotebookView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @State private var filter: NotebookScope = .recent
    @State private var path: [String] = []
    @State private var tag = ""
    @State private var text = ""
    @State private var completed: NotebookSearch?
    @State private var matchingRevisions: [String: String] = [:]
    @State private var failure: String?
    @State private var openedTable: String?
    @State private var showingSettings = false
    @State private var importing = false
    @State private var importedID: String?
    @State private var creating = false
    @State private var createIssue: String?

    private var scope: NotebookScope { path.isEmpty ? filter : .tree }
    private var search: NotebookSearch {
        NotebookSearch(text: text.trimmingCharacters(in: .whitespacesAndNewlines),
                       generation: model.generation, epoch: model.sessionEpoch, sealed: scope == .sealed)
    }

    var body: some View {
        let request = search
        let searching = !request.text.isEmpty
        let index = NotebookIndex(model.notes, scope: scope, path: path, tag: tag,
                                  matches: searching ? matchingRevisions : nil, notebooks: model.notebooks)
        NavigationStack {
            List {
                if !path.isEmpty {
                    breadcrumbs
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
                if !tag.isEmpty || filter != .recent { activeFilter }
                if scope == .sealed && searching {
                    ContentUnavailableView {
                        Label("锁定内容不参与检索", systemImage: "lock.shield")
                    } actions: {
                        Button("查看加锁列表") { text = "" }.leafGlassAction()
                    }.listRowBackground(Color.clear)
                } else if searching && completed != request {
                    ProgressView("正在本机查找").tint(Color.pine)
                        .frame(maxWidth: .infinity).listRowBackground(Color.clear)
                } else if searching, let failure {
                    Label(failure, systemImage: "exclamationmark.circle")
                        .font(.callout).foregroundStyle(.secondary).listRowBackground(Color.surface)
                } else {
                    if !searching && filter == .recent && tag.isEmpty {
                        NotebookDirectory(path: $path, folders: index.folders)
                    }
                    listing(index)
                }
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(14)
            .scrollDismissesKeyboard(.interactively)
            .scrollContentBackground(.hidden).background(Color.paper)
            .navigationTitle("文档")
            .navigationBarTitleDisplayMode(.inline)
            .searchable(text: $text, placement: .navigationBarDrawer(displayMode: .always), prompt: "搜索标题、正文、日期或标签")
            .autocorrectionDisabled()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭目录", systemImage: "xmark") }
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    NavigationLink { DiaryCalendarView() } label: { Label("日记日历", systemImage: "calendar") }
                    moreMenu(index)
                    if scope != .sealed {
                        Button(action: compose) { Label("新建笔记", systemImage: "square.and.pencil") }
                    }
                }
            }
            .navigationDestination(item: $openedTable) { id in TableDetailView(tableID: id) }
            .navigationDestination(isPresented: $showingSettings) { SettingsView() }
            .sheet(isPresented: $importing, onDismiss: openImport) {
                TableImportSheet { importedID = $0 }
            }
            .alert("无法新建表格", isPresented: Binding(get: { createIssue != nil },
                                                     set: { if !$0 { createIssue = nil } })) {
                Button("知道了") {}
            } message: { Text(createIssue ?? "") }
            .onChange(of: model.generation) { _, _ in
                if !index.tags.contains(tag) { tag = "" }
                if !NotebookIndex.contains(path, notes: model.notes, notebooks: model.notebooks) { path = [] }
            }
            .task(id: request) { await lookup(request) }
            .refreshable { await model.refresh() }
        }
        .tint(Color.pine)
    }

    private func openImport() {
        defer { importedID = nil }
        guard let importedID, model.unlocked, !model.locking,
              model.tables.contains(where: { $0.string("id") == importedID }) else { return }
        openedTable = importedID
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
                        if filter == .sealed { text = "" }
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
    private func listing(_ index: NotebookIndex) -> some View {
        let root = path.isEmpty && filter == .recent && tag.isEmpty
        let tables = root ? TableData.noteTables(model.tables, matching: search.text).map(TableNote.init) : []
        let showLocked = root && search.text.isEmpty && !model.lockedRows.isEmpty
        let count = index.notes.count + tables.count
        if count > 0 || showLocked {
            Section {
                ForEach(index.notes) { note in LibraryNoteRow(note: note) }
                ForEach(tables) { table in TableNoteRow(note: table) }
                if showLocked { LockedTableRows() }
            } header: {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(search.text.isEmpty ? scope.rawValue : "搜索结果")
                    Text("\(count)").monospacedDigit()
                }
                .font(.subheadline).textCase(nil).accessibilityElement(children: .combine)
            }
            .listRowBackground(Color.surface)
        } else if index.folders.isEmpty || !tag.isEmpty {
            let filtered = !search.text.isEmpty || !tag.isEmpty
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
                        text = ""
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

    @MainActor private func lookup(_ snapshot: NotebookSearch) async {
        matchingRevisions = [:]
        completed = nil
        failure = nil
        guard !snapshot.text.isEmpty, !snapshot.sealed else { return }
        do {
            try await Task.sleep(for: .milliseconds(200))
            guard let response = try await model.call(["op": "search", "query": snapshot.text]) as? [Object] else {
                throw HostError("无法读取搜索结果，请重试。")
            }
            guard !Task.isCancelled, snapshot == search, model.unlocked, !model.locking else { return }
            // Keep only the revision references. A refresh can revoke access to a matched note.
            var revisions: [String: String] = [:]
            for result in response where !result.flag("locked") && !result.flag("deleted") {
                revisions[result.string("id")] = result.string("rev")
            }
            matchingRevisions = revisions
            completed = snapshot
        } catch {
            guard !Task.isCancelled, snapshot == search, model.unlocked, !model.locking else { return }
            failure = error.localizedDescription
            completed = snapshot
        }
    }
}
