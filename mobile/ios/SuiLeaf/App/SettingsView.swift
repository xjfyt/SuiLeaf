import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var model: SuiModel
    @AppStorage(DeviceUnlock.preference) private var biometric = false
    @AppStorage("idleMinutes") private var idleMinutes = 5
    @State private var asking = false
    @State private var checking = false
    @State private var password = ""

    var body: some View {
        Form {
            Section {
                HStack(spacing: 16) {
                    Image(systemName: "lock.shield.fill")
                        .font(.largeTitle).symbolRenderingMode(.hierarchical)
                        .foregroundStyle(Color.pine)
                        .frame(width: 64, height: 64).accessibilityHidden(true)
                        .background(Color.pine.opacity(0.10), in: Circle())
                    VStack(alignment: .leading, spacing: 5) {
                        Text("本机加密库").font(.title3.weight(.semibold)).foregroundStyle(Color.ink)
                        Text("\(model.notes.count) 篇笔记").font(.subheadline)
                            .foregroundStyle(.secondary).monospacedDigit()
                    }
                    Spacer(minLength: 0)
                    Button {
                        Task { await model.lock() }
                    } label: {
                        Image(systemName: "lock").font(.headline).frame(width: 28, height: 32)
                    }
                    .leafGlassAction().accessibilityLabel("立即锁定")
                }
                .padding(.vertical, 4).listRowBackground(Color.clear)
            }
            Section {
                NavigationLink {
                    SyncSettings()
                } label: {
                    Label("同步、备份与迁移", systemImage: "arrow.triangle.2.circlepath")
                }
                NavigationLink {
                    RecycleBin()
                } label: {
                    Label("回收站", systemImage: "trash")
                }.badge(model.trash.count)
            }
            .listRowBackground(Color.surface)
            AppearanceControls()
            Section {
                Toggle(isOn: Binding(get: { biometric }, set: { newValue in
                    if newValue { asking = true }
                    else {
                        do { try DeviceUnlock.remove() } catch { model.report(error) }
                    }
                })) {
                    Label("面容或指纹解锁", systemImage: "faceid")
                }.disabled(checking || (!biometric && !DeviceUnlock.available))
                Picker(selection: $idleMinutes) {
                    ForEach([1, 5, 15, 30], id: \.self) { Text("\($0) 分钟").tag($0) }
                } label: {
                    Label("空闲后锁定", systemImage: "timer")
                }
            } header: {
                Text("隐私")
            } footer: {
                Text("切入后台时自动锁定。快捷解锁将主密码保存在本机钥匙串。面容或指纹变化后需重新启用。").lineSpacing(2)
            }
            .listRowBackground(Color.surface)
            Section {
                LabeledContent {
                    Text((Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "—")
                } label: {
                    Label("版本", systemImage: "info.circle")
                }
            } footer: {
                Text("本机资料库不随设备系统备份迁移。请定期导出加密备份，并将恢复码与备份分开保管。")
            }
            .listRowBackground(Color.surface)
        }
        .navigationTitle("设置")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden).background(Color.paper)
        .alert("启用快捷解锁", isPresented: $asking) {
            SecureField("主密码", text: $password)
            Button("取消", role: .cancel) { password = "" }
            Button("验证") {
                let secret = password
                password = ""
                Task { await enable(using: secret) }
            }
        } message: { Text("请先验证主密码。独立加锁的笔记仍需各自的密码。") }
    }

    private func enable(using secret: String) async {
        checking = true
        defer { checking = false }
        let epoch = model.sessionEpoch
        do {
            _ = try await model.object(["op":"verifyPassword", "password":secret])
            guard epoch == model.sessionEpoch, model.unlocked, !model.locking else { return }
            try await DeviceUnlock.store(secret)
            if epoch != model.sessionEpoch || !model.unlocked || model.locking || model.sealedFailure {
                try DeviceUnlock.remove()
            }
        } catch { model.report(error) }
    }
}

private struct RecycleBin: View {
    @EnvironmentObject private var model: SuiModel
    @State private var entry: Object?
    @State private var password = ""
    @State private var restoring = false

    var body: some View {
        let items = model.trash
        List {
            ForEach(items.indices, id: \.self) { index in
                let item = items[index]
                Button {
                    password = ""
                    entry = item
                } label: {
                    HStack {
                        if item.flag("locked") { Image(systemName: "lock") }
                        Text(name(item))
                        Spacer()
                        Text("恢复").foregroundStyle(Color.pine)
                    }.foregroundStyle(Color.ink)
                }
                .disabled(restoring)
            }
        }
        .overlay {
            if model.trash.isEmpty { ContentUnavailableView("回收站是空的", systemImage: "trash") }
        }
        .scrollContentBackground(.hidden).background(Color.paper)
        .navigationTitle("回收站")
        .alert("恢复这条记录？", isPresented: Binding(
            get: { entry != nil }, set: { if !$0 { entry = nil } }
        ), presenting: entry) { selected in
            if selected.flag("locked") { SecureField("独立密码", text: $password) }
            Button("取消", role: .cancel) { password = "" }
            Button("恢复") {
                let key = password
                password = ""
                Task { await restore(selected, password: key) }
            }
        } message: { selected in Text(name(selected)) }
    }

    private func name(_ item: Object) -> String {
        let kind = ["note":"笔记", "row":"数据行", "table":"表格", "asset":"附件"][item.string("kind")] ?? "记录"
        return "\(kind) · \(item.string("id").suffix(8))"
    }

    private func restore(_ item: Object, password: String) async {
        restoring = true
        defer { restoring = false }
        do {
            var request: Object = ["op":"restore", "id":item.string("id"), "rev":item.string("rev")]
            if item.flag("locked") { request["password"] = password }
            _ = try await model.call(request)
            await model.refresh()
        } catch { model.report(error) }
    }
}
