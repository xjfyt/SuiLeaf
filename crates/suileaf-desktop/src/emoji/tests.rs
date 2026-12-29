//! 使用隔离库验证图标选择时的身份、版本和焦点边界。

use super::*;
use plinth_render::Renderer;
use std::collections::HashSet;

#[test]
fn catalog_shares_complete_graphemes_and_multilingual_search_terms() {
    let mut unique = HashSet::new();
    let source = include_str!("../../../../assets/emoji.tsv");
    assert_eq!(source.lines().count(), CATALOG.len());
    assert!(CATALOG.len() >= 1_500);
    for entry in CATALOG.iter() {
        assert!(GROUPS.contains(&entry.group));
        assert!(unique.insert(entry.icon));
        assert_eq!(entry.icon.graphemes(true).count(), 1);
        assert_eq!(first_icon(entry.icon), entry.icon);
        assert_eq!(
            suileaf_core::siyuan_emoji(entry.icon).as_deref(),
            Some(entry.icon)
        );
        assert!(!entry.words.trim().is_empty());
        assert!(!entry.words.contains('\t'));
    }
    for group in 0..GROUPS.len() {
        assert!(results(group, "").len() >= CAPACITY);
    }
    assert_eq!(results(1, "BOOK"), results(0, "book"));
    for query in ["日记", "book", "🐶"] {
        assert!(!results(0, query).is_empty());
    }
    assert!(results(0, &"a".repeat(193)).is_empty());
    assert_eq!(first_icon("👩‍🌾🌱"), "👩‍🌾");
    assert_eq!(first_icon(&"a".repeat(512)), "");
}

fn fresh() -> Result<(tempfile::TempDir, Ctx)> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    ctx.refresh(false)?;
    Ok((temp, ctx))
}

impl Picker {
    fn open(&mut self, ctx: &mut Ctx, id: &str, rev: &str, icon: &str, anchor: Rect) -> Result<()> {
        ctx.pick_icon(id, rev, icon, anchor);
        let target = ctx.icon_request.take().context("缺少图标请求")?;
        self.open_request(ctx, target)
    }
}

fn at() -> Rect {
    Rect::new(15., 560., 24., 24.)
}

fn render(ctx: &mut Ctx, picker: &mut Picker) -> Result<Surface> {
    let mut surface = Surface::default();
    let mut renderer =
        Renderer::offscreen(980., 680., 1., WHITE, None, None).map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|frame| {
        let area = frame.bounds();
        let mut ui = Ui {
            f: frame,
            ctx,
            surface: &mut surface,
        };
        ui.hit(area, "previous");
        picker.draw(&mut ui, area);
    }));
    assert_eq!(surface.tabs, [QUERY]);
    assert_eq!(
        surface.hits.at(900., 645.).map(String::as_str),
        Some("emoji.dismiss")
    );
    assert!(surface.hits.rect_of(&"previous".to_owned()).is_none());
    Ok(surface)
}

#[test]
fn picker_defers_draft_changes_and_restores_the_title_field() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    ctx.set("noteTitle", "正在写的标题");
    ctx.focus("noteTitle");
    let mut picker = Picker::default();
    picker.open(&mut ctx, "", "", "", at())?;
    assert!(picker.is_open());
    assert!(ctx.focused(QUERY));
    let surface = render(&mut ctx, &mut picker)?;
    let cell = surface.hits.rect_of(&"emoji.pick:0".to_owned()).unwrap();
    let action = surface.hits.at(cell.x + 10., cell.y + 10.).unwrap().clone();
    let chosen = picker.event(&mut ctx, Input::Action(action))?;
    assert_eq!(chosen.as_deref(), Some(CATALOG[0].icon));
    assert!(!picker.is_open());
    assert!(ctx.focused("noteTitle"));
    assert_eq!(ctx.field("noteTitle"), "正在写的标题");
    assert_eq!(ctx.call(json!({"op":"list","kind":"note"}))?, json!([]));
    Ok(())
}

#[test]
fn categories_filter_globally_and_stale_cell_hits_do_nothing() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    let mut picker = Picker::default();
    picker.open(&mut ctx, "", "", "", at())?;
    render(&mut ctx, &mut picker)?;
    picker.event(&mut ctx, Input::Action("emoji.group:2".into()))?;
    let surface = render(&mut ctx, &mut picker)?;
    assert!(surface.hits.rect_of(&"emoji.next".to_owned()).is_some());
    assert!(surface.hits.rect_of(&"emoji.pick:0".to_owned()).is_none());
    picker.event(&mut ctx, Input::Action("emoji.pick:0".into()))?;
    assert!(picker.is_open());
    picker.event(&mut ctx, Input::Scroll(25., 320., 0., 10000.))?;
    let page = render(&mut ctx, &mut picker)?;
    assert!(page.hits.rect_of(&"emoji.next".to_owned()).is_none());
    assert!(page.hits.rect_of(&"emoji.prev".to_owned()).is_some());
    ctx.set(QUERY, CATALOG[0].icon);
    picker.event(&mut ctx, Input::Change(QUERY.to_owned()))?;
    let choice = picker.event(&mut ctx, Input::Submit(QUERY.to_owned()))?;
    assert_eq!(choice.as_deref(), Some(CATALOG[0].icon));
    assert!(ctx.field(QUERY).is_empty());
    assert!(!ctx.form.active());
    Ok(())
}

#[test]
fn only_other_documents_are_saved_directly_and_late_writes_are_rejected() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    let note = ctx.call(json!({
        "op":"save","kind":"note","data":{"title":"示例","body":"正文","custom":19}
    }))?;
    let id = note["id"].as_str().unwrap();
    let get = json!({"op":"get","id":id});
    let rev = note["rev"].as_str().unwrap();
    let mut picker = Picker::default();
    ctx.open_note_id = Some(id.to_owned());
    picker.open(&mut ctx, id, rev, "", at())?;
    render(&mut ctx, &mut picker)?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.pick:0".into()))?
            .is_some()
    );
    assert_eq!(ctx.call(get.clone())?, note);
    ctx.open_note_id = None;
    picker.open(&mut ctx, id, rev, "", at())?;
    render(&mut ctx, &mut picker)?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.pick:0".into()))?
            .is_none()
    );
    let updated = ctx.call(get.clone())?;
    assert_eq!(updated["icon"], CATALOG[0].icon);
    assert_eq!(updated["body"], "正文");
    assert_eq!(updated["custom"], 19);
    assert!(picker.open(&mut ctx, id, rev, "", at()).is_err());

    let next = updated["rev"].as_str().unwrap();
    picker.open(&mut ctx, id, next, CATALOG[0].icon, at())?;
    render(&mut ctx, &mut picker)?;
    let newer = ctx.call(json!({
        "op":"save","id":id,"kind":"note","rev":next,"data":{"title":"已更新","body":"新正文"}
    }))?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.default".into()))
            .is_err()
    );
    assert!(!picker.is_open());
    assert_eq!(ctx.call(get)?, newer);
    Ok(())
}

#[test]
fn cancellation_reset_and_lock_leave_no_pending_search_or_write() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    let mut picker = Picker::default();
    picker.open(&mut ctx, "", "", "😄", at())?;
    render(&mut ctx, &mut picker)?;
    assert_eq!(
        picker.event(&mut ctx, Input::Action("emoji.default".into()))?,
        Some(String::new())
    );
    picker.open(&mut ctx, "", "", "", at())?;
    ctx.set(QUERY, "中文");
    picker.event(
        &mut ctx,
        Input::Key(Key::Named(NamedKey::Escape), Default::default()),
    )?;
    assert!(!picker.is_open());
    assert!(ctx.field(QUERY).is_empty());
    picker.open(&mut ctx, "", "", "", at())?;
    ctx.set(QUERY, "示例");
    ctx.status = ctx.call(json!({"op":"lock"}))?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.pick:0".into()))
            .is_err()
    );
    assert!(ctx.field(QUERY).is_empty());
    assert!(!picker.is_open());
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn macos_emoji_are_drawn_in_color_at_sidebar_and_picker_sizes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    for (size, scale) in [(18., 1.), (30., 2.)] {
        let mut renderer =
            Renderer::offscreen(size, size, scale, WHITE, None, None).map_err(|e| anyhow!(e))?;
        let mut surface = Surface::default();
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            paint(
                &mut Ui {
                    ctx: &mut ctx,
                    f,
                    surface: &mut surface,
                },
                area,
                "🍎",
            );
        }));
        let picture = renderer.image().context("没有离屏画面")?;
        let red = picture
            .pixels
            .iter()
            .filter(|&&p| {
                let r = (p >> 16) & 255;
                let g = (p >> 8) & 255;
                let b = p & 255;
                r > g + 65 && r > b + 65
            })
            .count();
        assert!(red > 12, "彩色表情未绘制");
    }
    Ok(())
}

#[test]
fn notebook_icons_bind_to_the_original_revision_and_leave_the_editor_untouched() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    let book = ctx.call(json!({"op":"createNotebook","path":"阅读"}))?;
    let id = book["id"].as_str().context("笔记本无标识")?;
    let note = ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"第一章","path":"阅读","icon":"📌","body":"待读"
    }}))?;
    ctx.open_note_id = note["id"].as_str().map(String::from);
    ctx.set("noteTitle", "未保存的标题");
    ctx.focus("noteTitle");
    let mut picker = Picker::default();
    let request = |item: &Value| IconRequest {
        notebook: Some("阅读".into()),
        id: id.to_owned(),
        rev: item["rev"].as_str().unwrap().into(),
        icon: item["icon"].as_str().unwrap_or_default().into(),
        anchor: at(),
    };
    picker.open_request(&mut ctx, request(&book))?;
    render(&mut ctx, &mut picker)?;
    ctx.sidebar_dirty = false;
    let changed = picker.event(&mut ctx, Input::Action("emoji.pick:0".into()))?;
    assert!(changed.is_none() && ctx.sidebar_dirty && ctx.focused("noteTitle"));
    let books = ctx.call(json!({"op":"notebooks"}))?;
    assert_eq!(books[0]["icon"], CATALOG[0].icon);
    assert!(picker.open_request(&mut ctx, request(&book)).is_err());
    picker.open_request(&mut ctx, request(&books[0]))?;
    render(&mut ctx, &mut picker)?;
    let later = ctx.call(json!({
        "op":"setNotebookIcon","path":"阅读","rev":books[0]["rev"],"icon":"📚"
    }))?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.default".into()))
            .is_err()
    );
    assert_eq!(ctx.call(json!({"op":"notebooks"}))?[0]["icon"], "📚");
    picker.open_request(&mut ctx, request(&later))?;
    render(&mut ctx, &mut picker)?;
    assert!(
        picker
            .event(&mut ctx, Input::Action("emoji.default".into()))?
            .is_none()
    );
    assert!(ctx.call(json!({"op":"notebooks"}))?[0]["icon"].is_null());
    assert_eq!(ctx.call(json!({"op":"get","id":note["id"]}))?, note);
    assert_eq!(ctx.field("noteTitle"), "未保存的标题");
    assert!(ctx.focused("noteTitle"));
    Ok(())
}

#[test]
fn reopening_a_long_category_brings_the_selected_icon_into_view() -> Result<()> {
    let (_temp, mut ctx) = fresh()?;
    let mut picker = Picker::default();
    let last = CATALOG.len() - 1;
    picker.open(&mut ctx, "", "", CATALOG[last].icon, at())?;
    let frame = render(&mut ctx, &mut picker)?;
    assert!(frame.hits.rect_of(&format!("emoji.pick:{last}")).is_some());
    assert!(frame.hits.rect_of(&"emoji.prev".to_string()).is_some());
    assert!(frame.hits.rect_of(&"emoji.next".to_string()).is_none());
    let person = results(0, "👩");
    assert_eq!(CATALOG[person[0]].icon, "👩");
    Ok(())
}
