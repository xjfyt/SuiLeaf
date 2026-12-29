import SwiftUI
import UIKit

/// UIKit 选区使用 UTF-16。先校验字符边界，避免切开组合表情和变体选择符。
struct MarkdownEdit {
    let range: NSRange
    let replacement: String
    let selection: NSRange

    enum Action {
        case wrap(String, String, String)
        case block(String)
        case insert(String)
    }

    static func slash(in text: String, caret: NSRange) -> NSRange? {
        let source = text as NSString
        let at = caret.location
        guard caret.length == 0, at > 0, at <= source.length, source.character(at: at - 1) == 47,
              at == 1 || source.character(at: at - 2) == 10,
              at == source.length || [10, 13].contains(source.character(at: at))
        else { return nil }
        return NSRange(location: at - 1, length: 1)
    }

    static func plan(_ action: Action, in text: String, range: NSRange) -> Self? {
        let source = text as NSString
        func validBoundary(_ offset: Int) -> Bool {
            if offset == source.length { return true }
            // Range(_:in:) can round an empty selection inside a UTF-16 surrogate pair.
            return !(0xDC00...0xDFFF).contains(source.character(at: offset))
                && source.rangeOfComposedCharacterSequence(at: offset).location == offset
        }
        guard range.location >= 0, range.location <= source.length,
              range.length >= 0, range.length <= source.length - range.location,
              validBoundary(range.location), validBoundary(range.location + range.length),
              let swiftRange = Range(range, in: text) else { return nil }
        switch action {
        case let .wrap(left, right, placeholder):
            let content = swiftRange.isEmpty ? placeholder : String(text[swiftRange])
            return Self(
                range: range, replacement: left + content + right,
                selection: NSRange(location: range.location + left.utf16.count, length: content.utf16.count)
            )
        case let .block(prefix):
            let lines = (text as NSString).lineRange(for: range)
            let content = (text as NSString).substring(with: lines)
            var body = content.components(separatedBy: "\n")
            let count = body.count > 1 && body.last == "" ? body.count - 1 : body.count
            let remove = body.prefix(count).allSatisfy { $0.hasPrefix(prefix) }
            for n in 0..<count {
                body[n] = remove ? String(body[n].dropFirst(prefix.count)) : prefix + body[n]
            }
            let replacement = body.joined(separator: "\n")
            let offset = remove ? -prefix.utf16.count : prefix.utf16.count
            let next = max(lines.location, min(lines.location + replacement.utf16.count, range.location + offset))
            return Self(
                range: lines, replacement: replacement,
                selection: range.length == 0 ? NSRange(location: next, length: 0)
                    : NSRange(location: lines.location, length: replacement.utf16.count)
            )
        case let .insert(value):
            return Self(
                range: range, replacement: value,
                selection: NSRange(location: range.location + value.utf16.count, length: 0)
            )
        }
    }
}

/// 文本选区菜单与工具条共用一套 Markdown 变换。
private struct MarkdownFormat {
    let title: String
    let symbol: String
    let action: MarkdownEdit.Action

    init(_ title: String, _ symbol: String, _ action: MarkdownEdit.Action) {
        self.title = title
        self.symbol = symbol
        self.action = action
    }

    static let bold = Self("粗体", "bold", .wrap("**", "**", "粗体"))
    static let italic = Self("斜体", "italic", .wrap("*", "*", "斜体"))
    static let strike = Self("删除线", "strikethrough", .wrap("~~", "~~", "删除线"))
    static let code = Self("代码", "chevron.left.forwardslash.chevron.right", .wrap("`", "`", "代码"))
    static let link = Self("链接", "link", .wrap("[", "](https://)", "链接"))
    static let heading = Self("二级标题", "textformat.size.larger", .block("## "))
    static let todo = Self("待办", "checklist", .block("- [ ] "))
    static let list = Self("列表", "list.bullet", .block("- "))
    static let quote = Self("引用", "text.quote", .block("> "))
}

@MainActor
extension UITextView {
    // UIKit 的 selectedRange 会把多个选区间未选中的正文也包含在内。
    var singleSelection: NSRange? {
        if #available(iOS 26.0, *), selectedRanges.count > 1 { return nil }
        return selectedRange
    }
}

@MainActor
final class MarkdownTools: ObservableObject {
    weak var input: UITextView?
    @Published var composing = false
    @Published var hasFocus = false
    @Published var offeringCommands = false
    @Published var insertionPoint: Int?
    @Published var tableSession: MarkdownTableSession?

    func presentTable() {
        guard let input, let session = MarkdownTableSession(input) else { return }
        tableSession = session
    }

    func trackSlash(in view: UITextView) {
        let current = view.markedTextRange == nil && view.singleSelection.flatMap {
            MarkdownEdit.slash(in: view.text, caret: $0)
        } != nil
        if current != offeringCommands { offeringCommands = current }
    }

    func replaceSlash(with text: String) {
        guard let input, input.isEditable, input.markedTextRange == nil, let selection = input.singleSelection,
              let slash = MarkdownEdit.slash(in: input.text, caret: selection)
        else { return }
        input.selectedRange = slash
        apply(.insert(text))
    }

    func apply(_ action: MarkdownEdit.Action, focus: Bool = true) {
        guard let input, input.isEditable, input.markedTextRange == nil,
              let selection = input.singleSelection,
              let change = MarkdownEdit.plan(action, in: input.text, range: selection)
        else { return }
        if focus { input.becomeFirstResponder() }
        input.selectedRange = change.range
        input.insertText(change.replacement)
        input.selectedRange = change.selection
        input.scrollRangeToVisible(change.selection)
    }
}

struct MarkdownInput: UIViewRepresentable {
    @Binding var source: String
    var tools: MarkdownTools
    var readOnly: Bool
    var canFormat: @MainActor () -> Bool = { true }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
        view.isEditable = !readOnly
        view.tintColor = UIColor(Color.pine)
        view.textContainerInset = UIEdgeInsets(top: 12, left: 19, bottom: 64, right: 19)
        view.keyboardDismissMode = .interactive
        view.autocorrectionType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.spellCheckingType = .no
        view.adjustsFontForContentSizeCategory = true
        view.accessibilityLabel = "Markdown 正文"
        view.text = source
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 7
        let attributes: [NSAttributedString.Key: Any] = [
            .font: UIFont.preferredFont(forTextStyle: .body),
            .foregroundColor: UIColor(Color.ink),
            .paragraphStyle: paragraph
        ]
        view.textStorage.addAttributes(attributes, range: NSRange(location: 0, length: view.textStorage.length))
        view.typingAttributes = attributes
        view.delegate = context.coordinator
        tools.input = view
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.owner = self
        tools.input = view
        guard view.markedTextRange == nil else { return }
        if view.isEditable == readOnly { view.isEditable = !readOnly }
        // 只在从历史版本恢复、切换文档等外部写入时替换文本，保留原生撤销栈。
        guard view.text != source else { return }
        context.coordinator.invalidateMenu()
        view.text = source
        view.undoManager?.removeAllActions()
    }

    static func dismantleUIView(_ view: UITextView, coordinator: Coordinator) {
        coordinator.invalidateMenu()
        let tools = coordinator.owner.tools
        Task { @MainActor [weak tools, weak view] in
            guard let tools else { return }
            if tools.tableSession?.input === view { tools.tableSession = nil }
            if tools.input === view { tools.insertionPoint = nil }
        }
        view.delegate = nil
        view.undoManager?.removeAllActions()
        view.text = ""
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var owner: MarkdownInput
        private var menuVersion = 0
        init(_ owner: MarkdownInput) { self.owner = owner }

        func invalidateMenu() { menuVersion &+= 1 }

        func canApply(in view: UITextView, range: NSRange) -> Bool {
            !owner.readOnly && owner.canFormat() && !owner.tools.composing
                && owner.tools.input === view && view.delegate === self
                && view.isEditable && view.markedTextRange == nil
                && view.singleSelection == range && view.text.utf16.elementsEqual(owner.source.utf16)
        }

        func textView(_ view: UITextView, editMenuForTextIn range: NSRange,
                      suggestedActions: [UIMenuElement]) -> UIMenu? {
            invalidateMenu()
            guard canApply(in: view, range: range) else { return nil }
            // 保留原生剪切、复制、粘贴、翻译等操作。菜单不捕获正文或明文副本。
            let version = menuVersion
            func group(_ items: [MarkdownFormat]) -> UIMenu {
                UIMenu(options: .displayInline, children: items.map { item in
                    UIAction(title: item.title, image: UIImage(systemName: item.symbol)) { [weak self, weak view] _ in
                        guard let self, let view, self.menuVersion == version,
                              self.canApply(in: view, range: range) else { return }
                        self.invalidateMenu()
                        self.owner.tools.apply(item.action)
                    }
                })
            }
            var sections = [UIMenuElement]()
            if range.length > 0 { sections.append(group([.bold, .italic, .strike, .code, .link])) }
            sections.append(group([.heading, .todo, .list, .quote]))
            if range.length == 0 {
                sections.append(UIAction(title: "表格", image: UIImage(systemName: "tablecells")) { [weak self, weak view] _ in
                    guard let self, let view, self.menuVersion == version,
                          self.canApply(in: view, range: range) else { return }
                    self.owner.tools.presentTable()
                })
            }
            let format = UIMenu(title: "格式", image: UIImage(systemName: "textformat"), children: sections)
            var menu = suggestedActions
            menu.insert(format, at: min(1, menu.count))
            return UIMenu(children: menu)
        }

        func textViewDidBeginEditing(_ view: UITextView) {
            owner.tools.hasFocus = true
            refreshCaret(view)
        }
        func textViewDidEndEditing(_ view: UITextView) {
            invalidateMenu()
            commit(view)
            owner.tools.hasFocus = false
            refreshCaret(view)
            owner.tools.offeringCommands = false
        }
        func textViewDidChange(_ view: UITextView) {
            invalidateMenu()
            commit(view)
        }
        private func refreshCaret(_ view: UITextView) {
            Task { @MainActor [weak self, weak view] in
                guard let self, let view, self.owner.tools.input === view, view.delegate === self else { return }
                let range = view.singleSelection
                let caret = view.isFirstResponder && view.isEditable && view.markedTextRange == nil
                    && range?.length == 0 ? range?.location : nil
                if self.owner.tools.insertionPoint != caret { self.owner.tools.insertionPoint = caret }
            }
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            refreshCaret(view)
            invalidateMenu()
            if view.isFirstResponder { owner.tools.trackSlash(in: view) }
            // 某些输入法在选词结束时只改变选区。
            if owner.tools.composing && view.markedTextRange == nil {
                commit(view)
            }
        }

        private func commit(_ view: UITextView) {
            refreshCaret(view)
            if view.isFirstResponder { owner.tools.trackSlash(in: view) }
            let marked = view.markedTextRange != nil
            if marked != owner.tools.composing { owner.tools.composing = marked }
            if !marked && view.text != owner.source { owner.source = view.text }
        }
    }
}

struct MarkdownBar<InsertActions: View>: View {
    @ObservedObject var tools: MarkdownTools
    let attach: () -> Void
    let addLink: () -> Void
    let addTable: () -> Void
    let createTable: () -> Void
    @State private var pendingLink: (MarkdownTableSession, Bool)?
    @ViewBuilder let insertActions: () -> InsertActions
    @ScaledMetric(relativeTo: .body) private var symbolWidth: CGFloat = 44
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var glass

    private var side: CGFloat { min(64, max(44, symbolWidth)) }
    private var slash: Bool { tools.offeringCommands && !tools.composing }

    var body: some View {
        LeafGlassGroup(spacing: 10) {
            HStack(spacing: 10) {
                if !slash {
                    Menu { insertActions() } label: {
                        Image(systemName: "plus")
                            .font(.title3.weight(.medium))
                            .foregroundStyle(Color.pine)
                            .frame(width: side + 6, height: side + 6)
                            .contentShape(Circle())
                    }
                    .accessibilityLabel("插入组件")
                    .disabled(tools.composing)
                    .leafGlassSurface(radius: (side + 6) / 2, interactive: true)
                    .leafGlassID("insert", in: glass)
                }
                GeometryReader { geometry in
                    let width = max(0, geometry.size.width - 12)
                    HStack(spacing: 0) {
                        if slash {
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 0) { slashActions }
                            }
                        } else {
                            formatActions(width: width)
                        }
                    }
                    .frame(width: width, height: side + 6)
                    .padding(.horizontal, 6)
                    .disabled(tools.composing)
                    .buttonStyle(LeafPressStyle())
                }
                .frame(height: side + 6)
                .clipShape(Capsule())
                .leafGlassSurface(radius: (side + 6) / 2)
                .leafGlassID("format", in: glass)
                if slash {
                    button("收起命令", "xmark") { tools.offeringCommands = false }
                        .padding(3)
                        .leafGlassSurface(radius: (side + 6) / 2, interactive: true)
                        .leafGlassID("dismiss", in: glass)
                } else if tools.hasFocus {
                    button("收起键盘", "keyboard.chevron.compact.down") {
                        tools.input?.resignFirstResponder()
                    }
                    .padding(3)
                    .leafGlassSurface(radius: (side + 6) / 2, interactive: true)
                    .leafGlassID("dismiss", in: glass)
                }
            }
            .buttonStyle(.plain)
            .font(.body.weight(.medium))
            .tint(.pine)
        }
        .sheet(item: $tools.tableSession, onDismiss: {
            defer { pendingLink = nil }
            guard let (session, create) = pendingLink, session.prepareReference() else { return }
            if create { createTable() } else { addTable() }
        }) { session in
            MarkdownTablePanel(session: session) { create in
                pendingLink = (session, create)
            }
        }
        .frame(maxWidth: 780)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .animation(reduceMotion ? nil : LeafMotion.selection, value: slash)
        .animation(reduceMotion ? nil : LeafMotion.selection, value: tools.hasFocus)
    }

    private struct Tool {
        let name: String
        let symbol: String
        let run: () -> Void
        init(_ name: String, _ symbol: String, _ run: @escaping () -> Void) {
            self.name = name
            self.symbol = symbol
            self.run = run
        }
    }

    private func format(_ item: MarkdownFormat) -> Tool {
        Tool(item.title, item.symbol) { tools.apply(item.action) }
    }

    private var actions: [Tool] {
        [
            format(.todo),
            Tool("表格", "tablecells", tools.presentTable),
            Tool("附件", "paperclip", attach),
            Tool("文档引用", "doc.on.doc", addLink),
            format(.bold),
            format(.italic),
            format(.strike),
            format(.list),
            format(.quote),
            format(.link),
            Tool("数据表", "square.grid.2x2", addTable),
            format(.code),
            Tool("分隔线", "minus") { tools.apply(.insert("\n\n---\n\n")) },
            Tool("撤销", "arrow.uturn.backward") { tools.input?.undoManager?.undo() },
            Tool("重做", "arrow.uturn.forward") { tools.input?.undoManager?.redo() }
        ]
    }

    @ViewBuilder private func formatActions(width: CGFloat) -> some View {
        let items = actions
        let capacity = max(2, Int(width / side))
        let overflow = items.count + 1 > capacity
        let visible = overflow ? capacity - 2 : items.count
        let slot = width / CGFloat(visible + (overflow ? 2 : 1))
        Menu {
            ForEach(1...6, id: \.self) { level in
                Button("\(level) 级标题") {
                    tools.apply(.block(String(repeating: "#", count: level) + " "))
                }
            }
        } label: {
            Text("Aa").font(.title3.weight(.medium)).foregroundStyle(Color.pine)
                .frame(width: slot, height: side).contentShape(Rectangle())
        }
        .accessibilityLabel("标题")
        ForEach(items.prefix(visible), id: \.name) { item in
            Button(action: item.run) {
                Image(systemName: item.symbol)
                    .frame(width: slot, height: side).contentShape(Rectangle())
            }
            .accessibilityLabel(item.name)
        }
        if overflow {
            Menu {
                ForEach(items.dropFirst(visible), id: \.name) { item in
                    Button(action: item.run) { Label(item.name, systemImage: item.symbol) }
                }
            } label: {
                Image(systemName: "ellipsis")
                    .frame(width: slot, height: side).contentShape(Rectangle())
            }
            .accessibilityLabel("更多格式")
        }
    }

    @ViewBuilder private var slashActions: some View {
        ForEach(["标题", "待办", "引用", "表格", "代码块"], id: \.self) { name in
            Button {
                switch name {
                case "标题": tools.replaceSlash(with: "## ")
                case "待办": tools.replaceSlash(with: "- [ ] ")
                case "引用": tools.replaceSlash(with: "> ")
                case "表格": tools.presentTable()
                default: tools.replaceSlash(with: "```\n\n```")
                }
            } label: {
                Text(name).font(.subheadline.weight(.medium))
                    .padding(.horizontal, 12).frame(height: side).contentShape(Rectangle())
            }
        }
    }

    private func button(_ title: String, _ icon: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon).frame(width: side, height: side).contentShape(Rectangle())
        }
        .accessibilityLabel(title)
    }
}
