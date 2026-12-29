//! 只解释思源文档树中的静态内容。链接解析和附件导入由上层按工作空间边界处理。
use crate::object_id;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Rendered {
    pub body: String,
    pub warnings: BTreeMap<String, usize>,
    /// 保留来源 ID，方便扫描完成后检查跨文档关联。
    pub references: BTreeSet<String>,
    pub assets: BTreeSet<String>,
    pub tables: BTreeSet<String>,
    pub ordinary_tables: usize,
    block_owners: BTreeMap<String, String>,
    local_attachments: BTreeMap<String, String>,
}

/// 从来源 AST 生成 Markdown 和引用清单。未支持的内容发出诊断，完整树另由导入器归档。
pub(crate) fn render(doc: &Value) -> Rendered {
    render_bound(doc, BTreeMap::new(), BTreeMap::new())
}

/// Apply resolved links to their AST nodes only. Text and code examples containing the
/// same characters must remain intact.
pub(crate) fn render_bound(
    doc: &Value,
    block_owners: BTreeMap<String, String>,
    local_attachments: BTreeMap<String, String>,
) -> Rendered {
    let mut out = Rendered {
        block_owners,
        local_attachments,
        ..Rendered::default()
    };
    out.body = out.node(doc);
    out
}

fn text<'a>(node: &'a Value, key: &str) -> &'a str {
    node[key].as_str().unwrap_or_default()
}

fn kind(node: &Value) -> &str {
    text(node, "Type")
}

fn children(node: &Value) -> &[Value] {
    node["Children"].as_array().map_or(&[], Vec::as_slice)
}

fn child<'a>(node: &'a Value, ty: &str) -> &'a Value {
    children(node)
        .iter()
        .find(|n| kind(n) == ty)
        .unwrap_or(&Value::Null)
}

fn data(node: &Value) -> &str {
    text(node, "Data")
}

fn escaped(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for line in s.split_inclusive('\n') {
        // 段落里的 “- ”、“1. ”、“# ” 属于原始文字，列表与标题由结构化节点输出。
        let trimmed = line.trim_start();
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        let marker = &trimmed[digits..];
        let escape_at = if digits > 0
            && digits <= 9
            && (marker.starts_with(". ") || marker.starts_with(") "))
        {
            Some(line.len() - marker.len())
        } else if trimmed.starts_with('#')
            || trimmed.starts_with("- ")
            || trimmed.starts_with("+ ")
            || trimmed.starts_with("---")
            || trimmed.starts_with("===")
        {
            Some(line.len() - trimmed.len())
        } else {
            None
        };
        for (i, c) in line.char_indices() {
            if Some(i) == escape_at
                || matches!(
                    c,
                    '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '~' | '$'
                )
            {
                result.push('\\');
            }
            result.push(c);
        }
    }
    result
}

fn ticks(content: &str, min: usize) -> String {
    let run = content
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    "`".repeat(min.max(run + 1))
}

fn literal(s: &str) -> String {
    let f = ticks(s, 1);
    if s.starts_with('`')
        || s.ends_with('`')
        || (s.starts_with(' ') && s.ends_with(' ') && !s.trim().is_empty())
    {
        format!("{f} {s} {f}")
    } else {
        format!("{f}{s}{f}")
    }
}

fn fence(lang: &str, content: &str) -> String {
    let f = ticks(content, 3);
    let extra = if content.ends_with('\n') { "" } else { "\n" };
    format!("{f}{lang}\n{content}{extra}{f}")
}

fn language(node: &Value) -> String {
    let info = child(node, "NodeCodeBlockFenceInfoMarker");
    let raw = [
        text(info, "CodeBlockInfo"),
        text(node, "CodeBlockInfo"),
        data(info),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    // Lute 将 []byte 用 base64 保存，旧版导出也可能直接写语言名称。
    let decoded = STANDARD
        .decode(raw)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let s = decoded
        .as_deref()
        .unwrap_or(raw)
        .split_whitespace()
        .next()
        .unwrap_or_default();
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "+-_.#".contains(c))
    {
        s.to_owned()
    } else {
        String::new()
    }
}

/// 和导入阶段替换目标时共用，以支持带空格、括号的资源名。
pub(crate) fn link_target(raw: &str) -> String {
    let safe = raw
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('|', "%7C");
    if safe.contains(['(', ')']) || safe.chars().any(char::is_whitespace) {
        format!("<{safe}>")
    } else {
        safe
    }
}

fn media_source(html: &str) -> Option<&str> {
    static SRC: OnceLock<Option<Regex>> = OnceLock::new();
    let re = SRC
        .get_or_init(|| Regex::new(r#"(?i)\ssrc\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#).ok())
        .as_ref()?;
    let fields = re.captures(html)?;
    (1..=3).find_map(|i| fields.get(i).map(|v| v.as_str()))
}

impl Rendered {
    fn warn(&mut self, code: &'static str) {
        *self.warnings.entry(code.to_owned()).or_default() += 1;
    }

    fn join(&mut self, node: &Value, sep: &str) -> String {
        let mut body = String::new();
        let mut has_block = false;
        for sub in children(node) {
            let fragment = self.node(sub);
            if fragment.is_empty() && kind(sub) != "NodeParagraph" {
                continue;
            }
            if has_block {
                body.push_str(sep);
            }
            body.push_str(&fragment);
            has_block = true;
        }
        body
    }

    fn reference(&mut self, raw: &str, label: &str) -> String {
        let id = raw.split(['?', '#']).next().unwrap_or_default();
        if id.is_empty() {
            self.warn("missingBlockId");
            return label.to_owned();
        }
        self.references.insert(id.to_owned());
        let dest = object_id("block", id);
        let label = if label.is_empty() { "引用" } else { label };
        if let Some(owner) = self.block_owners.get(&dest) {
            format!("[[{owner}|{label}]]")
        } else {
            format!("[[block:{dest}|{label}]]")
        }
    }

    fn link(&mut self, raw: &str, label: &str, title: &str, image: bool) -> String {
        let dest = raw.trim();
        if let Some(block) = dest.strip_prefix("siyuan://blocks/") {
            return self.reference(block, label);
        }
        let remote = dest.split_once(':').is_some_and(|(proto, _)| {
            matches!(
                proto.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto"
            )
        });
        let relative = !dest.starts_with('/')
            && !dest.contains([':', '\\'])
            && !dest.contains("&#")
            && !dest.contains("&colon;")
            && !dest.split('/').any(|part| part == "..");
        if dest.is_empty() || dest.chars().any(char::is_control) || !(remote || relative) {
            self.warn("inactiveLink");
            return format!("{label} {}", literal(dest));
        }
        if relative && !dest.starts_with('#') {
            self.assets.insert(dest.to_owned());
        } else if image && remote {
            self.warn("remoteAsset");
        }
        let prefix = if image { "!" } else { "" };
        let suffix = if title.is_empty() {
            String::new()
        } else {
            let clean = title
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\n', '\r'], " ");
            format!(" \"{clean}\"")
        };
        let resolved = self
            .local_attachments
            .get(dest)
            .map_or(dest, String::as_str);
        format!("{prefix}[{label}]({}{suffix})", link_target(resolved))
    }

    fn mark(&mut self, node: &Value) -> String {
        let raw = text(node, "TextMarkTextContent");
        let kinds: BTreeSet<_> = text(node, "TextMarkType")
            .split_ascii_whitespace()
            .collect();
        let mut value = if kinds.contains("inline-math") {
            format!("${}$", text(node, "TextMarkInlineMathContent"))
        } else if kinds.contains("code") {
            literal(raw)
        } else {
            escaped(raw)
        };
        if kinds.contains("block-ref") {
            value = self.reference(text(node, "TextMarkBlockRefID"), &value);
        } else if kinds.contains("file-annotation-ref") {
            let dest = text(node, "TextMarkFileAnnotationRefID");
            if let Some((path, id)) = dest.rsplit_once('/') {
                value = self.link(&format!("{path}#{id}"), &value, "", false);
            } else {
                self.warn("missingAnnotationTarget");
            }
        } else if kinds.contains("a") {
            value = self.link(
                text(node, "TextMarkAHref"),
                &value,
                text(node, "TextMarkATitle"),
                false,
            );
        }
        for kind in kinds {
            let (start, end) = match kind {
                "strong" => ("**", "**"),
                "em" => ("*", "*"),
                "s" => ("~~", "~~"),
                "mark" => ("==", "=="),
                "tag" => ("#", "#"),
                "u" => ("<u>", "</u>"),
                "sup" => ("<sup>", "</sup>"),
                "sub" => ("<sub>", "</sub>"),
                "kbd" => ("<kbd>", "</kbd>"),
                "inline-memo" => {
                    value.push_str(&format!(
                        "（{}）",
                        escaped(text(node, "TextMarkInlineMemoContent"))
                    ));
                    continue;
                }
                "text" | "a" | "code" | "block-ref" | "file-annotation-ref" | "inline-math" => {
                    continue;
                }
                _ => {
                    self.warn("unsupportedTextMark");
                    continue;
                }
            };
            value = format!("{start}{value}{end}");
        }
        value
    }

    fn list(&mut self, node: &Value) -> String {
        let list = &node["ListData"];
        let start = list["Start"].as_u64().unwrap_or(1);
        let mut lines = Vec::new();
        for (index, item) in children(node).iter().enumerate() {
            let item_data = &item["ListData"];
            let style = item_data["Typ"].as_u64().or(list["Typ"].as_u64());
            let marker = child(item, "NodeTaskListItemMarker");
            let prefix = if style == Some(1) {
                let num = item_data["Num"]
                    .as_u64()
                    .unwrap_or_else(|| start.saturating_add(index as u64));
                format!("{num}. ")
            } else {
                "- ".to_owned()
            };
            let check = if style == Some(3) || !marker.is_null() {
                if marker["TaskListItemChecked"] == true {
                    "[x] "
                } else {
                    "[ ] "
                }
            } else {
                ""
            };
            let content = self.node(item);
            let indent = format!("\n{}", " ".repeat(prefix.len()));
            lines.push(format!("{prefix}{check}{}", content.replace('\n', &indent)));
        }
        lines.join("\n")
    }

    fn quote(&mut self, node: &Value) -> String {
        let mut blocks = self.join(node, "\n\n");
        if kind(node) == "NodeCallout" {
            let tag = text(node, "CalloutType").to_ascii_uppercase();
            let ty = if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_uppercase()) {
                "NOTE"
            } else {
                &tag
            };
            let title = escaped(text(node, "CalloutTitle"));
            blocks = format!("[!{ty}] {title}\n{blocks}");
        }
        format!("> {}", blocks.replace('\n', "\n> "))
    }

    fn table(&mut self, node: &Value) -> String {
        self.ordinary_tables += 1;
        let mut rows = Vec::new();
        let mut width = 0;
        for part in children(node) {
            let group = match kind(part) {
                "NodeTableHead" | "NodeTableBody" => children(part),
                _ => std::slice::from_ref(part),
            };
            for row in group {
                if kind(row) != "NodeTableRow" {
                    self.warn("unsupportedTableNode");
                    continue;
                }
                let mut cells = Vec::new();
                for cell in children(row) {
                    if kind(cell) == "NodeKramdownBlockIAL" {
                        continue;
                    }
                    let rendered = self.node(cell);
                    let mut value = String::new();
                    let mut escaped = false;
                    for ch in rendered.replace("\r\n", "\n").chars() {
                        if ch == '|' && !escaped {
                            value.push('\\');
                        }
                        if ch == '\r' || ch == '\n' {
                            value.push_str("<br>");
                        } else {
                            value.push(ch);
                        }
                        escaped = ch == '\\' && !escaped;
                    }
                    cells.push(value);
                }
                width = width.max(cells.len());
                rows.push(cells);
            }
        }
        if width == 0 {
            self.warn("emptyTable");
            return String::new();
        }
        let mut aligns = Vec::with_capacity(width);
        for i in 0..width {
            aligns.push(match node["TableAligns"][i].as_u64() {
                Some(1) => ":---",
                Some(2) => ":---:",
                Some(3) => "---:",
                _ => "---",
            });
        }
        // 只补齐表头，短行交由 Markdown 渲染器补空，避免稀疏表放大占用。
        rows[0].resize(width, String::new());
        let mut lines = vec![
            format!("| {} |", rows[0].join(" | ")),
            format!("| {} |", aligns.join(" | ")),
        ];
        for row in &rows[1..] {
            lines.push(format!("| {} |", row.join(" | ")));
        }
        lines.join("\n")
    }

    fn node(&mut self, n: &Value) -> String {
        match kind(n) {
            "NodeDocument" | "NodeSuperBlock" | "NodeTabs" => self.join(n, "\n\n"),
            "NodeTabItem" => format!(
                "**{}**\n\n{}",
                escaped(text(n, "TabItemTitle")),
                self.join(n, "\n\n")
            ),
            "NodeHeading" => {
                let level = n["HeadingLevel"].as_u64().unwrap_or(1).clamp(1, 6) as usize;
                format!("{} {}", "#".repeat(level), self.join(n, ""))
            }
            "NodeParagraph" if children(n).is_empty() => escaped(data(n)),
            "NodeTableCell" if children(n).is_empty() && !matches!(data(n), "th" | "td") => {
                escaped(data(n))
            }
            "NodeParagraph" | "NodeTableCell" => self.join(n, ""),
            "NodeHardBreak" | "NodeBr" => "  \n".to_owned(),
            "NodeSoftBreak" => "\n".to_owned(),
            "NodeThematicBreak" => "---".to_owned(),
            "NodeBlockquote" | "NodeCallout" => self.quote(n),
            "NodeList" | "NodeMindmap" => self.list(n),
            "NodeListItem" | "NodeMindmapItem" => self.join(n, "\n"),
            "NodeTable" => self.table(n),
            "NodeAttributeView" => {
                let raw = text(n, "AttributeViewID");
                if raw.is_empty() {
                    self.warn("missingAttributeViewId");
                    return String::new();
                }
                self.tables.insert(raw.to_owned());
                format!("![[table:{}]]", object_id("table", raw))
            }
            "NodeTextMark" => self.mark(n),
            "NodeText" | "NodeLinkText" | "NodeEmojiUnicode" | "NodeEmojiAlias" => escaped(data(n)),
            "NodeBackslash" => {
                let mut value = String::from("\\");
                for c in children(n) {
                    if kind(c) == "NodeText" {
                        value.push_str(data(c));
                    } else {
                        value.push_str(&self.node(c));
                    }
                }
                value
            }
            "NodeImage" | "NodeLink" => {
                let label = children(n)
                    .iter()
                    .filter(|c| {
                        !matches!(
                            kind(c),
                            "NodeBang"
                                | "NodeOpenBracket"
                                | "NodeCloseBracket"
                                | "NodeOpenParen"
                                | "NodeCloseParen"
                                | "NodeLinkTitle"
                                | "NodeLinkDest"
                                | "NodeLinkSpace"
                        )
                    })
                    .map(|c| self.node(c))
                    .collect::<String>();
                self.link(
                    data(child(n, "NodeLinkDest")),
                    &label,
                    data(child(n, "NodeLinkTitle")),
                    kind(n) == "NodeImage",
                )
            }
            "NodeVideo" | "NodeAudio" | "NodeIFrame" => {
                let name = match kind(n) {
                    "NodeVideo" => "视频",
                    "NodeAudio" => "音频",
                    _ => "嵌入链接",
                };
                if let Some(dest) = media_source(data(n)) {
                    if dest.starts_with("https://") || dest.starts_with("http://") {
                        self.warn("remoteAsset");
                    }
                    self.link(dest, name, "", false)
                } else {
                    self.warn("missingMediaSource");
                    fence("html", data(n))
                }
            }
            "NodeCodeBlock" => {
                let code = child(n, "NodeCodeBlockCode");
                fence(
                    &language(n),
                    if code.is_null() { data(n) } else { data(code) },
                )
            }
            "NodeMathBlock" => {
                let math = child(n, "NodeMathBlockContent");
                let raw = if math.is_null() { data(n) } else { data(math) };
                format!("$$\n{}\n$$", raw.trim_end_matches('\n'))
            }
            "NodeHTMLBlock" | "NodeWidget" => {
                self.warn("staticHtml");
                fence("html", data(n))
            }
            "NodeInlineHTML" => literal(data(n)),
            "NodeBlockQueryEmbed" => {
                self.warn("staticQuery");
                fence("siyuan-query", data(child(n, "NodeBlockQueryEmbedScript")))
            }
            // 兼容较早版本的独立行内节点。
            "NodeBlockRef" => {
                let label = children(n)
                    .iter()
                    .find(|c| matches!(kind(c), "NodeBlockRefText" | "NodeBlockRefDynamicText"))
                    .map(data)
                    .unwrap_or_default();
                self.reference(data(child(n, "NodeBlockRefID")), &escaped(label))
            }
            "NodeStrong" => format!("**{}**", self.join(n, "")),
            "NodeEmphasis" => format!("*{}*", self.join(n, "")),
            "NodeMark" => format!("=={}==", self.join(n, "")),
            "NodeStrikethrough" => format!("~~{}~~", self.join(n, "")),
            "NodeTag" => format!("#{}#", self.join(n, "")),
            "NodeCodeSpan" => literal(data(child(n, "NodeCodeSpanContent"))),
            "NodeInlineMath" => format!("${}$", data(child(n, "NodeInlineMathContent"))),
            "NodeEmoji" => self.join(n, ""),
            "NodeKramdownSpanIAL" => {
                self.warn("archivedInlineStyle");
                String::new()
            }
            "NodeKramdownBlockIAL"
            | "NodeHeadingC8hMarker"
            | "NodeBlockquoteMarker"
            | "NodeTaskListItemMarker"
            | "NodeSuperBlockOpenMarker"
            | "NodeSuperBlockLayoutMarker"
            | "NodeSuperBlockCloseMarker" => String::new(),
            name if name.ends_with("OpenMarker") || name.ends_with("CloseMarker") => String::new(),
            _ => {
                self.warn("unsupportedNode");
                if children(n).is_empty() {
                    escaped(data(n))
                } else {
                    self.join(n, "")
                }
            }
        }
    }
}
