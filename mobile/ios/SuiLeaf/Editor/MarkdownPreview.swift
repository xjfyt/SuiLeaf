import SwiftUI
import ImageIO

/// The editor owns the vertical scroll container and the current unlock session.
struct MarkdownPreview: View {
    let source: String
    var tables: [Object] = []
    let onAsset: (String) -> Void
    let onNote: (String) -> Void
    let onTable: (String) -> Void
    let loadImage: (String) async -> Data?
    var onReady: () -> Void = {}

    @Environment(\.openURL) private var openURL
    @ScaledMetric(relativeTo: .body) private var paragraphSpacing: CGFloat = 13
    @ScaledMetric(relativeTo: .body) private var leading: CGFloat = 6
    @State private var pendingURL: URL?
    @State private var blocks: [PreviewBlock] = []
    @State private var renderedSource: String?

    var body: some View {
        LazyVStack(alignment: .leading, spacing: paragraphSpacing) {
            if renderedSource == source {
                let current = blocks
                if current.isEmpty {
                    Text("还没有正文").font(.body).foregroundStyle(.secondary)
                }
                ForEach(current.indices, id: \.self) { index in
                    blockView(current[index])
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .scrollTargetLayout()
        .frame(maxWidth: .infinity, alignment: .leading)
        .textSelection(.enabled)
        .lineSpacing(leading)
        .foregroundStyle(Color.ink)
        .background(Color.surface)
        .tint(Color.pine)
        .environment(\.openURL, OpenURLAction { url in
            route(url)
            return .handled
        })
        .alert("在浏览器中打开外部链接？", isPresented: Binding(
            get: { pendingURL != nil },
            set: { if !$0 { pendingURL = nil } }
        ), presenting: pendingURL) { destination in
            Button("取消", role: .cancel) {}
            Button("打开") { openURL(destination) }
        } message: { destination in
            Text(verbatim: destination.absoluteString)
        }
        .task(id: source) {
            pendingURL = nil
            blocks = []
            renderedSource = nil
            let parsed = await Self.parse(source)
            guard !Task.isCancelled else { return }
            blocks = parsed
            renderedSource = source
            await Task.yield()
            if !Task.isCancelled { onReady() }
        }
    }

    nonisolated private static func parse(_ source: String) async -> [PreviewBlock] {
        PreviewBlock.parse(source)
    }

    @ViewBuilder private func blockView(_ block: PreviewBlock) -> some View {
        switch block {
        case .heading(let level, let title):
            Text(PreviewInline.format(title))
                .font(headingFont(level))
                .fontWeight(.semibold)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, level <= 2 ? paragraphSpacing : leading)
                .accessibilityAddTraits(.isHeader)
        case .paragraph(let content):
            Text(PreviewInline.format(content))
                .font(.body)
                .fixedSize(horizontal: false, vertical: true)
        case .quote(let content):
            Text(PreviewInline.format(content))
                .font(.system(.body, design: .serif))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.leading, 16)
                .padding(.vertical, 4)
                .overlay(alignment: .leading) { Capsule().fill(Color.pine).frame(width: 3) }
                .accessibilityHint("引用文本")
        case .rule:
            Divider().padding(.vertical, 6)
        case .code(let language, let body):
            VStack(alignment: .leading, spacing: 8) {
                if !language.isEmpty {
                    Text(verbatim: language)
                        .font(.system(.caption, design: .monospaced, weight: .medium))
                        .foregroundStyle(Color.pine)
                }
                ScrollView(.horizontal) {
                    Text(verbatim: body)
                        .font(.system(.callout, design: .monospaced))
                        .lineSpacing(3)
                        .fixedSize()
                        .padding(.bottom, 4)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(Color.paper, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        case .item(let indent, let marker, let text):
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                listMarker(marker)
                    .foregroundStyle(Color.pine)
                    .frame(minWidth: 18, alignment: .trailing)
                Text(PreviewInline.format(text))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, CGFloat(indent) * 8)
        case .table(let header, let alignment, let rows, let widths):
            PreviewTable(header: header, alignment: alignment, rows: rows, widths: widths)
        case .dataTable(let id, _):
            let table = tables.first {
                $0.string("id") == id && !$0.flag("locked") && !$0.flag("deleted")
                    && ($0.string("kind").isEmpty || $0.string("kind") == "table")
            }
            let title = table.map(TableData.title) ?? "表格不可用"
            Button {
                onTable(id)
            } label: {
                HStack(spacing: 10) {
                    Label(title, systemImage: "tablecells")
                        .font(.subheadline.weight(.semibold))
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                    if table != nil {
                        Image(systemName: "chevron.forward")
                            .font(.caption.weight(.semibold))
                            .accessibilityHidden(true)
                    }
                }
                .foregroundStyle(Color.pine)
                .padding(.horizontal, 4)
                .frame(minHeight: 32)
            }
            .leafGlassAction()
            .disabled(table == nil)
            .accessibilityHint(table == nil ? "当前无法访问此表格" : "查看表格记录")
        case .asset(let id, let description):
            PreviewImage(id: id, title: description, load: loadImage, open: onAsset)
                .id(id)
        }
    }

    @ViewBuilder private func listMarker(_ marker: String) -> some View {
        switch marker {
        case "☑":
            Image(systemName: "checkmark.circle.fill").accessibilityLabel("已完成")
        case "☐":
            Image(systemName: "circle").accessibilityLabel("未完成")
        default:
            Text(verbatim: marker).fontWeight(.medium).monospacedDigit()
        }
    }

    private func headingFont(_ level: Int) -> Font {
        switch level {
        case 1: .system(.title, design: .serif)
        case 2: .title2
        case 3: .title3
        case 4: .headline
        default: .subheadline
        }
    }

    private func route(_ url: URL) {
        switch PreviewRoute(url) {
        case .asset(let id): onAsset(id)
        case .table(let id): onTable(id)
        case .note(let target): onNote(target)
        case .confirm(let destination): pendingURL = destination
        case .blocked: break
        }
    }
}

/// Import and sync may bring in untrusted text. No scheme routes to a device action.
enum PreviewRoute: Equatable {
    case blocked, asset(String), table(String), note(String), confirm(URL)

    init(_ url: URL) {
        self = .blocked
        guard url.user == nil, url.password == nil else { return }
        switch url.scheme?.lowercased() {
        case "asset":
            guard url.absoluteString.hasPrefix("asset://") else { return }
            let value = String(url.absoluteString.dropFirst("asset://".count))
            if PreviewInline.validID(value) { self = .asset(value) }
        case "note", "suileaf":
            guard url.query == nil, url.fragment == nil, url.port == nil else { return }
            let raw = url.absoluteString
            let prefix = url.scheme == "note" ? "note://" : "suileaf://note/"
            if raw.hasPrefix(prefix), PreviewInline.validID(String(raw.dropFirst(prefix.count))) {
                self = .note(raw)
            }
        case "suileaf-note":
            guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
                  parts.host == "local", parts.port == nil, parts.path.isEmpty, parts.fragment == nil,
                  let target = parts.queryItems?.first(where: { $0.name == "target" })?.value,
                  !target.isEmpty, target.utf8.count <= 500,
                  !target.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
            else { return }
            if target.hasPrefix("table:") {
                let id = String(target.dropFirst(6))
                if PreviewInline.validID(id) { self = .table(id) }
            } else {
                self = .note(target)
            }
        case "https", "http":
            guard let host = url.host, !host.isEmpty else { return }
            self = .confirm(url)
        default:
            break
        }
    }
}

private struct PreviewImage: View {
    let id: String
    let title: String
    let load: (String) async -> Data?
    let open: (String) -> Void
    @State private var thumbnail: CGImage?
    @State private var loading = true

    var body: some View {
        Button {
            open(id)
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                if let thumbnail {
                    Image(decorative: thumbnail, scale: 1)
                        .resizable().scaledToFit()
                        .frame(maxHeight: 420)
                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                } else if loading {
                    ProgressView().frame(maxWidth: .infinity, minHeight: 88)
                        .background(Color.paper, in: RoundedRectangle(cornerRadius: 16))
                }
                Label(title.isEmpty ? "查看附件" : title, systemImage: thumbnail == nil ? "paperclip" : "photo")
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(Color.pine)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint("打开附件")
        .task(id: id) {
            loading = true
            let bytes = await load(id)
            guard !Task.isCancelled else { return }
            let image = await Self.downsample(bytes)
            guard !Task.isCancelled else { return }
            thumbnail = image
            loading = false
        }
        .onDisappear { thumbnail = nil }
    }

    nonisolated private static func downsample(_ bytes: Data?) async -> CGImage? {
        guard let bytes, !Task.isCancelled,
              let source = CGImageSourceCreateWithData(bytes as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 1280
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}

enum PreviewInline {
    // Parse links conservatively. Local attachment IDs never become file paths.
    static func validID(_ id: String) -> Bool {
        (1...128).contains(id.utf8.count) && id.allSatisfy {
            $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_")
        }
    }

    private static let references = try? NSRegularExpression(
        pattern: #"(?<!\\)(?:!?\[\[([^\]|\n]+)(?:\|([^\]\n]+))?\]\]|==([^=\n]+)==|!\[([^\]]*)\]\((https?://[^)\s]+)\))"#
    )

    static func format(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible
        )
        func markdown(_ fragment: Substring) -> AttributedString {
            let plain = String(fragment)
            var parsed = (try? AttributedString(markdown: plain, options: options)) ?? AttributedString(plain)
            for run in parsed.runs {
                if let url = run.link, PreviewRoute(url) == .blocked {
                    parsed[run.range].link = nil
                }
            }
            return parsed
        }
        var result = AttributedString()
        var cursor = text.startIndex
        let range = NSRange(text.startIndex..<text.endIndex, in: text)
        for match in references?.matches(in: text, range: range) ?? [] {
            guard let span = Range(match.range, in: text) else { continue }
            let prefix = text[cursor..<span.lowerBound]
            guard prefix.filter({ $0 == "`" }).count.isMultiple(of: 2) else { continue }
            func capture(_ n: Int) -> String? {
                guard let r = Range(match.range(at: n), in: text) else { return nil }
                return String(text[r])
            }
            result.append(markdown(prefix))
            if let target = capture(1) {
                let label = capture(2) ?? target
                var reference = AttributedString(label)
                var url = URLComponents()
                url.scheme = "suileaf-note"
                url.host = "local"
                url.queryItems = [URLQueryItem(name: "target", value: target)]
                reference.link = url.url
                result.append(reference)
            } else if let title = capture(3) {
                var highlight = AttributedString(title)
                highlight.backgroundColor = Color.yellow.opacity(0.27)
                result.append(highlight)
            } else if let remote = capture(5) {
                let name = capture(4) ?? ""
                var link = AttributedString(name.isEmpty ? "外部图片" : "外部图片 · \(name)")
                link.link = URL(string: remote)
                result.append(link)
            }
            cursor = span.upperBound
        }
        result.append(markdown(text[cursor...]))
        return result
    }
}
