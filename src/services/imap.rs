//! IMAP4rev1 for mail programs and phones: folders, flags, search, copy and move, and IDLE.
//! Message ids of the database are the UIDs. They only ever grow, so UIDVALIDITY never changes.
use super::{mail, wire::{self, Wire}};
use crate::{db::J, secret, state::S};
use anyhow::bail;
use rusqlite::params;
use serde_json::Value;
use std::{collections::HashMap, ops::Range, time::{Duration, Instant}};
use tokio::task::JoinHandle;

/// Name for mail programs, name in the database, special use.
const FIXED: &[(&str, &str, &str)] = &[("INBOX", "inbox", ""), ("Drafts", "drafts", "\\Drafts "), ("Sent", "sent", "\\Sent "), ("Junk", "junk", "\\Junk "), ("Trash", "trash", "\\Trash ")];

pub async fn start(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    wire::listen(app, &[(app.cfg.imap_port, false), (app.cfg.imaps_port, true)], |app, w, _| session(app, w)).await
}

// ---- Parsing commands ----
#[derive(Debug, Clone, PartialEq)]
enum Tok { Atom(String), Str(Vec<u8>), Open, Close }
impl Tok {
    fn text(&self) -> String {
        match self { Tok::Atom(s) => s.clone(), Tok::Str(b) => String::from_utf8_lossy(b).into(), _ => String::new() }
    }
    fn upper(&self) -> String { self.text().to_uppercase() }
}
/// Split one line. Square brackets hold an atom together: BODY[HEADER.FIELDS (From To)]<0.100>
fn split(line: &[u8], out: &mut Vec<Tok>) {
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b' ' => i += 1,
            b'(' => { out.push(Tok::Open); i += 1 }
            b')' => { out.push(Tok::Close); i += 1 }
            b'"' => {
                let mut v = vec![];
                i += 1;
                while i < line.len() && line[i] != b'"' {
                    if line[i] == b'\\' && i + 1 < line.len() { i += 1 }
                    v.push(line[i]);
                    i += 1;
                }
                i += 1;
                out.push(Tok::Str(v));
            }
            _ => {
                let from = i;
                let mut inside = false;
                while i < line.len() && (inside || !matches!(line[i], b' ' | b'(' | b')')) {
                    match line[i] { b'[' => inside = true, b']' => inside = false, _ => {} }
                    i += 1;
                }
                out.push(Tok::Atom(String::from_utf8_lossy(&line[from..i]).into()));
            }
        }
    }
}
/// "... {12}" or "... {12+}" at the end of a line announces a literal.
fn literal(line: &[u8]) -> Option<(usize, usize, bool)> {
    let body = line.strip_suffix(b"}")?;
    let at = body.iter().rposition(|b| *b == b'{')?;
    let n = std::str::from_utf8(&body[at + 1..]).ok()?;
    Some((at, n.trim_end_matches('+').parse().ok()?, n.ends_with('+')))
}
async fn command(w: &mut Wire, signed_in: bool) -> anyhow::Result<Vec<Tok>> {
    let (mut v, mut total) = (vec![], 0usize);
    loop {
        let mut l = w.line(64 * 1024).await?;
        while matches!(l.last(), Some(b'\r' | b'\n')) { l.pop(); }
        match literal(&l) {
            Some((at, n, plus)) => {
                split(&l[..at], &mut v);
                total = total.saturating_add(n);
                if total > if signed_in { mail::most() } else { 4096 } {
                    w.say("* BYE Message is too large").await?;
                    bail!("literal too large");
                }
                if !plus { w.say("+ Ready").await? }
                v.push(Tok::Str(w.exact(n).await?));
            }
            None => {
                split(&l, &mut v);
                return Ok(v);
            }
        }
        if v.len() > 20_000 { bail!("command too long") }
    }
}

/// "1:3,7,9:*" against the highest number in use.
fn in_set(set: &str, n: i64, max: i64) -> bool {
    set.split(',').any(|p| {
        let num = |s: &str| if s == "*" { Some(max) } else { s.parse::<i64>().ok() };
        match p.split_once(':') {
            Some((a, b)) => num(a).zip(num(b)).map(|(a, b)| n >= a.min(b) && n <= a.max(b)).unwrap_or(false),
            None => num(p) == Some(n),
        }
    })
}
fn is_set(s: &str) -> bool { !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b":,*".contains(&b)) }

fn quoted(b: &[u8]) -> Vec<u8> {
    if b.iter().all(|c| (32..127).contains(c)) && b.len() < 1000 {
        let mut v = vec![b'"'];
        for c in b { if matches!(c, b'"' | b'\\') { v.push(b'\\') } v.push(*c) }
        v.push(b'"');
        return v;
    }
    let mut v = format!("{{{}}}\r\n", b.len()).into_bytes();
    v.extend_from_slice(b);
    v
}
fn nstring(b: Option<&[u8]>) -> Vec<u8> { b.map(quoted).unwrap_or(b"NIL".to_vec()) }

// ---- Folders ----
fn to_db(name: &str) -> String {
    FIXED.iter().find(|f| f.0.eq_ignore_ascii_case(name)).map(|f| f.1.to_string()).unwrap_or(name.trim_matches('/').to_string())
}
fn to_client(name: &str) -> String { FIXED.iter().find(|f| f.1 == name).map(|f| f.0).unwrap_or(name).to_string() }
/// Every folder of a mailbox, by the name in the database.
pub fn folders(app: &S, mailbox: i64) -> Vec<String> {
    let mut v: Vec<String> = FIXED.iter().map(|f| f.1.to_string()).collect();
    for r in app.db.rows("SELECT name FROM mail_folders WHERE mailbox_id=? ORDER BY name", [mailbox]).unwrap_or_default() {
        if !v.contains(&r.s("name")) { v.push(r.s("name")) }
    }
    v
}
/// Folder names travel in a special form of UTF-7; this makes them readable.
pub fn readable(name: &str) -> String {
    use base64::Engine;
    let (mut out, mut rest) = (String::new(), name);
    while let Some((a, b)) = rest.split_once('&') {
        out += a;
        let Some((code, tail)) = b.split_once('-') else { return name.into() };
        if code.is_empty() { out.push('&') } else {
            let Ok(raw) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(code.replace(',', "/")) else { return name.into() };
            let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            out += &String::from_utf16_lossy(&u);
        }
        rest = tail;
    }
    out + rest
}
fn matches(pat: &[u8], s: &[u8]) -> bool {
    match pat.first() {
        None => s.is_empty(),
        Some(c @ (b'*' | b'%')) => (0..=s.len()).take_while(|i| *c == b'*' || !s[..*i].contains(&b'/')).any(|i| matches(&pat[1..], &s[i..])),
        Some(c) => s.first().map(|x| x.eq_ignore_ascii_case(c)).unwrap_or(false) && matches(&pat[1..], &s[1..]),
    }
}

// ---- Structure of a message ----
#[derive(Default)]
struct Part { head: Range<usize>, body: Range<usize>, kind: String, sub: String, params: Vec<(String, String)>, headers: HashMap<String, String>, kids: Vec<Part>, inner: Option<Box<Part>> }

/// Where the header ends and the body begins.
fn header_end(raw: &[u8], r: &Range<usize>) -> usize {
    let mut i = r.start;
    while i < r.end {
        let e = raw[i..r.end].iter().position(|b| *b == b'\n').map(|p| i + p + 1).unwrap_or(r.end);
        if matches!(&raw[i..e], b"\r\n" | b"\n") { return e }
        i = e;
    }
    r.end
}
fn headers(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = vec![];
    for l in raw.split_inclusive(|b| *b == b'\n') {
        if matches!(l.first(), Some(b' ' | b'\t')) {
            if let Some(x) = v.last_mut() { x.1.extend_from_slice(l) }
        } else if let Some(p) = l.iter().position(|b| *b == b':') {
            v.push((String::from_utf8_lossy(&l[..p]).trim().to_lowercase(), l[p + 1..].to_vec()));
        }
    }
    v
}
fn unfold(v: &[u8]) -> Vec<u8> {
    let s: Vec<u8> = v.iter().copied().filter(|b| !matches!(b, b'\r' | b'\n')).collect();
    s.trim_ascii().to_vec()
}
/// text/plain; charset=utf-8; name="a b"
fn value(v: &str) -> (String, Vec<(String, String)>) {
    let (mut parts, mut cur, mut q) = (vec![], String::new(), false);
    for c in v.chars() {
        match c { '"' => { q = !q; cur.push(c) } ';' if !q => parts.push(std::mem::take(&mut cur)), _ => cur.push(c) }
    }
    parts.push(cur);
    let first = parts[0].trim().to_lowercase();
    (first, parts[1..].iter().filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().trim_matches('"').to_string())).collect())
}
fn parse(raw: &[u8], r: Range<usize>, depth: u8, left: &mut u32) -> Part {
    let at = header_end(raw, &r);
    let hs: HashMap<String, String> = headers(&raw[r.start..at]).into_iter().filter(|h| h.0.starts_with("content-")).map(|(k, v)| (k, String::from_utf8_lossy(&unfold(&v)).into())).collect();
    let (t, params) = value(hs.get("content-type").map(|s| s.as_str()).unwrap_or("text/plain; charset=us-ascii"));
    let (kind, sub) = t.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("text".into(), "plain".into()));
    let mut p = Part { head: r.start..at, body: at..r.end, kind, sub, params, headers: hs, ..Default::default() };
    if depth > 15 || *left == 0 { return p }
    *left -= 1;
    let bound = p.params.iter().find(|x| x.0 == "boundary").map(|x| format!("--{}", x.1));
    if let Some(b) = bound.filter(|b| p.kind == "multipart" && b.len() > 2) {
        let b = b.as_bytes();
        let (mut i, mut from) = (at, None);
        while i < r.end {
            let e = raw[i..r.end].iter().position(|x| *x == b'\n').map(|x| i + x + 1).unwrap_or(r.end);
            if raw[i..e].starts_with(b) {
                let last = raw[i + b.len()..e].starts_with(b"--");
                if let Some(s) = from.take() {
                    // The line break before a boundary belongs to the boundary.
                    let mut end = i;
                    if end > s && raw[end - 1] == b'\n' { end -= 1 }
                    if end > s && raw[end - 1] == b'\r' { end -= 1 }
                    p.kids.push(parse(raw, s..end, depth + 1, left));
                }
                if last { break }
                from = Some(e);
            }
            i = e;
        }
        if let Some(s) = from.filter(|s| *s < r.end) { p.kids.push(parse(raw, s..r.end, depth + 1, left)) }
    } else if p.kind == "message" && p.sub == "rfc822" {
        p.inner = Some(Box::new(parse(raw, at..r.end, depth + 1, left)));
    }
    p
}

fn address_list(a: Option<&mail_parser::Address>) -> Vec<u8> {
    use base64::Engine;
    let Some(a) = a else { return b"NIL".to_vec() };
    let mut v = vec![];
    for x in a.iter() {
        let (l, d) = x.address().and_then(|a| a.rsplit_once('@')).unwrap_or((x.address().unwrap_or(""), ""));
        let name = x.name().map(|n| if n.is_ascii() { n.to_string() } else { format!("=?utf-8?B?{}?=", base64::engine::general_purpose::STANDARD.encode(n)) });
        v.push(b'(');
        v.extend(nstring(name.as_deref().map(|s| s.as_bytes())));
        v.extend(b" NIL ");
        v.extend(quoted(l.as_bytes()));
        v.push(b' ');
        v.extend(quoted(d.as_bytes()));
        v.push(b')');
    }
    if v.is_empty() { b"NIL".to_vec() } else { [b"(".to_vec(), v, b")".to_vec()].concat() }
}
fn envelope(head: &[u8]) -> Vec<u8> {
    let hs = headers(head);
    let get = |n: &str| hs.iter().find(|h| h.0 == n).map(|h| unfold(&h.1));
    let m = mail_parser::MessageParser::default().parse_headers(head);
    let m = m.as_ref();
    let or = |a: Vec<u8>| if a == b"NIL" { address_list(m.and_then(|m| m.from())) } else { a };
    let v = [
        nstring(get("date").as_deref()), nstring(get("subject").as_deref()), address_list(m.and_then(|m| m.from())),
        or(address_list(m.and_then(|m| m.sender()))), or(address_list(m.and_then(|m| m.reply_to()))),
        address_list(m.and_then(|m| m.to())), address_list(m.and_then(|m| m.cc())), address_list(m.and_then(|m| m.bcc())),
        nstring(get("in-reply-to").as_deref()), nstring(get("message-id").as_deref()),
    ];
    [b"(".to_vec(), v.join(&b' '), b")".to_vec()].concat()
}
fn pairs(p: &[(String, String)]) -> Vec<u8> {
    if p.is_empty() { return b"NIL".to_vec() }
    let v: Vec<Vec<u8>> = p.iter().map(|(k, v)| [quoted(k.as_bytes()), quoted(v.as_bytes())].join(&b' ')).collect();
    [b"(".to_vec(), v.join(&b' '), b")".to_vec()].concat()
}
fn structure(raw: &[u8], p: &Part, full: bool) -> Vec<u8> {
    let h = |n: &str| nstring(p.headers.get(n).map(|s| s.as_bytes()));
    let disp = p.headers.get("content-disposition").map(|v| { let (t, ps) = value(v); [b"(".to_vec(), quoted(t.as_bytes()), b" ".to_vec(), pairs(&ps), b")".to_vec()].concat() }).unwrap_or(b"NIL".to_vec());
    let mut v = b"(".to_vec();
    if p.kind == "multipart" && !p.kids.is_empty() {
        for k in &p.kids { v.extend(structure(raw, k, full)) }
        v.push(b' ');
        v.extend(quoted(p.sub.as_bytes()));
        if full { v.extend([b" ".to_vec(), pairs(&p.params), b" ".to_vec(), disp, b" NIL NIL".to_vec()].concat()) }
    } else {
        // A multipart without parts is shown as plain text, so programs can still open it.
        let (kind, sub) = if p.kind == "multipart" { ("text", "plain") } else { (p.kind.as_str(), p.sub.as_str()) };
        let enc = p.headers.get("content-transfer-encoding").map(|s| s.to_lowercase()).unwrap_or("7bit".into());
        let lines = || format!(" {}", raw[p.body.clone()].iter().filter(|b| **b == b'\n').count()).into_bytes();
        v.extend([quoted(kind.as_bytes()), quoted(sub.as_bytes()), pairs(&p.params), h("content-id"), h("content-description"), quoted(enc.as_bytes()), p.body.len().to_string().into_bytes()].join(&b' '));
        if let Some(i) = &p.inner {
            v.push(b' ');
            v.extend(envelope(&raw[i.head.clone()]));
            v.push(b' ');
            v.extend(structure(raw, i, full));
            v.extend(lines());
        } else if kind == "text" { v.extend(lines()) }
        if full { v.extend([b" NIL ".to_vec(), disp, b" NIL NIL".to_vec()].concat()) }
    }
    v.push(b')');
    v
}
/// The bytes behind BODY[section]. None when the message has no such part.
fn section(raw: &[u8], top: &Part, sec: &str) -> Option<Vec<u8>> {
    let (path, fields) = sec.split_once(' ').unwrap_or((sec, ""));
    let path = path.to_uppercase();
    let (mut part, mut numbered, mut rest) = (top, false, path.as_str());
    loop {
        let (a, tail) = rest.split_once('.').unwrap_or((rest, ""));
        let Ok(n) = a.parse::<usize>() else { break };
        let holder = if numbered { part.inner.as_deref().unwrap_or(part) } else { part };
        part = if holder.kind == "multipart" && !holder.kids.is_empty() { holder.kids.get(n.checked_sub(1)?)? } else if n == 1 { holder } else { return None };
        (numbered, rest) = (true, tail);
    }
    let message = if numbered { part.inner.as_deref() } else { Some(part) };
    let bytes = |r: &Range<usize>| raw[r.clone()].to_vec();
    match rest {
        "" if numbered => Some(bytes(&part.body)),
        "" => Some(raw.to_vec()),
        "MIME" if numbered => Some(bytes(&part.head)),
        "HEADER" => message.map(|m| bytes(&m.head)),
        "TEXT" => message.map(|m| bytes(&m.body)),
        "HEADER.FIELDS" | "HEADER.FIELDS.NOT" => {
            let names: Vec<String> = fields.trim_matches(['(', ')']).split_whitespace().map(|f| f.trim_matches('"').to_lowercase()).collect();
            let not = rest.ends_with("NOT");
            let (mut out, mut keep) = (vec![], false);
            for l in raw[message?.head.clone()].split_inclusive(|b| *b == b'\n') {
                if !matches!(l.first(), Some(b' ' | b'\t')) {
                    let n = l.iter().position(|b| *b == b':').map(|p| String::from_utf8_lossy(&l[..p]).trim().to_lowercase());
                    keep = n.map(|n| names.contains(&n) != not).unwrap_or(false);
                }
                if keep { out.extend_from_slice(l) }
            }
            out.extend_from_slice(b"\r\n");
            Some(out)
        }
        _ => None,
    }
}

// ---- Session ----
#[derive(Clone)]
struct Item { uid: i64, seen: bool, flags: String, size: i64, date: String, file: String, sender: String, rcpt: String, subject: String }
impl Item {
    fn list(&self) -> String {
        let mut v: Vec<&str> = self.flags.split_whitespace().collect();
        if self.seen { v.insert(0, "\\Seen") }
        format!("({})", v.join(" "))
    }
    fn has(&self, f: &str) -> bool { self.flags.split_whitespace().any(|x| x.eq_ignore_ascii_case(f)) }
    fn when(&self) -> chrono::NaiveDateTime { chrono::NaiveDateTime::parse_from_str(&self.date, "%Y-%m-%d %H:%M:%S").unwrap_or_default() }
}
struct Folder { name: String, ro: bool, items: Vec<Item> }

fn load(app: &S, mailbox: i64, folder: &str) -> Vec<Item> {
    app.db.rows("SELECT id,seen,flags,size,created_at,file,sender,rcpt,subject FROM mail_messages WHERE mailbox_id=? AND folder=? ORDER BY id", params![mailbox, folder]).unwrap_or_default().iter()
        .map(|r| Item { uid: r.i("id"), seen: r.b("seen"), flags: r.s("flags"), size: r.i("size"), date: r.s("created_at"), file: r.s("file"), sender: r.s("sender"), rcpt: r.s("rcpt"), subject: r.s("subject") }).collect()
}
fn next_uid(app: &S) -> i64 { app.db.int("SELECT MAX(seq) FROM sqlite_sequence WHERE name='mail_messages'", []).unwrap_or(0) + 1 }

/// Report what changed since the last command.
async fn sync(app: &S, w: &mut Wire, me: &Value, o: &mut Folder) -> anyhow::Result<()> {
    let now = load(app, me.i("id"), &o.name);
    let by: HashMap<i64, Item> = now.iter().map(|i| (i.uid, i.clone())).collect();
    for i in (0..o.items.len()).rev() {
        if !by.contains_key(&o.items[i].uid) {
            o.items.remove(i);
            w.say(format!("* {} EXPUNGE", i + 1)).await?;
        }
    }
    let last = o.items.last().map(|i| i.uid).unwrap_or(0);
    for n in 0..o.items.len() {
        let x = &by[&o.items[n].uid];
        if x.seen != o.items[n].seen || x.flags != o.items[n].flags {
            o.items[n] = x.clone();
            w.say(format!("* {} FETCH (UID {} FLAGS {})", n + 1, x.uid, x.list())).await?;
        }
    }
    let before = o.items.len();
    o.items.extend(now.into_iter().filter(|i| i.uid > last));
    if o.items.len() > before { w.say(format!("* {} EXISTS\r\n* 0 RECENT", o.items.len())).await? }
    Ok(())
}

fn flags_in(toks: &[Tok]) -> (bool, Vec<String>) {
    let mut seen = false;
    let mut v: Vec<String> = vec![];
    for t in toks {
        let s = t.text();
        if s.eq_ignore_ascii_case("\\Seen") { seen = true; continue }
        if s.is_empty() || s.len() > 60 || s.eq_ignore_ascii_case("\\Recent") || !s.bytes().all(|b| b.is_ascii_graphic()) { continue }
        if !v.iter().any(|x| x.eq_ignore_ascii_case(&s)) && v.len() < 30 { v.push(s) }
    }
    (seen, v)
}
fn parse_date(s: &str) -> Result<chrono::NaiveDate, ()> { chrono::NaiveDate::parse_from_str(s, "%d-%b-%Y").map_err(|_| ()) }

/// One message during a search; its file is read only when a key needs it.
struct Probe<'a> { item: &'a Item, n: i64, max_n: i64, max_uid: i64, raw: Option<Vec<u8>>, dir: &'a std::path::Path }
impl Probe<'_> {
    fn raw(&mut self) -> &[u8] {
        let (dir, file) = (self.dir, &self.item.file);
        self.raw.get_or_insert_with(|| std::fs::read(dir.join(file)).unwrap_or_default())
    }
    fn header(&mut self, name: &str) -> Option<String> {
        let raw = self.raw();
        let all = headers(&raw[..header_end(raw, &(0..raw.len()))]);
        all.iter().find(|h| h.0 == name).map(|h| String::from_utf8_lossy(&unfold(&h.1)).to_lowercase())
    }
    fn body(&mut self) -> String {
        mail_parser::MessageParser::default().parse(self.raw()).map(|m| (0..m.text_body.len()).filter_map(|i| m.body_text(i)).collect::<Vec<_>>().join("\n").to_lowercase()).unwrap_or_default()
    }
}
fn arg_of(t: &[Tok], at: &mut usize) -> Result<String, ()> {
    let a = t.get(*at).map(|x| x.text()).ok_or(());
    *at += 1;
    a
}
/// Evaluate one search key and move past it.
fn search(t: &[Tok], at: &mut usize, m: &mut Probe) -> Result<bool, ()> {
    let tok = t.get(*at).ok_or(())?.clone();
    *at += 1;
    if tok == Tok::Open {
        let mut good = true;
        while *t.get(*at).ok_or(())? != Tok::Close { good &= search(t, at, m)? }
        *at += 1;
        return Ok(good);
    }
    let key = tok.upper();
    let i = m.item;
    let has = |s: &str, a: &str| s.to_lowercase().contains(a);
    Ok(match key.as_str() {
        "ALL" | "OLD" => true,
        "NEW" | "RECENT" => false,
        "SEEN" => i.seen,
        "UNSEEN" => !i.seen,
        "ANSWERED" | "DELETED" | "DRAFT" | "FLAGGED" => i.has(&format!("\\{key}")),
        "UNANSWERED" | "UNDELETED" | "UNDRAFT" | "UNFLAGGED" => !i.has(&format!("\\{}", &key[2..])),
        "NOT" => !search(t, at, m)?,
        // both sides are always read, so the position stays right
        "OR" => { let a = search(t, at, m)?; let b = search(t, at, m)?; a || b }
        s if is_set(s) => in_set(s, m.n, m.max_n),
        _ => {
            let a = arg_of(t, at)?;
            let low = a.to_lowercase();
            match key.as_str() {
                "KEYWORD" => i.has(&a),
                "UNKEYWORD" => !i.has(&a),
                "FROM" => has(&i.sender, &low),
                "TO" => has(&i.rcpt, &low),
                "SUBJECT" => has(&i.subject, &low),
                "CC" | "BCC" => m.header(&key.to_lowercase()).map(|h| h.contains(&low)).unwrap_or(false),
                "HEADER" => { let v = arg_of(t, at)?.to_lowercase(); m.header(&low).map(|h| h.contains(&v)).unwrap_or(false) }
                "BODY" => m.body().contains(&low),
                "TEXT" => has(&i.subject, &low) || has(&i.sender, &low) || has(&i.rcpt, &low) || m.body().contains(&low),
                "SINCE" | "SENTSINCE" => i.when().date() >= parse_date(&a)?,
                "BEFORE" | "SENTBEFORE" => i.when().date() < parse_date(&a)?,
                "ON" | "SENTON" => i.when().date() == parse_date(&a)?,
                "LARGER" => i.size > a.parse().map_err(|_| ())?,
                "SMALLER" => i.size < a.parse().map_err(|_| ())?,
                "UID" => in_set(&a, i.uid, m.max_uid),
                "CHARSET" => true,
                _ => return Err(()),
            }
        }
    })
}

/// Put a message into another folder, as a copy or by moving it. Returns its new UID.
fn place(app: &S, me: &Value, i: &Item, to: &str, moving: bool) -> anyhow::Result<i64> {
    let dir = mail::folder(app, me);
    let file = if moving { i.file.clone() } else {
        let used = app.db.int("SELECT SUM(size) FROM mail_messages WHERE mailbox_id=?", [me.i("id")])?;
        if used + i.size > me.i("quota_mb") << 20 || app.room(me.i("user_id")) < i.size as u64 { bail!("mailbox is full") }
        let f = format!("{}.eml", secret::random(24));
        std::fs::copy(dir.join(&i.file), dir.join(&f))?;
        app.add_usage(me.i("user_id"), i.size as u64);
        f
    };
    let id = app.db.insert("INSERT INTO mail_messages(mailbox_id,folder,sender,rcpt,subject,size,seen,flags,file,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
        params![me.i("id"), to, i.sender, i.rcpt, i.subject, i.size, i.seen, i.flags, file, i.date])?;
    if moving { app.db.exec("DELETE FROM mail_messages WHERE id=?", [i.uid])?; }
    Ok(id)
}

/// Move a message for webmail. It gets a new number, as mail programs expect of a moved message.
pub fn shift(app: &S, me: &Value, id: i64, to: &str) -> anyhow::Result<i64> {
    let folder = app.db.row("SELECT folder FROM mail_messages WHERE id=? AND mailbox_id=?", [id, me.i("id")])?.map(|r| r.s("folder")).unwrap_or_default();
    let Some(i) = load(app, me.i("id"), &folder).into_iter().find(|i| i.uid == id) else { bail!("message not found") };
    place(app, me, &i, to, true)
}

/// One FETCH answer for one message.
fn fetch(n: usize, i: &Item, want: &[String], raw: &[u8]) -> Vec<u8> {
    let top = parse(raw, 0..raw.len(), 0, &mut 500);
    let data = |name: &str, b: Option<Vec<u8>>| match b {
        Some(b) => [format!("{name} {{{}}}\r\n", b.len()).into_bytes(), b].concat(),
        None => format!("{name} NIL").into_bytes(),
    };
    let mut out: Vec<Vec<u8>> = vec![];
    for x in want {
        let u = x.to_uppercase();
        out.push(match u.as_str() {
            "UID" => format!("UID {}", i.uid).into_bytes(),
            "FLAGS" => format!("FLAGS {}", i.list()).into_bytes(),
            "INTERNALDATE" => format!("INTERNALDATE \"{}\"", i.when().format("%e-%b-%Y %H:%M:%S +0000")).into_bytes(),
            "RFC822.SIZE" => format!("RFC822.SIZE {}", i.size).into_bytes(),
            "ENVELOPE" => [b"ENVELOPE ".to_vec(), envelope(&raw[top.head.clone()])].concat(),
            "BODY" => [b"BODY ".to_vec(), structure(raw, &top, false)].concat(),
            "BODYSTRUCTURE" => [b"BODYSTRUCTURE ".to_vec(), structure(raw, &top, true)].concat(),
            "RFC822" => data("RFC822", Some(raw.to_vec())),
            "RFC822.HEADER" => data("RFC822.HEADER", section(raw, &top, "HEADER")),
            "RFC822.TEXT" => data("RFC822.TEXT", section(raw, &top, "TEXT")),
            _ if u.starts_with("BODY[") || u.starts_with("BODY.PEEK[") => {
                let (s, e) = (x.find('[').unwrap_or(0), x.rfind(']').unwrap_or(x.len()));
                let sec = x.get(s + 1..e).unwrap_or("");
                let mut b = section(raw, &top, sec);
                let mut name = format!("BODY[{}]", sec.to_uppercase());
                let cut = x.get(e + 1..).and_then(|p| p.strip_prefix('<')?.strip_suffix('>')).and_then(|p| { let (a, n) = p.split_once('.')?; Some((a.parse::<usize>().ok()?, n.parse::<usize>().ok()?)) });
                if let (Some((a, n)), Some(v)) = (cut, &mut b) {
                    *v = v[a.min(v.len())..a.saturating_add(n).min(v.len())].to_vec();
                    name += &format!("<{a}>");
                }
                data(&name, b)
            }
            _ => continue,
        });
    }
    [format!("* {n} FETCH (").into_bytes(), out.join(&b' '), b")\r\n".to_vec()].concat()
}

async fn session(app: S, mut w: Wire) -> anyhow::Result<()> {
    let mut me: Option<Value> = None;
    let mut open: Option<Folder> = None;
    let caps = |w: &Wire| {
        let first = if w.may_sign_in(&app) { "AUTH=PLAIN SASL-IR" } else { "LOGINDISABLED" };
        format!("IMAP4rev1 LITERAL+ {}{first} ID IDLE NAMESPACE CHILDREN UIDPLUS UNSELECT MOVE SPECIAL-USE", if w.tls { "" } else { "STARTTLS " })
    };
    w.idle = Duration::from_secs(60);
    let hello = caps(&w);
    w.say(format!("* OK [CAPABILITY {hello}] IMAP server ready")).await?;
    let mut errors = 0;
    loop {
        let mut t = command(&mut w, me.is_some()).await?;
        if t.len() < 2 {
            w.say("* BAD Unknown command").await?;
            errors += 1;
            if errors > 10 { return Ok(()) }
            continue;
        }
        let tag = t.remove(0).text();
        let mut cmd = t.remove(0).upper();
        let uid = cmd == "UID";
        if uid && !t.is_empty() { cmd = t.remove(0).upper() }
        macro_rules! ok { ($($a:tt)*) => { w.say(format!("{tag} OK {}", format!($($a)*))).await? } }
        macro_rules! no { ($($a:tt)*) => { w.say(format!("{tag} NO {}", format!($($a)*))).await? } }
        macro_rules! bad { () => { w.say(format!("{tag} BAD Command not understood")).await? } }
        let arg = |n: usize| t.get(n).map(|t| t.text()).unwrap_or_default();
        match cmd.as_str() {
            "CAPABILITY" => { let c = caps(&w); w.say(format!("* CAPABILITY {c}")).await?; ok!("Done"); continue }
            "NOOP" if me.is_none() => { ok!("Done"); continue }
            "ID" => { w.say("* ID (\"name\" \"IMAP server\")").await?; ok!("Done"); continue }
            "LOGOUT" => { w.say("* BYE Goodbye").await?; ok!("Done"); return Ok(()) }
            "STARTTLS" if !w.tls && me.is_none() => { ok!("Starting TLS"); w.start_tls().await?; continue }
            "LOGIN" | "AUTHENTICATE" if me.is_none() => {
                if !w.may_sign_in(&app) { no!("[PRIVACYREQUIRED] Encryption is required. Use port {} with SSL/TLS", app.cfg.imaps_port); continue }
                let login = if cmd == "LOGIN" { Some((arg(0), arg(1))) } else if arg(0).eq_ignore_ascii_case("PLAIN") {
                    let v = if t.len() > 1 { arg(1) } else { w.say("+ ").await?; w.text(4096).await? };
                    mail::plain(&v)
                } else { None };
                if let Some((u, p)) = login { me = mail::sign_in(&app, "imap", &u, &p, w.peer).await }
                if me.is_some() {
                    w.idle = Duration::from_secs(31 * 60);
                    let c = caps(&w);
                    ok!("[CAPABILITY {c}] Signed in");
                } else {
                    errors += 2;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    no!("[AUTHENTICATIONFAILED] Sign in failed");
                    if errors > 10 { return Ok(()) }
                }
                continue;
            }
            _ => {}
        }
        let Some(me) = &me else { no!("Please sign in first"); continue };
        let id = me.i("id");
        // A new password, a suspension or a deleted mailbox ends open connections.
        if !app.account_active(me.i("user_id")) || app.db.int("SELECT COUNT(*) FROM mailboxes WHERE id=? AND password=?", params![id, me.s("password")])? == 0 {
            w.say("* BYE This mailbox is no longer available").await?;
            return Ok(());
        }
        let exists = |n: &str| folders(&app, id).iter().any(|f| f == n);
        match cmd.as_str() {
            "NAMESPACE" => { w.say("* NAMESPACE ((\"\" \"/\")) NIL NIL").await?; ok!("Done") }
            "LIST" | "LSUB" => {
                // LIST (SPECIAL-USE) "" "*" RETURN (...)
                let from = if t.first() == Some(&Tok::Open) { t.iter().position(|x| *x == Tok::Close).map(|p| p + 1).unwrap_or(0) } else { 0 };
                let (base, pat) = (arg(from), if t.get(from + 1) == Some(&Tok::Open) { arg(from + 2) } else { arg(from + 1) });
                if pat.is_empty() { w.say("* LIST (\\Noselect) \"/\" \"\"").await? } else {
                    let only = t[..from].iter().any(|x| x.upper() == "SPECIAL-USE");
                    for f in folders(&app, id) {
                        let name = to_client(&f);
                        let attr = FIXED.iter().find(|x| x.1 == f).map(|x| x.2).unwrap_or("");
                        if matches(format!("{base}{pat}").as_bytes(), name.as_bytes()) && !(only && attr.is_empty()) {
                            let mut line = format!("* {cmd} ({attr}\\HasNoChildren) \"/\" ").into_bytes();
                            line.extend(quoted(name.as_bytes()));
                            line.extend(b"\r\n");
                            w.send(&line).await?;
                        }
                    }
                }
                ok!("Done")
            }
            "SUBSCRIBE" | "UNSUBSCRIBE" => ok!("Done"),
            "CREATE" => {
                let n = to_db(&arg(0));
                if n.is_empty() || n.len() > 200 || n.bytes().any(|b| b < 32 || b"*%\"\\".contains(&b)) { no!("[CANNOT] This folder name cannot be used") }
                else if exists(&n) { no!("[ALREADYEXISTS] This folder already exists") }
                else if app.db.int("SELECT COUNT(*) FROM mail_folders WHERE mailbox_id=?", [id])? >= 200 { no!("[LIMIT] A mailbox can have 200 folders") }
                else { app.db.exec("INSERT INTO mail_folders VALUES(?,?)", params![id, n])?; ok!("Created") }
            }
            "DELETE" | "RENAME" => {
                let n = to_db(&arg(0));
                if FIXED.iter().any(|f| f.1 == n) { no!("[CANNOT] This folder is always there") }
                else if !exists(&n) { no!("[NONEXISTENT] No such folder") }
                else if cmd == "DELETE" {
                    for m in app.db.rows("SELECT id,file FROM mail_messages WHERE mailbox_id=? AND folder=?", params![id, n])? { mail::remove(&app, me, &m) }
                    app.db.exec("DELETE FROM mail_folders WHERE mailbox_id=? AND name=?", params![id, n])?;
                    ok!("Deleted")
                } else {
                    let to = to_db(&arg(1));
                    if to.is_empty() || to.len() > 200 || exists(&to) { no!("[ALREADYEXISTS] Choose another name") } else {
                        app.db.exec("UPDATE mail_folders SET name=? WHERE mailbox_id=? AND name=?", params![to, id, n])?;
                        app.db.exec("UPDATE mail_messages SET folder=? WHERE mailbox_id=? AND folder=?", params![to, id, n])?;
                        ok!("Renamed")
                    }
                }
            }
            "STATUS" => {
                let n = to_db(&arg(0));
                if !exists(&n) { no!("[NONEXISTENT] No such folder"); continue }
                let items = load(&app, id, &n);
                let v: Vec<String> = t[1..].iter().map(|x| x.upper()).filter_map(|k| Some(format!("{k} {}", match k.as_str() {
                    "MESSAGES" => items.len() as i64, "RECENT" => 0, "UIDNEXT" => next_uid(&app), "UIDVALIDITY" => 1, "UNSEEN" => items.iter().filter(|i| !i.seen).count() as i64, _ => return None,
                }))).collect();
                let mut l = b"* STATUS ".to_vec();
                l.extend(quoted(to_client(&n).as_bytes()));
                l.extend(format!(" ({})\r\n", v.join(" ")).bytes());
                w.send(&l).await?;
                ok!("Done")
            }
            "SELECT" | "EXAMINE" => {
                open = None;
                let n = to_db(&arg(0));
                if !exists(&n) { no!("[NONEXISTENT] No such folder"); continue }
                let (items, ro) = (load(&app, id, &n), cmd == "EXAMINE");
                w.say("* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)").await?;
                w.say(format!("* OK [PERMANENTFLAGS ({})] Flags", if ro { "" } else { "\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*" })).await?;
                w.say(format!("* {} EXISTS\r\n* 0 RECENT", items.len())).await?;
                if let Some(u) = items.iter().position(|i| !i.seen) { w.say(format!("* OK [UNSEEN {}] First unread", u + 1)).await? }
                w.say(format!("* OK [UIDVALIDITY 1] Valid\r\n* OK [UIDNEXT {}] Next", next_uid(&app))).await?;
                open = Some(Folder { name: n, ro, items });
                ok!("[{}] Opened", if ro { "READ-ONLY" } else { "READ-WRITE" })
            }
            "APPEND" => {
                let n = to_db(&arg(0));
                if !exists(&n) { no!("[TRYCREATE] No such folder"); continue }
                let Some(Tok::Str(raw)) = t.last().filter(|_| t.len() > 1) else { bad!(); continue };
                let (mut seen, mut flags, mut date) = (false, vec![], None);
                let mid = &t[1..t.len() - 1];
                if let Some(e) = mid.iter().position(|x| *x == Tok::Close) { (seen, flags) = flags_in(&mid[1..e.max(1)]) }
                if let Some(Tok::Str(d)) = mid.last() { date = chrono::DateTime::parse_from_str(String::from_utf8_lossy(d).trim(), "%d-%b-%Y %H:%M:%S %z").ok() }
                match mail::store(&app, me, &n, "", raw, seen) {
                    Ok(new) => {
                        app.db.exec("UPDATE mail_messages SET flags=?1,created_at=COALESCE(?2,created_at) WHERE id=?3", params![flags.join(" "), date.map(|d| d.to_utc().format("%Y-%m-%d %H:%M:%S").to_string()), new])?;
                        if let Some(o) = open.as_mut().filter(|o| o.name == n) { sync(&app, &mut w, me, o).await? }
                        ok!("[APPENDUID 1 {new}] Saved")
                    }
                    Err(_) => no!("[OVERQUOTA] The mailbox is full"),
                }
            }
            "NOOP" | "CHECK" => { if let Some(o) = &mut open { sync(&app, &mut w, me, o).await? } ok!("Done") }
            "IDLE" => {
                w.say("+ Waiting").await?;
                let t0 = Instant::now();
                while !w.waiting(Duration::from_secs(4)).await? {
                    if t0.elapsed() > Duration::from_secs(31 * 60) || !app.account_active(me.i("user_id")) { w.say("* BYE Idle for too long").await?; return Ok(()) }
                    if let Some(o) = &mut open { sync(&app, &mut w, me, o).await? }
                }
                let l = w.text(1024).await?;
                if l.trim().eq_ignore_ascii_case("DONE") { ok!("Done") } else { bad!() }
            }
            "UNSELECT" | "CLOSE" | "EXPUNGE" | "SEARCH" | "FETCH" | "STORE" | "COPY" | "MOVE" => {
                let Some(mut o) = open.take() else { w.say(format!("{tag} BAD Open a folder first")).await?; continue };
                let (max_n, max_uid) = (o.items.len() as i64, o.items.last().map(|i| i.uid).unwrap_or(0));
                let set = arg(0);
                let chosen: Vec<usize> = (0..o.items.len()).filter(|i| if uid { in_set(&set, o.items[*i].uid, max_uid) } else { in_set(&set, *i as i64 + 1, max_n) }).collect();
                match cmd.as_str() {
                    "UNSELECT" => { ok!("Closed"); continue }
                    "CLOSE" | "EXPUNGE" => {
                        if o.ro && cmd == "EXPUNGE" { no!("This folder is read-only") } else {
                            if !o.ro {
                                for i in load(&app, id, &o.name).iter().filter(|i| i.has("\\Deleted") && !(uid && !in_set(&set, i.uid, max_uid))) {
                                    mail::remove(&app, me, &serde_json::json!({"id": i.uid, "file": i.file}));
                                }
                            }
                            if cmd == "CLOSE" { ok!("Closed"); continue }
                            sync(&app, &mut w, me, &mut o).await?;
                            ok!("Done")
                        }
                    }
                    "SEARCH" => {
                        let dir = mail::folder(&app, me);
                        let keys: Vec<Tok> = if arg(0).eq_ignore_ascii_case("RETURN") { t.iter().skip_while(|x| **x != Tok::Close).skip(1).cloned().collect() } else { t.clone() };
                        let mut hits = vec![];
                        let mut fine = !keys.is_empty();
                        'all: for (n, i) in o.items.iter().enumerate() {
                            let mut m = Probe { item: i, n: n as i64 + 1, max_n, max_uid, raw: None, dir: &dir };
                            let (mut at, mut good) = (0, true);
                            while at < keys.len() {
                                match search(&keys, &mut at, &mut m) { Ok(x) => good &= x, Err(_) => { fine = false; break 'all } }
                            }
                            if good { hits.push(if uid { i.uid } else { n as i64 + 1 }.to_string()) }
                        }
                        if fine {
                            w.say(format!("* SEARCH{}{}", if hits.is_empty() { "" } else { " " }, hits.join(" "))).await?;
                            ok!("Done")
                        } else { bad!() }
                    }
                    "STORE" => {
                        if o.ro { no!("This folder is read-only") } else if !is_set(&set) || t.len() < 3 { bad!() } else {
                            let op = arg(1).to_uppercase();
                            let quiet = op.ends_with(".SILENT");
                            let (seen, flags) = flags_in(&t[2..]);
                            for n in chosen {
                                let i = &mut o.items[n];
                                let mut now: Vec<String> = i.flags.split_whitespace().map(|s| s.into()).collect();
                                match op.as_bytes().first() {
                                    Some(b'+') => { i.seen |= seen; for f in &flags { if !now.iter().any(|x| x.eq_ignore_ascii_case(f)) { now.push(f.clone()) } } }
                                    Some(b'-') => { i.seen &= !seen; now.retain(|x| !flags.iter().any(|f| f.eq_ignore_ascii_case(x))) }
                                    _ => { i.seen = seen; now = flags.clone() }
                                }
                                i.flags = now.join(" ");
                                app.db.exec("UPDATE mail_messages SET seen=?,flags=? WHERE id=?", params![i.seen, i.flags, i.uid])?;
                                if !quiet { w.say(format!("* {} FETCH ({}FLAGS {})", n + 1, if uid { format!("UID {} ", i.uid) } else { String::new() }, i.list())).await? }
                            }
                            ok!("Done")
                        }
                    }
                    "COPY" | "MOVE" => {
                        let (to, moving) = (to_db(&arg(1)), cmd == "MOVE");
                        if moving && o.ro { no!("This folder is read-only") } else if !exists(&to) { no!("[TRYCREATE] No such folder") } else {
                            let (mut from, mut made, mut failed) = (vec![], vec![], false);
                            for n in chosen {
                                match place(&app, me, &o.items[n], &to, moving) {
                                    Ok(new) => { from.push(o.items[n].uid.to_string()); made.push(new.to_string()) }
                                    Err(_) => { failed = true; break }
                                }
                            }
                            let code = if from.is_empty() { String::new() } else { format!("[COPYUID 1 {} {}] ", from.join(","), made.join(",")) };
                            if moving {
                                if !code.is_empty() { w.say(format!("* OK {code}Moved")).await? }
                                sync(&app, &mut w, me, &mut o).await?;
                            }
                            if failed { no!("[OVERQUOTA] Not everything could be copied") } else if moving { ok!("Moved") } else { ok!("{code}Copied") }
                        }
                    }
                    _ => {
                        let mut want: Vec<String> = t[1.min(t.len())..].iter().filter(|x| !matches!(x, Tok::Open | Tok::Close)).map(|x| x.text()).collect();
                        if !is_set(&set) || want.is_empty() { bad!() } else {
                            let some = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
                            match want[0].to_uppercase().as_str() {
                                "ALL" => want = some(&["FLAGS", "INTERNALDATE", "RFC822.SIZE", "ENVELOPE"]),
                                "FAST" => want = some(&["FLAGS", "INTERNALDATE", "RFC822.SIZE"]),
                                "FULL" => want = some(&["FLAGS", "INTERNALDATE", "RFC822.SIZE", "ENVELOPE", "BODY"]),
                                _ => {}
                            }
                            if uid && !want.iter().any(|x| x.eq_ignore_ascii_case("UID")) { want.insert(0, "UID".into()) }
                            let dir = mail::folder(&app, me);
                            let up: Vec<String> = want.iter().map(|x| x.to_uppercase()).collect();
                            let reads = up.iter().any(|x| x.starts_with("BODY[") || x == "RFC822" || x == "RFC822.TEXT");
                            let needs = up.iter().any(|x| x.starts_with("BODY") || x == "ENVELOPE" || (x.starts_with("RFC822") && x != "RFC822.SIZE"));
                            for n in chosen {
                                let mut now = want.clone();
                                if reads && !o.ro && !o.items[n].seen {
                                    o.items[n].seen = true;
                                    app.db.exec("UPDATE mail_messages SET seen=1 WHERE id=?", [o.items[n].uid])?;
                                    if !up.iter().any(|x| x == "FLAGS") { now.push("FLAGS".into()) }
                                }
                                let raw = if needs { std::fs::read(dir.join(&o.items[n].file)).unwrap_or_default() } else { vec![] };
                                let out = fetch(n + 1, &o.items[n], &now, &raw);
                                w.send(&out).await?;
                            }
                            ok!("Done")
                        }
                    }
                }
                open = Some(o);
            }
            _ => bad!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MSG: &[u8] = b"From: A <a@x.co>\r\nSubject: Hi\r\n there\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\nintro\r\n--b1\r\nContent-Type: multipart/alternative; boundary=b2\r\n\r\n--b2\r\nContent-Type: text/plain\r\n\r\nplain\r\n--b2\r\nContent-Type: text/html\r\n\r\n<p>x</p>\r\n--b2--\r\n--b1\r\nContent-Type: message/rfc822\r\n\r\nSubject: Inner\r\n\r\ninner body\r\n--b1--\r\n";
    #[test]
    fn sections() {
        let p = parse(MSG, 0..MSG.len(), 0, &mut 500);
        let s = |x: &str| section(MSG, &p, x).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(s("1.1").as_deref(), Some("plain"));
        assert_eq!(s("1.2").as_deref(), Some("<p>x</p>"));
        assert_eq!(s("1.2.MIME").as_deref(), Some("Content-Type: text/html\r\n\r\n"));
        assert_eq!(s("2.HEADER").as_deref(), Some("Subject: Inner\r\n\r\n"));
        assert_eq!(s("2.1").as_deref(), Some("inner body"));
        assert_eq!(s("2.TEXT").as_deref(), Some("inner body"));
        assert_eq!(s("3"), None);
        assert_eq!(s("0"), None);
        assert_eq!(s("HEADER.FIELDS (SUBJECT)").as_deref(), Some("Subject: Hi\r\n there\r\n\r\n"));
        let b = String::from_utf8(structure(MSG, &p, false)).unwrap();
        assert!(b.starts_with("(((\"text\" \"plain\"") || b.starts_with("((\"text\" \"plain\" NIL NIL NIL \"7bit\" 5 0)(\"text\" \"html\""), "{b}");
        assert!(b.ends_with("\"mixed\")"), "{b}");
        let single = b"Subject: x\r\n\r\nhello";
        let p = parse(single, 0..single.len(), 0, &mut 500);
        assert_eq!(section(single, &p, "1").as_deref(), Some(&b"hello"[..]));
    }
    #[test]
    fn grammar() {
        let mut v = vec![];
        split(br#"1:* (UID BODY.PEEK[HEADER.FIELDS (From To)]<0.10> "a \"b\"")"#, &mut v);
        assert_eq!(v.iter().map(|t| t.text()).collect::<Vec<_>>(), ["1:*", "", "UID", "BODY.PEEK[HEADER.FIELDS (From To)]<0.10>", "a \"b\"", ""]);
        assert!(in_set("2:4,9", 3, 9) && in_set("5:*", 7, 9) && in_set("20:*", 9, 9) && !in_set("2:4", 5, 9));
        assert_eq!(literal(b"a APPEND x {12+}"), Some((11, 12, true)));
        assert!(matches(b"*", b"a/b") && !matches(b"%", b"a/b") && matches(b"in%", b"INBOX"));
        assert_eq!(readable("&DgcOMg4Z-"), "\u{e07}\u{e32}\u{e19}");
        assert_eq!(readable("a&-b"), "a&b");
    }
}
