import Foundation

// 仅在用户选择文件或目录后构造请求。持有系统授权至共享核心实际读写完成。
enum BackupFiles {
    enum Failure: LocalizedError {
        case selection, changed, download, preview, provider
        var errorDescription: String? {
            switch self {
            case .selection: return "无法访问所选位置。请在「文件」中重新选择。"
            case .changed: return "所选项目已移动或目标已存在。原件会保留，请重新选择。"
            case .download: return "请先在「文件」中将备份完整下载到本机，再重新选择。"
            case .preview: return "无法核对预检结果。请重新选择来源目录。"
            case .provider: return "文件服务暂时不可用。请确认文件已下载、目标可写且空间充足。"
            }
        }
    }

    enum Transfer: String {
        case backup, export, markdown, siyuan

        var importing: Bool { self == .markdown || self == .siyuan }

        func request(in directory: URL, number: UUID = UUID()) -> Object {
            if importing {
                return ["op": "importPreview", "format": rawValue, "path": directory.path]
            }
            let day = Date.now.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day())
            let suffix = String(number.uuidString.prefix(12))
            let filename = self == .backup ? "SuiLeaf-\(day)-\(suffix).suileaf" : "SuiLeaf-Export-\(day)-\(suffix)"
            return ["op": rawValue, "path": directory.appendingPathComponent(filename).path]
        }
    }

    struct Preview {
        let source: URL
        let format: Transfer
        let report: Object
        let epoch: Int

        func request(at current: Int) throws -> Object {
            guard epoch == current else { throw CancellationError() }
            guard format.importing, let fingerprint = report["fingerprint"] as? String,
                  fingerprint.utf8.count == 64,
                  fingerprint.allSatisfy({ $0.isASCII && $0.isHexDigit }) else { throw Failure.preview }
            return [
                "op": "import", "format": format.rawValue,
                "path": source.path, "fingerprint": fingerprint
            ]
        }
    }

    struct RestoreCredentials {
        var usingCode = false
        var code = ""
        var password = ""
        var confirmation = ""

        var valid: Bool {
            if !usingCode { return !password.isEmpty }
            return !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && password.count >= 8 && password == confirmation
        }

        func request(for file: URL) -> Object? {
            guard valid, file.isFileURL else { return nil }
            var request: Object = ["op": "restoreBackup", "path": file.path]
            if usingCode {
                request["code"] = code.trimmingCharacters(in: .whitespacesAndNewlines)
                request["newPassword"] = password
            } else {
                request["password"] = password
            }
            return request
        }
    }

    @MainActor
    static func access<T>(_ url: URL, work: () async throws -> T) async throws -> T {
        guard url.isFileURL, url.startAccessingSecurityScopedResource() else {
            throw Failure.selection
        }
        defer { url.stopAccessingSecurityScopedResource() }
        try Task.checkCancellation()
        return try await work()
    }

    // 由串行桥接队列调用。调用 Rust 后才结束协调，避免文稿提供方提前移走文件。
    nonisolated static func coordinate<T>(_ request: Object, _ invoke: (Object) throws -> T) throws -> T {
        guard let operation = request["op"] as? String,
              ["backup", "export", "importPreview", "import", "restoreBackup"].contains(operation)
        else { return try invoke(request) }
        guard let path = request["path"] as? String, path.hasPrefix("/"),
              !path.contains("\0"), !path.split(separator: "/").contains("..")
        else { throw Failure.selection }

        let writing = operation == "backup" || operation == "export"
        let target = URL(fileURLWithPath: path)
        // 新文件由 Rust 在未被占用的位置原子发布。协调父目录，避免文稿提供方预先创建空文件。
        let source = writing ? target.deletingLastPathComponent() : target
        let coordinator = NSFileCoordinator(filePresenter: nil)
        var error: NSError?
        var result: Result<T, Error>?
        func process(_ url: URL) {
            result = Result {
                guard source.standardizedFileURL.path == url.standardizedFileURL.path else {
                    throw Failure.changed
                }
                let values: URLResourceValues
                do {
                    values = try url.resourceValues(forKeys: [
                        .isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey,
                        .ubiquitousItemDownloadingStatusKey
                    ])
                } catch { throw Failure.provider }
                guard values.isSymbolicLink == false else { throw Failure.selection }
                if operation == "restoreBackup" {
                    guard values.isRegularFile == true else { throw Failure.selection }
                    if let state = values.ubiquitousItemDownloadingStatus, state != .current {
                        throw Failure.download
                    }
                } else {
                    guard values.isDirectory == true else { throw Failure.selection }
                }
                var input = request
                let resolved = writing ? url.appendingPathComponent(target.lastPathComponent) : url
                input["path"] = resolved.path
                return try invoke(input)
            }
        }
        if writing {
            coordinator.coordinate(writingItemAt: source, options: [], error: &error, byAccessor: process)
        } else {
            coordinator.coordinate(readingItemAt: source, options: [], error: &error, byAccessor: process)
        }
        if let result { return try result.get() }
        if error?.code == NSUserCancelledError { throw CancellationError() }
        throw Failure.provider
    }
}
