// 系统钥匙串只保存 Secure Enclave 密钥的设备绑定表示和 CryptoKit HPKE 密文。
// 开发版也无需把主密码直接保存在登录钥匙串。系统偏好里的布尔值只用于显示入口。
import CryptoKit
import Foundation
import LocalAuthentication
import Security

private enum Failure: Int32, Error {
    case unsupported = -1
    case denied = -2
    case missing = -3
    case keychain = -4
}

@available(macOS 14.0, *)
private struct TouchCredential {
    private typealias Key = SecureEnclave.P256.KeyAgreement.PrivateKey
    private static let service = "io.github.xjfyt.suileaf.touch.v1"
    private static let suite = HPKE.Ciphersuite.P256_SHA256_AES_GCM_256
    let id: String

    init(_ uuid: UnsafePointer<UInt8>) {
        // Rust 已核实标识是 36 字节的小写规范 UUID。
        id = String(decoding: UnsafeBufferPointer(start: uuid, count: 36), as: UTF8.self)
    }

    private var preference: String { Self.service + "." + id }
    var registered: Bool { UserDefaults.standard.bool(forKey: preference) }

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: Self.service,
         kSecAttrAccount as String: id,
         kSecAttrSynchronizable as String: false]
    }

    static var supported: Bool {
        let context = LAContext()
        context.interactionNotAllowed = true
        return SecureEnclave.isAvailable &&
            context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) &&
            context.biometryType == .touchID
    }

    // 每次从封存表示重建密钥，并用新的验证上下文调用系统解封。
    private func open(_ blob: Data, reason: String) throws -> Data {
        guard blob.count <= 16_384,
              let fields = try? PropertyListSerialization.propertyList(
                from: blob, options: [], format: nil) as? [String: Data],
              let keyData = fields["key"], let encapsulated = fields["encapsulated"],
              let sealed = fields["sealed"] else { throw Failure.missing }
        let auth = LAContext()
        defer { auth.invalidate() }
        auth.localizedFallbackTitle = ""
        auth.localizedReason = reason
        auth.touchIDAuthenticationAllowableReuseDuration = 0
        do {
            let key = try Key(dataRepresentation: keyData, authenticationContext: auth)
            var recipient = try HPKE.Recipient(privateKey: key, ciphersuite: Self.suite,
                                               info: Data(preference.utf8), encapsulatedKey: encapsulated)
            return try recipient.open(sealed)
        } catch {
            throw Failure.denied
        }
    }

    func enroll(_ password: Data) throws {
        guard Self.supported, let policy = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            [.privateKeyUsage, .biometryCurrentSet], nil) else { throw Failure.unsupported }
        let key = try Key(accessControl: policy)
        var sender = try HPKE.Sender(recipientKey: key.publicKey, ciphersuite: Self.suite,
                                     info: Data(preference.utf8))
        let fields = ["key": key.dataRepresentation, "encapsulated": sender.encapsulatedKey,
                      "sealed": try sender.seal(password)]
        let blob = try PropertyListSerialization.data(fromPropertyList: fields, format: .binary, options: 0)
        // 在替换旧记录前完成一次真正的 Touch ID 解封。取消操作不会影响原凭据。
        var verified = try open(blob, reason: "启用触控 ID 解锁此笔记库")
        defer { verified.resetBytes(in: 0..<verified.count) }
        guard verified == password else { throw Failure.denied }
        let value = [kSecValueData as String: blob]
        var attributes = query
        attributes[kSecValueData as String] = blob
        var result = SecItemAdd(attributes as CFDictionary, nil)
        if result == errSecDuplicateItem {
            result = SecItemUpdate(query as CFDictionary, value as CFDictionary)
        }
        guard result == errSecSuccess else { throw Failure.keychain }
        UserDefaults.standard.set(true, forKey: preference)
    }

    func unlock() throws -> Data {
        guard registered else { throw Failure.missing }
        guard Self.supported else { throw Failure.unsupported }
        var lookup = query
        lookup[kSecReturnData as String] = true
        lookup[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let result = SecItemCopyMatching(lookup as CFDictionary, &item)
        guard result == errSecSuccess, let blob = item as? Data else { throw Failure.missing }
        return try open(blob, reason: "解锁此笔记库")
    }

    func remove() throws {
        let result = SecItemDelete(query as CFDictionary)
        guard result == errSecSuccess || result == errSecItemNotFound else { throw Failure.keychain }
        UserDefaults.standard.removeObject(forKey: preference)
    }
}

@_cdecl("sl_touch_available")
public func available() -> Bool {
    guard #available(macOS 14.0, *) else { return false }
    return autoreleasepool { TouchCredential.supported }
}

@_cdecl("sl_touch_registered")
public func registered(_ id: UnsafePointer<UInt8>) -> Bool {
    guard #available(macOS 14.0, *) else { return false }
    return autoreleasepool { TouchCredential(id).registered }
}

private func operation(_ body: () throws -> Int32) -> Int32 {
    guard !Thread.isMainThread else { return Failure.unsupported.rawValue }
    return autoreleasepool {
        do { return try body() }
        catch let error as Failure { return error.rawValue }
        catch { return Failure.unsupported.rawValue }
    }
}

@_cdecl("sl_touch_enroll")
public func enroll(_ id: UnsafePointer<UInt8>, _ bytes: UnsafePointer<UInt8>, _ count: Int) -> Int32 {
    guard #available(macOS 14.0, *) else { return Failure.unsupported.rawValue }
    return operation {
        let password = Data(bytesNoCopy: UnsafeMutableRawPointer(mutating: bytes), count: count, deallocator: .none)
        try TouchCredential(id).enroll(password)
        return 0
    }
}

@_cdecl("sl_touch_open")
public func unlock(_ id: UnsafePointer<UInt8>, _ output: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int32 {
    guard #available(macOS 14.0, *) else { return Failure.unsupported.rawValue }
    return operation {
        var data = try TouchCredential(id).unlock()
        defer { data.resetBytes(in: 0..<data.count) }
        guard !data.isEmpty, data.count <= capacity else { throw Failure.missing }
        data.copyBytes(to: output, count: data.count)
        return Int32(data.count)
    }
}

@_cdecl("sl_touch_remove")
public func remove(_ id: UnsafePointer<UInt8>) -> Int32 {
    guard #available(macOS 14.0, *) else { return Failure.unsupported.rawValue }
    return operation {
        try TouchCredential(id).remove()
        return 0
    }
}
