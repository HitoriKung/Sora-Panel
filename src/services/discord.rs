//! Help with bots for Discord: the token, what Discord says about the bot, and a design without code
//! that the templates of the panel carry out (bot.json).
use crate::{db::J, error::*, paths, state::S};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

pub const KEY: &str = "DISCORD_TOKEN";
pub const FILE: &str = "bot.json";
pub fn is(kind: &str) -> bool { kind.starts_with("discord-") }

/// The token among the variables of an application.
pub fn token(env: &str) -> Option<String> {
    env.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == KEY).map(|(_, v)| v.trim().to_string()).filter(|v| !v.is_empty())
}
/// The variables with a new token. Without one they stay as they are.
pub fn with_token(env: &str, new: &str) -> Result<String, E> {
    let t = new.trim().trim_matches('"');
    let t = t.strip_prefix("Bot ").unwrap_or(t).trim();
    if t.is_empty() { return Ok(env.into()) }
    if !(50..=120).contains(&t.len()) || t.split('.').count() != 3 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return Err(bad("This is not the token of a bot. Copy it from the page Bot of your application at Discord."));
    }
    let mut v: Vec<String> = env.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim() != KEY)).map(String::from).collect();
    v.push(format!("{KEY}={t}"));
    Ok(v.join("\n"))
}

fn url(path: &str) -> String {
    // The test stands in for Discord; release builds always talk to Discord itself.
    #[cfg(debug_assertions)]
    if let Ok(b) = std::env::var("SORA_TEST_DISCORD") { return format!("{b}{path}") }
    format!("https://discord.com/api/v10{path}")
}
async fn ask(app: &S, path: &str, token: &str) -> Result<Value, E> {
    let q = app.http.get(url(path)).header("authorization", format!("Bot {token}")).header("user-agent", "DiscordBot (https://discord.com, 1.0)").timeout(Duration::from_secs(15));
    let r = q.send().await.map_err(|_| bad("Discord could not be reached"))?;
    match r.status().as_u16() {
        200 => r.json().await.map_err(|_| bad("Discord gave an answer that cannot be read")),
        401 => Err(bad("Discord does not accept this token. Make a new one on the page Bot of your application at Discord.")),
        429 => Err(bad("Discord asks to wait a moment. Try again in a minute.")),
        n => Err(bad(format!("Discord answered with an error ({n})"))),
    }
}
/// Name, number of servers and which special rights (intents) are switched on.
pub async fn look(app: &S, token: &str) -> Result<Value, E> {
    let me = ask(app, "/users/@me", token).await?;
    let a = ask(app, "/applications/@me", token).await?;
    let id = if a.s("id").is_empty() { me.s("id") } else { a.s("id") };
    if !id.bytes().all(|b| b.is_ascii_digit()) { return Err(bad("Discord gave an answer that cannot be read")) }
    // Each has two flags: for small bots and for checked ones.
    let flags = a["flags"].as_i64().unwrap_or(0);
    let on = |bit: u32| flags & (3 << bit) != 0;
    Ok(json!({"id": id, "name": me.s("username"), "servers": a["approximate_guild_count"].as_i64(), "public": a["bot_public"].as_bool().unwrap_or(true),
        "presence": on(12), "members": on(14), "messages": on(18)}))
}

/// Check a design and keep only what the templates know.
pub fn design(b: &Value) -> Result<Value, E> {
    let text = |v: &Value, k: &str, most: usize, what: &str| -> Result<String, E> {
        let s = v.s(k).trim().to_string();
        if s.chars().count() > most { return Err(bad(format!("{what} can have up to {most} characters"))) }
        if s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') { return Err(bad(format!("{what} holds signs that are not allowed"))) }
        Ok(s)
    };
    let one = |v: &Value, k: &str, list: &[&str]| { let s = v.s(k); list.iter().find(|x| **x == s).copied().unwrap_or(list[0]).to_string() };
    let (st, w) = (&b["status"], &b["welcome"]);
    let channel = w.s("channel").trim().to_string();
    if w.b("on") && !((15..=21).contains(&channel.len()) && channel.bytes().all(|b| b.is_ascii_digit())) { return Err(bad("Enter the ID of the channel for the welcome message. It is a long number.")) }
    let list = |k: &str| b[k].as_array().cloned().unwrap_or_default();
    let (mut commands, mut replies) = (vec![], vec![]);
    for c in list("commands") {
        let name = c.s("name").trim().trim_start_matches('/').to_lowercase();
        let fits = |c: char| c == '-' || c == '_' || c.is_alphanumeric() || ('\u{e00}'..='\u{e7f}').contains(&c);
        if name.is_empty() || name.chars().count() > 32 || !name.chars().all(fits) { return Err(bad("The name of a command has 1 to 32 letters, digits, - or _, without spaces")) }
        if commands.iter().any(|x: &Value| x.s("name") == name) { return Err(bad(format!("The command /{name} exists twice"))) }
        let reply = text(&c, "reply", 2000, "An answer")?;
        if reply.is_empty() { return Err(bad(format!("Write an answer for /{name}"))) }
        let about = text(&c, "description", 100, "A description")?;
        let color = c.s("color");
        let color = if color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit()) { color } else { "#7c3aed".into() };
        commands.push(json!({"name": name, "description": if about.is_empty() { name.clone() } else { about }, "reply": reply, "title": text(&c, "title", 200, "A heading")?, "color": color, "private": c.b("private")}));
    }
    for r in list("replies") {
        let (words, reply) = (text(&r, "words", 100, "The words")?, text(&r, "reply", 2000, "An answer")?);
        if words.is_empty() || reply.is_empty() { return Err(bad("Every automatic reply needs words and an answer")) }
        replies.push(json!({"words": words, "match": one(&r, "match", &["contains", "exact", "starts"]), "reply": reply}));
    }
    if commands.len() > 50 || replies.len() > 50 { return Err(bad("Up to 50 commands and 50 automatic replies can be made here")) }
    Ok(json!({
        "status": {"presence": one(st, "presence", &["online", "idle", "dnd"]), "type": one(st, "type", &["playing", "listening", "watching", "competing", "custom"]), "text": text(st, "text", 128, "The status")?},
        "welcome": {"on": w.b("on"), "channel": channel, "text": text(w, "text", 2000, "The welcome message")?},
        "commands": commands, "replies": replies,
    }))
}
/// The design beside the program, None when the program is not one of the templates.
pub fn read(home: &Path, cwd: &str) -> Option<Value> {
    let p = paths::existing(&paths::existing(home, cwd).ok()?, FILE).ok()?;
    if std::fs::metadata(&p).ok()?.len() > 1 << 20 { return None }
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}
pub fn write(home: &Path, cwd: &str, v: &Value) -> Result<(), E> {
    let p = paths::existing(&paths::existing(home, cwd)?, FILE).map_err(|_| bad("This bot has no bot.json, so it cannot be designed here"))?;
    std::fs::write(p, serde_json::to_string_pretty(v).unwrap_or_default() + "\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tokens() {
        let t = format!("{}.{}.{}", "A".repeat(24), "b-_c12", "x".repeat(38));
        let e = with_token("A=1\nDISCORD_TOKEN=old\nB=2", &format!(" Bot {t} ")).unwrap_or_default();
        assert_eq!(e, format!("A=1\nB=2\nDISCORD_TOKEN={t}"));
        assert_eq!(token(&e), Some(t));
        assert!(with_token("", "abc").is_err() && with_token("", &format!("{}\n.b.c", "a".repeat(60))).is_err());
        assert_eq!(with_token("A=1", "").unwrap_or_default(), "A=1");
        assert_eq!(token("DISCORD_TOKEN="), None);
    }
    #[test]
    fn designs() {
        let d = design(&json!({"commands": [{"name": "/Hello", "reply": "Hi {user}", "color": "red"}, {"name": "สวัสดี", "reply": "x"}], "extra": 1, "status": {"type": "nonsense"}})).ok().unwrap();
        assert_eq!((d["commands"][0]["name"].as_str(), d["commands"][0]["color"].as_str(), d["status"]["type"].as_str()), (Some("hello"), Some("#7c3aed"), Some("playing")));
        assert!(d["extra"].is_null());
        assert!(design(&json!({"commands": [{"name": "a b", "reply": "x"}]})).is_err());
        assert!(design(&json!({"commands": [{"name": "a", "reply": "x"}, {"name": "A", "reply": "x"}]})).is_err());
        assert!(design(&json!({"welcome": {"on": true, "channel": "general"}})).is_err());
        // The design new bots begin with must pass its own check.
        assert!(design(&serde_json::from_str(include_str!("../templates/bot.json")).unwrap()).is_ok());
    }
}
