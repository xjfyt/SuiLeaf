import SwiftUI

/// UITextView reports UTF-16 offsets, including any closing brackets inserted by a keyboard.
struct WikiPrompt: Equatable {
    let query: String
    let range: NSRange
    let caret: Int

    init?(source: String, caret: Int) {
        let text = source as NSString
        guard caret >= 2, caret <= text.length else { return nil }
        let bounds = NSRange(location: max(0, caret - 130), length: min(130, caret))
        let start = [text.range(of: "[[", options: .backwards, range: bounds).location,
                     text.range(of: "【【", options: .backwards, range: bounds).location]
            .filter { $0 != NSNotFound }.max()
        guard let start, start == 0 || ![33, 92, 91, 0x3010].contains(text.character(at: start - 1)),
              let tail = Range(NSRange(location: start + 2, length: caret - start - 2), in: source)
        else { return nil }
        let query = source[tail]
        guard !query.contains(where: { $0.isNewline || "[]【】|".contains($0) }),
              !query.hasPrefix("table:"), !query.hasPrefix("block:") else { return nil }
        let close = text.character(at: start) == 91 ? "]]" : "】】"
        let right = source[tail.upperBound...]
        let hasClose = right.hasPrefix(close)
        // A caret inside a finished link must not expand just its left half
        // and leave a dangling target or alias after the inserted Markdown.
        if !hasClose {
            let rest = right.prefix(while: { !$0.isNewline && $0 != "[" && $0 != "【" })
            guard !rest.contains(close), !rest.hasPrefix("|") else { return nil }
        }
        let range = NSRange(location: start, length: caret - start + (hasClose ? 2 : 0))
        guard MarkdownEdit.plan(.insert(""), in: source, range: range) != nil,
              let span = Range(range, in: source) else { return nil }
        let prefix = source[..<span.lowerBound]
        let lines = prefix.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        var fence: Substring?
        for line in lines.dropLast() {
            let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
            if let open = fence {
                if trimmed.hasPrefix(open), trimmed.dropFirst(open.count).allSatisfy({ $0.isWhitespace || $0 == open.first }) {
                    fence = nil
                }
            } else if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                fence = trimmed.prefix(while: { $0 == trimmed.first })
            }
        }
        guard fence == nil, (lines.last?.filter { $0 == "`" }.count ?? 0).isMultiple(of: 2)
        else { return nil }
        self.caret = caret
        self.query = String(query)
        self.range = range
    }
}

@MainActor
struct WikiCompletion: View {
    @ObservedObject var draft: NoteDraft
    @ObservedObject var tools: MarkdownTools
    @EnvironmentObject private var model: SuiModel
    let insert: (String) -> Void
    @State private var completed: Request?
    @State private var rows: [Object] = []
    @State private var accepting = false
    @State private var failed = false

    private struct Request: Equatable {
        let prompt: WikiPrompt
        let displayID: UUID
        let revision: String
        let today: String
        let generation: Int
    }

    private var request: Request? {
        guard tools.hasFocus, !tools.composing, !draft.needsPassword, !draft.preview,
              model.unlocked, !model.locking, !model.sealedFailure, !model.switching,
              let caret = tools.insertionPoint,
              let prompt = WikiPrompt(source: draft.fields.body, caret: caret) else { return nil }
        return Request(prompt: prompt, displayID: draft.displayID, revision: draft.rev,
                       today: DiaryDays().key(.now), generation: model.generation)
    }

    var body: some View {
        let current = request
        VStack(spacing: 0) {
            if let current, completed == current {
                if failed || rows.isEmpty {
                    Text(failed ? "暂时无法读取笔记" : "没有匹配的笔记")
                        .font(.footnote).foregroundStyle(.secondary).padding(.vertical, 8)
                } else {
                    ScrollView(.horizontal) {
                        HStack(spacing: 8) {
                            ForEach(rows.indices, id: \.self) { index in
                                let row = rows[index]
                                Button { accept(row, for: current) } label: {
                                    LinkLabel(row: row).frame(maxWidth: 214).padding(.horizontal, 12)
                                        .frame(minHeight: 46)
                                        .background(Color.pine.opacity(0.08), in: RoundedRectangle(cornerRadius: 14))
                                }
                                .buttonStyle(LeafPressStyle(row: true))
                                .accessibilityHint("插入链接")
                                .disabled(accepting)
                            }
                        }
                        .padding(.horizontal, 12).padding(.vertical, 4)
                    }
                    .scrollIndicators(.hidden).id(current.prompt.query)
                }
            }
        }
        .privacySensitive()
        .task(id: current) {
            rows = []
            failed = false
            completed = nil
            guard let current else { return }
            do {
                try await Task.sleep(for: .milliseconds(135))
                guard request == current else { return }
                let matches = try await WritingScope(draft)
                    .suggestions(query: current.prompt.query, today: current.today)
                guard current == request else { return }
                rows = matches
                completed = current
            } catch is CancellationError {
            } catch {
                guard !Task.isCancelled, request == current else { return }
                failed = true
                completed = current
            }
        }
    }

    private func accept(_ row: Object, for current: Request) {
        guard !accepting, current == request, let view = tools.input else { return }
        func valid() -> Bool {
            view === tools.input && view.isEditable && view.markedTextRange == nil
                && view.singleSelection == NSRange(location: current.prompt.caret, length: 0)
                && view.text.utf16.elementsEqual(draft.fields.body.utf16) && request == current && !draft.busy
                && !model.showLibrary && !model.showSearch
        }
        guard valid() else { return }
        accepting = true
        Task {
            defer { accepting = false }
            do {
                guard valid() else { return }
                let markdown = try await WritingScope(draft).insertion(for: row)
                guard valid() else { return }
                view.selectedRange = current.prompt.range
                insert(markdown)
            } catch is CancellationError {
            } catch {
                if valid() { draft.alert = error.localizedDescription }
            }
        }
    }
}
