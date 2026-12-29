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

@MainActor
final class MarkdownTools: ObservableObject {
    weak var input: UITextView?
    @Published var composing = false
    @Published var hasFocus = false
    @Published var offeringCommands = false

    func trackSlash(in view: UITextView) {
        let current = view.markedTextRange == nil && MarkdownEdit.slash(
            in: view.text, caret: view.selectedRange
        ) != nil
        if current != offeringCommands { offeringCommands = current }
    }

    func replaceSlash(with text: String) {
        guard let input, input.markedTextRange == nil,
              let slash = MarkdownEdit.slash(in: input.text, caret: input.selectedRange)
        else { return }
        input.selectedRange = slash
        apply(.insert(text))
    }

    func apply(_ action: MarkdownEdit.Action, focus: Bool = true) {
        guard let input, input.isEditable, input.markedTextRange == nil,
              let change = MarkdownEdit.plan(action, in: input.text, range: input.selectedRange)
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

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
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
        view.text = source
        view.undoManager?.removeAllActions()
    }

    static func dismantleUIView(_ view: UITextView, coordinator: Coordinator) {
        view.delegate = nil
        view.undoManager?.removeAllActions()
        view.text = ""
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var owner: MarkdownInput
        init(_ owner: MarkdownInput) { self.owner = owner }
        func textViewDidBeginEditing(_ view: UITextView) {
            owner.tools.hasFocus = true
        }
        func textViewDidEndEditing(_ view: UITextView) {
            commit(view)
            owner.tools.hasFocus = false
            owner.tools.offeringCommands = false
        }
        func textViewDidChange(_ view: UITextView) { commit(view) }
        func textViewDidChangeSelection(_ view: UITextView) {
            if view.isFirstResponder { owner.tools.trackSlash(in: view) }
            // 某些输入法在选词结束时只改变选区。
            if owner.tools.composing && view.markedTextRange == nil {
                commit(view)
            }
        }

        private func commit(_ view: UITextView) {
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

    private var actions: [Tool] {
        [
            Tool("待办", "checklist") { tools.apply(.block("- [ ] ")) },
            Tool("普通表格", "tablecells") {
                tools.apply(.insert("\n| 项目 | 说明 |\n| --- | --- |\n|  |  |\n"))
            },
            Tool("附件", "paperclip", attach),
            Tool("文档引用", "doc.on.doc", addLink),
            Tool("粗体", "bold") { tools.apply(.wrap("**", "**", "粗体")) },
            Tool("斜体", "italic") { tools.apply(.wrap("*", "*", "斜体")) },
            Tool("删除线", "strikethrough") { tools.apply(.wrap("~~", "~~", "删除线")) },
            Tool("列表", "list.bullet") { tools.apply(.block("- ")) },
            Tool("引用", "text.quote") { tools.apply(.block("> ")) },
            Tool("链接", "link") { tools.apply(.wrap("[", "](https://)", "链接")) },
            Tool("数据表", "square.grid.2x2", addTable),
            Tool("代码", "chevron.left.forwardslash.chevron.right") { tools.apply(.wrap("`", "`", "代码")) },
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
                case "表格": tools.replaceSlash(with: "| 项目 | 说明 |\n| --- | --- |\n|  |  |")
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
