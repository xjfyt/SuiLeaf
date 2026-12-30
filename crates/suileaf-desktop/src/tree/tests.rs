//! 只使用合成笔记和临时库，核对侧栏与正文表单之间的边界。
use super::*;

fn click_disclosure(tree: &mut SidebarTree, ctx: &mut Ctx, key: &str) -> Result<()> {
    let at = tree.visible_row(key)?;
    let action = if key.starts_with("note:") {
        "fold"
    } else {
        "open"
    };
    tree.drawn = true;
    tree.action(ctx, &format!("tree.{action}:{at}"))
}

#[test]
fn opening_today_and_restarting_preserve_manual_folds_even_under_a_closed_year() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("vault");
    let mut ctx = Ctx::new(path.clone())?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    let year =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"2030","path":"日记"}}))?;
    let month = ctx.call(json!({"op":"save","kind":"note","parentRev":year["rev"],
        "data":{"title":"1 月","parentId":year["id"]}}))?;
    let day = ctx.call(json!({"op":"save","kind":"note","parentRev":month["rev"],
        "data":{"title":"1 日","parentId":month["id"]}}))?;
    let year_key = format!("note:{}", year["id"].as_str().unwrap());
    let month_key = format!("note:{}", month["id"].as_str().unwrap());
    let id = day["id"].as_str().unwrap();
    let day_key = format!("note:{id}");
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;
    assert!(!tree.follow(&Route::Today, Some(id)));
    assert!(tree.rows[tree.visible_row(&year_key)?].collapsed);
    assert!(tree.visible_row(&month_key).is_err());
    click_disclosure(&mut tree, &mut ctx, &year_key)?;
    assert!(tree.rows[tree.visible_row(&month_key)?].collapsed);
    click_disclosure(&mut tree, &mut ctx, &month_key)?;
    tree.visible_row(&day_key)?;
    click_disclosure(&mut tree, &mut ctx, &year_key)?;
    tree.refresh(&mut ctx)?;
    assert!(!tree.follow(&Route::Today, Some(id)));
    assert!(tree.visible_row(&month_key).is_err());
    ctx.status = ctx.call(json!({"op":"lock"}))?;
    tree.refresh(&mut ctx)?;
    assert!(tree.rows.is_empty());
    drop(ctx);

    let mut ctx = Ctx::new(path)?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    tree.refresh(&mut ctx)?;
    assert!(!tree.follow(&Route::Today, Some(id)));
    assert!(tree.visible_row(&day_key).is_err());
    click_disclosure(&mut tree, &mut ctx, &year_key)?;
    tree.visible_row(&day_key)?;
    click_disclosure(&mut tree, &mut ctx, &year_key)?;
    // 从搜索跳转可以临时展开祖先，刷新时保持，重新打开后仍尊重手动折叠。
    assert!(tree.follow(&Route::Note(id.into()), Some(id)));
    tree.refresh(&mut ctx)?;
    tree.visible_row(&day_key)?;
    let mut reopened = SidebarTree::default();
    reopened.refresh(&mut ctx)?;
    assert!(reopened.visible_row(&month_key).is_err());
    assert_eq!(ctx.call(json!({"op":"get","id":id}))?["rev"], day["rev"]);
    Ok(())
}

#[test]
fn notebook_folds_follow_identity_and_stale_clicks_do_not_change_the_tree() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(tmp.path().join("vault"))?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    let book = ctx.call(json!({"op":"createNotebook","path":"生活"}))?;
    ctx.call(json!({"op":"save","kind":"note","data":{"title":"花园","path":"生活"}}))?;
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;
    click_disclosure(&mut tree, &mut ctx, "path:生活")?;
    ctx.call(json!({"op":"renameNotebook","path":"生活","newPath":"随笔","rev":book["rev"]}))?;
    assert!(click_disclosure(&mut tree, &mut ctx, "path:生活").is_err());
    tree.refresh(&mut ctx)?;
    assert!(tree.rows[tree.visible_row("path:随笔")?].collapsed);
    click_disclosure(&mut tree, &mut ctx, "notebooks")?;
    let mut next = SidebarTree::default();
    next.refresh(&mut ctx)?;
    assert!(next.visible_row("path:随笔").is_err());
    click_disclosure(&mut next, &mut ctx, "notebooks")?;
    assert!(next.rows[next.visible_row("path:随笔")?].collapsed);
    Ok(())
}

#[test]
fn inline_edits_keep_editor_form_and_target_the_original_record() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    ctx.refresh(false)?;
    ctx.set("editor.title", "正文里尚未提交的标题");
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;

    tree.event(&mut ctx, Input::Action("tree.create".into()))?;
    assert!(ctx.focused(FIELD));
    assert!(tree.owns(&ctx, &Input::Change(FIELD.into())));
    assert!(!tree.owns(&ctx, &Input::Submit("editor.title".into())));
    ctx.set(FIELD, "生活/花园");
    tree.event(&mut ctx, Input::Submit(FIELD.into()))?;
    assert!(ctx.field(FIELD).is_empty());
    assert_eq!(ctx.field("editor.title"), "正文里尚未提交的标题");
    let folder = tree
        .rows
        .iter()
        .position(|r| r.kind == Kind::Folder && r.path == "生活/花园")
        .unwrap();
    let rev = tree.rows[folder].rev.clone();
    assert!(!rev.is_empty());
    tree.drawn = true;
    tree.action(&mut ctx, &format!("tree.new:{folder}"))?;
    assert_eq!(ctx.next.take(), Some(Route::NewIn("生活/花园".into())));
    tree.begin(&mut ctx, folder, false)?;
    assert_eq!(ctx.field(FIELD), "花园");
    ctx.set(FIELD, "阳台");
    tree.accept(&mut ctx)?;
    assert_eq!(
        ctx.next.take(),
        Some(Route::RenameNotebook {
            path: "生活/花园".into(),
            new_path: "生活/阳台".into(),
            rev
        }),
    );

    let note = ctx.call(json!({"op":"save","kind":"note","data":{"title":"初稿","body":"短文","path":"生活/花园","custom":42}}))?;
    tree.refresh(&mut ctx)?;
    let at = tree.rows.iter().position(|r| r.id == note["id"]).unwrap();
    let id = tree.rows[at].id.clone();
    tree.begin(&mut ctx, at, false)?;
    ctx.set(FIELD, "完成");
    tree.accept(&mut ctx)?;
    let loaded = ctx.call(json!({"op":"get","id":id}))?;
    assert_eq!(loaded["title"], "完成");
    assert_eq!(loaded["body"], "短文");
    assert_eq!(loaded["custom"], 42);

    // 正在打开的笔记由正文编辑器接管改名。侧栏不主动覆盖本地草稿。
    ctx.open_note_id = Some(id.clone());
    let at = tree.rows.iter().position(|r| r.id == id).unwrap();
    tree.begin(&mut ctx, at, false)?;
    ctx.set(FIELD, "待审");
    tree.accept(&mut ctx)?;
    assert_eq!(
        ctx.next.take(),
        Some(Route::Rename(id.clone(), "待审".into()))
    );
    assert_eq!(ctx.call(json!({"op":"get","id":id}))?["rev"], loaded["rev"]);

    tree.begin(&mut ctx, at, false)?;
    ctx.focus("editor.title");
    tree.cancel(&mut ctx);
    assert!(ctx.focused("editor.title"));
    assert_eq!(ctx.field("editor.title"), "正文里尚未提交的标题");
    ctx.status = ctx.call(json!({"op":"lock"}))?;
    tree.refresh(&mut ctx)?;
    assert!(tree.rows.is_empty() && tree.edit.is_none());
    Ok(())
}

#[test]
fn stale_deleted_and_protected_rows_cannot_be_renamed() -> Result<()> {
    let item = json!({"id":"n1","kind":"note","rev":"a","title":"示例","body":"记录","locked":false,"deleted":false});
    let rows = Model::build(&json!([item]), &json!([]), &json!([]))?.rows(&HashSet::new());
    let row = rows.iter().find(|r| r.id == "n1").unwrap();
    for (field, value) in [
        ("rev", json!("b")),
        ("id", json!("n2")),
        ("kind", json!("table")),
        ("deleted", json!(true)),
        ("locked", json!(true)),
        ("conflict", json!(true)),
    ] {
        let mut changed = item.clone();
        changed[field] = value;
        assert!(rename_request(row, "另一个标题", changed).is_err());
    }
    assert_eq!(renamed_path("生活/书单", "阅读")?, "生活/阅读");
    assert!(renamed_path("生活/书单", "../工作").is_err());
    Ok(())
}

#[test]
fn tree_scroll_accumulates_trackpad_deltas_and_stops_at_ends() -> Result<()> {
    let model = Model::build(&json!([]), &json!([{"id":"monthly"}]), &json!([]))?;
    let mut tree = SidebarTree {
        capacity: 1,
        model,
        ..SidebarTree::default()
    };
    tree.rebuild();
    tree.scroll(view::STEP * 0.5);
    assert_eq!(tree.offset, 0);
    tree.scroll(view::STEP * 0.6);
    assert_eq!(tree.offset, 1);
    tree.scroll(view::STEP * 100.);
    assert_eq!(tree.offset, tree.rows.len() - 1);
    tree.scroll(view::STEP * -100.);
    assert_eq!(tree.offset, 0);
    Ok(())
}

#[test]
fn new_child_expands_ancestors_and_swaps_blank_title_for_the_saved_id() -> Result<()> {
    let mut source = json!([
        {"id":"year","title":"2026 年","path":"日记"},
        {"id":"month","title":"12 月","path":"日记","parentId":"year"}
    ]);
    let route = Route::NewChild {
        parent_id: "month".into(),
        path: "日记".into(),
    };
    let mut tree = SidebarTree {
        model: Model::build(&source, &json!([]), &json!([]))?,
        collapsed: [
            "recent",
            "notebooks",
            "path:日记",
            "note:year",
            "note:month",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        ..SidebarTree::default()
    };
    tree.rebuild();
    assert!(tree.follow(&route, None));
    let month = tree
        .rows
        .iter()
        .position(|r| r.key == "note:month")
        .unwrap();
    assert_eq!(tree.rows[month].count, 1);
    assert_eq!(tree.rows[month + 1].key, DRAFT);
    assert_eq!(tree.rows[month + 1].depth, 3);
    assert!(!editable(&tree.rows[month + 1]));

    // 主动收起父项后，下一帧不能因光标闪烁或按键又自动展开。
    tree.toggle("note:month".into());
    assert!(!tree.follow(&route, None));
    assert!(tree.rows.iter().all(|r| r.key != DRAFT));
    source
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"day","path":"日记","parentId":"month","title":"29 日"}));
    tree.model = Model::build(&source, &json!([]), &json!([]))?;
    tree.rebuild();
    assert!(tree.follow(&route, Some("day")));
    assert_eq!(tree.rows[month + 1].key, "note:day");
    assert_eq!(tree.rows[month + 1].depth, 3);
    assert_eq!(tree.rows[month].count, 1);
    assert!(tree.rows.iter().all(|r| r.key != DRAFT));

    assert!(tree.follow(&Route::NewIn("日记".into()), None));
    assert!(tree.rows.iter().any(|r| r.key == DRAFT && r.depth == 1));
    assert!(tree.follow(&Route::Today, None));
    assert!(tree.rows.iter().all(|r| r.key != DRAFT));
    Ok(())
}

#[test]
fn child_action_rechecks_the_parent_revision_and_icon_uses_the_visible_anchor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    ctx.refresh(false)?;
    let note = ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"日记","path":"生活","icon":"🌿","body":"草稿"
    }}))?;
    let id = note["id"].as_str().unwrap().to_owned();
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;
    tree.area = Rect::new(8., 85., 206., 340.);
    tree.capacity = 10;
    tree.drawn = true;
    let at = tree.rows.iter().position(|r| r.id == id).unwrap();
    let action = format!("tree.new:{at}");
    tree.action(&mut ctx, &action)?;
    assert_eq!(
        ctx.next.take(),
        Some(Route::NewChild {
            parent_id: id.clone(),
            path: "生活".into()
        })
    );
    tree.action(&mut ctx, &format!("tree.icon:{at}"))?;
    let req = ctx.icon_request.take().unwrap();
    assert_eq!(req.id, id);
    assert_eq!(req.rev, note["rev"]);
    assert_eq!(req.icon, "🌿");
    assert!(tree.area.contains(req.anchor.x, req.anchor.y));
    ctx.call(
        json!({"op":"save","kind":"note","id":note["id"],"rev":note["rev"],
        "data":{"title":"已更新","path":"生活","body":"另一个窗口修改后"}}),
    )?;
    assert!(tree.action(&mut ctx, &action).is_err());
    assert!(ctx.next.is_none());
    tree.refresh(&mut ctx)?;
    tree.action(&mut ctx, &format!("tree.icon:{at}"))?;
    assert!(ctx.icon_request.is_none());
    Ok(())
}

#[test]
fn notebook_input_preserves_header_and_rename_replaces_the_selected_title() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    let mut tree = SidebarTree {
        model: Model::build(
            &json!([]),
            &json!([]),
            &json!([{"id":"book","path":"阅读","rev":"v1"}]),
        )?,
        ..SidebarTree::default()
    };
    tree.rebuild();
    tree.begin(&mut ctx, 0, true)?;
    assert!(tree.rows[0].key == "notebooks" && tree.edit.as_ref().unwrap().at == 1);
    assert_eq!(tree.rows[2].title, "阅读");
    tree.cancel(&mut ctx);
    assert_eq!(tree.rows.len(), 2);
    tree.begin(&mut ctx, 1, false)?;
    assert_eq!(ctx.field(FIELD), "阅读");
    assert!(
        matches!(crate::form::handle(&mut ctx, Input::Insert("随笔".into()))?, Some(Input::Change(id)) if id == FIELD)
    );
    assert_eq!(ctx.field(FIELD), "随笔");
    tree.cancel(&mut ctx);
    assert_eq!(tree.rows[1].title, "阅读");
    Ok(())
}

#[test]
fn implied_notebook_picker_persists_only_on_selection_and_never_edits_a_draft() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    let note = ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"春","path":"生活/鲜花","body":"合成记录"
    }}))?;
    ctx.set("noteTitle", "空白草稿");
    ctx.focus("noteTitle");
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;
    tree.area = Rect::new(8., 85., 206., 340.);
    tree.capacity = 10;
    let at = tree.visible_row("path:生活")?;
    assert!(tree.rows[at].id.is_empty());
    let command = format!("tree.icon:{at}");
    tree.drawn = true;
    let mut picker = crate::emoji::Picker::default();
    tree.action(&mut ctx, &command)?;
    let request = ctx.icon_request.take().context("笔记本未请求图标")?;
    assert_eq!(request.notebook.as_deref(), Some("生活"));
    assert!(request.id.is_empty() && request.rev.is_empty());
    assert!(tree.area.contains(request.anchor.x, request.anchor.y));
    picker.open_request(&mut ctx, request)?;
    picker.cancel(&mut ctx);
    assert!(ctx.focused("noteTitle"));
    assert_eq!(ctx.call(json!({"op":"notebooks"}))?, json!([]));
    tree.action(&mut ctx, &command)?;
    let request = ctx.icon_request.take().context("笔记本未请求图标")?;
    picker.open_request(&mut ctx, request)?;
    ctx.set("emoji.query", "📌");
    picker.event(&mut ctx, Input::Change("emoji.query".into()))?;
    assert!(
        picker
            .event(&mut ctx, Input::Submit("emoji.query".into()))?
            .is_none()
    );
    assert!(ctx.sidebar_dirty);
    tree.refresh(&mut ctx)?;
    let row = &tree.rows[tree.visible_row("path:生活")?];
    assert_eq!(row.icon, "📌");
    assert!(editable(row));
    assert!(ctx.focused("noteTitle"));
    assert_eq!(ctx.field("noteTitle"), "空白草稿");
    assert_eq!(ctx.call(json!({"op":"get","id":note["id"]}))?, note);
    Ok(())
}
