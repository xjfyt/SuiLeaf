import Foundation

typealias Object = [String: Any]

extension Dictionary where Key == String, Value == Any {
    func string(_ key: String) -> String { self[key] as? String ?? "" }
    func flag(_ key: String) -> Bool { self[key] as? Bool ?? false }
    func items(_ key: String) -> [Object] { self[key] as? [Object] ?? [] }
}

struct HostError: LocalizedError {
    var errorDescription: String?
    init(_ message: String) { self.errorDescription = message }
}

/// A queued file operation can wait for a file provider. Invalidate its permission at lock time.
final class SessionPermit: @unchecked Sendable {
    private let mutex = NSLock()
    private var current = true

    func revoke() {
        mutex.withLock { current = false }
    }

    func check() throws {
        guard mutex.withLock({ current }) else { throw CancellationError() }
    }
}

protocol SuiTransport {
    func start() async throws
    func send(_ request: Object, permit: SessionPermit) async throws -> Any
}

/// Move JSON coding and all FFI calls off the main actor. FIFO also orders writes and lock.
final class LocalBridge: SuiTransport, Sendable {
    private let queue = DispatchQueue(label: "com.xjfyt.suileaf.vault", qos: .default)
    private let root: URL?

    init(root: URL? = nil) { self.root = root }

    func start() async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            queue.async {
                continuation.resume(with: Result {
                    let fm = FileManager.default
                    let support = try self.root ?? fm.url(for: .applicationSupportDirectory,
                        in: .userDomainMask, appropriateFor: nil, create: true)
                    // Keep this parent excluded before Rust creates either "vault" or
                    // its sibling ".vault.local-access", including atomic replacements.
                    var store = support.appendingPathComponent("SuiLeaf", isDirectory: true)
                    try fm.createDirectory(at: store, withIntermediateDirectories: true,
                                           attributes: [.protectionKey: FileProtectionType.complete])
                    let directory = try store.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                    guard directory.isDirectory == true, directory.isSymbolicLink != true else {
                        throw HostError("本机笔记目录不可用。")
                    }
                    try fm.setAttributes([.protectionKey:FileProtectionType.complete], ofItemAtPath:store.path)
                    var attributes = URLResourceValues()
                    attributes.isExcludedFromBackup = true
                    try store.setResourceValues(attributes)
                    guard try store.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true else {
                        throw HostError("无法将本机笔记目录排除在系统备份之外。")
                    }
                    let path = store.appendingPathComponent("vault", isDirectory: true).path
                    _ = try Self.take(path.withCString { suileaf_open($0) })
                })
            }
        }
    }

    func send(_ request: Object, permit: SessionPermit) async throws -> Any {
        try await withCheckedThrowingContinuation { continuation in
            queue.async {
                continuation.resume(with: Result {
                    try permit.check()
                    switch request.string("op") {
                    case "importPreview", "import", "backup", "export", "restoreBackup":
                        return try BackupFiles.coordinate(request) {
                            try permit.check()
                            return try Self.sendNow($0)
                        }
                    default:
                        return try Self.sendNow(request)
                    }
                })
            }
        }
    }

    private static func sendNow(_ request: Object) throws -> Any {
        guard JSONSerialization.isValidJSONObject(request) else {
            throw HostError("请求格式错误，请先检查输入。")
        }
        let input = try JSONSerialization.data(withJSONObject: request)
        return try String(decoding: input, as: UTF8.self).withCString { try take(suileaf_call($0)) }
    }

    private static func take(_ response: UnsafePointer<CChar>?) throws -> Any {
        guard let response else { throw HostError("本机存储没有响应。") }
        defer { suileaf_free(response) }
        return try unpack(Data(bytes: response, count: strlen(response)))
    }

    static func unpack(_ bytes: Data) throws -> Any {
        guard let envelope = try JSONSerialization.jsonObject(with: bytes) as? Object,
              let ok = envelope["ok"] as? Bool else {
            throw HostError("无法识别本机存储的响应。")
        }
        guard ok else {
            let error = envelope.string("error")
            throw HostError(error.isEmpty ? "本机操作未完成。" : error)
        }
        guard let value = envelope["data"] else { throw HostError("响应缺少结果。") }
        return value
    }
}
