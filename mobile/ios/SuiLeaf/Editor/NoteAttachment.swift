import Darwin
import SwiftUI
import UniformTypeIdentifiers

struct IncomingAsset: Sendable {
    let name: String
    let mime: String
    let bytes: Data

    var fields: Object {
        ["name": name, "mime": mime, "base64": bytes.base64EncodedString()]
    }

    /// 仅在系统选择器明确授权后读取本地文件。不接受符号链接或无界输入。
    static func read(_ url: URL) async throws -> IncomingAsset {
        guard url.isFileURL else { throw EditorFailure("请选择本地文件。") }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let descriptor = url.withUnsafeFileSystemRepresentation { path -> Int32 in
            guard let path else { return -1 }
            return Darwin.open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK)
        }
        guard descriptor >= 0 else { throw EditorFailure("文件不可读取。") }
        let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        defer { try? handle.close() }
        var info = stat()
        let limit = 16 * 1024 * 1024
        guard fstat(descriptor, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG, info.st_size <= limit
        else { throw EditorFailure("仅可选择不超过 16 MiB 的普通文件。") }
        var data = Data()
        while let chunk = try handle.read(upToCount: 1024 * 256), !chunk.isEmpty {
            guard data.count + chunk.count <= limit else { throw EditorFailure("附件超过 16 MiB。") }
            data.append(chunk)
        }
        let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        return Self(name: url.lastPathComponent, mime: mime, bytes: data)
    }

    static func label(_ raw: String) -> String {
        raw.components(separatedBy: CharacterSet(charactersIn: "[]|\\\r\n")).joined(separator: " ")
    }

    func markdown(assetID: String) -> String {
        let prefix = mime.hasPrefix("image/") ? "!" : ""
        return "\(prefix)[\(Self.label(name))](asset://\(assetID))"
    }
}

private struct AttachmentDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.data] }
    let data: Data

    init(data: Data) { self.data = data }

    init(configuration: ReadConfiguration) throws {
        guard let data = configuration.file.regularFileContents else {
            throw EditorFailure("无法读取附件。")
        }
        self.data = data
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}

struct AttachmentPanel: View {
    @Environment(\.dismiss) private var dismiss
    let asset: Object
    @State private var document: AttachmentDocument?
    @State private var exporting = false
    @State private var warning = false
    @State private var failed = false

    private var filename: String {
        let clean = (asset.string("name") as NSString).lastPathComponent
            .replacingOccurrences(of: ":", with: "_")
        return ["", ".", ".."].contains(clean) ? "附件" : clean
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                Image(systemName: asset.string("mime").hasPrefix("image/") ? "photo" : "doc")
                    .font(.largeTitle).foregroundStyle(Color.pine)
                    .padding(18).background(Color.pine.opacity(0.09), in: Circle())
                Text(verbatim: filename).font(.headline).lineLimit(3)
                    .multilineTextAlignment(.center).foregroundStyle(Color.ink)
                if let document {
                    Text(ByteCountFormatter.string(fromByteCount: Int64(document.data.count), countStyle: .file))
                        .foregroundStyle(.secondary)
                    Button { warning = true } label: {
                        Label("导出副本", systemImage: "square.and.arrow.up")
                            .font(.headline).padding(.horizontal, 18)
                    }
                    .leafGlassAction(prominent: true)
                    .controlSize(.large)
                }
                if failed { Text("无法导出，请检查文件和目标位置。").foregroundStyle(.red) }
            }
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.surface.ignoresSafeArea())
            .navigationTitle("附件").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭", systemImage: "xmark") }
                }
            }
            .confirmationDialog("导出后文件不再受笔记锁保护。", isPresented: $warning, titleVisibility: .visible) {
                Button("继续导出") { exporting = true }
            }
            .fileExporter(
                isPresented: $exporting, document: document, contentType: .data, defaultFilename: filename
            ) { outcome in
                if case .failure = outcome { failed = true }
            }
            .task {
                if let data = Data(base64Encoded: asset.string("base64")) {
                    document = AttachmentDocument(data: data)
                } else {
                    failed = true
                }
            }
        }
    }
}
