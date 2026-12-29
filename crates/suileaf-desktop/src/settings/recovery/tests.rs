//! 冲突候选、分支密码、回收站与长文对比的合成用例。
use super::*;

#[test]
fn resolution_sends_all_heads_token_and_only_current_candidates() -> Result<()> {
    let item = Item::parse(
        &json!({
            "kind":"note","id":"entry","rev":"snapshot","choices":[
                {"id":"entry","rev":"remote"},{"id":"entry","rev":"local","deleted":true}
            ]
        }),
        true,
    )?;
    let history = json!([
        {"kind":"note","id":"entry","rev":"local","deleted":true},
        {"kind":"note","id":"entry","rev":"remote","body":"第二版"},
        {"kind":"note","id":"entry","rev":"base","body":"第一版"}
    ]);
    assert_eq!(
        item.preview_request(0)?,
        json!({"op":"getRevision","id":"entry","rev":"remote"})
    );
    assert_eq!(
        item.preview_request(1)?,
        json!({"op":"getRevision","id":"entry","rev":"local"})
    );
    assert!(item.preview_request(2).is_err());
    let v = [
        item.candidate(0, &history[1])?,
        item.candidate(1, &history[0])?,
    ];
    assert!(item.candidate(0, &history[0]).is_err());
    assert!(item.candidate(0, &history[2]).is_err());
    assert_eq!(v[0].rev, "remote");
    assert!(v[1].deleted);
    assert_eq!(
        item.write_request(&v[1])?,
        json!({
            "op":"resolve","id":"entry","rev":"snapshot","chosenRev":"local"
        })
    );
    assert!(item.write_request(&Version::new(&history[2])?).is_err());
    assert!(item.versions(&json!([history[0]])).is_err());
    Ok(())
}

#[test]
fn passwords_are_bound_to_locked_candidate_revisions_only() -> Result<()> {
    let item = Item::parse(
        &json!({
            "kind":"note","id":"n","rev":"snapshot","locked":true,"choices":[
                {"id":"n","rev":"a","locked":true},
                {"id":"n","rev":"open","locked":false},
                {"id":"n","rev":"b","locked":true}
            ]
        }),
        true,
    )?;
    assert_eq!(
        item.protected
            .iter()
            .map(|c| c.rev.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    let mut panel = Recovery {
        conflicts: true,
        items: vec![item],
        active: Some(0),
        ..Default::default()
    };
    let mut read = panel.selected()?.preview_request(0)?;
    assert!(panel.authorize(&mut read).is_err());
    panel.secret = Zeroizing::new("one".to_owned());
    panel.authorize(&mut read)?;
    assert_eq!(
        read,
        json!({"op":"getRevision","id":"n","rev":"a","password":"one"})
    );
    panel.separate = true;
    panel.secret = Zeroizing::new("after".to_owned());
    panel
        .passwords
        .insert("a".into(), Zeroizing::new("first".to_owned()));
    panel
        .passwords
        .insert("b".into(), Zeroizing::new("second".to_owned()));
    let expected = json!({"a":"first","b":"second"});
    let item = panel.selected()?;
    for i in 0..item.heads.len() {
        let mut req = item.preview_request(i)?;
        panel.authorize(&mut req)?;
        assert_eq!(req["passwords"], expected);
        assert_eq!(req["password"], "after");
        assert_eq!(req["rev"], item.heads[i]);
    }
    let open = json!({"id":"n","kind":"note","rev":"open","locked":false});
    let selected = item.candidate(1, &open)?;
    assert!(
        item.candidate(
            1,
            &json!({"id":"n","kind":"note","rev":"open","locked":true})
        )
        .is_err()
    );
    let mut write = item.write_request(&selected)?;
    panel.authorize(&mut write)?;
    assert_eq!(
        write,
        json!({"op":"resolve","id":"n","rev":"snapshot","chosenRev":"open","password":"after","passwords":expected})
    );
    Ok(())
}

#[test]
fn protected_owners_authorize_without_becoming_candidates() -> Result<()> {
    let mut metadata = json!({
        "kind":"asset","id":"pic","rev":"snapshot",
        "choices":[
            {"id":"pic","rev":"a","locked":true},
            {"id":"pic","rev":"b","locked":true}
        ],
        "ownerChoices":[
            {"kind":"note","id":"n","rev":"owner-a","locked":true},
            {"kind":"note","id":"n","rev":"owner-b","locked":true}
        ]
    });
    let item = Item::parse(&metadata, true)?;
    assert!(item.locked);
    assert_eq!(item.protected.len(), GROUP + 1);
    assert_eq!(item.protected[GROUP].label, "所属笔记 版本 owner-b");
    assert_eq!(item.heads, ["a", "b"]);
    assert!(item.preview_request(2).is_err());
    assert!(
        item.write_request(&Version::new(&metadata["ownerChoices"][0])?)
            .is_err()
    );
    let passwords = item
        .protected
        .iter()
        .enumerate()
        .map(|(i, c)| (c.rev.clone(), Zeroizing::new(format!("old-{i}"))))
        .collect();
    let panel = Recovery {
        active: Some(0),
        conflicts: true,
        separate: true,
        items: vec![item],
        secret: Zeroizing::new("new".into()),
        passwords,
        ..Default::default()
    };
    let item = panel.selected()?;
    let mut read = item.preview_request(1)?;
    let mut write = item.write_request(&Version::new(&metadata["choices"][1])?)?;
    panel.authorize(&mut read)?;
    panel.authorize(&mut write)?;
    assert_eq!(
        read["passwords"],
        json!({"a":"old-0","b":"old-1","owner-a":"old-2","owner-b":"old-3"})
    );
    assert_eq!(read["passwords"], write["passwords"]);
    assert_eq!(write["chosenRev"], "b");
    metadata["ownerChoices"][0]["rev"] = json!("a");
    assert!(Item::parse(&metadata, true).is_err());
    Ok(())
}

#[test]
fn trash_only_restores_live_revisions_of_the_selected_record() -> Result<()> {
    let deleted = json!({"kind":"row","id":"row1","rev":"d","deleted":true});
    let item = Item::parse(&deleted, false)?;
    assert_eq!(
        item.preview_request(0)?,
        json!({"op":"history","id":"row1"})
    );
    let row = json!({"kind":"row","id":"row1","rev":"c","amount":"32.50"});
    assert!(item.versions(&json!([row])).is_err());
    let history = json!([deleted, row]);
    let versions = item.versions(&history)?;
    assert_eq!(versions.len(), 1);
    assert!(versions[0].body.contains("32.50"));
    assert_eq!(
        item.write_request(&versions[0])?,
        json!({
            "op":"restore","id":"row1","rev":"d","targetRev":"c"
        })
    );
    let newer = json!({"kind":"row","id":"row1","rev":"e","deleted":false});
    assert!(item.versions(&json!([newer, deleted, row])).is_err());
    let mut changed = history;
    changed[1]["id"] = json!("row2");
    assert!(item.versions(&changed).is_err());
    changed[1]["id"] = json!("row1");
    changed[1]["locked"] = json!(true);
    assert!(item.versions(&changed).is_err());
    Ok(())
}

#[test]
fn comparison_and_delete_confirmation_fit_with_long_text() -> Result<()> {
    use plinth_render::Renderer;
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let mut renderer = Renderer::offscreen(687., 494., 1., crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    let mut panel = Recovery {
        conflicts: true,
        previews: vec![
            Version::new(&json!({"rev":"live","body":"日志正文\n".repeat(42)}))?,
            Version::new(&json!({"rev":"deleted","deleted":true}))?,
        ],
        ..Default::default()
    };
    let mut surface = Surface::default();
    for confirm in [false, true] {
        if confirm {
            panel.action(&mut ctx, "down")?;
            panel.action(&mut ctx, "pick.1")?;
            assert!(panel.line > 0);
        }
        surface.reset();
        surface.increased_contrast = confirm;
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            let mut ui = Ui {
                f,
                ctx: &mut ctx,
                surface: &mut surface,
            };
            panel.preview(&mut ui, area);
        }));
        let buttons = if confirm {
            ["cancel", "confirm"]
        } else {
            ["pick.0", "pick.1"]
        };
        for action in ["back", "up", "down"].into_iter().chain(buttons) {
            let id = format!("recovery.{action}");
            let r = surface.hits.rect_of(&id).context("缺少版本对比控件")?;
            assert!(r.x >= 0. && r.y >= 0. && r.right() <= 687. && r.bottom() <= 494.);
            assert!(r.w >= 60. && r.h >= 28.);
            assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&id));
        }
    }
    Ok(())
}

#[test]
fn live_comparison_tracks_theme_changes_without_reopening_the_record() -> Result<()> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            theme::configure(&json!({"mode":"system"}));
        }
    }
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let _reset = Reset;
    let mut panel = Recovery {
        conflicts: true,
        previews: vec![
            Version::new(&json!({"rev":"left","body":"第一版"}))?,
            Version::new(&json!({"rev":"right","body":"第二版"}))?,
        ],
        confirm: Some(1),
        ..Default::default()
    };
    let mut surface = Surface::default();
    for mode in ["light", "abyss"] {
        theme::configure(&json!({"mode":mode,"accent":"blue"}));
        assert_eq!(theme::dark(), mode == "abyss");
        let mut renderer =
            plinth_render::Renderer::offscreen(687., 494., 1., theme::bg(), None, None)
                .map_err(|e| anyhow!(e))?;
        surface.reset();
        surface.increased_contrast = true;
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            panel.preview(
                &mut Ui {
                    f,
                    ctx: &mut ctx,
                    surface: &mut surface,
                },
                area,
            );
        }));
        let img = renderer.image().context("缺少版本对比预览")?;
        // 两侧各取卡片中部空白处，避免文字、边缘高光和操作按钮。
        for x in [img.width / 4, img.width * 3 / 4] {
            let pixel = img.pixels[((img.height / 2) * img.width + x) as usize];
            let card = Color::hex(pixel);
            assert_eq!(card.luminance() < 0.30, mode == "abyss");
            assert!(theme::ink().contrast(card) >= 4.5);
        }
        // 高对比度下两侧差异标记均为实色。允许不同绘制后端有一档量化误差。
        assert_ne!(theme::accent(), theme::gold());
        for tone in [theme::accent(), theme::gold()] {
            assert!(img.pixels.iter().any(|&pixel| {
                let actual = Color::hex(pixel);
                (actual.r - tone.r).abs() <= 1.1 / 255.
                    && (actual.g - tone.g).abs() <= 1.1 / 255.
                    && (actual.b - tone.b).abs() <= 1.1 / 255.
            }));
        }
        assert_eq!(panel.confirm, Some(1));
    }
    Ok(())
}

#[test]
fn wrap_respects_graphemes_and_attachment_data_is_omitted() -> Result<()> {
    let mut v = Version::new(&json!({"rev":"r","body":"春\r\n👩‍🌾好","base64":"ignored"}))?;
    assert!(!v.body.contains("ignored"));
    v.wrap(1., |_| 1.);
    assert_eq!(v.line(1), Some("春"));
    assert_eq!(v.line(2), Some("👩‍🌾"));
    assert_eq!(v.line(3), Some("好"));
    Ok(())
}
