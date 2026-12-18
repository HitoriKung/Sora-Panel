//! Reads backups made by Plesk and DirectAdmin. The file is streamed, once to look and once to unpack,
//! so nothing is spread over the disk. Everything inside comes from strangers: names, sizes and hashes
//! are checked again where they are used.
use anyhow::{anyhow, bail, Result};
use std::{cell::Cell, collections::{BTreeMap, HashMap}, io::{BufRead, BufReader, Cursor, Read, Write}, path::Path, rc::Rc};

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Pw { #[default] None, Plain(String), Hash(String) }
#[derive(Debug, Default, Clone)]
pub struct Acct {
    pub name: String, pub person: String, pub email: String, pub reseller: bool, pub parent: String, pub pw: Pw, pub suspended: bool,
    pub sites: Vec<Site>, pub dbs: Vec<Dbase>, pub crons: Vec<(String, String)>, pub notes: Vec<String>,
}
#[derive(Debug, Default, Clone)]
pub struct Site {
    pub name: String, pub kind: &'static str, pub parent: String,
    /// Folder visitors see, counted from the home of the account on this server.
    pub docroot: String,
    /// The same folder on the old server, for settings files that name it.
    pub old_root: String,
    /// First folder of the document root in a Plesk subscription.
    top: String, www: String,
    pub php: String, pub dns: Vec<Rec>, pub boxes: Vec<Mbox>, pub forwards: Vec<(String, String)>, pub cert: Option<(String, String)>, pub files: u64, pub bytes: u64,
}
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Rec { pub name: String, pub kind: String, pub value: String, pub ttl: i64, pub prio: i64 }
#[derive(Debug, Default, Clone)]
pub struct Mbox { pub local: String, pub pw: Pw, pub quota: u64, pub mails: u64, pub bytes: u64 }
#[derive(Debug, Default, Clone)]
pub struct Dbase { pub name: String, pub size: u64, pub users: Vec<(String, Pw)> }

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum From { DirectAdmin, Plesk }
pub struct Look { pub from: From, pub accts: Vec<Acct>, parts: HashMap<String, Part>, loose: Vec<(String, String, Part)> }
/// One archive inside a Plesk backup and what it belongs to.
#[derive(Debug, Clone)]
struct Part { acct: usize, site: usize, kind: Holds, offset: String }
#[derive(Debug, Clone, PartialEq)]
enum Holds { Space, Root, Dump(usize), Mail(Option<usize>) }

/// Where one entry of the backup goes.
#[derive(Debug, PartialEq)]
pub enum Goes {
    File { acct: usize, site: usize, to: String },
    Dump { acct: usize, db: usize },
    Mail { acct: usize, site: usize, local: String, folder: String, seen: bool, at: i64 },
    No,
}

// ---- Streams ----
/// Counts what comes out of a packed file, so a small file cannot unpack forever.
struct Meter<R> { r: R, left: Rc<Cell<u64>> }
impl<R: Read> Read for Meter<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(b)?;
        if n as u64 > self.left.get() { return Err(std::io::Error::other("The file unpacks to far more than it should")) }
        self.left.set(self.left.get() - n as u64);
        Ok(n)
    }
}
type Stream<'a> = Box<dyn BufRead + 'a>;
/// The first bytes of a stream, and the stream with them still in it.
fn peek<'a>(mut r: impl Read + 'a, n: usize) -> Result<(Vec<u8>, Stream<'a>)> {
    let mut head = vec![];
    r.by_ref().take(n as u64).read_to_end(&mut head)?;
    Ok((head.clone(), Box::new(BufReader::with_capacity(1 << 16, Cursor::new(head).chain(r)))))
}
/// Undo gzip or zstd. Also says whether a tar archive comes out.
fn open<'a>(r: impl Read + 'a, left: &Rc<Cell<u64>>) -> Result<(bool, Stream<'a>)> {
    let (head, r) = peek(r, 16)?;
    let plain: Box<dyn Read + 'a> = if head.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::bufread::MultiGzDecoder::new(r))
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let mut d = zstd::stream::read::Decoder::with_buffer(r)?;
        d.window_log_max(27)?;
        Box::new(d)
    } else if head.starts_with(b"Salted__") {
        bail!("This backup is protected with a password. Create one without a password and try again.")
    } else if head.starts_with(b"PK\x03\x04") {
        bail!("This is a .zip file. Import it on the Backups page instead.")
    } else {
        Box::new(r)
    };
    let (head, r) = peek(Meter { r: plain, left: left.clone() }, 512)?;
    Ok((head.get(257..262) == Some(b"ustar"), r))
}

pub struct Item { pub path: String, pub dir: bool, pub size: u64, pub mode: u32, pub at: i64, pub link: Option<(bool, String)> }
fn tidy(p: &str) -> String { p.split('/').filter(|c| !c.is_empty() && *c != ".").collect::<Vec<_>>().join("/") }
fn packed(p: &str) -> bool { let p = p.to_lowercase(); [".tar", ".tgz", ".tar.gz", ".tzst", ".tar.zst", ".gz", ".zst"].iter().any(|e| p.ends_with(e)) }
/// Go through a tar archive, entry by entry.
fn each(r: Stream<'_>, f: &mut dyn FnMut(&Item, &mut dyn Read) -> Result<()>) -> Result<()> {
    let mut tar = tar::Archive::new(r);
    let mut n = 0u64;
    for e in tar.entries()? {
        let mut e = e.map_err(damaged)?;
        n += 1;
        if n > 5_000_000 { bail!("This file holds too many files") }
        let kind = e.header().entry_type();
        let link = (kind.is_symlink() || kind.is_hard_link()).then(|| (kind.is_symlink(), e.link_name_bytes().map(|l| String::from_utf8_lossy(&l).into_owned()).unwrap_or_default()));
        if !(kind.is_file() || kind.is_dir() || kind.is_gnu_sparse() || kind.is_contiguous() || link.is_some()) { continue }
        let i = Item { path: tidy(&String::from_utf8_lossy(&e.path_bytes())), dir: kind.is_dir(), size: e.size(), mode: e.header().mode().unwrap_or(0o644), at: e.header().mtime().unwrap_or(0) as i64, link };
        if i.path.is_empty() { continue }
        f(&i, &mut e)?;
    }
    Ok(())
}
fn damaged(e: std::io::Error) -> anyhow::Error {
    let t = e.to_string();
    if t.contains("far more than") { anyhow!(t) } else { anyhow!("This backup is incomplete or damaged") }
}
fn start(file: std::fs::File) -> Result<(Rc<Cell<u64>>, Stream<'static>)> {
    let left = Rc::new(Cell::new(file.metadata()?.len().saturating_mul(100).saturating_add(4 << 30)));
    let (tar, r) = open(file, &left)?;
    if !tar { bail!("This is not a backup of Plesk or DirectAdmin") }
    Ok((left, r))
}
fn home_pack(p: &str) -> bool { p.starts_with("backup/home.tar") }

/// Look through the whole file without writing anything.
pub fn look(path: &Path) -> Result<Look> {
    let (mut texts, mut seen) = (BTreeMap::<String, Vec<u8>>::new(), Tally::default());
    let (mut held, mut xml) = (0u64, false);
    let (left, r) = start(std::fs::File::open(path)?)?;
    let mut note = |i: &Item, r: &mut dyn Read, texts: &mut BTreeMap<String, Vec<u8>>| -> Result<()> {
        if i.dir || i.link.is_some() { return Ok(()) }
        let is_xml = i.path.ends_with(".xml") && i.path.matches('/').count() < 10 && !i.path.contains("public_html/");
        let small = i.path.starts_with("backup/") && !i.path.ends_with(".sql") && !packed(&i.path) && !i.path.contains("/email/data/");
        if (is_xml && i.size <= 64 << 20) || (small && i.size <= 4 << 20) {
            held += i.size;
            if held > 192 << 20 { bail!("The description inside this backup is too large") }
            let mut b = vec![];
            r.read_to_end(&mut b).map_err(damaged)?;
            if is_xml && b.windows(14).any(|w| w == b"migration-dump") { xml = true }
            texts.insert(i.path.clone(), b);
        } else { seen.add(i); }
        Ok(())
    };
    each(r, &mut |i, r| {
        if home_pack(&i.path) && !i.dir {
            let (tar, inner) = open(r, &left)?;
            if tar { each(inner, &mut |i, r| note(i, r, &mut texts))? }
            return Ok(());
        }
        note(i, r, &mut texts)
    })?;
    if texts.contains_key("backup/user.conf") { return Ok(directadmin(&texts, &seen)) }
    if !xml { bail!("This is not a backup of Plesk or DirectAdmin") }
    let mut l = plesk(&texts)?;
    // The second round opens the archives inside and counts.
    let mut sums: Vec<(usize, usize, u64, u64)> = vec![];
    let mut boxes = HashMap::<(usize, usize, String), (u64, u64)>::new();
    let mut dumps = HashMap::<(usize, usize), u64>::new();
    walk(path, &l, &mut |g, i, _| {
        match g {
            Goes::File { acct, site, .. } if !i.dir => match sums.iter_mut().find(|s| s.0 == acct && s.1 == site) { Some(s) => { s.2 += 1; s.3 += i.size } None => sums.push((acct, site, 1, i.size)) },
            Goes::Mail { acct, site, local, .. } => { let b = boxes.entry((acct, site, local)).or_default(); b.0 += 1; b.1 += i.size }
            Goes::Dump { acct, db } => *dumps.entry((acct, db)).or_default() += i.size,
            _ => {}
        }
        Ok(())
    })?;
    for (a, s, n, b) in sums { let s = &mut l.accts[a].sites[s]; s.files = n; s.bytes = b }
    for ((a, s, local), (n, b)) in boxes { if let Some(m) = l.accts[a].sites[s].boxes.iter_mut().find(|m| m.local == local) { m.mails = n; m.bytes = b } }
    for ((a, d), n) in dumps { l.accts[a].dbs[d].size = n }
    Ok(l)
}
/// Go through the file and tell for each entry where it belongs.
pub fn walk(path: &Path, l: &Look, f: &mut dyn FnMut(Goes, &Item, &mut dyn Read) -> Result<()>) -> Result<()> {
    let (left, r) = start(std::fs::File::open(path)?)?;
    each(r, &mut |i, r| {
        if l.from == From::DirectAdmin {
            if home_pack(&i.path) && !i.dir {
                let (tar, inner) = open(r, &left)?;
                return if tar { each(inner, &mut |i, r| f(l.da_goes(i), i, r)) } else { Ok(()) };
            }
            let g = l.da_goes(i);
            if matches!(g, Goes::Dump { .. }) && packed(&i.path) { let (_, mut inner) = open(r, &left)?; return f(g, i, &mut inner) }
            return f(g, i, r);
        }
        if i.dir || i.link.is_some() { return Ok(()) }
        let Some(p) = l.part_of(&i.path) else { return Ok(()) };
        let (tar, mut inner) = open(r, &left)?;
        if !tar { return if matches!(p.kind, Holds::Dump(_)) { f(l.plesk_goes(p, i), i, &mut inner) } else { Ok(()) } }
        each(inner, &mut |i, r| {
            let g = l.plesk_goes(p, i);
            if matches!(g, Goes::Dump { .. }) && packed(&i.path) { let (_, mut inner) = open(r, &left)?; return f(g, i, &mut inner) }
            f(g, i, r)
        })
    })
}

/// "Maildir/.Sent/cur/1700000000.x:2,S": what comes before, the folder, read or not, and the time.
fn letter(p: &str, at: i64) -> Option<(Vec<String>, String, bool, i64)> {
    let mut c: Vec<&str> = p.split('/').collect();
    let file = c.pop()?;
    if !matches!(c.pop()?, "cur" | "new") { return None }
    let mut folder = "inbox".to_string();
    if c.last().is_some_and(|l| l.len() > 1 && l.starts_with('.')) {
        let name = c.pop()?[1..].trim_start_matches("INBOX.").replace('.', "/");
        folder = match name.to_lowercase().as_str() {
            "sent" | "sent items" | "sent messages" | "sent-mail" => "sent".into(), "drafts" => "drafts".into(), "trash" | "deleted items" | "deleted messages" => "trash".into(),
            "junk" | "spam" | "junk e-mail" | "junk email" => "junk".into(), "inbox" => "inbox".into(), _ => name,
        };
        if folder.len() > 200 || folder.bytes().any(|b| b < 32 || b"*%\"\\".contains(&b)) { folder = "inbox".into() }
    }
    if c.last() == Some(&"Maildir") { c.pop(); }
    let t = file.split('.').next().and_then(|t| t.parse::<i64>().ok()).filter(|t| (600_000_000..4_000_000_000).contains(t)).unwrap_or(at);
    let flags = file.rsplit_once(":2,").or(file.rsplit_once(";2,")).map(|x| x.1).unwrap_or("");
    Some((c.into_iter().map(String::from).collect(), folder, flags.contains('S'), t))
}

// ---- DirectAdmin ----
#[derive(Default)]
struct Tally { web: HashMap<String, (u64, u64)>, mail: HashMap<(String, String), (u64, u64)>, sql: Vec<(String, u64)> }
impl Tally {
    fn add(&mut self, i: &Item) {
        if let Some((d, _)) = da_file(&i.path) { let w = self.web.entry(d.into()).or_default(); w.0 += 1; w.1 += i.size }
        else if let Some((d, l, _, _, _)) = da_mail(&i.path, i.at) { let w = self.mail.entry((d, l)).or_default(); w.0 += 1; w.1 += i.size }
        else if let Some(n) = da_dump(&i.path) { self.sql.push((n.into(), i.size)) }
    }
}
/// Files of a domain that visitors or its programs need.
fn da_file(p: &str) -> Option<(&str, &str)> {
    let (d, rest) = p.strip_prefix("domains/")?.split_once('/')?;
    (!matches!(rest.split('/').next(), Some("logs" | "stats" | ".htpasswd"))).then_some((d, rest))
}
fn da_dump(p: &str) -> Option<&str> {
    let n = p.strip_prefix("backup/").filter(|n| !n.contains('/'))?;
    n.strip_suffix(".sql").or(n.strip_suffix(".sql.gz")).or(n.strip_suffix(".sql.zst"))
}
fn da_mail(p: &str, at: i64) -> Option<(String, String, String, bool, i64)> {
    let (d, rest) = match p.strip_prefix("imap/") {
        Some(r) => r.split_once('/')?,
        None => { let (d, r) = p.strip_prefix("backup/")?.split_once('/')?; (d, r.strip_prefix("email/data/imap/")?) }
    };
    let (pre, folder, seen, at) = letter(rest, at)?;
    (pre.len() == 1).then(|| (d.to_lowercase(), pre[0].to_lowercase(), folder, seen, at))
}
fn conf(t: &str) -> HashMap<String, String> { t.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect() }
fn unescape(s: &str) -> String { percent_encoding::percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned() }
fn hash_or_none(h: &str) -> Pw { if h.starts_with('$') { Pw::Hash(h.into()) } else { Pw::None } }

fn directadmin(texts: &BTreeMap<String, Vec<u8>>, seen: &Tally) -> Look {
    let text = |p: &str| texts.get(p).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let u = conf(&text("backup/user.conf"));
    let get = |k: &str| u.get(k).cloned().unwrap_or_default();
    let user = get("username");
    let shadow = [".shadow", "shadow"].iter().map(|f| text(&format!("backup/{f}"))).find(|t| !t.is_empty()).unwrap_or_default();
    let mut a = Acct {
        name: user.clone(), person: get("name"), email: if get("email").is_empty() { text("backup/user.email").trim().to_string() } else { get("email") },
        reseller: matches!(get("usertype").as_str(), "reseller" | "admin"), parent: get("creator"), suspended: get("suspended") == "yes",
        pw: shadow.trim().split(':').find(|p| p.starts_with('$')).map(hash_or_none).unwrap_or_default(), ..Default::default()
    };
    let mut names: Vec<String> = texts.keys().filter_map(|k| k.strip_prefix("backup/")?.split_once('/').filter(|(d, f)| d.contains('.') && *f == "domain.conf").map(|x| x.0.to_string())).collect();
    // Very old backups name the domains only by their folders.
    for d in seen.web.keys() { if !names.contains(d) && d.contains('.') { names.push(d.clone()) } }
    names.sort();
    names.sort_by_key(|n| *n != get("domain"));
    for d in names {
        let file = |f: &str| text(&format!("backup/{d}/{f}"));
        let name = d.to_lowercase();
        let (files, bytes) = seen.web.get(&d).copied().unwrap_or_default();
        let mut s = Site { name: name.clone(), kind: "domain", docroot: format!("domains/{name}/public_html"), old_root: format!("/home/{user}/domains/{d}/public_html"), files, bytes, dns: zone(&file(&format!("{d}.db")), &name), ..Default::default() };
        let quota: HashMap<String, u64> = file("email/quota").lines().filter_map(|l| { let (u, q) = l.split_once(':')?; Some((u.trim().to_lowercase(), q.trim().parse().ok()?)) }).collect();
        for l in file("email/passwd").lines() {
            let mut p = l.split(':');
            let local = p.next().unwrap_or("").trim().to_lowercase();
            if local.is_empty() { continue }
            let (mails, bytes) = seen.mail.get(&(name.clone(), local.clone())).copied().unwrap_or_default();
            s.boxes.push(Mbox { pw: hash_or_none(p.next().unwrap_or("")), quota: quota.get(&local).copied().unwrap_or(0), mails, bytes, local });
        }
        // The mail of the account itself has no entry of its own.
        if let Some((n, b)) = seen.mail.get(&(name.clone(), user.clone())) { if !s.boxes.iter().any(|m| m.local == user) { s.boxes.push(Mbox { local: user.clone(), pw: a.pw.clone(), mails: *n, bytes: *b, ..Default::default() }) } }
        for l in file("email/aliases").lines() {
            let Some((l, to)) = l.split_once(':') else { continue };
            let l = l.trim().to_lowercase();
            for to in to.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty() && *t != user && *t != l && !t.starts_with([':', '|', '/', '"'])) {
                s.forwards.push((l.clone(), if to.contains('@') { to } else { format!("{to}@{name}") }));
            }
        }
        let (c, k) = (file("domain.cert"), file("domain.key"));
        if c.contains("BEGIN CERTIFICATE") && k.contains("PRIVATE KEY") { s.cert = Some((format!("{}\n{}", c.trim(), file("domain.cacert").trim()), k)) }
        a.sites.push(s);
        let places: HashMap<String, String> = file("subdomain.docroot.override").lines().filter_map(|l| { let (k, v) = l.split_once('=')?; Some((k.trim().to_lowercase(), unescape(v))) }).collect();
        for sub in file("subdomain.list").lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()) {
            let own = places.get(&sub).and_then(|v| v.split('&').find_map(|p| p.strip_prefix("public_html=")).map(|p| tidy(p.trim_start_matches(&format!("/home/{user}")).trim_start_matches('/')))).filter(|p| p.starts_with("domains/"));
            let root = own.unwrap_or_else(|| format!("domains/{name}/public_html/{sub}"));
            a.sites.push(Site { name: format!("{sub}.{name}"), kind: "subdomain", parent: name.clone(), old_root: format!("/home/{user}/{root}"), docroot: root, ..Default::default() });
        }
        for l in file("domain.pointers").lines().chain(file("pointers").lines()) {
            let p = l.split(['=', ' ']).next().unwrap_or("").trim().to_lowercase();
            if p.contains('.') { a.sites.push(Site { name: p, kind: "alias", parent: name.clone(), ..Default::default() }) }
        }
    }
    for (n, size) in &seen.sql {
        let mut users = vec![];
        for l in text(&format!("backup/{n}.conf")).lines() {
            let Some((who, rest)) = l.split_once('=') else { continue };
            if matches!(who, "accesshosts" | "db_collation") { continue }
            if let Some(p) = rest.split('&').find_map(|p| p.strip_prefix("passwd=")) { users.push((who.trim().to_string(), native(&unescape(p)))) }
        }
        a.dbs.push(Dbase { name: n.clone(), size: *size, users });
    }
    for l in text("backup/crontab.conf").lines() {
        let l = match l.split_once('=') { Some((n, r)) if n.trim().parse::<u32>().is_ok() => r, _ => l }.trim();
        if l.starts_with('#') { continue }
        let f: Vec<&str> = l.splitn(6, char::is_whitespace).collect();
        if f.len() == 6 && f[0].starts_with(|c: char| c.is_ascii_digit() || c == '*') { a.crons.push((f[..5].join(" "), f[5].trim().to_string())) }
    }
    Look { from: From::DirectAdmin, accts: vec![a], parts: HashMap::new(), loose: vec![] }
}
/// The scrambled form MySQL and MariaDB share. Others cannot be taken over.
fn native(h: &str) -> Pw { if h.len() == 41 && h.starts_with('*') && h[1..].bytes().all(|b| b.is_ascii_hexdigit()) { Pw::Hash(h.to_uppercase()) } else { Pw::None } }

// ---- Plesk ----
#[derive(Default, Debug)]
struct Node { name: String, attrs: Vec<(String, String)>, text: String, kids: Vec<Node> }
impl Node {
    fn attr(&self, k: &str) -> &str { self.attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str()).unwrap_or("") }
    fn at(&self, path: &str) -> Option<&Node> { path.split('/').try_fold(self, |n, p| n.kids.iter().find(|k| k.name == p)) }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a { self.kids.iter().filter(move |k| k.name == name) }
    fn under<'a>(&'a self, path: &str, name: &'a str) -> Vec<&'a Node> { self.at(path).map(|n| n.all(name).collect()).unwrap_or_default() }
    /// The first descendant that fits, without looking into nodes called `not`.
    fn find<T>(&self, not: &str, f: &impl Fn(&Node) -> Option<T>) -> Option<T> { f(self).or_else(|| self.kids.iter().filter(|k| k.name != not).find_map(|k| k.find(not, f))) }
}
fn tree(b: &[u8]) -> Result<Node> {
    use quick_xml::events::{BytesStart, Event};
    let mut r = quick_xml::Reader::from_reader(b);
    let mut stack = vec![Node::default()];
    let mut count = 0;
    let make = |e: &BytesStart| Node {
        name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
        attrs: e.attributes().flatten().map(|a| (String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(), { let v = String::from_utf8_lossy(&a.value).into_owned(); quick_xml::escape::unescape(&v).map(|v| v.into_owned()).unwrap_or(v) })).collect(),
        ..Default::default()
    };
    loop {
        match r.read_event().map_err(|_| anyhow!("The description inside this backup cannot be read"))? {
            Event::Start(e) => { count += 1; if stack.len() > 100 || count > 3_000_000 { bail!("The description inside this backup cannot be read") } stack.push(make(&e)) }
            Event::Empty(e) => { let n = make(&e); if let Some(t) = stack.last_mut() { t.kids.push(n) } }
            Event::End(_) => { if stack.len() > 1 { let n = stack.pop().unwrap(); stack.last_mut().unwrap().kids.push(n) } }
            Event::Text(t) => { if let Some(n) = stack.last_mut() { n.text += &String::from_utf8_lossy(&t) } }
            Event::CData(t) => { if let Some(n) = stack.last_mut() { n.text += &String::from_utf8_lossy(&t) } }
            Event::GeneralRef(e) => { if let Some(n) = stack.last_mut() { let s = format!("&{};", String::from_utf8_lossy(&e)); n.text += &quick_xml::escape::unescape(&s).map(|v| v.into_owned()).unwrap_or_default() } }
            Event::Eof => break,
            _ => {}
        }
    }
    while stack.len() > 1 { let n = stack.pop().unwrap(); stack.last_mut().unwrap().kids.push(n) }
    Ok(stack.pop().unwrap())
}
fn secret(n: Option<&Node>) -> Pw {
    use base64::Engine;
    let Some(n) = n else { return Pw::None };
    let mut t = n.text.trim().to_string();
    if n.attr("encoding") == "base64" { t = base64::engine::general_purpose::STANDARD.decode(&t).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default() }
    match n.attr("type") {
        // Newer versions encrypt with a key that stays on the old server.
        _ if t.is_empty() || t.starts_with("$AES") => Pw::None,
        "plain" => Pw::Plain(t),
        _ if t.starts_with('$') => Pw::Hash(t),
        _ if t.starts_with('*') => native(&t),
        _ => Pw::None,
    }
}
const PRIVATE: &[&str] = &["logs", "error_docs", "statistics", "conf", "bin", "dev", "etc", "lib", "lib64", "tmp", "usr", "var", "web_users", "anon_ftp", "pd", "cgi-bin", "plesk-stat", "chroot", "run", "proc", "sbin"];
struct Reader { l: Look, dir: String, space: String }

/// Every description in the file is read; the one that tells most about a domain counts.
fn plesk(texts: &BTreeMap<String, Vec<u8>>) -> Result<Look> {
    let mut files: Vec<&String> = texts.keys().filter(|k| k.ends_with(".xml")).collect();
    files.sort_by_key(|k| (k.matches('/').count(), std::cmp::Reverse(texts[*k].len())));
    let mut r = Reader { l: Look { from: From::Plesk, accts: vec![], parts: HashMap::new(), loose: vec![] }, dir: String::new(), space: String::new() };
    for f in files {
        if !texts[f].windows(14).any(|w| w == b"migration-dump") { continue }
        let t = tree(&texts[f])?;
        r.dir = f.rsplit_once('/').map(|d| d.0.to_string()).unwrap_or_default();
        r.visit(&t, None, "");
    }
    r.l.accts.retain(|a| !a.name.is_empty());
    if r.l.accts.iter().all(|a| a.sites.is_empty() && !a.reseller) { bail!("No websites were found in this backup") }
    Ok(r.l)
}
impl Reader {
    fn account(&mut self, n: &Node, reseller: bool, parent: &str) -> usize {
        let name = n.attr("name").to_string();
        if let Some(i) = self.l.accts.iter().position(|a| a.name == name) { return i }
        let info = |k: &str| n.find("domains", &|x| (x.name == "pinfo" && x.attr("name") == k).then(|| x.text.trim().to_string())).unwrap_or_default();
        self.l.accts.push(Acct { person: if n.attr("contact").is_empty() { info("contact-name") } else { n.attr("contact").into() }, email: info("email"), reseller, parent: parent.into(),
            pw: secret(n.at("properties/password")), suspended: n.at("properties/status/disabled-by").is_some(), name, ..Default::default() });
        self.l.accts.len() - 1
    }
    fn visit(&mut self, n: &Node, owner: Option<usize>, reseller: &str) {
        for k in &n.kids {
            match k.name.as_str() {
                "reseller" if !k.attr("name").is_empty() => { let a = self.account(k, true, ""); self.visit(k, Some(a), k.attr("name")) }
                "client" if !k.attr("name").is_empty() => { let a = self.account(k, false, reseller); self.visit(k, Some(a), reseller) }
                "domain" if !k.attr("name").is_empty() => self.domain(k, owner),
                _ => self.visit(k, owner, reseller),
            }
        }
    }
    fn domain(&mut self, n: &Node, owner: Option<usize>) {
        let name = n.attr("name").to_lowercase();
        if self.l.accts.iter().any(|a| a.sites.iter().any(|s| s.name == name)) { return }
        self.space = name.clone();
        let host = n.at("phosting");
        let sys = host.and_then(|h| h.find("sites", &|x| (x.name == "sysuser" && !x.attr("name").is_empty()).then(|| (x.attr("name").to_string(), secret(x.at("password"))))));
        let a = owner.unwrap_or_else(|| {
            // A subscription of the administrator: its system user becomes the account.
            let (u, pw) = sys.clone().unwrap_or((name.clone(), Pw::None));
            if let Some(i) = self.l.accts.iter().position(|a| a.name == u) { return i }
            self.l.accts.push(Acct { name: u, pw, ..Default::default() });
            self.l.accts.len() - 1
        });
        let first = self.l.accts[a].sites.len();
        self.site(n, a, &name, "domain", "", &name);
        for s in n.under("preferences", "domain-alias") { self.l.accts[a].sites.push(Site { name: s.attr("name").to_lowercase(), kind: "alias", parent: name.clone(), ..Default::default() }) }
        let subs = host.map(|h| h.under("sites", "site").into_iter().chain(h.under("subdomains", "subdomain")).collect::<Vec<_>>()).unwrap_or_default();
        for s in &subs {
            let own = s.attr("name").to_lowercase();
            // Old versions write only the first part of a subdomain.
            let full = if own.contains('.') { own } else { format!("{own}.{name}") };
            let mains: Vec<String> = std::iter::once(name.clone()).chain(subs.iter().map(|x| x.attr("name").to_lowercase())).filter(|m| full.ends_with(&format!(".{m}")) && m.contains('.')).collect();
            let up = mains.iter().min_by_key(|m| m.len()).cloned();
            self.site(s, a, &full, if up.is_some() { "subdomain" } else { "domain" }, up.as_deref().unwrap_or(""), &name);
            for x in s.under("preferences", "domain-alias") { if up.is_none() { self.l.accts[a].sites.push(Site { name: x.attr("name").to_lowercase(), kind: "alias", parent: full.clone(), ..Default::default() }) } }
        }
        // Websites may share a folder, such as httpdocs and httpdocs/shop. The first one brings it along.
        let sites = &mut self.l.accts[a].sites;
        let mut tops: Vec<(String, String)> = vec![];
        for s in sites[first..].iter_mut().filter(|s| s.kind != "alias") {
            let base = match tops.iter().find(|t| t.0 == s.top) { Some(t) => t.1.clone(), None => { let b = format!("domains/{}/public_html", s.name); tops.push((s.top.clone(), b.clone())); b } };
            s.docroot = tidy(&format!("{base}/{}", s.www));
        }
        let main = first;
        for c in host.map(|h| h.under("content", "cid")).unwrap_or_default() { self.part(c, a, main, None) }
        for s in &subs {
            let full = { let o = s.attr("name").to_lowercase(); if o.contains('.') { o } else { format!("{o}.{name}") } };
            let Some(at) = self.l.accts[a].sites.iter().position(|x| x.name == full) else { continue };
            for c in s.under("phosting/content", "cid").into_iter().chain(s.under("content", "cid")) { self.part(c, a, at, Some(Holds::Root)) }
        }
    }
    fn site(&mut self, n: &Node, a: usize, name: &str, kind: &'static str, parent: &str, space: &str) {
        let host = n.at("phosting");
        let www = host.map(|h| h.attr("www-root")).filter(|w| !w.is_empty()).map(|w| tidy(w.rsplit_once(&format!("/vhosts/{space}/")).map(|x| x.1).unwrap_or(w))).unwrap_or_else(|| if kind == "domain" && parent.is_empty() && name == space { "httpdocs".into() } else { name.to_string() });
        let (top, rest) = www.split_once('/').map(|(t, r)| (t.to_string(), r.to_string())).unwrap_or((www.clone(), String::new()));
        let php = host.and_then(|h| h.find("sites", &|x| x.attrs.iter().filter(|(k, _)| k.contains("php") && (k.contains("handler") || k.contains("version"))).find_map(|(_, v)| php_version(v)))).unwrap_or_default();
        let mut s = Site { name: name.into(), kind, parent: parent.into(), old_root: format!("/var/www/vhosts/{space}/{www}"), top, www: rest, php, ..Default::default() };
        for r in n.under("properties/dns-zone", "dnsrec") {
            let kind = r.attr("type").to_uppercase();
            s.dns.push(Rec { name: relative(r.attr("src"), name), value: if matches!(kind.as_str(), "CNAME" | "MX") { r.attr("dst").trim_end_matches('.').to_lowercase() } else { r.attr("dst").to_string() }, ttl: 3600, prio: r.attr("opt").trim().parse().unwrap_or(if kind == "MX" { 10 } else { 0 }), kind });
        }
        let at = self.l.accts[a].sites.len();
        for m in n.under("mailsystem/mailusers", "mailuser") {
            let local = m.attr("name").to_lowercase();
            let mailbox = m.at("preferences/mailbox");
            let on = mailbox.is_some_and(|b| b.attr("enabled") != "false");
            let full = |t: &str| { let t = t.trim().to_lowercase(); if t.contains('@') { t } else { format!("{t}@{name}") } };
            if on {
                for c in mailbox.map(|b| b.under("content", "cid")).unwrap_or_default() { self.part(c, a, at, Some(Holds::Mail(Some(s.boxes.len())))) }
                s.boxes.push(Mbox { local: local.clone(), pw: secret(m.at("properties/password")), quota: m.attr("mailbox-quota").parse::<i64>().unwrap_or(0).max(0) as u64, ..Default::default() });
            }
            if let Some(p) = m.at("preferences") {
                for x in p.all("alias") { s.forwards.push((x.text.trim().to_lowercase(), full(&local))) }
                let to: Vec<String> = p.kids.iter().filter(|x| matches!(x.name.as_str(), "redirect" | "mailgroup-member") && x.attr("enabled") != "false" && !x.text.trim().is_empty()).map(|x| full(&x.text)).collect();
                if on && !to.is_empty() { self.l.accts[a].notes.push(format!("{local}@{name} also forwarded its mail to other addresses. Set this up again if it is still needed.")) }
                if !on { for t in to { s.forwards.push((local.clone(), t)) } }
            }
        }
        for c in n.under("mailsystem/content", "cid") { self.part(c, a, at, Some(Holds::Mail(None))) }
        for c in n.under("certificates", "certificate") {
            let pem = |k: &str| c.at(k).map(|x| unescape(&x.text.trim().replace('+', "%2B"))).unwrap_or_default();
            let (cert, key) = (pem("certificate-data"), pem("private-key"));
            if cert.contains("BEGIN CERTIFICATE") && key.contains("PRIVATE KEY") { s.cert = Some((format!("{}\n{}", cert.trim(), pem("ca-certificate").trim()), key)) }
        }
        // Logins that are not tied to one database may use all of this website.
        let shared: Vec<(String, Pw)> = n.under("databases/dbusers", "dbuser").iter().map(|u| (u.attr("name").to_string(), secret(u.at("password")))).collect();
        for d in n.under("databases", "database") {
            if !matches!(d.attr("type"), "mysql" | "mariadb" | "") { self.l.accts[a].notes.push(format!("The database {} is of the type {} and cannot be imported.", d.attr("name"), d.attr("type"))); continue }
            let i = self.l.accts[a].dbs.len();
            for c in d.under("content", "cid") { self.part(c, a, at, Some(Holds::Dump(i))) }
            let users = d.all("dbuser").map(|u| (u.attr("name").to_string(), secret(u.at("password")))).chain(shared.iter().cloned()).collect();
            self.l.accts[a].dbs.push(Dbase { name: d.attr("name").into(), size: 0, users });
        }
        self.l.accts[a].sites.push(s);
    }
    /// Find the archive a description talks about. Versions differ in how they write its path.
    fn part(&mut self, c: &Node, acct: usize, site: usize, kind: Option<Holds>) {
        let holds = match (c.attr("type"), kind) {
            (_, Some(k @ (Holds::Dump(_) | Holds::Mail(_)))) => k,
            ("user-data", _) => Holds::Space,
            ("docroot", _) => Holds::Root,
            _ => return,
        };
        for f in c.all("content-file") {
            let file = tidy(f.text.trim());
            if file.is_empty() { continue }
            let (path, dir) = (tidy(c.attr("path")), self.dir.clone());
            let part = Part { acct, site, kind: holds.clone(), offset: tidy(c.attr("offset")) };
            self.l.loose.push((self.space.clone(), file.rsplit('/').next().unwrap_or("").into(), part.clone()));
            let top = dir.split("/domains/").next().unwrap_or("").split("/clients/").next().unwrap_or("").split("/resellers/").next().unwrap_or("").to_string();
            for base in [format!("{dir}/{path}/{file}"), format!("{dir}/{file}"), format!("{path}/{file}"), file.clone(), format!("{top}/{path}/{file}"), format!("{top}/{file}")] {
                self.l.parts.entry(tidy(&base)).or_insert(part.clone());
            }
        }
    }
}
fn php_version(v: &str) -> Option<String> {
    let d = v.to_lowercase();
    let d = d.split_once("php").map(|x| x.1.to_string()).unwrap_or(d);
    let d: String = d.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let (a, b) = match d.split_once('.') { Some((a, b)) => (a.to_string(), b.split('.').next()?.to_string()), None if d.len() == 2 => (d[..1].into(), d[1..].into()), _ => return None };
    (matches!(a.as_str(), "5" | "7" | "8") && b.len() == 1).then(|| format!("{a}.{b}"))
}
fn relative(name: &str, zone: &str) -> String {
    let n = name.trim().trim_end_matches('.').to_lowercase();
    if n.is_empty() || n == zone { "@".into() } else { n.strip_suffix(&format!(".{zone}")).unwrap_or(&n).to_string() }
}

impl Look {
    /// The written path, or else the only archive of that name in the folder of the same website.
    fn part_of(&self, path: &str) -> Option<&Part> {
        if let Some(p) = self.parts.get(path) { return Some(p) }
        let c: Vec<&str> = path.split('/').collect();
        let after = |w: &str| c.iter().rposition(|x| *x == w).and_then(|i| c.get(i + 1)).map(|x| x.to_lowercase());
        let (space, db, base) = (after("domains")?, after("databases"), c.last()?);
        let hits: Vec<&Part> = self.loose.iter().filter(|(s, b, _)| *s == space && b == base).map(|x| &x.2).collect();
        if hits.len() == 1 { return Some(hits[0]) }
        hits.into_iter().find(|p| matches!(p.kind, Holds::Dump(d) if Some(self.accts[p.acct].dbs[d].name.to_lowercase()) == db))
    }
    fn da_goes(&self, i: &Item) -> Goes {
        let a = &self.accts[0];
        let place = |p: &str| da_file(p).and_then(|(d, rest)| { let d = d.to_lowercase(); Some((a.sites.iter().position(|s| s.name == d && s.kind == "domain")?, format!("domains/{d}/{rest}"))) });
        if let Some((site, to)) = place(&i.path) { return Goes::File { acct: 0, site, to } }
        if i.dir || i.link.is_some() { return Goes::No }
        if let Some(db) = da_dump(&i.path).and_then(|n| a.dbs.iter().position(|d| d.name == n)) { return Goes::Dump { acct: 0, db } }
        if let Some((d, local, folder, seen, at)) = da_mail(&i.path, i.at) {
            if let Some(site) = a.sites.iter().position(|s| s.name == d && s.boxes.iter().any(|b| b.local == local)) { return Goes::Mail { acct: 0, site, local, folder, seen, at } }
        }
        Goes::No
    }
    fn plesk_goes(&self, p: &Part, i: &Item) -> Goes {
        let a = &self.accts[p.acct];
        let path = match i.path.strip_prefix(p.offset.as_str()) { Some(r) if !p.offset.is_empty() => r.trim_start_matches('/'), _ => i.path.as_str() };
        if path.is_empty() { return Goes::No }
        match &p.kind {
            Holds::Root => Goes::File { acct: p.acct, site: p.site, to: format!("{}/{path}", a.sites[p.site].docroot) },
            Holds::Space => {
                let (top, rest) = path.split_once('/').unwrap_or((path, ""));
                let main = &a.sites[p.site];
                if let Some(s) = a.sites.iter().skip(p.site).position(|s| s.kind != "alias" && s.top == top && s.docroot == tidy(&format!("domains/{}/public_html/{}", s.name, s.www))) {
                    let site = s + p.site;
                    return Goes::File { acct: p.acct, site, to: tidy(&format!("domains/{}/public_html/{rest}", a.sites[site].name)) };
                }
                if PRIVATE.contains(&top) || top.starts_with(".bash") || top.starts_with(".ssh") || top.starts_with(".plesk") || top == "public_html" { return Goes::No }
                // Programs often keep their own files beside the folder visitors see.
                Goes::File { acct: p.acct, site: p.site, to: format!("domains/{}/{path}", main.name) }
            }
            Holds::Dump(db) => if i.dir || i.link.is_some() { Goes::No } else { Goes::Dump { acct: p.acct, db: *db } },
            Holds::Mail(one) => {
                if i.dir || i.link.is_some() { return Goes::No }
                let Some((pre, folder, seen, at)) = letter(path, i.at) else { return Goes::No };
                let boxes = &a.sites[p.site].boxes;
                let Some(b) = one.and_then(|n| boxes.get(n)).or_else(|| pre.last().and_then(|l| boxes.iter().find(|b| b.local == l.to_lowercase()))) else { return Goes::No };
                Goes::Mail { acct: p.acct, site: p.site, local: b.local.clone(), folder, seen, at }
            }
        }
    }
}

// ---- Texts inside a backup ----
/// A zone file as BIND writes it.
pub fn zone(t: &str, zone: &str) -> Vec<Rec> {
    let (mut out, mut last, mut ttl) = (vec![], "@".to_string(), 3600);
    let (mut depth, mut cur) = (0i32, String::new());
    for raw in t.lines() {
        let (mut quoted, mut line) = (false, String::new());
        for c in raw.chars() {
            match c { '"' => quoted = !quoted, ';' if !quoted => break, '(' if !quoted => { depth += 1; line.push(' '); continue } ')' if !quoted => { depth -= 1; line.push(' '); continue } _ => {} }
            line.push(c);
        }
        cur += &line;
        if depth > 0 { cur.push(' '); continue }
        let l = std::mem::take(&mut cur);
        if let Some(v) = l.strip_prefix("$TTL") { ttl = v.trim().parse().unwrap_or(3600); continue }
        if l.trim().is_empty() || l.starts_with('$') { continue }
        let mut w: Vec<&str> = l.split_whitespace().collect();
        if !l.starts_with(char::is_whitespace) { last = relative(w.remove(0), zone) }
        let mut own = ttl;
        while let Some(f) = w.first() { if let Ok(n) = f.parse() { own = n } else if !f.eq_ignore_ascii_case("IN") { break } w.remove(0); }
        if w.len() < 2 { continue }
        let kind = w.remove(0).to_uppercase();
        let host = |h: &str| if h.ends_with('.') { h.trim_end_matches('.').to_lowercase() } else if h == "@" { zone.into() } else { format!("{}.{zone}", h.to_lowercase()) };
        let (value, prio) = match kind.as_str() {
            "MX" if w.len() > 1 => (host(w[1]), w[0].parse().unwrap_or(10)),
            "SRV" if w.len() > 3 => (format!("{} {} {}", w[1], w[2], host(w[3])), w[0].parse().unwrap_or(0)),
            "CNAME" | "NS" => (host(w[0]), 0),
            "TXT" => { let v = l[l.find('"').unwrap_or(0)..].trim(); (if v.starts_with('"') { v.split('"').skip(1).step_by(2).collect() } else { w.join(" ") }, 0) }
            _ => (w.join(" "), 0),
        };
        out.push(Rec { name: last.clone(), kind, value, ttl: own, prio });
        if out.len() > 2000 { break }
    }
    out
}

/// Copy a database dump without what only an administrator of the old server may do:
/// owners of views and triggers, and the choice of another database.
pub fn launder(mut r: impl BufRead, mut w: impl Write, most: u64) -> Result<u64> {
    const HEAD: usize = 4096;
    let mut total = 0;
    loop {
        let mut head = Vec::with_capacity(256);
        (&mut r).take(HEAD as u64).read_until(b'\n', &mut head).map_err(damaged)?;
        if head.is_empty() { return Ok(total) }
        let whole = head.ends_with(b"\n");
        let t = String::from_utf8_lossy(&head[..head.len().min(80)]).trim_start().to_uppercase();
        let drop = ["CREATE DATABASE", "USE `", "DROP DATABASE", "/*!40000 DROP DATABASE", "SET @@GLOBAL", "SET @@SESSION.SQL_LOG_BIN", "SET @MYSQLDUMP_TEMP_LOG_BIN"].iter().any(|s| t.starts_with(s));
        if drop { head.clear() } else if t.starts_with("/*!50") || t.starts_with("CREATE ") { undefine(&mut head) }
        total += head.len() as u64;
        w.write_all(&head)?;
        let mut rest = whole;
        while !rest {
            let b = r.fill_buf().map_err(damaged)?;
            if b.is_empty() { break }
            let n = match b.iter().position(|c| *c == b'\n') { Some(n) => { rest = true; n + 1 } None => b.len() };
            if !drop { w.write_all(&b[..n])?; total += n as u64 }
            r.consume(n);
            if total > most { break }
        }
        if total > most { bail!("The databases in this file are too large") }
    }
}
/// Remove DEFINER=`somebody`@`somewhere`.
fn undefine(b: &mut Vec<u8>) {
    let Some(a) = b.windows(8).position(|w| w.eq_ignore_ascii_case(b"DEFINER=")) else { return };
    let mut i = a + 8;
    for part in 0..2 {
        if let Some(q) = b.get(i).copied().filter(|c| b"`'\"".contains(c)) {
            let Some(e) = b[i + 1..].iter().position(|c| *c == q) else { return };
            i += e + 2;
        } else { while b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && *c != b'@') { i += 1 } }
        if part == 0 { if b.get(i) != Some(&b'@') { break } i += 1 }
    }
    b.drain(a..i);
}

/// Settings files of websites that name their database or their folder.
pub const SETTINGS: &[&str] = &["wp-config.php", ".env", "configuration.php", "config.php", "config.inc.php", "settings.php", "settings.inc.php", "parameters.php", "parameters.yml", "env.php", "database.php", "db.php", "dbconfig.php", "connect.php", "connection.php", "conn.php", "LocalSettings.php", ".user.ini", ".htaccess", "php.ini"];
/// Put new names in, where an old one stands alone between quotes or after "=". `roots` are folders.
pub fn rename(text: &str, names: &[(String, String)], roots: &[(String, String)]) -> String {
    let mut out = text.to_string();
    // One pass, so that a new name is never taken for another old one.
    let mut res = String::with_capacity(out.len());
    let mut i = 0;
    'next: while i < out.len() {
        let prev = out[..i].chars().next_back();
        if matches!(prev, Some('\'' | '"' | '=' | '/')) || prev.is_none() {
            for (old, new) in names.iter().filter(|(o, n)| !o.is_empty() && o != n) {
                let Some(after) = out[i..].strip_prefix(old.as_str()) else { continue };
                let next = after.chars().next();
                let fits = match prev {
                    Some(q @ ('\'' | '"')) => next == Some(q),
                    Some('=') => matches!(next, None | Some('\r' | '\n' | ';' | '\'' | '"' | ' ')),
                    // mysql://login:password@host/name
                    Some('/') => { let line = out[..i].rsplit('\n').next().unwrap_or(""); line.contains("mysql://") && (next == Some(':') && line.ends_with("://") || line.contains('@') && matches!(next, None | Some('\r' | '\n' | '?' | '"' | '\''))) }
                    _ => false,
                };
                if fits { res += new; i += old.len(); continue 'next }
            }
        }
        let c = out[i..].chars().next().unwrap();
        res.push(c);
        i += c.len_utf8();
    }
    out = res;
    let mut roots: Vec<_> = roots.iter().filter(|r| !r.0.is_empty() && r.0 != r.1).collect();
    roots.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
    for (old, new) in roots {
        let mut v = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(p) = rest.find(old.as_str()) {
            let (a, b) = rest.split_at(p);
            let tail = &b[old.len()..];
            v += a;
            v += if tail.chars().next().is_some_and(|c| c.is_alphanumeric() || "-_.".contains(c)) { old } else { new };
            rest = tail;
        }
        v += rest;
        out = v;
    }
    out
}
/// The password a settings file uses for its database.
pub fn password_in(text: &str) -> Option<String> {
    let low = text.to_ascii_lowercase();
    for key in ["db_password", "db_pass", "database_password", "dbpassword", "dbpasswd", "dbpass", "password", "passwd"] {
        for (i, _) in low.match_indices(key) {
            let rest = &text[i + key.len()..];
            let line = rest.split('\n').next().unwrap_or("");
            let v = line.trim_start_matches(['\'', '"', ']', ' ', '\t']);
            let Some(v) = v.strip_prefix("=>").or(v.strip_prefix(',')).or(v.strip_prefix('=')).or(v.strip_prefix(':')) else { continue };
            let v = v.trim();
            let q = v.chars().next()?;
            if q == '\'' || q == '"' {
                let (mut s, mut esc) = (String::new(), false);
                for c in v[1..].chars() {
                    if esc { if c != q && c != '\\' { s.push('\\') } s.push(c); esc = false }
                    else if c == '\\' { esc = true } else if c == q { if !s.is_empty() { return Some(s) } break } else { s.push(c) }
                }
            } else if line.trim_start().starts_with('=') && !v.is_empty() && !v.contains([' ', '$', '(', ';']) { return Some(v.into()) }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut t = tar::Builder::new(vec![]);
        for (p, b) in files { let mut h = tar::Header::new_gnu(); h.set_size(b.len() as u64); h.set_mode(0o644); h.set_mtime(1_700_000_000); t.append_data(&mut h, p, *b).unwrap(); }
        t.into_inner().unwrap()
    }
    fn gz(b: &[u8]) -> Vec<u8> { let mut e = flate2::write::GzEncoder::new(vec![], Default::default()); e.write_all(b).unwrap(); e.finish().unwrap() }
    fn file(b: &[u8]) -> std::path::PathBuf { let p = std::env::temp_dir().join(format!("sora-move-{}", crate::secret::random(10))); std::fs::write(&p, b).unwrap(); p }
    fn all(p: &Path, l: &Look) -> Vec<String> { let mut v = vec![]; walk(p, l, &mut |g, _, _| { if g != Goes::No { v.push(format!("{g:?}")) } Ok(()) }).unwrap(); v }

    #[test]
    fn reads_directadmin() {
        let home = zstd::encode_all(&pack(&[("./domains/example.com/public_html/index.php", b"<?php"), ("./domains/example.com/logs/x.log", b"no")])[..], 1).unwrap();
        let p = file(&gz(&pack(&[
            ("backup/user.conf", b"username=bob\nemail=bob@example.com\ndomain=example.com\ncreator=shop\nusertype=user\n"), ("backup/.shadow", b"$6$abc$def"),
            ("backup/home.tar.zst", &home), ("backup/example.com/domain.conf", b"php1_select=1"), ("backup/example.com/subdomain.list", b"blog\n"), ("backup/example.com/domain.pointers", b"example.net=type=alias\n"),
            ("backup/example.com/email/passwd", b"info:$6$s$h:1:1::/x:/bin/false\n"), ("backup/example.com/email/aliases", b"sales: info, a@b.com\nbob: bob\n*: :blackhole:\n"),
            ("backup/bob_wp.sql", b"select 1;"), ("backup/bob_wp.conf", b"accesshosts=0=localhost\nbob_wp=alter_priv=Y&passwd=%2AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n"),
            ("backup/crontab.conf", b"1=0 5 * * * /usr/local/bin/php /home/bob/domains/example.com/public_html/cron.php\n"),
            ("imap/example.com/info/Maildir/.Sent/cur/1600000000.a.b:2,S", b"Subject: x\r\n\r\nhi"),
        ])));
        let l = look(&p).unwrap();
        let a = &l.accts[0];
        assert_eq!((a.name.as_str(), a.parent.as_str(), a.reseller, &a.pw), ("bob", "shop", false, &Pw::Hash("$6$abc$def".into())));
        assert_eq!(a.sites.iter().map(|s| (s.name.as_str(), s.kind, s.files)).collect::<Vec<_>>(), [("example.com", "domain", 1), ("blog.example.com", "subdomain", 0), ("example.net", "alias", 0)]);
        assert_eq!(a.sites[0].forwards, [("sales".into(), "info@example.com".into()), ("sales".into(), "a@b.com".to_string())]);
        assert_eq!((a.sites[0].boxes[0].mails, a.dbs[0].users.len(), a.crons.len()), (1, 1, 1));
        assert!(matches!(a.dbs[0].users[0].1, Pw::Hash(_)));
        let v = all(&p, &l);
        assert!(v.iter().any(|x| x.contains("domains/example.com/public_html/index.php")) && v.iter().any(|x| x.contains("\"sent\"") && x.contains("seen: true") && x.contains("1600000000")) && v.len() == 3, "{v:?}");
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn reads_plesk() {
        let xml = br#"<?xml version="1.0"?><migration-dump dump-format="panel"><reseller name="rita" contact="Rita"><clients><client name="joe" contact="Joe D"><properties><password type="plain">Str0ng&amp;pass!</password></properties><preferences><pinfo name="email">joe@x.org</pinfo></preferences><domains>
          <domain name="shop.org"><preferences><domain-alias name="shop.net" web="true"/></preferences><properties><dns-zone><dnsrec type="MX" src="shop.org." dst="aspmx.l.google.com." opt="1"/></dns-zone></properties>
          <mailsystem><mailusers><mailuser name="info" mailbox-quota="1048576"><properties><password type="plain">Mailpass12</password></properties><preferences><alias>kontakt</alias><mailbox enabled="true"><content><cid type="mailbox" path="domains/shop.org"><content-file>backup_mm_1.tgz</content-file></cid></content></mailbox></preferences></mailuser></mailusers></mailsystem>
          <databases><database name="wp_1" type="mysql" version="10"><content><cid type="sqldump" path="databases/wp_1"><content-file>backup_sqldump_1.tgz</content-file></cid></content><dbuser name="wp_u"><password type="plain">dbpass</password></dbuser></database></databases>
          <phosting www-root="httpdocs/public"><content><cid type="user-data" path=""><content-file size="1">backup_user-data_1.tzst</content-file></cid></content><preferences><sysuser name="joe_ftp"/></preferences><properties><scripting php="true" php_handler_id="plesk-php82-fpm"/></properties>
          <sites><site name="blog.shop.org"><phosting www-root="blog.shop.org"/></site></sites></phosting></domain></domains></client></clients></reseller></migration-dump>"#;
        let web = zstd::encode_all(&pack(&[("httpdocs/public/index.php", b"1"), ("httpdocs/artisan", b"2"), ("vendor/a.php", b"3"), ("blog.shop.org/i.html", b"4"), ("logs/access_log", b"no")])[..], 1).unwrap();
        let d = "resellers/rita/clients/joe/domains/shop.org";
        let p = file(&pack(&[("backup_info_1.xml", xml), (&format!("{d}/backup_user-data_1.tzst"), &web), ("domains/shop.org/backup_mm_1.tgz", &gz(&pack(&[("cur/1600000000.x:2,", b"m")]))), ("databases/wp_1/backup_sqldump_1.tgz", &gz(&pack(&[("backup_sqldump_1", b"sql")]))),
            (&format!("{d}/backup_info_1.xml"), xml)]));
        let l = look(&p).unwrap();
        assert_eq!(l.accts.iter().map(|a| (a.name.as_str(), a.reseller, a.parent.as_str())).collect::<Vec<_>>(), [("rita", true, ""), ("joe", false, "rita")]);
        let a = &l.accts[1];
        assert_eq!((a.email.as_str(), &a.pw), ("joe@x.org", &Pw::Plain("Str0ng&pass!".into())));
        assert_eq!(a.sites.iter().map(|s| (s.name.as_str(), s.kind, s.docroot.as_str(), s.files)).collect::<Vec<_>>(),
            [("shop.org", "domain", "domains/shop.org/public_html/public", 3), ("shop.net", "alias", "", 0), ("blog.shop.org", "subdomain", "domains/blog.shop.org/public_html", 1)]);
        assert_eq!((a.sites[0].php.as_str(), a.sites[0].dns[0].value.as_str(), a.sites[0].dns[0].prio, a.sites[0].boxes[0].mails, a.dbs[0].size), ("8.2", "aspmx.l.google.com", 1, 1, 3));
        let v = all(&p, &l);
        assert!(v.iter().any(|x| x.contains("\"domains/shop.org/vendor/a.php\"")) && v.iter().any(|x| x.contains("\"domains/shop.org/public_html/artisan\"")), "{v:?}");
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn refuses_other_files() {
        for b in [b"hello".to_vec(), gz(b"hello"), pack(&[("a.txt", b"x")]), b"PK\x03\x04aaaaaaaaaaaaaaaaaaaa".to_vec(), vec![]] { let p = file(&b); assert!(look(&p).is_err()); let _ = std::fs::remove_file(p); }
    }
    #[test]
    fn cleans_dumps() {
        let sql = "CREATE DATABASE `x`;\nUSE `x`;\n/*!50013 DEFINER=`a`@`localhost` SQL SECURITY DEFINER */\nCREATE DEFINER=`a`@`%` PROCEDURE p()\nINSERT INTO t VALUES('USE `x` DEFINER=`a`@`b`');\n";
        let mut out = vec![];
        launder(sql.as_bytes(), &mut out, 1 << 20).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "/*!50013  SQL SECURITY DEFINER */\nCREATE  PROCEDURE p()\nINSERT INTO t VALUES('USE `x` DEFINER=`a`@`b`');\n");
        let long = format!("INSERT INTO t VALUES('{}');\nSELECT 1;\n", "a".repeat(100_000));
        let mut out = vec![];
        launder(long.as_bytes(), &mut out, 1 << 20).unwrap();
        assert!(out == long.as_bytes() && launder(long.as_bytes(), std::io::sink(), 1000).is_err());
    }
    #[test]
    fn settings_files() {
        let n = [("old_db".to_string(), "new_db".to_string()), ("u".into(), "new_u".into())];
        let r = [("/home/bob/domains/x.com/public_html".to_string(), "/srv/bob/domains/x.com/public_html".to_string())];
        assert_eq!(rename("define('DB_NAME', 'old_db'); define( \"DB_USER\", \"u\" ); $u = 'old_db2'; include '/home/bob/domains/x.com/public_html/a.php'; '/home/bob/domains/x.com/public_html2'", &n, &r),
            "define('DB_NAME', 'new_db'); define( \"DB_USER\", \"new_u\" ); $u = 'old_db2'; include '/srv/bob/domains/x.com/public_html/a.php'; '/home/bob/domains/x.com/public_html2'");
        assert_eq!(rename("DB_DATABASE=old_db\nDATABASE_URL=mysql://u:p@h/old_db\nX=old_dbx", &n, &r), "DB_DATABASE=new_db\nDATABASE_URL=mysql://new_u:p@h/new_db\nX=old_dbx");
        assert_eq!(password_in("define( 'DB_PASSWORD', 'a\\'b$c' );").as_deref(), Some("a'b$c"));
        assert_eq!(password_in("DB_PASSWORD=secret1\n").as_deref(), Some("secret1"));
        assert_eq!(password_in("public $password = 'joo';").as_deref(), Some("joo"));
        assert_eq!(password_in("'password' => env('X'),"), None);
    }
    #[test]
    fn zones() {
        let z = zone("$TTL 14400\n@ IN SOA ns1.x. h.x. ( 1\n 2 3 ) ; c\nexample.com.\t14400\tIN\tA\t1.2.3.4\n\tIN MX 10 mail\n_dmarc 300 IN TXT \"v=DMARC1; \" \"p=none\"\nshop IN CNAME example.com.\n", "example.com");
        let g = |k: &str| z.iter().find(|r| r.kind == k).unwrap();
        assert_eq!((g("A").name.as_str(), g("A").value.as_str(), g("MX").value.as_str(), g("MX").prio), ("@", "1.2.3.4", "mail.example.com", 10));
        assert_eq!((g("TXT").value.as_str(), g("TXT").ttl, g("CNAME").value.as_str()), ("v=DMARC1; p=none", 300, "example.com"));
    }
}
