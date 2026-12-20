//! The monthly report: visitors, disk space, stopped attacks and backups of one account, by email and in
//! the panel. It goes out in the first days of the next month, to everybody with a website who has not
//! turned it off.
use super::notify::{self, esc};
use crate::{db::J, error::*, state::S};
use chrono::{Datelike, NaiveDate, Timelike, Utc};
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// "2026-11" as its first day and the first day after it.
fn span(month: &str) -> Option<(NaiveDate, NaiveDate)> {
    if month.len() != 7 { return None }
    let a = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").ok()?;
    Some((a, a.checked_add_months(chrono::Months::new(1))?))
}
fn before(month: &str) -> String { span(month).and_then(|(a, _)| a.checked_sub_months(chrono::Months::new(1))).map(|d| d.format("%Y-%m").to_string()).unwrap_or_default() }
fn unix(d: NaiveDate) -> i64 { d.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp()).unwrap_or(0) }
/// May this month be asked for? Not the future, and not further back than a year.
pub fn valid(month: &str) -> bool { let today = Utc::now().date_naive(); span(month).is_some_and(|(a, _)| a <= today && (today - a).num_days() < 400) }

/// The numbers of one month.
pub fn make(app: &S, uid: i64, month: &str) -> Result<Value, E> {
    let (from, to) = span(month).ok_or_else(|| bad("Unknown month"))?;
    let (a, z) = (unix(from), unix(to));
    let sum = |m: &str| app.db.row("SELECT COALESCE(SUM(hits),0) AS hits,COALESCE(SUM(bytes),0) AS bytes,COALESCE(SUM(visitors),0) AS visitors FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE d.user_id=? AND t.day LIKE ?||'-%'", params![uid, m]).map(|r| r.unwrap_or_default());
    let sites = app.db.rows("SELECT d.name,COALESCE(SUM(t.hits),0) AS hits,COALESCE(SUM(t.bytes),0) AS bytes,COALESCE(SUM(t.visitors),0) AS visitors FROM domains d LEFT JOIN traffic t ON t.domain_id=d.id AND t.day LIKE ?2||'-%' WHERE d.user_id=?1 AND d.kind<>'alias' GROUP BY d.id ORDER BY visitors DESC,hits DESC,d.name LIMIT 10", params![uid, month])?;
    let days = app.db.rows("SELECT t.day,SUM(t.hits) AS hits,SUM(t.bytes) AS bytes,SUM(t.visitors) AS visitors FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE d.user_id=? AND t.day LIKE ?||'-%' GROUP BY t.day ORDER BY t.day", params![uid, month])?;
    let disk = |order: &str| app.db.int(&format!("SELECT bytes FROM disk_history WHERE user_id=? AND day>=? AND day<? ORDER BY day {order} LIMIT 1"), params![uid, from.to_string(), to.to_string()]).ok();
    let now = Utc::now().timestamp();
    let used = if now < z { app.used(uid) as i64 } else { disk("DESC").unwrap_or(app.used(uid) as i64) };
    let kinds = app.db.rows("SELECT what,SUM(n) AS n FROM incidents WHERE user_id=? AND kind='request' AND done='stopped' AND first>=? AND first<? GROUP BY what ORDER BY n DESC LIMIT 4", params![uid, a, z])?;
    let one = |q: &str| app.db.int(q, params![uid, a, z]);
    let (at, zt) = (from.format("%Y-%m-%d 00:00:00").to_string(), to.format("%Y-%m-%d 00:00:00").to_string());
    let bk = |q: &str| app.db.int(q, params![uid, at, zt]);
    Ok(json!({
        "month": month, "part": now < z, "total": sum(month)?, "before": sum(&before(month))?, "sites": sites, "days": days,
        "websites": app.db.int("SELECT COUNT(*) FROM domains WHERE user_id=? AND kind<>'alias'", [uid])?,
        "disk": {"used": used, "first": disk("ASC"), "limit": app.quota(uid)},
        "attacks": {"n": one("SELECT SUM(n) FROM incidents WHERE user_id=?1 AND kind='request' AND done='stopped' AND first>=?2 AND first<?3")?, "kinds": kinds,
            "files": one("SELECT COUNT(*) FROM incidents WHERE user_id=?1 AND kind='file' AND first>=?2 AND first<?3")?, "from": one("SELECT COUNT(DISTINCT ip) FROM incidents WHERE user_id=?1 AND kind='request' AND done='stopped' AND first>=?2 AND first<?3")?},
        "backups": {"kept": bk("SELECT COUNT(*) FROM backups WHERE user_id=?1 AND status='ready' AND created_at<?3 AND ?2<>''")?, "failed": bk("SELECT COUNT(*) FROM backups WHERE user_id=?1 AND status='failed' AND created_at>=?2 AND created_at<?3")?,
            "last": app.db.row("SELECT MAX(created_at) AS at FROM backups WHERE user_id=? AND status='ready' AND created_at<?", params![uid, zt])?.map(|r| r.s("at")).unwrap_or_default()},
        "unsafe": app.db.rows("SELECT name FROM domains WHERE user_id=? AND kind<>'alias' AND ssl_type='' ORDER BY name LIMIT 5", [uid])?.iter().map(|d| d.s("name")).collect::<Vec<_>>(),
    }))
}
/// The report that was sent, or the numbers as they are now.
pub fn get(app: &S, uid: i64, month: &str) -> Result<Value, E> {
    if let Some(r) = app.db.row("SELECT data FROM reports WHERE user_id=? AND month=?", params![uid, month])?.and_then(|r| serde_json::from_str(&r.s("data")).ok()) { return Ok(r) }
    make(app, uid, month)
}

/// The tests do not wait for the end of a month.
pub fn testing() -> bool { cfg!(debug_assertions) && std::env::var_os("SORA_TEST_REPORTS").is_some() }
/// Every few minutes. In the first five days of a month the reports of the last one go out.
pub fn tick(app: &S) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    let now = Utc::now();
    let early = now.day() <= 5 && (now.day() > 1 || now.hour() >= 1);
    if !super::options::on(&app, "monthly_reports") || !(early || testing()) || BUSY.swap(true, SeqCst) { return }
    let (app, month) = (app.clone(), before(&now.format("%Y-%m").to_string()));
    tokio::spawn(async move {
        let end = span(&month).map(|(_, z)| z.to_string()).unwrap_or_default();
        let list = app.db.rows("SELECT u.id FROM users u WHERE u.status='active' AND u.reports=1 AND u.helper=0 AND u.created_at<?1 AND EXISTS(SELECT 1 FROM domains WHERE user_id=u.id AND created_at<?1) AND NOT EXISTS(SELECT 1 FROM reports WHERE user_id=u.id AND month=?2) ORDER BY u.id", params![end, month]).unwrap_or_default();
        for u in list {
            let uid = u.i("id");
            if !app.account_active(uid) { continue }
            let Ok(r) = make(&app, uid, &month) else { continue };
            // Written down first: a report is rather lost than sent twice.
            if app.db.exec("INSERT INTO reports VALUES(?,?,?,?)", params![uid, month, r.to_string(), Utc::now().timestamp()]).is_err() { continue }
            let (s, _) = words(&r, notify::thai(&app, uid));
            notify::note(&app, uid, "info", &s, "", &format!("report/{month}"));
            mail(&app, uid, &r, None);
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        let _ = app.db.exec("DELETE FROM reports WHERE made<?", [Utc::now().timestamp() - 400 * 86400]);
        BUSY.store(false, SeqCst);
    });
}

// ---- In words ----
fn size(n: i64) -> String {
    let (mut n, mut i) = (n as f64, 0);
    while n >= 1024.0 && i < 4 { n /= 1024.0; i += 1 }
    let u = ["B", "KB", "MB", "GB", "TB"][i];
    if i > 0 && n < 10.0 { format!("{n:.1} {u}") } else { format!("{n:.0} {u}") }
}
fn count(n: i64) -> String {
    let s = n.to_string();
    s.chars().enumerate().flat_map(|(i, c)| (i > 0 && (s.len() - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}
/// "November 2026" or "พฤศจิกายน 2569".
fn month_name(m: &str, th: bool) -> String {
    let Some((d, _)) = span(m) else { return m.into() };
    if th { format!("{} {}", ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"][d.month0() as usize], d.year() + 543) }
    else { d.format("%B %Y").to_string() }
}
fn kind(what: &str, th: bool) -> String {
    if !th { return what.to_string() }
    let w = what.to_lowercase();
    for (k, v) in [("sql", "ฝังคำสั่งฐานข้อมูล (SQL)"), ("script", "ฝังสคริปต์"), ("path", "ไต่เส้นทางไฟล์"), ("wordpress", "โจมตี WordPress"), ("upload", "อัปโหลดไฟล์อันตราย"), ("tool", "เครื่องมือเจาะระบบ"), ("program", "สั่งรันโปรแกรม"), ("code", "ฝังโค้ด"), ("secret", "หาไฟล์ลับ"), ("file", "หาไฟล์ลับ")] { if w.contains(k) { return v.into() } }
    what.to_string()
}
/// "+12%" compared with the month before, when there is something to compare with.
fn change(now: i64, was: i64, th: bool) -> String {
    if was < 20 { return String::new() }
    let p = (now - was) * 100 / was;
    match (p, th) { (0, true) => "เท่ากับเดือนก่อน".into(), (0, _) => "as in the month before".into(), (_, true) => format!("{p:+}% จากเดือนก่อน"), _ => format!("{p:+}% on the month before") }
}
/// Four numbers with a line below each, and the subject.
fn words(r: &Value, th: bool) -> (String, Vec<[String; 3]>) {
    let (t, b, d, a, k) = (&r["total"], &r["before"], &r["disk"], &r["attacks"], &r["backups"]);
    let month = month_name(&r.s("month"), th);
    let pick = |en: &str, t: &str| if th { t.to_string() } else { en.to_string() };
    let people = t.i("visitors") > 0;
    let limit = d["limit"].as_i64();
    let grown = d["first"].as_i64().map(|f| d.i("used") - f).filter(|g| g.abs() > 1 << 20);
    (if th { format!("รายงานเว็บไซต์ประจำเดือน{month}") } else { format!("Your websites in {month}") }, vec![
        [if people { pick("Visitors", "ผู้เข้าชม") } else { pick("Requests", "คำขอ") }, count(if people { t.i("visitors") } else { t.i("hits") }), {
            let c = if people { change(t.i("visitors"), b.i("visitors"), th) } else { change(t.i("hits"), b.i("hits"), th) };
            if c.is_empty() { if th { format!("ส่งข้อมูล {}", size(t.i("bytes"))) } else { format!("{} transferred", size(t.i("bytes"))) } } else { c }
        }],
        [pick("Space used", "พื้นที่ที่ใช้"), size(d.i("used")), match (limit, grown) {
            (_, Some(g)) => { let s = format!("{}{}", if g > 0 { "+" } else { "-" }, size(g.abs())); if th { format!("{s} ในเดือนนี้") } else { format!("{s} this month") } }
            (Some(l), _) if l > 0 => if th { format!("จาก {}", size(l)) } else { format!("of {}", size(l)) },
            _ => pick("no limit", "ไม่จำกัด"),
        }],
        [pick("Attacks stopped", "การโจมตีที่หยุดได้"), count(a.i("n")), if a.i("n") == 0 { pick("a quiet month", "เป็นเดือนที่สงบ") } else if th { format!("จาก {} ที่อยู่", count(a.i("from"))) } else if a.i("from") == 1 { "from 1 address".into() } else { format!("from {} addresses", count(a.i("from"))) }],
        [pick("Backups kept", "ข้อมูลสำรองที่เก็บไว้"), count(k.i("kept")), match (k.s("last").get(..10), k.i("failed")) {
            (_, n) if n > 0 => if th { format!("ไม่สำเร็จ {n} ครั้ง") } else { format!("{n} failed") },
            (Some(d), _) => if th { format!("ล่าสุด {d}") } else { format!("newest {d}") },
            _ => pick("none yet", "ยังไม่มี"),
        }],
    ])
}
/// Send it to the address of the account. `base` is the address of the panel, for the button.
pub fn mail(app: &S, uid: i64, r: &Value, base: Option<String>) {
    let Some(u) = app.db.row("SELECT username,email FROM users WHERE id=?", [uid]).ok().flatten() else { return };
    if u.s("email").is_empty() { return }
    let th = notify::thai(app, uid);
    let (subject, tiles) = words(r, th);
    let pick = |en: &str, t: &str| if th { t.to_string() } else { en.to_string() };
    let name = u.s("username");
    let tile = |t: &[String; 3]| format!("<td width=\"50%\" style=\"padding:6px\"><div style=\"background:#f7f5fc;border-radius:14px;padding:16px 18px\"><div style=\"color:#6d6683;font-size:13px\">{}</div><div style=\"font-size:25px;font-weight:bold;line-height:1.35\">{}</div><div style=\"color:#6d6683;font-size:12px\">{}</div></div></td>", esc(&t[0]), esc(&t[1]), esc(&t[2]));
    let mut body = format!("<p style=\"margin:0 0 14px\">{}</p><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"margin:0 -6px\"><tr>{}{}</tr><tr>{}{}</tr></table>",
        if th { format!("สวัสดี {} นี่คือสรุปของเว็บไซต์ทั้งหมดในบัญชีของคุณ", esc(&name)) } else { format!("Hello {}, here is how the websites of your account did.", esc(&name)) }, tile(&tiles[0]), tile(&tiles[1]), tile(&tiles[2]), tile(&tiles[3]));
    let mut text = format!("{subject}\n\n{}\n", tiles.iter().map(|t| format!("{}: {} ({})", t[0], t[1], t[2])).collect::<Vec<_>>().join("\n"));
    let mut rows = |title: String, list: Vec<(String, String)>| {
        if list.is_empty() { return }
        body += &format!("<h2 style=\"font-size:15px;margin:24px 0 6px\">{}</h2><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">{}</table>", esc(&title), list.iter().map(|(a, b)| format!("<tr><td style=\"padding:8px 0;border-top:1px solid #ece8f6\">{}</td><td align=\"right\" style=\"padding:8px 0;border-top:1px solid #ece8f6;color:#6d6683;white-space:nowrap\">{}</td></tr>", esc(a), esc(b))).collect::<String>());
        text += &format!("\n{title}\n{}\n", list.iter().map(|(a, b)| format!("- {a}: {b}")).collect::<Vec<_>>().join("\n"));
    };
    let people = r["total"].i("visitors") > 0;
    rows(pick("Most visited", "เว็บไซต์ที่มีคนเข้ามากที่สุด"), r["sites"].as_array().into_iter().flatten().filter(|s| s.i("hits") > 0).take(5).map(|s| (s.s("name"), match (people, th) {
        (true, true) => format!("{} คน", count(s.i("visitors"))), (true, _) => format!("{} visitors", count(s.i("visitors"))), (_, true) => format!("{} คำขอ", count(s.i("hits"))), _ => format!("{} requests", count(s.i("hits"))),
    })).collect());
    rows(pick("What was tried", "สิ่งที่มีคนพยายามทำ"), r["attacks"]["kinds"].as_array().into_iter().flatten().map(|k| (kind(&k.s("what"), th), if th { format!("{} ครั้ง", count(k.i("n"))) } else { format!("{} times", count(k.i("n"))) })).collect());
    let mut todo = vec![];
    if r["attacks"].i("files") > 0 { todo.push((pick("Dangerous files were found", "พบไฟล์อันตราย"), count(r["attacks"].i("files")))) }
    if r["backups"].i("kept") == 0 { todo.push((pick("There is no backup yet. Turn on automatic backups.", "ยังไม่มีข้อมูลสำรอง ควรเปิดการสำรองอัตโนมัติ"), String::new())) }
    for n in r["unsafe"].as_array().into_iter().flatten().filter_map(|n| n.as_str()) { todo.push((if th { format!("{n} ยังไม่มี HTTPS") } else { format!("{n} has no HTTPS yet") }, String::new())) }
    rows(pick("Worth a look", "ควรดูเพิ่มเติม"), todo);
    let link = base.or_else(|| home(app)).map(|b| format!("{b}/#/report/{}", r.s("month")));
    let label = pick("See the whole report", "ดูรายงานฉบับเต็ม");
    if let Some(l) = &link { text += &format!("\n{l}\n") }
    let small = pick("You get this report once a month. Turn it off on your profile page.", "คุณได้รับรายงานนี้เดือนละครั้ง ปิดได้ที่หน้าโปรไฟล์");
    text += &format!("\n{small}\n");
    notify::letter(app, uid, &u.s("email"), &subject, &body, link.as_deref().map(|l| (label.as_str(), l)), &small, &text);
}
/// Where the panel is, for mail that nobody asked for with a request.
fn home(app: &S) -> Option<String> {
    let d = super::brand::row(app, super::brand::root(app)).map(|b| b.s("domain")).unwrap_or_default();
    if !d.is_empty() { return Some(format!("https://{d}")) }
    let h = app.db.setting("hostname");
    (!h.is_empty()).then(|| format!("http{}://{h}:{}", if app.cfg.panel_tls { "s" } else { "" }, app.cfg.panel_port))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn months() {
        assert_eq!((before("2026-01"), before("2026-12")), ("2025-12".into(), "2026-11".into()));
        assert_eq!((month_name("2026-11", true), month_name("2026-11", false)), ("พฤศจิกายน 2569".into(), "November 2026".into()));
        for m in ["2026-13", "2026-1", "x", "", "2026-01' OR 1", "9999-01"] { assert!(!valid(m), "{m}") }
        assert!(valid(&Utc::now().format("%Y-%m").to_string()));
    }
    #[test]
    fn numbers() {
        assert_eq!((count(5), count(1234), count(1234567)), ("5".into(), "1,234".into(), "1,234,567".into()));
        assert_eq!((size(0), size(1536), size(50 << 20)), ("0 B".into(), "1.5 KB".into(), "50 MB".into()));
        assert_eq!((change(150, 100, false), change(50, 100, true), change(9, 0, false)), ("+50% on the month before".into(), "-50% จากเดือนก่อน".into(), String::new()));
    }
}
