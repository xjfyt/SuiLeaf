import Foundation
import LocalAuthentication
import Security

/// The access-controlled item never syncs. Changing the enrolled biometric set invalidates it.
enum DeviceUnlock {
    static let preference = "isQuickUnlockEnabled"
    private static let item: Object = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: (Bundle.main.bundleIdentifier ?? "com.xjfyt.suileaf") + ".unlock",
        kSecAttrAccount as String: "local-vault",
        kSecAttrSynchronizable as String: false
    ]

    static var available: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    }

    static func remove() throws {
        let result = SecItemDelete(item as CFDictionary)
        guard result == errSecSuccess || result == errSecItemNotFound else {
            throw HostError("钥匙串暂时不可用，未能关闭快捷解锁。")
        }
        UserDefaults.standard.set(false, forKey: preference)
    }

    static func store(_ password: String) async throws {
        let context = LAContext()
        let approved = try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics,
                                                        localizedReason: "为笔记库启用快捷解锁")
        guard approved else { throw CancellationError() }
        guard let policy = SecAccessControlCreateWithFlags(nil,
            kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .biometryCurrentSet, nil) else {
            throw HostError("请先启用系统密码并录入面容或指纹。")
        }
        var attributes = item
        attributes[kSecAttrAccessControl as String] = policy
        attributes[kSecValueData as String] = Data(password.utf8)
        try remove()
        guard SecItemAdd(attributes as CFDictionary, nil) == errSecSuccess else {
            throw HostError("无法启用快捷解锁，请继续使用主密码。")
        }
        UserDefaults.standard.set(true, forKey: preference)
    }

    static func password() async throws -> String {
        try await Task.detached(priority: .userInitiated) {
            let context = LAContext()
            context.localizedReason = "解锁这台设备上的笔记库"
            var query = item
            query[kSecReturnData as String] = true
            query[kSecUseAuthenticationContext as String] = context
            var result: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            if status == errSecUserCanceled { throw CancellationError() }
            guard status == errSecSuccess, let bytes = result as? Data,
                  let password = String(data: bytes, encoding: .utf8) else {
                throw HostError("快捷解锁不可用，请输入主密码。")
            }
            return password
        }.value
    }
}
