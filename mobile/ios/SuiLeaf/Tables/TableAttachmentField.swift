import SwiftUI
import UniformTypeIdentifiers

private struct TableAsset: Identifiable {
    let record: Object
    var id: String { record.string("id") }
}

struct TableAttachmentField: View {
    @EnvironmentObject private var model: SuiModel
    @Binding var values: Any?
    let password: String?
    @Binding var busy: Bool
    @State private var picker = false
    @State private var selected: TableAsset?
    @State private var issue: String?
    @State private var epoch: Int?

    private var items: [Any] {
        if let array = values as? [Any] { return array }
        if let values, !(values is NSNull), !TableData.display(values).isEmpty { return [values] }
        return []
    }

    var body: some View {
        let attachments = items
        ForEach(attachments.indices, id: \.self) { index in
            let item = attachments[index]
            HStack {
                if let text = item as? String, let id = Self.assetID(text) {
                    Button("查看附件 \(index + 1)", systemImage: "doc") { show(id) }
                        .buttonStyle(.borderless)
                } else {
                    Text(verbatim: TableData.display(item)).lineLimit(2)
                }
                Spacer()
                Button("移除关联", systemImage: "minus.circle", role: .destructive) {
                    var next = attachments
                    next.remove(at: index)
                    values = next
                }.labelStyle(.iconOnly).buttonStyle(.borderless)
            }
        }
        Button("导入附件并关联", systemImage: "paperclip") {
            epoch = model.sessionEpoch
            picker = true
        }.buttonStyle(.borderless)
        .fileImporter(isPresented: $picker, allowedContentTypes: [.data]) { result in
            guard case let .success(url) = result, let epoch else { return }
            add(url, epoch: epoch)
        }
        .sheet(item: $selected) { AttachmentPanel(asset: $0.record) }
        Text("选定文件后会立即导入资料库，取消编辑时仍保留文件。")
            .font(.caption).foregroundStyle(.secondary)
        if let issue { Text(issue).font(.footnote).foregroundStyle(.red) }
    }

    nonisolated static func assetID(_ text: String) -> String? {
        guard text.hasPrefix("asset://") else { return nil }
        let id = String(text.dropFirst("asset://".count))
        let allowed = id.utf8.allSatisfy { byte in
            (48...57).contains(byte) || (65...90).contains(byte) || (97...122).contains(byte)
                || byte == 45 || byte == 95
        }
        return allowed && (1...128).contains(id.utf8.count) ? id : nil
    }

    private func show(_ id: String) {
        guard !busy else { return }
        busy = true
        issue = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                var request: Object = ["op": "get", "id": id]
                request["password"] = password
                let asset = try await model.object(request)
                guard asset.string("id") == id, asset.string("kind") == "asset",
                      !asset.flag("deleted"), !asset.flag("conflict") else { throw TableData.Problem.changed }
                selected = TableAsset(record: asset)
            } catch { issue = error.localizedDescription }
        }
    }

    private func add(_ url: URL, epoch: Int) {
        guard !busy, epoch == model.sessionEpoch else { return }
        busy = true
        issue = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                let file = try await IncomingAsset.read(url)
                guard epoch == model.sessionEpoch, model.unlocked, !model.locking else { throw CancellationError() }
                var request: Object = ["op": "save", "kind": "asset", "data": file.fields]
                request["password"] = password
                let saved = try await model.object(request)
                guard !saved.string("id").isEmpty, saved.string("kind") == "asset" else {
                    throw TableData.Problem.changed
                }
                values = items + ["asset://" + saved.string("id")]
            } catch { issue = error.localizedDescription }
        }
    }
}
