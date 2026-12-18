//! Error pages that the owner of a website designs in the panel: a template, a colour, a logo
//! and their own words. Nothing to write, and nothing a visitor could use to run code.
use crate::db::J;
use serde_json::Value;

pub const STYLES: &[&str] = &["soft", "minimal", "dark", "bold"];

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

/// A colour such as #6a3bd1.
pub fn valid_color(c: &str) -> bool { c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) }
/// A small picture kept inside the settings, so the page needs no other file.
pub fn valid_logo(l: &str) -> bool {
    if l.is_empty() { return true }
    let ok = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,", "data:image/gif;base64,"].iter().any(|p| l.starts_with(p));
    ok && l.len() <= 300_000 && l.split_once(',').is_some_and(|(_, b)| b.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c)))
}

/// Check what the panel stores. Unknown keys are dropped.
pub fn clean(b: &Value) -> Result<Value, &'static str> {
    let style = b.s("style");
    if !STYLES.contains(&style.as_str()) { return Err("Choose one of the templates") }
    let color = b.s("color").to_lowercase();
    if !valid_color(&color) { return Err("Choose a colour such as #6a3bd1") }
    let logo = b.s("logo");
    if !valid_logo(&logo) { return Err("The logo must be a PNG, JPEG, WebP or GIF picture of up to 200 KB") }
    let mut out = serde_json::json!({"on": b.b("on"), "style": style, "color": color, "logo": logo, "home": b.b("home")});
    for k in ["t404", "m404", "t500", "m500", "button"] {
        let v = b.s(k);
        if v.chars().count() > if k.starts_with('m') { 300 } else { 80 } || v.chars().any(|c| c.is_control() && c != '\n') { return Err("A text is too long") }
        out[k] = v.trim().into();
    }
    Ok(out)
}

/// The page for a status code. `thai` follows the language of the visitor's browser.
pub fn render(code: u16, c: &Value, thai: bool) -> String {
    let big = if code == 404 { "404" } else { "500" };
    let key = if code == 404 { "404" } else { "500" };
    let pick = |own: String, th: &str, en: &str| if own.is_empty() { (if thai { th } else { en }).to_string() } else { own };
    let (title, text) = if code == 404 {
        (pick(c.s(&format!("t{key}")), "ไม่พบหน้าที่คุณค้นหา", "Page not found"), pick(c.s(&format!("m{key}")), "หน้านี้อาจถูกย้ายหรือลบไปแล้ว ลองกลับไปที่หน้าแรกของเว็บไซต์", "The page you are looking for does not exist or has moved."))
    } else {
        (pick(c.s(&format!("t{key}")), "เกิดข้อผิดพลาดบางอย่าง", "Something went wrong"), pick(c.s(&format!("m{key}")), "เว็บไซต์มีปัญหาในการแสดงหน้านี้ กรุณาลองใหม่อีกครั้งในอีกสักครู่", "The website had a problem showing this page. Please try again in a moment."))
    };
    let button = pick(c.s("button"), "กลับหน้าแรก", "Back to home");
    let color = Some(c.s("color")).filter(|x| valid_color(x)).unwrap_or_else(|| "#6a3bd1".into());
    let logo = Some(c.s("logo")).filter(|l| !l.is_empty() && valid_logo(l)).map(|l| format!("<img class=logo src=\"{l}\" alt=\"\">")).unwrap_or_default();
    let home = if c.b("home") { format!("<a class=btn href=\"/\">{}</a>", esc(&button)) } else { String::new() };
    let css = match c.s("style").as_str() {
        "minimal" => "body{background:#fff;color:#1d1a26}main{text-align:left;max-width:36rem}.num{font-size:clamp(5rem,18vw,9rem);font-weight:200;letter-spacing:-.04em;color:var(--c);line-height:1}\
            .bar{width:56px;height:4px;border-radius:4px;background:var(--c);margin:1.6rem 0 1.2rem}p{color:#5d586b}.btn{background:#1d1a26;color:#fff}",
        "dark" => "body{background:radial-gradient(circle at 50% 30%,color-mix(in srgb,var(--c) 28%,#0d0b14),#0d0b14 60%);color:#eeeaf8}\
            body:before{content:'';position:fixed;inset:0;background-image:linear-gradient(rgb(255 255 255/.04) 1px,transparent 1px),linear-gradient(90deg,rgb(255 255 255/.04) 1px,transparent 1px);background-size:44px 44px;pointer-events:none}\
            .num{font-size:clamp(5rem,20vw,10rem);font-weight:800;line-height:1;color:#fff;text-shadow:0 0 40px var(--c),0 0 90px var(--c)}p{color:#b7b0cb}.btn{background:var(--c);color:#fff;box-shadow:0 10px 40px -10px var(--c)}.bar{display:none}",
        "bold" => "body{background:var(--c);color:#fff}.num{font-size:clamp(6rem,24vw,12rem);font-weight:900;line-height:.9;color:transparent;-webkit-text-stroke:3px rgb(255 255 255/.85)}\
            p{color:rgb(255 255 255/.86)}.btn{background:#fff;color:var(--c)}.bar{display:none}",
        _ => "body{background:linear-gradient(160deg,color-mix(in srgb,var(--c) 16%,#fff),#fbf9ff 50%,color-mix(in srgb,var(--c) 10%,#fff4ec))}\
            main{background:rgb(255 255 255/.75);border:1px solid #fff;border-radius:28px;padding:3rem 2.4rem;box-shadow:0 30px 80px -30px color-mix(in srgb,var(--c) 45%,transparent)}\
            .num{font-size:clamp(4.5rem,16vw,7.5rem);font-weight:800;line-height:1;background:linear-gradient(135deg,var(--c),color-mix(in srgb,var(--c) 45%,#ff8fb1));-webkit-background-clip:text;background-clip:text;color:transparent}\
            body{color:#2a2140}p{color:#665d7e}.btn{background:var(--c);color:#fff}.bar{display:none}",
    };
    format!(
        "<!doctype html><html lang={lang}><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><meta name=robots content=noindex><title>{t}</title>\
         <style>:root{{--c:{color}}}*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.65 system-ui,'Segoe UI','Leelawadee UI','Noto Sans Thai',sans-serif}}\
         main{{position:relative;max-width:32rem;margin:1.5rem;text-align:center}}.logo{{max-height:56px;max-width:200px;margin-bottom:1.4rem}}h1{{margin:.6rem 0 .5rem;font-size:1.7rem;line-height:1.3}}\
         p{{margin:0;white-space:pre-line;overflow-wrap:anywhere}}.btn{{display:inline-block;margin-top:1.8rem;padding:.75rem 1.5rem;border-radius:999px;font-weight:600;text-decoration:none}}{css}</style>\
         <main>{logo}<div class=num>{big}</div><div class=bar></div><h1>{t}</h1><p>{m}</p>{home}</main></html>",
        lang = if thai { "th" } else { "en" }, t = esc(&title), m = esc(&text)
    )
}

/// Pictures, video and sound that other websites like to embed.
pub const MEDIA: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "avif", "svg", "bmp", "ico", "mp4", "webm", "mp3", "ogg", "wav", "m4a", "mov"];
const ENGINES: &[&str] = &["google.", "bing.com", "duckduckgo.com", "yahoo.", "yandex.", "baidu.com", "pinterest.", "facebook.com", "line.me"];

/// May the page at `referer` show a file of this website? No referer at all is always fine:
/// browsers leave it out for privacy, and visitors who type the address must get the file.
pub fn referer_ok(referer: &str, allowed: &[String], engines: bool) -> bool {
    let rest = referer.split_once("://").map(|x| x.1).unwrap_or(referer);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.rsplit_once('@').map(|x| x.1).unwrap_or(auth);
    let host = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|x| x.0).unwrap_or(host).trim_end_matches('.').to_lowercase();
    if host.is_empty() { return true }
    allowed.iter().any(|a| host == *a || host.ends_with(&format!(".{a}"))) || (engines && ENGINES.iter().any(|e| host.contains(e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn referers() {
        let a = vec!["example.com".to_string(), "cdn.other.net".to_string()];
        for ok in ["", "https://example.com/a", "http://www.example.com:8080/x", "https://shop.example.com", "https://cdn.other.net/p", "https://www.google.com/"] { assert!(referer_ok(ok, &a, true), "{ok}") }
        for no in ["https://evil.com/x", "https://example.com.evil.com/", "http://notexample.com/", "https://user@evil.com/", "https://www.google.com/"] {
            if no.contains("google") { assert!(!referer_ok(no, &a, false)) } else { assert!(!referer_ok(no, &a, true), "{no}") }
        }
    }
    #[test]
    fn pages_escape_texts() {
        let c = serde_json::json!({"style": "dark", "color": "#123456", "t404": "<script>", "home": true, "logo": "javascript:x"});
        let h = render(404, &c, false);
        assert!(h.contains("&lt;script&gt;") && !h.contains("<script>") && !h.contains("javascript:") && h.contains("href=\"/\""));
        assert!(clean(&serde_json::json!({"style": "x", "color": "#123456"})).is_err());
        assert!(clean(&serde_json::json!({"style": "soft", "color": "red"})).is_err());
        assert!(clean(&serde_json::json!({"style": "soft", "color": "#AABBCC", "logo": "data:image/svg+xml;base64,AA=="})).is_err());
        assert_eq!(clean(&serde_json::json!({"style": "soft", "color": "#AABBCC", "x": 1})).unwrap()["color"], "#aabbcc");
    }
}
