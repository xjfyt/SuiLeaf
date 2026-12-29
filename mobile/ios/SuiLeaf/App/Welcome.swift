import SwiftUI

struct Welcome: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.scenePhase) private var phase
    @AppStorage(DeviceUnlock.preference) private var biometric = false
    @State private var password = ""
    @State private var revealed = false
    @State private var code = ""
    @State private var recovering = false
    @State private var busy = false

    private var creating: Bool { !model.status.flag("exists") }
    private var settingPassword: Bool { creating || recovering }
    private var invalid: Bool {
        password.isEmpty || (settingPassword && password.count < 8)
            || (recovering && code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.dynamicTypeSize) private var textSize
    @FocusState private var focus: Field?
    private enum Field { case recovery, password }

    var body: some View {
        NavigationStack {
            GeometryReader { proxy in
                ScrollView {
                    VStack(spacing: 34) {
                        hero
                        controls
                    }
                    .frame(maxWidth: 405)
                    .padding(.horizontal, 26).padding(.vertical, 26)
                    .frame(maxWidth: .infinity, minHeight: proxy.size.height)
                    .disabled(busy)
                }
                .scrollDismissesKeyboard(.interactively)
                .background {
                    LinearGradient(colors: [Color.pine.opacity(0.075), Color.paper, Color.surface],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                        .background(Color.paper).ignoresSafeArea()
                }
            }
            .toolbar(.hidden, for: .navigationBar)
            .onDisappear { clearFields() }
        }
        .onChange(of: phase) { _, next in
            if next != .active { revealed = false }
            if next == .background { clearFields() }
        }
    }

    private var hero: some View {
        VStack(spacing: 7) {
            if !textSize.isAccessibilitySize {
                MistyPeaks().frame(height: 144)
            }
            Text("岁笺").font(.system(.largeTitle, design: .serif, weight: .semibold))
                .tracking(3).foregroundStyle(Color.ink)
            Text("SUILEAF").font(.caption2.weight(.semibold)).tracking(3.8)
                .foregroundStyle(Color.pine).accessibilityHidden(true)
        }
    }

    private var passwordField: some View {
        let prompt = recovering ? "新主密码" : "主密码"
        return HStack(spacing: 8) {
            Group {
                if revealed && phase == .active {
                    TextField(prompt, text: $password)
                } else {
                    SecureField(prompt, text: $password)
                }
            }
            .textContentType(settingPassword ? .newPassword : .password)
            .focused($focus, equals: .password)
            .submitLabel(.go)
            .onSubmit(submit)
            .privacySensitive()

            Button {
                revealed.toggle()
                focus = .password
            } label: {
                Image(systemName: revealed ? "eye.slash" : "eye")
                    .foregroundStyle(Color.pine)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(revealed ? "隐藏主密码" : "显示主密码")
            .disabled(password.isEmpty && !revealed)
            .padding(.vertical, -10)
            .padding(.trailing, -8)
        }
        .credentialField()
    }

    private var controls: some View {
        VStack(spacing: 16) {
            if recovering {
                Text("用恢复码重设主密码，单篇密码保持不变。")
                    .font(.subheadline).foregroundStyle(.secondary)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            }
            VStack(spacing: 10) {
                if recovering {
                    SecureField("离线恢复码", text: $code)
                        .textContentType(.oneTimeCode).focused($focus, equals: .recovery)
                        .submitLabel(.next).onSubmit { focus = .password }.credentialField(icon: "key")
                }
                passwordField
                if settingPassword {
                    Text(recovering ? "新主密码至少 8 个字符" : "至少 8 个字符，用于加密本机笔记")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
            }
            LeafGlassGroup {
                HStack(spacing: 12) {
                    Button(action: submit) {
                        Group {
                            if busy { ProgressView() }
                            else { Text(recovering ? "重设并打开" : creating ? "创建笔记库" : "解锁") }
                        }.font(.headline).frame(maxWidth: .infinity, minHeight: 32)
                    }.leafGlassAction(prominent: true).controlSize(.large)
                        .disabled(invalid || busy)
                    if !settingPassword && biometric {
                        Button { Task { await open(usingDevice: true) } } label: {
                            Image(systemName: "faceid").font(.title2).frame(width: 30, height: 32)
                        }.leafGlassAction().controlSize(.large).accessibilityLabel("面容或指纹解锁")
                    }
                }
            }
            if creating {
                NavigationLink { BootstrapView() } label: {
                    Label("从加密备份或 S3 恢复", systemImage: "arrow.down.circle")
                }.font(.callout.weight(.medium)).frame(minHeight: 44)
            } else {
                Button(recovering ? "返回密码解锁" : "使用离线恢复码") {
                    focus = nil
                    clearFields()
                    withAnimation(still ? nil : .snappy(duration: 0.25)) { recovering.toggle() }
                }.font(.callout.weight(.medium)).frame(minHeight: 44)
            }
        }
    }

    private func submit() {
        guard !busy, !invalid else { return }
        revealed = false
        focus = nil
        Task { await open(usingDevice: false) }
    }

    private func clearFields() {
        password = ""
        revealed = false
        code = ""
    }

    @MainActor
    private func open(usingDevice: Bool) async {
        guard !busy, phase == .active, usingDevice || !invalid else { return }
        revealed = false
        busy = true
        defer { busy = false }
        do {
            if usingDevice {
                let secret = try await DeviceUnlock.password()
                try Task.checkCancellation()
                guard UIApplication.shared.applicationState != .background else { return }
                _ = try await model.object(["op":"unlock", "password":secret])
            } else if creating {
                let response = try await model.object(["op":"create", "password":password])
                let recovery = response.string("recoveryCode")
                if recovery.isEmpty {
                    model.report(HostError("笔记库已创建，但未收到恢复码。请妥善保管主密码。"))
                } else {
                    model.recoveryCode = recovery
                }
                if biometric { do { try DeviceUnlock.remove() } catch { model.report(error) } }
            } else if recovering {
                _ = try await model.object(["op":"recover", "code":code.trimmingCharacters(in: .whitespacesAndNewlines), "newPassword":password])
                if biometric { do { try DeviceUnlock.remove() } catch { model.report(error) } }
            } else {
                _ = try await model.object(["op":"unlock", "password":password])
            }
            clearFields()
            await model.didUnlock()
        } catch { model.report(error) }
    }
}

extension View {
    func credentialField(icon: String = "lock") -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).foregroundStyle(Color.pine).frame(width: 24)
                .accessibilityHidden(true)
            self.textInputAutocapitalization(.never).autocorrectionDisabled()
        }
        .padding(.horizontal, 18).padding(.vertical, 16)
        .background(Color.surface, in: RoundedRectangle(cornerRadius: 19, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 19, style: .continuous).stroke(.quaternary, lineWidth: 0.7))
    }
}

struct RecoveryCard: View {
    @EnvironmentObject private var model: SuiModel
    let code: String
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                Image(systemName: "key.fill").font(.largeTitle).foregroundStyle(Color.pine)
                    .frame(width: 68, height: 68).leafGlassSurface(radius: 34)
                Text("保存恢复码").font(.title.bold()).foregroundStyle(Color.ink)
                Text("忘记主密码时，凭此码重设。仅显示这一次，请离线保存，与备份分开保管。")
                    .foregroundStyle(.secondary)
                    .lineSpacing(4)
                if phase == .active && model.unlocked && !model.locking && !model.sealedFailure {
                    Text(verbatim: code)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                        .lineSpacing(5)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding().frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.surface, in: RoundedRectangle(cornerRadius: 16))
                        .privacySensitive()
                }
                Button { model.recoveryCode = nil } label: {
                    Text("已保存，开始记录").font(.headline).frame(maxWidth: .infinity, minHeight: 32)
                }
                .leafGlassAction(prominent: true).controlSize(.large).disabled(phase != .active || code.isEmpty)
            }
            .frame(maxWidth: 420).padding(25)
        }
        .background(Color.paper)
        .interactiveDismissDisabled()
    }
}
