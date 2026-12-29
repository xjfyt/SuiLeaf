import SwiftUI
import UniformTypeIdentifiers

struct TableCSV: FileDocument {
    static let readableContentTypes = [UTType.commaSeparatedText]
    let text: String
    init(text: String) { self.text = text }
    init(configuration: ReadConfiguration) throws {
        guard let data = configuration.file.regularFileContents,
              let content = String(data: data, encoding: .utf8) else { throw TableData.Problem.invalidFile }
        text = content
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }

    static func read(_ url: URL) async throws -> String {
        let file = try await IncomingAsset.read(url)
        guard let text = String(data: file.bytes, encoding: .utf8) else {
            throw TableData.Problem.invalidFile
        }
        return text
    }
}

struct TableImportSheet: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    let open: (String) -> Void
    @State private var title = ""
    @State private var text = ""
    @State private var choosing = false
    @State private var busy = false
    @State private var preview: String?
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Image(systemName: "tablecells").foregroundStyle(Color.pine)
                        TextField("表名", text: $title)
                    }
                    Button("选择文件", systemImage: "folder") { choosing = true }
                }.listRowBackground(Color.surface)
                Section {
                    TextEditor(text: $text).font(.system(.body, design: .monospaced)).frame(minHeight: 168)
                        .autocorrectionDisabled().textInputAutocapitalization(.never)
                        .accessibilityLabel("待导入的数据")
                        .onChange(of: text) { _, _ in preview = nil; failure = nil }
                } header: { Text("表格内容") } footer: {
                    Text("选取 UTF-8 文件或粘贴电子表格区域。第一行为列名，导入后可逐列选择类型。")
                }
                .listRowBackground(Color.surface)
                if let failure { Text(failure).foregroundStyle(.red) }
                if let preview {
                    Text(preview)
                    Button("导入为表格笔记", systemImage: "square.and.arrow.down") { submit(importing: true) }
                        .leafGlassAction(prominent: true)
                        .listRowBackground(Color.clear)
                        .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                } else {
                    Button("预览表格", systemImage: "eye") { submit(importing: false) }
                        .leafGlassAction().disabled(text.isEmpty)
                        .listRowBackground(Color.clear)
                }
                if busy { ProgressView() }
            }
            .scrollDismissesKeyboard(.interactively)
            .scrollContentBackground(.hidden).background(Color.paper)
            .navigationTitle("导入表格笔记").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } } }
            .disabled(busy)
            .interactiveDismissDisabled(busy)
            .fileImporter(isPresented: $choosing, allowedContentTypes: [
                .commaSeparatedText, .tabSeparatedText, .plainText
            ]) { selected in
                busy = true
                Task { @MainActor in
                    defer { busy = false }
                    do {
                        let url = try selected.get()
                        text = try await TableCSV.read(url)
                        title = url.deletingPathExtension().lastPathComponent
                    } catch { failure = error.localizedDescription }
                }
            }
        }
        .keepDraftWhileLocked(!title.isEmpty || !text.isEmpty || busy)
    }

    private func submit(importing: Bool) {
        guard !busy else { return }
        busy = true
        failure = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                if importing {
                    let response = try await model.object(["op": "csvImport", "title": title, "text": text])
                    await model.refresh()
                    if let skipped = response["skipped"] as? Int, skipped > 0 {
                        model.message = "已保留原表的 \(skipped) 条重复记录，无需重新导入。"
                    }
                    if let table = response["table"] as? Object { open(table.string("id")) }
                    dismiss()
                } else {
                    let result = try await model.object(["op": "csvPreview", "text": text])
                    let names = result.items("columns").map { $0.string("name") }
                    preview = "\(names.count) 列 · \(result.items("rows").count) 条记录\n\(names.prefix(10).joined(separator: "、"))"
                }
            } catch { failure = error.localizedDescription }
        }
    }
}
