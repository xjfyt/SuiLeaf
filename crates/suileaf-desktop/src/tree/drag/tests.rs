//! 验证拖放使用的行身份、有效区域与延迟滚动。测试只构造合成快照。
use super::*;

fn sample(ctx: &mut Ctx) -> Result<SidebarTree> {
    ctx.status = json!({"unlocked":true,"vaultId":"test"});
    ctx.sidebar_dirty = false;
    let model = Model::build(
        &json!([
            {"id":"p","rev":"p1","path":"甲","favorite":true},
            {"id":"c","rev":"c1","path":"甲","parentId":"p"},
            {"id":"n","rev":"n1","path":"甲/书"},
            {"id":"l","locked":true,"rev":"hidden"},
        ]),
        &json!([]),
        &json!([
            {"id":"a","rev":"a1","path":"甲"},
            {"id":"b","rev":"b1","path":"乙"},
        ]),
    )?;
    Ok(SidebarTree {
        rows: model.rows(&HashSet::new()),
        model,
        token: "synthetic".into(),
        vault_id: ctx.status["vaultId"].clone(),
        drawn: true,
        area: Rect::new(0., 0., 206., view::STEP * 20.),
        capacity: 20,
        ..Default::default()
    })
}

fn arm(tree: &mut SidebarTree, ctx: &Ctx, key: &str) -> Result<()> {
    let at = tree.visible_row(key)?;
    let r = tree.visible_rect(at).context("源行超出视口")?;
    assert!(tree.arm_drag(ctx, &format!("tree.open:{at}"), r.x + 88., r.y + 16.));
    Ok(())
}

#[test]
fn only_real_rows_can_start_and_only_valid_destinations_can_receive() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut ctx = Ctx::new(dir.path().join("vault"))?;
    let mut tree = sample(&mut ctx)?;
    for (at, row) in tree.rows.clone().iter().enumerate() {
        let r = view::row_at(tree.area, at);
        if row.locked || row.key.is_empty() || row.kind == Kind::Header || row.id.is_empty() {
            assert!(!tree.arm_drag(&ctx, &format!("tree.open:{at}"), r.x + 82., r.y + 16.));
        }
        if row.locked || row.key.is_empty() {
            assert!(row.move_ref().is_none());
        }
        assert!(!tree.arm_drag(&ctx, &format!("tree.icon:{at}"), r.x + 82., r.y + 16.));
    }
    for (from, to, y, position) in [
        ("note:p", "note:n", 2., "before"),
        ("note:p", "note:n", 16., "inside"),
        ("note:p", "note:n", 30., "after"),
        ("note:p", "path:甲/书", 2., "inside"),
        ("note:p", "notebooks", 30., "inside"),
        ("path:乙", "path:甲/书", 2., "before"),
        ("path:乙", "path:甲/书", 16., "inside"),
        ("path:乙", "path:甲/书", 30., "after"),
        ("path:乙", "notebooks", 16., "inside"),
        ("path:甲", "path:甲/书", 16., ""),
        ("path:乙", "note:p", 16., ""),
        ("note:p", "note:p", 2., ""),
        ("note:p", "note:c", 2., ""),
        ("note:p", "note:l", 2., ""),
        ("note:p", "favorites", 2., ""),
    ] {
        arm(&mut tree, &ctx, from)?;
        let target = tree.visible_row(to)?;
        let r = view::row_at(tree.area, target);
        tree.drag_to(r.x + 69., r.y + y);
        assert_eq!(tree.allowed_drop(), Some(!position.is_empty()));
        let release = tree.release_drag(&ctx);
        if position.is_empty() {
            assert!(release.is_none());
        } else {
            let Some(Release::Move(source, dest, how)) = release else {
                bail!("丢失有效落点")
            };
            assert_eq!(
                source,
                tree.rows[tree.visible_row(from)?].move_ref().unwrap()
            );
            assert_eq!(dest, tree.rows[target].move_ref().unwrap());
            assert_eq!(position, how);
        }
    }
    Ok(())
}

#[test]
fn scroll_keeps_the_source_but_a_new_snapshot_or_session_cancels_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut ctx = Ctx::new(dir.path().join("vault"))?;
    let mut tree = sample(&mut ctx)?;
    let mut surface = Surface::default();
    tree.capacity = 3;
    tree.area.h = view::STEP * 3.;
    tree.offset = tree.visible_row("path:甲")? - 1;
    arm(&mut tree, &ctx, "path:甲")?;
    let start = tree.offset;
    tree.drag_to(80., tree.area.bottom() - 5.);
    tree.scroll_drag(&mut surface);
    assert_eq!(tree.offset, start);
    assert!(surface.next_frame.is_some());
    tree.drag.as_mut().unwrap().scroll = Some((1, Instant::now()));
    tree.scroll_drag(&mut surface);
    assert_eq!(tree.offset, start + 1);
    tree.drag_to(80., 5.);
    tree.scroll_drag(&mut surface);
    tree.drag.as_mut().unwrap().scroll = Some((-1, Instant::now()));
    tree.scroll_drag(&mut surface);
    assert_eq!(tree.offset, start);
    tree.wheel_drag(80., 12., -view::STEP);
    assert_eq!(tree.offset, start - 1);
    assert!(tree.release_drag(&ctx).is_none());
    tree.drawn = true;
    arm(&mut tree, &ctx, "path:甲")?;
    ctx.reset();
    assert!(tree.release_drag(&ctx).is_none());
    arm(&mut tree, &ctx, "path:甲")?;
    tree.rebuild();
    assert!(!tree.captured());
    Ok(())
}
