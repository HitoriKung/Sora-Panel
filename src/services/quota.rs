//! Warn customers before their disk space or this month's traffic runs out: once at 80%, once at 100%.
//! Their reseller hears of it too. A warning comes again only after the use went down or a new month began.
use super::notify;
use crate::{db::J, state::S};
use rusqlite::params;
use std::collections::HashMap;

fn mb(b: i64) -> String {
    let b = b as f64;
    if b >= 1073741824.0 { format!("{:.1} GB", b / 1073741824.0) } else { format!("{:.0} MB", b / 1048576.0) }
}
/// 0, 80 or 100.
pub fn level(used: i64, limit: i64) -> i64 {
    if limit <= 0 { return 0 }
    match used * 100 / limit { p if p >= 100 => 100, p if p >= 80 => 80, _ => 0 }
}

pub fn check(app: &S) {
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let traffic: HashMap<i64, i64> = app.db.rows("SELECT d.user_id,SUM(t.bytes) AS b FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE t.day LIKE ?||'%' GROUP BY d.user_id", [&month])
        .unwrap_or_default().iter().map(|r| (r.i("user_id"), r.i("b"))).collect();
    let users = app.db.rows("SELECT u.id,u.username,u.parent_id,u.prefs,p.disk_mb,p.bandwidth_mb FROM users u JOIN plans p ON p.id=u.plan_id WHERE u.role<>'admin' AND u.status='active'", []).unwrap_or_default();
    for u in users {
        let id = u.i("id");
        for (kind, used, limit, period) in [
            ("disk", app.used(id) as i64, u.i("disk_mb") * 1048576, String::new()),
            ("bandwidth", *traffic.get(&id).unwrap_or(&0), u.i("bandwidth_mb") * 1048576, month.clone()),
        ] {
            let now = level(used, limit);
            let before = app.db.row("SELECT level,period FROM quota_alerts WHERE user_id=? AND kind=?", params![id, kind]).ok().flatten()
                .filter(|r| r.s("period") == period).map(|r| r.i("level")).unwrap_or(0);
            if now == before { continue }
            let _ = app.db.exec("INSERT INTO quota_alerts(user_id,kind,level,period) VALUES(?1,?2,?3,?4) ON CONFLICT(user_id,kind) DO UPDATE SET level=?3,period=?4", params![id, kind, now, period]);
            if now > before { tell(app, &u, kind, now, used, limit) }
        }
    }
}

fn tell(app: &S, u: &serde_json::Value, kind: &str, level: i64, used: i64, limit: i64) {
    let thai = serde_json::from_str::<serde_json::Value>(&u.s("prefs")).map(|p| p.s("lang") == "th").unwrap_or(false);
    let name = u.s("username");
    let (subject, text) = match (kind, level, thai) {
        ("disk", 100, false) => ("Your disk space is full".to_string(), format!("The account {name} uses {} of {}. New files, uploads and mail cannot be saved until you delete files or move to a larger plan.", mb(used), mb(limit))),
        ("disk", _, false) => ("Your disk space is almost full".to_string(), format!("The account {name} uses {} of {} ({}%). Delete old files and backups, or move to a larger plan before it is full.", mb(used), mb(limit), used * 100 / limit)),
        (_, 100, false) => ("This month's traffic is used up".to_string(), format!("The websites of {name} transferred {} of {} this month and are closed until the next month begins or the plan gets more traffic.", mb(used), mb(limit))),
        (_, _, false) => ("This month's traffic is almost used up".to_string(), format!("The websites of {name} transferred {} of {} this month ({}%). At 100% they close until the next month.", mb(used), mb(limit), used * 100 / limit)),
        ("disk", 100, true) => ("พื้นที่ดิสก์เต็มแล้ว".to_string(), format!("บัญชี {name} ใช้พื้นที่ {} จาก {} แล้ว ไฟล์ใหม่ การอัปโหลด และอีเมลจะบันทึกไม่ได้ จนกว่าจะลบไฟล์หรือเปลี่ยนเป็นแพ็กเกจที่ใหญ่ขึ้น", mb(used), mb(limit))),
        ("disk", _, true) => ("พื้นที่ดิสก์ใกล้เต็มแล้ว".to_string(), format!("บัญชี {name} ใช้พื้นที่ {} จาก {} ({}%) ลบไฟล์หรือข้อมูลสำรองเก่า หรือเปลี่ยนเป็นแพ็กเกจที่ใหญ่ขึ้นก่อนพื้นที่เต็ม", mb(used), mb(limit), used * 100 / limit)),
        (_, 100, true) => ("ปริมาณการรับส่งข้อมูลเดือนนี้หมดแล้ว".to_string(), format!("เว็บไซต์ของ {name} รับส่งข้อมูลไป {} จาก {} ในเดือนนี้ เว็บไซต์จะปิดจนถึงต้นเดือนหน้า หรือจนกว่าแพ็กเกจจะได้ปริมาณเพิ่ม", mb(used), mb(limit))),
        (_, _, true) => ("ปริมาณการรับส่งข้อมูลเดือนนี้ใกล้หมดแล้ว".to_string(), format!("เว็บไซต์ของ {name} รับส่งข้อมูลไป {} จาก {} ในเดือนนี้ ({}%) เมื่อถึง 100% เว็บไซต์จะปิดจนถึงต้นเดือนหน้า", mb(used), mb(limit), used * 100 / limit)),
    };
    notify::user(app, u.i("id"), &subject, &text);
    // The reseller of this customer, if there is one.
    if let Ok(Some(p)) = app.db.row("SELECT id,prefs FROM users WHERE id=? AND role='reseller'", [u.i("parent_id")]) {
        let th = serde_json::from_str::<serde_json::Value>(&p.s("prefs")).map(|x| x.s("lang") == "th").unwrap_or(false);
        let head = if th { format!("ลูกค้า {name}: {subject}") } else { format!("Customer {name}: {subject}") };
        notify::user(app, p.i("id"), &head, &text);
    }
    app.audit("system", &format!("quota.{kind}"), &format!("{name} {level}%"), "");
}

#[cfg(test)]
#[test]
fn levels() {
    assert_eq!(level(10, 0), 0);
    assert_eq!(level(79, 100), 0);
    assert_eq!(level(80, 100), 80);
    assert_eq!(level(99, 100), 80);
    assert_eq!(level(100, 100), 100);
    assert_eq!(level(250, 100), 100);
}
