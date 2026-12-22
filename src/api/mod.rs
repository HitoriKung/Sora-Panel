mod accounts;
mod admin;
mod ai;
mod mcp;
mod moves;
mod announcements;
mod apps;
mod brand;
mod dashboard;
mod cloud;
mod commands;
mod databases;
mod door;
mod helpers;
mod deploys;
mod domains;
mod files;
mod hosting;
mod mailboxes;
mod mailserver;
mod webmail;
mod scans;
mod search;
mod safety;
pub use safety::{ask, from_here, of as safety_of, rested};
mod session;
mod setup;
mod site;
mod update;
mod tickets;
mod notes;

pub use admin::{monitor, upkeep};
pub use databases::make as make_database;
pub use domains::tail;
pub use setup::code_file;

use crate::state::S;
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Router,
};

pub fn router(app: S) -> Router {
    let api = Router::new()
        .route("/setup", get(setup::status).post(setup::run))
        .route("/setup/jobs", get(setup::jobs))
        .route("/brand", get(brand::public))
        .route("/brand/logo/{id}", get(brand::logo))
        .route("/branding", get(brand::get).put(brand::save))
        .route("/branding/look", put(brand::look))
        .route("/branding/logo", post(brand::set_logo).delete(brand::delete_logo))
        .route("/branding/ssl", post(brand::ssl))
        .route("/search", get(search::find))
        .route("/tickets", get(tickets::list).post(tickets::create))
        .route("/tickets/{id}", get(tickets::get).put(tickets::update).delete(tickets::remove))
        .route("/tickets/{id}/replies", post(tickets::reply))
        .route("/cloud", get(cloud::status).put(cloud::save).delete(cloud::disconnect))
        .route("/cloud/connect", post(cloud::connect))
        .route("/cloud/key", post(cloud::key))
        .route("/cloud/scan", post(cloud::scan))
        .route("/cloud/backups", get(cloud::list))
        .route("/cloud/backups/{id}", delete(cloud::remove))
        .route("/cloud/backups/{id}/restore", post(cloud::restore))
        .route("/login", post(session::login))
        .route("/logout", post(session::logout))
        .route("/passkey", post(door::key_ask))
        .route("/passkey/enter", post(door::key_enter))
        .route("/forgot", post(door::forgot))
        .route("/forgot/look", post(door::reset_look))
        .route("/forgot/reset", post(door::reset))
        .route("/forgot/code", post(door::reset_code))
        .route("/invite/look", post(helpers::look))
        .route("/invite/join", post(helpers::join))
        .route("/invite/accept", post(helpers::accept))
        .route("/helpers", get(helpers::list).post(helpers::invite))
        .route("/helpers/{id}", put(helpers::change).delete(helpers::remove))
        .route("/helpers/{id}/link", post(helpers::renew))
        .route("/help", get(helpers::shared))
        .route("/help/{id}", delete(helpers::leave))
        .route("/help/{id}/open", post(helpers::open))
        .route("/reports", get(session::reports))
        .route("/reports/{month}", get(session::report))
        .route("/reports/{month}/send", post(session::send_report))
        .route("/me/passkeys", get(door::keys).post(door::key_add))
        .route("/me/passkeys/begin", post(door::key_begin))
        .route("/me/passkeys/{id}", put(door::key_rename).delete(door::key_remove))
        .route("/me", get(session::me).put(session::profile))
        .route("/me/prefs", put(session::prefs))
        .route("/notes", get(notes::list).delete(notes::clear))
        .route("/notes/read", post(notes::read))
        .route("/notes/send", post(notes::send))
        .route("/notes/push", get(notes::push_key).post(notes::push_on).delete(notes::push_off))
        .route("/notes/push/test", post(notes::push_test))
        .route("/notes/{id}", delete(notes::remove))
        .route("/me/password", post(session::password))
        .route("/me/safety", get(safety::get).put(safety::put))
        .route("/me/sure", post(safety::confirm))
        .route("/me/codes", post(safety::make_codes))
        .route("/me/activity", get(safety::activity))
        .route("/me/totp", post(session::totp))
        .route("/me/sessions", get(session::sessions).delete(session::end_sessions))
        .route("/me/tokens", get(session::tokens).post(session::create_token))
        .route("/me/tokens/{id}", delete(session::delete_token))
        .route("/login-as/{id}", post(session::login_as))
        .route("/login-back", post(session::login_back))
        .route("/users", get(accounts::list).post(accounts::create))
        .route("/users/{id}", get(accounts::get).put(accounts::update).delete(accounts::remove))
        .route("/plans", get(accounts::plans).post(accounts::create_plan))
        .route("/plans/room", get(accounts::plan_room))
        .route("/plans/{id}", put(accounts::update_plan).delete(accounts::delete_plan))
        .route("/domains", get(domains::list).post(domains::create))
        .route("/domains/{id}", get(domains::get).put(domains::update).delete(domains::remove))
        .route("/domains/{id}/redirects", post(domains::add_redirect))
        .route("/redirects/{id}", delete(domains::delete_redirect))
        .route("/domains/{id}/protected", post(domains::add_protected))
        .route("/protected/{id}", delete(domains::delete_protected))
        .route("/domains/{id}/ssl", post(domains::ssl))
        .route("/domains/{id}/maintenance", put(domains::maintenance))
        .route("/domains/{id}/php", get(site::php_get).put(site::php_save))
        .route("/php-extensions", post(site::php_install))
        .route("/php-policy", put(site::php_policy))
        .route("/domains/{id}/pages", get(site::pages_get).put(site::pages_save))
        .route("/domains/{id}/pages/preview", post(site::pages_preview))
        .route("/domains/{id}/hotlink", put(site::hotlink_save))
        .route("/domains/{id}/laravel", get(site::laravel_get).post(site::laravel_act))
        .route("/domains/{id}/check", get(domains::check))
        .route("/domains/{id}/repair", post(domains::repair))
        .route("/domains/{id}/logs", get(domains::logs))
        .route("/domains/{id}/stats", get(domains::stats))
        .route("/domains/{id}/dns", get(domains::dns).post(domains::add_dns))
        .route("/domains/{id}/dns/reset", post(domains::reset_dns))
        .route("/dns/{id}", put(domains::update_dns).delete(domains::delete_dns))
        .route("/domains/{id}/wordpress", post(domains::wordpress))
        .route("/commands", get(commands::get).post(commands::start).delete(commands::stop))
        .route("/files", get(files::list))
        .route("/files/read", get(files::read))
        .route("/files/search", get(files::search))
        .route("/files/trash", get(files::trash))
        .route("/files/download", get(files::download))
        .route("/files/upload", post(files::upload).layer(DefaultBodyLimit::disable()))
        .route("/files/{op}", post(files::action))
        .route("/databases", get(databases::list).post(databases::create))
        .route("/databases/{id}", delete(databases::remove))
        .route("/databases/{id}/users", post(databases::add_user))
        .route("/databases/{id}/query", post(databases::query))
        .route("/databases/{id}/schema", get(databases::schema))
        .route("/databases/{id}/slow", get(databases::slow).delete(databases::clear_slow))
        .route("/databases/{id}/index", post(databases::add_index))
        .route("/databases/{id}/phpmyadmin", post(databases::phpmyadmin))
        .route("/databases/{id}/export", get(databases::export))
        .route("/databases/{id}/import", post(databases::import).layer(DefaultBodyLimit::disable()))
        .route("/db-users/{id}", put(databases::user_password).delete(databases::remove_user))
        .route("/mailboxes", get(mailboxes::list).post(mailboxes::create))
        .route("/mailboxes/{id}", put(mailboxes::update).delete(mailboxes::remove))
        .route("/mailboxes/{id}/messages", get(mailboxes::messages).post(mailboxes::send).layer(DefaultBodyLimit::max(32 << 20)))
        .route("/mailboxes/{id}/read", post(mailboxes::read_all))
        .route("/mailboxes/{id}/webmail", post(webmail::open))
        .route("/domains/{id}/mail-check", get(mailserver::domain_check))
        .route("/mail-server", get(mailserver::overview))
        .route("/mail-server/retry", post(mailserver::retry))
        .route("/mail-server/queue/{id}", delete(mailserver::drop_message))
        .route("/me/logins", get(session::logins))
        .route("/me/sessions/{id}", delete(session::end_session))
        .route("/messages/{id}", get(mailboxes::message).put(mailboxes::move_message).delete(mailboxes::delete_message))
        .route("/messages/{id}/attachment/{n}", get(mailboxes::attachment))
        .route("/aliases", post(mailboxes::create_alias))
        .route("/aliases/{id}", delete(mailboxes::remove_alias))
        .route("/ftp", get(hosting::ftp).post(hosting::create_ftp))
        .route("/ftp/{id}", put(hosting::update_ftp).delete(hosting::delete_ftp))
        .route("/cron", get(hosting::cron).post(hosting::create_cron))
        .route("/cron/times", get(hosting::cron_times))
        .route("/cron/{id}", put(hosting::update_cron).delete(hosting::delete_cron))
        .route("/cron/{id}/run", post(hosting::run_cron))
        .route("/apps", get(apps::list).post(apps::create))
        .route("/apps/{id}", put(apps::update).delete(apps::remove))
        .route("/apps/{id}/log", get(apps::log))
        .route("/apps/{id}/console", get(apps::console))
        .route("/apps/{id}/input", post(apps::input))
        .route("/apps/{id}/usage", get(apps::usage))
        .route("/apps/{id}/install", post(apps::install))
        .route("/apps/{id}/domain", post(apps::connect))
        .route("/apps/{id}/domain/{domain}", delete(apps::disconnect))
        .route("/apps/{id}/bot", get(apps::bot).put(apps::set_bot))
        .route("/runtimes", get(apps::runtimes))
        .route("/apps/{id}/{action}", post(apps::action))
        .route("/backups", get(hosting::backups).post(hosting::create_backup))
        .route("/backups/schedule", get(hosting::schedules).put(hosting::set_schedule))
        .route("/backups/import", post(hosting::import_backup).layer(DefaultBodyLimit::disable()))
        .route("/backups/{id}", delete(hosting::delete_backup))
        .route("/backups/{id}/inside", get(hosting::inside_backup))
        .route("/backups/{id}/place", post(hosting::place_backup))
        .route("/moves", get(moves::list).post(moves::upload).layer(DefaultBodyLimit::disable()))
        .route("/moves/file", post(moves::from_file))
        .route("/moves/{id}", get(moves::get).post(moves::run).delete(moves::remove))
        .route("/ai", get(ai::list).post(ai::create_key).put(ai::settings))
        .route("/ai/ask", post(ai::ask))
        .route("/ai/answer", post(ai::answer))
        .route("/ai/{id}", put(ai::change).delete(ai::remove))
        .route("/backups/{id}/content", get(hosting::backup_content))
        .route("/backups/{id}/download", get(hosting::download_backup))
        .route("/backups/{id}/restore", post(hosting::restore_backup))
        .route("/deploys", get(deploys::get).put(deploys::save))
        .route("/deploys/{id}", delete(deploys::remove))
        .route("/deploys/{id}/run", post(deploys::run))
        .route("/deploys/{id}/secret", post(deploys::renew_secret))
        .route("/hooks/github/{id}", post(deploys::hook).layer(DefaultBodyLimit::max(8 << 20)))
        .route("/scans", get(scans::list).post(scans::start).put(scans::settings))
        .route("/update", get(update::get).put(update::settings))
        .route("/update/check", post(update::check))
        .route("/update/install", post(update::install))
        .route("/update/upload", post(update::upload).layer(DefaultBodyLimit::max(300 << 20)))
        .route("/update/rollback", post(update::rollback))
        .route("/incidents", get(scans::incidents))
        .route("/domains/{id}/shield", put(scans::shield_save))
        .route("/scans/{id}/preview", get(scans::preview))
        .route("/scans/quarantine", post(scans::quarantine_all))
        .route("/scans/{id}/{action}", post(scans::action))
        .route("/quarantine/{id}/{action}", post(scans::held))
        .route("/announcements", get(announcements::list).post(announcements::create))
        .route("/announcements/now", get(announcements::now))
        .route("/announcements/{id}", put(announcements::update).delete(announcements::remove))
        .route("/announcements/{id}/seen", post(announcements::seen))
        .route("/system/usage", get(dashboard::ranking))
        .route("/dashboard", get(dashboard::show))
        .route("/system/load", get(dashboard::load))
        .route("/system", get(admin::system))
        .route("/services/{name}/{action}", post(admin::service))
        .route("/components", get(admin::components).post(admin::install))
        .route("/components/{name}", delete(admin::uninstall))
        .route("/settings", get(admin::settings).put(admin::save_settings))
        .route("/settings/test-mysql", post(admin::test_mysql))
        .route("/audit", get(admin::audit))
        .route("/ip-rules", get(admin::ip_rules).post(admin::add_ip_rule))
        .route("/guard", get(admin::guard).put(admin::set_guard))
        .route("/guard/unblock", post(admin::unblock))
        .route("/ip-rules/{id}", delete(admin::delete_ip_rule))
        .fallback(|| async { crate::error::not_found("No such API endpoint") });
    Router::new()
        .nest("/api/v1", api.clone())
        .nest("/api", api)
        .route("/mcp", post(mcp::serve).layer(DefaultBodyLimit::max(4 << 20)))
        .route("/.well-known/oauth-protected-resource", get(ai::resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(ai::resource))
        .route("/.well-known/oauth-authorization-server", get(ai::server))
        .route("/oauth/register", post(ai::register).layer(DefaultBodyLimit::max(32 << 10)))
        .route("/oauth/authorize", get(ai::authorize))
        .route("/oauth/token", post(ai::token).layer(DefaultBodyLimit::max(32 << 10)))
        .route("/", get(index))
        .route("/{file}", get(|Path(f): Path<String>| async move { asset(&f) }))
        .layer(axum::middleware::from_fn_with_state(app.clone(), headers))
        .with_state(app)
}

async fn headers(State(app): State<S>, https: Option<axum::Extension<crate::auth::Https>>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let mut r = next.run(req.map(crate::services::patient::body)).await;
    let h = r.headers_mut();
    for (k, v) in [
        ("content-security-policy", "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "same-origin"),
        ("permissions-policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
        ("cross-origin-opener-policy", "same-origin-allow-popups"),
        ("cross-origin-resource-policy", "same-origin"),
        ("x-robots-tag", "noindex, nofollow"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    // Only when every page of the panel has HTTPS: browsers apply it to all ports of this name.
    if https.is_some() && app.cfg.panel_tls { h.insert("strict-transport-security", HeaderValue::from_static("max-age=15552000")); }
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    r
}

/// The page itself. Its title carries the brand of the address before any script has run.
async fn index(State(app): State<S>, h: axum::http::HeaderMap) -> Response {
    use crate::{db::J, services::{brand, notify::esc, web}};
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(web::host_only).unwrap_or_default();
    let b = brand::of_host(&app, &host);
    let (mut parts, body) = asset("index.html").into_parts();
    let Ok(raw) = axum::body::to_bytes(body, 1 << 20).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let mut page = String::from_utf8_lossy(&raw).into_owned();
    if !b.s("name").is_empty() { page = page.replace(brand::NAME, &esc(&b.s("name"))); }
    if !b.s("logo").is_empty() { page = page.replace("href=\"/logo.svg\" type=\"image/svg+xml\"", &format!("href=\"{}\"", esc(&b.s("logo")))); }
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, page.into())
}

/// UI files are compiled into the exe. Debug builds read them from disk instead.
fn asset(name: &str) -> Response {
    macro_rules! files {
        ($($n:literal)*) => { match name { $($n => Some(include_bytes!(concat!("../../ui/", $n)) as &'static [u8]),)* _ => None } };
    }
    let name = if name == "favicon.ico" { "logo.svg" } else { name };
    let Some(body) = files!("index.html" "app.css" "core.js" "pages.js" "site.js" "guides.js" "plans.js" "admin.js" "look.js" "editor.js" "th.js" "install.js" "shell.js" "more.js" "settings.js" "apps.js" "files.js" "code.js" "dash.js" "studio.js" "care.js" "import.js" "protect.js" "instance.js" "bot.js" "tasks.js" "mcp.js" "bell.js" "sw.js" "door.js" "keys.js" "helpers.js" "profile.js" "report.js" "logo.svg"
        "line-seed-400.woff2" "line-seed-700.woff2" "line-seed-800.woff2" "line-seed-license.txt") else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let kind = match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        _ => "text/plain; charset=utf-8",
    };
    let cache = if kind == "font/woff2" { "public, max-age=31536000" } else { "no-store" };
    let head = [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache)];
    #[cfg(debug_assertions)]
    if let Ok(b) = std::fs::read(format!("{}/ui/{}", env!("CARGO_MANIFEST_DIR"), name)) {
        return (head, b).into_response();
    }
    (head, body).into_response()
}

/// Send a file as a download, never rendered inside the panel's origin.
pub async fn send_file(path: &std::path::Path, name: &str) -> Result<Response, crate::error::E> {
    send_open(tokio::fs::File::open(path).await.map_err(|_| crate::error::not_found("File not found"))?, name).await
}
pub async fn send_open(f: tokio::fs::File, name: &str) -> Result<Response, crate::error::E> {
    let len = f.metadata().await?.len();
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f, 64 * 1024));
    attachment(name).header(header::CONTENT_LENGTH, len).body(body).map_err(|e| e.into())
}
pub fn attachment(name: &str) -> axum::http::response::Builder {
    let enc = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
    Response::builder().header(header::CONTENT_TYPE, "application/octet-stream").header(header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{enc}"))
}

/// Receive one multipart file into a temporary file, inside the home of `owner` when it is going
/// to stay there. Returns its original name.
pub async fn receive(app: &S, mut f: axum::extract::multipart::Field<'_>, max: u64, owner: Option<(i64, &std::path::Path)>) -> Result<(std::path::PathBuf, String, u64), crate::error::E> {
    use std::io::Write;
    let name = f.file_name().unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let tmp = format!("up-{}", crate::secret::random(16));
    let (tmp, mut out) = match owner {
        Some((uid, home)) => crate::os::by(uid, || {
            let p = crate::paths::target(home, &format!("tmp/{tmp}"))?;
            std::fs::create_dir_all(p.parent().unwrap_or(home))?;
            let f = std::fs::File::create_new(&p)?;
            Ok::<_, crate::error::E>((p, f))
        })?,
        None => {
            let p = app.cfg.data_dir.join("cache").join(tmp);
            let f = std::fs::File::create_new(&p)?;
            (p, f)
        }
    };
    let mut n = 0u64;
    let r: Result<(), crate::error::E> = async {
        while let Some(c) = f.chunk().await.map_err(|_| crate::error::bad("The upload was interrupted"))? {
            n += c.len() as u64;
            if n > max {
                return Err(crate::error::bad("This upload is larger than the disk space left in the plan"));
            }
            out.write_all(&c)?;
        }
        Ok(())
    }
    .await;
    drop(out);
    if let Err(e) = r {
        let _ = crate::os::by(owner.map(|o| o.0).unwrap_or(0), || std::fs::remove_file(&tmp));
        return Err(e);
    }
    Ok((tmp, name, n))
}
