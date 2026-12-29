//! 全部使用合成文本，不需要图形窗口、账户或真实笔记。
use super::*;
use winit::keyboard::{Key, NamedKey};

fn edit(text: &str) -> Editor {
    let mut editor = Editor::default();
    editor.load(text);
    editor.jump(text.len());
    editor
}

fn press(editor: &mut Editor, named: NamedKey) {
    assert!(editor.key(&Key::Named(named), false, false, false));
}

#[test]
fn composition_is_volatile_and_commit_is_one_history_entry() {
    let mut editor = edit("今天");
    editor.preedit("xia");
    editor.preedit("xia yu");
    assert_eq!(editor.revision(), 0);
    assert_eq!(editor.text(), "今天");
    assert!(editor.composing());
    assert!(!editor.command("bold"));
    press(&mut editor, NamedKey::Enter);
    assert_eq!(editor.text(), "今天");
    editor.preedit("");
    editor.insert("下雨了");
    assert!(!editor.composing());
    assert_eq!(editor.text(), "今天下雨了");
    assert_eq!(editor.revision(), 1);
    editor.command("source");
    assert!(editor.is_source());
    assert_eq!(editor.revision(), 1);
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "今天");
    assert_eq!(editor.revision(), 2);
    assert!(editor.command("redo"));
    assert_eq!(editor.text(), "今天下雨了");
}

#[test]
fn deleted_selection_and_undo_do_not_split_combined_graphemes() {
    let mut editor = edit("甲👩‍🚀e\u{301}");
    assert!(editor.key(&Key::Named(NamedKey::ArrowLeft), false, true, false));
    assert_eq!(editor.selection(), "e\u{301}");
    press(&mut editor, NamedKey::Backspace);
    assert_eq!(editor.text(), "甲👩‍🚀");
    press(&mut editor, NamedKey::Backspace);
    assert_eq!(editor.text(), "甲");
    assert!(editor.command("undo"));
    assert!(editor.command("undo"));
    assert_eq!(editor.selection(), "e\u{301}");
    editor.insert("乙");
    assert_eq!(editor.text(), "甲👩‍🚀乙");
    assert!(!editor.command("redo"));
}

#[test]
fn slash_at_blank_line_executes_once_and_escape_keeps_source() {
    let mut editor = edit("开头\n\n");
    editor.insert("/h2");
    assert!(editor.has_menu());
    press(&mut editor, NamedKey::Enter);
    assert_eq!(editor.text(), "开头\n\n## ");
    assert!(!editor.has_menu());
    editor.insert("今天");
    assert_eq!(
        editor.headings(),
        vec![("开头\n\n".len(), "今天".to_owned())]
    );
    assert!(editor.command("undo"));
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "开头\n\n/h2");
    editor.load("");
    editor.insert("／表格");
    assert!(editor.has_menu());
    press(&mut editor, NamedKey::Escape);
    assert_eq!(editor.text(), "／表格");
    assert!(!editor.has_menu());
    editor.load("```text\n");
    editor.jump(editor.text().len());
    editor.insert("/h2");
    assert!(!editor.has_menu());
}

#[test]
fn formatting_keeps_selection_and_line_endings() {
    let mut editor = edit("春雨\r\n秋风");
    editor.jump(0);
    editor.command("h2");
    assert_eq!(editor.text(), "## 春雨\r\n秋风");
    assert_eq!(editor.caret(), 3);
    press(&mut editor, NamedKey::End);
    assert!(editor.key(&Key::Named(NamedKey::ArrowLeft), false, true, false));
    assert_eq!(editor.selection(), "雨");
    assert!(editor.command("bold"));
    assert_eq!(editor.text(), "## 春**雨**\r\n秋风");
    assert!(editor.command("undo"));
    assert_eq!(editor.selection(), "雨");
    assert_eq!(editor.text(), "## 春雨\r\n秋风");
}

#[test]
fn document_change_removes_overlay_undo_selection_and_old_clipboard_target() {
    let mut editor = edit("合成测试内容");
    editor.command("selectAll");
    assert_eq!(editor.cut(), "合成测试内容");
    editor.insert("/");
    editor.preedit("shuru");
    editor.load("另一篇文章");
    assert!(!editor.composing());
    assert!(!editor.has_menu());
    assert!(!editor.command("undo"));
    assert_eq!(editor.selection(), "");
    assert_eq!(editor.text(), "另一篇文章");
    assert_eq!(editor.revision(), 0);
    editor.jump(1);
    assert_eq!(editor.caret(), 0);
    editor.jump(usize::MAX);
    assert_eq!(editor.caret(), editor.text().len());
}

#[test]
fn filter_is_read_only_and_independent_from_the_document() {
    let text = "| 项目 | 金额 |\n| --- | --- |\n| 图书 | 30 |";
    let mut editor = edit(text);
    let caret = text.find("图书").unwrap();
    editor.jump(caret);
    assert!(editor.command("filterTable"));
    editor.insert("图");
    editor.paste("书");
    assert!(editor.is_filtering());
    assert!(!editor.command("column"));
    assert!(!editor.command("source"));
    assert_eq!(editor.revision(), 0);
    press(&mut editor, NamedKey::Escape);
    assert!(!editor.is_filtering());
    assert_eq!(editor.caret(), caret);
    assert_eq!(editor.text(), text);
    assert!(!editor.command("undo"));
}

#[test]
fn list_and_table_transactions_undo_atomically() {
    let mut editor = edit("- [x] 第一项");
    press(&mut editor, NamedKey::Enter);
    assert_eq!(editor.text(), "- [x] 第一项\n- [ ] ");
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "- [x] 第一项");
    editor.load("");
    assert!(editor.command("table"));
    let before = editor.text().to_owned();
    assert!(editor.command("column"));
    assert_ne!(editor.text(), before);
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), before);
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "");
}

#[test]
fn pasted_source_with_tabs_does_not_auto_convert() {
    let mut editor = edit("正文\r\n");
    editor.command("source");
    editor.paste("甲\t乙\r\n1\t2");
    assert_eq!(editor.text(), "正文\r\n甲\t乙\r\n1\t2");
    press(&mut editor, NamedKey::Enter);
    assert!(editor.text().ends_with("2\r\n"));
}

#[test]
fn jumping_inside_an_emoji_or_crlf_preserves_the_grapheme() {
    let mut editor = edit("甲👩‍🚀\r\n乙");
    editor.jump("甲👩".len());
    assert_eq!(editor.caret(), "甲".len());
    press(&mut editor, NamedKey::Delete);
    assert_eq!(editor.text(), "甲\r\n乙");
    editor.jump("甲\r".len());
    assert_eq!(editor.caret(), "甲".len());
    press(&mut editor, NamedKey::Delete);
    assert_eq!(editor.text(), "甲乙");
}

#[test]
fn summary_expires_on_both_cursor_and_content_changes() {
    let text = "| 名称 | 数量 |\n| --- | --- |\n| 春 | 3 |\n| 夏 | 4 |";
    let mut editor = edit(text);
    let first = text.find('3').unwrap();
    let last = text.find('4').unwrap() + 1;
    editor.jump(first);
    editor.move_to(last, true);
    assert!(editor.table_summary().unwrap().contains("合计 7"));
    editor.jump(first);
    assert_eq!(editor.table_summary(), None);
    editor.move_to(first + 1, true);
    editor.insert("6");
    editor.jump(first);
    editor.move_to(last, true);
    assert!(editor.table_summary().unwrap().contains("合计 10"));
    assert!(editor.command("undo"));
    assert_eq!(editor.selection(), "3");
    assert!(editor.table_summary().unwrap().contains("合计 3"));
}

#[test]
fn excessive_imported_footnote_number_does_not_change_text() {
    let note = format!("正文\n\n[^{}]: 附注", usize::MAX);
    let mut editor = edit(&note);
    assert!(!editor.command("footnote"));
    assert_eq!(editor.text(), note);
    assert_eq!(editor.revision(), 0);
}

#[test]
fn scrollbar_drag_in_both_views_does_not_adjust_selection_or_revision() {
    let mut renderer =
        plinth_render::Renderer::offscreen(640.0, 480.0, 1.0, crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    let content = "日记\n\n一个段落\n\n".repeat(60);
    let mut editor = edit(&content);
    let area = Rect::new(22.0, 39.0, 560.0, 280.0);
    editor.jump(0);
    editor.move_to("日记".len(), true);
    for source in [false, true] {
        if source {
            assert!(editor.command("source"));
        }
        renderer.draw(|frame| {
            editor.paint(frame, area, true);
        });
        let thumb = editor.thumb().expect("visible scrollbar");
        editor.click(thumb.x, thumb.y + 1.0, false, 1);
        editor.drag(thumb.x, area.bottom() + 50.0);
        assert_eq!(editor.offset, editor.limit());
        renderer.draw(|frame| {
            editor.paint(frame, area, true);
        });
        editor.drag(thumb.x, 0.0);
        assert_eq!(editor.offset, 0.0);
        assert_eq!(editor.selection(), "日记");
        assert_eq!(editor.revision(), 0);
    }
}

#[test]
fn exact_search_cycles_and_leaves_the_original_selected_for_editing() {
    let note = "日记 一\n\n日记 二";
    let mut editor = edit(note);
    assert!(editor.key(&Key::Character("f".into()), true, false, false));
    editor.insert("日");
    editor.paste("记");
    assert_eq!(editor.caret(), "日记".len());
    press(&mut editor, NamedKey::Enter);
    assert_eq!(editor.caret(), "日记 一\n\n日记".len());
    press(&mut editor, NamedKey::Enter);
    assert_eq!(editor.caret(), "日记".len());
    editor.key(&Key::Named(NamedKey::Enter), false, true, false);
    assert!(editor.is_searching());
    assert!(!editor.command("bold"));
    press(&mut editor, NamedKey::Escape);
    assert!(!editor.is_searching());
    assert_eq!(editor.selection(), "日记");
    assert_eq!(editor.caret(), "日记 一\n\n日记".len());
    assert_eq!(editor.text(), note);
    assert_eq!(editor.revision(), 0);
}

#[test]
fn table_card_activation_only_reports_the_current_visible_target() {
    let mut renderer =
        plinth_render::Renderer::offscreen(640.0, 480.0, 1.0, crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    let area = Rect::new(32.0, 50.0, 520.0, 300.0);
    let mut editor = edit("![[table:tn_1]]\n\n正文");
    for caret in [editor.text().len(), "![[table:".len()] {
        editor.jump(caret);
        renderer.draw(|frame| {
            editor.paint(frame, area, true);
        });
        let point = (8..120).step_by(4).find_map(|dy| {
            (4..300).step_by(12).find_map(|dx| {
                let (x, y) = (area.x + dx as f32, area.y + dy as f32);
                (editor.table_at(x, y).as_deref() == Some("tn_1")).then_some((x, y))
            })
        });
        let (x, y) = point.expect("table card or active source");
        assert_eq!(editor.link_at(x, y).as_deref(), Some("table:tn_1"));
        assert_eq!(editor.table_at(area.x - 1.0, y), None);
        editor.preedit("zhong");
        assert_eq!(editor.table_at(x, y), None);
        editor.preedit("");
        assert!(editor.command("find"));
        assert_eq!(editor.table_at(x, y), None);
        assert!(editor.command("closeFind"));
        assert!(editor.command("source"));
        assert_eq!(editor.table_at(x, y), None);
        assert!(editor.command("source"));
        assert_eq!(editor.table_at(x, y), None);
    }
    assert_eq!(editor.revision(), 0);
}

#[test]
fn slash_table_note_is_a_single_use_picker_request_with_an_atomic_replacement() {
    let mut editor = edit("账目\n\n");
    editor.insert("/表格笔记");
    let before = editor.revision();
    press(&mut editor, NamedKey::Enter);
    assert!(editor.take_table_request());
    assert!(!editor.take_table_request());
    assert_eq!(editor.revision(), before);
    assert_eq!(editor.selection(), "/表格笔记");
    editor.insert("![[table:tn_1]]");
    assert_eq!(editor.text(), "账目\n\n![[table:tn_1]]");
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "账目\n\n/表格笔记");
    editor.insert("／普通表格");
    press(&mut editor, NamedKey::Enter);
    assert!(!editor.take_table_request());
    assert!(editor.text().contains('|'));
}

#[test]
fn secondary_click_uses_painted_selection_instead_of_the_nearest_byte() {
    let mut renderer =
        plinth_render::Renderer::offscreen(640.0, 480.0, 1.0, crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    let area = Rect::new(20., 34., 540., 270.);
    for source in [false, true] {
        let mut editor = edit("甲乙👩‍🚀");
        if source {
            editor.command("source");
        }
        editor.command("selectAll");
        let mut point = Rect::default();
        renderer.draw(|frame| point = editor.paint(frame, area, true));
        let y = point.y + point.h / 2.;
        assert!(editor.prepare_context(point.x - 4., y));
        assert_eq!(editor.selection(), "甲乙👩‍🚀");
        assert!(editor.prepare_context(area.right() - 40., y));
        assert_eq!(editor.selection(), "");
        assert_eq!(editor.caret(), editor.text().len());
        assert_eq!(editor.revision(), 0);
        assert!(editor.prepare_context(area.right() - 40., area.bottom() - 20.));
        assert!(!editor.prepare_context(area.x - 10., y));
        editor.preedit("hou");
        assert!(!editor.prepare_context(point.x - 4., y));
        assert!(editor.composing());
    }
}

#[test]
fn secondary_click_does_not_toggle_a_task_or_invoke_a_menu() {
    let mut renderer =
        plinth_render::Renderer::offscreen(640.0, 480.0, 1.0, crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    let area = Rect::new(16., 30., 500., 370.);
    let mut editor = edit("- [ ] 记录\n\n正文");
    renderer.draw(|frame| {
        editor.paint(frame, area, true);
    });
    let (x, y) = (4..110)
        .step_by(3)
        .find_map(|i| {
            (0..100).step_by(3).find_map(|j| {
                let point = (area.x + j as f32, area.y + i as f32);
                editor.rich.task_at(point.0, point.1).map(|_| point)
            })
        })
        .expect("visible task");
    assert!(editor.prepare_context(x, y));
    assert_eq!(editor.text(), "- [ ] 记录\n\n正文");
    assert!(!editor.can_undo() && !editor.can_redo());
    assert!(editor.command("find"));
    assert!(!editor.prepare_context(x, y));
    assert!(editor.is_searching());
    editor.load("");
    editor.insert("/");
    renderer.draw(|frame| {
        editor.paint(frame, area, true);
    });
    assert!(!editor.prepare_context(x, y));
    assert!(editor.has_menu());
    assert_eq!(editor.text(), "/");
}

#[test]
fn menu_table_commands_follow_current_selection_and_undo() {
    let mut editor =
        edit("正文\n\n| 年 | 月 |\n| --- | --- |\n| 2026 | 12 |\n\n```\n| 甲 | 乙 |\n```");
    editor.jump(editor.text().find("2026").unwrap());
    assert!(editor.in_table());
    let initial = editor.text().to_owned();
    assert!(editor.command("row"));
    assert!(editor.can_undo() && !editor.can_redo());
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), initial);
    assert!(editor.can_redo() && !editor.can_undo());
    editor.jump(editor.text().find('甲').unwrap());
    assert!(!editor.in_table());
    editor.command("selectAll");
    assert!(!editor.in_table());
}

#[test]
fn table_size_and_deletion_preserve_text_and_block_boundaries() {
    let mut editor = edit("前言\r\n\r\n后记");
    let pos = editor.text().find("后记").unwrap();
    editor.jump(pos);
    for invalid in ["table:0x2", "table:2x13", "table:21x1", "table:abc"] {
        assert!(!editor.command(invalid));
    }
    assert_eq!(editor.revision(), 0);
    assert!(editor.command("table:4x2"));
    assert_eq!(editor.selection(), "第 1 列");
    let inserted = editor.text().to_owned();
    assert_eq!(inserted.matches("|  |  |\r\n").count(), 4);
    assert!(editor.command("deleteTable"));
    assert_eq!(editor.text(), "前言\r\n\r\n后记");
    assert_eq!(editor.caret(), pos);
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), inserted);
    assert_eq!(editor.selection(), "第 1 列");
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "前言\r\n\r\n后记");
    assert!(!editor.command("deleteTable"));
    editor.load("```md\n| a | b |\n|---|---|\n| 1 | 2 |\n```");
    editor.jump(editor.text().find('a').unwrap());
    assert!(!editor.command("deleteTable"));
    assert!(!editor.command("widenColumn"));
    assert_eq!(editor.revision(), 0);
}

#[test]
fn table_column_widths_follow_columns_and_preserve_crlf_and_alignment() {
    let note = "| 物品 | 花费 |\r\n| :-------- | ------------: |\r\n| ☕️ | 26 |\r\n";
    let mut editor = edit(note);
    editor.jump(note.find("26").unwrap());
    editor.move_to(editor.caret() + 2, true);
    assert!(editor.command("widenColumn"));
    assert_eq!(grid::widths(editor.text()).unwrap(), [64., 128.]);
    assert_eq!(editor.selection(), "26");
    assert!(editor.command("alignCenter"));
    assert!(
        editor
            .text()
            .contains("| :-------- | :----------------: |\r\n")
    );
    assert!(editor.command("moveColumnLeft"));
    assert_eq!(grid::widths(editor.text()).unwrap(), [128., 64.]);
    assert!(editor.command("columnLeft"));
    assert_eq!(grid::widths(editor.text()).unwrap(), [128., 128., 64.]);
    assert!(editor.command("deleteColumn"));
    assert_eq!(grid::widths(editor.text()).unwrap(), [128., 64.]);
    assert!(editor.command("resetWidths"));
    assert!(editor.text().contains("| :---: | :--- |\r\n"));
    assert!(grid::widths(editor.text()).is_none());
    assert!(!editor.text().replace("\r\n", "").contains('\n'));
    assert!(editor.command("undo"));
    assert_eq!(grid::widths(editor.text()).unwrap(), [128., 64.]);
}

#[test]
fn table_expansion_and_clear_cells_keep_the_rest_of_the_grid() {
    let mut editor = edit("| 名称 | 数量 |\n| -------- | ------------: |\n| 纸 | 1 |\n| 笔 | 2 |");
    editor.jump(editor.text().find("1").unwrap());
    editor.paste("8\t束\n9\t支");
    assert_eq!(grid::widths(editor.text()).unwrap(), [64., 96., 128.]);
    let pasted = editor.text().to_owned();
    editor.jump(pasted.find('8').unwrap());
    editor.move_to(pasted.find('支').unwrap(), true);
    assert!(editor.command("clearCells"));
    assert!(!editor.text().contains(['8', '束', '9', '支']));
    assert!(editor.text().contains('纸') && editor.text().contains('笔'));
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), pasted);
    assert!(editor.command("rowAbove"));
    assert_eq!(editor.text().lines().count(), 5);
}

#[test]
fn resizing_is_cancelled_by_escape_blur_and_unrelated_text_edits() {
    let mut renderer =
        plinth_render::Renderer::offscreen(640., 480., 1., crate::theme::bg(), None, None).unwrap();
    let area = Rect::new(20., 30., 490., 330.);
    let note = "| 甲 | 乙 |\n| ------ | -------- |\n| 1 | 2 |\n\n尾段";
    let mut editor = edit(note);
    for mode in ["escape", "blur", "typing"] {
        renderer.draw(|frame| {
            editor.paint(frame, area, true);
        });
        let mut zones = Vec::new();
        editor.column_zones(&mut zones);
        let (x, y) = (zones[0].x + 5., zones[0].y + 10.);
        editor.click(x, y, false, 1);
        editor.drag(x + 57., y);
        assert_eq!(editor.revision(), 0);
        assert!(editor.column_drag.is_some());
        match mode {
            "escape" => press(&mut editor, NamedKey::Escape),
            "blur" => {
                renderer.draw(|frame| {
                    editor.paint(frame, area, false);
                });
            }
            _ => editor.insert("。"),
        }
        editor.finish_column_drag();
        assert_eq!(editor.text().trim_end_matches('。'), note);
        assert_eq!(editor.revision(), u64::from(mode == "typing"));
    }
}

#[test]
fn explicit_replacement_rejects_invalid_offsets_and_undoes_as_one_operation() {
    let mut editor = edit("甲[[东");
    assert!(!editor.replace_range(1..2, "不应写入"));
    let range = "甲".len()..editor.text().len();
    editor.preedit("dong");
    assert!(!editor.replace_range(range.clone(), "不应写入"));
    editor.preedit("");
    assert!(editor.replace_range(range, "[[ref|东]]"));
    assert_eq!(editor.text(), "甲[[ref|东]]");
    assert_eq!(editor.caret(), editor.text().len());
    assert!(editor.command("undo"));
    assert_eq!(editor.text(), "甲[[东");
    assert!(!editor.can_undo());
}
