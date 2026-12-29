import SwiftUI

struct LockedTableRows: View {
    @EnvironmentObject private var model: SuiModel
    @State private var selected: ProtectedRow?

    var body: some View {
        let rows = model.lockedRows
        DisclosureGroup {
            ForEach(rows.indices, id: \.self) { index in
                let row = rows[index]
                Button {
                    selected = ProtectedRow(source: row)
                } label: {
                    Label("受保护的记录 \(index + 1)", systemImage: "lock")
                }
            }
            Text("每次打开需输入原密码。这些记录不参与普通表格的汇总和导出。")
                .font(.footnote).foregroundStyle(.secondary)
        } label: {
            Label("加锁记录 · \(rows.count)", systemImage: "lock")
                .foregroundStyle(Color.ink)
        }
        .sheet(item: $selected) { item in UnlockTableRow(item: item) }
    }
}

private struct ProtectedRow: Identifiable {
    let source: Object
    var id: String { source.string("id") }
}

private struct UnlockTableRow: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    let item: ProtectedRow
    @State private var password = ""
    @State private var accessible: (Object, Object)?
    @State private var busy = false
    @State private var issue: String?

    var body: some View {
        Group {
            if let (table, row) = accessible {
                TableEntryForm(table: table, row: row, password: password)
            } else {
                NavigationStack {
                    Form {
                        HStack(spacing: 12) {
                            Image(systemName: "lock.fill").foregroundStyle(Color.pine)
                            SecureField("记录密码", text: $password)
                                .textContentType(.password)
                                .onSubmit(unlock)
                        }.listRowBackground(Color.surface)
                        Button(action: unlock) {
                            Label("解锁", systemImage: "lock.open").font(.headline)
                                .frame(maxWidth: .infinity, minHeight: 30)
                        }.leafGlassAction(prominent: true)
                            .listRowBackground(Color.clear).disabled(password.isEmpty)
                        if busy { ProgressView() }
                        if let issue { Text(issue).foregroundStyle(.red) }
                    }
                    .scrollContentBackground(.hidden).background(Color.paper)
                    .navigationTitle("查看加锁的记录")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("取消") { dismiss() }
                        }
                    }
                    .disabled(busy)
                }
            }
        }.onDisappear { password = ""; accessible = nil }
    }

    private func unlock() {
        guard !password.isEmpty, !busy else { return }
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do {
                let row = try await model.object(["op": "get", "id": item.id, "password": password])
                guard row.string("id") == item.id, row.string("rev") == item.source.string("rev"),
                      row.string("kind") == "row", row.flag("locked"), !row.flag("deleted"),
                      !row.flag("conflict"),
                      let table = model.tables.first(where: { $0.string("id") == row.string("tableId") }),
                      !table.flag("locked"), !table.flag("deleted"), !table.flag("conflict")
                else { throw TableData.Problem.changed }
                accessible = (table, row)
            } catch {
                password = ""
                issue = error.localizedDescription
            }
        }
    }
}
