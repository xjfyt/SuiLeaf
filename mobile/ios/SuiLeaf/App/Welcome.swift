import SwiftUI

struct Welcome: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.scenePhase) private var phase
    @AppStorage(DeviceUnlock.preference) private var enrollment = ""
    @State private var requestID = UUID()
    @State private var password = ""
    @State private var revealed = false
    @State private var code = ""
    @State private var recovering = false
    @State private var busy = false

    private var local: Bool { model.autoOpen || model.status["exists"] as? Bool == false }
    private var mode: DeviceUnlock.Mode? {
        guard !enrollment.isEmpty, model.hasPassword, !local else { return nil }
        return DeviceUnlock.enabledMode(vaultID: model.status.string("vaultId"))
    }
    private var invalid: Bool {
        password.isEmpty || (recovering && password.count < 8)
            || (recovering && code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.dynamicTypeSize) private var textSize
    @FocusState private var focus: Field?
    private enum Field { case recovery, password }

    var body: some View {
        NavigationStack {
            if model.restoringLocal {
                BootstrapView()
                    .disabled(busy)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("取消", action: continueLocally).disabled(busy)
                        }
                    }
            } else {
                gate
            }
        }
        .onAppear {
            do { try DeviceUnlock.retireLegacyIfNeeded() }
            catch { model.report(error) }
        }
        .onDisappear { invalidate() }
        .onChange(of: phase) { _, next in
            if next != .active { revealed = false }
            if next == .background { invalidate() }
        }
    }

    private var gate: some View {
        GeometryReader { proxy in
            ScrollView {
                VStack(spacing: 34) {
                    if !textSize.isAccessibilitySize {
                        MistyPeaks().frame(height: 144)
                    }
                    if local {
                        localControls
                    } else {
                        controls
                    }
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
    }

    private var localControls: some View {
        VStack(spacing: 12) {
            Button(action: continueLocally) {
                Group {
                    if busy { ProgressView() }
                    else { Label("继续写作", systemImage: "square.and.pencil") }
                }
                .font(.headline)
                .frame(maxWidth: .infinity, minHeight: 32)
            }
            .leafGlassAction(prominent: true).controlSize(.large)
            if model.hasPassword {
                Text("已在本机启用直接打开。")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
    }

    private func continueLocally() {
        guard !busy, phase == .active else { return }
        let epoch = model.sessionEpoch
        busy = true
        Task { @MainActor in
            defer { busy = false }
            guard phase == .active, epoch == model.sessionEpoch, !model.unlocked else { return }
            do { try await model.openLocal() }
            catch { model.report(error) }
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
            .textContentType(recovering ? .newPassword : .password)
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
                if recovering {
                    Text("新主密码至少 8 个字符")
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
                            else { Text(recovering ? "重设并打开" : "解锁") }
                        }.font(.headline).frame(maxWidth: .infinity, minHeight: 32)
                    }.leafGlassAction(prominent: true).controlSize(.large)
                        .disabled(invalid || busy)
                    if !recovering, let mode, mode.available {
                        Button { Task { await open(method: mode) } } label: {
                            Image(systemName: mode.symbol).font(.title2).frame(width: 30, height: 32)
                        }.leafGlassAction().controlSize(.large).accessibilityLabel("使用\(mode.title)解锁")
                    }
                }
            }
            Button(recovering ? "返回密码解锁" : "使用离线恢复码") {
                focus = nil
                clearFields()
                withAnimation(still ? nil : .snappy(duration: 0.25)) { recovering.toggle() }
            }.font(.callout.weight(.medium)).frame(minHeight: 44)
        }
    }

    private func submit() {
        guard !busy, !invalid else { return }
        revealed = false
        focus = nil
        Task { await open(method: nil) }
    }

    private func clearFields() {
        password = ""
        revealed = false
        code = ""
    }

    private func invalidate() {
        requestID = UUID()
        clearFields()
    }

    @MainActor
    private func open(method: DeviceUnlock.Mode?) async {
        guard !busy, phase == .active, method != nil || !invalid, !model.unlocked else { return }
        revealed = false
        focus = nil
        let epoch = model.sessionEpoch
        let vaultID = model.status.string("vaultId")
        let request = requestID
        busy = true
        defer { busy = false }
        do {
            if let method {
                guard mode == method, !recovering else { return }
                let secret = try await DeviceUnlock.password(mode: method, vaultID: vaultID)
                try Task.checkCancellation()
                guard request == requestID, epoch == model.sessionEpoch, !model.unlocked,
                      vaultID == model.status.string("vaultId"), mode == method,
                      UIApplication.shared.applicationState != .background else { return }
                _ = try await model.object(["op":"unlock", "password":secret])
            } else if recovering {
                let recovery = code.trimmingCharacters(in: .whitespacesAndNewlines)
                _ = try await model.object(["op":"recover", "code":recovery, "newPassword":password])
                // Recovery has already replaced the old key. Always retire that enrollment.
                do { try DeviceUnlock.remove() } catch { model.report(error) }
            } else {
                _ = try await model.object(["op":"unlock", "password":password])
            }
            clearFields()
            await model.didUnlock()
        } catch is CancellationError {
            if request == requestID { focus = .password }
        } catch {
            guard request == requestID, epoch == model.sessionEpoch, !model.unlocked else { return }
            model.report(error)
        }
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
                Text("忘记主密码时可凭此码重设。恢复码仅显示一次，请离线保存，与备份分开保管。单篇密码无法通过此码重设。")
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
                    Text("已保存，返回写作").font(.headline).frame(maxWidth: .infinity, minHeight: 32)
                }
                .leafGlassAction(prominent: true).controlSize(.large).disabled(phase != .active || code.isEmpty)
            }
            .frame(maxWidth: 420).padding(25)
        }
        .background(Color.paper)
        .interactiveDismissDisabled()
    }
}
