import SwiftUI

struct LinkLabel: View {
    let row: Object

    var body: some View {
        let note = LibraryNote(row)
        let create = row.flag("create")
        HStack(spacing: 10) {
            Group {
                if create { Image(systemName: "calendar.badge.plus") }
                else if let icon = note.icon { Text(verbatim: icon) }
                else { Image(systemName: note.date.isEmpty ? "doc.text" : "calendar") }
            }
            .foregroundStyle(Color.pine).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: create ? "新建 \(note.date) 日记" : note.title)
                    .font(.body.weight(.medium)).foregroundStyle(Color.ink)
                let path = [note.path, note.date].filter { !$0.isEmpty && $0 != note.title }.joined(separator: " · ")
                if !create && !path.isEmpty {
                    Text(verbatim: path).font(.footnote).foregroundStyle(Color.ink.opacity(0.76))
                }
            }
            .lineLimit(1).truncationMode(.middle)
        }
        .accessibilityElement(children: .combine)
    }
}

@MainActor
struct WritingPanel: View {
    enum Mode { case links, template }
    let mode: Mode
    @ObservedObject var draft: NoteDraft
    let follow: (String, String) -> Void
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @State private var result: Object?
    @State private var problem: String?
    @State private var changing = false

    var body: some View {
        NavigationStack {
            Group {
                if let problem {
                    ContentUnavailableView {
                        Label("无法读取笔记", systemImage: "exclamationmark.triangle")
                    } description: { Text(problem) } actions: {
                        Button("重试") { Task { await read() } }
                    }
                } else if let result {
                    switch mode {
                    case .links: references(result)
                    case .template: template(result)
                    }
                } else {
                    ProgressView()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.paper)
            .navigationTitle(mode == .links ? "双向链接" : "日记模板")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭", systemImage: "xmark") }
                        .keyboardShortcut(.cancelAction)
                }
                if changing {
                    ToolbarItem(placement: .topBarTrailing) { ProgressView() }
                }
            }
            .task(id: model.generation) { await read() }
            .disabled(changing || !model.unlocked || model.locking || model.sealedFailure)
        }
        .interactiveDismissDisabled(changing)
        .tint(.pine)
        .privacySensitive()
        .presentationDetents(mode == .links ? [.large] : [.medium, .large])
        .presentationDragIndicator(.visible)
    }

    @ViewBuilder private func references(_ result: Object) -> some View {
        let incoming = result.items("incoming")
        let outgoing = result.items("outgoing")
        if incoming.isEmpty && outgoing.isEmpty {
            ContentUnavailableView {
                Label("还没有链接", systemImage: "link")
            } description: {
                Text("在正文输入 [[ 选择笔记，或试试 [[昨天。")
            }
        } else {
            List {
                linkSection("引用我的笔记", rows: incoming)
                linkSection("我引用的笔记", rows: outgoing)
            }
            .scrollContentBackground(.hidden)
        }
    }

    @ViewBuilder private func linkSection(_ title: String, rows: [Object]) -> some View {
        if !rows.isEmpty {
            Section {
                ForEach(rows.indices, id: \.self) { index in
                    let entry = rows[index]
                    Button {
                        follow(entry.string("id"), entry.string("rev"))
                    } label: {
                        HStack {
                            LinkLabel(row: entry)
                            Spacer()
                            Image(systemName: "chevron.right").imageScale(.small).foregroundStyle(Color.ink.opacity(0.66))
                        }
                        .frame(minHeight: 42).contentShape(Rectangle())
                    }
                    .listRowBackground(Color.surface)
                }
            } header: { Text("\(title) · \(rows.count)") }
        }
    }

    private func template(_ previous: Object) -> some View {
        let id = previous.string("id")
        return Form {
            Section {
                LabeledContent("当前模板") {
                    Text(verbatim: id.isEmpty ? "未设置" : LibraryNote(previous).title)
                        .lineLimit(2).foregroundStyle(Color.ink.opacity(0.8))
                }
                if id != draft.id, !draft.id.isEmpty, draft.password == nil, !draft.record.flag("conflict") {
                    Button { change(previous: previous, useCurrent: true) } label: {
                        Label("使用这篇笔记", systemImage: "doc.badge.plus")
                    }
                }
                if !id.isEmpty {
                    Button("停用模板", role: .destructive) { change(previous: previous, useCurrent: false) }
                }
            } footer: {
                Text("模板仅在这台设备生效。打开一篇未加锁、不含附件或数据表的笔记，再选「使用这篇笔记」。每日首篇日记会带入模板正文，并将 {{date}} 和 {{weekday}} 换成日期和星期。")
                    .foregroundStyle(Color.ink.opacity(0.76))
            }
            .listRowBackground(Color.surface)
        }
        .scrollContentBackground(.hidden)
    }

    private func read() async {
        guard !changing else { return }
        problem = nil
        result = nil
        do {
            let scope = try WritingScope(draft)
            switch mode {
            case .links: result = try await scope.links()
            case .template: result = try await scope.dailyTemplate()
            }
        } catch is CancellationError {
        } catch { problem = error.localizedDescription }
    }

    private func change(previous: Object, useCurrent: Bool) {
        guard !changing else { return }
        changing = true
        Task {
            defer { changing = false }
            do {
                try await WritingScope(draft).changeTemplate(previous: previous, useCurrent: useCurrent)
                dismiss()
            } catch is CancellationError {
            } catch { problem = error.localizedDescription }
        }
    }
}
