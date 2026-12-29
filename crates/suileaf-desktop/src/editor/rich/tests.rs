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
