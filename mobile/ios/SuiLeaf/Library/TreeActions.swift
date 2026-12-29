import SwiftUI

struct TreeMenu: View {
    let list: TreeList
    let item: TreeItem?

    var body: some View {
        if let item {
            Section {
                if item.movable {
                    Button("移动到…", systemImage: "folder") { list.send(.choose(item)) }
                    Menu("调整顺序", systemImage: "arrow.up.arrow.down") {
                        if let up = list.step(item, up: true) {
                            Button("上移", systemImage: "arrow.up") { list.send(up) }
                        }
                        if let down = list.step(item, up: false) {
                            Button("下移", systemImage: "arrow.down") { list.send(down) }
                        }
                        Button("恢复同级默认排序", systemImage: "arrow.counterclockwise") {
                            list.send(.move(item, .root, "reset"))
                        }
                    }
                }
                Button("移入回收站…", systemImage: "trash", role: .destructive) { list.send(.trash(item)) }
            }
        }
    }
}

@MainActor
final class TreeChanges: ObservableObject {
    @Published var picker: TreePicker?
    @Published var plan: TreeTrashPlan?
    @Published var notice: String?
    @Published private(set) var busy = false

    func receive(_ action: TreeAction, session: TreeSession, model: SuiModel) {
        guard !busy, session == TreeSession(model: model) else {
            notice = "目录已更新，请重新选择。"
            return
        }
        switch action {
        case .choose(let source):
            picker = TreePicker(source: source, session: session, notes: model.notes, notebooks: model.notebooks,
                                bookOrder: model.bookOrder)
        case .move(let source, let target, let position):
            perform(model) {
                self.notice = try await model.moveTree(source, to: target, position: position, session: session)
            }
        case .trash(let item):
            perform(model) { self.plan = try await model.trashPlan(item, session: session) }
        }
    }

    func confirm(_ plan: TreeTrashPlan, model: SuiModel) {
        perform(model) { self.notice = try await model.trashTree(plan) }
    }

    private func perform(_ model: SuiModel, operation: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        let epoch = model.sessionEpoch
        Task { @MainActor in
            defer { busy = false }
            do { try await operation() }
            catch is CancellationError { return }
            catch {
                guard model.unlocked, !model.locking, model.sessionEpoch == epoch else { return }
                notice = error.localizedDescription
                await model.refresh()
            }
        }
    }
}

struct TreeDialogs: ViewModifier {
    @EnvironmentObject private var model: SuiModel
    @ObservedObject var changes: TreeChanges

    func body(content: Content) -> some View {
        content
            .disabled(changes.busy)
            .sheet(item: $changes.picker) { picker in
                TreeDestinationSheet(picker: picker) { selection in
                    changes.picker = nil
                    changes.receive(.move(picker.source, selection, "inside"), session: picker.session, model: model)
                }.leafAppearance(model.appearance)
            }
            .alert("移入回收站？", isPresented: Binding(get: { changes.plan != nil },
                                                   set: { if !$0 { changes.plan = nil } }),
                   presenting: changes.plan) { plan in
                Button("取消", role: .cancel) {}
                Button("移入回收站", role: .destructive) { changes.confirm(plan, model: model) }
            } message: { plan in Text(verbatim: plan.message) }
            .alert("文档目录", isPresented: Binding(get: { changes.notice != nil },
                                              set: { if !$0 { changes.notice = nil } })) {
                Button("知道了") {}
            } message: { Text(verbatim: changes.notice ?? "") }
    }
}

private struct TreeDestinationSheet: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    let picker: TreePicker
    let select: (TreeItem) -> Void

    var body: some View {
        let books = picker.books.filter { $0.matches(query) }
        let pages = picker.pages.filter { $0.matches(query) }
        let root = picker.source.accepts(.root) && (query.isEmpty || "根目录".localizedStandardContains(query))
        NavigationStack {
            List {
                if root {
                    Button("根目录", systemImage: "tray") { select(.root) }
                }
                if !books.isEmpty {
                    Section("笔记本") { rows(books, icon: "book.closed") }
                }
                if !pages.isEmpty {
                    Section("笔记") { rows(pages, icon: "doc.text") }
                }
                if !root && books.isEmpty && pages.isEmpty {
                    ContentUnavailableView("没有可用的位置", systemImage: "folder")
                }
            }
            .privacySensitive()
            .searchable(text: $query, prompt: "搜索目标位置")
            .navigationTitle("移动到")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
            }
            .onChange(of: model.generation) { _, _ in dismiss() }
        }
        .tint(Color.pine)
    }

    private func rows(_ choices: [TreePicker.Choice], icon: String) -> some View {
        ForEach(choices, id: \.item) { choice in
            Button { select(choice.item) } label: {
                Label {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: choice.title).lineLimit(2).foregroundStyle(Color.ink)
                        if !choice.subtitle.isEmpty {
                            Text(verbatim: choice.subtitle).font(.caption).foregroundStyle(.secondary)
                                .lineLimit(2).truncationMode(.middle)
                        }
                    }
                } icon: { Image(systemName: icon) }
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
        }
    }
}
