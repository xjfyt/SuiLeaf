//! 合成数据验证日记和链接的只读、可见性、重试及并发边界。
use anyhow::{Context, Result};
use serde_json::{Value, json};
use suileaf_core::Service;
use suileaf_store::Vault;
use tempfile::TempDir;

fn fixture() -> Result<(TempDir, Service, Value)> {
    let root = tempfile::tempdir()?;
    let mut app = Service::new(root.path().join("vault"));
    let vault = app.call(json!({"op":"openLocal"}))?["vaultId"].take();
    Ok((root, app, vault))
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect()
}

#[test]
fn only_a_current_template_draft_is_saved_and_it_cannot_replace_existing_content() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let peek = json!({"op":"dailyTemplate","vaultId":vault,"date":"2024-02-29"});
    let empty = json!({"id":"","rev":"","title":"","body":""});
    assert_eq!(app.call(peek.clone())?, empty);
    assert!(
        app.call(json!({"op":"save","vaultId":"other","kind":"note","data":{"body":"副本"}}))
            .is_err()
    );
    let body = "# {{date}} {{weekday}}\n\n- [ ] 记录\n\n| 项目 |\n| --- |\n| {{unknown}} |";
    let note = app.call(json!({"op":"save","kind":"note","id":"sample","data":{
        "title":"我的模板","body":body,"tags":["样例"],"path":"模板"
    }}))?;
    let set = json!({"op":"setDailyTemplate","vaultId":vault,"expectedId":"","id":"sample","rev":note["rev"]});
    let before = app.call(json!({"op":"status"}))?["pending"].clone();
    assert_eq!(app.call(set.clone())?["body"], "");
    assert!(app.call(set).is_err());
    assert_eq!(
        app.call(json!({"op":"dailyTemplate","vaultId":vault}))?["title"],
        "我的模板"
    );
    let draft = app.call(peek.clone())?;
    assert_eq!(
        draft["body"],
        body.replace("{{date}} {{weekday}}", "2024-02-29 星期四")
    );
    assert!(draft.get("tags").is_none() && draft.get("path").is_none());
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], before);
    app.call(json!({"op":"lock"}))?;
    assert!(app.call(peek.clone()).is_err());
    app.call(json!({"op":"openLocal"}))?;
    assert_eq!(app.call(peek.clone())?, draft);

    let mut save = json!({"op":"save","vaultId":vault,"kind":"note","diaryTree":true,
        "templateId":draft["id"],"templateRev":draft["rev"],
        "data":{"date":"2024-02-29","title":"日记","body":"独立编辑"}});
    for (field, value) in [
        ("templateId", "other"),
        ("vaultId", "other"),
        ("id", "sample"),
        ("templateRev", "old"),
    ] {
        let mut bad = save.clone();
        bad[field] = json!(value);
        assert!(app.call(bad).is_err());
    }
    let fresh = app.call(
        json!({"op":"save","kind":"note","id":"sample","rev":note["rev"],
        "data":{"title":"模板二","body":"新版本"}}),
    )?;
    assert!(app.call(save.clone()).is_err());
    assert_eq!(app.call(peek.clone())?["body"], "新版本");
    save["templateRev"] = fresh["rev"].clone();
    let saved = app.call(save.clone())?;
    assert_eq!(saved["body"], "独立编辑");
    assert_eq!(saved["path"], "日记");
    assert!(saved.get("templateRev").is_none());
    assert!(app.call(save).is_err());
    assert_eq!(app.call(peek.clone())?["body"], "");
    assert_eq!(
        app.call(json!({"op":"get","id":"sample"}))?["body"],
        "新版本"
    );

    let mut clear = json!({"op":"setDailyTemplate","vaultId":vault,"id":null,"rev":null,
        "expectedId":"sample","expectedRev":note["rev"]});
    assert!(app.call(clear.clone()).is_err());
    clear["expectedRev"] = fresh["rev"].clone();
    assert_eq!(app.call(clear)?, empty);
    assert_eq!(app.call(peek)?, empty);
    Ok(())
}

#[test]
fn unavailable_and_linked_template_sources_never_publish_content() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let peek = json!({"op":"dailyTemplate","vaultId":vault,"date":"2032-01-23"});
    let set = |n: &Value| json!({"op":"setDailyTemplate","vaultId":vault,"id":n["id"],"rev":n["rev"],"expectedId":""});
    for body in [
        "![[table:records]]",
        "![图](asset://photo)",
        "`asset://photo`",
    ] {
        let unsafe_note = app.call(json!({"op":"save","kind":"note","data":{"body":body}}))?;
        assert!(app.call(set(&unsafe_note)).is_err());
    }
    for op in ["delete", "protect"] {
        let n =
            app.call(json!({"op":"save","kind":"note","data":{"title":"样例","body":"测试草稿"}}))?;
        assert_eq!(app.call(set(&n))?["id"], n["id"]);
        app.call(json!({"op":op,"id":n["id"],"rev":n["rev"],"newPassword":uuid::Uuid::new_v4().to_string()}))?;
        assert_eq!(
            app.call(peek.clone())?,
            json!({"id":"","rev":"","title":"","body":""})
        );
        assert!(app.call(set(&n)).is_err());
        assert!(
            app.call(
                json!({"op":"save","vaultId":vault,"kind":"note","templateId":n["id"],
            "templateRev":n["rev"],"data":{"date":"2032-01-23","body":"草稿"}})
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn suggestions_are_read_only_and_chosen_dates_are_idempotent() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let query =
        |q: &str| json!({"op":"linkSuggestions","vaultId":vault,"query":q,"today":"2025-01-01"});
    let create = json!({"op":"createDailyLink","vaultId":vault,"date":"2024-12-27"});
    let template = app.call(json!({"op":"save","kind":"note","id":"t","data":{"title":"天气","body":"{{date}} / {{weekday}}"}}))?;
    app.call(json!({"op":"setDailyTemplate","vaultId":vault,"id":"t","rev":template["rev"]}))?;
    let before = app.call(json!({"op":"status"}))?["pending"].clone();
    for (q, expected) in [
        ("昨天", "2024-12-31"),
        ("上周五", "2024-12-27"),
        ("9月25日", "2025-09-25"),
    ] {
        let proposal = app.call(query(q))?;
        assert_eq!(proposal[0]["date"], expected);
        assert_eq!(proposal[0]["create"], true);
        assert_eq!(proposal[0]["markdown"], "");
    }
    assert_eq!(app.call(query("2月29日"))?, json!([]));
    assert_eq!(app.call(query("天气"))?[0]["markdown"], "[[t|天气]]");
    assert!(app.call(query(&"x".repeat(1025))).is_err());
    for (key, val) in [("date", "2024-12-32"), ("vaultId", "other")] {
        let mut bad = create.clone();
        bad[key] = json!(val);
        assert!(app.call(bad).is_err());
    }
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], before);
    let new = app.call(create.clone())?;
    let first = app.call(json!({"op":"get","id":new["id"]}))?;
    assert_eq!(first["body"], "2024-12-27 / 星期五");
    assert!(first["parentId"].is_string());
    assert_eq!(new["create"], false);
    let retry = app.call(create.clone())?;
    assert_eq!(retry["id"], new["id"]);
    assert_eq!(retry["rev"], new["rev"]);
    let mut no_self = query("上周五");
    no_self["excludeId"] = new["id"].clone();
    assert_eq!(app.call(no_self)?, json!([]));
    app.call(json!({"op":"save","kind":"note","data":{"date":"2024-12-27","title":"另一篇"}}))?;
    assert!(app.call(create).is_err());
    let results = app.call(query("上周五"))?;
    let results = results.as_array().context("未收到日期候选")?;
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|n| n["create"] == false && n.get("body").is_none())
    );
    Ok(())
}

#[test]
fn links_are_deduplicated_and_titles_must_resolve_unambiguously() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let mut add = |id: &str, title: &str, path: &str, body: &str| {
        app.call(json!({
            "op":"save","id":id,"kind":"note","data":{"title":title,"path":path,"body":body}
        }))
    };
    let a = add(
        "a",
        "原稿",
        "甲",
        concat!(
            "---\ntitle: '[[ignored]]'\n---\n\n",
            "[[b|别名]] [[b#一节]] [重复](note://b) [[a]] [[#本页]]\n\n",
            "[[重名]] [[乙/重名#要点]] [细节](./Project%20One.md#part)\n\n",
            "[见](suileaf://note/extra) [[missing]] [外部](https://ignored)\n\n",
            "![图](ignored) ![[ignored]] `[[ignored]]`\n\n",
            "```md\n[[ignored]]\n```\n"
        ),
    )?;
    let b = add(
        "b",
        "含|别名]]\n[[ignored]] asset://name",
        "册",
        "[[原稿#段落|出处]] [重复](a)",
    )?;
    add("other", "重名", "甲", "")?;
    add("chosen", "重名", "乙", "")?;
    add("project", "Project One", "", "")?;
    add("extra", "额外", "", "")?;
    add("ignored", "忽略", "", "`[[a]]` ![[a]]")?;
    let links =
        |row: &Value| json!({"op":"noteLinks","vaultId":vault,"id":row["id"],"rev":row["rev"]});
    let resolve = |target: &str| json!({"op":"resolveNoteLink","vaultId":vault,"target":target});
    let result = app.call(links(&a))?;
    assert_eq!(
        ids(&result["outgoing"]),
        ["b", "chosen", "project", "extra"]
    );
    assert_eq!(ids(&result["incoming"]), ["b"]);
    assert!(result["incoming"][0].get("body").is_none());
    let markdown = result["outgoing"][0]["markdown"].as_str().unwrap();
    assert!(markdown.starts_with("[[b|") && !markdown.contains("asset://"));
    assert_eq!(plinth_markdown::note_links::extract(markdown).count(), 1);
    assert_eq!(ids(&app.call(links(&b))?["incoming"]), ["a"]);
    assert_eq!(app.call(resolve("乙/重名.md#段落"))?["id"], "chosen");
    assert_eq!(app.call(resolve("suileaf://note/b#说明"))?["rev"], b["rev"]);
    for target in [
        "重名",
        "#仅标题",
        "../b",
        "file:///b",
        "https://b",
        "asset://b",
        "table:b",
        "note://原稿",
    ] {
        assert!(app.call(resolve(target)).is_err());
    }
    let moved = app.call(json!({"op":"save","kind":"note","id":"b","rev":b["rev"],"data":{"title":"新版","body":""}}))?;
    assert!(app.call(links(&b)).is_err());
    assert_eq!(app.call(links(&a))?["outgoing"][0]["title"], "新版");
    assert_eq!(app.call(links(&a))?["incoming"], json!([]));
    app.call(json!({"op":"save","kind":"note","data":{"title":"b"}}))?;
    app.call(json!({"op":"delete","id":"b","rev":moved["rev"]}))?;
    assert!(app.call(resolve("b")).is_err());
    assert_eq!(
        ids(&app.call(links(&a))?["outgoing"]),
        ["chosen", "project", "extra"]
    );
    Ok(())
}

#[test]
fn hidden_ancestors_and_locked_targets_cannot_reappear_in_navigation() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let parent = app.call(json!({"op":"save","kind":"note","id":"p",
        "data":{"title":"上级","path":"日常","body":"[[child]]"}}))?;
    let child = app.call(
        json!({"op":"save","kind":"note","id":"child","parentRev":parent["rev"],
        "data":{"title":"下级","parentId":"p","body":"[[p]]"}}),
    )?;
    let query =
        |q: &str| json!({"op":"linkSuggestions","vaultId":vault,"query":q,"today":"2025-01-02"});
    let links = json!({"op":"noteLinks","vaultId":vault,"id":"child","rev":child["rev"]});
    let resolve = json!({"op":"resolveNoteLink","vaultId":vault,"target":"日常/上级/下级"});
    assert_eq!(app.call(resolve.clone())?["path"], "日常/上级");
    assert_eq!(ids(&app.call(links.clone())?["incoming"]), ["p"]);
    assert_eq!(ids(&app.call(links.clone())?["outgoing"]), ["p"]);
    let hidden = app.call(json!({"op":"protect","id":"p","rev":parent["rev"],"newPassword":uuid::Uuid::new_v4().to_string()}))?;
    assert!(app.call(resolve).is_err());
    assert_eq!(app.call(query("上级"))?, json!([]));
    assert_eq!(app.call(query("下级"))?[0]["path"], "日常");
    assert_eq!(app.call(links)?, json!({"incoming":[],"outgoing":[]}));
    assert!(
        app.call(json!({"op":"noteLinks","vaultId":vault,"id":"p","rev":hidden["rev"]}))
            .is_err()
    );
    Ok(())
}

#[test]
fn conflicting_heads_disable_both_directions_and_the_local_template() -> Result<()> {
    let root = tempfile::tempdir()?;
    let password = uuid::Uuid::new_v4().to_string();
    let path = root.path().join("left");
    let (mut left, _) = Vault::create(&path, &password)?;
    let mut right = Vault::bootstrap(&root.path().join("right"), &password, &left.header()?)?;
    let base = left.put(
        "ref",
        "note",
        None,
        &json!({"title":"冲突","body":"[[doc]]"}),
        None,
    )?;
    let rev = base["rev"].as_str().unwrap();
    right.apply_revision(rev, &left.export_revision(rev)?)?;
    left.set_local("dailyTemplate", &json!("ref"))?;
    assert!(right.get_local("dailyTemplate")?.is_none());
    let doc = left.put("doc", "note", None, &json!({"body":"[[ref]]"}), None)?;
    left.put(
        "ref",
        "note",
        Some(rev),
        &json!({"title":"冲突","body":"左 [[doc]]"}),
        None,
    )?;
    let branch = right.put(
        "ref",
        "note",
        Some(rev),
        &json!({"title":"冲突","body":"右 [[doc]]"}),
        None,
    )?;
    let rev = branch["rev"].as_str().unwrap();
    left.apply_revision(rev, &right.export_revision(rev)?)?;
    assert_eq!(left.conflict_count()?, 1);
    drop(left);
    let mut app = Service::new(path);
    let vault = app.call(json!({"op":"unlock","password":password}))?["vaultId"].take();
    assert_eq!(
        app.call(json!({"op":"dailyTemplate","vaultId":vault,"date":"2024-01-02"}))?["id"],
        ""
    );
    assert_eq!(
        app.call(
            json!({"op":"linkSuggestions","vaultId":vault,"today":"2024-01-02","query":"冲突"})
        )?,
        json!([])
    );
    assert_eq!(
        app.call(json!({"op":"noteLinks","vaultId":vault,"id":"doc","rev":doc["rev"]}))?,
        json!({"incoming":[],"outgoing":[]})
    );
    assert!(
        app.call(json!({"op":"resolveNoteLink","vaultId":vault,"target":"ref"}))
            .is_err()
    );
    Ok(())
}

#[test]
fn consecutive_suggestions_stop_at_forty_and_invalidate_on_changes() -> Result<()> {
    let (_root, mut app, vault) = fixture()?;
    let first = app.call(json!({"op":"save","kind":"note","id":"first",
        "data":{"title":"计划","body":"只出现在正文","tags":["仅标签字段"]}}))?;
    for i in 1..=45 {
        app.call(json!({"op":"save","kind":"note","data":{"title":format!("计划 {i}")}}))?;
    }
    let suggestions =
        |q: &str| json!({"op":"linkSuggestions","vaultId":vault,"query":q,"today":"2030-06-17"});
    assert_eq!(ids(&app.call(suggestions(""))?).len(), 40);
    assert_eq!(app.call(suggestions("只出现在正文"))?, json!([]));
    assert_eq!(app.call(suggestions("仅标签字段"))?, json!([]));
    let matches = app.call(suggestions("计划"))?;
    assert_eq!(ids(&matches).len(), 40);
    assert_eq!(matches[0]["id"], "first");
    let renamed = app.call(
        json!({"op":"save","kind":"note","id":"first","rev":first["rev"],
        "data":{"title":"方案"}}),
    )?;
    assert_eq!(ids(&app.call(suggestions("方案"))?), ["first"]);
    app.call(json!({"op":"protect","id":"first","rev":renamed["rev"],"newPassword":uuid::Uuid::new_v4().to_string()}))?;
    assert_eq!(app.call(suggestions("方案"))?, json!([]));
    assert!(
        app.call(json!({"op":"resolveNoteLink","vaultId":vault,"target":"note://first"}))
            .is_err()
    );
    Ok(())
}
