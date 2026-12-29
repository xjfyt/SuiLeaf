import SwiftUI

/// The library password remains available if device authentication is cancelled or unavailable.
@MainActor
struct AccessSettings: View {
    @EnvironmentObject private var model: SuiModel
    @AppStorage(DeviceUnlock.preference) private var enrollment = ""
    @AppStorage("idleMinutes") private var idleMinutes = 5
    @Binding var destination: CredentialDestination?
    @State private var failure: String?

    private var mode: DeviceUnlock.Mode? {
        guard !enrollment.isEmpty else { return nil }
        return DeviceUnlock.enabledMode(vaultID: model.status.string("vaultId"))
    }

    var body: some View {
        Section {
            Button {
                configure(model.hasPassword ? .changePassword : .initialPassword)
            } label: {
                Label(model.hasPassword ? "更改主密码" : "设置主密码", systemImage: "key")
            }
            if model.hasPassword {
                Toggle(isOn: Binding(get: { !model.autoOpen }, set: { enabled in
                    configure(.autoOpen(!enabled))
                })) {
                    Label("打开时验证身份", systemImage: "lock")
                }
                if !model.autoOpen {
                    unlockMenu
                    Picker(selection: $idleMinutes) {
                        ForEach([1, 5, 15, 30], id: \.self) { Text("\($0) 分钟").tag($0) }
                    } label: {
                        Label("空闲后锁定", systemImage: "timer")
                    }
                }
            }
            if let failure { Text(failure).font(.footnote).foregroundStyle(.red) }
        } header: {
            Text("隐私")
        } footer: {
            if model.autoOpen {
                Text("解锁设备后即可打开笔记库。单篇密码仍然有效。")
            } else {
                Text("切入后台时锁定。无法使用快捷解锁时，仍可输入主密码。")
            }
        }
        .listRowBackground(Color.surface)
        .disabled(!model.unlocked || model.locking || model.sealedFailure)
    }

    private func configure(_ action: CredentialAction) {
        guard model.unlocked, !model.locking, !model.sealedFailure else { return }
        failure = nil
        destination = CredentialDestination(action: action, vaultID: model.status.string("vaultId"), epoch: model.sessionEpoch)
    }

    private var unlockMenu: some View {
        let epoch = model.sessionEpoch
        let vaultID = model.status.string("vaultId")
        return Menu {
            Button {
                guard model.unlocked, !model.locking, !model.sealedFailure,
                      epoch == model.sessionEpoch, vaultID == model.status.string("vaultId") else { return }
                do {
                    try DeviceUnlock.remove()
                    failure = nil
                } catch { failure = error.localizedDescription }
            } label: {
                Label("仅主密码", systemImage: mode == nil ? "checkmark" : "key")
            }
            ForEach(DeviceUnlock.Mode.allCases) { method in
                Button { configure(.quick(method)) } label: {
                    Label(method.title, systemImage: mode == method ? "checkmark" : method.symbol)
                }
                .disabled(!method.available)
            }
        } label: {
            LabeledContent {
                Text(mode?.title ?? "仅主密码").foregroundStyle(.secondary)
            } label: {
                Label("解锁方式", systemImage: mode?.symbol ?? "lock.open")
                    .foregroundStyle(Color.ink)
            }
        }
    }
}

struct CredentialDestination: Hashable {
    let action: CredentialAction
    let vaultID: String
    let epoch: Int
}

enum CredentialAction: Hashable {
    case initialPassword
    case changePassword
    case autoOpen(Bool)
    case quick(DeviceUnlock.Mode)

    var createsPassword: Bool { self == .initialPassword || self == .changePassword }

    var title: String {
        switch self {
        case .initialPassword: "设置主密码"
        case .changePassword: "更改主密码"
        case .autoOpen(let local): local ? "允许本机直接打开" : "打开时验证身份"
        case .quick(let method): "启用\(method.title)"
        }
    }

    var detail: String {
        switch self {
        case .initialPassword:
            "至少 8 个字符。请保存随后显示的离线恢复码。"
        case .changePassword:
            "新密码至少 8 个字符。更改后需要重新启用快捷解锁。旧备份仍使用原密码。"
        case .autoOpen(true):
            "此后解锁设备即可查看本机笔记。主密码仍用于换机和备份，单篇密码保持不变。"
        case .autoOpen(false):
            "下次打开需输入主密码。你还可以在设置中启用快捷解锁。"
        case .quick(.biometrics):
            "主密码仅保存在本机钥匙串。面容或指纹变更后需重新启用。"
        case .quick(.system):
            "主密码仅保存在本机钥匙串。设备锁屏密码、当前和以后录入的面容或指纹均可解锁。"
        }
    }
}

@MainActor
struct CredentialForm: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    let action: CredentialAction
    let vaultID: String
    let epoch: Int
    @State private var current = ""
    @State private var next = ""
    @State private var confirm = ""
    @State private var busy = false
    @State private var failure: String?
    @State private var visible = false
    @FocusState private var field: Field?
    private enum Field { case current, next, confirm }

    private var complete: Bool {
        (action == .initialPassword || !current.isEmpty) &&
            (!action.createsPassword || (next.count >= 8 && next == confirm))
    }

    var body: some View {
        Form {
            Section {
                if action != .initialPassword {
                    SecureField("当前主密码", text: $current)
                        .textContentType(.password)
                        .focused($field, equals: .current)
                        .submitLabel(action.createsPassword ? .next : .done)
                        .onSubmit {
                            if action.createsPassword { field = .next }
                            else { submit() }
                        }
                }
                if action.createsPassword {
                    SecureField("新主密码", text: $next)
                        .textContentType(.newPassword)
                        .focused($field, equals: .next)
                        .submitLabel(.next)
                        .onSubmit { field = .confirm }
                    SecureField("确认新主密码", text: $confirm)
                        .textContentType(.newPassword)
                        .focused($field, equals: .confirm)
                        .submitLabel(.done)
                        .onSubmit(submit)
                }
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    Text(action.detail)
                    if !confirm.isEmpty && next != confirm {
                        Text("两次输入不一致。").foregroundStyle(.orange)
                    }
                    if let failure { Text(failure).foregroundStyle(.red) }
                }
            }
            .listRowBackground(Color.surface)
            .privacySensitive()
            Section {
                Button(action: submit) {
                    Group {
                        if busy { ProgressView() }
                        else { Text("确认").font(.headline) }
                    }
                    .frame(maxWidth: .infinity, minHeight: 34)
                }
                .leafGlassAction(prominent: true)
                .controlSize(.large)
                .disabled(!complete || busy)
                .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
            }
        }
        .disabled(busy)
        .scrollContentBackground(.hidden).background(Color.paper)
        .navigationTitle(action.title)
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(busy)
        .interactiveDismissDisabled(busy)
        .onAppear {
            visible = true
            field = action == .initialPassword ? .next : .current
        }
        .onDisappear { visible = false; clear() }
        .onChange(of: phase) { _, new in
            if new == .background { clear() }
        }
    }

    private func clear() {
        current = ""
        next = ""
        confirm = ""
    }

    private var active: Bool {
        visible && model.unlocked && !model.locking && !model.sealedFailure &&
            epoch == model.sessionEpoch && !vaultID.isEmpty &&
            vaultID == model.status.string("vaultId") && phase != .background
    }

    private func submit() {
        guard complete, !busy, active, phase == .active else { return }
        field = nil
        failure = nil
        let password = current
        let newPassword = next
        clear()
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do {
                guard active else { return }
                if action != .initialPassword {
                    _ = try await model.object(["op":"verifyPassword", "password":password])
                    guard active else { return }
                }
                switch action {
                case .quick(let method):
                    guard model.hasPassword, !model.autoOpen else { throw CancellationError() }
                    try await DeviceUnlock.store(password, mode: method, vaultID: vaultID) {
                        active && model.hasPassword && !model.autoOpen
                    }
                case .autoOpen(let enabled):
                    guard model.hasPassword, model.autoOpen != enabled else { throw CancellationError() }
                    try DeviceUnlock.remove()
                    try await model.setAutoOpen(enabled, password: password)
                case .initialPassword, .changePassword:
                    guard model.hasPassword == (action == .changePassword) else { throw CancellationError() }
                    try DeviceUnlock.remove()
                    try await model.setPassword(newPassword: newPassword, password: password)
                }
                guard active else { return }
                if model.recoveryCode != nil { model.showLibrary = false }
                else { dismiss() }
            } catch is CancellationError {
                return
            } catch {
                if active { failure = error.localizedDescription }
            }
        }
    }
}
