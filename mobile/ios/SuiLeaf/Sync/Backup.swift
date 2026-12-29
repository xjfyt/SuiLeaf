import SwiftUI
import UniformTypeIdentifiers

private struct TransferIntro: View {
    let symbol: String
    let title: String
    let detail: String

    var body: some View {
        VStack(spacing: 9) {
            Image(systemName: symbol)
                .font(.system(.largeTitle, design: .rounded, weight: .medium))
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(Color.pine)
                .padding(14)
                .background(Color.pine.opacity(0.09), in: Circle())
                .accessibilityHidden(true)
            Text(title).font(.title3.weight(.semibold)).foregroundStyle(Color.ink)
                .accessibilityAddTraits(.isHeader)
            Text(detail).font(.subheadline).foregroundStyle(.secondary).lineSpacing(3)
        }
        .multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity)
        .padding(.top, 10)
    }
}

private struct TransferSource: View {
    let title: String
    let symbol: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: symbol).font(.body.weight(.medium))
                    .foregroundStyle(Color.pine).frame(width: 26)
                    .accessibilityHidden(true)
                Text(title).foregroundStyle(Color.ink)
                Spacer(minLength: 4)
                Image(systemName: "chevron.forward").font(.caption.weight(.semibold))
                    .foregroundStyle(.tertiary).accessibilityHidden(true)
            }
            .frame(minHeight: 38)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

@MainActor
struct BackupView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var picker = false
    @State private var confirmExport = false
    @State private var mode = BackupFiles.Transfer.backup
    @State private var pickerEpoch = -1
    @State private var progress: String?
    @State private var preview: BackupFiles.Preview?
    @State private var receipt: TransferReceipt?

    var body: some View {
        Form {
            if let receipt {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Label(receipt.title, systemImage: receipt.warning ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                            .foregroundStyle(receipt.warning ? Color.orange : Color.pine).font(.headline)
                        Text(receipt.detail).font(.subheadline).foregroundStyle(.secondary)
                            .lineSpacing(3).textSelection(.enabled)
                    }
                    .padding(.vertical, 6)
                    if let report = receipt.report { ImportReport(report: report) }
                }
                .listRowBackground(Color.surface)
                .privacySensitive()
            }
            if let preview {
                Section {
                    Label(preview.source.lastPathComponent, systemImage: "folder.fill")
                        .foregroundStyle(Color.pine).font(.headline)
                    ImportReport(report: preview.report)
                } header: {
                    Text(preview.format == .siyuan ? "思源预检" : "Markdown 预检")
                } footer: {
                    Text("核对后写入当前库。已存在的记录将跳过，原文件保留。")
                }
                .listRowBackground(Color.surface)
                .privacySensitive()
            } else {
                sources
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 8) {
            if let progress {
                HStack(spacing: 12) {
                    ProgressView()
                    Text(progress).font(.subheadline.weight(.medium))
                }
                .padding(.horizontal, 24).padding(.vertical, 14)
                .leafGlassSurface(radius: 26)
                .padding(.bottom, 8)
            } else if let preview {
                importActions(preview)
            }
        }
        .disabled(progress != nil || !model.unlocked)
        .navigationBarBackButtonHidden(progress != nil)
        .navigationTitle(preview == nil ? "备份与迁移" : "确认导入")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .tint(Color.pine)
        .alert("导出未加密的资料？", isPresented: $confirmExport) {
            Button("取消", role: .cancel) {}
            Button("选择导出目录", role: .destructive) { choose(.export) }
        } message: {
            Text("能访问目标目录的人员或云盘应用都可以阅读这份副本。以后给原笔记加锁也无法保护已导出的资料。")
        }
        .fileImporter(isPresented: $picker, allowedContentTypes: [.folder]) { result in
            guard pickerEpoch == model.sessionEpoch, model.unlocked else { return }
            switch result {
            case .success(let url): start(mode, directory: url, epoch: pickerEpoch)
            case .failure(let error):
                if (error as NSError).code != NSUserCancelledError { model.report(BackupFiles.Failure.selection) }
            }
        }
        .onChange(of: model.sessionEpoch) {
            picker = false
            confirmExport = false
            preview = nil
            receipt = nil
        }
    }

    @ViewBuilder
    private var sources: some View {
        Section {
            VStack(spacing: 20) {
                TransferIntro(
                    symbol: "lock.shield.fill", title: "保留一份完整副本",
                    detail: model.hasPassword
                        ? "将笔记、表格、附件和历史版本存为加密文件，换机时可用主密码或离线恢复码还原。"
                        : "请先在设置中添加库密码，再创建加密备份。"
                )
                Button { choose(.backup) } label: {
                    Label("创建加密备份", systemImage: "archivebox")
                        .font(.headline).frame(maxWidth: .infinity)
                }
                .controlSize(.large)
                .leafGlassAction(prominent: true)
                .disabled(!model.hasPassword)
            }
            .padding(.vertical, 8)
        } footer: {
            if model.hasPassword { Text("请将 .suileaf 文件与恢复码分开保管。") }
        }
        .listRowBackground(Color.surface)

        Section {
            TransferSource(title: "思源工作空间", symbol: "books.vertical") { choose(.siyuan) }
            TransferSource(title: "Markdown 文件夹", symbol: "folder") { choose(.markdown) }
        } header: {
            Text("从本机导入")
        } footer: {
            Text("请先下载完整目录。使用思源时，选择已停止写入的工作空间副本。预检后再确认导入。")
        }
        .listRowBackground(Color.surface)

        Section {
            TransferSource(title: "导出明文副本", symbol: "square.and.arrow.up") { confirmExport = true }
        } header: {
            Text("开放格式")
        } footer: {
            Text("导出 Markdown、附件、CSV 和 JSON。跳过已锁定、已删除和冲突记录。")
        }
        .listRowBackground(Color.surface)
    }

    private func importActions(_ preview: BackupFiles.Preview) -> some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(spacing: 12))
            : AnyLayout(HStackLayout(spacing: 12))
        return LeafGlassGroup(spacing: 12) {
            layout {
                Button("取消", role: .cancel) { self.preview = nil }
                    .leafGlassAction()
                    .accessibilityLabel("取消导入")
                Button { commit(preview) } label: {
                    Text(preview.report.flag("incomplete") ? "仅导入可读项目" : "确认导入")
                        .multilineTextAlignment(.center).frame(maxWidth: .infinity)
                }
                .leafGlassAction(prominent: true)
            }
            .controlSize(.large)
        }
        .frame(maxWidth: 480)
        .padding(.horizontal, 20)
        .padding(.bottom, 8)
    }

    private func choose(_ transfer: BackupFiles.Transfer) {
        guard model.unlocked, progress == nil, transfer != .backup || model.hasPassword else { return }
        pickerEpoch = model.sessionEpoch
        mode = transfer
        picker = true
    }

    private func start(_ transfer: BackupFiles.Transfer, directory: URL, epoch: Int) {
        guard progress == nil else { return }
        progress = transfer.importing ? "正在核对文件…" : "正在写入新副本…"
        receipt = nil
        Task {
            defer { progress = nil }
            guard model.sessionEpoch == epoch, model.unlocked, transfer != .backup || model.hasPassword else { return }
            do {
                let input = transfer.request(in: directory)
                let report = try await BackupFiles.access(directory) { try await model.object(input) }
                guard model.sessionEpoch == epoch, model.unlocked else { return }
                if transfer.importing {
                    let draft = BackupFiles.Preview(source: directory, format: transfer, report: report, epoch: epoch)
                    _ = try draft.request(at: epoch)
                    preview = draft
                } else {
                    let filename = URL(fileURLWithPath: input.string("path")).lastPathComponent
                    receipt = .saved(transfer, filename: filename, report: report)
                }
            } catch is CancellationError {
                return
            } catch {
                if epoch == model.sessionEpoch { model.report(error) }
            }
        }
    }

    private func commit(_ selected: BackupFiles.Preview) {
        guard progress == nil else { return }
        progress = "正在导入…"
        Task {
            defer { progress = nil }
            guard selected.epoch == model.sessionEpoch, model.unlocked else { return }
            do {
                let input = try selected.request(at: model.sessionEpoch)
                let response = try await BackupFiles.access(selected.source) { try await model.object(input) }
                guard selected.epoch == model.sessionEpoch, model.unlocked else { return }
                preview = nil
                receipt = .imported(response)
                await model.refresh()
            } catch is CancellationError {
                return
            } catch {
                guard selected.epoch == model.sessionEpoch, model.unlocked else { return }
                // 失败后重新预检，以免复用已失效的来源指纹。
                preview = nil
                model.report(error)
                await model.refresh()
            }
        }
    }
}

private struct TransferReceipt {
    let title: String
    let detail: String
    let warning: Bool
    var report: Object?

    static func saved(_ transfer: BackupFiles.Transfer, filename: String, report: Object) -> Self {
        if transfer == .backup {
            let bytes = (report["bytes"] as? NSNumber)?.int64Value ?? 0
            let size = ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
            return Self(title: "已写入加密备份", detail: "\(filename)\n\(report["revisions"] as? Int ?? 0) 个版本 · \(size)", warning: false)
        }
        let fields = [
            ("notes", "笔记"), ("tables", "表格"), ("rows", "记录"), ("assets", "附件"),
            ("skipped", "跳过"), ("excludedLocked", "锁定"), ("deleted", "已删除"),
            ("conflicts", "冲突"), ("missingAssets", "缺失附件"), ("formulaErrors", "公式错误"),
            ("unsupported", "未知类型"), ("excludedRelated", "受限关联"),
            ("orphanAssets", "未关联附件"), ("oversizedAssets", "超出大小限制的附件"),
            ("csvSkipped", "未导出 CSV")
        ]
        let details = fields.compactMap { key, label in
            guard let value = report[key] as? Int, value > 0 else { return nil as String? }
            return "\(label) \(value)"
        }
        let warning = report.flag("incomplete") || (report["skipped"] as? Int ?? 0) > 0
        return Self(title: warning ? "明文副本有未导出项" : "已导出明文副本",
                    detail: ([filename] + details).joined(separator: " · "), warning: warning)
    }

    static func imported(_ response: Object) -> Self {
        let report = response["report"] as? Object
        let count = response["imported"] as? Int ?? 0
        let skipped = response["skipped"] as? Int ?? 0
        let counts = report?["counts"] as? Object
        let existing = counts?["alreadyPresent"] as? Int ?? 0
        let warning = skipped > existing || report?.flag("incomplete") == true
        return Self(title: warning ? "导入后有待核对项" : "导入完成",
                    detail: "新增 \(count) 项 · 已存在 \(existing) 项 · 另跳过 \(max(0, skipped - existing)) 项",
                    warning: warning, report: report)
    }
}

private struct ImportReport: View {
    let report: Object
    private var issues: [Object] { report.items("issues") }
    @ScaledMetric(relativeTo: .body) private var columnWidth: CGFloat = 116

    private func metric(_ label: String, count: Int) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(count, format: .number)
                .font(.title2.weight(.semibold).monospacedDigit())
                .foregroundStyle(Color.ink)
                .contentTransition(.numericText())
            Text(label).font(.subheadline).foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    var body: some View {
        if let counts = report["counts"] as? Object {
            let notes = counts["notes"] as? Int ?? 0
            let tables = counts["tables"] as? Int ?? 0
            let rows = counts["rows"] as? Int ?? 0
            let assets = counts["assets"] as? Int ?? 0
            LazyVGrid(columns: [GridItem(.adaptive(minimum: columnWidth), alignment: .leading)], spacing: 16) {
                metric("笔记", count: notes)
                metric("附件", count: assets)
                metric("数据表", count: tables)
                metric("表格记录", count: rows)
            }
            .padding(.vertical, 8)
        }
        if report.flag("incomplete") {
            Label("部分项目无法完整迁移，请保留原件。", systemImage: "exclamationmark.triangle")
                .font(.footnote).foregroundStyle(.orange)
        }
        if !issues.isEmpty {
            DisclosureGroup("查看 \(issues.count) 条提示") {
                ForEach(issues.indices, id: \.self) { index in
                    let item = issues[index]
                    VStack(alignment: .leading) {
                        Text(Self.labels[item.string("code")] ?? "需要核对")
                        Text(item.string("source")).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    static let labels = [
        "unreadableFolder": "无法读取目录", "unreadableFile": "无法读取文件", "fileTooLarge": "超出大小限制",
        "changedFile": "文件在读取时发生变化", "unsafePath": "路径超出授权范围", "invalidJson": "格式异常",
        "invalidDocument": "无法解析文档", "invalidUtf8": "文本编码异常", "encryptedNotebook": "加密笔记本需先解锁导出",
        "missingAsset": "附件未找到", "blockedAsset": "未读取外部附件", "missingParent": "父文档未找到",
        "duplicateId": "标识重复", "ambiguousDate": "日期存在歧义", "sameDay": "同日多篇将并列保留",
        "missingTable": "缺少表格定义", "unreferencedTable": "未匹配到嵌入块的表格", "missingReference": "引用未找到",
        "unsupportedNode": "暂不支持的块", "unsupportedRule": "暂不支持的规则"
    ]
}

@MainActor
struct BackupRestoreView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var picker = false
    @State private var pickerEpoch = -1
    @State private var source: URL?
    @State private var credentials = BackupFiles.RestoreCredentials()
    @State private var working = false

    var body: some View {
        Form {
            Section {
                VStack(spacing: 20) {
                    TransferIntro(
                        symbol: "arrow.down.doc.fill",
                        title: source == nil ? "选择加密备份" : "已选择备份",
                        detail: source?.lastPathComponent ?? "从「文件」中选取已下载到本机的 .suileaf 文件。"
                    )
                    .privacySensitive()
                    Button {
                        pickerEpoch = model.sessionEpoch
                        picker = true
                    } label: {
                        Label(source == nil ? "选择加密备份文件" : "重新选择文件", systemImage: "folder")
                            .font(.headline).frame(maxWidth: .infinity)
                    }
                    .controlSize(.large)
                    .leafGlassAction(prominent: source == nil)
                }
                .padding(.vertical, 8)
            }
            .listRowBackground(Color.surface)
            if source != nil {
                verification
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 8) {
            if source != nil {
                Button(action: restore) {
                    HStack {
                        if working { ProgressView() }
                        Text(working ? "正在校验并恢复…" : "恢复到此设备").font(.headline)
                    }
                    .frame(maxWidth: .infinity)
                }
                .controlSize(.large)
                .leafGlassAction(prominent: true)
                .disabled(!credentials.valid)
                .frame(maxWidth: 480)
                .padding(.horizontal, 20)
                .padding(.bottom, 8)
            }
        }
        .disabled(working || model.status.flag("exists"))
        .navigationBarBackButtonHidden(working)
        .navigationTitle("从备份恢复")
        .navigationBarTitleDisplayMode(.inline)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .background(Color.paper)
        .tint(Color.pine)
        .fileImporter(isPresented: $picker, allowedContentTypes: [.data]) { result in
            guard model.sessionEpoch == pickerEpoch, !model.status.flag("exists") else { return }
            switch result {
            case .success(let file):
                source = file
                credentials = .init()
            case .failure(let error):
                if (error as NSError).code != NSUserCancelledError { model.report(BackupFiles.Failure.selection) }
            }
        }
        .onChange(of: model.sessionEpoch) { clear() }
        .onChange(of: scenePhase) { if scenePhase == .background { clear() } }
        .onDisappear { if !picker { clear() } }
    }

    private var methodPicker: some View {
        Picker("验证方式", selection: $credentials.usingCode) {
            Text("主密码").tag(false)
            Text("离线恢复码").tag(true)
        }
        .onChange(of: credentials.usingCode) {
            credentials = .init(usingCode: credentials.usingCode)
        }
    }

    private var verification: some View {
        Section {
            if typeSize.isAccessibilitySize {
                methodPicker.pickerStyle(.menu)
            } else {
                methodPicker.pickerStyle(.segmented)
            }
            if credentials.usingCode {
                SecureField("离线恢复码", text: $credentials.code).textContentType(.oneTimeCode)
                SecureField("新主密码，至少 8 个字符", text: $credentials.password).textContentType(.newPassword)
                SecureField("再次输入新主密码", text: $credentials.confirmation).textContentType(.newPassword)
                if !credentials.confirmation.isEmpty && credentials.password != credentials.confirmation {
                    Label("两次输入的密码不一致", systemImage: "exclamationmark.circle")
                        .font(.footnote).foregroundStyle(.red)
                }
            } else {
                SecureField("备份时的主密码", text: $credentials.password).textContentType(.password)
            }
        } header: {
            Text("身份验证")
        } footer: {
            Text("恢复后，独立加锁的笔记仍需原单篇密码。")
        }
        .listRowBackground(Color.surface)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .privacySensitive()
    }

    private func clear() {
        pickerEpoch = -1
        credentials = .init()
        source = nil
    }

    private func restore() {
        guard let file = source, let request = credentials.request(for: file),
              !working, !model.status.flag("exists"),
              pickerEpoch == model.sessionEpoch else { return }
        let epoch = model.sessionEpoch
        credentials = .init(usingCode: credentials.usingCode)
        working = true
        Task {
            defer { working = false }
            guard epoch == model.sessionEpoch, !model.status.flag("exists") else { return }
            do {
                _ = try await BackupFiles.access(file) { try await model.object(request) }
                guard epoch == model.sessionEpoch else { return }
                await model.didUnlock()
            } catch is CancellationError {
                return
            } catch {
                guard epoch == model.sessionEpoch else { return }
                await model.refreshAfterRecoveryError()
                if epoch == model.sessionEpoch { model.report(error) }
            }
        }
    }
}
