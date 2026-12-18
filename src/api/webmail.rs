//! Opening Roundcube for a mailbox from the panel.
use crate::{auth::Ctx, error::*, services::{self, roundcube}, state::S};
use axum::{extract::{Path, State}, Json};
use serde_json::json;

pub async fn open(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let m = ctx.own_via_domain(&app, "mailboxes", id)?;
    if ctx.session.is_empty() { return Err(forbidden("Webmail opens from a browser session only")) }
    if !roundcube::installed(&app) { return Err(bad("Roundcube is not installed. An administrator can install it under Software.")) }
    if !services::running(&app, "webmail") { return Err(bad("Webmail is stopped. An administrator can start it under Services.")) }
    Ok(Json(json!({"port": app.cfg.webmail_port, "tls": app.cfg.panel_tls, "path": roundcube::link(&app, &ctx, &m)})))
}
