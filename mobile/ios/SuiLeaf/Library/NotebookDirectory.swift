import SwiftUI

struct NotebookDirectory: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.accessibilityReduceMotion) private var still
    @Binding var path: [String]
    let folders: [NotebookFolder]
    let arrange: (TreeAction) -> Void
    @State private var expanded = false
    @State private var editing = false
    @State private var original: NotebookIdentity?
    @State private var name = ""
    @State private var saving = false
    @State private var failure: String?
    @State private var notice: String?
    @State private var iconTarget: NotebookIconTarget?
    @FocusState private var focused: Bool

    private var canEdit: Bool {
        model.unlocked && !model.locking && !model.sealedFailure && !model.switching
    }

    private var visibleFolders: [NotebookFolder] {
        if expanded || folders.count <= 3 || original != nil { return folders }
        return Array(folders.prefix(2))
    }

    var body: some View {
        let list = TreeList(items: visibleFolders.map { TreeItem(folder: $0, parent: path) }, send: arrange)
        Section {
            if editing && (original == nil || !folders.contains(where: { $0.identity == original })) {
                nameField
            } else if !editing {
                HStack(spacing: 10) {
                    Button { begin(nil) } label: {
                        Label("新建笔记本", systemImage: "plus")
                            .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    if folders.count > 3 {
                        Button {
                            withAnimation(still ? nil : LeafMotion.selection) { expanded.toggle() }
                        } label: {
                            HStack(spacing: 6) {
                                Text(expanded ? "收起" : "全部 \(folders.count)")
                                Image(systemName: expanded ? "chevron.up" : "chevron.down")
                                    .font(.caption)
                            }
                            .font(.subheadline).frame(minHeight: 32)
                        }
                        .accessibilityLabel(expanded ? "收起目录" : "展开全部目录")
                    }
                }
                .buttonStyle(.borderless)
            }
            ForEach(visibleFolders) { folder in
                if let original, folder.identity == original {
                    nameField
                } else {
                    row(folder, list: list)
                        .moveDisabled(editing || folder.identity == nil)
                }
            }
            .onMove(perform: editing ? nil : list.drag)
            if let notice {
                Label(notice, systemImage: "info.circle")
                    .foregroundStyle(.secondary).font(.footnote)
            }
        }
        .listRowBackground(Color.surface)
        .disabled(!canEdit || saving)
        .sheet(item: $iconTarget) { target in
            NoteIconPicker(current: target.folder.identity?.icon ?? "", title: "笔记本图标") { icon in
                changeIcon(icon, target: target)
            }.leafAppearance(model.appearance)
        }
        .onChange(of: path) { _, _ in
            reset()
            iconTarget = nil
            expanded = false
            notice = nil
        }
    }

    private func row(_ folder: NotebookFolder, list: TreeList) -> some View {
        let target = path + [folder.name]
        let compose = {
            guard current(folder, at: target) else { return }
            model.openNote(["path": target.joined(separator: "/")])
        }
        let rename = {
            guard let identity = folder.identity, current(folder, at: target) else { return }
            begin(identity)
        }
        let pick = {
            guard current(folder, at: target) else { return }
            iconTarget = NotebookIconTarget(path: target, folder: folder, epoch: model.sessionEpoch,
                                            vaultID: model.status.string("vaultId"))
        }
        return HStack(spacing: 4) {
            Button(action: pick) {
                Group {
                    if let icon = folder.identity?.icon { Text(verbatim: icon) }
                    else { Image(systemName: folder.isNotebook ? "book.closed" : "folder") }
                }
                .foregroundStyle(Color.pine)
                .frame(width: 40, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(LeafPressStyle())
            .accessibilityLabel("设置\(folder.name)的图标")
            .disabled(!folder.allowsIcon)
            .accessibilityHidden(!folder.allowsIcon)
            Button {
                // 同路径的多条笔记本记录仍可浏览，写操作要求目标唯一。
                guard canEdit, !editing, !saving, path + [folder.name] == target,
                      NotebookIndex.contains(target, notes: model.notes, notebooks: model.notebooks)
                else { return }
                path = target
            } label: {
                HStack(spacing: 10) {
                    Text(verbatim: folder.name).foregroundStyle(Color.ink).lineLimit(2)
                    Spacer(minLength: 0)
                    Text("\(folder.count)").font(.subheadline.monospacedDigit())
                        .foregroundStyle(.secondary).accessibilityLabel("\(folder.count) 篇")
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                        .foregroundStyle(.tertiary).accessibilityHidden(true)
                }.frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(LeafPressStyle(row: true))
            .accessibilityActions {
                if folder.identity != nil {
                    Button("重命名笔记本", action: rename)
                }
            }
            .contextMenu {
                Button("新建笔记", systemImage: "square.and.pencil", action: compose)
                    .disabled(folder.isNotebook && folder.identity == nil)
                if folder.allowsIcon {
                    Button("更换图标", systemImage: "face.smiling", action: pick)
                }
                if folder.identity != nil {
                    Button("重命名笔记本", systemImage: "pencil", action: rename)
                }
                TreeMenu(list: list, item: TreeItem(folder: folder, parent: path))
            }
            Button(action: compose) {
                Image(systemName: "plus").frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(LeafPressStyle())
            .foregroundStyle(Color.pine)
            .accessibilityLabel("在\(folder.name)中新建笔记")
            .disabled(folder.isNotebook && folder.identity == nil)
        }
        .swipeActions(allowsFullSwipe: false) {
            if folder.identity != nil {
                Button("重命名", systemImage: "pencil", action: rename).tint(Color.pine)
            }
        }
        .privacySensitive()
        .disabled(editing)
    }

    private func changeIcon(_ icon: String, target: NotebookIconTarget) {
        guard (target.folder.identity?.icon ?? "") != icon, target.epoch == model.sessionEpoch,
              target.vaultID == model.status.string("vaultId"),
              current(target.folder, at: target.path) else { return }
        saving = true
        notice = nil
        Task { @MainActor in
            defer { saving = false }
            guard canEdit, target.epoch == model.sessionEpoch,
                  target.vaultID == model.status.string("vaultId"),
                  path == Array(target.path.dropLast()) else { return }
            do {
                let request = try target.request(icon, notes: model.notes, notebooks: model.notebooks)
                let saved = try await model.object(request)
                guard canEdit, target.epoch == model.sessionEpoch else { return }
                await model.refresh()
                guard canEdit, target.epoch == model.sessionEpoch else { return }
                guard let identity = NotebookIdentity(saved), identity.path == target.path,
                      (identity.icon ?? "") == icon,
                      model.notebooks.contains(where: { NotebookIdentity($0) == identity }) else {
                    notice = "目录有变化，请下拉刷新后查看图标。"
                    return
                }
            } catch is CancellationError {
                return
            } catch {
                guard canEdit, target.epoch == model.sessionEpoch else { return }
                notice = error.localizedDescription
            }
        }
    }

    // 长按菜单显示期间，同步可能已替换同名笔记本或撤销读取权限。
    private func current(_ folder: NotebookFolder, at target: [String]) -> Bool {
        guard canEdit, !editing, !saving, path + [folder.name] == target else { return false }
        let matches = model.notebooks.filter { NotebookIndex.notebookPath($0) == target }
        let exists = NotebookIndex.contains(target, notes: model.notes, notebooks: model.notebooks)
        let same = folder.isNotebook
            ? folder.identity != nil && matches.count == 1 && matches.first.flatMap(NotebookIdentity.init) == folder.identity
            : matches.isEmpty
        guard exists && same else {
            notice = "目录有变化，请刷新后重试。"
            return false
        }
        return true
    }

    @ViewBuilder private var input: some View {
        if #available(iOS 18, *) {
            NotebookNameInput(name: $name, original: original?.path.last, focus: $focused)
        } else {
            TextField("笔记本名称", text: $name).focused($focused)
        }
    }

    private var nameField: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Image(systemName: "book.closed").foregroundStyle(Color.pine)
                input
                    .submitLabel(.done)
                    .onSubmit { save() }
                    .onAppear { focused = true }
                    .onChange(of: name) { _, _ in failure = nil }
                if saving {
                    ProgressView()
                } else {
                    Button(action: reset) {
                        Image(systemName: "xmark").frame(width: 36, height: 40)
                    }.accessibilityLabel("取消").foregroundStyle(.secondary)
                    Button(action: save) {
                        Image(systemName: "checkmark").frame(width: 36, height: 40)
                    }.accessibilityLabel(original == nil ? "创建笔记本" : "保存新名称")
                }
            }
            .buttonStyle(.borderless)
            if let failure {
                Text(failure).font(.footnote).foregroundStyle(.red)
            } else if original != nil {
                Text("独立加锁、有冲突及已删除的内容将保留原路径。")
                    .foregroundStyle(.secondary).font(.footnote)
            }
        }
        .privacySensitive()
    }

    private func begin(_ source: NotebookIdentity?) {
        guard canEdit, !editing, !saving else { return }
        original = source
        name = source?.path.last ?? ""
        editing = true
        notice = nil
    }

    private func reset() {
        focused = false
        editing = false
        original = nil
        name = ""
        failure = nil
    }

    private func save() {
        guard canEdit, editing, !saving else { return }
        if let original, name.trimmingCharacters(in: .whitespacesAndNewlines) == original.path.last {
            reset()
            return
        }
        let parent = path
        let source = original
        let epoch = model.sessionEpoch
        let draft = name
        failure = nil
        saving = true
        Task { @MainActor in
            defer { saving = false }
            do {
                if source != nil { try await model.flush?() }
                guard canEdit, editing, epoch == model.sessionEpoch, path == parent else { return }
                let request = try NotebookIndex.request(draft, parent: parent, source: source,
                                                        notes: model.notes, notebooks: model.notebooks)
                let saved = try await model.object(request)
                await model.refresh()
                guard canEdit, editing, epoch == model.sessionEpoch, path == parent else { return }
                reset()
                guard let result = NotebookIdentity(saved),
                      result.path.joined(separator: "/") == request.string(source == nil ? "path" : "newPath"),
                      model.notebooks.contains(where: { NotebookIdentity($0) == result }) else {
                    notice = "已保存，目录有变化，请下拉刷新后查看。"
                    return
                }
                if source == nil { path = result.path }
                else { notice = NotebookIndex.skippedMessage(saved) }
            } catch is CancellationError {
                return
            } catch {
                guard canEdit, editing, epoch == model.sessionEpoch, path == parent else { return }
                failure = error.localizedDescription
                focused = true
            }
        }
    }
}

@available(iOS 18, *)
private struct NotebookNameInput: View {
    @Binding var name: String
    let original: String?
    let focus: FocusState<Bool>.Binding
    @State private var selection: TextSelection?
    @State private var selectedOnce = false

    var body: some View {
        TextField("笔记本名称", text: $name, selection: $selection)
            .focused(focus)
            .onChange(of: focus.wrappedValue, initial: true) { _, active in
                guard active, !selectedOnce, name == original, !name.isEmpty else { return }
                selectedOnce = true
                selection = TextSelection(range: name.startIndex..<name.endIndex)
            }
    }
}
