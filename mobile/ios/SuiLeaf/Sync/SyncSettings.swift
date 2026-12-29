import SwiftUI

/// The same entry points work on an iPhone in portrait and within an iPad split view.
@MainActor
struct SyncSettings: View {
    @EnvironmentObject private var model: SuiModel
    @State private var profile: S3Profile?
    @State private var working = false
    @State private var confirmDisconnect = false
    @State private var editing = false

    private var status: Object { model.status }
    private var configured: Bool { model.hasPassword && status.flag("configured") }
    private var syncing: Bool { status.flag("syncing") }
    private var pending: Int { status["pending"] as? Int ?? 0 }
    private var conflicts: Int { status["conflicts"] as? Int ?? 0 }

    private var symbol: String {
        if !configured { return "iphone" }
        if syncing { return "arrow.triangle.2.circlepath" }
        if conflicts > 0 || !status.string("syncError").isEmpty { return "exclamationmark.icloud.fill" }
        if pending > 0 { return "icloud.and.arrow.up.fill" }
        return status.string("lastSync").isEmpty ? "icloud.fill" : "checkmark.icloud.fill"
    }

    private var overview: some View {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .symbolRenderingMode(.hierarchical)
                .font(.system(.largeTitle, design: .rounded).weight(.medium))
                .foregroundStyle(Color.pine.gradient)
                .contentTransition(.symbolEffect(.replace))
                .accessibilityHidden(true)
            VStack(spacing: 6) {
                Text(summary)
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Color.ink)
                if configured {
                    Text("待上传 \(pending) 项 · \(conflicts) 项冲突")
                        .monospacedDigit()
                        .contentTransition(.numericText())
                } else if !model.hasPassword {
                    Text("请先在设置中添加库密码，再连接 S3 或创建加密备份。")
                        .lineSpacing(3)
                } else {
                    Text("连接自己的 S3 存储，在手机和电脑上继续写。")
                        .lineSpacing(3)
                }
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            Button {
                if configured { submit(["op": "sync"]) }
                else { editing = true }
            } label: {
                HStack(spacing: 7) {
                    if syncing || working { ProgressView().controlSize(.small) }
                    else { Image(systemName: configured ? "arrow.triangle.2.circlepath" : "link") }
                    Text(configured ? (syncing ? "正在同步…" : "立即同步") : "连接 S3")
                        .font(.subheadline.weight(.semibold))
                }
                .padding(.horizontal, 12)
            }
            .controlSize(.large)
            .buttonBorderShape(.capsule)
            .leafGlassAction(prominent: true)
            .disabled(!model.hasPassword || syncing || working)
            .padding(.top, 3)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 12)
        .listRowSeparator(.hidden)
    }

    private var storage: some View {
        Section {
            AutomaticSyncToggle().disabled(working)
            if let profile {
                LabeledContent("存储桶", value: profile.bucket).privacySensitive()
                LabeledContent("目录前缀", value: profile.prefix).privacySensitive()
            }
            Button { editing = true } label: {
                Label("编辑连接", systemImage: "slider.horizontal.3")
            }
            .disabled(syncing || working || profile == nil)
            Button("断开本机连接", role: .destructive) { confirmDisconnect = true }
                .disabled(syncing || working || profile == nil)
        } header: {
            Text("S3 存储").textCase(nil)
        } footer: {
            Text("在前台解锁、恢复联网或保存后自动检查更新。关闭后仍可手动同步。")
        }
        .listRowBackground(Color.surface)
    }

    var body: some View {
        Form {
            Section {
                overview
                if configured {
                    LabeledContent("上次同步", value: dateLabel)
                        .font(.subheadline)
                    if !status.string("syncError").isEmpty {
                        Label(status.string("syncError"), systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange).font(.footnote)
                            .privacySensitive()
                    }
                }
                if conflicts > 0 {
                    NavigationLink {
                        ConflictCenterView()
                    } label: {
                        Label("核对冲突版本", systemImage: "arrow.triangle.branch")
                    }
                    .badge(conflicts)
                }
            } footer: {
                if configured {
                    Text("写入本机后即可离线阅读。云端确认后，其他设备还需同步才能看到改动。")
                }
            }
            .listRowBackground(Color.surface)
            if configured { storage }
            Section {
                NavigationLink {
                    BackupView()
                } label: {
                    SyncOptionLabel(symbol: "archivebox.fill", title: "备份与迁移",
                                    subtitle: model.hasPassword ? "加密备份、导入与导出" : "本机导入与导出")
                }
            } footer: {
                if model.hasPassword {
                    Text("定期将加密备份存放在另一处，便于误删或换机后恢复。")
                }
            }
            .listRowBackground(Color.surface)
        }
        .navigationTitle("同步与备份")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .tint(Color.pine)
        .navigationDestination(isPresented: $editing) {
            S3ConnectionView(original: profile, bootstrap: false)
        }
        .confirmationDialog("断开本机的 S3 连接？", isPresented: $confirmDisconnect, titleVisibility: .visible) {
            Button("移除本机连接", role: .destructive) { submit(["op": "clearSync"]) }
        } message: {
            Text("仅移除此设备保存的同步配置和凭据。本机记录保留，云端文件保持原样。")
        }
        .task(id: editing ? nil : status.string("syncRevision")) {
            if !editing { await readConnection() }
        }
        .refreshable { await readConnection() }
    }

    private var summary: String {
        if !configured { return "仅保存在本机" }
        if syncing { return "正在核对云端版本" }
        if !status.string("syncError").isEmpty { return "同步尚未完成" }
        if conflicts > 0 { return "有版本需要核对" }
        if pending > 0 { return "本机已保存" }
        if status.string("lastSync").isEmpty { return "已配置同步" }
        return "云端已确认"
    }

    private var dateLabel: String {
        let raw = status.string("lastSync")
        if let date = try? Date(raw, strategy: .iso8601) {
            return date.formatted(date: .abbreviated, time: .shortened)
        }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = formatter.date(from: raw) {
            return date.formatted(date: .abbreviated, time: .shortened)
        }
        return raw.isEmpty ? "尚未确认" : raw
    }

    private func readConnection() async {
        let epoch = model.sessionEpoch
        guard model.unlocked else { return }
        do {
            let result = try await model.object(["op": "status"])
            guard model.sessionEpoch == epoch, !Task.isCancelled else { return }
            model.applySyncStatus(result)
            if configured {
                let value = try await model.object(["op": "syncConfig"])
                guard model.sessionEpoch == epoch, !Task.isCancelled else { return }
                profile = S3Profile(value)
            } else {
                profile = nil
            }
        } catch is CancellationError {
            return
        } catch {
            profile = nil
            model.report(error)
        }
    }

    private func submit(_ action: Object) {
        guard !working, model.unlocked, model.hasPassword, !syncing else { return }
        var request = action
        if action.string("op") == "clearSync" {
            guard let profile else { return }
            request["vaultId"] = status.string("vaultId")
            request["syncRevision"] = profile.revision
        }
        working = true
        let epoch = model.sessionEpoch
        Task {
            defer { working = false }
            guard model.sessionEpoch == epoch, model.unlocked, model.hasPassword else { return }
            do {
                let result = try await model.object(request)
                guard model.sessionEpoch == epoch else { return }
                model.applySyncStatus(result)
                await readConnection()
            } catch is CancellationError {
                return
            } catch {
                model.report(error)
            }
        }
    }
}

private struct SyncOptionLabel: View {
    let symbol: String
    let title: String
    let subtitle: String
    @ScaledMetric(relativeTo: .body) private var iconSize: CGFloat = 38

    init(symbol: String, title: String, subtitle: String) {
        self.symbol = symbol
        self.title = title
        self.subtitle = subtitle
    }

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: symbol)
                .font(.title3)
                .foregroundStyle(Color.pine)
                .symbolRenderingMode(.hierarchical)
                .frame(width: min(60, iconSize), height: min(60, iconSize))
                .background(Color.pine.opacity(0.1), in: RoundedRectangle(cornerRadius: 11))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Color.ink)
                Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.vertical, 7)
        .accessibilityElement(children: .combine)
    }
}

struct BootstrapView: View {
    var body: some View {
        List {
            Section {
                VStack(spacing: 14) {
                    Image(systemName: "lock.icloud.fill")
                        .symbolRenderingMode(.hierarchical)
                        .font(.largeTitle.weight(.medium))
                        .imageScale(.large)
                        .foregroundStyle(Color.pine.gradient)
                        .accessibilityHidden(true)
                    Text("恢复你的资料库")
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(Color.ink)
                    Text("在这台设备上打开已有的日记、笔记和收支表。")
                        .font(.subheadline)
                        .lineSpacing(3)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
                .listRowBackground(Color.clear)
            }
            Section {
                NavigationLink {
                    S3ConnectionView(original: nil, bootstrap: true)
                } label: {
                    SyncOptionLabel(symbol: "icloud.and.arrow.down.fill", title: "从 S3 接入",
                                    subtitle: "使用原设备的存储设置和库密码")
                }
                NavigationLink {
                    BackupRestoreView()
                } label: {
                    SyncOptionLabel(symbol: "archivebox.fill", title: "从加密备份恢复",
                                    subtitle: "选择文件，用库密码或恢复码打开")
                }
            } footer: {
                Text("恢复后，单独加锁的笔记依然需要原来的密码。")
            }
            .listRowBackground(Color.surface)
        }
        .navigationTitle("接入已有的库")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .tint(Color.pine)
    }
}

struct SyncPreference: Equatable {
    let vault: String
    let revision: String

    init?(_ status: Object) {
        vault = status.string("vaultId")
        revision = status.string("syncRevision")
        guard status.flag("unlocked"), status.flag("configured"), status.flag("hasPassword"),
              !status.flag("syncing"), !vault.isEmpty, !revision.isEmpty else { return nil }
    }

    func command(_ enabled: Bool) -> Object {
        ["op":"setAutoSync", "autoSync":enabled, "vaultId":vault, "syncRevision":revision]
    }
}

struct AutomaticSyncToggle: View {
    @EnvironmentObject private var model: SuiModel
    @State private var saving = false
    @State private var issue: String?

    var body: some View {
        let target = SyncPreference(model.status)
        Toggle(isOn: Binding(get: { model.status.flag("autoSync") }, set: { enabled in
            if let target { toggle(enabled, on: target) }
        })) {
            Label("自动同步", systemImage: "arrow.triangle.2.circlepath")
        }
        .disabled(saving || target == nil || model.locking || model.changingAccess)
        .accessibilityHint("仅控制本机前台的自动同步")
        if let issue {
            Text(issue).font(.footnote).foregroundStyle(.red)
        }
    }

    private func toggle(_ enabled: Bool, on target: SyncPreference) {
        guard !saving, enabled != model.status.flag("autoSync") else { return }
        let epoch = model.sessionEpoch
        saving = true
        issue = nil
        Task { @MainActor in
            defer { saving = false }
            guard model.unlocked, !model.locking, !model.sealedFailure,
                  model.sessionEpoch == epoch, SyncPreference(model.status) == target else { return }
            do {
                let next = try await model.object(target.command(enabled))
                guard model.sessionEpoch == epoch, model.unlocked, !model.locking else { return }
                guard next.string("vaultId") == target.vault, next.flag("autoSync") == enabled,
                      !next.string("syncRevision").isEmpty else {
                    throw HostError("设备同步配置已变更，请刷新后核对。")
                }
                if model.status.string("syncRevision") == target.revision {
                    model.applySyncStatus(next)
                }
            } catch is CancellationError {
                return
            } catch {
                guard model.sessionEpoch == epoch, model.unlocked, !model.locking else { return }
                issue = error.localizedDescription
                await model.refresh()
            }
        }
    }
}
