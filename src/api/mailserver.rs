//! The mail server page of the administrator, and the mail DNS check of each domain.
use crate::{auth::Ctx, db::J, error::*, services::{dkim, outbox}, state::S};
use axum::{extract::{Path, State}, Json};
use serde_json::{json, Value};
use std::sync::Mutex;

/// Whether port 25 was reachable, and when that was found out.
static PORT25: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);

async fn port25(fresh: bool) -> bool {
    if let Some((at, v)) = *PORT25.lock().unwrap() {
        if !fresh && at.elapsed().as_secs() < 600 { return v }
    }
    let v = outbox::port25_open().await;
    *PORT25.lock().unwrap() = Some((std::time::Instant::now(), v));
    v
}

pub async fn overview(State(app): State<S>, ctx: Ctx, axum::extract::Query(q): axum::extract::Query<Value>) -> R {
    ctx.admin()?;
    let (host, ip) = (app.db.setting("hostname"), app.db.setting("server_ip"));
    let way = outbox::method(&app);
    let (open, back, points) = tokio::join!(port25(q.s("fresh") == "1"), outbox::reverse(&ip), async { if host.is_empty() { vec![] } else { outbox::addresses(&host).await } });
    let checks = vec![
        json!({"key": "port25", "ok": open, "need": way == "direct"}),
        json!({"key": "hostname", "ok": !host.is_empty() && points.contains(&ip), "value": host, "found": points}),
        json!({"key": "ptr", "ok": !host.is_empty() && back.iter().any(|n| n.eq_ignore_ascii_case(&host)), "value": host, "found": back}),
        json!({"key": "dkim", "ok": app.db.int("SELECT COUNT(*) FROM domains WHERE kind='domain' AND id NOT IN (SELECT domain_id FROM dkim_keys)", [])? == 0}),
    ];
    let day = "datetime('now','-1 day')";
    Ok(Json(json!({
        "way": way, "hostname": host, "ip": ip, "checks": checks, "queue": outbox::list(&app),
        "sent": app.db.int(&format!("SELECT COUNT(*) FROM audit WHERE action='mail.sent' AND at>{day}"), [])?,
        "failed": app.db.int(&format!("SELECT COUNT(*) FROM audit WHERE action='mail.failed' AND at>{day}"), [])?,
        "recent": app.db.rows("SELECT action,detail,at FROM audit WHERE action IN ('mail.sent','mail.failed') ORDER BY id DESC LIMIT 30", [])?,
    })))
}
pub async fn retry(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    outbox::retry(&app, (b.i("id") > 0).then(|| b.i("id")));
    ok()
}
pub async fn drop_message(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.admin()?;
    outbox::drop_message(&app, id).map_err(|e| bad(format!("{e:#}")))?;
    ctx.log(&app, "mail.dropped", id.to_string());
    ok()
}

/// What the internet sees of a domain's mail records, next to what they should be.
pub async fn domain_check(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    if d["kind"] == "subdomain" { return Err(bad("Subdomains use the mail records of their main domain")) }
    let name = d.s("name");
    let id = d.i("id");
    {
        let a = app.clone();
        tokio::task::spawn_blocking(move || dkim::ensure(&a, id)).await.ok();
    }
    let ip = app.db.setting("server_ip");
    let key = app.db.row("SELECT public FROM dkim_keys WHERE domain_id=?", [id])?.map(|r| dkim::record(&r.s("public"))).unwrap_or_default();
    let mx_name = format!("mail.{name}");
    let sel = format!("{}._domainkey.{name}", dkim::SELECTOR);
    let dmarc = format!("_dmarc.{name}");
    let (mx, a, txt, dk, dm) = tokio::join!(outbox::exchangers(&name), outbox::addresses(&mx_name), outbox::texts(&name), outbox::texts(&sel), outbox::texts(&dmarc));
    let mx = mx.unwrap_or_default();
    let spf: Vec<String> = txt.into_iter().filter(|t| t.to_lowercase().starts_with("v=spf1")).collect();
    let flat = |s: &str| s.replace([' ', '"'], "");
    let items = vec![
        json!({"key": "mx", "name": name, "type": "MX", "want": format!("10 {mx_name}"), "found": mx, "ok": mx.iter().any(|m| m.eq_ignore_ascii_case(&mx_name)) || mx.iter().any(|m| m.eq_ignore_ascii_case(&name))}),
        json!({"key": "a", "name": mx_name, "type": "A", "want": ip, "found": a, "ok": a.contains(&ip)}),
        json!({"key": "spf", "name": name, "type": "TXT", "want": format!("v=spf1 mx ip4:{ip} ~all"), "found": spf, "ok": spf.len() == 1 && (spf[0].contains(&ip) || spf[0].contains(" mx") || spf[0].contains(" a"))}),
        json!({"key": "dkim", "name": sel, "type": "TXT", "want": key, "found": dk, "ok": !key.is_empty() && dk.iter().any(|t| flat(t) == flat(&key))}),
        json!({"key": "dmarc", "name": dmarc, "type": "TXT", "want": "v=DMARC1; p=none; adkim=r; aspf=r", "found": dm, "ok": dm.iter().any(|t| t.starts_with("v=DMARC1"))}),
    ];
    let here = app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=?", [id])? > 0;
    Ok(Json(json!({"domain": name, "items": items, "zone_here": here, "way": outbox::method(&app)})))
}
