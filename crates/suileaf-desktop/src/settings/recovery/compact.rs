//! 最小桌面窗口内，附带所属笔记的冲突凭据也必须可达。
use super::super::{Settings, Tab};
use super::{Item, Recovery};
use crate::ui::*;
use plinth_render::Renderer;

fn page(settings: &mut Settings, ctx: &mut Ctx, group_link: &str) -> Result<Vec<String>> {
    let mut surface = Surface::default();
    let mut renderer = Renderer::offscreen(767., 646., 1., crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|f| {
        let area = f.bounds();
        let mut ui = Ui {
            f,
            ctx,
            surface: &mut surface,
        };
        settings.draw(&mut ui, area);
    }));
    let mut controls = vec![
        "recovery.back".to_string(),
        "recovery.separate".to_string(),
        "recovery.unlock".to_string(),
        group_link.to_string(),
    ];
    controls.extend(surface.tabs.iter().map(|key| format!("$field:{key}")));
    let sidebar = surface
        .hits
        .rect_of(&"prefs.conflicts".to_owned())
        .context("缺少侧栏的冲突入口")?;
    for id in controls {
        let r = surface.hits.rect_of(&id).context("缺少分支密码控件")?;
        assert!(r.x >= sidebar.right() && r.y >= 0. && r.right() <= 767. && r.bottom() <= 616.);
        assert!(r.h >= 28. && r.w >= 60.);
        assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&id));
    }
    Ok(surface.tabs)
}

#[test]
fn attachment_and_owner_fields_fit_on_two_pages_and_clear_together() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let item = Item::parse(
        &json!({
            "id":"asset", "kind":"asset", "rev":"conflict-asset", "locked":true,
            "choices":[
                {"id":"asset","kind":"asset","rev":"left","locked":true,"deleted":false},
                {"id":"asset","kind":"asset","rev":"right","locked":true,"deleted":false}
            ],
            "ownerChoices":[
                {"id":"owner","kind":"note","rev":"owner-left","locked":true,"deleted":false},
                {"id":"owner","kind":"note","rev":"owner-right","locked":true,"deleted":false}
            ]
        }),
        true,
    )?;
    let mut settings = Settings {
        tab: Tab::Conflicts,
        recovery: Recovery {
            conflicts: true,
            items: vec![item],
            loaded: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let action = |name: &str| Input::Action(format!("recovery.{name}"));
    settings.event(&mut ctx, action("entry.0"))?;
    ctx.set(super::PASS, "synthetic-default");
    settings.event(&mut ctx, action("separate"))?;
    assert!(ctx.field(super::PASS).is_empty());

    let first = page(&mut settings, &mut ctx, "recovery.next-group")?;
    assert_eq!(first.len(), 5);
    for key in &first {
        ctx.set(key, "synthetic-first");
    }
    settings.event(&mut ctx, action("next-group"))?;
    let second = page(&mut settings, &mut ctx, "recovery.prev-group")?;
    assert_eq!(second.len(), 3);
    assert!(first.iter().all(|key| !ctx.field(key).is_empty()));
    assert_eq!(second.iter().filter(|key| !first.contains(key)).count(), 1);
    for key in &second {
        ctx.set(key, "synthetic-second");
    }
    settings.event(&mut ctx, action("separate"))?;
    assert!(
        first
            .iter()
            .chain(&second)
            .all(|key| ctx.field(key).is_empty())
    );
    assert!(ctx.focused(super::PASS));
    Ok(())
}
