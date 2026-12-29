import CryptoKit
import Foundation
import LocalAuthentication
import Security

enum DeviceUnlock {
    enum Mode: String, CaseIterable, Identifiable {
        case biometrics, system

        var id: String { rawValue }
        var available: Bool { LAContext().canEvaluatePolicy(policy, error: nil) }
        fileprivate var policy: LAPolicy {
            self == .biometrics ? .deviceOwnerAuthenticationWithBiometrics : .deviceOwnerAuthentication
        }
        fileprivate var access: SecAccessControlCreateFlags {
            self == .biometrics ? .biometryCurrentSet : .userPresence
        }

        private var biometry: LABiometryType {
            let context = LAContext()
            _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
            return context.biometryType
        }

        var title: String {
            guard self == .biometrics else { return "系统认证" }
            switch biometry {
            case .faceID: return "Face ID"
            case .touchID: return "Touch ID"
            default: return "面容或指纹"
            }
        }

        var symbol: String {
            guard self == .biometrics else { return "lock.iphone" }
            return biometry == .touchID ? "touchid" : "faceid"
        }
    }

    // Preferences contain a lookup reference only. A replacement gets a new
    // account, even if the same vault is enrolled with the same policy again.
    static let preference = "vaultQuickUnlock.v2"
    private static let legacyPreference = "isQuickUnlockEnabled"
    @MainActor private static var generation = 0

    private static var reference: String {
        UserDefaults.standard.string(forKey: preference) ?? ""
    }

    private static func scope(_ vaultID: String) -> String {
        Data(SHA256.hash(data: Data(vaultID.utf8))).base64EncodedString()
    }

    static func enabledMode(vaultID: String) -> Mode? {
        let parts = reference.components(separatedBy: "|")
        guard !vaultID.isEmpty, parts.count == 3, parts[1] == scope(vaultID),
              UUID(uuidString: parts[2]) != nil else { return nil }
        return Mode(rawValue: parts[0])
    }

    private static func item(_ account: String? = nil) -> Object {
        var attributes: Object = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: (Bundle.main.bundleIdentifier ?? "com.xjfyt.suileaf") + ".unlock",
            kSecAttrSynchronizable as String: false
        ]
        if let account { attributes[kSecAttrAccount as String] = account }
        return attributes
    }

    private static func delete(_ attributes: Object) throws {
        let context = LAContext()
        defer { context.invalidate() }
        context.interactionNotAllowed = true
        var query = attributes
        query[kSecUseAuthenticationContext as String] = context
        let result = SecItemDelete(query as CFDictionary)
        guard result == errSecSuccess || result == errSecItemNotFound else {
            throw HostError("钥匙串暂时不可用，未能关闭快捷解锁。")
        }
    }

    // An old, unscoped credential must never be adopted by a different vault.
    @MainActor
    static func retireLegacyIfNeeded() throws {
        guard UserDefaults.standard.object(forKey: legacyPreference) != nil else { return }
        try delete(item("local-vault"))
        UserDefaults.standard.removeObject(forKey: legacyPreference)
    }

    @MainActor
    static func remove() throws {
        generation &+= 1
        // There is one active vault on this device. Delete only this app's
        // local unlock service, including orphaned enrollments after reinstall.
        try delete(item())
        UserDefaults.standard.removeObject(forKey: legacyPreference)
        UserDefaults.standard.removeObject(forKey: preference)
    }

    private static func authenticate(_ context: LAContext, mode: Mode, reason: String) async throws {
        if mode == .biometrics { context.localizedFallbackTitle = "使用主密码" }
        guard context.canEvaluatePolicy(mode.policy, error: nil) else {
            throw HostError("当前认证方式不可用，请输入主密码。")
        }
        do {
            let approved = try await context.evaluatePolicy(mode.policy, localizedReason: reason)
            guard approved else { throw CancellationError() }
            try Task.checkCancellation()
        } catch let error as LAError where [.userCancel, .userFallback, .systemCancel, .appCancel].contains(error.code) {
            throw CancellationError()
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            throw HostError("未通过设备认证，请输入主密码。")
        }
    }

    @MainActor
    static func store(_ password: String, mode: Mode, vaultID: String, valid: @MainActor () -> Bool) async throws {
        guard valid(), !vaultID.isEmpty, !password.isEmpty else { throw CancellationError() }
        generation &+= 1
        let attempt = generation
        let context = LAContext()
        defer { context.invalidate() }
        try await authenticate(context, mode: mode, reason: "为这台设备上的笔记库启用快捷解锁")
        guard let policy = SecAccessControlCreateWithFlags(nil,
            kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, mode.access, nil) else {
            throw HostError("请先启用设备密码，再设置快捷解锁。")
        }
        let account = [mode.rawValue, scope(vaultID), UUID().uuidString].joined(separator: "|")
        var attributes = item(account)
        attributes[kSecAttrAccessControl as String] = policy
        attributes[kSecValueData as String] = Data(password.utf8)
        attributes[kSecUseAuthenticationContext as String] = context
        try Task.checkCancellation()
        guard generation == attempt, valid() else { throw CancellationError() }
        try remove()
        guard SecItemAdd(attributes as CFDictionary, nil) == errSecSuccess else {
            throw HostError("无法启用快捷解锁，请继续使用主密码。")
        }
        UserDefaults.standard.set(account, forKey: preference)
    }

    @MainActor
    static func password(mode: Mode, vaultID: String) async throws -> String {
        let attempt = generation
        let account = reference
        guard enabledMode(vaultID: vaultID) == mode else {
            throw HostError("这台设备尚未为当前笔记库启用快捷解锁。")
        }
        let context = LAContext()
        defer { context.invalidate() }
        try await authenticate(context, mode: mode, reason: "解锁这台设备上的笔记库")
        guard generation == attempt, account == reference else { throw CancellationError() }
        // Use the freshly authorized context for the protected item. A changed
        // biometric set must fail rather than start a second, weaker prompt.
        context.interactionNotAllowed = true
        let secret = try await Task.detached(priority: .userInitiated) {
            var query = item(account)
            query[kSecReturnData as String] = true
            query[kSecUseAuthenticationContext as String] = context
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            if status == errSecUserCanceled { throw CancellationError() }
            guard status == errSecSuccess, let bytes = result as? Data,
                  let password = String(data: bytes, encoding: .utf8), !password.isEmpty else {
                throw HostError("快捷解锁不可用，请输入主密码，在设置中重新启用。")
            }
            return password
        }.value
        try Task.checkCancellation()
        guard generation == attempt, account == reference else { throw CancellationError() }
        return secret
    }
}
