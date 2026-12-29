use super::*;
use plinth_render::Renderer;

fn canvas() -> Renderer {
    Renderer::offscreen(720.0, 520.0, 1.0, crate::theme::bg(), None, None)
        .expect("offscreen renderer")
}

#[test]
fn editable_source_tracks_ime_and_cjk_without_committing_the_marked_text() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(46.0, 57.0, 450.0, 405.0);
    let source = "今天散步\n\n午后读书";
    let mut scroll = 0.0;
    let mut caret = Rect::default();
    renderer.draw(|frame| {
        caret = rich.paint(frame, area, source, 3, 3, true, "", &mut scroll, true);
    });
    assert!(area.contains(caret.x, caret.y));
    assert_eq!(rich.hit(caret.x, caret.y + caret.h * 0.5), 3);
    let initial_x = caret.x;
    renderer.draw(|frame| {
        caret = rich.paint(frame, area, source, 3, 3, true, "tian", &mut scroll, true);
    });
    assert!(caret.x > initial_x);
    assert_eq!(rich.doc.rope.to_string(), source);
    assert!(rich.snapshot(source).is_some());
    assert!(rich.snapshot("今早散步\n\n午后读书").is_none());
}

#[test]
fn controls_use_screen_coordinates_and_are_invalidated_on_edit() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(63.0, 43.0, 515.0, 445.0);
    let source = "# 计划\n\n- [ ] 记账\n\n[[n1|日记]]\n\n![[table:t1]]\n\n![照片](asset://photo-1)";
    rich.set_image("photo-1", 30, 20, vec![255; 30 * 20 * 4]);
    let mut scroll = 0.0;
    renderer.draw(|frame| {
        rich.paint(frame, area, source, 0, 0, false, "", &mut scroll, false);
    });
    let mut links = vec![];
    let mut task = None;
    for (r, _) in &rich.hits {
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert!(area.contains(x, y));
        if let Some(addr) = rich.link(x, y) {
            if addr == "table:t1" {
                assert_eq!(rich.table_at(x, y).as_deref(), Some("t1"));
            } else {
                assert!(rich.table_at(x, y).is_none());
            }
            links.push(addr);
        }
        if let Some(index) = rich.task_at(x, y) {
            assert_eq!(source.get(index..index + 3), Some("[ ]"));
            task = Some((x, y));
        }
    }
    for key in ["n1", "table:t1", "asset://photo-1"] {
        assert!(links.iter().any(|s| s == key), "missing {key}");
    }
    let (x, y) = task.expect("task hit area");
    rich.invalidate();
    assert_eq!(rich.task_at(x, y), None);
    assert_eq!(rich.vertical(0, true, None, false), None);
    assert_eq!(rich.link(x, y), None);
}

#[test]
fn heading_jump_and_viewport_resize_remap_the_caret() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let text = "## 标题\n\n**今日** 记录一笔开销。\n\n"
        .repeat(plinth_richtext::SHED_BLOCKS / 2 + 12)
        + "最后一段";
    let mut scroll = 0.0;
    let mut caret = Rect::default();
    for area in [
        Rect::new(50.0, 100.0, 520.0, 220.0),
        Rect::new(90.0, 30.0, 165.0, 400.0),
    ] {
        renderer.draw(|f| {
            caret = rich.paint(
                f,
                area,
                &text,
                text.len(),
                text.len(),
                true,
                "",
                &mut scroll,
                true,
            );
        });
        assert!(scroll > 0.0 && scroll <= rich.max_scroll());
        assert!(area.contains(caret.x, caret.y));
        let byte = rich.hit(caret.x, caret.y + caret.h * 0.5);
        assert!(text.is_char_boundary(byte));
        assert!(byte >= text.len() - "最后一段".len());
    }
}

#[test]
fn navigation_stays_on_grapheme_boundaries_across_soft_wraps() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let text = "多云转晴，步行上班，途中经过公园。".repeat(4);
    let area = Rect::new(55.0, 12.0, 160.0, 470.0);
    let mut scroll = 0.0;
    renderer.draw(|f| {
        rich.paint(f, area, &text, 0, 0, true, "", &mut scroll, false);
    });
    let end = rich.edge(0, true).expect("visual line end");
    assert!(end > 0 && end < text.len() && text.is_char_boundary(end));
    let (down, goal) = rich.vertical(0, true, None, false).expect("next row");
    assert!(down > 0 && text.is_char_boundary(down));
    let (up, _) = rich
        .vertical(down, false, Some(goal), false)
        .expect("previous row");
    assert_eq!(up, 0);
}

#[test]
fn a_wide_table_scrolls_independently_of_surrounding_math_and_code() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(48.0, 60.0, 190.0, 430.0);
    let text = "| 日期 | 支出类别 | 描述 | 币种 | 支付金额 | 备注 |\n\
        | --- | --- | --- | --- | ---: | --- |\n\
        | 2026-05-02 | 早餐 | 交通站点 | CNY | 22.75 | 已核对 |\n\n\
        $$ x^2 + y^2 = 1 $$\n\n\
        ```rust\nlet ratio = 15;\n```";
    let mut scroll = 0.0;
    renderer.draw(|f| {
        rich.paint(f, area, text, 0, 0, false, "", &mut scroll, false);
    });
    let laid = rich.doc.session.layout.as_ref().expect("layout");
    let table = laid
        .block_at(0)
        .and_then(|b| b.scroller(0))
        .expect("wide table");
    let x = laid.left() + table.rect.x + 10.0;
    let y = laid.origin_y(area.y, scroll) + laid.top(0) + table.rect.y + 10.0;
    assert!(!rich.scroll_table(area.x - 1.0, y, 50.0));
    assert!(rich.scroll_table(x, y, 50.0));
    renderer.draw(|f| {
        rich.paint(f, area, text, 0, 0, false, "", &mut scroll, false);
    });
    let laid = rich.doc.session.layout.as_ref().expect("layout");
    assert!(laid.hscroll_of(0, 0) > 0.0);
    assert_eq!(scroll, 0.0);
    assert_eq!(rich.doc.rope.to_string(), text);
}

#[test]
fn repainting_a_new_scheme_refreshes_layout_and_preserves_pixels() {
    use crate::theme;
    use serde_json::json;

    theme::configure(&json!({"mode":"light","accent":"blue"}));
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(35.0, 42.0, 600.0, 420.0);
    let text = "# 每日记录\n\n![色卡](asset://test)\n\n[索引](index)";
    rich.set_image("test", 24, 16, [20, 40, 60, 255].repeat(24 * 16));
    let mut scroll = 0.0;
    let mut previous = None;
    for (mode, accent) in [
        ("light", "blue"),
        ("abyss", "blue"),
        ("abyss", "teal"),
        ("light", "violet"),
    ] {
        theme::configure(&json!({"mode":mode,"accent":accent}));
        renderer.draw(|frame| {
            rich.paint(frame, area, text, 0, 0, false, "", &mut scroll, false);
        });
        let laid = rich.doc.session.layout.as_ref().expect("layout");
        assert_eq!(laid.key.text, theme::ink());
        assert_eq!(laid.key.background, theme::bg());
        assert_eq!(
            rich.doc.appearance.colors.elements.link,
            Some(theme::accent())
        );
        if let Some((serial, rev)) = previous {
            assert_eq!(rich.doc.session.parse_serial, serial);
            assert_ne!(laid.key.theme_rev, rev);
        }
        previous = Some((rich.doc.session.parse_serial, laid.key.theme_rev));
        let (r, _) = rich
            .hits
            .iter()
            .find(|(_, t)| matches!(t, Target::Address(s) if s.as_ref() == "asset://test"))
            .expect("image hit region");
        let x = (r.x + r.w * 0.5) as usize;
        let y = (r.y + r.h * 0.5) as usize;
        let image = renderer.image().expect("rendered frame");
        assert_eq!(
            image.pixels[y * image.width as usize + x] & 0xffffff,
            0x14283c
        );
    }
    theme::configure(&json!({}));
}

#[test]
fn column_preview_reflows_only_its_table_and_keeps_markdown_untouched() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(46.0, 57.0, 480.0, 440.0);
    let text = "标题\n\n| 日期 | 金额 |\n| :---------- | ---------------: |\n| 今天 | 12 |\n\n\
        | 日期 | 金额 |\n| :--- | ---: |\n| 今天 | 12 |";
    let mut scroll = 0.0;
    let mut paint = |rich: &mut Rich, source: &str| {
        renderer.draw(|frame| {
            rich.paint(frame, area, source, 0, 0, false, "", &mut scroll, false);
        });
    };
    paint(&mut rich, text);
    let first = text.find("今天").expect("first row");
    let second = text.rfind("今天").expect("second table");
    let fixed = rich.table_span(first).expect("fixed table");
    let block = fixed.block;
    assert_eq!(&*fixed.cols, &[80., 120.]);
    let automatic = rich
        .table_span(second)
        .expect("automatic table")
        .cols
        .clone();
    assert_ne!(&*automatic, &[80., 120.]);
    for width in [144., 208.] {
        rich.preview_widths(block, Some(vec![width, 120.]));
        paint(&mut rich, text);
        assert_eq!(&*rich.table_span(first).unwrap().cols, &[width, 120.]);
        assert_eq!(rich.table_span(second).unwrap().cols, automatic);
        assert_eq!(rich.doc.rope.to_string(), text);
    }
    rich.preview_widths(block, None);
    paint(&mut rich, text);
    assert_eq!(&*rich.table_span(first).unwrap().cols, &[80., 120.]);

    let auto_block = rich.table_span(second).unwrap().block;
    rich.preview_widths(auto_block, Some(vec![112., 144.]));
    paint(&mut rich, text);
    assert_eq!(&*rich.table_span(second).unwrap().cols, &[112., 144.]);
    rich.preview_widths(auto_block, None);
    paint(&mut rich, text);
    assert_eq!(rich.table_span(second).unwrap().cols, automatic);

    // 仅分隔符改变，表格的可见内容哈希可能相同。缓存仍须刷新列宽。
    rich.invalidate();
    assert!(rich.table_span(first).is_none());
    let updated = text.replacen(":----------", ":------------", 1);
    paint(&mut rich, &updated);
    assert_eq!(&*rich.table_span(first + 2).unwrap().cols, &[96., 120.]);
    assert_eq!(rich.table_span(second + 2).unwrap().cols, automatic);
}

#[test]
fn divider_and_empty_cell_hits_use_the_clipped_scrolled_grid() {
    let mut renderer = canvas();
    let mut rich = Rich::default();
    let area = Rect::new(83.0, 42.0, 200.0, 370.0);
    let text = "开头\r\n\r\n| 甲 | 乙 | 丙 |\r\n| --------------- | -------------------- | ---------------- |\r\n| 文件 |  | 其他 |";
    let mut scroll = 0.0;
    let mut paint = |rich: &mut Rich, renderer: &mut Renderer| {
        renderer.draw(|frame| {
            rich.paint(frame, area, text, 0, 0, false, "", &mut scroll, false);
        });
    };
    paint(&mut rich, &mut renderer);
    let row = text.find("文件").unwrap();
    let table = rich.table_span(row).expect("wide table");
    let x = table.rect.x + 120.0;
    let y = table.rect.y + table.rows[0] * 0.5;
    assert_eq!(rich.table_divider(x, y).unwrap().1, 0);
    assert!(rich.table_divider(x, table.rect.y + 1.0).is_none());
    assert!(rich.table_divider(x + 160., y).is_none());
    let pixel = |renderer: &Renderer| {
        let image = renderer.image().expect("rendered frame");
        image.pixels[y as usize * image.width as usize + x as usize]
    };
    let before = pixel(&renderer);
    assert!(rich.hover_divider(Some((x, y))));
    assert!(!rich.hover_divider(Some((x + 1., y))));
    paint(&mut rich, &mut renderer);
    assert_ne!(pixel(&renderer), before);
    assert!(rich.hover_divider(None));

    assert!(rich.scroll_table(x, y, 160.));
    assert!(rich.table_divider(x, y).is_none());
    paint(&mut rich, &mut renderer);
    let mut zones = vec![];
    rich.column_zones(&mut zones);
    assert_eq!(zones.len(), 1);
    assert!(zones[0].contains(x, y));
    let (hit, col) = rich.table_divider(x, y).expect("second boundary");
    assert_eq!(col, 1);
    assert_eq!(hit.visible.x, area.x);
    assert_eq!(hit.rect.x, area.x - 160.);
    let body_y = hit.rect.y + hit.rows[0] + hit.rows[1] * 0.5;
    let caret = rich.hit(x - 60., body_y);
    assert_eq!(caret, text.find("|  |").unwrap() + 2);

    let clipped = Rect::new(area.x, area.y, area.w, 28.);
    let mut offset = body_y - area.y - 10.;
    renderer.draw(|frame| {
        rich.paint(frame, clipped, text, 0, 0, false, "", &mut offset, false);
    });
    assert!(rich.table_divider(x, clipped.y - 1.).is_none());
    assert_eq!(rich.table_divider(x, clipped.y + 2.).unwrap().1, 1);
    assert!(rich.table_divider(x, clipped.bottom()).is_none());
    rich.invalidate();
    zones.clear();
    rich.column_zones(&mut zones);
    assert!(zones.is_empty());
}

#[test]
fn table_cards_refresh_on_title_change_and_forget_missing_or_revoked_titles() {
    use plinth_typeset::{ImageMetrics, NoteEmbed};
    let mut rich = Rich::default();
    rich.doc.settle("![[table:t1]]");
    let title = NoteEmbed::Found("打开数据表/行程.md".into());
    let titles = std::rc::Rc::new(std::collections::HashMap::from([(
        "t1".to_owned(),
        title.clone(),
    )]));
    assert!(rich.set_table_titles(Some(&titles)));
    assert_eq!(rich.doc.assets.note_embed("table:t1"), Some(&title));
    assert_eq!(rich.doc.assets.note_embed("table:../t1"), None);
    let same = std::rc::Rc::new((*titles).clone());
    assert!(!rich.set_table_titles(Some(&same)));
    assert!(!rich.set_table_titles(Some(&same)));
    assert!(rich.set_table_titles(None));
    assert_ne!(rich.doc.assets.note_embed("table:t1"), Some(&title));
    assert!(!rich.set_table_titles(None));
}
