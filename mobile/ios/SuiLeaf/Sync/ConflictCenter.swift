import SwiftUI

struct ConflictBatch: Identifiable {
    struct Choice: Identifiable {
        let id: String
        let locked: Bool
        let deleted: Bool
    }

    let id: String
    let kind: String
    let revision: String
    let choices: [Choice]
    let needsPassword: Bool

    init(_ info: Object) {
        id = info.string("id")
        kind = info.string("kind")
        revision = info.string("rev")
        choices = info.items("choices").map {
            Choice(id: $0.string("rev"), locked: $0.flag("locked"), deleted: $0.flag("deleted"))
        }
        needsPassword = info.flag("locked") || choices.contains(where: \.locked)
    }

    var label: String {
        switch kind {
        case "note": return "笔记"
        case "row": return "表格记录"
        case "table": return "表格定义"
        case "asset": return "附件"
        default: return "记录"
        }
    }

    func request(_ action: String, choice: Choice, password: String,
                 passwords: [String: String] = [:]) -> Object {
        var request: Object = ["id": id, "op": action, "rev": choice.id]
        if action == "resolve" {
            request["rev"] = revision
            request["chosenRev"] = choice.id
        }
        if needsPassword {
            request["password"] = password
            let locked = Set(choices.filter(\.locked).map(\.id))
            let overrides = passwords.filter { locked.contains($0.key) && !$0.value.isEmpty }
            if !overrides.isEmpty { request["passwords"] = overrides }
        }
        return request
    }
}

@MainActor
struct ConflictCenterView: View {
    @EnvironmentObject private var model: SuiModel
    @State private var conflicts: [ConflictBatch] = []
    @State private var loading = true
    @State private var failed = false

    var body: some View {
        List {
            if conflicts.isEmpty {
                if loading {
                    ProgressView().frame(maxWidth: .infinity)
                } else if failed {
                    Button {
                        Task { await reload() }
                    } label: {
                        Label("重新加载冲突", systemImage: "arrow.clockwise")
                    }
                    .leafGlassAction()
                } else {
                    ContentUnavailableView("暂无待处理版本", systemImage: "checkmark.circle")
                }
            } else {
                Section {
                    ForEach(conflicts) { conflict in
                        NavigationLink {
                            ConflictDetail(conflict: conflict)
                        } label: {
                            HStack(spacing: 12) {
                                Image(systemName: conflict.needsPassword ? "lock.fill" : "arrow.triangle.branch")
                                    .font(.headline)
                                    .foregroundStyle(Color.pine)
                                    .frame(width: 38, height: 38)
                                    .background(Color.pine.opacity(0.1), in: Circle())
                                    .accessibilityLabel(conflict.needsPassword ? "已加锁" : "待核对")
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(conflict.label)
                                        .font(.body.weight(.medium))
                                        .foregroundStyle(Color.ink)
                                    Text("\(conflict.choices.count) 个版本 · \(conflict.id.prefix(10))")
                                        .font(.subheadline).foregroundStyle(.secondary)
                                        .monospacedDigit()
                                }
                            }
                            .padding(.vertical, 5)
                        }
                    }
                } header: {
                    Text("待核对 · \(conflicts.count)")
                } footer: {
                    Text("查看每个候选版本后再选择要保留的内容。无法判断时，请先返回，所有版本会保留。")
                }
                .listRowBackground(Color.surface)
            }
        }
        .navigationTitle("同步冲突")
        .navigationBarTitleDisplayMode(.inline)
        .tint(Color.pine)
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .task(id: model.generation) { await reload() }
        .refreshable { await reload() }
    }

    private func reload() async {
        guard model.unlocked else { return }
        let epoch = model.sessionEpoch
        loading = true
        defer { loading = false }
        do {
            let result = try await model.call(["op": "conflicts"])
            guard !Task.isCancelled, model.sessionEpoch == epoch else { return }
            guard let rows = result as? [Object] else {
                failed = true
                return
            }
            conflicts = rows.map(ConflictBatch.init)
            failed = false
        } catch is CancellationError {
            return
        } catch {
            failed = true
            model.report(error)
        }
    }
}

@MainActor
private struct ConflictDetail: View {
    let conflict: ConflictBatch
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var selected: ConflictBatch.Choice?
    @State private var previews: [String: String] = [:]
    @State private var password = ""
    @State private var separate = false
    @State private var overrides: [String: String] = [:]
    @State private var busy = false
    @State private var visibilityToken = UUID()

    var body: some View {
        Form {
            if conflict.needsPassword {
                Section {
                    SecureField(separate ? "默认及最终密码" : "单篇密码", text: $password)
                        .onChange(of: password) { _, _ in invalidatePreviews() }
                    Toggle("各版本使用不同密码", isOn: $separate)
                        .onChange(of: separate) { _, _ in
                            overrides.removeAll()
                            invalidatePreviews()
                        }
                    if separate {
                        ForEach(conflict.choices.filter(\.locked)) { choice in
                            SecureField("版本 \(choice.id.prefix(10)) 的原密码", text: Binding(
                                get: { overrides[choice.id] ?? "" },
                                set: {
                                    overrides[choice.id] = $0
                                    invalidatePreviews()
                                }
                            ))
                        }
                    }
                } header: {
                    Label("版本保护", systemImage: "lock.fill")
                } footer: {
                    Text(separate ? "留空的版本使用默认密码。确认采用后，记录将使用上方的最终密码。"
                         : "此记录存在已加锁版本，核对前请先输入密码。")
                }
                .listRowBackground(Color.surface)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .disabled(busy)
            }
            ForEach(conflict.choices) { choice in
                Section {
                    if let text = previews[choice.id] {
                        Text(verbatim: text)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .font(.body)
                            .lineSpacing(5)
                            .foregroundStyle(Color.ink)
                            .padding(.vertical, 6)
                        Button {
                            selected = choice
                        } label: {
                            Label(choice.deleted ? "保留删除状态" : "使用此版本",
                                  systemImage: choice.deleted ? "trash" : "checkmark")
                                .font(.subheadline.weight(.semibold))
                        }
                        .leafGlassAction(prominent: !choice.deleted)
                        .tint(choice.deleted ? .red : Color.pine)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .disabled(busy)
                    } else {
                        Button {
                            perform(choice, resolve: false)
                        } label: {
                            Label(choice.deleted ? "核对删除状态" : "载入此版本",
                                  systemImage: choice.deleted ? "trash" : "doc.text.magnifyingglass")
                                .font(.subheadline.weight(.medium))
                        }
                        .leafGlassAction()
                        .disabled(busy || (conflict.needsPassword && password.isEmpty))
                    }
                } header: {
                    Label("版本 \(choice.id.prefix(10))", systemImage: choice.locked ? "lock.fill" : "doc.on.doc")
                        .textCase(nil)
                        .monospacedDigit()
                }
                .listRowBackground(Color.surface)
            }
            if busy {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .tint(Color.pine)
        .privacySensitive()
        .disabled(model.status.flag("syncing"))
        .onChange(of: model.status.flag("syncing")) { _, active in
            if active { clear() }
        }
        .scrollContentBackground(.hidden)
        .background(Color.paper)
        .navigationTitle("核对" + conflict.label)
        .navigationBarTitleDisplayMode(.inline)
        .alert(item: $selected) { choice in
            let question = choice.deleted ? "确认采用删除状态？" : "采用这个版本？"
            return Alert(
                title: Text(question),
                message: Text("版本 \(choice.id.prefix(10)) 将成为当前内容，结果会在下次同步后传到其他设备。"),
                primaryButton: .default(Text("确认采用")) { perform(choice, resolve: true) },
                secondaryButton: .cancel(Text("再核对"))
            )
        }
        .onDisappear { clear() }
        .onChange(of: phase) { _, scene in
            if scene == .background { clear() }
        }
    }

    private func clear() {
        password = ""
        separate = false
        overrides.removeAll()
        invalidatePreviews()
    }

    private func invalidatePreviews() {
        selected = nil
        previews.removeAll()
        visibilityToken = UUID()
    }

    private func perform(_ choice: ConflictBatch.Choice, resolve: Bool) {
        guard !busy, model.unlocked, !model.locking, !model.sealedFailure,
              !model.status.flag("syncing"), phase == .active else { return }
        if resolve && previews[choice.id] == nil { return }
        if choice.deleted && !resolve {
            previews[choice.id] = "该版本标记为已删除。采用此状态后，它将保留在回收站。"
            return
        }
        let epoch = model.sessionEpoch
        let token = visibilityToken
        let request = conflict.request(resolve ? "resolve" : "getRevision", choice: choice,
                                       password: password, passwords: separate ? overrides : [:])
        busy = true
        Task {
            defer { busy = false }
            guard epoch == model.sessionEpoch, token == visibilityToken else { return }
            do {
                let record = try await model.object(request)
                guard epoch == model.sessionEpoch, token == visibilityToken else { return }
                if resolve {
                    clear()
                    dismiss()
                    await model.refresh()
                } else {
                    let latest = try await model.call(["op": "conflicts"]) as? [Object]
                    guard epoch == model.sessionEpoch, token == visibilityToken else { return }
                    guard record.string("id") == conflict.id, record.string("rev") == choice.id,
                          latest?.contains(where: {
                              $0.string("id") == conflict.id && $0.string("rev") == conflict.revision
                          }) == true else {
                        clear()
                        dismiss()
                        await model.refresh()
                        return
                    }
                    previews[choice.id] = Self.preview(record)
                }
            } catch is CancellationError {
                return
            } catch {
                guard epoch == model.sessionEpoch, token == visibilityToken else { return }
                model.report(error)
            }
        }
    }

    private static func preview(_ value: Object) -> String {
        if value.flag("deleted") { return "记录已删除" }
        if value.string("kind") == "note" {
            return [value.string("updatedAt"), value.string("title"), value.string("body")]
                .filter { !$0.isEmpty }.joined(separator: "\n\n")
        }
        let excluded: Set<String> = ["id", "kind", "rev", "password", "passwords", "locked", "base64", "deleted", "conflict"]
        return value.keys.sorted().compactMap { key -> String? in
            guard !excluded.contains(key), let field = value[key] else { return nil }
            return "\(key)　\(String(describing: field))"
        }.joined(separator: "\n")
    }
}
