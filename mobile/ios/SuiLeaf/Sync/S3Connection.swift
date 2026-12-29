import SwiftUI

/// Editable form values. Existing credentials never travel from Rust to the UI.
struct S3Profile: Equatable {
    var endpoint = ""
    var bucket = ""
    var prefix = "suileaf"
    var region = "us-east-1"
    var pathStyle = true
    var automatic = false
    var revision = ""
    var accessKey = ""
    var secretKey = ""

    init() {}

    init(_ details: Object) {
        endpoint = details.string("endpoint")
        bucket = details.string("bucket")
        prefix = details.string("prefix")
        region = details.string("region")
        pathStyle = details["pathStyle"] as? Bool ?? true
        automatic = details.flag("autoSync")
        revision = details.string("syncRevision")
    }

    func matches(_ other: S3Profile?) -> Bool {
        guard let other else { return false }
        return endpoint == other.endpoint && bucket == other.bucket &&
            prefix == other.prefix && region == other.region && pathStyle == other.pathStyle
    }

    var hasCredentials: Bool {
        !accessKey.isEmpty && !secretKey.isEmpty
    }

    func problem(original: S3Profile?) -> String? {
        guard let components = URLComponents(string: endpoint),
              endpoint.hasPrefix("https://"), components.scheme == "https",
              endpoint.utf8.allSatisfy({ (33...126).contains($0) }),
              !endpoint.contains("%"), !endpoint.contains("\\"), components.port != 0,
              let host = components.host, !host.isEmpty,
              components.user == nil, components.password == nil,
              components.path.isEmpty || components.path == "/",
              components.query == nil, components.fragment == nil else {
            return "请填写 HTTPS 服务根地址，不包含存储桶、路径、密钥或查询参数。"
        }
        guard !bucket.isEmpty, !bucket.contains("/"), !region.isEmpty,
              ![bucket, region, endpoint].contains(where: {
                  $0.rangeOfCharacter(from: .whitespacesAndNewlines) != nil
              }) else {
            return "请检查服务地址、存储桶和区域，避免带入多余的空格。"
        }
        let segments = prefix.split(separator: "/", omittingEmptySubsequences: false)
        guard !prefix.isEmpty, prefix.utf8.count <= 512, segments.allSatisfy({ segment in
            !segment.isEmpty && segment != "." && segment != ".." &&
                segment.utf8.allSatisfy { byte in
                    (65...90).contains(byte) || (97...122).contains(byte) ||
                        (48...57).contains(byte) || [45, 46, 95, 126].contains(byte)
                }
        }) else {
            return "请使用独立目录。每段只含英文字母、数字及 . - _ ~，以 / 分隔。"
        }
        if !hasCredentials && (!matches(original) || !accessKey.isEmpty || !secretKey.isEmpty) {
            return "首次连接或更换目标时请同时填写访问密钥 ID 和密钥。"
        }
        return nil
    }

    var payload: Object {
        var result: Object = [
            "endpoint": endpoint, "bucket": bucket, "prefix": prefix, "region": region,
            "pathStyle": pathStyle, "autoSync": automatic
        ]
        if hasCredentials {
            result["accessKey"] = accessKey
            result["secretKey"] = secretKey
        }
        return result
    }
}

@MainActor
struct S3ConnectionView: View {
    let original: S3Profile?
    let bootstrap: Bool

    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @EnvironmentObject private var model: SuiModel
    @FocusState private var focus: String?
    @State private var profile: S3Profile
    @State private var password = ""
    @State private var message = ""
    @State private var tested = false
    @State private var working = false
    @State private var confirm: Action?

    private enum Action: String, Identifiable {
        case probe, save
        var id: String { rawValue }
    }

    init(original: S3Profile?, bootstrap: Bool) {
        self.original = original
        self.bootstrap = bootstrap
        _profile = State(initialValue: original ?? S3Profile())
    }

    var body: some View {
        Form {
            Section {
                field("服务地址", hint: "https://s3.example.com", value: $profile.endpoint)
                field("存储桶", hint: "bucket", value: $profile.bucket)
                field("区域", hint: "us-east-1", value: $profile.region)
                field("目录前缀", hint: "suileaf", value: $profile.prefix)
                Toggle("使用路径格式", isOn: $profile.pathStyle)
                Toggle("在前台自动同步", isOn: $profile.automatic)
            } header: {
                Label("S3 兼容存储", systemImage: "server.rack")
                    .textCase(nil)
            } footer: {
                Text(bootstrap ? "请填写原设备的服务、存储桶与目录前缀。" :
                        "请为笔记库使用独立目录和仅能访问此目录的凭据。避免与其他应用共用同步路径。")
            }
            .listRowBackground(Color.surface)

            Section {
                SecureField("访问密钥 ID", text: $profile.accessKey)
                    .focused($focus, equals: "accessKey")
                SecureField("访问密钥", text: $profile.secretKey)
                    .focused($focus, equals: "secretKey")
            } header: {
                Label("本机凭据", systemImage: "key.fill")
            } footer: {
                Text(profile.matches(original)
                    ? "目标未变时两项均可留空，继续使用本机的加密凭据。"
                    : "凭据只保存在本机加密库中，不随备份或同步发送给其他设备。")
            }
            .listRowBackground(Color.surface)
            if bootstrap {
                Section {
                    SecureField("首次上传时的库密码", text: $password)
                        .textContentType(.password)
                        .focused($focus, equals: "password")
                } footer: {
                    Text("主密码仅用于本机解密。初始化后，云端内容需要一些时间才能全部到达。")
                }
                .listRowBackground(Color.surface)
            }
            Section {
                connectionActions
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 8, trailing: 0))
            } footer: {
                if !message.isEmpty {
                    Label(message, systemImage: tested ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(tested ? Color.pine : .orange)
                        .font(.footnote)
                } else if !bootstrap {
                    Text("验证需填写两项密钥。开启自动同步后，保存配置将允许上传本地加密内容。")
                }
            }
        }
        .tint(Color.pine)
        .toolbar {
            ToolbarItemGroup(placement: .keyboard) {
                Spacer()
                Button("收起键盘", systemImage: "keyboard.chevron.compact.down") { focus = nil }
                    .labelStyle(.iconOnly)
            }
        }
        .navigationTitle(bootstrap ? "从 S3 恢复" : "S3 连接")
        .navigationBarTitleDisplayMode(.inline)
        .privacySensitive()
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .scrollDismissesKeyboard(.interactively)
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .disabled(working || !canConnect)
        .navigationBarBackButtonHidden(working)
        .interactiveDismissDisabled(working)
        .onChange(of: profile) { _, _ in
            message = ""
            tested = false
        }
        .onDisappear { clearSecrets() }
        .onChange(of: phase) { _, newPhase in
            if newPhase == .background { clearSecrets() }
        }
        .alert(item: $confirm) { action in
            let isProbe = action == .probe
            let title = isProbe ? "验证条件写入？" : (bootstrap ? "接入已有库？" : "保存此 S3 连接？")
            let detail = isProbe
                ? "将向此地址发送签名请求，在专用目录读写验证对象以核对并发保护。"
                : (bootstrap ? "将从此目录获取加密密钥封装并开始同步。" : "请确认这是你信任的服务，并且此目录仅供当前笔记库使用。")
            return Alert(
                title: Text(title),
                message: Text("\(detail)\n\(profile.endpoint)\n\(profile.bucket)/\(profile.prefix)"),
                primaryButton: .default(Text("继续")) { perform(action) },
                secondaryButton: .cancel(Text("取消"))
            )
        }
    }

    private var connectionActions: some View {
        LeafGlassGroup {
            VStack(spacing: 12) {
                if !bootstrap {
                    Button { prepare(.probe) } label: {
                        Label("验证连接", systemImage: "checkmark.shield")
                            .frame(maxWidth: .infinity)
                    }
                    .leafGlassAction()
                    .disabled(!profile.hasCredentials)
                }
                Button { prepare(.save) } label: {
                    Group {
                        if working {
                            ProgressView()
                        } else {
                            Label(bootstrap ? "连接并恢复" : "保存配置",
                                  systemImage: bootstrap ? "icloud.and.arrow.down" : "checkmark")
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
                .leafGlassAction(prominent: true)
            }
            .font(.subheadline.weight(.semibold))
            .controlSize(.large)
        }
    }

    private var canConnect: Bool {
        guard !model.locking, !model.sealedFailure else { return false }
        if bootstrap { return !model.unlocked && !model.status.flag("exists") }
        return model.unlocked && model.hasPassword
    }

    private func clearSecrets() {
        confirm = nil
        profile.accessKey = ""
        profile.secretKey = ""
        password = ""
    }

    private func field(_ name: String, hint: String, value: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(name).font(.caption.weight(.medium)).foregroundStyle(.secondary)
            TextField(hint, text: value)
                .keyboardType(.URL)
                .foregroundStyle(Color.ink)
                .focused($focus, equals: name)
                .accessibilityLabel(name)
        }
    }

    private func prepare(_ action: Action) {
        focus = nil
        tested = false
        if let error = profile.problem(original: original) {
            message = error
        } else if bootstrap && password.isEmpty {
            message = "请输入原库的主密码。"
        } else {
            confirm = action
        }
    }

    private func perform(_ action: Action) {
        guard !working, phase == .active, canConnect else { return }
        let epoch = model.sessionEpoch
        working = true
        message = ""
        var request: Object = [
            "op": action == .probe ? "probe" : (bootstrap ? "bootstrap" : "configure"),
            "config": profile.payload
        ]
        if !bootstrap && action != .probe {
            request["vaultId"] = model.status.string("vaultId")
            request["syncRevision"] = NSNull()
            if let original { request["syncRevision"] = original.revision }
        }
        if bootstrap {
            request["password"] = password
            password = ""
        }
        Task {
            defer { working = false }
            guard epoch == model.sessionEpoch, phase == .active, canConnect else { return }
            do {
                let reply = try await model.object(request)
                guard epoch == model.sessionEpoch else { return }
                if action == .probe {
                    tested = reply.flag("ok") && reply.flag("conditionalWrites")
                    message = tested ? "已验证条件写入支持。" : "未能验证服务端能够阻止并发覆盖。"
                } else if bootstrap {
                    password = ""
                    await model.didUnlock()
                } else {
                    model.applySyncStatus(reply)
                    dismiss()
                }
            } catch is CancellationError {
                return
            } catch {
                guard epoch == model.sessionEpoch else { return }
                if bootstrap {
                    await model.refreshAfterRecoveryError()
                    guard epoch == model.sessionEpoch else { return }
                    if model.status.flag("exists") {
                        dismiss()
                        model.report(error)
                        return
                    }
                }
                message = error.localizedDescription
            }
        }
    }
}
