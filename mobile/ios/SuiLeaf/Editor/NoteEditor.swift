import SwiftUI
import UniformTypeIdentifiers

@MainActor
struct NoteEditor: View {
    private enum Panel: Identifiable {
        case details, privacy, ledger, links, tables, calendar, icon, references, template
        case table(String), attachment(Object), history([Object])
        var id: String {
            switch self {
            case .references: "references"
            case .template: "template"
            case .details: "details"
            case .privacy: "privacy"
            case .ledger: "ledger"
            case .links: "links"
            case .tables: "tables"
            case .calendar: "calendar"
            case .icon: "icon"
            case .table(let id): "table/" + id
            case .attachment(let asset): "asset/" + asset.string("id")
            case .history: "history"
            }
        }
    }

    @EnvironmentObject private var model: SuiModel
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var pageID: UUID?
    @State private var libraryGeneration: Int?
    @StateObject private var draft: NoteDraft
    @StateObject private var tools = MarkdownTools()
    @State private var panel: Panel?
    @State private var passphrase = ""
    @State private var picking = false
    @State private var deleting = false
    @State private var offerCopy = false
    @State private var explainTableProtection = false
    @FocusState private var naming: Bool
    @State private var startedNaming = false
    @State private var restoredPosition = false
    @State private var previewBlock: Int?
    @State private var restoreBlock: Int?

    init(note: Object, parentRevision: String? = nil) {
        _draft = StateObject(wrappedValue: NoteDraft(note, parentRevision: parentRevision))
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if draft.needsPassword {
                    lockedPage
                } else {
                    header
                    if draft.lastSaveError != nil { recoveryBar }
                    if !draft.preview {
                        NoteComponents(source: draft.fields.body, tables: model.tables, open: openTable)
                    }
                    composedPage
                }
            }
            .foregroundStyle(Color.ink)
            .frame(maxWidth: 840, maxHeight: .infinity)
            .frame(maxWidth: .infinity)
            .background(Color.surface.ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.hidden, for: .navigationBar)
            .toolbar { controls }
            .disabled(draft.busy)
            .sheet(item: $panel) { item in
                content(for: item).leafAppearance(model.appearance)
            }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.data]) { outcome in
                guard case let .success(url) = outcome else { return }
                perform {
                    let asset: IncomingAsset
                    do { asset = try await IncomingAsset.read(url) }
                    catch { throw EditorFailure("附件读取失败，请选择不超过 16 MiB 的本地文件。") }
                    let link = try await draft.addAsset(asset)
                    insert(link)
                    try await draft.flush()
                }
            }
            .alert("操作未完成", isPresented: Binding(
                get: { draft.alert != nil }, set: { if !$0 { draft.alert = nil } }
            )) {
                Button("知道了") { draft.alert = nil }
            } message: { Text(draft.alert ?? "") }
            .confirmationDialog("将本篇移入回收站？", isPresented: $deleting, titleVisibility: .visible) {
                Button("移入回收站", role: .destructive) {
                    perform {
                        try await draft.delete()
                        model.openNote([:])
                    }
                }
            }
            .confirmationDialog("在库中新建表格？", isPresented: $explainTableProtection, titleVisibility: .visible) {
                Button("新建并插入") { createTable() }
            } message: {
                Text("表格随笔记库加密。解锁笔记库后即可独立访问表格，无需这篇笔记的密码。")
            }
            .confirmationDialog("保留原笔记，将编辑内容保存为一篇新笔记？",
                                isPresented: $offerCopy, titleVisibility: .visible) {
                Button("保存副本") { perform { try await draft.copyAfterFailure() } }
            } message: {
                if !draft.parentID.isEmpty { Text("副本保存在笔记本中，不挂到原来的上级文档。") }
            }
        }
        .tint(.pine)
        .onAppear {
            pageID = model.presented?.id
            let editor = draft
            editor.attach(model)
            let owner = model
            let page = pageID
            model.flush = { [weak editor, weak owner] in
                guard let editor else { return }
                try await editor.flush()
                if let owner, owner.presented?.id == page, (try? editor.hostForSession()) === owner {
                    owner.currentNoteID = editor.id
                }
            }
            let input = tools
            let block = $previewBlock
            model.capturePosition = { [weak editor, weak input] in
                guard let editor, editor.password == nil, !editor.record.flag("locked"),
                      !editor.record.flag("conflict"), !editor.record.flag("deleted") else { return nil }
                let view = input?.input
                return NotePosition(id: editor.id, rev: editor.rev,
                                    selection: view?.singleSelection ?? NSRange(location: 0, length: 0),
                                    offset: view?.contentOffset.y ?? 0, preview: editor.preview,
                                    block: editor.preview ? block.wrappedValue : nil)
            }
            restorePosition()
        }
        .task(id: pageID) {
            guard pageID == model.presented?.id, !browsing, draft.creatingDiary else { return }
            do {
                try await draft.prepareDiary {
                    canManageDocument && !tools.hasFocus && !naming && tools.input?.markedTextRange == nil
                }
            } catch is CancellationError {
            } catch {
                if canManageDocument { draft.alert = error.localizedDescription }
            }
        }
        .onDisappear {
            // 横屏的全屏面板也会触发消失。只清理真正离开的页面，
            // 不覆盖新页面已经安装的保存回调。
            if !model.unlocked || model.presented?.id != pageID { clearSession() }
        }
        .onChange(of: model.sessionEpoch) { clearSession() }
        .task(id: browsing) {
            // Only an explicit new-page action starts naming. Launch and unlocking stay quiet.
            guard !startedNaming, !browsing, let page = model.presented,
                  page.note.string("id").isEmpty, draft.id.isEmpty, draft.date.isEmpty else { return }
            await Task.yield()
            guard !Task.isCancelled, model.presented?.id == page.id, model.unlocked,
                  !model.locking, !model.sealedFailure, !tools.hasFocus else { return }
            startedNaming = true
            naming = true
        }
        .onChange(of: browsing) { wasOpen, isOpen in
            guard wasOpen, !isOpen else { return }
            defer { libraryGeneration = nil }
            guard let opened = libraryGeneration, model.generation != opened,
                  model.presented?.id == pageID, !tools.composing,
                  !model.switching, !model.locking, !model.sealedFailure,
                  let latest = model.notes.first(where: { $0.string("id") == draft.id }),
                  draft.adoptLibraryRecord(latest) else { return }
            passphrase = ""
            if draft.needsPassword { draft.preview = false }
        }
    }

    private func restorePosition() {
        guard !restoredPosition, let position = model.presented?.position, draft.id == position.id,
              draft.rev == position.rev, !draft.needsPassword else { return }
        restoredPosition = true
        draft.preview = position.preview
        restoreBlock = position.block
        Task { @MainActor in
            await Task.yield()
            guard canManageDocument, draft.id == position.id, draft.rev == position.rev,
                  !draft.dirty, let input = tools.input, !input.isFirstResponder,
                  input.text == draft.fields.body,
                  MarkdownEdit.plan(.insert(""), in: input.text, range: position.selection) != nil else { return }
            input.selectedRange = position.selection
            input.layoutIfNeeded()
            let limit = max(0, input.contentSize.height - input.bounds.height)
            input.setContentOffset(CGPoint(x: 0, y: min(limit, max(0, position.offset))), animated: false)
        }
    }

    private func clearSession() {
        passphrase = ""
        panel = nil
        picking = false
        draft.clear()
    }

    private var lockedPage: some View {
        ViewThatFits(in: .vertical) {
            lockForm
            ScrollView { lockForm }
        }
    }

    private var lockForm: some View {
        VStack(spacing: 22) {
            Image(systemName: "lock.fill")
                .font(.largeTitle)
                .foregroundStyle(Color.pine)
                .padding(20)
                .background(Color.pine.opacity(0.09), in: Circle())
                .accessibilityHidden(true)
            Text("这篇笔记已上锁").font(.title2.bold())
            SecureField("输入单篇密码", text: $passphrase)
                .textContentType(.password)
                .submitLabel(.done)
                .onSubmit(unlock)
                .padding(18)
                .background(Color.paper, in: RoundedRectangle(cornerRadius: 18))
            Button(action: unlock) {
                Label("解锁", systemImage: "lock.open")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 5)
            }
            .leafGlassAction(prominent: true)
            .controlSize(.large)
            .buttonBorderShape(.capsule)
            .disabled(passphrase.isEmpty)
            if draft.busy { ProgressView() }
        }
        .frame(maxWidth: 380)
        .padding(30)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 12) {
            let line = typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 5))
                : AnyLayout(HStackLayout(spacing: 8))
            line {
                Button { panel = .details } label: {
                    HStack(spacing: 6) {
                        Image(systemName: draft.date.isEmpty ? "folder" : "calendar")
                        Text(verbatim: location).lineLimit(1)
                        Image(systemName: "chevron.down").imageScale(.small)
                    }
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(Color.pine)
                    .padding(.vertical, 5)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LeafPressStyle(row: true))
                .accessibilityHint("轻点查看笔记信息，长按操作文档")
                .contextMenu { documentMenu }
                if !typeSize.isAccessibilitySize { Spacer(minLength: 4) }
                HStack(spacing: 5) {
                    if draft.fields.favorite {
                        Image(systemName: "star.fill").foregroundStyle(Color.pine)
                            .accessibilityLabel("已收藏")
                    }
                    if draft.password != nil {
                        Image(systemName: "lock.fill").accessibilityLabel("独立密码")
                    }
                    if draft.busy || draft.saving {
                        ProgressView().controlSize(.small)
                    } else if draft.lastSaveError != nil {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    } else if !draft.dirty && !draft.id.isEmpty {
                        Image(systemName: "checkmark")
                    }
                    Text(saveState)
                }
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: true, vertical: true)
            }
            titleRow
        }
        .padding(.horizontal, 24)
        .padding(.top, 14)
        .padding(.bottom, 6)
    }

    @ViewBuilder private var titleRow: some View {
        let icon = LibraryNote(["icon":draft.fields.icon]).icon
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            if let icon {
                Button { panel = .icon } label: {
                    Text(verbatim: icon).font(.title).frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(LeafPressStyle())
                .accessibilityLabel("更换图标，\(icon)")
                .disabled(tools.composing)
            }
            if draft.preview {
                if !draft.fields.title.isEmpty {
                    Text(verbatim: draft.fields.title)
                        .font(.title.bold()).accessibilityAddTraits(.isHeader)
                        .contextMenu { documentMenu }
                }
            } else {
                TextField(draft.date.isEmpty ? "未命名文档" : "日记标题", text: $draft.fields.title)
                    .font(.title.bold())
                    .focused($naming)
                    .autocorrectionDisabled()
                    .submitLabel(.next)
                    .onSubmit {
                        naming = false
                        tools.input?.becomeFirstResponder()
                    }
            }
        }
    }

    private var browsing: Bool { model.showLibrary || model.showSearch }

    private var canManageDocument: Bool {
        model.unlocked && !model.locking && !model.switching && !model.sealedFailure
            && model.presented?.id == pageID && (try? draft.hostForSession()) != nil
            && !draft.needsPassword && !draft.busy && !browsing && !tools.composing
            && panel == nil && !picking
    }

    private var parentNote: LibraryNote? {
        guard !draft.parentID.isEmpty, draft.parentID != draft.id,
              let note = model.notes.first(where: { $0.string("id") == draft.parentID }),
              !note.flag("locked"), !note.flag("deleted"), !note.flag("conflict") else { return nil }
        return LibraryNote(note)
    }

    private var location: String {
        if draft.date.isEmpty, let parentNote { return parentNote.title }
        if draft.date.isEmpty { return draft.fields.path.isEmpty ? "笔记" : draft.fields.path }
        let parts = draft.date.split(separator: "-")
        guard parts.count == 3, let month = Int(parts[1]), let day = Int(parts[2]) else { return draft.date }
        return "\(parts[0])年\(month)月\(day)日"
    }

    private var saveState: String {
        if draft.lastSaveError != nil { return "未保存" }
        if draft.saving { return "保存中" }
        if draft.dirty { return "正在编辑" }
        return draft.id.isEmpty ? "" : "本机已保存"
    }

    private var recoveryBar: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("本机保存失败，编辑内容仍在。", systemImage: "exclamationmark.triangle")
                .font(.subheadline.weight(.medium))
            HStack(spacing: 12) {
                Button("重试") { perform { try await draft.flush() } }
                    .leafGlassAction(prominent: true)
                Button("另存副本") { offerCopy = true }
                    .leafGlassAction()
            }
            .buttonBorderShape(.capsule)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.orange.opacity(0.09), in: RoundedRectangle(cornerRadius: 18))
        .padding(.horizontal, 22)
    }

    @ViewBuilder private var composedPage: some View {
        ZStack {
            MarkdownInput(source: $draft.fields.body, tools: tools, readOnly: draft.preview,
                          canFormat: { canManageDocument && !draft.preview })
                .id(draft.displayID)
                .opacity(draft.preview ? 0 : 1)
                .allowsHitTesting(!draft.preview)
                .accessibilityHidden(draft.preview)
                .overlay(alignment: .topLeading) {
                    if !draft.preview && draft.fields.body.isEmpty && !tools.hasFocus {
                        Text(draft.date.isEmpty ? "开始写作…" : "写下这一天…")
                            .padding(.horizontal, 24).padding(.top, 14)
                            .foregroundStyle(.secondary)
                            .allowsHitTesting(false)
                    }
                }
            if draft.preview {
                ScrollView {
                    MarkdownPreview(
                        source: draft.fields.body,
                        tables: model.tables,
                        onAsset: { id in perform { panel = .attachment(try await draft.readAsset(id)) } },
                        onNote: { followLink($0) },
                        onTable: openTable,
                        loadImage: { id in
                            guard let asset = try? await draft.readAsset(id) else { return nil }
                            return Data(base64Encoded: asset.string("base64"))
                        },
                        onReady: {
                            if let restoreBlock {
                                previewBlock = restoreBlock
                                self.restoreBlock = nil
                            }
                        }
                    )
                    .padding(24)
                }
                .scrollPosition(id: $previewBlock, anchor: .top)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !draft.preview {
                VStack(spacing: 0) {
                    if canManageDocument && tools.tableSession == nil {
                        WikiCompletion(draft: draft, tools: tools, insert: insert)
                    }
                    MarkdownBar(
                        tools: tools,
                        attach: { picking = true },
                        addLink: { panel = .links },
                        addTable: { panel = .tables },
                        createTable: requestNewTable
                    ) { componentActions }
                }
                .transition(still ? AnyTransition.identity : .move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(still ? nil : .easeInOut(duration: 0.18), value: draft.preview)
    }

    @ToolbarContentBuilder private var controls: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarLeading) {
            Button { browse() } label: {
                Label("文档库", systemImage: "sidebar.left")
            }
            .disabled(tools.composing || draft.busy)
            if model.canGoBack {
                Button("后退", systemImage: "chevron.backward") {
                    Task { await model.goBack() }
                }
                .keyboardShortcut("[")
                .disabled(tools.composing || draft.busy || browsing || panel != nil)
            }
            if model.canGoForward {
                Button("前进", systemImage: "chevron.forward") {
                    Task { await model.goForward() }
                }
                .keyboardShortcut("]")
                .disabled(tools.composing || draft.busy || browsing || panel != nil)
            }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            if draft.preview {
                Button("编辑") { draft.preview = false }
                    .font(.body.weight(.semibold))
                    .accessibilityHint("编辑 Markdown 原文")
            }
            Button { model.openNote([:]) } label: {
                Label("新建笔记", systemImage: "square.and.pencil")
            }
            .keyboardShortcut("n")
            .disabled(tools.composing || draft.busy)
            if !draft.needsPassword {
                moreMenu.disabled(tools.composing || draft.busy)
            }
        }
    }

    private func browse(searching: Bool = false) {
        guard !tools.composing, !browsing else { return }
        perform {
            try await draft.flush()
            _ = try draft.hostForSession()
            guard model.presented?.id == pageID, !model.locking, !model.sealedFailure, !model.switching else { return }
            libraryGeneration = model.generation
            model.currentNoteID = draft.id
            if searching { model.showSearch = true }
            else { model.showLibrary = true }
        }
    }

    private var moreMenu: some View {
        Menu {
            Button("搜索笔记", systemImage: "magnifyingglass") { browse(searching: true) }
                .keyboardShortcut("p")
            Button {
                tools.input?.resignFirstResponder()
                draft.preview.toggle()
            } label: {
                Label(draft.preview ? "返回编辑" : "预览", systemImage: draft.preview ? "pencil" : "eye")
            }
            linkAction
            if !draft.preview {
                Menu { componentActions } label: { Label("插入", systemImage: "plus.circle") }
            }
            if draft.password == nil && !draft.record.flag("conflict") {
                Button(action: newChild) { Label("新建子文档", systemImage: "doc.badge.plus") }
                    .disabled(draft.id.isEmpty && !draft.dirty)
            }
            if let parentNote {
                Button { model.openNote(parentNote.object) } label: {
                    Label("打开上级文档", systemImage: "arrow.turn.up.left")
                }
            }
            Section {
                Button(action: openToday) { Label("今日日记", systemImage: "calendar.badge.plus") }
                Button { openCatalog(.calendar) } label: { Label("日历", systemImage: "calendar") }
                Button("日记模板", systemImage: "doc.on.clipboard") { openWritingPanel(.template) }
            }
            Section {
                Button { panel = .details } label: { Label("笔记信息", systemImage: "info.circle") }
                documentAppearance
                Button { panel = .privacy } label: {
                    Label(draft.password == nil ? "单篇加锁" : "管理独立密码", systemImage: "lock")
                }
                Button { perform { try await draft.flush() } } label: {
                    Label("立即保存", systemImage: "checkmark.circle")
                }
                Button { perform { panel = .history(try await draft.history()) } } label: {
                    Label("历史版本", systemImage: "clock.arrow.circlepath")
                }
                .disabled(draft.id.isEmpty && !draft.dirty)
            }
            Button(role: .destructive) { deleting = true } label: {
                Label("移入回收站", systemImage: "trash")
            }
            .disabled(draft.id.isEmpty && !draft.dirty)
        } label: {
            Image(systemName: "ellipsis")
        }.accessibilityLabel("更多操作")
    }

    @ViewBuilder private var linkAction: some View {
        if draft.password == nil, !draft.record.flag("conflict"), !draft.id.isEmpty || draft.dirty {
            Button("双向链接", systemImage: "link") { openWritingPanel(.references) }
        }
    }

    private func openWritingPanel(_ destination: Panel) {
        guard canManageDocument else { return }
        perform {
            try await draft.flush()
            _ = try WritingScope(draft)
            panel = destination
        }
    }

    @ViewBuilder private var documentAppearance: some View {
        Button { if canManageDocument { panel = .icon } } label: {
            Label(draft.fields.icon.isEmpty ? "添加图标" : "更换图标", systemImage: "face.smiling")
        }
        Button { if canManageDocument { draft.fields.favorite.toggle() } } label: {
            Label(draft.fields.favorite ? "取消收藏" : "收藏",
                  systemImage: draft.fields.favorite ? "star.slash" : "star")
        }
    }

    // 将文档操作挂在路径及预览标题上，编辑中的标题依然使用原生文本选区菜单。
    @ViewBuilder private var documentMenu: some View {
        Group {
            Button("重命名", systemImage: "pencil") {
                guard canManageDocument else { return }
                draft.preview = false
                Task { @MainActor in
                    await Task.yield()
                    guard canManageDocument, !draft.preview else { return }
                    naming = true
                }
            }
            documentAppearance
            if draft.password == nil, !draft.record.flag("conflict"), !draft.id.isEmpty || draft.dirty {
                Button("新建子文档", systemImage: "doc.badge.plus", action: newChild)
            }
            linkAction
            Button("笔记信息", systemImage: "info.circle") { if canManageDocument { panel = .details } }
        }
        .disabled(!canManageDocument)
    }

    private var entryAction: some View {
        Button {
            perform {
                try await draft.flush()
                _ = try draft.hostForSession()
                panel = .ledger
            }
        } label: { Label("记一笔", systemImage: "plus.circle") }
    }

    @ViewBuilder private var componentActions: some View {
        Section {
            Button("普通表格", systemImage: "tablecells") { tools.presentTable() }
            Button("新建数据表", systemImage: "plus.square.on.square", action: requestNewTable)
            Button("引用数据表", systemImage: "tablecells.badge.ellipsis") { panel = .tables }
            Button { insert(NoteFields.tableEmbed("ledger")) } label: {
                Label("收支账本", systemImage: "wallet.pass")
            }
            entryAction
        }
        Section {
            Button { insert(TableData.day()) } label: { Label("今天的日期", systemImage: "calendar") }
            Button { panel = .links } label: { Label("引用笔记", systemImage: "doc.on.doc") }
            Button { picking = true } label: { Label("图片或附件", systemImage: "paperclip") }
        }
    }

    private func openCatalog(_ destination: Panel) {
        perform {
            try await draft.flush()
            await model.refresh()
            _ = try draft.hostForSession()
            panel = destination
        }
    }

    private func openToday() {
        perform {
            try await draft.flush()
            await model.refresh()
            _ = try draft.hostForSession()
            let date = TableData.day()
            let result = try await model.object(["op":"today", "date":date])
            _ = try draft.hostForSession()
            let existing = DiaryIndex(result.items("entries")).entries[date]?.max {
                $0.object.string("updatedAt") < $1.object.string("updatedAt")
            }
            model.openNote(existing?.object ?? ["date":date])
        }
    }

    private func newChild() {
        guard canManageDocument else { return }
        perform {
            try await draft.flush()
            await model.refresh()
            _ = try draft.hostForSession()
            guard !draft.id.isEmpty, draft.password == nil else { return }
            model.createChild(of: draft.record)
        }
    }

    private func requestNewTable() {
        guard canManageDocument else { return }
        if draft.password != nil { explainTableProtection = true }
        else { createTable() }
    }

    private func createTable() {
        perform {
            try await draft.flush()
            let table = try await TableData.createNoteTable(model: draft.hostForSession())
            _ = try draft.hostForSession()
            let id = table.string("id")
            guard !id.isEmpty else { throw EditorFailure("未能确认新表格。") }
            insert(NoteFields.tableEmbed(id))
            try await draft.flush()
            _ = try draft.hostForSession()
            panel = .table(id)
        }
    }

    private func openTable(_ id: String) {
        guard !tools.composing else { return }
        perform {
            try await draft.flush()
            _ = try draft.hostForSession()
            panel = .table(id)
        }
    }

    @ViewBuilder private func content(for item: Panel) -> some View {
        switch item {
        case .references, .template:
            WritingPanel(mode: item.id == "references" ? .links : .template, draft: draft) { id, revision in
                panel = nil
                followLink(id, revision: revision)
            }
        case .icon:
            NoteIconPicker(current: draft.fields.icon) { icon in
                guard model.presented?.id == pageID, !model.locking, !model.sealedFailure,
                      (try? draft.hostForSession()) != nil, !draft.needsPassword else { return }
                draft.fields.icon = icon
            }
        case .details: NoteInspector(draft: draft)
                .presentationDetents([.medium, .large]).presentationDragIndicator(.visible)
        case .privacy: NoteLockPanel(draft: draft)
        case .ledger:
            LedgerEntrySheet(date: draft.date, noteID: draft.id.isEmpty ? nil : draft.id, password: draft.password)
        case .calendar:
            NavigationStack {
                DiaryCalendarView().toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button { panel = nil } label: { Label("关闭", systemImage: "xmark") }
                    }
                }
            }
        case .history(let records): NoteHistoryPanel(draft: draft, records: records)
        case .attachment(let asset): AttachmentPanel(asset: asset)
                .presentationDetents([.medium, .large]).presentationDragIndicator(.visible)
        case .links: NoteReferencePanel(items: model.notes, table: false, insert: insert)
        case .tables: NoteReferencePanel(items: model.tables, table: true, insert: insert)
        case .table(let id):
            NavigationStack {
                TableDetailView(tableID: id, followSource: { target in
                    panel = nil
                    followLink(target)
                }).toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("关闭") { panel = nil } }
                }
            }
        }
    }

    private func insert(_ text: String) {
        guard !tools.composing, (try? draft.hostForSession()) != nil else { return }
        guard let view = tools.input, view.isEditable, view.text == draft.fields.body else {
            draft.fields.body += text
            return
        }
        guard view.markedTextRange == nil else { return }
        guard let selection = view.singleSelection,
              let change = MarkdownEdit.plan(.insert(text), in: view.text, range: selection)
        else {
            draft.alert = "请仅选择一处文字或一个插入位置。"
            return
        }
        let updated = (view.text as NSString).replacingCharacters(in: change.range, with: text)
        tools.apply(.insert(text), focus: !draft.busy && panel == nil)
        // 导入文件或关闭选择器时 UIKit 可能延后代理通知。先让同一轮保存读到插入后的正文。
        if draft.fields.body != updated { draft.fields.body = updated }
    }

    private func unlock() {
        guard !passphrase.isEmpty else { return }
        perform {
            defer { passphrase = "" }
            try await draft.unlock(passphrase)
        }
    }

    private func followLink(_ destination: String, revision: String? = nil) {
        perform {
            try await draft.flush()
            let target: String
            if destination.hasPrefix("block:") {
                let block = String(destination.dropFirst(6))
                guard let owner = (draft.record["blockTargets"] as? Object)?[block] as? String else {
                    throw EditorFailure("此段落在导入时未找到对应笔记。")
                }
                target = owner
            } else {
                target = destination
            }
            try await WritingScope(draft).open(target, revision: revision)
        }
    }

    private func perform(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !draft.busy else { return }
        draft.busy = true
        Task {
            defer { draft.busy = false }
            do { try await operation() }
            catch is CancellationError { }
            catch { draft.alert = error.localizedDescription }
        }
    }
}
