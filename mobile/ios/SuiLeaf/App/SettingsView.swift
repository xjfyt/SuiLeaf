import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @State private var access: CredentialDestination?
    @State private var preparingRestore = false
    @State private var restoreError: String?
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        Form {
            Section {
                HStack(spacing: 16) {
                    Image(systemName: model.autoOpen ? "iphone" : "lock.shield.fill")
                        .font(.largeTitle).symbolRenderingMode(.hierarchical)
                        .foregroundStyle(Color.pine)
                        .frame(width: 64, height: 64).accessibilityHidden(true)
                        .background(Color.pine.opacity(0.10), in: Circle())
                    VStack(alignment: .leading, spacing: 5) {
                        Text(model.autoOpen ? "本机笔记" : "加密笔记库").font(.title3.weight(.semibold)).foregroundStyle(Color.ink)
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
                if model.hasPassword && model.status.flag("configured") {
                    AutomaticSyncToggle()
                }
                if model.canRestore {
                    Button {
                        prepareRestore()
                    } label: {
                        HStack {
                            Label("从备份或 S3 恢复", systemImage: "arrow.down.circle")
                            Spacer()
                            if preparingRestore { ProgressView() }
                        }
                    }
                    .disabled(preparingRestore || model.locking)
                    if let restoreError { Text(restoreError).font(.footnote).foregroundStyle(.red) }
                }
                NavigationLink {
                    RecycleBin()
                } label: {
                    Label("回收站", systemImage: "trash")
                }.badge(model.trash.count)
            }
            .listRowBackground(Color.surface)
            AppearanceControls()
            AccessSettings(destination: $access)
            Section {
                LabeledContent {
                    Text((Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "—")
                } label: {
                    Label("版本", systemImage: "info.circle")
                }
            } footer: {
                Text(model.hasPassword
                     ? "笔记库不随系统备份迁移。请将加密备份与恢复码分开保管。"
                     : "笔记仅保存在本机。设置主密码后可启用加密备份和设备同步。")
            }
            .listRowBackground(Color.surface)
        }
        .navigationDestination(item: $access) { route in
            CredentialForm(action: route.action, vaultID: route.vaultID, epoch: route.epoch)
        }
        .navigationTitle("设置")
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button { dismiss() } label: { Label("关闭设置", systemImage: "xmark") }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .interactiveDismissDisabled(preparingRestore || model.changingAccess)
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden).background(Color.paper)
        .animation(still ? nil : .snappy(duration: 0.24), value: model.autoOpen)
        .disabled(preparingRestore)
        .onAppear {
            do { try DeviceUnlock.retireLegacyIfNeeded() }
            catch { model.report(error) }
        }
    }

    private func prepareRestore() {
        guard model.unlocked, !model.locking, !model.sealedFailure,
              model.canRestore, !preparingRestore else { return }
        let epoch = model.sessionEpoch
        preparingRestore = true
        restoreError = nil
        Task { @MainActor in
            defer { preparingRestore = false }
            guard epoch == model.sessionEpoch, model.canRestore else { return }
            do {
                try await model.prepareRestore()
            } catch is CancellationError {
                return
            } catch {
                guard epoch == model.sessionEpoch, model.unlocked else { return }
                restoreError = error.localizedDescription
            }
        }
    }
}

private struct RecycleBin: View {
    @EnvironmentObject private var model: SuiModel
    @State private var entry: Object?
    @State private var password = ""
    @State private var restoring = false
    @State private var batch: TreeUndo?
    @State private var restoreIssue: String?

    var body: some View {
        let items = model.trash
        List {
            if let undo = model.treeUndo, undo.count > 1 {
                Button("恢复上次移入的 \(undo.count) 项", systemImage: "arrow.uturn.backward") {
                    batch = undo
                }.disabled(restoring)
            }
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
        .alert("恢复上次移入的全部内容？", isPresented: Binding(
            get: { batch != nil }, set: { if !$0 { batch = nil } }
        ), presenting: batch) { selected in
            Button("取消", role: .cancel) {}
            Button("恢复") {
                restoring = true
                Task { @MainActor in
                    defer { restoring = false }
                    do { try await model.undoTrash(selected) }
                    catch is CancellationError { return }
                    catch { restoreIssue = error.localizedDescription }
                }
            }
        } message: { selected in Text("将一起恢复 \(selected.count) 项。") }
        .alert("无法恢复", isPresented: Binding(
            get: { restoreIssue != nil }, set: { if !$0 { restoreIssue = nil } }
        )) { Button("知道了") {} } message: { Text(verbatim: restoreIssue ?? "") }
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
        let kind = ["note":"笔记", "notebook":"笔记本", "row":"数据行", "table":"表格", "asset":"附件"][item.string("kind")] ?? "记录"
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
