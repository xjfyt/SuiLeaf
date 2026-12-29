//! Exercise the same untrusted JSON requests used by all document trees.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use suileaf_core::Service;
use uuid::Uuid;

fn with_vault(run: impl FnOnce(&mut Service) -> Result<()>) -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Service::new(root.path().join("test"));
    app.call(json!({"op":"create","password":Uuid::new_v4().to_string()}))?;
    run(&mut app)
}

fn records(value: &Value) -> Result<&[Value]> {
    Ok(value.as_array().context("expected record list")?.as_slice())
}

fn by_id<'a>(items: &'a Value, id: &Value) -> Result<&'a Value> {
    records(items)?
        .iter()
        .find(|n| n["id"] == *id)
        .context("missing document")
}

fn root_note(app: &mut Service) -> Result<Value> {
    app.call(json!({
        "op":"save","kind":"note","data":{"title":"散步","path":"随笔","icon":"🌲"}
    }))
}

fn child_request(parent: &Value) -> Value {
    json!({
        "op":"save","kind":"note","parentRev":parent["rev"],
        "data":{"parentId":parent["id"],"title":"山道","body":"林间小路","icon":"🥾"}
    })
}

fn revise(app: &mut Service, current: &Value, data: Value) -> Result<Value> {
    app.call(json!({
        "op":"save","kind":"note","id":current["id"],"rev":current["rev"],"data":data
    }))
}

#[test]
fn document_identity_survives_rename_and_older_editors() -> Result<()> {
    with_vault(|app| {
        let root = root_note(app)?;
        let child = app.call(child_request(&root))?;
        ensure!(child["path"] == "随笔" && child["parentId"] == root["id"]);
        let mut draft = child_request(&child);
        draft["data"]["title"] = json!("野花");
        draft["data"]["icon"] = json!("👩‍🌾");
        draft["data"]["date"] = json!("2032-02-29");
        let leaf = app.call(draft)?;
        let renamed = revise(
            app,
            &root,
            json!({"title":"春游","path":"随笔","icon":"🌸"}),
        )?;
        ensure!(renamed["id"] == root["id"] && renamed["rev"] != root["rev"]);
        let edited = revise(
            app,
            &child,
            json!({"path":"随笔","title":"花径","body":"保存旧草稿"}),
        )?;
        ensure!(edited["parentId"] == root["id"]);

        let tree = app.call(json!({"op":"sidebar"}))?;
        ensure!(by_id(&tree["notes"], &root["id"])?["icon"] == "🌸");
        ensure!(by_id(&tree["notes"], &child["id"])?["parentId"] == root["id"]);
        ensure!(by_id(&tree["notes"], &leaf["id"])?.get("body").is_none());
        let hits = app.call(json!({"op":"search","query":"野花","path":"随笔"}))?;
        let day = app.call(json!({"op":"today","date":"2032-02-29"}))?;
        for items in [&tree["notes"], &hits, &day["entries"]] {
            let note = by_id(items, &leaf["id"])?;
            ensure!(note["parentId"] == child["id"] && note["icon"] == "👩‍🌾");
        }
        let detached = revise(
            app,
            &edited,
            json!({"path":"随笔","title":"花径","parentId":null}),
        )?;
        ensure!(detached["parentId"].as_str().unwrap_or_default().is_empty());
        ensure!(app.call(json!({"op":"get","id":leaf["id"]}))?["parentId"] == child["id"]);
        Ok(())
    })
}

#[test]
fn changing_parent_checks_revision_scope_and_the_whole_ancestor_chain() -> Result<()> {
    with_vault(|app| {
        let first = root_note(app)?;
        let root = revise(app, &first, json!({"title":"春游","path":"随笔"}))?;
        let child = app.call(child_request(&root))?;
        let leaf = app.call(child_request(&child))?;
        let book = app.call(json!({"op":"createNotebook","path":"其他"}))?;
        let mut other_path = child_request(&root);
        other_path["data"]["path"] = json!("其他");
        let mut cycle = child_request(&leaf);
        cycle["id"] = root["id"].clone();
        cycle["rev"] = root["rev"].clone();
        let mut self_link = child_request(&child);
        self_link["id"] = child["id"].clone();
        self_link["rev"] = child["rev"].clone();
        let before = app.call(json!({"op":"status"}))?["pending"].clone();
        for request in [
            child_request(&first),
            child_request(&book),
            child_request(&json!({"id":"missing","rev":root["rev"]})),
            json!({"op":"save","kind":"note","data":{"parentId":root["id"],"path":"随笔"}}),
            other_path,
            cycle,
            self_link,
        ] {
            ensure!(app.call(request).is_err(), "invalid parent accepted");
        }
        ensure!(app.call(json!({"op":"status"}))?["pending"] == before);
        ensure!(app.call(json!({"op":"get","id":root["id"]}))?["rev"] == root["rev"]);
        let mut valid = child_request(&root);
        valid["id"] = leaf["id"].clone();
        valid["rev"] = leaf["rev"].clone();
        let moved = app.call(valid)?;
        ensure!(moved["parentId"] == root["id"] && moved["id"] == leaf["id"]);
        Ok(())
    })
}

#[test]
fn hiding_a_parent_does_not_hide_or_freeze_its_independent_children() -> Result<()> {
    with_vault(|app| {
        let root = root_note(app)?;
        let child = app.call(child_request(&root))?;
        let key = Uuid::new_v4().to_string();
        let locked = app.call(json!({
            "op":"protect","id":root["id"],"rev":root["rev"],"newPassword":key
        }))?;
        ensure!(app.call(child_request(&locked)).is_err());
        let tree = app.call(json!({"op":"sidebar"}))?;
        let hidden = by_id(&tree["notes"], &root["id"])?;
        ensure!(
            hidden["locked"] == true
                && hidden.get("icon").is_none()
                && hidden.get("title").is_none()
        );
        ensure!(by_id(&tree["notes"], &child["id"])?["title"] == "山道");
        let edited = revise(
            app,
            &child,
            json!({
                "title":"山脚","path":"随笔","parentId":root["id"]
            }),
        )?;
        let open = app.call(json!({
            "op":"protect","id":root["id"],"rev":locked["rev"],"oldPassword":key
        }))?;
        app.call(json!({"op":"delete","id":root["id"],"rev":open["rev"]}))?;
        let tombstone = app.call(json!({"op":"metadata","id":root["id"]}))?;
        ensure!(tombstone["deleted"] == true && tombstone["locked"] == false);
        ensure!(app.call(child_request(&tombstone)).is_err());
        let saved = revise(app, &edited, json!({"path":"随笔","title":"山顶"}))?;
        ensure!(saved["parentId"] == root["id"]);
        let tree = app.call(json!({"op":"sidebar"}))?;
        ensure!(by_id(&tree["notes"], &child["id"])?["title"] == "山顶");
        Ok(())
    })
}

fn diary(date: &str) -> Value {
    json!({
        "op":"save","kind":"note","diaryTree":true,
        "data":{"date":date,"title":date,"body":"观鸟"}
    })
}

#[test]
fn diary_groups_are_real_documents_and_reused_across_dates() -> Result<()> {
    with_vault(|app| {
        app.call(json!({"op":"today","date":"2032-12-30"}))?;
        let empty = app.call(json!({"op":"sidebar"}))?;
        ensure!(records(&empty["notes"])?.is_empty() && records(&empty["notebooks"])?.is_empty());
        let morning = app.call(diary("2032-12-30"))?;
        let night = app.call(diary("2032-12-30"))?;
        let tomorrow = app.call(diary("2032-12-31"))?;
        let earlier = app.call(diary("2032-11-30"))?;
        let next_year = app.call(diary("2033-12-30"))?;
        ensure!(morning["id"] != night["id"]);
        ensure!(
            morning["parentId"] == night["parentId"] && morning["parentId"] == tomorrow["parentId"]
        );
        ensure!(
            earlier["parentId"] != morning["parentId"]
                && next_year["parentId"] != morning["parentId"]
        );
        let tree = app.call(json!({"op":"sidebar"}))?;
        let notes = &tree["notes"];
        ensure!(records(&tree["notebooks"])?.len() == 1 && tree["notebooks"][0]["path"] == "日记");
        // Five entries, three months, two years. Dates belong only to the entries.
        ensure!(records(notes)?.len() == 10);
        ensure!(
            records(notes)?
                .iter()
                .all(|n| n["path"] == "日记" && n["kind"] == "note")
        );
        let month = by_id(notes, &morning["parentId"])?;
        let year = by_id(notes, &month["parentId"])?;
        ensure!(month["title"] == "12月" && year["title"] == "2032年");
        ensure!(by_id(notes, &earlier["parentId"])?["parentId"] == year["id"]);
        ensure!(by_id(notes, &next_year["parentId"])?["parentId"] != year["id"]);
        let calendar = app.call(json!({"op":"today","date":"2033-12-30"}))?;
        ensure!(records(&calendar["entries"])?.len() == 1);
        ensure!(records(&calendar["anniversaries"])?.len() == 2);
        Ok(())
    })
}

#[test]
fn failed_diary_save_leaves_no_partial_groups_or_pending_changes() -> Result<()> {
    with_vault(|app| {
        let note = root_note(app)?;
        let tree = app.call(json!({"op":"sidebar"}))?;
        let pending = app.call(json!({"op":"status"}))?["pending"].clone();
        // The last write must reject an attachment that points at a note.
        let mut invalid_link = diary("2032-01-01");
        invalid_link["data"]["body"] = json!(format!(
            "asset://{}",
            note["id"].as_str().context("missing id")?
        ));
        for request in [diary("2031-02-29"), invalid_link] {
            ensure!(app.call(request).is_err());
            ensure!(app.call(json!({"op":"sidebar"}))? == tree);
            ensure!(app.call(json!({"op":"status"}))?["pending"] == pending);
        }
        Ok(())
    })
}

#[test]
fn legacy_paths_are_only_projected_and_parent_titles_are_not_copied_to_new_children() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let dir = root.path().join("library");
    let password = Uuid::new_v4().to_string();
    {
        let (mut vault, _) = suileaf_store::Vault::create(&dir, &password)?;
        let records = [
            json!({"id":"year","kind":"note","data":{"title":"上级原名","path":"园艺","siyuanId":"a","notebook":{"name":"园艺"}}}),
            json!({"id":"month","kind":"note","data":{"title":"花卉","path":"园艺/上级原名","icon":"1f331","siyuanId":"b","parentId":"year","notebook":{"name":"园艺"}}}),
            json!({"id":"entry","kind":"note","data":{"title":"菊花","path":"园艺/上级原名/花卉","siyuanId":"c","parentId":"month","notebook":{"name":"园艺"}}}),
        ];
        vault.import_new(records.into_iter().map(Ok))?;
    }
    let mut app = Service::new(dir);
    app.call(json!({"op":"unlock","password":password}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    let month = by_id(&tree["notes"], &json!("month"))?;
    ensure!(month["icon"] == "🌱" && month["path"] == "园艺");
    ensure!(month["storedPath"] == "园艺/上级原名" && month["parentId"] == "year");
    let child = app.call(child_request(month))?;
    ensure!(child["path"] == "园艺" && child["parentId"] == "month");
    let mut projected = child_request(month);
    projected["data"]["path"] = json!("园艺");
    app.call(projected)?;
    let chain = app.call(json!({"op":"ancestors","id":"month","path":"园艺/上级原名/花卉"}))?;
    ensure!(chain[0]["id"] == "year" && chain[1]["id"] == "month");
    let wrong = app.call(json!({"op":"ancestors","id":"month","path":"其他"}))?;
    ensure!(records(&wrong)?.is_empty());
    let overview = app.call(json!({"op":"overview"}))?;
    ensure!(by_id(&overview, &child["id"])?["parentId"] == "month");
    let real = app.call(json!({"op":"get","id":"month"}))?;
    ensure!(
        real["path"] == "园艺/上级原名"
            && real["icon"] == "1f331"
            && real.get("storedPath").is_none()
    );
    let year = by_id(&tree["notes"], &json!("year"))?;
    app.call(json!({"op":"protect","id":"year","rev":year["rev"],"newPassword":password}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    ensure!(!tree.to_string().contains("上级原名"));
    ensure!(by_id(&tree["notes"], &json!("month"))?["parentId"].is_null());
    ensure!(by_id(&tree["notes"], &json!("entry"))?["parentId"] == "month");
    ensure!(by_id(&tree["notes"], &child["id"])?["parentId"] == "month");
    Ok(())
}

#[test]
fn diary_flag_cannot_move_an_existing_record_or_override_a_user_chosen_path() -> Result<()> {
    with_vault(|app| {
        let parent = root_note(app)?;
        let mut change = diary("2028-01-10");
        change["id"] = parent["id"].clone();
        change["rev"] = parent["rev"].clone();
        let mut routed = diary("2028-01-10");
        routed["data"]["path"] = json!("别处");
        let mut child = child_request(&parent);
        child["diaryTree"] = json!(true);
        child["data"]["date"] = json!("2028-01-10");
        let pending = app.call(json!({"op":"status"}))?["pending"].clone();
        for invalid in [change, routed, child] {
            ensure!(app.call(invalid).is_err());
        }
        ensure!(app.call(json!({"op":"status"}))?["pending"] == pending);
        let mut private = diary("2028-01-10");
        private["password"] = json!(Uuid::new_v4().to_string());
        let result = app.call(private)?;
        let tree = app.call(json!({"op":"sidebar"}))?;
        let hidden = by_id(&tree["notes"], &result["id"])?;
        ensure!(hidden["locked"] == true && hidden.get("parentId").is_none());
        ensure!(by_id(&tree["notes"], &result["parentId"])?["title"] == "1月");
        Ok(())
    })
}

#[test]
fn both_navigation_snapshots_agree_without_persisting_tree_order() -> Result<()> {
    with_vault(|app| {
        let late = app.call(diary("2032-10-14"))?;
        let early = app.call(diary("2032-02-09"))?;
        let first = app.call(diary("2032-02-01"))?;
        let sidebar = app.call(json!({"op":"sidebar"}))?;
        let notes = &sidebar["notes"];
        let overview = app.call(json!({"op":"overview"}))?;
        let rank = |v: &Value| v["treeOrder"].as_u64().context("missing rank");
        for n in records(notes)? {
            ensure!(rank(n)? == rank(by_id(&overview, &n["id"])?)?);
        }
        ensure!(rank(by_id(notes, &early["parentId"])?)? < rank(by_id(notes, &late["parentId"])?)?);
        ensure!(rank(by_id(notes, &first["id"])?)? < rank(by_id(notes, &early["id"])?)?);
        let stored = app.call(json!({"op":"get","id":first["id"]}))?;
        ensure!(stored == first);
        let mut change = stored.clone();
        change["treeOrder"] = json!(999);
        let saved = revise(app, &first, change)?;
        ensure!(saved.get("treeOrder").is_none());
        Ok(())
    })
}
