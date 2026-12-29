import SwiftUI

/// 只缓存应用自带的图标。搜索内容、选择记录不写入设备偏好。
struct NoteIconCatalog {
    struct Entry: Identifiable {
        let id: String
        let category: String
        let keywords: String
    }

    static let bundled: NoteIconCatalog = {
        let text = Bundle.main.url(forResource: "emoji", withExtension: "tsv")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) }
        return NoteIconCatalog(text ?? "")
    }()

    let categories: [String]
    private let entries: [Entry]

    init(_ source: String) {
        var categories: [String] = []
        var entries: [Entry] = []
        for line in source.split(whereSeparator: \.isNewline) {
            let fields = line.split(separator: "\t", omittingEmptySubsequences: false)
            guard fields.count == 3, !fields[0].isEmpty else { continue }
            let icon = String(fields[1])
            guard icon.count == 1, icon.utf8.count <= 48, icon.utf8.count > 1,
                  icon.unicodeScalars.contains(where: { $0.properties.isEmoji }) else { continue }
            let category = String(fields[0])
            if !categories.contains(category) { categories.append(category) }
            entries.append(Entry(id: icon, category: category,
                                 keywords: "\(category) \(icon) \(fields[2])".lowercased()))
        }
        self.categories = categories
        self.entries = entries
    }

    func initialCategory(for icon: String) -> String {
        entries.first { $0.id == icon }?.category ?? categories.first ?? ""
    }

    func icons(category: String, search: String) -> [Entry] {
        let terms = search.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        var seen = Set<String>()
        // 同一个表情可同时在常用和所属分类中出现。跨分类搜索时只显示一次。
        return entries.filter { entry in
            let matches = terms.isEmpty
                ? entry.category == category
                : terms.allSatisfy { entry.keywords.contains($0) }
            return matches && seen.insert(entry.id).inserted
        }
    }
}

struct NoteIconPicker: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var still
    @Namespace private var selection
    @ScaledMetric(relativeTo: .title) private var iconSize: CGFloat = 28
    @State private var category: String
    @State private var search = ""
    private let catalog = NoteIconCatalog.bundled
    private let current: String
    private let title: String
    private let select: (String) -> Void

    init(current: String, title: String = "笔记图标", select: @escaping (String) -> Void) {
        let icon = LibraryNote(["icon": current]).icon ?? current
        self.current = icon
        self.title = title
        self.select = select
        _category = State(initialValue: NoteIconCatalog.bundled.initialCategory(for: icon))
    }

    private var query: String { search.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            VStack(spacing: 4) {
                if query.isEmpty && !catalog.categories.isEmpty { categories }
                grid
            }
            .background(Color.surface)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { Label("关闭", systemImage: "xmark") }
                }
                if !current.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("恢复默认") { choose("") }
                    }
                }
            }
            .searchable(text: $search, placement: .navigationBarDrawer(displayMode: .always),
                        prompt: "搜索图标")
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
        }
        .tint(Color.pine)
        .privacySensitive()
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private var categories: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                HStack(spacing: 0) {
                    ForEach(catalog.categories, id: \.self) { name in
                        let active = name == category
                        Button { category = name } label: {
                            Text(verbatim: name)
                                .font(.subheadline.weight(active ? .semibold : .regular))
                                .foregroundStyle(active ? Color.pine : Color.secondary)
                                .padding(.horizontal, 6).frame(minWidth: 44, minHeight: 44)
                                .background {
                                    if active {
                                        Capsule().fill(Color.pine.opacity(0.14))
                                            .matchedGeometryEffect(id: "category", in: selection)
                                            .allowsHitTesting(false)
                                    }
                                }
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(LeafPressStyle())
                        .accessibilityAddTraits(active ? .isSelected : [])
                        .id(name)
                    }
                }
                .padding(.horizontal, 6)
                .animation(still ? nil : LeafMotion.selection, value: category)
            }
            .scrollIndicators(.hidden)
            .fixedSize(horizontal: false, vertical: true)
            .leafGlassSurface(radius: 24)
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
            .onAppear { proxy.scrollTo(category, anchor: .center) }
            .onChange(of: category) { _, next in
                withAnimation(still ? nil : LeafMotion.selection) {
                    proxy.scrollTo(next, anchor: .center)
                }
            }
        }
    }

    @ViewBuilder private var grid: some View {
        let entries = catalog.icons(category: category, search: query)
        if entries.isEmpty {
            ContentUnavailableView("没有找到图标", systemImage: "magnifyingglass")
        } else {
            let side = max(44, iconSize + 16)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: side), spacing: 2)], spacing: 4) {
                        ForEach(entries) { entry in
                            let active = entry.id == current
                            Button { choose(entry.id) } label: {
                                Text(verbatim: entry.id)
                                    .font(.system(size: iconSize))
                                    .frame(width: side, height: side)
                                    .background(active ? Color.pine.opacity(0.12) : .clear, in: Circle())
                                    .overlay { if active { Circle().stroke(Color.pine, lineWidth: 1.5) } }
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(LeafPressStyle())
                            .accessibilityAddTraits(active ? .isSelected : [])
                            .id(entry.id)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                }
                .scrollDismissesKeyboard(.interactively)
                .id(query.isEmpty ? category : query)
                .onAppear {
                    if !current.isEmpty && entries.contains(where: { $0.id == current }) {
                        proxy.scrollTo(current, anchor: .center)
                    }
                }
            }
        }
    }

    private func choose(_ icon: String) {
        select(icon)
        dismiss()
    }
}
