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
    let first = &rows[0];
    ensure!(first["body"] == "今天晴朗" && first["date"] == date);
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
    ensure!(ctx.open_note_id.is_none());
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
