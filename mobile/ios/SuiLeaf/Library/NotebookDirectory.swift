import SwiftUI

struct NotebookDirectory: View {
    @EnvironmentObject private var model: SuiModel
    @Binding var path: [String]
    let folders: [NotebookFolder]
    @State private var expanded = false
    @State private var editing = false
    @State private var original: NotebookIdentity?
    @State private var name = ""
    @State private var saving = false
    @State private var failure: String?
    @State private var notice: String?
    @FocusState private var focused: Bool

    private var visibleFolders: [NotebookFolder] {
        if expanded || folders.count <= 3 || original != nil { return folders }
        return Array(folders.prefix(2))
    }

    var body: some View {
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
                        Button { expanded.toggle() } label: {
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
                    row(folder)
                }
            }
            if let notice {
                Label(notice, systemImage: "info.circle")
                    .foregroundStyle(.secondary).font(.footnote)
            }
        }
        .listRowBackground(Color.surface)
        .onChange(of: path) { _, _ in
            reset()
            expanded = false
            notice = nil
        }
    }

    private func row(_ folder: NotebookFolder) -> some View {
        HStack(spacing: 8) {
            Button { path.append(folder.name) } label: {
                HStack(spacing: 10) {
                    Image(systemName: folder.isNotebook ? "book.closed" : "folder")
                        .foregroundStyle(Color.pine).frame(width: 26)
                        .accessibilityLabel(folder.isNotebook ? "笔记本" : "文件夹")
                    Text(verbatim: folder.name).foregroundStyle(Color.ink).lineLimit(2)
                    Spacer(minLength: 0)
                    Text("\(folder.count)").font(.subheadline.monospacedDigit())
                        .foregroundStyle(.secondary).accessibilityLabel("\(folder.count) 篇")
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                        .foregroundStyle(.tertiary).accessibilityHidden(true)
                }.frame(minHeight: 34).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if let identity = folder.identity {
                Button { begin(identity) } label: {
                    Image(systemName: "pencil").frame(minWidth: 36, minHeight: 36)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("重命名笔记本 \(folder.name)")
                .buttonStyle(.borderless)
            }
        }
        .privacySensitive()
        .disabled(editing)
    }

    private var nameField: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Image(systemName: "book.closed").foregroundStyle(Color.pine)
                TextField("笔记本名称", text: $name)
                    .focused($focused)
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
            .disabled(saving)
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
        guard !saving, model.unlocked, !model.locking, !model.sealedFailure else { return }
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
                guard model.unlocked, !model.locking, !model.sealedFailure,
                      epoch == model.sessionEpoch, path == parent else { return }
                let request = try NotebookIndex.request(draft, parent: parent, source: source,
                                                        notes: model.notes, notebooks: model.notebooks)
                let saved = try await model.object(request)
                await model.refresh()
                guard model.unlocked, !model.locking, !model.sealedFailure,
                      epoch == model.sessionEpoch, path == parent else { return }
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
                guard model.unlocked, epoch == model.sessionEpoch, path == parent else { return }
                failure = error.localizedDescription
                focused = true
            }
        }
    }
}
