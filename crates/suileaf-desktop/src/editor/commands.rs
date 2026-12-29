//! 把 Folio 规划的字符级编辑转换为当前会话的原文字节操作。
//! 处理表格和跨行列表时，计算完成后再一次性落入撤销栈。

use std::sync::Arc;

use plinth_core::{LineEnding, Selection, Transaction};
use plinth_markdown::{Alert, Markdown, parse_with_line_breaks};
use plinth_richtext::{
    BackspaceAction, DeleteAction, EditPlan, ParagraphKind, SourceBridge, WritingCommand,
    commands as plan,
};
use ropey::Rope;
use zeroize::Zeroizing;

use super::{Cursor, Editor, grid};

fn byte_cursor(rope: &Rope, sel: Selection) -> Cursor {
    let sel = sel.clamped(rope.len_chars());
    Cursor {
        caret: rope.char_to_byte(sel.head),
        anchor: rope.char_to_byte(sel.anchor),
    }
}

fn format_plan(rope: &Rope, sel: Selection, name: &str, crlf: bool) -> Option<EditPlan> {
    use ParagraphKind::{Bullet, Heading, Ordered, Quote, Task};
    use WritingCommand::*;
    let mark = match name {
        "bold" => "**",
        "italic" => "*",
        "strike" => "~~",
        "highlight" => "==",
        "code" => "`",
        "inlineMath" => "$",
        "wiki" => return plan::plan_inline_format_pair_in(rope, sel, None, None, "[[", "]]", crlf),
        _ => "",
    };
    if !mark.is_empty() {
        return plan::plan_inline_format_in(rope, sel, None, None, mark, crlf);
    }
    let block = match name {
        "h1" => Paragraph(Heading(1)),
        "h2" => Paragraph(Heading(2)),
        "h3" => Paragraph(Heading(3)),
        "h4" => Paragraph(Heading(4)),
        "h5" => Paragraph(Heading(5)),
        "h6" => Paragraph(Heading(6)),
        "text" => Paragraph(Heading(0)),
        "quote" => Paragraph(Quote),
        "bullet" => Paragraph(Bullet),
        "ordered" => Paragraph(Ordered),
        "task" => Paragraph(Task),
        "fence" => Fenced("```"),
        "math" => Fenced("$$"),
        "link" => Link {
            clipboard_url: None,
            image: false,
        },
        "callout" => Callout(Alert::Note),
        "divider" => HorizontalRule,
        "clear" => ClearFormatting,
        "toc" => Toc,
        "table" => Table,
        _ => return None,
    };
    // 段落切换对多行中的空行保持原状。单独在空行发起时需要插入起始标记。
    if let Paragraph(kind) = block
        && sel.is_empty()
        && rope
            .line(rope.char_to_line(sel.head))
            .chars()
            .all(char::is_whitespace)
    {
        let prefix = match kind {
            Heading(level @ 1..=6) => format!("{} ", "#".repeat(level as usize)),
            Quote => "> ".to_owned(),
            Bullet => "- ".to_owned(),
            Ordered => "1. ".to_owned(),
            Task => "- [ ] ".to_owned(),
            _ => return None,
        };
        return plan::plan_writing(rope, sel, InsertText(&prefix), crlf);
    }
    plan::plan_writing(rope, sel, block, crlf)
}

impl Editor {
    pub fn in_table(&self) -> bool {
        if !self.text().contains('|') {
            return false;
        }
        let (_, _, _, parsed) = self.parsed();
        grid::at_table(self.text(), &parsed, self.caret(), self.cursor.anchor)
    }

    pub(crate) fn table_context(&self) -> Option<grid::TableContext> {
        if !self.text().contains('|') {
            return None;
        }
        let (_, _, _, parsed) = self.parsed();
        grid::table_context(self.text(), &parsed, self.caret(), self.cursor.anchor)
    }

    /// 工具栏与快捷键共用命令。当前上下文不适用时返回 false，不修改正文。
    pub fn command(&mut self, name: &str) -> bool {
        self.cancel_column_drag();
        if name == "closeFind" && self.find.is_some() {
            self.find = None;
            self.preedit("");
            return true;
        }
        if !self.marked.is_empty() || self.filter.active() {
            return false;
        }
        if self.find.is_some() {
            return false;
        }
        if name == "find" {
            self.open_find();
            return true;
        }
        if name == "filterTable" {
            self.menu.close();
            return self.filter.open(&self.body, self.cursor.caret);
        }
        self.menu.close();
        match name {
            "source" => {
                self.raw = !self.raw;
                self.layout_valid = false;
                self.follow = true;
                self.goal_x = None;
                true
            }
            "selectAll" => {
                self.select(Cursor {
                    anchor: 0,
                    caret: self.body.len(),
                });
                true
            }
            "undo" | "redo" => self.undo(name == "redo"),
            "widenColumn" | "narrowColumn" | "resetWidths" => self.change_width(name),
            _ if name.starts_with("table:") => self.grid(name, ""),
            "table" | "rowAbove" | "row" | "columnLeft" | "column" | "clearCells"
            | "deleteTable" | "deleteRow" | "deleteColumn" | "moveRowUp" | "moveRowDown"
            | "moveColumnLeft" | "moveColumnRight" | "sortAsc" | "sortDesc" | "alignLeft"
            | "alignRight" | "alignCenter" | "breakCell" => self.grid(name, ""),
            _ => self.format(name, None),
        }
    }

    pub(super) fn grid(&mut self, name: &str, paste: &str) -> bool {
        let Some((range, text, caret, anchor)) =
            grid::apply(self.text(), self.caret(), self.cursor.anchor, name, paste)
        else {
            return false;
        };
        self.replace(range, &text, Cursor { caret, anchor });
        true
    }

    fn rope(&self) -> (Rope, Selection, LineEnding, Option<Arc<Markdown>>) {
        let (rope, tree) = match self.rich.snapshot(self.text()) {
            Some((rope, tree)) => (rope, Some(tree)),
            None => (Rope::from_str(self.text()), None),
        };
        let sel = Selection::new(
            rope.byte_to_char(self.cursor.anchor),
            rope.byte_to_char(self.caret()),
        );
        let ending = LineEnding::detect(&rope);
        (rope, sel, ending, tree)
    }

    fn parsed(&self) -> (Rope, Selection, LineEnding, Arc<Markdown>) {
        let (rope, sel, ending, tree) = self.rope();
        let tree = tree.unwrap_or_else(|| Arc::new(parse_with_line_breaks(self.text(), true)));
        (rope, sel, ending, tree)
    }

    pub(super) fn format(&mut self, name: &str, slash_start: Option<usize>) -> bool {
        let (mut rope, mut sel, ending, _) = self.rope();
        if let Some(offset) = slash_start {
            let start = rope.byte_to_char(offset);
            rope.remove(start..sel.head);
            sel = Selection::point(start);
        }
        let crlf = ending == LineEnding::CrLf;
        if name == "footnote" {
            // 命令按最大的现有数字加一。导入的标号可能已经用尽 usize。
            if self.text().split(']').any(|part| {
                part.rsplit_once("[^")
                    .is_some_and(|(_, n)| n.parse::<usize>() == Ok(usize::MAX))
            }) {
                return false;
            }
            let tx = plan::plan_insert_footnote(&rope, sel, crlf);
            self.apply_transaction(rope, tx);
            return true;
        }
        let Some(change) = format_plan(&rope, sel, name, crlf) else {
            return false;
        };
        self.apply_plan(rope, change, ending);
        true
    }

    fn apply_transaction(&mut self, mut rope: Rope, tx: Transaction) {
        tx.apply(&mut rope);
        self.commit_rope(rope, tx.after);
    }

    fn apply_plan(&mut self, mut rope: Rope, plan: EditPlan, ending: LineEnding) {
        let inserted = if ending == LineEnding::Lf {
            plan.insert
        } else {
            plan.insert.replace('\n', ending.as_str())
        };
        let at = plan.replace.start;
        rope.remove(plan.replace);
        rope.insert(at, &inserted);
        self.commit_rope(rope, plan.selection);
    }

    fn commit_rope(&mut self, rope: Rope, sel: Selection) {
        let cursor = byte_cursor(&rope, sel);
        let next = Zeroizing::new(rope.to_string());
        let old = self.text();
        let prefix = old
            .chars()
            .zip(next.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        let suffix = old[prefix..]
            .chars()
            .rev()
            .zip(next[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        self.replace(
            prefix..old.len() - suffix,
            &next[prefix..next.len() - suffix],
            cursor,
        );
    }

    pub(super) fn enter(&mut self, shift: bool, cmd: bool) {
        if self.raw {
            self.write(self.rope().2.as_str());
            return;
        }
        let (rope, sel, ending, md) = self.parsed();
        let bridge = SourceBridge::current(&rope, &md);
        let leaf = bridge.leaf_at(self.caret());
        let crlf = ending == LineEnding::CrLf;
        if let Some(table) = leaf.as_ref().filter(|l| l.table) {
            if cmd && shift {
                if let Some(edit) = plan::plan_leave_table(&rope, table, crlf) {
                    self.apply_plan(rope, edit, ending);
                }
                return;
            }
            if self.grid(
                if cmd {
                    "row"
                } else if shift {
                    "breakCell"
                } else {
                    "enter"
                },
                "",
            ) {
                return;
            }
        }
        if let Some(fence) = bridge.fenced_at(self.caret()) {
            let change = if cmd {
                plan::plan_leave_fenced(&rope, &fence, crlf)
            } else {
                plan::plan_fenced_enter(&rope, &fence, sel, crlf)
            };
            if let Some(plan) = change {
                self.apply_plan(rope, plan, ending);
                return;
            }
        }
        if let Some(plan) = plan::plan_enter(&rope, leaf.as_ref(), sel, None, shift, ending) {
            let tx = plan.into_transaction(&rope, sel, ending);
            self.apply_transaction(rope, tx);
        } else {
            self.write(ending.as_str());
        }
    }

    pub(super) fn indent(&mut self, outdent: bool) {
        if !self.raw && self.grid(if outdent { "backtab" } else { "tab" }, "") {
            return;
        }
        let (rope, sel, ending, md) = self.parsed();
        let bridge = SourceBridge::current(&rope, &md);
        let planned = if let Some(fence) = bridge.fenced_at(self.caret()) {
            plan::plan_fenced_indent(
                &rope,
                &fence,
                sel,
                outdent,
                "    ",
                4,
                ending == LineEnding::CrLf,
            )
        } else {
            plan::plan_list_shift(&rope, sel, bridge.leaf_at(self.caret()).as_ref(), outdent)
        };
        match planned {
            Some(Some(edit)) => self.apply_plan(rope, edit, ending),
            Some(None) => {}
            None if !outdent && sel.is_empty() => self.write("    "),
            None => {
                let (first, last, _) = plan::selected_lines(&rope, sel);
                let start = rope.line_to_byte(first);
                let end = rope.char_to_byte(plinth_richtext::line_end(&rope, last));
                let lines: Vec<_> = self.body[start..end]
                    .split('\n')
                    .map(|line| {
                        if outdent {
                            let trimmed = if let Some(rest) = line.strip_prefix('\t') {
                                rest
                            } else {
                                &line[line.bytes().take(4).take_while(|b| *b == b' ').count()..]
                            };
                            trimmed.to_owned()
                        } else {
                            format!("    {line}")
                        }
                    })
                    .collect();
                let next = lines.join("\n");
                let caret = start + next.len();
                let anchor = if sel.is_empty() { caret } else { start };
                self.replace(start..end, &next, Cursor { anchor, caret });
            }
        }
    }

    pub(super) fn structural_delete(&mut self, back: bool) -> bool {
        if self.raw {
            return false;
        }
        // 普通行内删字不应每次都解析文档。只有行首标记、段落边界及表格
        // 的删除需要结构化命令。含竖线的行交由解析器判断是否确实是表格。
        let line = self.line_at(self.caret());
        if !self.body[line.clone()].contains('|') {
            if !back && self.caret() != line.end {
                return false;
            }
            if back {
                let prefix = self.body[line.start..self.caret()].trim_end();
                if !prefix.is_empty() && !prefix.ends_with(['>', ']', '*', '-', '+', '.', ')', '#'])
                {
                    return false;
                }
            }
        }
        let (rope, sel, _, md) = self.parsed();
        let leaf = SourceBridge::current(&rope, &md).leaf_at(self.caret());
        let rev = self.revision;
        let action = if back {
            plan::plan_backspace(&rope, Some(&md), leaf.as_ref(), sel.head, rev, Some(rev))
        } else {
            plan::plan_delete(&rope, Some(&md), leaf.as_ref(), sel.head, rev, Some(rev)).map(
                |action| match action {
                    DeleteAction::Consume => BackspaceAction::Consume,
                    DeleteAction::MoveCaret(at) => BackspaceAction::MoveCaret(at),
                    DeleteAction::Delete(range) => BackspaceAction::Replace {
                        range,
                        insert: String::new(),
                        caret: None,
                    },
                },
            )
        };
        match action {
            None => return false,
            Some(BackspaceAction::Consume) => {}
            Some(BackspaceAction::MoveCaret(at)) => self.jump(rope.char_to_byte(at)),
            Some(BackspaceAction::Replace {
                range,
                insert,
                caret,
            }) => {
                let byte_range = rope.char_to_byte(range.start)..rope.char_to_byte(range.end);
                let pos = if let Some(at) = caret {
                    let mut next = rope;
                    next.remove(range.clone());
                    next.insert(range.start, &insert);
                    next.char_to_byte(at.min(next.len_chars()))
                } else {
                    byte_range.start + insert.len()
                };
                self.replace(byte_range, &insert, Cursor::point(pos));
            }
        }
        true
    }
}
