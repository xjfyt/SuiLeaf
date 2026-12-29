import SwiftUI

struct LedgerEntrySheet: View {
    let date: String
    let noteID: String?
    let password: String?

    init(date: String, noteID: String?, password: String? = nil) {
        self.date = date
        self.noteID = noteID
        self.password = password
    }

    var body: some View {
        TableEntryForm(
            table: ["id": "ledger"],
            row: ["date": TableData.date(date) == nil ? TableData.day() : date, "noteId": noteID ?? ""],
            password: password
        )
    }
}

struct TableEntryForm: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.dismiss) private var dismiss
    let table: Object
    let password: String?
    @State private var draft: Object
    @State private var saving = false
    @State private var error: String?
    @State private var deleting = false
    @State private var dirty = false
    @State private var discard = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .headline) private var currencyWidth: CGFloat = 67

    init(table: Object, row: Object = [:], password: String? = nil) {
        self.table = table
        self.password = password
        var values = row
        if table.string("id") == "ledger", values.string("id").isEmpty {
            values["direction"] = "expense"
            values["date"] = values["date"] ?? TableData.day()
            values["category"] = "餐饮"
        }
        if values.string("currency").isEmpty && (
            table.string("id") == "ledger" || table.items("columns").contains { $0.string("kind") == "money" }
        ) {
            values["currency"] = "CNY"
        }
        _draft = State(initialValue: values)
    }

    private var editing: Bool { !draft.string("id").isEmpty }
    private var ledger: Bool { table.string("id") == "ledger" }
    private var incoming: Bool { draft.string("direction") == "income" }
    private var categories: [String] {
        incoming ? ["工资", "奖金", "报销", "其他"] : ["餐饮", "交通", "居家", "购物", "健康", "其他"]
    }

    var body: some View {
        NavigationStack {
            Form {
                if ledger { ledgerFields } else { dataFields }
                if editing {
                    Section {
                        Button("移入回收站", systemImage: "trash", role: .destructive) { deleting = true }
                            .confirmationDialog("将此行移入回收站？", isPresented: $deleting, titleVisibility: .visible) {
                                Button("移入回收站", role: .destructive) { submit(delete: true) }
                            }
                    }
                }
            }
            .scrollContentBackground(.hidden).background(Color.paper)
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(editing ? "编辑记录" : (ledger ? "记一笔" : "添加一行"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消", systemImage: "xmark") { if dirty { discard = true } else { dismiss() } }
                        .labelStyle(.iconOnly)
                        .confirmationDialog("放弃未保存的修改？", isPresented: $discard, titleVisibility: .visible) {
                            Button("放弃修改", role: .destructive) { dismiss() }
                        }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if saving {
                        ProgressView()
                    } else {
                        Button("保存", systemImage: "checkmark") { submit() }
                            .labelStyle(.iconOnly).buttonStyle(.borderedProminent)
                    }
                }
            }
            .disabled(saving)
            .interactiveDismissDisabled(saving || dirty)
            .alert("操作未完成", isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })) {
                Button("知道了") {}
            } message: { Text(error ?? "") }
        }
        .keepDraftWhileLocked(dirty || saving)
    }

    @ViewBuilder private var ledgerFields: some View {
        Section {
            Picker("类型", selection: Binding(
                get: { draft.string("direction") },
                set: { value in
                    let wasDefault = draft.string("category") == categories.first && !editing
                    draft["direction"] = value
                    if wasDefault { draft["category"] = value == "income" ? "工资" : "餐饮" }
                    dirty = true
                }
            )) {
                Text("支出").tag("expense")
                Text("收入").tag("income")
            }.pickerStyle(.segmented)
                .listRowSeparator(.hidden)
            VStack(alignment: .leading, spacing: 8) {
                Label(incoming ? "收入金额" : "支出金额",
                      systemImage: incoming ? "arrow.down.left.circle.fill" : "arrow.up.right.circle.fill")
                    .font(.subheadline.weight(.medium)).foregroundStyle(Color.pine)
                let amountLayout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
                    : AnyLayout(HStackLayout(spacing: 12))
                amountLayout {
                    TextField("0.00", text: text("amount"))
                        .keyboardType(.decimalPad)
                        .font(.system(.largeTitle, design: .rounded).weight(.semibold))
                        .foregroundStyle(Color.ink)
                        .monospacedDigit().accessibilityLabel("金额")
                    currencyField
                }
            }.padding(.bottom, 10)
            DatePicker(selection: Binding(
                get: { TableData.date(draft.string("date")) ?? .now },
                set: { draft["date"] = TableData.day($0); dirty = true }
            ), displayedComponents: [.date]) {
                Label("日期", systemImage: "calendar").foregroundStyle(Color.ink)
            }
        }.listRowBackground(Color.surface)
        Section {
            HStack(spacing: 12) {
                Image(systemName: "tag").foregroundStyle(Color.pine)
                TextField("自定义分类", text: text("category")).accessibilityLabel("分类")
            }.listRowSeparator(.hidden)
            ScrollView(.horizontal, showsIndicators: false) {
                LeafGlassGroup(spacing: 8) {
                    HStack(spacing: 10) {
                        ForEach(categories, id: \.self) { name in
                            let selected = draft.string("category") == name
                            Button { draft["category"] = name; dirty = true } label: {
                                HStack(spacing: 4) {
                                    if selected { Image(systemName: "checkmark").font(.caption.bold()) }
                                    Text(name).font(.subheadline.weight(.medium))
                                }.frame(minHeight: 24)
                            }
                            .leafGlassAction(prominent: selected)
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                    }.padding(.vertical, 5)
                }
            }
            .contentMargins(.horizontal, 4, for: .scrollContent)
        } header: {
            Text("分类")
        }.listRowBackground(Color.surface)
        Section {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Image(systemName: "text.alignleft").foregroundStyle(Color.pine)
                TextField("备注", text: text("memo"), axis: .vertical).lineLimit(2...5)
            }
            if !draft.string("noteId").isEmpty {
                Label(password == nil ? "已关联笔记" : "沿用笔记密码，由独立锁保护",
                      systemImage: password == nil ? "link" : "lock")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }.listRowBackground(Color.surface)
    }

    @ViewBuilder private var dataFields: some View {
        let columns = table.items("columns")
        if columns.contains(where: { $0.string("kind") == "money" }) {
            LabeledContent("行币种") { currencyField }
        }
        ForEach(columns.indices, id: \.self) { index in
            let column = columns[index]
            let name = column.string("name")
            let id = column.string("id")
            let kind = column.string("kind")
            if kind == "formula" || !column.string("formula").isEmpty {
                LabeledContent(name) {
                    Label("自动计算", systemImage: "function").font(.subheadline).foregroundStyle(.secondary)
                }
            } else if kind == "attachment" {
                Section(name) {
                    TableAttachmentField(values: Binding(
                        get: { draft[id] }, set: { draft[id] = $0; dirty = true }
                    ), password: password, busy: $saving)
                }
            } else if kind == "checkbox" {
                Toggle(name, isOn: Binding(get: { draft.flag(id) },
                                            set: { draft[id] = $0; dirty = true }))
            } else {
                Section(name) {
                    HStack {
                        let prompt = ["date": "YYYY-MM-DD", "month": "YYYY-MM", "multiSelect": "以顿号分隔"][kind]
                        TextField(prompt ?? name, text: text(id, multiple: kind == "multiSelect"), axis: .vertical)
                            .keyboardType(["date", "month", "money", "number"].contains(kind) ? .numbersAndPunctuation : .default)
                        if kind == "date" || kind == "month" {
                            Button(kind == "date" ? "今天" : "本月") {
                                draft[id] = String(TableData.day().prefix(kind == "date" ? 10 : 7))
                                dirty = true
                            }.buttonStyle(.borderless)
                        }
                        if let options = column["options"] as? [String], !options.isEmpty {
                            Menu("选择") {
                                ForEach(options, id: \.self) { option in
                                    Button(option) {
                                        if kind == "multiSelect" {
                                            var selected = (draft[id] as? [String]) ?? []
                                            if selected.contains(option) { selected.removeAll { $0 == option } }
                                            else { selected.append(option) }
                                            draft[id] = selected
                                        } else { draft[id] = option }
                                        dirty = true
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private var currencyField: some View {
        TextField("CNY", text: text("currency"))
            .keyboardType(.asciiCapable).textInputAutocapitalization(.characters)
            .autocorrectionDisabled().frame(width: currencyWidth).multilineTextAlignment(.center)
            .font(.system(.headline, design: .rounded))
            .foregroundStyle(Color.pine)
            .padding(.vertical, 8)
            .background(Color.pine.opacity(0.09), in: Capsule())
            .accessibilityLabel("币种")
    }

    private func text(_ id: String, multiple: Bool = false) -> Binding<String> {
        Binding(get: { TableData.display(draft[id]) }, set: { next in
            if multiple {
                // Preserve a trailing separator while the user enters the next item.
                draft[id] = next.components(separatedBy: CharacterSet(charactersIn: "、,，"))
            } else if ledger && id == "amount" && Locale.current.decimalSeparator == "," {
                draft[id] = next.replacingOccurrences(of: ",", with: ".")
            } else { draft[id] = next }
            dirty = true
        })
    }

    private func submit(delete: Bool = false) {
        guard !saving else { return }
        saving = true
        Task { @MainActor in
            defer { saving = false }
            do {
                if !ledger && model.tables.first(where: { $0.string("id") == table.string("id") })?.string("rev") != table.string("rev") {
                    throw TableData.Problem.changed
                }
                var request: Object
                if delete {
                    request = ["op": "delete", "id": draft.string("id"), "rev": draft.string("rev")]
                } else {
                    request = try TableData.save(draft, kind: "row", table: table)
                }
                if let password, !password.isEmpty { request["password"] = password }
                _ = try await model.call(request)
                await model.refresh()
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}
