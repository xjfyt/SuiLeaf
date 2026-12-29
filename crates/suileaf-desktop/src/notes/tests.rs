//! 用临时库经过桌面事件入口测试。所有文本为合成内容，不读取真实配置或剪贴板。
use super::*;
use anyhow::ensure;
use tempfile::TempDir;
use uuid::Uuid;

fn fixture() -> Result<(TempDir, Ctx, Notes)> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.call(json!({"op":"create","password":Uuid::new_v4().to_string()}))?;
    ctx.refresh(false)?;
    Ok((root, ctx, Notes::default()))
}

fn receipt(notes: &mut Notes, ctx: &mut Ctx) -> Result<()> {
    let start = Instant::now();
    loop {
        if let Some(input) = ctx.poll() {
            ctx.refresh(false)?;
            return notes.event(ctx, input);
        }
        ensure!(start.elapsed() < Duration::from_secs(30), "未收到处理结果");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn leave_persists_committed_ime_only_and_preserves_stale_edits() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let date = "2029-05-03";
    n.enter(&mut ctx, Route::New(Some(date.to_owned())))?;
    n.event(&mut ctx, Input::Preedit("jin".into()))?;
    n.leave(&mut ctx)?;
    let empty = ctx.call(json!({"op":"list","kind":"note"}))?;
    ensure!(empty == json!([]));
    n.enter(&mut ctx, Route::New(Some(date.to_owned())))?;
    n.event(&mut ctx, Input::Preedit("jin".into()))?;
    n.event(&mut ctx, Input::Insert("今天晴朗".into()))?;
    n.leave(&mut ctx)?;
    let rows = ctx.call(json!({"op":"list","kind":"note"}))?;
    let first = rows
        .as_array()
        .and_then(|items| items.iter().find(|row| row["date"] == date))
        .context("没有找到日期所对应的日记")?;
    ensure!(first["body"] == "今天晴朗" && first["path"] == "日记");
    let id = s(first, "id").to_owned();
    n.enter(&mut ctx, Route::Note(id.clone()))?;
    n.event(&mut ctx, Input::Insert("清晨".into()))?;
    let current = ctx.call(json!({"op":"save","kind":"note","id":id,"rev":first["rev"],
        "data":{"body":"外部改动"}}))?;
    ensure!(n.leave(&mut ctx).is_err());
    ensure!(n.dirty() && n.failed && n.editor.text().contains("清晨"));
    n.action(&mut ctx, "saveFailed")?;
    n.action(&mut ctx, "saveCopy")?;
    ensure!(n.id() != id && !n.dirty());
    ensure!(ctx.call(json!({"op":"get","id":id}))?["rev"] == current["rev"]);
    let copy = ctx.call(json!({"op":"get","id":n.id()}))?;
    ensure!(s(&copy, "body").contains("清晨"));
    n.leave(&mut ctx)?;
    Ok(())
}

#[test]
fn new_private_entry_has_no_public_revision_and_ignores_stale_receipts() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("加锁样例".into()))?;
    n.action(&mut ctx, "protectPage")?;
    ensure!(n.leave(&mut ctx).is_err());
    ensure!(ctx.call(json!({"op":"list","kind":"note"}))? == json!([]));
    let password = Uuid::new_v4().to_string();
    ctx.set("setPassword", password.clone());
    ctx.set("repeatPassword", password.clone());
    n.action(&mut ctx, "protect")?;
    n.event(&mut ctx, Input::Done("other".into(), Ok(Value::Null)))?;
    ensure!(n.pending.is_some());
    receipt(&mut n, &mut ctx)?;
    let id = n.retained_id.clone().context("未进入独立锁")?;
    ensure!(n.editor.text().is_empty() && n.note.is_null() && n.password.is_none());
    n.event(&mut ctx, Input::Action("ledger".into()))?;
    ensure!(ctx.next.is_none() && ctx.notice.as_ref().is_some_and(|m| m.text.contains("加锁")));
    let rows = ctx.call(json!({"op":"list","kind":"note"}))?;
    ensure!(rows[0]["locked"] == true && rows[0].get("body").is_none());
    ensure!(ctx.call(json!({"op":"get","id":id})).is_err());
    ctx.set("notePassword", password);
    n.event(&mut ctx, Input::Action("unlockNote".to_owned()))?;
    receipt(&mut n, &mut ctx)?;
    ensure!(n.editor.text() == "加锁样例" && n.locked() && n.id() == id);
    n.event(&mut ctx, Input::Action("ledger".into()))?;
    ensure!(ctx.next.is_none());
    n.action(&mut ctx, "more")?;
    for key in [NamedKey::ArrowDown, NamedKey::ArrowDown, NamedKey::Enter] {
        n.event(
            &mut ctx,
            Input::Key(Key::Named(key), ModifiersState::empty()),
        )?;
    }
    ensure!(n.pending.is_some());
    receipt(&mut n, &mut ctx)?;
    ensure!(n.items.len() == 1 && n.items[0]["locked"] == true);
    n.action(&mut ctx, "close")?;
    n.action(&mut ctx, "relock")?;
    ensure!(n.editor.text().is_empty() && n.password.is_none() && n.items.is_empty());
    Ok(())
}

#[test]
fn references_insert_by_id_and_resolve_back_to_source_after_rename() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let target = ctx.call(
        json!({"op":"save","kind":"note","data":{"title":"诗选","path":"书架","body":"合成"}}),
    )?;
    let id = s(&target, "id").to_owned();
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Action("references".into()))?;
    ctx.set("refQuery", "书架");
    n.event(&mut ctx, Input::Change("refQuery".into()))?;
    ensure!(n.items.len() == 1 && n.items[0]["id"] == id);
    n.event(&mut ctx, Input::Submit("refQuery".into()))?;
    ensure!(n.editor.text() == format!("[[{id}|诗选]]"));
    n.leave(&mut ctx)?;
    ctx.call(
        json!({"op":"save","kind":"note","id":id,"rev":target["rev"],
        "data":{"title":"诗词","body":"合成"}}),
    )?;
    n.enter(&mut ctx, Route::Note(id.clone()))?;
    n.action(&mut ctx, "backlinks")?;
    ensure!(n.items.len() == 1 && n.items[0]["id"] != id);
    n.action(&mut ctx, "pick:0")?;
    ensure!(
        matches!(ctx.next, Some(Route::Note(ref source)) if source.as_str() == s(&n.items[0],"id"))
    );
    Ok(())
}

#[test]
fn sync_refreshes_clean_document_and_protects_a_dirty_copy() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("初稿".into()))?;
    n.action(&mut ctx, "save")?;
    let id = n.id().to_owned();
    ctx.call(json!({"op":"save","kind":"note","id":id,"rev":n.rev(),"data":{"body":"同步修改"}}))?;
    ctx.status["lastSync"] = json!("revision 1");
    n.event(&mut ctx, Input::Tick)?;
    ensure!(n.editor.text() == "同步修改");
    n.event(&mut ctx, Input::Insert("本地补充".into()))?;
    let password = Uuid::new_v4().to_string();
    ctx.call(json!({"op":"protect","id":id,"rev":n.rev(),"newPassword":password}))?;
    ctx.status["lastSync"] = json!("revision 2");
    n.changed = Some(Instant::now());
    n.event(&mut ctx, Input::Tick)?;
    ensure!(n.dirty() && n.editor.text().contains("本地补充"));
    ensure!(n.leave(&mut ctx).is_err());
    n.action(&mut ctx, "saveFailed")?;
    ensure!(n.action(&mut ctx, "saveCopy").is_err());
    n.action(&mut ctx, "protectCopy")?;
    ctx.set("setPassword", password.clone());
    ctx.set("repeatPassword", password);
    n.action(&mut ctx, "protect")?;
    receipt(&mut n, &mut ctx)?;
    ensure!(n.retained_id.as_deref().is_some_and(|copy| copy != id));
    let list = ctx.call(json!({"op":"list","kind":"note"}))?;
    ensure!(
        list.as_array()
            .is_some_and(|v| v.len() == 2 && v.iter().all(|item| item["locked"] == true))
    );
    Ok(())
}

#[test]
fn directory_draft_inline_edit_and_tree_rename_share_one_note() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let path = "读书/摘录";
    n.enter(&mut ctx, Route::NewIn(path.to_owned()))?;
    ensure!(ctx.open_note_id.is_none() && s(&n.note, "path") == path);
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    ctx.set("noteTitle", "取消这次修改");
    n.event(
        &mut ctx,
        Input::Key(Key::Named(NamedKey::Escape), ModifiersState::empty()),
    )?;
    n.event(&mut ctx, Input::Insert("暂".into()))?;
    n.event(
        &mut ctx,
        Input::Key(Key::Named(NamedKey::Backspace), ModifiersState::empty()),
    )?;
    n.leave(&mut ctx)?;
    ensure!(ctx.call(json!({"op":"list","kind":"note"}))? == json!([]));

    n.enter(&mut ctx, Route::NewIn(path.to_owned()))?;
    n.event(&mut ctx, Input::Insert("正文".into()))?;
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    ensure!(ctx.focused("noteTitle"));
    ctx.set("noteTitle", "初始名称");
    n.event(&mut ctx, Input::Submit("noteTitle".into()))?;
    let id = n.id().to_owned();
    ensure!(!id.is_empty() && ctx.open_note_id.as_ref() == Some(&id));
    ensure!(n.note["title"] == "初始名称" && !ctx.focused("noteTitle"));
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    ctx.set("noteTitle", "快捷键保存");
    n.event(
        &mut ctx,
        Input::Key(Key::Character("s".into()), ModifiersState::SUPER),
    )?;
    ensure!(n.note["title"] == "快捷键保存" && !n.dirty());
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    ctx.set("noteTitle", "点击空白确认");
    ctx.focus("");
    n.event(&mut ctx, Input::Down(123., 80., false))?;
    ensure!(n.note["title"] == "点击空白确认" && !n.editing_title);
    n.event(&mut ctx, Input::Rename("目录树改名".into()))?;
    let saved = ctx.call(json!({"op":"get","id":id}))?;
    ensure!(saved["path"] == path && saved["body"] == "正文" && saved["title"] == "目录树改名");
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    ctx.set("noteTitle", "离开前更新");
    ctx.focus("");
    n.leave(&mut ctx)?;
    ensure!(ctx.open_note_id.take() == Some(id.clone()));
    ensure!(ctx.call(json!({"op":"get","id":id}))?["title"] == "离开前更新");
    Ok(())
}

#[test]
fn insert_actions_distinguish_markdown_table_reference_and_ledger_entry() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Action("insert".into()))?;
    ensure!(n.drawer == Drawer::Insert && n.items[0]["id"] == "ledger");
    n.event(&mut ctx, Input::Action("openTable:0".into()))?;
    ensure!(ctx.next.take() == Some(Route::Table("ledger".into())));
    n.event(&mut ctx, Input::Action("pick:0".into()))?;
    ensure!(n.editor.text() == "![[table:ledger]]" && n.drawer == Drawer::None);
    n.event(&mut ctx, Input::Action("insert".into()))?;
    n.event(&mut ctx, Input::Action("ledger".into()))?;
    ensure!(matches!(ctx.next.take(),Some(Route::Ledger{note_id:Some(id),..}) if id==n.id()));
    n.leave(&mut ctx)?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Action("insert".into()))?;
    n.event(&mut ctx, Input::Action("fmt:table".into()))?;
    ensure!(n.editor.text().contains('|') && !n.editor.text().contains("![[table:"));
    n.event(&mut ctx, Input::Action("date".into()))?;
    ensure!(ctx.next.take() == Some(Route::Calendar));
    Ok(())
}

// 真实页面先经共享表单处理键盘与组字，再由编辑器接收剩余事件。
fn type_in(notes: &mut Notes, ctx: &mut Ctx, input: Input) -> Result<()> {
    if let Some(input) = crate::form::handle(ctx, input)? {
        notes.event(ctx, input)?;
    }
    Ok(())
}

fn enter(notes: &mut Notes, ctx: &mut Ctx) -> Result<()> {
    type_in(
        notes,
        ctx,
        Input::Key(Key::Named(NamedKey::Enter), ModifiersState::empty()),
    )
}

#[test]
fn title_then_body_in_three_levels_preserves_icons_and_parent_identity() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let book = "旅行";
    ctx.call(json!({"op":"createNotebook","path":book}))?;
    let mut path = Vec::<String>::new();
    for title in ["旅程", "沿江", "沿江"] {
        let route = match path.last() {
            Some(id) => Route::NewChild {
                parent_id: id.clone(),
                path: book.into(),
            },
            None => Route::NewIn(book.into()),
        };
        n.enter(&mut ctx, route)?;
        ensure!(ctx.focused("noteTitle") && n.id().is_empty());
        ensure!(n.parents.len() == path.len());
        type_in(&mut n, &mut ctx, Input::Insert(title.into()))?;
        n.event(&mut ctx, Input::Action("pickIcon".into()))?;
        let request = ctx.icon_request.take().context("没有图标选择请求")?;
        ensure!(request.id.is_empty() && request.rev.is_empty());
        n.event(&mut ctx, Input::Icon("🧑‍🚀".into()))?;
        ensure!(n.id().is_empty() && ctx.field("noteTitle") == title);
        enter(&mut n, &mut ctx)?;
        ensure!(!ctx.form.active() && !n.id().is_empty());
        ensure!(n.note["title"] == title && n.note["icon"] == "🧑‍🚀");
        ensure!(
            n.note["path"] == book
                && n.note["parentId"].as_str() == path.last().map(String::as_str)
        );
        type_in(&mut n, &mut ctx, Input::Insert("出门散步".into()))?;
        n.leave(&mut ctx)?;
        let id = ctx.open_note_id.take().context("创建的文档没有身份")?;
        let saved = ctx.call(json!({"op":"get","id":id}))?;
        ensure!(saved["title"] == title && saved["body"] == "出门散步");
        path.push(id);
    }
    n.enter(&mut ctx, Route::Note(path[2].clone()))?;
    n.event(&mut ctx, Input::Action("editTitle".into()))?;
    type_in(&mut n, &mut ctx, Input::Insert("替换而非追加".into()))?;
    enter(&mut n, &mut ctx)?;
    ensure!(n.note["title"] == "替换而非追加");
    n.event(&mut ctx, Input::Icon(String::new()))?;
    let child = ctx.call(json!({"op":"get","id":path[2]}))?;
    ensure!(s(&child, "icon").is_empty() && child["parentId"] == path[1]);
    let parent = ctx.call(json!({"op":"get","id":path[1]}))?;
    ctx.call(
        json!({"op":"save","kind":"note","id":path[1],"rev":parent["rev"],
        "data":{"body":"出门散步","title":"湖畔"}}),
    )?;
    n.sidebar_changed(&mut ctx);
    ensure!(
        n.parents
            == vec![
                (path[0].clone(), "旅程".to_owned()),
                (path[1].clone(), "湖畔".to_owned())
            ]
    );
    n.event(&mut ctx, Input::Action("parent:1".into()))?;
    ensure!(ctx.next.take() == Some(Route::Note(path[1].clone())));
    n.action(&mut ctx, "details")?;
    n.event(&mut ctx, Input::Icon("🗺️".into()))?;
    ensure!(ctx.field("icon") == "🗺️" && s(&n.note, "icon").is_empty());
    ctx.set("path", "新笔记本");
    n.action(&mut ctx, "apply")?;
    let child = ctx.call(json!({"op":"get","id":path[2]}))?;
    ensure!(child["parentId"].is_null() && child["path"] == "新笔记本" && child["icon"] == "🗺️");
    Ok(())
}

#[test]
fn empty_child_never_materializes_and_stale_parent_keeps_the_draft() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let parent = ctx.call(json!({"op":"save","kind":"note","data":{"title":"树","body":""}}))?;
    let id = s(&parent, "id").to_owned();
    let route = Route::NewChild {
        parent_id: id.clone(),
        path: String::new(),
    };
    ensure!(
        n.enter(
            &mut ctx,
            Route::NewChild {
                parent_id: id.clone(),
                path: "另一笔记本".into()
            }
        )
        .is_err()
    );
    n.enter(&mut ctx, route.clone())?;
    enter(&mut n, &mut ctx)?;
    type_in(&mut n, &mut ctx, Input::Insert("短".into()))?;
    type_in(
        &mut n,
        &mut ctx,
        Input::Key(Key::Named(NamedKey::Backspace), ModifiersState::empty()),
    )?;
    n.leave(&mut ctx)?;
    ensure!(
        ctx.call(json!({"op":"list","kind":"note"}))?
            .as_array()
            .is_some_and(|a| a.len() == 1)
    );
    n.enter(&mut ctx, route.clone())?;
    enter(&mut n, &mut ctx)?;
    type_in(&mut n, &mut ctx, Input::Insert("略过标题直接写".into()))?;
    ctx.call(json!({"op":"delete","id":id,"rev":parent["rev"]}))?;
    n.sidebar_changed(&mut ctx);
    ensure!(n.parents.is_empty() && n.open_parent(&mut ctx, 0).is_err());
    ensure!(n.leave(&mut ctx).is_err());
    ensure!(n.editor.text() == "略过标题直接写" && n.dirty() && n.failed);
    n.action(&mut ctx, "saveFailed")?;
    n.action(&mut ctx, "saveCopy")?;
    ensure!(n.note["parentId"].is_null() && !n.id().is_empty());
    ensure!(ctx.call(json!({"op":"get","id":n.id()}))?["body"] == "略过标题直接写");
    n.leave(&mut ctx)?;
    ensure!(n.enter(&mut ctx, route).is_err());
    Ok(())
}

#[test]
fn today_reuses_saved_entry_and_builds_periods_only_when_writing() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::Today)?;
    ensure!(!n.editing_title && !ctx.form.active());
    n.leave(&mut ctx)?;
    ensure!(ctx.call(json!({"op":"notebooks"}))? == json!([]));
    n.enter(&mut ctx, Route::Today)?;
    type_in(&mut n, &mut ctx, Input::Insert("今天的日记".into()))?;
    n.action(&mut ctx, "save")?;
    ensure!(n.note["path"] == "日记" && n.parents.len() == 2);
    ensure!(n.note["parentId"] == n.parents[1].0);
    let id = n.id().to_owned();
    n.leave(&mut ctx)?;
    n.enter(&mut ctx, Route::Today)?;
    ensure!(n.editor.text() == "今天的日记" && n.id() == id && n.parents.len() == 2);
    ensure!(
        ctx.call(json!({"op":"list","kind":"note"}))?
            .as_array()
            .is_some_and(|a| a.len() == 3)
    );
    Ok(())
}

#[test]
fn unavailable_imported_parent_never_reappears_as_a_folder_or_mutates_original_fields() -> Result<()>
{
    let (_root, mut ctx, mut n) = fixture()?;
    n.note = json!({
        "id":"child","parentId":"missing","siyuanId":"legacy",
        "title":"正文","notebook":{"name":"读书"},"path":"读书/原祖先",
        "icon":"1f331"
    });
    n.sidebar_changed(&mut ctx);
    ensure!(n.parents.is_empty() && n.display_path() == "读书");
    n.action(&mut ctx, "details")?;
    ensure!(ctx.field("path") == "读书" && ctx.field("icon") == "🌱");
    ensure!(!n.details_changed(&ctx));
    n.action(&mut ctx, "apply")?;
    ensure!(n.note["path"] == "读书/原祖先" && n.note["icon"] == "1f331");
    Ok(())
}

#[test]
fn editor_context_keeps_undo_and_rejects_hidden_or_composing_content() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("春天".into()))?;
    let mut renderer =
        plinth_render::Renderer::offscreen(640., 480., 1., crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    n.body = Rect::new(32., 125., 480., 216.);
    let mut caret = Rect::default();
    n.event(&mut ctx, Input::Action("editor:selectAll".into()))?;
    renderer.draw(|frame| caret = n.editor.paint(frame, n.body, true));
    let point = (caret.x - 3., caret.y + caret.h / 2.);
    ensure!(matches!(
        n.context(&mut ctx, point.0, point.1)?,
        Some(Target::Editor {
            selected: true,
            nonempty: true,
            undo: true,
            redo: false,
            ..
        })
    ));
    n.event(&mut ctx, Input::Action("editor:bold".into()))?;
    ensure!(n.editor.text() == "**春天**" && n.dirty());
    n.event(&mut ctx, Input::Action("editor:undo".into()))?;
    ensure!(n.editor.text() == "春天" && n.editor.selection() == "春天");
    n.event(&mut ctx, Input::Action("save".into()))?;
    ensure!(matches!(
        n.context(&mut ctx, 50., 70.)?,
        Some(Target::Note {
            saved: true,
            protected: false,
            favorite: false
        })
    ));
    n.event(&mut ctx, Input::Preedit("chun".into()))?;
    ensure!(n.context(&mut ctx, point.0, point.1)?.is_none());
    ensure!(n.suspend(&mut ctx).is_err());
    ensure!(n.editor.composing() && n.editor.selection() == "春天");
    n.event(&mut ctx, Input::Preedit(String::new()))?;
    n.event(&mut ctx, Input::Action("editor:format".into()))?;
    ensure!(n.drawer == Drawer::Format);
    ensure!(n.context(&mut ctx, point.0, point.1)?.is_none());
    n.event(&mut ctx, Input::Action("close".into()))?;
    n.event(&mut ctx, Input::Action("delete".into()))?;
    ensure!(n.drawer == Drawer::Delete);
    ensure!(ctx.call(json!({"op":"get","id":n.id()}))?["body"] == "春天");
    n.event(&mut ctx, Input::Action("close".into()))?;
    n.suspend(&mut ctx)?;
    ctx.call(
        json!({"op":"protect","id":n.id(),"rev":n.rev(),"newPassword":Uuid::new_v4().to_string()}),
    )?;
    n.resume(&mut ctx)?;
    ensure!(n.retained_id.is_some() && n.editor.text().is_empty());
    ensure!(n.context(&mut ctx, point.0, point.1)?.is_none());
    Ok(())
}

#[test]
fn suspend_keeps_form_and_selection_and_resume_rechecks_even_without_sync() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::NewIn("随笔".to_owned()))?;
    type_in(&mut n, &mut ctx, Input::Preedit("hua".into()))?;
    ensure!(n.suspend(&mut ctx).is_err());
    ensure!(ctx.form.composing() && n.id().is_empty());
    type_in(&mut n, &mut ctx, Input::Insert("花期".into()))?;
    n.suspend(&mut ctx)?;
    n.resume(&mut ctx)?;
    ensure!(n.editing_title && ctx.focused("noteTitle") && ctx.field("noteTitle") == "花期");
    let id = n.id().to_owned();
    ensure!(!id.is_empty());
    enter(&mut n, &mut ctx)?;
    type_in(&mut n, &mut ctx, Input::Insert("桃花开了".into()))?;
    n.event(&mut ctx, Input::Action("editor:selectAll".into()))?;
    n.suspend(&mut ctx)?;
    ensure!(ctx.call(json!({"op":"get","id":id}))?["body"] == "桃花开了");
    n.resume(&mut ctx)?;
    ensure!(n.editor.selection() == "桃花开了" && n.editor.can_undo());
    n.suspend(&mut ctx)?;
    ctx.call(json!({"op":"save","kind":"note","id":id,"rev":n.rev(),"data":{"body":"远端版本"}}))?;
    n.resume(&mut ctx)?;
    ensure!(n.editor.text() == "远端版本" && n.editor.selection().is_empty());
    n.suspend(&mut ctx)?;
    ctx.call(json!({"op":"delete","id":id,"rev":n.rev()}))?;
    n.resume(&mut ctx)?;
    ensure!(n.editor.text().is_empty() && ctx.open_note_id.is_none());
    ensure!(ctx.next.take() == Some(Route::Library));
    Ok(())
}

#[test]
fn overlay_preserves_manual_scroll_away_from_the_caret() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("合成的一段文字\n\n".repeat(80)))?;
    n.editor.jump(0);
    let mut renderer =
        plinth_render::Renderer::offscreen(640., 480., 1., crate::theme::bg(), None, None)
            .expect("offscreen renderer");
    let body = Rect::new(16., 88., 540., 240.);
    let mut paint = |n: &mut Notes| {
        let mut y = 0.;
        renderer.draw(|frame| y = n.editor.paint(frame, body, true).y);
        y
    };
    let start = paint(&mut n);
    n.editor.scroll(145.);
    let scrolled = paint(&mut n);
    ensure!(scrolled < start - 100.);
    n.suspend(&mut ctx)?;
    n.blur();
    n.resume(&mut ctx)?;
    ensure!((paint(&mut n) - scrolled).abs() < 1.);
    Ok(())
}

#[test]
fn overlay_rechecks_references_while_preserving_search_input() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let target =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"示例目标","body":"内容"}}))?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("引用方".into()))?;
    n.event(&mut ctx, Input::Action("editor:reference".into()))?;
    type_in(&mut n, &mut ctx, Input::Insert("示例".into()))?;
    ensure!(n.items.len() == 1 && n.items[0]["id"] == target["id"]);
    n.suspend(&mut ctx)?;
    ctx.call(json!({"op":"protect","id":target["id"],"rev":target["rev"],"newPassword":Uuid::new_v4().to_string()}))?;
    n.resume(&mut ctx)?;
    ensure!(ctx.focused("refQuery") && ctx.field("refQuery") == "示例");
    ensure!(n.items.is_empty() && n.reference_options.is_empty());
    Ok(())
}
