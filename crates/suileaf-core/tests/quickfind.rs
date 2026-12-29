//! Indexed fixtures are generated in a temporary encrypted vault. Do not emit note data.
use anyhow::{Context, Result, ensure};
use serde_json::json;
use suileaf_core::Service;

#[test]
fn quickfind_ranks_titles_and_returns_only_safe_projections() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut service = Service::new(root.path().join("vault"));
    let vault = service.call(json!({"op":"openLocal"}))?["vaultId"].clone();
    let query = |term: &str, scope: &str| json!({"op":"quickFind","vaultId":vault,"query":term,"scope":scope});
    let plan = service.call(json!({"op":"save","kind":"note","data":{"title":"旅行","body":"隐藏在其他段落的内容","icon":"🌲","tags":["路线"],"favorite":true}}))?;
    let prefix = service.call(json!({"op":"save","kind":"note","data":{"title":"旅行日记","date":"2026-06-14","path":"日记"}}))?;
    let long_body = format!(
        "{}\n去旅行，当天回家。\n{}",
        "旧事".repeat(140),
        "后记".repeat(130)
    );
    let body = service
        .call(json!({"op":"save","kind":"note","data":{"title":"最近","body":long_body}}))?;
    let hits = service.call(query("旅行", "all"))?;
    ensure!(hits.as_array().context("result shape")?.len() == 3);
    ensure!(
        hits[0]["id"] == plan["id"] && hits[1]["id"] == prefix["id"] && hits[2]["id"] == body["id"]
    );
    ensure!(hits[0]["body"].is_null() && hits[0]["tags"].is_null() && hits[0]["icon"] == "🌲");
    let clip = hits[2]["snippet"].as_str().context("missing snippet")?;
    ensure!(clip.contains("旅行") && !clip.contains('\n') && clip.chars().count() <= 94);
    ensure!(
        service
            .call(query("旅行", "notes"))?
            .as_array()
            .context("notes")?
            .len()
            == 2
    );
    ensure!(service.call(query("日记", "journal"))?[0]["id"] == prefix["id"]);
    ensure!(service.call(query("2026-06", "all"))?[0]["id"] == prefix["id"]);
    ensure!(service.call(query("#路线", "favorite"))?[0]["id"] == plan["id"]);
    service.call(json!({"op":"protect","id":plan["id"],"rev":plan["rev"],"newPassword":uuid::Uuid::new_v4().to_string()}))?;
    service.call(json!({"op":"delete","id":body["id"],"rev":body["rev"]}))?;
    for term in ["", "旅行"] {
        let hits = service.call(query(term, "all"))?;
        ensure!(
            hits.as_array().context("result shape")?.len() == 1 && hits[0]["id"] == prefix["id"]
        );
    }
    ensure!(service.call(query("", "no-such-scope")).is_err());
    ensure!(service.call(query(&"旅".repeat(342), "all")).is_err());
    let mut other = query("", "all");
    other["vaultId"] = json!("other");
    ensure!(service.call(other).is_err());
    service.call(json!({"op":"lock"}))?;
    ensure!(service.call(query("", "all")).is_err());
    Ok(())
}

#[test]
fn quickfind_caps_recents_without_hiding_older_matches() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut service = Service::new(root.path().join("vault"));
    let vault = service.call(json!({"op":"openLocal"}))?["vaultId"].clone();
    let total = 82;
    for i in 0..total {
        service.call(json!({"op":"save","kind":"note","data":{"title":format!("记录 {i}"),"body":"İİİ 小树 ABC"}}))?;
    }
    for (term, count) in [("", 80), ("abc", total)] {
        let hits = service.call(json!({"op":"quickFind","vaultId":vault,"query":term}))?;
        ensure!(hits.as_array().context("result shape")?.len() == count);
        if count == total {
            ensure!(
                hits[0]["snippet"]
                    .as_str()
                    .is_some_and(|s| s.contains("ABC"))
            );
        }
    }
    Ok(())
}
