import SwiftUI

struct NoteLockPanel: View {
    @ObservedObject var draft: NoteDraft
    @Environment(\.dismiss) private var dismiss
    @State private var password = ""
    @State private var repeated = ""
    @State private var removing = false
    @State private var failure: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField("至少 8 个字符", text: $password)
                        .textContentType(.newPassword)
                    SecureField("再次输入独立密码", text: $repeated)
                        .textContentType(.newPassword)
                } header: {
                    Label("独立密码", systemImage: "lock").foregroundStyle(Color.pine)
                } footer: {
                    Text("此密码只保护本篇，子文档需分别加锁。库恢复码无法恢复独立密码。加锁前的导出副本及其他设备上的旧数据可能仍可读取。")
                }
                .listRowBackground(Color.surface)
                Section {
                    Button {
                        apply(password)
                    } label: {
                        Text(draft.password == nil ? "设置独立密码" : "更换独立密码")
                            .font(.headline).frame(maxWidth: .infinity).padding(.vertical, 4)
                    }
                    .leafGlassAction(prominent: true)
                    .controlSize(.large)
                    .disabled(password.count < 8 || password != repeated)
                    .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
                if draft.password != nil {
                    Section {
                        Button(role: .destructive) { removing = true } label: {
                            Label("解除单篇加锁", systemImage: "lock.open")
                        }
                    } footer: {
                        Text("解除后，解锁笔记库即可读取本篇及受同一密码保护的关联内容。")
                    }
                }
                if busy { ProgressView() }
                if let failure { Text(failure).foregroundStyle(.red) }
            }
            .scrollContentBackground(.hidden)
            .background(Color.paper)
            .navigationTitle("单篇加锁")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("取消", systemImage: "xmark") }
                }
            }
            .disabled(busy)
            .interactiveDismissDisabled(busy)
            .confirmationDialog("确认解除独立密码？", isPresented: $removing, titleVisibility: .visible) {
                Button("解除单篇加锁", role: .destructive) { apply(nil) }
            }
        }
    }

    private func apply(_ next: String?) {
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await draft.protect(next)
                password = ""
                repeated = ""
                dismiss()
            } catch { failure = error.localizedDescription }
        }
    }
}

struct NoteHistoryPanel: View {
    @ObservedObject var draft: NoteDraft
    @Environment(\.dismiss) private var dismiss
    let records: [Object]
    @State private var target: String?
    @State private var busy = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            List {
                if let failure { Text(failure).foregroundStyle(.red) }
                if busy { ProgressView() }
                ForEach(records.indices, id: \.self) { index in
                    let item = records[index]
                    let revision = item.string("rev")
                    DisclosureGroup {
                        Text(verbatim: item.string("body"))
                            .font(.callout).lineSpacing(5).textSelection(.enabled)
                            .padding(.vertical, 8)
                        if revision != draft.rev {
                            Button { target = revision } label: {
                                Label("恢复到此版本", systemImage: "arrow.counterclockwise")
                            }
                            .leafGlassAction().padding(.vertical, 5)
                        }
                    } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(verbatim: item.string("title").isEmpty ? "未命名" : item.string("title"))
                                .font(.headline).foregroundStyle(Color.ink)
                            HStack(spacing: 8) {
                                Text(verbatim: EditorTimestamp.display(item.string("updatedAt")))
                                if revision == draft.rev {
                                    Text("当前").bold().foregroundStyle(Color.pine)
                                }
                            }
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                        }.padding(.vertical, 5)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.paper)
            .overlay { if records.isEmpty { ContentUnavailableView("暂无可用版本", systemImage: "clock") } }
            .navigationTitle("历史版本")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭", systemImage: "xmark") }
                }
            }
            .disabled(busy)
            .interactiveDismissDisabled(busy)
            .confirmationDialog(
                "恢复后仍保留当前内容的历史记录。",
                isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }),
                titleVisibility: .visible,
                presenting: target
            ) { revision in
                Button("恢复版本") {
                    busy = true
                    Task {
                        defer { busy = false }
                        do {
                            try await draft.restore(revision)
                            dismiss()
                        } catch { failure = error.localizedDescription }
                    }
                }
            }
        }
    }
}

struct NoteInspector: View {
    @ObservedObject var draft: NoteDraft
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                if !draft.date.isEmpty {
                    LabeledContent {
                        Text(verbatim: draft.date).monospacedDigit()
                    } label: {
                        Label("日记日期", systemImage: "calendar")
                    }
                    .listRowBackground(Color.surface)
                }
                Section("归档") {
                    HStack {
                        Image(systemName: "folder").foregroundStyle(Color.pine)
                        if !draft.parentID.isEmpty || draft.creatingDiary {
                            let path = draft.creatingDiary ? "日记" : draft.fields.path
                            Text(verbatim: path.isEmpty ? "文档根目录" : path)
                                .lineLimit(2).foregroundStyle(.secondary)
                                .accessibilityLabel("笔记本，\(path.isEmpty ? "文档根目录" : path)")
                        } else {
                            TextField("笔记本/目录", text: $draft.fields.path)
                        }
                    }
                    HStack {
                        Image(systemName: "tag").foregroundStyle(Color.pine)
                        TextField("多个标签用逗号分隔", text: $draft.fields.tags)
                    }
                    Toggle(isOn: $draft.fields.favorite) {
                        Label("收藏", systemImage: draft.fields.favorite ? "star.fill" : "star")
                    }
                }
                .listRowBackground(Color.surface)
                Section {
                    LabeledContent("正文字数", value: "\(draft.fields.body.count)")
                    LabeledContent("段落", value: "\(draft.fields.body.split(whereSeparator: \.isNewline).count)")
                    if let path = draft.record["updatedAt"] as? String {
                        LabeledContent("上次修改", value: EditorTimestamp.display(path))
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.paper)
            .navigationTitle("笔记信息")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button { dismiss() } label: { Label("完成", systemImage: "checkmark") }
                }
            }
        }
    }
}

struct NoteReferencePanel: View {
    let items: [Object]
    let table: Bool
    let insert: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var filter = ""

    private var shown: [Object] {
        items.filter {
            !$0.flag("locked") && !$0.flag("deleted")
                && (filter.isEmpty || title($0).localizedCaseInsensitiveContains(filter))
        }
    }

    private func title(_ item: Object) -> String {
        if table { return TableData.title(item) }
        for key in ["title", "date", "id"] {
            let value = item.string(key)
            if !value.isEmpty { return value }
        }
        return "未命名"
    }

    var body: some View {
        NavigationStack {
            List {
                if table {
                    Text("表格可在笔记里打开，也能从文档库单独访问。").font(.footnote).foregroundStyle(.secondary)
                }
                let available = shown
                ForEach(available.indices, id: \.self) { index in
                    let item = available[index]
                    let id = item.string("id")
                    let label = title(item)
                    Button {
                        let markdown = table ? NoteFields.tableEmbed(id)
                            : "[[\(id)|\(IncomingAsset.label(label))]]"
                        insert(markdown)
                        dismiss()
                    } label: {
                        HStack(spacing: 14) {
                            Image(systemName: table ? "tablecells" : "doc.text")
                                .frame(width: 22)
                            Text(verbatim: label).lineLimit(2).foregroundStyle(Color.ink)
                            Spacer()
                            Image(systemName: "plus").imageScale(.small)
                        }
                        .padding(.vertical, 6)
                        .contentShape(Rectangle())
                    }
                }
                if available.isEmpty { Text("没有可引用的记录").foregroundStyle(.secondary) }
            }
            .scrollContentBackground(.hidden)
            .background(Color.paper)
            .searchable(text: $filter, prompt: "筛选标题")
            .navigationTitle(table ? "插入数据表" : "引用笔记")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("取消", systemImage: "xmark") }
                }
            }
        }
    }
}

private enum EditorTimestamp {
    static func display(_ raw: String) -> String {
        let exact = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
        let parsed = (try? exact.parse(raw)) ?? (try? Date.ISO8601FormatStyle().parse(raw))
        return parsed?.formatted(date: .abbreviated, time: .shortened) ?? String(raw.prefix(19))
    }
}
